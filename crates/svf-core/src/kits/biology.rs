//! The biology kit (`docs/digestive-adaptation.md`, step B5): a tract of organs read from a tract file and its mesh
//! container, with food that flows along the stored centrelines. The kit's rule is adjacency: food passes only from
//! an organ to the one that follows it on the tract, so a `Flow` that skips an organ is refused, naming the pair.
//!
//! Shapes are the adapted source geometry (F3 form). The organs are drawn see-through so the flow can be seen inside
//! them; the source has outer walls only, so the lumen is not modelled and the particles ride the centrelines.

use std::collections::BTreeMap;

use crate::item::{Fidelity, ItemError, KitBuild, LabelDefault, Level, Named, Timed, Verb};
use crate::structure::{Geometry, PartDocument};
use crate::structure_animation::ActionDocument;
use crate::structure_lesson::ViewCamera;
use crate::structure_mesh::MeshContainer;
use crate::tract::{TractFile, TractOrgan};

/// How fast food is drawn moving, in millimetres per second (about 4 to 5 s per organ). Real transit takes hours.
pub const FOOD_SPEED_MM_S: f64 = 60.0;
/// One particle for about this much path, within the limits below.
const SPACING_MM: f64 = 40.0;
const MIN_PARTICLES: usize = 3;
const MAX_PARTICLES: usize = 16;
/// Drawn food particle radius, and how far from the centreline one may sit.
const PARTICLE_RADIUS_MM: f64 = 6.0;
const LATERAL_MM: f64 = 2.5;
/// Opacity of an organ, so the food inside shows.
pub const ORGAN_OPACITY: f64 = 0.35;

/// A kind of food the kit knows: how it is drawn and what the key says.
struct Food {
    id: &'static str,
    colour: (f64, f64, f64),
    key: &'static str,
}

// Colours chosen to stand out against pink, translucent organs: light and bright, golden, then dark brown.
const FOODS: [Food; 3] = [
    Food { id: "food", colour: (1.0, 0.95, 0.55), key: "Food" },
    Food { id: "chyme", colour: (0.98, 0.78, 0.10), key: "Partly digested food (chyme)" },
    Food { id: "waste", colour: (0.60, 0.34, 0.08), key: "Waste (faeces)" },
];

/// What the kit says about an organ: its colour, its group and what a learner reads.
struct Look {
    group: Option<&'static str>,
    colour: (f64, f64, f64),
    description: &'static str,
}

fn look(id: &str) -> Option<Look> {
    let small = Some("small-intestine");
    let large = Some("large-intestine");
    let l = |group, colour, description| Some(Look { group, colour, description });
    match id {
        "oesophagus" => l(None, (0.85, 0.52, 0.48), "The muscular tube that carries swallowed food from the throat to the stomach. Waves of squeezing by its wall push the food down."),
        "stomach" => l(None, (0.90, 0.55, 0.55), "A muscular bag that churns food with acid and enzymes into a thick liquid called chyme."),
        "duodenum" => l(small, (0.95, 0.72, 0.40), "The first, C-shaped part of the small intestine. It receives chyme from the stomach, and bile and pancreatic juice that help break food down."),
        "proximal-jejunum" => l(small, (0.96, 0.62, 0.50), "The first third of the jejunum, the middle part of the small intestine, where most digested food passes through the wall into the blood."),
        "middle-jejunum" => l(small, (0.98, 0.70, 0.58), "The middle third of the jejunum, where digested food passes through the wall of the small intestine into the blood."),
        "distal-jejunum" => l(small, (0.94, 0.56, 0.44), "The last third of the jejunum, which leads into the ileum."),
        "proximal-ileum" => l(small, (0.88, 0.50, 0.62), "The first third of the ileum, the last part of the small intestine. It absorbs what the jejunum left, including vitamin B12 and bile salts."),
        "middle-ileum" => l(small, (0.92, 0.60, 0.70), "The middle third of the ileum, where the last digested food is absorbed."),
        "distal-ileum" => l(small, (0.84, 0.44, 0.56), "The last third of the ileum, which empties into the large intestine."),
        "caecum" => l(large, (0.74, 0.50, 0.40), "A pouch at the start of the large intestine, where the small intestine joins it."),
        "appendix" => l(large, (0.82, 0.58, 0.46), "A narrow pouch hanging from the caecum. It is not part of the path the food takes."),
        "ascending-colon" => l(large, (0.78, 0.52, 0.42), "The part of the large intestine that climbs the right side of the abdomen. It takes water and salts back from what is left of the food."),
        "transverse-colon" => l(large, (0.70, 0.46, 0.38), "The part of the large intestine that crosses the abdomen from right to left."),
        "descending-colon" => l(large, (0.76, 0.50, 0.40), "The part of the large intestine that runs down the left side. In this data it includes the S-shaped sigmoid colon at its lower end."),
        "rectum" => l(large, (0.62, 0.38, 0.32), "The last part of the large intestine, where waste is held until it leaves the body."),
        _ => None,
    }
}

/// The tract object the item compiler hands over.
#[derive(Clone, Debug, PartialEq)]
pub enum BiologyObject {
    /// `id` names the group part; `file` is the tract file next to the item.
    Tract { id: String, file: String },
}

/// The kit's state: the path and what has been flowed so far.
#[derive(Clone, Debug)]
pub struct BiologyKit {
    organs: Vec<TractOrgan>,
    /// Flows made, so each emitter has its own id and seed.
    flows: usize,
}

fn fidelity(form: Level, behaviour: Level, appearance: Level, source: &str) -> Fidelity {
    Fidelity { form, behaviour, appearance, source: source.to_owned() }
}

fn tuple(p: [f64; 3]) -> (f64, f64, f64) {
    (p[0], p[1], p[2])
}

fn length(line: &[[f64; 3]]) -> f64 {
    line.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt()).sum()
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

impl BiologyKit {
    /// Build the kit from the objects, reading the tract file and its mesh container through `files`.
    ///
    /// # Errors
    /// More than one tract, a file that cannot be read or does not validate, units other than millimetres, an organ
    /// the kit has no description for, or an id that clashes with the item's.
    pub fn build(
        objects: &[BiologyObject],
        root: &str,
        files: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(Self, KitBuild), ItemError> {
        let invalid = |s: String| ItemError::Invalid(s);
        let [BiologyObject::Tract { id, file }] = objects else {
            return Err(invalid("a biology item holds exactly one Tract".to_owned()));
        };
        if !crate::item::is_valid_id(id) || id == root {
            return Err(invalid(format!("the tract id '{id}' must be lowercase letters, digits and hyphens, and not the item's id")));
        }
        let read = |name: &str| files(name).map_err(|e| invalid(format!("cannot read '{name}': {e}")));
        let text = String::from_utf8(read(file)?).map_err(|_| invalid(format!("'{file}' is not text")))?;
        let tract = TractFile::from_ron(&text).map_err(|e| invalid(format!("'{file}': {e}")))?;
        if tract.units != "mm" {
            return Err(invalid(format!("'{file}' is in {}; the biology kit draws food in millimetres", tract.units)));
        }
        let container = MeshContainer::from_bytes(&read(&tract.mesh_file)?)
            .map_err(|e| invalid(format!("'{}': {e}", tract.mesh_file)))?;

        let mut build = KitBuild { units: "mm", camera: Some(ViewCamera { yaw_deg: 40.0, pitch_deg: -20.0, zoom: 1.0, target: None }), ..KitBuild::default() };
        build.parts.push(group_part(id, "Digestive tract", root, "The tube food passes through, from the mouth end of the oesophagus to the rectum.", (0.8, 0.5, 0.5)));
        let mut groups: BTreeMap<&str, bool> = BTreeMap::new();
        let group_info = [
            ("small-intestine", "Small intestine", "The long coiled tube after the stomach, where food is broken down and absorbed. The data divides it into the duodenum and six sections, three of jejunum and three of ileum."),
            ("large-intestine", "Large intestine", "The wide tube after the small intestine, which takes water back from what is left and forms waste."),
        ];
        let wanted = tract.organs.iter().map(|o| o.id.as_str()).chain(tract.branches.iter().map(|b| b.id.as_str()));
        for organ_id in wanted.clone() {
            let info = look(organ_id).ok_or_else(|| invalid(format!("the biology kit has no description for '{organ_id}' in '{file}'")))?;
            if let Some(g) = info.group {
                groups.insert(g, true);
            }
        }
        // A group's default label anchor is the vertex nearest the middle of its bounding box, which for a coil is
        // inside another group's loops. Anchor each group on the middle of a clearly visible organ of its own.
        let anchor_organ = |gid: &str| match gid {
            "small-intestine" => "middle-jejunum",
            _ => "ascending-colon",
        };
        for (gid, name, description) in group_info {
            if groups.contains_key(gid) {
                if wanted.clone().any(|w| w == gid) || gid == id.as_str() || gid == root {
                    return Err(invalid(format!("'{gid}' clashes with a part id")));
                }
                let at = tract
                    .organs
                    .iter()
                    .find(|o| o.id == anchor_organ(gid))
                    .and_then(|o| o.centreline.get(o.centreline.len() / 2).copied());
                build.parts.push(group_part(gid, name, id, description, (0.8, 0.55, 0.5)));
                let label = LabelDefault { part: gid.to_owned(), text: name.to_owned(), at, side: None };
                build.names.push((gid.to_owned(), Named { part: Some(gid.to_owned()), point: at, label: Some(label) }));
            }
        }
        build.names.push((id.clone(), Named { part: Some(id.clone()), point: None, label: None }));

        let source = format!(
            "adapted from BodyParts3D ({}, CC BY-SA); closed volume within {:.1} to {:.1} % above the files' stated volumes; one adult male, mesh reduced by 99 %",
            tract.provenance.dataset.split(',').next().unwrap_or("BodyParts3D"),
            tract.organs.iter().map(|o| 100.0 * (o.volume - o.stated_volume) / o.stated_volume).fold(f64::INFINITY, f64::min).max(0.0),
            tract.organs.iter().map(|o| 100.0 * (o.volume - o.stated_volume) / o.stated_volume).fold(0.0, f64::max),
        );
        let mut add = |organ_id: &str, name: &str, point: Option<[f64; 3]>| {
            let info = look(organ_id).expect("checked above");
            let part = PartDocument {
                id: organ_id.to_owned(),
                name: name.to_owned(),
                parent: Some(info.group.map_or_else(|| id.clone(), str::to_owned)),
                description: info.description.to_owned(),
                colour: info.colour,
                opacity: ORGAN_OPACITY,
                geometry: Some(Geometry::Mesh { file: tract.mesh_file.clone(), body: organ_id.to_owned() }),
                repeat: None,
                mirror: None,
            };
            build.fidelity.push((organ_id.to_owned(), fidelity(Level::F3, Level::F1, Level::F1, &source)));
            build.parts.push(part);
            let label = LabelDefault { part: organ_id.to_owned(), text: name.to_owned(), at: None, side: None };
            build.names.push((organ_id.to_owned(), Named { part: Some(organ_id.to_owned()), point, label: Some(label) }));
        };
        for organ in &tract.organs {
            add(&organ.id, &organ.name, organ.centreline.get(organ.centreline.len() / 2).copied());
        }
        for branch in &tract.branches {
            add(&branch.id, &branch.name, None);
        }
        build.meshes.push((tract.mesh_file.clone(), container));
        build.notes = vec![
            "The organs are real shapes from one adult male (BodyParts3D, reduced to 1 % of the faces), drawn see-through. The data has outer walls only, so the inside of each organ is not modelled.".to_owned(),
            "Food is drawn moving at 6 cm a second along each organ's centre line. Real food takes hours: about 2 to 6 in the stomach, 2 to 6 in the small intestine and a day or more in the large intestine.".to_owned(),
            "The path through the small intestine is about 1.3 m, taken through the joins of the lumps the data divides it into. The real tube is several metres long and folds within each lump.".to_owned(),
            "The wall of the small intestine is drawn smooth. The folds and villi that absorb food are not in the data.".to_owned(),
            format!("The data is released under CC BY-SA. {}", tract.provenance.attribution),
        ];
        Ok((Self { organs: tract.organs, flows: 0 }, build))
    }

    fn food(&self, name: &str) -> Result<&'static Food, ItemError> {
        FOODS.iter().find(|f| f.id == name).ok_or_else(|| {
            ItemError::Invalid(format!("'{name}' is not a food the kit knows; the foods are: {}", FOODS.map(|f| f.id).join(", ")))
        })
    }

    /// The organs a `Flow` names, in order, checked to follow one another along the tract.
    fn route<'a>(organs: &'a [TractOrgan], along: &[String]) -> Result<Vec<&'a TractOrgan>, ItemError> {
        let invalid = |s: String| ItemError::Invalid(s);
        if along.is_empty() {
            return Err(invalid("a Flow needs at least one organ in 'along'".to_owned()));
        }
        let mut route: Vec<(usize, &TractOrgan)> = Vec::new();
        for name in along {
            let (at, organ) = organs.iter().enumerate().find(|(_, o)| &o.id == name).ok_or_else(|| {
                invalid(format!(
                    "'{name}' is not on the path; the organs in order are: {}",
                    organs.iter().map(|o| o.id.as_str()).collect::<Vec<_>>().join(", ")
                ))
            })?;
            if let Some((prev_at, prev)) = route.last() {
                if at != prev_at + 1 {
                    let next = organs.get(prev_at + 1).map_or("nothing", |o| o.id.as_str());
                    return Err(invalid(format!(
                        "food cannot pass from '{}' to '{name}': they are not next to each other on the tract (after '{}' comes {})",
                        prev.id, prev.id, if next == "nothing" { "nothing".to_owned() } else { format!("'{next}'") }
                    )));
                }
            }
            route.push((at, organ));
        }
        Ok(route.into_iter().map(|(_, o)| o).collect())
    }

    pub fn verb_seconds(&self, verb: &Verb) -> f64 {
        match verb {
            Verb::Flow { along, .. } => Self::route(&self.organs, along)
                .map(|r| r.iter().map(|o| length(&o.centreline) / FOOD_SPEED_MM_S).sum())
                .unwrap_or(0.0),
            _ => 0.0,
        }
    }

    pub fn apply(&mut self, verb: &Verb, at: f64) -> Result<Vec<Timed>, ItemError> {
        let Verb::Flow { food, along } = verb else {
            return Err(ItemError::Invalid(format!("{verb:?} is not a biology verb")));
        };
        let food = self.food(food)?;
        let route = Self::route(&self.organs, along)?;
        self.flows += 1;
        let n = self.flows;
        let mut out = Vec::new();
        let mut clock = at;
        for (i, organ) in route.iter().enumerate() {
            let len = length(&organ.centreline);
            let for_s = len / FOOD_SPEED_MM_S;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = ((len / SPACING_MM).round() as usize).clamp(MIN_PARTICLES, MAX_PARTICLES);
            out.push(Timed { at: clock, action: ActionDocument::Highlight { part: organ.id.clone(), at_s: 0.0 } });
            out.push(Timed {
                at: clock,
                action: ActionDocument::Flow {
                    id: format!("{}-{}-{n}", food.id, organ.id),
                    count,
                    path: organ.centreline.iter().map(|&p| tuple(p)).collect(),
                    corner_radius: None,
                    point_spacing: None,
                    speed: FOOD_SPEED_MM_S,
                    lateral: LATERAL_MM,
                    seed: 1000 * n as u64 + i as u64,
                    particle_radius: PARTICLE_RADIUS_MM,
                    colour: food.colour,
                    for_s,
                    at_s: 0.0,
                    key: Some(food.key.to_owned()),
                },
            });
            clock += for_s;
        }
        Ok(out)
    }

    pub fn consequences(&self, _end: f64) -> Result<Vec<Timed>, ItemError> {
        Ok(Vec::new())
    }
}
