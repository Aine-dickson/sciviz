//! A circulation file: the segments of a linked system (blood vessels and chambers, airways), the paths through them and
//! the exchanges between them (`docs/circulation-adaptation.md`, D3 and step B4). It generalises the tract file
//! (`crate::tract`), which is one linear path, to a directed graph with loops, forks and joins. Written by the
//! circulation tools from the dataset, read by the biology kit. Every field records a fact about the derivation, so the
//! file is also the audit trail.
//!
//! Three rules, checked here and not left to the author:
//!
//! 1. **Adjacency.** A flow passes from one segment to another only along a link of its network: a passage of one that
//!    names the other, or an exchange that joins them.
//! 2. **State.** The blood state (`OxygenRich` or `OxygenPoor`) changes across an exchange and nowhere else.
//! 3. **One lap.** A flow may end where it began, but it goes round once: a segment appears twice only as the first and
//!    last of a closed route.
//!
//! A *passage* is the path through one segment, from the segment before it to the one after it. A chamber with two
//! inlets (the right atrium) has one passage for each. An *exchange* is a capillary bed the data cannot show: it joins
//! the segments that end in it to those that start from it, and the file says it is not drawn from data.

use serde::{Deserialize, Serialize};

use crate::{region_surface::P3, structure_mesh::Provenance};

/// Which system a segment, passage or route belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Network {
    Blood,
    Air,
}

/// How much oxygen the blood in a segment carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BloodState {
    OxygenRich,
    OxygenPoor,
}

/// How a passage's centreline was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PathMethod {
    /// A harmonic-field centreline between the contact patches (`crate::centreline`).
    Field,
    /// A smooth path through the two openings and the body's middle (C5 decision D4).
    Joins,
}

/// One body: a vessel, a chamber or an airway.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CirculationSegment {
    /// The body name in the container, and the segment's id.
    pub id: String,
    pub name: String,
    pub network: Network,
    /// The blood state of a blood segment; none for an airway.
    pub state: Option<BloodState>,
    /// The source elements, in path order.
    pub elements: Vec<String>,
    /// The source concept (an FMA ID).
    pub concept: String,
    /// The dataset the geometry comes from (`BodyParts3D` or `HRA`).
    pub source: String,
    pub welded_vertices: usize,
    /// Closed volume of the body, and the volume the source files state (none where the source states none).
    pub volume: f64,
    pub stated_volume: Option<f64>,
}

/// The path through one segment, from the segment before it to the one after it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Passage {
    pub network: Network,
    pub segment: String,
    /// The segment this one is entered from; none at the start of a path, or where a flow arrives from an exchange.
    pub from: Option<String>,
    /// The segment this one is left to; none at the end of a path, or where a flow leaves into an exchange.
    pub to: Option<String>,
    /// From the entry to the exit, in the container's frame and units.
    pub centreline: Vec<P3>,
    pub method: PathMethod,
    /// Level sets of the harmonic field that split (reported for both methods; the join path ignores them).
    pub split_levels: usize,
}

/// A body that is drawn but that no flow passes through: the lungs, the rib cage, the diaphragm. It has no passage, but
/// the file records where it came from like any segment, so that the audit trail covers every body in the container.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContextBody {
    /// The body name in the container.
    pub id: String,
    pub name: String,
    pub elements: Vec<String>,
    pub concept: String,
    /// The dataset the geometry comes from (`BodyParts3D` or `HRA`).
    pub source: String,
    pub welded_vertices: usize,
    /// Closed volume of the body, and the volume the source states (none where it states none).
    pub volume: f64,
    pub stated_volume: Option<f64>,
    /// What was done to it, in words (fitted, capped), or empty.
    pub note: String,
}

/// A capillary bed or other step the data cannot show.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    pub id: String,
    pub name: String,
    /// The segments that end in the exchange, and the ones that start from it.
    pub from: Vec<String>,
    pub to: Vec<String>,
    /// What the item says about it (it is not drawn from data).
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "Circulation")]
pub struct CirculationFile {
    pub version: u32,
    pub name: String,
    pub units: String,
    /// The container (same directory) that holds a body per segment id.
    pub mesh_file: String,
    pub segments: Vec<CirculationSegment>,
    pub passages: Vec<Passage>,
    pub exchanges: Vec<Exchange>,
    /// The bodies drawn beside the segments (older files have none).
    #[serde(default)]
    pub context: Vec<ContextBody>,
    pub provenance: Provenance,
}

/// One step of a checked route.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step<'a> {
    /// Flow along a passage.
    Passage(&'a Passage),
    /// Flow crossing an exchange (drawn as a fade out and in).
    Exchange(&'a Exchange),
}

/// How two segments are linked.
enum Link<'a> {
    Direct,
    Exchange(&'a Exchange),
}

impl CirculationFile {
    fn segment(&self, id: &str) -> Option<&CirculationSegment> {
        self.segments.iter().find(|s| s.id == id)
    }

    /// The segments in `network`, in file order.
    #[must_use]
    pub fn ids(&self, network: Network) -> Vec<&str> {
        self.segments.iter().filter(|s| s.network == network).map(|s| s.id.as_str()).collect()
    }

    /// The segments flow can pass to from `id`: along a passage, or across an exchange.
    #[must_use]
    pub fn successors(&self, id: &str) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for p in &self.passages {
            if p.segment == id {
                if let Some(to) = &p.to {
                    out.push(to);
                }
            } else if p.from.as_deref() == Some(id) {
                out.push(&p.segment);
            }
        }
        for e in self.exchanges.iter().filter(|e| e.from.iter().any(|s| s == id)) {
            out.extend(e.to.iter().map(String::as_str));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Ids unique, every reference known, every passage in its own network, a state for each blood segment and none for
    /// an airway, and the blood state changing across every exchange and across nothing else.
    ///
    /// # Errors
    /// The first problem found, in words.
    pub fn validate(&self) -> Result<(), String> {
        if self.segments.is_empty() {
            return Err("a circulation needs at least one segment".to_owned());
        }
        let mut ids = std::collections::HashSet::new();
        for id in self.segments.iter().map(|s| &s.id).chain(self.exchanges.iter().map(|e| &e.id)).chain(self.context.iter().map(|c| &c.id)) {
            if !ids.insert(id) {
                return Err(format!("the id '{id}' is used twice"));
            }
        }
        for s in &self.segments {
            match (s.network, s.state) {
                (Network::Blood, None) => return Err(format!("blood segment '{}' has no blood state", s.id)),
                (Network::Air, Some(_)) => return Err(format!("airway '{}' has a blood state", s.id)),
                _ => {}
            }
            if s.elements.is_empty() {
                return Err(format!("segment '{}' lists no source elements", s.id));
            }
        }
        for c in &self.context {
            if c.elements.is_empty() {
                return Err(format!("context body '{}' lists no source elements", c.id));
            }
        }
        let known = |id: &str, what: &str| self.segment(id).ok_or_else(|| format!("{what} names '{id}', which is not a segment"));
        let mut seen = std::collections::HashSet::new();
        for p in &self.passages {
            let seg = known(&p.segment, "a passage")?;
            if seg.network != p.network {
                return Err(format!("the passage through '{}' is in the {:?} network but the segment is in the {:?}", p.segment, p.network, seg.network));
            }
            if !seen.insert((&p.segment, &p.from, &p.to)) {
                return Err(format!("two passages through '{}' go from {:?} to {:?}", p.segment, p.from, p.to));
            }
            if p.centreline.len() < 2 || p.centreline.iter().flatten().any(|v| !v.is_finite()) {
                return Err(format!("the passage through '{}' needs at least two finite centreline points", p.segment));
            }
            for other in [&p.from, &p.to].into_iter().flatten() {
                let o = known(other, &format!("the passage through '{}'", p.segment))?;
                if o.network != p.network {
                    return Err(format!("the passage through '{}' joins '{}', which is in the {:?} network", p.segment, other, o.network));
                }
                if other == &p.segment {
                    return Err(format!("the passage through '{}' joins the segment to itself", p.segment));
                }
                if o.state != seg.state {
                    return Err(format!(
                        "the blood state changes between '{}' and '{}' without an exchange: it may change only across an exchange",
                        p.segment, other
                    ));
                }
            }
        }
        for s in &self.segments {
            if !self.passages.iter().any(|p| p.segment == s.id) {
                return Err(format!("segment '{}' has no passage through it", s.id));
            }
        }
        for e in &self.exchanges {
            if e.from.is_empty() || e.to.is_empty() {
                return Err(format!("exchange '{}' needs segments on both sides", e.id));
            }
            for id in e.from.iter().chain(&e.to) {
                let s = known(id, &format!("exchange '{}'", e.id))?;
                if s.network != Network::Blood {
                    return Err(format!("exchange '{}' joins '{id}', which is not a blood segment", e.id));
                }
            }
            for a in &e.from {
                for b in &e.to {
                    if self.segment(a).map(|s| s.state) == self.segment(b).map(|s| s.state) {
                        return Err(format!("exchange '{}' joins '{a}' and '{b}', which carry the same blood: an exchange must change the blood state", e.id));
                    }
                }
            }
        }
        Ok(())
    }

    fn link(&self, a: &str, b: &str) -> Option<Link<'_>> {
        let direct = self.passages.iter().any(|p| (p.segment == a && p.to.as_deref() == Some(b)) || (p.segment == b && p.from.as_deref() == Some(a)));
        if direct {
            return Some(Link::Direct);
        }
        self.exchanges.iter().find(|e| e.from.iter().any(|s| s == a) && e.to.iter().any(|s| s == b)).map(Link::Exchange)
    }

    /// Check that a flow along `along` follows links of `network`, goes round at most once, and has a path through every
    /// segment; return its steps in order. A route whose first and last segment are the same is a closed lap.
    ///
    /// # Errors
    /// The first problem found, naming the segments and what does follow.
    pub fn route(&self, network: Network, along: &[String]) -> Result<Vec<Step<'_>>, String> {
        let invalid = |s: String| s;
        if along.is_empty() {
            return Err(invalid("a flow needs at least one segment in 'along'".to_owned()));
        }
        for id in along {
            let seg = self.segment(id).ok_or_else(|| format!("'{id}' is not a segment; the segments are: {}", self.ids(network).join(", ")))?;
            if seg.network != network {
                return Err(format!("'{id}' is in the {:?} network, not the {network:?}", seg.network));
            }
        }
        let closed = along.len() > 1 && along.first() == along.last();
        let body = if closed { &along[..along.len() - 1] } else { along };
        for (i, id) in body.iter().enumerate() {
            if body[..i].contains(id) {
                return Err(format!("'{id}' appears twice: a flow goes round once, and may end only where it began"));
            }
        }
        let n = body.len();
        let at = |i: usize| -> (Option<&str>, Option<&str>) {
            let prev = if i > 0 { Some(body[i - 1].as_str()) } else if closed { Some(body[n - 1].as_str()) } else { None };
            let next = if i + 1 < n { Some(body[i + 1].as_str()) } else if closed { Some(body[0].as_str()) } else { None };
            (prev, next)
        };
        // The links first, so that an error names the pair rather than a missing passage.
        let mut links: Vec<Option<Link<'_>>> = Vec::new();
        let pairs = if closed { n } else { n - 1 };
        for i in 0..pairs {
            let (a, b) = (body[i].as_str(), body[(i + 1) % n].as_str());
            let Some(link) = self.link(a, b) else {
                let after = self.successors(a);
                return Err(format!(
                    "flow cannot pass from '{a}' to '{b}': they are not linked in the {network:?} network (after '{a}' comes {})",
                    if after.is_empty() { "nothing".to_owned() } else { after.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(" or ") }
                ));
            };
            links.push(Some(link));
        }
        let mut steps = Vec::new();
        for i in 0..n {
            let (prev, next) = at(i);
            let into = prev.is_some().then(|| if i > 0 { &links[i - 1] } else { &links[pairs - 1] }).and_then(Option::as_ref);
            let out = next.is_some().then(|| &links[i]).and_then(Option::as_ref);
            // At the ends of an open route the neighbour is not named, so any passage that fits is a candidate; at a link
            // that crosses an exchange the passage must have no neighbour on that side.
            let from = if i == 0 && !closed { None } else { Some(prev.filter(|_| matches!(into, Some(Link::Direct)))) };
            let to = if i + 1 == n && !closed { None } else { Some(next.filter(|_| matches!(out, Some(Link::Direct)))) };
            let id = body[i].as_str();
            let fits: Vec<&Passage> = self
                .passages
                .iter()
                .filter(|p| p.segment == id && from.is_none_or(|f| p.from.as_deref() == f) && to.is_none_or(|t| p.to.as_deref() == t))
                .collect();
            let ways = |ps: &[&Passage]| ps.iter().map(|p| format!("from {} to {}", p.from.as_deref().unwrap_or("the start"), p.to.as_deref().unwrap_or("the end"))).collect::<Vec<_>>().join(", and ");
            let passage = match fits.as_slice() {
                [one] => *one,
                [] => {
                    let all: Vec<&Passage> = self.passages.iter().filter(|p| p.segment == id).collect();
                    return Err(format!(
                        "no path through '{id}' from {} to {}; the paths through it go {}",
                        from.map_or("anywhere", |f| f.unwrap_or("the start")),
                        to.map_or("anywhere", |t| t.unwrap_or("the end")),
                        ways(&all)
                    ));
                }
                many => {
                    return Err(format!(
                        "more than one path through '{id}' fits ({}): name the segment before or after it, or make the route a closed lap",
                        ways(many)
                    ));
                }
            };
            steps.push(Step::Passage(passage));
            if let Some(Link::Exchange(e)) = out {
                steps.push(Step::Exchange(e));
            }
        }
        Ok(steps)
    }

    /// Parse and validate.
    ///
    /// # Errors
    /// A parse error or a validation failure, in words.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let file: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        file.validate()?;
        Ok(file)
    }

    /// Validate and write as pretty RON.
    ///
    /// # Errors
    /// A validation failure, in words.
    pub fn to_ron(&self) -> Result<String, String> {
        self.validate()?;
        let config = ron::ser::PrettyConfig::new().struct_names(true);
        ron::ser::to_string_pretty(self, config).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provenance() -> Provenance {
        Provenance {
            dataset: "d".into(),
            doi: "-".into(),
            licence: "CC BY-SA".into(),
            attribution: "a".into(),
            source_sha256: String::new(),
            tool: "t".into(),
            tool_commit: "c".into(),
            parameters: Vec::new(),
            frame_transform: None,
            body_volumes_mm3: Vec::new(),
            modified: false,
        }
    }

    fn seg(id: &str, network: Network, state: Option<BloodState>) -> CirculationSegment {
        CirculationSegment {
            id: id.into(),
            name: id.into(),
            network,
            state,
            elements: vec!["FJ1".into()],
            concept: "FMA1".into(),
            source: "BodyParts3D".into(),
            welded_vertices: 0,
            volume: 1.0,
            stated_volume: Some(1.0),
        }
    }

    fn passage(segment: &str, from: Option<&str>, to: Option<&str>) -> Passage {
        Passage {
            network: Network::Blood,
            segment: segment.into(),
            from: from.map(Into::into),
            to: to.map(Into::into),
            centreline: vec![[0.0; 3], [1.0, 0.0, 0.0]],
            method: PathMethod::Joins,
            split_levels: 0,
        }
    }

    /// The smallest figure of eight: the right atrium has two inlets only through `vc`, so it has one passage; the
    /// lungs and the body are the two exchanges. Poor blood is `ra rv pa vc`, rich blood is `pv la lv ao`.
    fn mini() -> CirculationFile {
        use BloodState::{OxygenPoor as P, OxygenRich as R};
        let b = |id, s| seg(id, Network::Blood, Some(s));
        CirculationFile {
            version: 1,
            name: "mini".into(),
            units: "mm".into(),
            mesh_file: "m.svfmesh".into(),
            segments: vec![b("ra", P), b("rv", P), b("pa", P), b("pv", R), b("la", R), b("lv", R), b("ao", R), b("vc", P), seg("trachea", Network::Air, None)],
            passages: vec![
                passage("ra", Some("vc"), Some("rv")),
                passage("rv", Some("ra"), Some("pa")),
                passage("pa", Some("rv"), None),
                passage("pv", None, Some("la")),
                passage("la", Some("pv"), Some("lv")),
                passage("lv", Some("la"), Some("ao")),
                passage("ao", Some("lv"), None),
                passage("vc", None, Some("ra")),
                Passage { network: Network::Air, ..passage("trachea", None, None) },
            ],
            exchanges: vec![
                Exchange { id: "lungs".into(), name: "Lungs".into(), from: vec!["pa".into()], to: vec!["pv".into()], note: "not drawn".into() },
                Exchange { id: "body".into(), name: "Body".into(), from: vec!["ao".into()], to: vec!["vc".into()], note: "not drawn".into() },
            ],
            context: vec![ContextBody {
                id: "lung".into(),
                name: "Lung".into(),
                elements: vec!["L1".into()],
                concept: "FMA2".into(),
                source: "HRA".into(),
                welded_vertices: 0,
                volume: 1.0,
                stated_volume: None,
                note: "fitted".into(),
            }],
            provenance: provenance(),
        }
    }

    fn along(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn context_bodies_are_checked_and_old_files_without_them_still_read() {
        let mut f = mini();
        f.context[0].id = "ra".into();
        assert!(f.validate().unwrap_err().contains("'ra' is used twice"));
        let mut f = mini();
        f.context[0].elements.clear();
        assert!(f.validate().unwrap_err().contains("lists no source elements"));
        let mut f = mini();
        f.context.clear();
        let text = f.to_ron().unwrap().replace("context: [],", "");
        assert!(!text.contains("context"));
        assert_eq!(CirculationFile::from_ron(&text).unwrap(), f);
    }

    #[test]
    fn round_trips_through_ron() {
        let f = mini();
        let text = f.to_ron().unwrap();
        assert!(text.starts_with("Circulation("), "{}", &text[..40]);
        assert_eq!(CirculationFile::from_ron(&text).unwrap(), f);
    }

    #[test]
    fn a_closed_lap_has_a_step_for_every_segment_and_an_exchange_at_each_bed() {
        let f = mini();
        let steps = f.route(Network::Blood, &along(&["ra", "rv", "pa", "pv", "la", "lv", "ao", "vc", "ra"])).unwrap();
        assert_eq!(steps.len(), 10);
        let kinds: Vec<&str> = steps.iter().map(|s| match s { Step::Passage(p) => p.segment.as_str(), Step::Exchange(e) => e.id.as_str() }).collect();
        assert_eq!(kinds, ["ra", "rv", "pa", "lungs", "pv", "la", "lv", "ao", "body", "vc"]);
        // The lap may start anywhere on the loop.
        assert_eq!(f.route(Network::Blood, &along(&["lv", "ao", "vc", "ra", "rv", "pa", "pv", "la", "lv"])).unwrap().len(), 10);
    }

    #[test]
    fn an_open_route_follows_its_links() {
        let f = mini();
        assert_eq!(f.route(Network::Blood, &along(&["rv", "pa", "pv", "la"])).unwrap().len(), 5);
        assert_eq!(f.route(Network::Blood, &along(&["rv"])).unwrap().len(), 1);
    }

    #[test]
    fn rule_1_a_flow_cannot_skip_reverse_or_jump_a_missing_exchange() {
        let f = mini();
        let skip = f.route(Network::Blood, &along(&["ra", "pa"])).unwrap_err();
        assert!(skip.contains("from 'ra' to 'pa'") && skip.contains("after 'ra' comes 'rv'"), "{skip}");
        let reversed = f.route(Network::Blood, &along(&["rv", "ra"])).unwrap_err();
        assert!(reversed.contains("from 'rv' to 'ra'") && reversed.contains("'pa'"), "{reversed}");
        let mut no_bed = mini();
        no_bed.exchanges.remove(0);
        let jump = no_bed.route(Network::Blood, &along(&["pa", "pv"])).unwrap_err();
        assert!(jump.contains("from 'pa' to 'pv'") && jump.contains("comes nothing"), "{jump}");
        // The unknown, and the wrong network.
        assert!(f.route(Network::Blood, &along(&["ra", "nowhere"])).unwrap_err().contains("'nowhere' is not a segment"));
        let air = f.route(Network::Blood, &along(&["trachea"])).unwrap_err();
        assert!(air.contains("'trachea' is in the Air network"), "{air}");
    }

    #[test]
    fn rule_2_the_blood_state_changes_only_across_an_exchange() {
        let mut f = mini();
        f.segments[4].state = Some(BloodState::OxygenPoor); // la
        let e = f.validate().unwrap_err();
        assert!(e.contains("'la'") && e.contains("only across an exchange"), "{e}");
        let mut f = mini();
        f.segments[3].state = Some(BloodState::OxygenPoor); // pv, now like pa across the lungs
        assert!(f.validate().is_err());
        let mut f = mini();
        f.exchanges[0].to = vec!["rv".into()]; // an exchange between two segments of the same state
        let e = f.validate().unwrap_err();
        assert!(e.contains("must change the blood state"), "{e}");
    }

    #[test]
    fn rule_3_a_flow_goes_round_once() {
        let f = mini();
        let twice = f.route(Network::Blood, &along(&["ra", "rv", "pa", "pv", "la", "lv", "ao", "vc", "ra", "rv"])).unwrap_err();
        assert!(twice.contains("'ra' appears twice"), "{twice}");
        let repeat = f.route(Network::Blood, &along(&["ra", "rv", "ra"])).unwrap_err();
        assert!(repeat.contains("not linked"), "{repeat}");
        let mid = f.route(Network::Blood, &along(&["rv", "pa", "pv", "la", "lv", "ao", "vc", "ra", "rv", "pa"])).unwrap_err();
        assert!(mid.contains("appears twice"), "{mid}");
    }

    #[test]
    fn an_open_route_through_a_segment_with_two_ways_in_must_say_which() {
        let mut f = mini();
        f.passages.push(passage("ra", Some("pv"), Some("rv"))); // a second inlet, for the test (states are checked apart)
        f.segments[0].state = Some(BloodState::OxygenPoor);
        let e = f.route(Network::Blood, &along(&["ra", "rv"])).unwrap_err();
        assert!(e.contains("more than one path through 'ra' fits") && e.contains("name the segment before or after it"), "{e}");
        assert!(f.route(Network::Blood, &along(&["vc", "ra", "rv"])).is_ok());
    }

    #[test]
    fn validation_names_the_problem() {
        let mut f = mini();
        f.segments[1].id = "ra".into();
        assert!(f.validate().unwrap_err().contains("'ra' is used twice"));
        let mut f = mini();
        f.segments[0].state = None;
        assert!(f.validate().unwrap_err().contains("no blood state"));
        let mut f = mini();
        f.segments[8].state = Some(BloodState::OxygenRich);
        assert!(f.validate().unwrap_err().contains("airway 'trachea' has a blood state"));
        let mut f = mini();
        f.passages[0].to = Some("nowhere".into());
        assert!(f.validate().unwrap_err().contains("'nowhere', which is not a segment"));
        let mut f = mini();
        f.passages[1].centreline.pop();
        assert!(f.validate().unwrap_err().contains("two finite centreline points"));
        let mut f = mini();
        f.passages.remove(7);
        assert!(f.validate().unwrap_err().contains("'vc' has no passage"));
        let mut f = mini();
        f.passages[0].network = Network::Air;
        assert!(f.validate().unwrap_err().contains("Air network but the segment is in the Blood"));
        let mut f = mini();
        f.passages.push(passage("rv", Some("ra"), Some("pa")));
        assert!(f.validate().unwrap_err().contains("two passages through 'rv'"));
        let mut f = mini();
        f.exchanges[0].to = vec!["trachea".into()];
        assert!(f.validate().unwrap_err().contains("not a blood segment"));
    }
}
