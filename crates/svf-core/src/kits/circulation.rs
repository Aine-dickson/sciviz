//! The circulation kit (`docs/circulation-adaptation.md`, D3, D4 and step B5): the heart, vessels, airway, lungs, rib
//! cage and diaphragm of a circulation file, with blood that flows along the stored centrelines and a breath that moves
//! the lungs, ribs and diaphragm. The kit owns the rules the file checks (`svf_core::circulation`):
//!
//! - a `Flow` passes only along the links of its network, and goes round once;
//! - the blood's colour comes from each segment's blood state, never from the author, and the state changes only across
//!   an exchange, which is shown as a pause with a key line saying it is not drawn from data;
//! - a breath goes in only from rest and out only after a breath in.
//!
//! **The authored geometry is full inspiration**: the lungs were fitted to fill the chest that the rib cage, spine and
//! diaphragm enclose as the data draws them. So rest is a state derived from it by stated amounts: the lungs scaled down
//! about the top of their bounding box (the apex stays, the base rises past the diaphragm), each rib turned down about the
//! line through its two ends, and the diaphragm lifted. A breath in returns to the authored geometry; a breath out goes
//! back to rest. The amounts are chosen, not measured (see the notes).

use crate::circulation::{BloodState, CirculationFile, Network, Step};
use crate::item::{Breath, Fidelity, ItemError, KitBuild, LabelDefault, Level, Named, Timed, Verb};
use crate::structure::{Geometry, PartDocument};
use crate::structure_animation::{ActionDocument, Ease};
use crate::structure_lesson::ViewCamera;
use crate::structure_mesh::MeshContainer;
use crate::structure_particles::ShapeDocument;

/// How fast blood is drawn moving, in millimetres per second. Chosen for legibility: real blood is much faster in the
/// aorta than in the capillaries, and a real lap takes about a minute.
pub const BLOOD_SPEED_MM_S: f64 = 100.0;
/// How fast air is drawn moving down the airway.
pub const AIR_SPEED_MM_S: f64 = 80.0;
/// How long the pause at an exchange lasts, with its key line.
pub const EXCHANGE_S: f64 = 2.0;
/// How long one breath, in or out, takes.
pub const BREATH_S: f64 = 4.0;
/// The lungs at rest, as a multiple of the authored (full-inspiration) size, about the top of their bounding box. 0.77
/// gives 0.46 of the full volume (about 1.0 against 2.2 litres with their tissue), near the textbook ratio of the air in
/// the lungs at rest to full capacity (about 2.4 to 6 litres, citation owed).
pub const REST_LUNG_SCALE: f64 = 0.77;
/// How far each rib turns between rest and full inspiration, in degrees, about the line through its two ends.
pub const RIB_TURN_DEG: f64 = 6.0;
/// How far the diaphragm moves between rest and full inspiration, in millimetres, as one piece. Was 30 mm; with the
/// lungs fitted inside the chest wall, a lift of 30 mm at rest cut 3.4 mm into the resting right lung (measured by
/// `tests/circulation_item.rs`), so 25 mm.
pub const DIAPHRAGM_MM: f64 = 25.0;
/// Opacity of the parts blood and air show through.
pub const SEE_THROUGH: f64 = 0.35;
const LUNG_OPACITY: f64 = 0.5;
const RIB_CAGE_OPACITY: f64 = 0.25;
const DIAPHRAGM_OPACITY: f64 = 0.6;
const BLOOD_SPACING_MM: f64 = 40.0;
const AIR_SPACING_MM: f64 = 25.0;
const MIN_PARTICLES: usize = 3;
const MAX_PARTICLES: usize = 16;
const BLOOD_RADIUS_MM: f64 = 5.0;
const AIR_RADIUS_MM: f64 = 3.0;
const LATERAL_MM: f64 = 2.5;
const LUNG_AIR_COUNT: usize = 24;
const LUNG_AIR_STEP_MM: f64 = 2.0;
const SETTLE_S: f64 = 0.001;
/// How long one heartbeat takes in the picture. A host that plays the item as a cycle shows one cycle per beat, so the
/// authored length only fixes how the blood moves within a beat. The picture is not a measured cardiac cycle.
pub const CARDIAC_CYCLE_S: f64 = 3.0;
/// A heartbeat starts this long after its cycle does, so that the first frame of a cycle is at rest.
const BEAT_LEAD_S: f64 = 0.1;
/// How long both atria squeeze, and how long both ventricles do.
const ATRIA_S: f64 = 0.5;
const VENTRICLES_S: f64 = 0.8;
/// How far a chamber shrinks (a multiple of its drawn size, about its centre) at the height of its squeeze.
const ATRIUM_SQUEEZE: f64 = 0.90;
const VENTRICLE_SQUEEZE: f64 = 0.86;
/// The opacity of the rib cage and lungs (their descendants too) in a story with a heartbeat.
const HEART_VIEW_OPACITY: f64 = 0.06;

const POOR_TINT: (f64, f64, f64) = (0.30, 0.40, 0.85);
const RICH_TINT: (f64, f64, f64) = (0.85, 0.22, 0.22);
const POOR_PARTICLE: (f64, f64, f64) = (0.40, 0.60, 1.0);
const RICH_PARTICLE: (f64, f64, f64) = (1.0, 0.30, 0.25);
const AIR_PARTICLE: (f64, f64, f64) = (0.85, 0.95, 1.0);
const EXCHANGE_KEY: (f64, f64, f64) = (0.75, 0.75, 0.75);

/// The circulation object the item compiler hands over: `id` names the group part, `file` is the circulation file.
#[derive(Clone, Debug, PartialEq)]
pub struct CirculationObject {
    pub id: String,
    pub file: String,
}

/// A lung, as the kit moves it and puts air into it.
#[derive(Clone, Debug)]
struct Lung {
    id: &'static str,
    side: &'static str,
    /// The centre of a ball inside the lung at every moment of a breath (the bounding-box centre at rest), and its radius.
    centre: [f64; 3],
    radius: f64,
    /// How far the lung moves up at rest, as it is scaled about its bounding-box centre (the point a `Grow` scales
    /// about), so that the top of its box stays where it is.
    lift: f64,
}

/// A rib and the line it turns about.
#[derive(Clone, Debug, PartialEq)]
pub struct Rib {
    pub id: String,
    /// The end nearer the spine, on the hinge line.
    pub hinge: [f64; 3],
    /// Unit direction from the spine end to the front end; a positive turn about it lifts the rib.
    pub axis: [f64; 3],
}

/// The kit's state: the file, the moving parts, and where the story has got to.
#[derive(Clone, Debug)]
pub struct CirculationKit {
    file: CirculationFile,
    lungs: Vec<Lung>,
    ribs: Vec<Rib>,
    flows: usize,
    breaths: usize,
    /// Heartbeats in the story: with any, the rib cage and the lungs are faded so that the heart can be seen.
    heartbeats: usize,
    /// True between a breath in and the breath out that follows.
    inflated: bool,
}

fn fidelity(form: Level, behaviour: Level, appearance: Level, source: &str) -> Fidelity {
    Fidelity { form, behaviour, appearance, source: source.to_owned() }
}

fn tuple(p: [f64; 3]) -> (f64, f64, f64) {
    (p[0], p[1], p[2])
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn length(line: &[[f64; 3]]) -> f64 {
    line.windows(2).map(|w| dist(w[0], w[1])).sum()
}

fn mean(points: &[[f64; 3]]) -> [f64; 3] {
    let n = points.len() as f64;
    points.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n])
}

fn rotate(v: [f64; 3], axis: [f64; 3], deg: f64) -> [f64; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    let k = axis;
    let kv = [k[1] * v[2] - k[2] * v[1], k[2] * v[0] - k[0] * v[2], k[0] * v[1] - k[1] * v[0]];
    let kd = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
    [0, 1, 2].map(|i| v[i] * c + kv[i] * s + k[i] * kd * (1.0 - c))
}

/// The hinge of a rib: the end nearer the spine (smaller z, since +Z is the front) and the unit direction to the other
/// end, signed so that a positive turn raises the rib's middle.
#[must_use]
pub fn rib_hinge(points: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let centre = mean(points);
    let far = |from: [f64; 3]| *points.iter().max_by(|a, b| dist(**a, from).total_cmp(&dist(**b, from))).expect("a rib has points");
    let a = far(centre);
    let b = far(a);
    let (back, front) = if a[2] <= b[2] { (a, b) } else { (b, a) };
    let d = dist(back, front);
    let mut axis = [0, 1, 2].map(|i| (front[i] - back[i]) / d);
    let lifted = rotate([0, 1, 2].map(|i| centre[i] - back[i]), axis, 5.0);
    if lifted[1] < centre[1] - back[1] {
        axis = axis.map(|v| -v);
    }
    (back, axis)
}

/// The lung's rest lift (see `Lung::lift`), and a ball that stays inside the lung through a breath. At rest the lung is
/// scaled by `REST_LUNG_SCALE` about its bounding-box centre `c` and moved up by `lift`; at full inspiration it is as
/// authored. A ball fixed at `c` moved up by `lift` then lies, in the lung's authored shape, about a point of the segment
/// from `c` to `c` moved up by `lift`, with its radius divided by the lung's scale at that moment. So its radius is the
/// rest scale times the least distance from that segment to the lung, less a margin for the mesh's edge length.
fn lung_ball(points: &[[f64; 3]]) -> ([f64; 3], f64, f64) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let centre = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]));
    let lift = (1.0 - REST_LUNG_SCALE) * (hi[1] - centre[1]);
    let nearest = (0..=10)
        .map(|i| [centre[0], centre[1] + lift * f64::from(i) / 10.0, centre[2]])
        .map(|q| points.iter().map(|&p| dist(p, q)).fold(f64::INFINITY, f64::min))
        .fold(f64::INFINITY, f64::min);
    ([centre[0], centre[1] + lift, centre[2]], (REST_LUNG_SCALE * (nearest - 5.0)).max(1.0), lift)
}

/// The look of a segment: its group and what a learner reads.
fn segment_info(id: &str) -> Option<(&'static str, &'static str)> {
    let heart = "heart";
    let pulmonary = "pulmonary-vessels";
    let systemic = "systemic-vessels";
    let airway = "airway";
    Some(match id {
        "ra" => (heart, "The right atrium receives oxygen-poor blood from the body through the venae cavae and passes it to the right ventricle."),
        "rv" => (heart, "The right ventricle pumps oxygen-poor blood out to the lungs through the pulmonary trunk."),
        "la" => (heart, "The left atrium receives oxygen-rich blood from the lungs through the four pulmonary veins and passes it to the left ventricle."),
        "lv" => (heart, "The left ventricle, with the thickest wall, pumps oxygen-rich blood out to the whole body through the aorta."),
        "pulmonary-trunk" => (pulmonary, "The pulmonary trunk carries oxygen-poor blood from the right ventricle and divides into the right and left pulmonary arteries."),
        "right-pulmonary-artery" => (pulmonary, "The right pulmonary artery carries oxygen-poor blood to the right lung."),
        "left-pulmonary-artery" => (pulmonary, "The left pulmonary artery carries oxygen-poor blood to the left lung."),
        "right-superior-pulmonary-vein" => (pulmonary, "One of the four pulmonary veins. It brings oxygen-rich blood from the upper part of the right lung to the left atrium."),
        "right-inferior-pulmonary-vein" => (pulmonary, "One of the four pulmonary veins. It brings oxygen-rich blood from the lower part of the right lung to the left atrium."),
        "left-superior-pulmonary-vein" => (pulmonary, "One of the four pulmonary veins. It brings oxygen-rich blood from the upper part of the left lung to the left atrium."),
        "left-inferior-pulmonary-vein" => (pulmonary, "One of the four pulmonary veins. It brings oxygen-rich blood from the lower part of the left lung to the left atrium."),
        "svc" => (systemic, "The superior vena cava brings oxygen-poor blood from the head, neck and arms to the right atrium."),
        "ivc-upper" => (systemic, "The upper part of the inferior vena cava. It brings oxygen-poor blood from the lower body to the right atrium."),
        "ivc-lower" => (systemic, "The lower part of the inferior vena cava, which collects oxygen-poor blood from the lower body."),
        "ascending-aorta" => (systemic, "The first part of the aorta, rising from the left ventricle with oxygen-rich blood."),
        "aortic-arch" => (systemic, "The arch of the aorta bends over the heart and turns the blood downwards. Its branches to the head and arms are not in the data."),
        "descending-aorta" => (systemic, "The descending aorta carries oxygen-rich blood down the chest and abdomen towards the lower body."),
        "trachea" => (airway, "The windpipe. Air passes down it from the throat and it divides into the two main bronchi."),
        "right-main-bronchus" => (airway, "The right main bronchus carries air from the trachea into the right lung."),
        "left-main-bronchus" => (airway, "The left main bronchus carries air from the trachea into the left lung."),
        _ => return None,
    })
}

fn group_part(id: &str, name: &str, parent: &str, description: &str, colour: (f64, f64, f64)) -> PartDocument {
    PartDocument {
        id: id.to_owned(),
        name: name.to_owned(),
        parent: Some(parent.to_owned()),
        description: description.to_owned(),
        colour,
        opacity: 1.0,
        geometry: None,
        repeat: None,
        mirror: None,
    }
}

impl CirculationKit {
    /// Build the kit, reading the circulation file and its mesh container through `files`.
    ///
    /// # Errors
    /// More than one circulation object, a file that cannot be read or does not validate, units other than
    /// millimetres, a segment the kit has no description for, a missing lung, rib or diaphragm, or an id that clashes.
    #[allow(clippy::too_many_lines)]
    pub fn build(
        objects: &[CirculationObject],
        root: &str,
        files: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(Self, KitBuild), ItemError> {
        let invalid = |s: String| ItemError::Invalid(s);
        let [CirculationObject { id, file }] = objects else {
            return Err(invalid("a circulation item holds exactly one Circulation".to_owned()));
        };
        if !crate::item::is_valid_id(id) || id == root {
            return Err(invalid(format!("the circulation id '{id}' must be lowercase letters, digits and hyphens, and not the item's id")));
        }
        let read = |name: &str| files(name).map_err(|e| invalid(format!("cannot read '{name}': {e}")));
        let text = String::from_utf8(read(file)?).map_err(|_| invalid(format!("'{file}' is not text")))?;
        let circulation = CirculationFile::from_ron(&text).map_err(|e| invalid(format!("'{file}': {e}")))?;
        if circulation.units != "mm" {
            return Err(invalid(format!("'{file}' is in {}; the circulation kit draws in millimetres", circulation.units)));
        }
        let container = MeshContainer::from_bytes(&read(&circulation.mesh_file)?)
            .map_err(|e| invalid(format!("'{}': {e}", circulation.mesh_file)))?;
        let body = |name: &str| container.body(name).ok_or_else(|| invalid(format!("'{}' has no body '{name}'", circulation.mesh_file)));

        let groups = [
            ("heart", "Heart", "The four chambers of the heart: two atria that receive blood and two ventricles that pump it out."),
            ("pulmonary-vessels", "Pulmonary vessels", "The vessels that carry blood between the heart and the lungs: the pulmonary trunk, the two pulmonary arteries and the four pulmonary veins."),
            ("systemic-vessels", "Body vessels", "The great vessels of the loop through the body: the aorta and the venae cavae."),
            ("airway", "Airway", "The tubes that carry air to the lungs: the trachea and the two main bronchi."),
            ("lungs", "Lungs", "The two lungs, where air and blood come close and oxygen passes into the blood."),
            ("rib-cage", "Rib cage", "The ribs, their cartilages and the breastbone, which lift and widen the chest as we breathe in."),
        ];
        let mut ids: Vec<&str> = circulation.segments.iter().map(|s| s.id.as_str()).chain(circulation.context.iter().map(|c| c.id.as_str())).collect();
        ids.push(id);
        for (gid, ..) in groups {
            if ids.contains(&gid) {
                return Err(invalid(format!("'{gid}' clashes with a part id")));
            }
        }
        let mut build = KitBuild { units: "mm", camera: Some(ViewCamera { yaw_deg: 45.0, pitch_deg: -10.0, zoom: 1.0, target: None }), ..KitBuild::default() };
        build.parts.push(group_part(id, "Breathing and circulation", root, "The air passages, lungs, heart and blood vessels that carry oxygen into the blood and round the body.", (0.8, 0.5, 0.5)));
        for (gid, name, description) in groups {
            build.parts.push(group_part(gid, name, id, description, (0.8, 0.55, 0.5)));
        }
        build.names.push((id.clone(), Named { part: Some(id.clone()), point: None, label: None }));

        let mid = |segment: &str| {
            circulation.passages.iter().find(|p| p.segment == segment).and_then(|p| p.centreline.get(p.centreline.len() / 2).copied())
        };
        let anchors = [("heart", mid("lv")), ("pulmonary-vessels", mid("pulmonary-trunk")), ("systemic-vessels", mid("aortic-arch")), ("airway", mid("trachea")), ("lungs", None), ("rib-cage", Some(mean(&body("body-of-sternum")?.points)))];
        for ((gid, name, _), (_, at)) in groups.iter().zip(anchors) {
            let label = LabelDefault { part: (*gid).to_owned(), text: (*name).to_owned(), at, side: None };
            build.names.push(((*gid).to_owned(), Named { part: Some((*gid).to_owned()), point: at, label: Some(label) }));
        }

        let dataset = circulation.provenance.dataset.split(". ").next().unwrap_or("BodyParts3D");
        let source = format!("adapted from {dataset} (CC BY-SA); closed volumes within 5 % of the files' stated volumes; one adult male, mesh reduced by 99 %");
        let mut add = |part_id: &str, name: &str, parent: &str, description: &str, colour: (f64, f64, f64), opacity: f64, f: Fidelity, label: Option<Option<[f64; 3]>>, point: Option<[f64; 3]>| {
            build.parts.push(PartDocument {
                id: part_id.to_owned(),
                name: name.to_owned(),
                parent: Some(parent.to_owned()),
                description: description.to_owned(),
                colour,
                opacity,
                geometry: Some(Geometry::Mesh { file: circulation.mesh_file.clone(), body: part_id.to_owned() }),
                repeat: None,
                mirror: None,
            });
            build.fidelity.push((part_id.to_owned(), f));
            let label = label.map(|at| LabelDefault { part: part_id.to_owned(), text: name.to_owned(), at, side: None });
            build.names.push((part_id.to_owned(), Named { part: Some(part_id.to_owned()), point, label }));
        };
        for s in &circulation.segments {
            let (group, description) = segment_info(&s.id).ok_or_else(|| invalid(format!("the circulation kit has no description for '{}' in '{file}'", s.id)))?;
            let colour = match s.state {
                Some(BloodState::OxygenRich) => RICH_TINT,
                Some(BloodState::OxygenPoor) => POOR_TINT,
                None => (0.75, 0.85, 0.95),
            };
            add(&s.id, &s.name, group, description, colour, SEE_THROUGH, fidelity(Level::F3, Level::F1, Level::F1, &source), Some(None), mid(&s.id));
        }
        let mut lungs = Vec::new();
        let mut ribs = Vec::new();
        for c in &circulation.context {
            let is_rib = c.id.ends_with("-rib");
            match c.id.as_str() {
                "right-lung" | "left-lung" => {
                    let (lung_id, side) = if c.id == "right-lung" { ("right-lung", "right") } else { ("left-lung", "left") };
                    let lung_source = format!(
                        "HRA 3D Reference Organ for Lung, Male v1.4 (CC BY 4.0), from a different man than the rest; scaled, stretched, turned and moved to fit this body's hilum and to fill its chest, then pushed smoothly clear of its neighbours and the chest wall; {}",
                        circulation.provenance.dataset.split(". ").next().unwrap_or("BodyParts3D")
                    );
                    add(&c.id, &c.name, "lungs", &format!("The {side} lung. It holds the air sacs where oxygen passes into the blood and carbon dioxide passes out. Here it is drawn solid and see-through."), (0.92, 0.66, 0.70), LUNG_OPACITY, fidelity(Level::F2, Level::F1, Level::F1, &lung_source), Some(None), None);
                    let (centre, radius, lift) = lung_ball(&body(&c.id)?.points);
                    lungs.push(Lung { id: lung_id, side, centre, radius, lift });
                }
                "diaphragm" => {
                    add(&c.id, &c.name, "lungs", "The diaphragm is the dome-shaped muscle under the lungs. It flattens and moves down as we breathe in, which draws air into the lungs.", (0.80, 0.45, 0.40), DIAPHRAGM_OPACITY, fidelity(Level::F3, Level::F0, Level::F1, &source), Some(None), None);
                }
                _ => {
                    let note = if is_rib { "A rib. Ribs swing up and out as we breathe in." } else { "Part of the rib cage." };
                    add(&c.id, &c.name, "rib-cage", note, (0.90, 0.88, 0.80), RIB_CAGE_OPACITY, fidelity(Level::F3, if is_rib { Level::F1 } else { Level::F0 }, Level::F1, &source), None, None);
                    if is_rib {
                        let (hinge, axis) = rib_hinge(&body(&c.id)?.points);
                        ribs.push(Rib { id: c.id.clone(), hinge, axis });
                    }
                }
            }
        }
        if lungs.len() != 2 || ribs.is_empty() || !circulation.context.iter().any(|c| c.id == "diaphragm") {
            return Err(invalid(format!("'{file}' needs a right lung, a left lung, a diaphragm and ribs for the circulation kit; it has {} lungs and {} ribs", lungs.len(), ribs.len())));
        }
        build.meshes.push((circulation.mesh_file.clone(), container));
        build.notes = vec![
            "The heart, vessels, airway, rib cage and diaphragm are real shapes from one adult male (BodyParts3D, reduced to 1 % of the faces), drawn see-through. The data has outer walls only, so the inside of each chamber and vessel is not modelled, and valves are missing.".to_owned(),
            "The lungs come from a different man (the Human Reference Atlas lung, CC BY 4.0). They were scaled, stretched and turned to fit this man's chest at the hilum, where the vessels and bronchi meet them, and to fill the space inside his ribs, spine and diaphragm, then pushed smoothly clear of the heart, the other organs and the chest wall. This man's chest is smaller than the other man's, so the lungs are smaller than a typical adult's. They are drawn solid, with no airways inside.".to_owned(),
            "Blood moves along a path through the middle of each chamber and vessel, at 10 cm a second. A path through a chamber shows where blood goes in and out, not how it swirls inside. Real blood is much faster in the aorta than in the capillaries, and a real round of the body takes about a minute.".to_owned(),
            "The capillaries are not in the data. Where blood passes through the lungs or the body, the item pauses and says so: the lung capillaries are where blood takes up oxygen, and the body capillaries are where it gives oxygen up. The branches of the aorta and the veins that return to the venae cavae are not drawn.".to_owned(),
            "The blood's colour comes from the data's blood state, not from the author: oxygen-poor blood is blue and oxygen-rich blood is red, and the state changes only at an exchange.".to_owned(),
            format!(
                "One breath is a deep breath of {BREATH_S} s. Its size is chosen, not measured (textbook ranges, citation owed): the lungs change between {REST_LUNG_SCALE} and 1 times their drawn size, about the top of the lung, which is about 1.0 and 2.2 litres with their tissue (a ratio near the textbook one of the air at rest to full capacity, about 2.4 to 6 litres); each rib turns {RIB_TURN_DEG} degrees about the line through its two ends; the diaphragm moves down {DIAPHRAGM_MM} mm."
            ),
            "The diaphragm moves as one piece. A real diaphragm also flattens, which the engine cannot draw. The breastbone and rib cartilages do not move, although a real breath lifts the breastbone. The breath is slow and deep so that it can be seen; a resting breath is much smaller.".to_owned(),
            format!("The data is released under CC BY-SA. {}", circulation.provenance.attribution),
        ];
        Ok((Self { file: circulation, lungs, ribs, flows: 0, breaths: 0, heartbeats: 0, inflated: false }, build))
    }

    /// The file the kit was built from.
    #[must_use]
    pub fn file(&self) -> &CirculationFile {
        &self.file
    }

    /// The ribs the kit turns, with their hinge lines.
    #[must_use]
    pub fn ribs(&self) -> &[Rib] {
        &self.ribs
    }

    /// The air paths of a breath in: the trachea to each side, and each main bronchus carried on to its lung's centre.
    fn air_paths(&self) -> Vec<(String, Vec<[f64; 3]>)> {
        let mut out = Vec::new();
        for (to, bronchus) in [("right-main-bronchus", "right-main-bronchus"), ("left-main-bronchus", "left-main-bronchus")] {
            if let Some(p) = self.file.passages.iter().find(|p| p.segment == "trachea" && p.to.as_deref() == Some(to)) {
                out.push((format!("trachea-{}", &to[..to.find('-').unwrap_or(0)]), p.centreline.clone()));
            }
            if let Some(p) = self.file.passages.iter().find(|p| p.segment == bronchus) {
                let lung = self.lungs.iter().find(|l| bronchus.starts_with(l.side)).expect("both lungs are checked at build");
                let mut path = p.centreline.clone();
                path.push(lung.centre);
                out.push((bronchus.to_owned(), path));
            }
        }
        out
    }

    /// Seconds from the start of a breath until air reaches the lungs' centres: the trachea, then the longer bronchus.
    fn air_travel_s(&self) -> (f64, f64) {
        let paths = self.air_paths();
        let longest = |prefix: bool| paths.iter().filter(|(id, _)| id.starts_with("trachea") == prefix).map(|(_, p)| length(p) / AIR_SPEED_MM_S).fold(0.0, f64::max);
        (longest(true), longest(false))
    }

    fn food(name: &str) -> Result<Network, ItemError> {
        match name {
            "blood" => Ok(Network::Blood),
            "air" => Ok(Network::Air),
            other => Err(ItemError::Invalid(format!("'{other}' is not a flow the circulation kit knows; the flows are: blood, air"))),
        }
    }

    pub fn verb_seconds(&self, verb: &Verb) -> f64 {
        match verb {
            Verb::Flow { food, along } => {
                let Ok(network) = Self::food(food) else { return 0.0 };
                let Ok(steps) = self.file.route(network, along) else { return 0.0 };
                let speed = if network == Network::Blood { BLOOD_SPEED_MM_S } else { AIR_SPEED_MM_S };
                steps.iter().map(|s| match s {
                    Step::Passage(p) => length(&p.centreline) / speed,
                    Step::Exchange(_) => EXCHANGE_S,
                }).sum()
            }
            Verb::Breathe(_) => BREATH_S,
            Verb::Heartbeat => CARDIAC_CYCLE_S,
            _ => 0.0,
        }
    }

    pub fn apply(&mut self, verb: &Verb, at: f64) -> Result<Vec<Timed>, ItemError> {
        match verb {
            Verb::Flow { food, along } => self.flow(food, along, at),
            Verb::Breathe(breath) => self.breathe(*breath, at),
            Verb::Heartbeat => self.heartbeat(at),
            other => Err(ItemError::Invalid(format!("{other:?} is not a circulation verb"))),
        }
    }

    fn flow(&mut self, food: &str, along: &[String], at: f64) -> Result<Vec<Timed>, ItemError> {
        let network = Self::food(food)?;
        let steps = self.file.route(network, along).map_err(ItemError::Invalid)?;
        self.flows += 1;
        let n = self.flows;
        let speed = if network == Network::Blood { BLOOD_SPEED_MM_S } else { AIR_SPEED_MM_S };
        let mut out = Vec::new();
        let mut clock = at;
        for (i, step) in steps.iter().enumerate() {
            match step {
                Step::Passage(p) => {
                    let len = length(&p.centreline);
                    let for_s = len / speed;
                    let spacing = if network == Network::Blood { BLOOD_SPACING_MM } else { AIR_SPACING_MM };
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let count = ((len / spacing).round() as usize).clamp(MIN_PARTICLES, MAX_PARTICLES);
                    let state = self.file.segments.iter().find(|s| s.id == p.segment).and_then(|s| s.state);
                    let (colour, key) = match state {
                        Some(BloodState::OxygenRich) => (RICH_PARTICLE, "Oxygen-rich blood"),
                        Some(BloodState::OxygenPoor) => (POOR_PARTICLE, "Oxygen-poor blood"),
                        None => (AIR_PARTICLE, "Air"),
                    };
                    out.push(Timed { at: clock, action: ActionDocument::Highlight { part: p.segment.clone(), at_s: 0.0 } });
                    out.push(Timed {
                        at: clock,
                        action: ActionDocument::Flow {
                            id: format!("{}-{}-{n}-{i}", if network == Network::Blood { "blood" } else { "air" }, p.segment),
                            count,
                            path: p.centreline.iter().map(|&q| tuple(q)).collect(),
                            corner_radius: None,
                            point_spacing: None,
                            speed,
                            lateral: LATERAL_MM,
                            seed: 1000 * n as u64 + i as u64,
                            particle_radius: if network == Network::Blood { BLOOD_RADIUS_MM } else { AIR_RADIUS_MM },
                            colour,
                            for_s,
                            at_s: 0.0,
                            key: Some(key.to_owned()),
                        },
                    });
                    clock += for_s;
                }
                Step::Exchange(e) => {
                    let key_id = format!("exchange-{}-{n}-{i}", e.id);
                    out.push(Timed { at: clock, action: ActionDocument::Key { id: key_id.clone(), colour: EXCHANGE_KEY, text: format!("{} (not drawn from data)", e.name), at_s: 0.0 } });
                    if e.id == "lungs" {
                        for lung in &self.lungs {
                            out.push(Timed { at: clock, action: ActionDocument::Highlight { part: lung.id.to_owned(), at_s: 0.0 } });
                        }
                    }
                    out.push(Timed { at: clock + EXCHANGE_S, action: ActionDocument::Unkey { id: key_id, at_s: 0.0 } });
                    clock += EXCHANGE_S;
                }
            }
        }
        Ok(out)
    }

    /// The actions that put the thorax in a state: the lungs at `lung_scale`, and each rib and the diaphragm moved by
    /// `sign` times their breath amounts.
    fn move_thorax(&self, at: f64, for_s: f64, lung_scale: f64, sign: f64, ease: Ease) -> Vec<Timed> {
        let mut out = Vec::new();
        for lung in &self.lungs {
            out.push(Timed { at, action: ActionDocument::Grow { part: lung.id.to_owned(), to: lung_scale, each: false, for_s, at_s: 0.0, ease } });
            out.push(Timed { at, action: ActionDocument::Move { part: lung.id.to_owned(), by: (0.0, -sign * lung.lift, 0.0), for_s, at_s: 0.0, ease } });
        }
        for rib in &self.ribs {
            out.push(Timed {
                at,
                action: ActionDocument::Turn { part: rib.id.clone(), axis: tuple(rib.axis), deg: sign * RIB_TURN_DEG, about: Some(tuple(rib.hinge)), each: false, for_s, at_s: 0.0, ease },
            });
        }
        out.push(Timed { at, action: ActionDocument::Move { part: "diaphragm".to_owned(), by: (0.0, -sign * DIAPHRAGM_MM, 0.0), for_s, at_s: 0.0, ease } });
        out
    }

    fn breathe(&mut self, breath: Breath, at: f64) -> Result<Vec<Timed>, ItemError> {
        match (breath, self.inflated) {
            (Breath::In, true) => return Err(ItemError::Invalid("the lungs are already full: breathe out before breathing in again".to_owned())),
            (Breath::Out, false) => return Err(ItemError::Invalid("the lungs are at rest: breathe in before breathing out".to_owned())),
            _ => {}
        }
        self.breaths += 1;
        let n = self.breaths;
        let (trachea_s, bronchus_s) = self.air_travel_s();
        let lung_s = BREATH_S - trachea_s - bronchus_s;
        if lung_s < 0.5 {
            return Err(ItemError::Invalid(format!("a breath of {BREATH_S} s is too short for air to travel {:.1} s down the airway", trachea_s + bronchus_s)));
        }
        let mut out = Vec::new();
        let going_in = breath == Breath::In;
        let (scale, sign) = if going_in { (1.0, 1.0) } else { (REST_LUNG_SCALE, -1.0) };
        // The rest state is set over the first moment of the story, so a breath at the very start waits for it.
        let begin = at.max(SETTLE_S);
        out.extend(self.move_thorax(begin, BREATH_S - (begin - at), scale, sign, Ease::Smooth));
        let flow = |id: String, path: Vec<[f64; 3]>, start: f64, seed: u64| {
            let len = length(&path);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = ((len / AIR_SPACING_MM).round() as usize).clamp(MIN_PARTICLES, MAX_PARTICLES);
            Timed {
                at: start,
                action: ActionDocument::Flow {
                    id,
                    count,
                    path: path.iter().map(|&q| tuple(q)).collect(),
                    corner_radius: None,
                    point_spacing: None,
                    speed: AIR_SPEED_MM_S,
                    lateral: LATERAL_MM,
                    seed,
                    particle_radius: AIR_RADIUS_MM,
                    colour: AIR_PARTICLE,
                    for_s: len / AIR_SPEED_MM_S,
                    at_s: 0.0,
                    key: Some("Air".to_owned()),
                },
            }
        };
        let spread = |lung: &Lung, start: f64, seed: u64| Timed {
            at: start,
            action: ActionDocument::Spread {
                id: format!("air-{}-lung-{n}", lung.side),
                count: LUNG_AIR_COUNT,
                from: tuple(lung.centre),
                radius: 0.5 * lung.radius,
                inside: ShapeDocument::Ball { centre: tuple(lung.centre), radius: lung.radius },
                step: LUNG_AIR_STEP_MM,
                seed,
                particle_radius: AIR_RADIUS_MM,
                colour: AIR_PARTICLE,
                for_s: lung_s,
                at_s: 0.0,
                stay: false,
                key: Some("Air".to_owned()),
                molecule: None,
                min_gap: None,
                fill: false,
            },
        };
        let paths = self.air_paths();
        for (k, (id, path)) in paths.iter().enumerate() {
            let is_trachea = id.starts_with("trachea");
            let seed = 7000 + 100 * n as u64 + k as u64;
            if going_in {
                // Down the trachea, then each bronchus on to its lung's centre.
                let start = if is_trachea { at } else { at + trachea_s };
                out.push(flow(format!("air-in-{id}-{n}"), path.clone(), start, seed));
            } else {
                // The same paths backwards, in the opposite order: out of the lungs, up the bronchi, up the trachea.
                let reversed: Vec<[f64; 3]> = path.iter().rev().copied().collect();
                let start = if is_trachea { at + lung_s + bronchus_s } else { at + lung_s };
                out.push(flow(format!("air-out-{id}-{n}"), reversed, start, seed));
            }
        }
        for (k, lung) in self.lungs.iter().enumerate() {
            let start = if going_in { at + trachea_s + bronchus_s } else { at };
            out.push(spread(lung, start, 9000 + 100 * n as u64 + k as u64));
        }
        self.inflated = going_in;
        Ok(out)
    }

    /// One heartbeat, as a cycle that ends as it began. Both atria squeeze while the blood is in them, then both
    /// ventricles, then the blood runs on into the pulmonary trunk and the ascending aorta. The two sides move together,
    /// as the real ones do. Each chamber's blood runs through its path in exactly the time the chamber squeezes, so
    /// the blood's speed differs from chamber to chamber, which the item says.
    fn heartbeat(&mut self, at: f64) -> Result<Vec<Timed>, ItemError> {
        self.heartbeats += 1;
        self.flows += 1;
        let n = self.flows;
        let atria_at = at + BEAT_LEAD_S;
        let ventricles_at = atria_at + ATRIA_S;
        let ejection_at = ventricles_at + VENTRICLES_S;
        let mut out = Vec::new();
        for (side, (atrium, ventricle, artery)) in [("ra", "rv", "pulmonary-trunk"), ("la", "lv", "ascending-aorta")].into_iter().enumerate() {
            let passage = |segment: &str| {
                self.file.passages.iter().find(|p| p.segment == segment).ok_or_else(|| ItemError::Invalid(format!("the circulation file has no passage for '{segment}', which a heartbeat needs")))
            };
            let artery_s = length(&passage(artery)?.centreline) / BLOOD_SPEED_MM_S;
            if ejection_at + artery_s > at + CARDIAC_CYCLE_S - 0.1 {
                return Err(ItemError::Invalid(format!("blood needs {artery_s:.1} s to cross the {artery}, which does not fit the {CARDIAC_CYCLE_S} s heartbeat")));
            }
            for (k, (segment, start, for_s, squeeze)) in [(atrium, atria_at, ATRIA_S, ATRIUM_SQUEEZE), (ventricle, ventricles_at, VENTRICLES_S, VENTRICLE_SQUEEZE), (artery, ejection_at, artery_s, 1.0)].into_iter().enumerate() {
                let p = passage(segment)?;
                if squeeze < 1.0 {
                    let half = for_s / 2.0;
                    out.push(Timed { at: start, action: ActionDocument::Grow { part: segment.to_owned(), to: squeeze, each: false, for_s: half, at_s: 0.0, ease: Ease::Smooth } });
                    out.push(Timed { at: start + half, action: ActionDocument::Grow { part: segment.to_owned(), to: 1.0, each: false, for_s: half, at_s: 0.0, ease: Ease::Smooth } });
                }
                let len = length(&p.centreline);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let count = ((len / BLOOD_SPACING_MM).round() as usize).clamp(MIN_PARTICLES, MAX_PARTICLES);
                let (colour, key) = match self.file.segments.iter().find(|s| s.id == segment).and_then(|s| s.state) {
                    Some(BloodState::OxygenRich) => (RICH_PARTICLE, "Oxygen-rich blood"),
                    _ => (POOR_PARTICLE, "Oxygen-poor blood"),
                };
                out.push(Timed {
                    at: start,
                    action: ActionDocument::Flow {
                        id: format!("beat-{n}-{side}-{k}"),
                        count,
                        path: p.centreline.iter().map(|&q| tuple(q)).collect(),
                        corner_radius: None,
                        point_spacing: None,
                        speed: len / for_s,
                        lateral: LATERAL_MM,
                        seed: 2000 * n as u64 + 10 * side as u64 + k as u64,
                        particle_radius: BLOOD_RADIUS_MM,
                        colour,
                        for_s,
                        at_s: 0.0,
                        key: Some(key.to_owned()),
                    },
                });
            }
        }
        Ok(out)
    }

    /// The rest state the story starts in, set at time 0 over a moment: the authored geometry is full inspiration.
    pub fn consequences(&self, _end: f64) -> Result<Vec<Timed>, ItemError> {
        let mut out = self.move_thorax(0.0, SETTLE_S, REST_LUNG_SCALE, -1.0, Ease::Smooth);
        if self.heartbeats > 0 {
            // The ribs and lungs stand between the learner and the heart: fade them back, over the same first moment.
            for part in ["rib-cage", "lungs"] {
                out.push(Timed { at: 0.0, action: ActionDocument::Fade { part: part.to_owned(), to: HEART_VIEW_OPACITY, for_s: SETTLE_S, at_s: 0.0, ease: Ease::Smooth } });
            }
        }
        Ok(out)
    }
}
