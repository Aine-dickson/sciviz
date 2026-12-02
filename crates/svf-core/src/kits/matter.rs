//! The matter kit (`docs/particle-view.md`): a glass of water, and a zoom into a tiny piece of it where the water
//! is seen to be made of molecules.
//!
//! The scale from a glass (about 7 cm) to a molecule (about 0.1 nm) is a factor of about a billion, which one camera
//! cannot cross. The kit does what a textbook does: a small marked **zoom box** sits inside the water, and the camera
//! flies into it while the glass and the water fade away. Inside the box the molecules are drawn at a stated, very
//! large magnification, at the true density of liquid water and with their true bond lengths and angle.
//!
//! The kit's rule: once the molecules are shown they never stop moving, and they are shown only while the camera is in
//! (or going into, or coming out of) the zoom box. The author has no verb for either.

use crate::chemistry::Element;
use crate::chemistry_library::{cpk_colour, van_der_waals_radius, H_O_H_DEG, O_H};
use crate::item::{Fidelity, ItemError, KitBuild, LabelDefault, Level, Named, Timed, Verb};
use crate::structure::{Geometry, PartDocument, Profile};
use crate::structure_animation::{ActionDocument, Ease};
use crate::structure_labels::LabelSide;
use crate::structure_lesson::ViewCamera;
use crate::structure_particles::{MoleculeDocument, ShapeDocument};

/// The glass: inner and outer radius and height (millimetres), and how full it is.
const GLASS_INNER: f64 = 34.0;
const GLASS_OUTER: f64 = 36.0;
const GLASS_HEIGHT: f64 = 100.0;
const WATER_HEIGHT: f64 = 75.0;
/// The centre of the glass, which the camera looks at to start with.
const GLASS_CENTRE: [f64; 3] = [0.0, 45.0, 0.0];
/// The zoom box: a cube of this edge (millimetres) in the water, centred here.
const BOX_EDGE: f64 = 2.0;
const BOX_CENTRE: [f64; 3] = [0.0, 45.0, 0.0];
const BOX_ROD: f64 = 0.06;
/// What the box stands for: the same length in real water.
const BOX_REAL_NM: f64 = 1.5;
/// Molecules per cubic nanometre of liquid water (997 kg/m3 and 18.015 g/mol).
const WATER_PER_NM3: f64 = 33.3;
/// The shortest centre-to-centre distance allowed, in angstroms (the nearest O-O distance in liquid water is about 2.8).
const MIN_GAP_ANGSTROM: f64 = 2.4;
/// Atoms are drawn this fraction of their van der Waals radius, so the three spheres of a molecule can be told apart.
const ATOM_SCALE: f64 = 0.6;
/// How far a molecule moves per step, in millimetres (20 steps a second).
const STEP_MM: f64 = 0.04;
/// A zoom takes this long; the molecules appear and the glass has faded at these fractions of it.
pub const ZOOM_S: f64 = 8.0;
const MOLECULES_IN_AT: f64 = 0.55;
const MOLECULES_OUT_AT: f64 = 0.45;
const FADE_FROM: f64 = 0.5;
const FADE_FOR: f64 = 0.4;
/// The zoom factor the camera ends at, relative to the fitted camera (the box fills most of the picture).
pub const ZOOM_FACTOR: f64 = 45.0;
const YAW_DEG: f64 = 25.0;
const PITCH_DEG: f64 = -12.0;
const GLASS_OPACITY: f64 = 0.22;
const WATER_OPACITY: f64 = 0.14;
const SEED: u64 = 11;

/// A millimetre per angstrom: the box is `BOX_REAL_NM` nanometres across and `BOX_EDGE` millimetres on the screen.
#[must_use]
pub fn mm_per_angstrom() -> f64 {
    BOX_EDGE / (BOX_REAL_NM * 10.0)
}

/// How many times larger than real the molecules are drawn.
#[must_use]
pub fn magnification() -> f64 {
    BOX_EDGE * 1.0e-3 / (BOX_REAL_NM * 1.0e-9)
}

/// How many molecules the box holds, from the density of water.
#[must_use]
pub fn molecule_count() -> usize {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (WATER_PER_NM3 * BOX_REAL_NM.powi(3)).round() as usize;
    n
}

/// The glass object the item compiler hands over.
#[derive(Clone, Debug, PartialEq)]
pub struct MatterObject {
    pub id: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Out,
    In,
}

/// The kit's state through the story: where the camera is, and when each stay inside the box began and ended.
#[derive(Clone, Debug, PartialEq)]
pub struct MatterKit {
    id: String,
    phase: Phase,
    /// Times at which the molecules appear, and the time they go (or `None` while still inside).
    stays: Vec<(f64, Option<f64>)>,
    box_part: String,
    glass: String,
    water: String,
}

fn part(id: &str, name: &str, parent: &str, description: &str, colour: (f64, f64, f64), opacity: f64, geometry: Option<Geometry>) -> PartDocument {
    PartDocument {
        id: id.to_owned(),
        name: name.to_owned(),
        parent: Some(parent.to_owned()),
        description: description.to_owned(),
        colour,
        opacity,
        geometry,
        repeat: None,
        mirror: None,
    }
}

fn fidelity(form: Level, behaviour: Level, appearance: Level, source: &str) -> Fidelity {
    Fidelity { form, behaviour, appearance, source: source.to_owned() }
}

fn rod(a: [f64; 3], b: [f64; 3]) -> Geometry {
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let up = if d[2].abs() > 0.9 * len { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
    Geometry::Tube {
        path: vec![a, mid, b],
        half_widths: vec![(BOX_ROD, BOX_ROD); 3],
        up,
        steps_per_span: 2,
        wall: None,
        arc_deg: None,
        corner_radius: None,
        point_spacing: None,
    }
}

fn tuple(p: [f64; 3]) -> (f64, f64, f64) {
    (p[0], p[1], p[2])
}

impl MatterKit {
    /// Build the glass and the zoom box.
    ///
    /// # Errors
    /// Anything but exactly one glass, or an id that is not lowercase letters, digits and hyphens.
    pub fn build(objects: &[MatterObject], root: &str) -> Result<(Self, KitBuild), ItemError> {
        let invalid = |s: String| ItemError::Invalid(s);
        let [MatterObject { id }] = objects else {
            return Err(invalid("a matter item holds exactly one Glass".to_owned()));
        };
        if !crate::item::is_valid_id(id) || id == root {
            return Err(invalid(format!("the glass id '{id}' must be lowercase letters, digits and hyphens, and not the item's id")));
        }
        let mut b = KitBuild { units: "mm", ..KitBuild::default() };
        b.camera = Some(ViewCamera { yaw_deg: YAW_DEG, pitch_deg: PITCH_DEG, zoom: 1.0, target: Some(GLASS_CENTRE) });
        let glass = format!("{id}-wall");
        let water = format!("{id}-water");
        let box_part = format!("{id}-zoom-box");

        b.parts.push(part(id, "A glass of water", root, "A glass holding water, and the zoom box inside it.", (0.5, 0.5, 0.5), 1.0, None));
        b.parts.push(part(
            &glass,
            "Glass",
            id,
            "The glass: an open tube of clear glass. Seen through it, the water looks smooth and continuous.",
            (0.65, 0.80, 0.88),
            GLASS_OPACITY,
            Some(Geometry::Extrusion { axis_length: GLASS_HEIGHT, profile: Profile::Annulus { inner: GLASS_INNER, outer: GLASS_OUTER } }),
        ));
        b.parts.push(part(
            &water,
            "Water",
            id,
            "Water, about three quarters of the way up the glass. Nothing seems to move in it.",
            (0.40, 0.62, 0.95),
            WATER_OPACITY,
            Some(Geometry::Extrusion { axis_length: WATER_HEIGHT, profile: Profile::Disc { radius: GLASS_INNER - 0.1 } }),
        ));
        b.parts.push(part(&box_part, "Zoom box", id, "A tiny piece of the water, marked so that we can zoom into it.", (0.98, 0.85, 0.2), 1.0, None));
        let h = BOX_EDGE / 2.0;
        let corner = |i: usize| [BOX_CENTRE[0] + if i & 1 == 0 { -h } else { h }, BOX_CENTRE[1] + if i & 2 == 0 { -h } else { h }, BOX_CENTRE[2] + if i & 4 == 0 { -h } else { h }];
        let mut edge = 0;
        for i in 0..8_usize {
            for bit in [1_usize, 2, 4] {
                if i & bit == 0 {
                    edge += 1;
                    b.parts.push(part(
                        &format!("{box_part}-edge-{edge}"),
                        &format!("Zoom box edge {edge}"),
                        &box_part,
                        "One edge of the zoom box.",
                        (0.98, 0.85, 0.2),
                        1.0,
                        Some(rod(corner(i), corner(i | bit))),
                    ));
                }
            }
        }

        b.fidelity.push((glass.clone(), fidelity(Level::F1, Level::F1, Level::F1, "Schematic glass: a plain tube, no base, 7 cm across.")));
        b.fidelity.push((water.clone(), fidelity(Level::F1, Level::F1, Level::F1, "Schematic water body.")));
        for e in 1..=edge {
            b.fidelity.push((format!("{box_part}-edge-{e}"), fidelity(Level::F1, Level::F1, Level::F1, "A marker, not a real object.")));
        }

        let real = BOX_REAL_NM;
        let label = |part: &str, text: &str, at: [f64; 3], side: LabelSide| LabelDefault { part: part.to_owned(), text: text.to_owned(), at: Some(at), side: Some(side) };
        b.names.push((id.clone(), Named { part: Some(id.clone()), point: None, label: None }));
        b.names.push((
            format!("{id}.wall"),
            Named { part: Some(glass.clone()), point: None, label: Some(label(&glass, "Glass", [0.0, 80.0, -GLASS_OUTER], LabelSide::Left)) },
        ));
        b.names.push((
            format!("{id}.water"),
            Named { part: Some(water.clone()), point: None, label: Some(label(&water, "Water", [0.0, 55.0, -GLASS_INNER], LabelSide::Right)) },
        ));
        b.names.push((
            format!("{id}.zoom-box"),
            Named {
                part: Some(box_part.clone()),
                point: Some(BOX_CENTRE),
                label: Some(label(
                    &box_part,
                    &format!("Zoom box: {real} nm of water, shown {:.1} million times larger", magnification() / 1.0e6),
                    [BOX_CENTRE[0], BOX_CENTRE[1] + h, BOX_CENTRE[2]],
                    LabelSide::Right,
                )),
            },
        ));
        b.notes.push(format!(
            "The glass is a plain tube, 7 cm across and 10 cm tall, drawn in millimetres. The zoom box is a marker: it stands for {real} nm of real water, and is drawn {} mm across, so everything inside it is magnified about {:.1} million times. The camera flies into the box while the glass and the water fade; this is a way of showing scale, not a real zoom through a billion-fold change.",
            BOX_EDGE,
            magnification() / 1.0e6,
        ));
        b.notes.push(format!(
            "Molecules: {} in the box, from the density of liquid water ({WATER_PER_NM3} per cubic nanometre); O-H {O_H} angstrom and H-O-H {H_O_H_DEG} degrees; each atom drawn at {ATOM_SCALE} of its van der Waals radius. They move by a seeded random walk with no two closer than {MIN_GAP_ANGSTROM} angstrom: a picture of motion, not a simulation. Real molecules move far faster, in every direction, and form hydrogen bonds that are not drawn.",
            molecule_count(),
        ));

        Ok((
            Self { id: id.clone(), phase: Phase::Out, stays: Vec::new(), box_part, glass, water },
            b,
        ))
    }

    /// How long a verb takes.
    #[must_use]
    pub fn verb_seconds(&self, verb: &Verb) -> f64 {
        match verb {
            Verb::ZoomIn(_) | Verb::ZoomOut(_) => ZOOM_S,
            _ => 0.0,
        }
    }

    /// The camera flight, the fades and the box marker of a zoom that starts at `at`.
    ///
    /// # Errors
    /// A verb of another kit, another glass, zooming in when already in, or out when already out.
    pub fn apply(&mut self, verb: &Verb, at: f64) -> Result<Vec<Timed>, ItemError> {
        let invalid = |s: String| ItemError::Invalid(s);
        let (name, going_in) = match verb {
            Verb::ZoomIn(n) => (n, true),
            Verb::ZoomOut(n) => (n, false),
            other => return Err(invalid(format!("{other:?} is not a matter verb"))),
        };
        if *name != self.id {
            return Err(invalid(format!("'{name}' is not a glass; this item's glass is '{}'", self.id)));
        }
        if at < 0.5 {
            return Err(invalid("a zoom needs a beat before it: the zoom box is hidden at the very start".to_owned()));
        }
        let timed = |at: f64, action| Timed { at, action };
        let mut out = Vec::new();
        let fade = |part: &str, to: f64, from_fraction: f64| {
            timed(at + from_fraction * ZOOM_S, ActionDocument::Fade { part: part.to_owned(), to, for_s: FADE_FOR * ZOOM_S, at_s: 0.0, ease: Ease::Smooth })
        };
        if going_in {
            if self.phase == Phase::In {
                return Err(invalid(format!("ZoomIn(\"{name}\"): the camera is already in the zoom box")));
            }
            self.phase = Phase::In;
            self.stays.push((at + MOLECULES_IN_AT * ZOOM_S, None));
            out.push(timed(at, ActionDocument::Show { part: self.box_part.clone(), at_s: 0.0 }));
            out.push(timed(
                at,
                ActionDocument::Camera { yaw_deg: YAW_DEG, pitch_deg: PITCH_DEG, zoom: ZOOM_FACTOR, target: Some(BOX_CENTRE), for_s: ZOOM_S, at_s: 0.0, ease: Ease::Smooth },
            ));
            out.push(fade(&self.glass, 0.0, FADE_FROM));
            out.push(fade(&self.water, 0.0, FADE_FROM));
        } else {
            if self.phase == Phase::Out {
                return Err(invalid(format!("ZoomOut(\"{name}\"): the camera is not in the zoom box")));
            }
            self.phase = Phase::Out;
            if let Some(last) = self.stays.last_mut() {
                last.1 = Some(at + MOLECULES_OUT_AT * ZOOM_S);
            }
            out.push(timed(
                at,
                ActionDocument::Camera { yaw_deg: YAW_DEG, pitch_deg: PITCH_DEG, zoom: 1.0, target: Some(GLASS_CENTRE), for_s: ZOOM_S, at_s: 0.0, ease: Ease::Smooth },
            ));
            out.push(fade(&self.glass, GLASS_OPACITY, 1.0 - FADE_FROM - FADE_FOR));
            out.push(fade(&self.water, WATER_OPACITY, 1.0 - FADE_FROM - FADE_FOR));
            out.push(timed(at + ZOOM_S, ActionDocument::Hide { part: self.box_part.clone(), at_s: 0.0 }));
        }
        Ok(out)
    }

    /// The rule: the zoom box is hidden until the first zoom, and in every stay the molecules move for as long as they
    /// are shown, with the key that names their atoms.
    ///
    /// # Errors
    /// None today; the signature matches the other kits.
    pub fn consequences(&self, end: f64) -> Result<Vec<Timed>, ItemError> {
        let mut out = vec![Timed { at: 0.0, action: ActionDocument::Hide { part: self.box_part.clone(), at_s: 0.0 } }];
        let (o, h) = (Element::OXYGEN, Element::HYDROGEN);
        let scale = mm_per_angstrom();
        let half = BOX_EDGE / 2.0;
        let molecule = MoleculeDocument {
            bond_length: O_H * scale,
            angle_deg: H_O_H_DEG,
            end_radius: van_der_waals_radius(h) * ATOM_SCALE * scale,
            end_colour: cpk_colour(h),
        };
        for (n, (start, stop)) in self.stays.iter().enumerate() {
            let stop = stop.unwrap_or(end);
            if stop <= *start + 0.5 {
                return Err(ItemError::Invalid("the molecules would be shown for less than half a second; give the story more time inside the zoom box".to_owned()));
            }
            out.push(Timed {
                at: *start,
                action: ActionDocument::Spread {
                    id: format!("{}-molecules-{}", self.id, n + 1),
                    count: molecule_count(),
                    from: tuple(BOX_CENTRE),
                    radius: half,
                    inside: ShapeDocument::Box {
                        min: tuple([BOX_CENTRE[0] - half, BOX_CENTRE[1] - half, BOX_CENTRE[2] - half]),
                        max: tuple([BOX_CENTRE[0] + half, BOX_CENTRE[1] + half, BOX_CENTRE[2] + half]),
                    },
                    step: STEP_MM,
                    seed: SEED + n as u64,
                    particle_radius: van_der_waals_radius(o) * ATOM_SCALE * scale,
                    colour: cpk_colour(o),
                    for_s: stop - start,
                    at_s: 0.0,
                    stay: false,
                    key: None,
                    molecule: Some(molecule),
                    min_gap: Some(MIN_GAP_ANGSTROM * scale),
                    fill: true,
                },
            });
            for e in [o, h] {
                out.push(Timed {
                    at: *start,
                    action: ActionDocument::Key {
                        id: format!("key-{}-{}", e.symbol().to_lowercase(), n + 1),
                        colour: cpk_colour(e),
                        text: format!("{} atom ({})", e.name(), e.symbol()),
                        at_s: 0.0,
                    },
                });
                out.push(Timed { at: stop, action: ActionDocument::Unkey { id: format!("key-{}-{}", e.symbol().to_lowercase(), n + 1), at_s: 0.0 } });
            }
        }
        Ok(out)
    }
}
