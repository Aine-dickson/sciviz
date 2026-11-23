//! A tract file: the ordered organs of a tube-like system with their centrelines, next to the `.svfmesh` container
//! that holds their bodies (`docs/digestive-adaptation.md`, D7). Written by `examples/digestive_adapt.rs`, read by
//! the biology kit. Every field records a fact about the derivation, so the file is also the audit trail.

use serde::{Deserialize, Serialize};

use crate::{region_surface::P3, structure_mesh::Provenance};

/// One organ on the path, in tract order.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TractOrgan {
    /// The body name in the container, and the organ's id.
    pub id: String,
    pub name: String,
    /// The source elements, in path order (one for most organs; the chunks of a small-intestine section).
    pub elements: Vec<String>,
    /// The source concept for the organ (an FMA ID).
    pub concept: String,
    /// From the entry to the exit, in the container's frame and units.
    pub centreline: Vec<P3>,
    /// Gaps between consecutive elements inside the organ (empty for one element).
    pub joins: Vec<f64>,
    /// Gap from this organ to the next on the path (`None` for the last).
    pub gap_to_next: Option<f64>,
    /// Vertices merged at exactly the same position (the only change from the source here).
    pub welded_vertices: usize,
    /// Closed volume of the body, and the volume the source files state, in cubic units.
    pub volume: f64,
    pub stated_volume: f64,
    /// Laplacian weights used and level sets that split, summed over the elements.
    pub weights: String,
    pub split_levels: usize,
}

/// A body beside the path (the appendix), not part of the flow.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TractBranch {
    pub id: String,
    pub name: String,
    pub elements: Vec<String>,
    pub concept: String,
    /// The path organ it opens from.
    pub attached_to: String,
    pub welded_vertices: usize,
    pub volume: f64,
    pub stated_volume: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "Tract")]
pub struct TractFile {
    pub version: u32,
    pub name: String,
    pub units: String,
    /// The container (same directory) that holds a body per organ and branch id.
    pub mesh_file: String,
    pub organs: Vec<TractOrgan>,
    pub branches: Vec<TractBranch>,
    pub provenance: Provenance,
}

impl TractFile {
    /// Ids unique, every organ with at least two centreline points, gaps on all but the last, branches attached to
    /// organs on the path.
    ///
    /// # Errors
    /// The first problem found, in words.
    pub fn validate(&self) -> Result<(), String> {
        if self.organs.is_empty() {
            return Err("a tract needs at least one organ".to_owned());
        }
        let mut ids = std::collections::HashSet::new();
        for id in self.organs.iter().map(|o| &o.id).chain(self.branches.iter().map(|b| &b.id)) {
            if !ids.insert(id) {
                return Err(format!("the id '{id}' is used twice"));
            }
        }
        let last = self.organs.len() - 1;
        for (i, o) in self.organs.iter().enumerate() {
            if o.centreline.len() < 2 || o.centreline.iter().flatten().any(|v| !v.is_finite()) {
                return Err(format!("organ '{}' needs at least two finite centreline points", o.id));
            }
            if (i == last) != o.gap_to_next.is_none() {
                return Err(format!("organ '{}': only the last organ has no gap to the next", o.id));
            }
            if o.elements.is_empty() || o.joins.len() + 1 != o.elements.len() {
                return Err(format!("organ '{}': one join between each pair of elements", o.id));
            }
        }
        for b in &self.branches {
            if !self.organs.iter().any(|o| o.id == b.attached_to) {
                return Err(format!("branch '{}' is attached to '{}', which is not on the path", b.id, b.attached_to));
            }
        }
        Ok(())
    }

    /// The organ ids in path order.
    #[must_use]
    pub fn path(&self) -> Vec<&str> {
        self.organs.iter().map(|o| o.id.as_str()).collect()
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
            parameters: vec![("margin".into(), "1.5".into())],
            frame_transform: None,
            body_volumes_mm3: Vec::new(),
            modified: false,
        }
    }

    fn organ(id: &str, last: bool) -> TractOrgan {
        TractOrgan {
            id: id.into(),
            name: id.into(),
            elements: vec!["FJ1".into(), "FJ2".into()],
            concept: "FMA1".into(),
            centreline: vec![[0.0; 3], [1.0, 0.0, 0.0]],
            joins: vec![0.5],
            gap_to_next: if last { None } else { Some(0.2) },
            welded_vertices: 3,
            volume: 10.0,
            stated_volume: 9.8,
            weights: "Cotangent".into(),
            split_levels: 0,
        }
    }

    fn file() -> TractFile {
        TractFile {
            version: 1,
            name: "test".into(),
            units: "mm".into(),
            mesh_file: "t.svfmesh".into(),
            organs: vec![organ("a", false), organ("b", true)],
            branches: vec![TractBranch {
                id: "x".into(),
                name: "x".into(),
                elements: vec!["FJ3".into()],
                concept: "FMA3".into(),
                attached_to: "b".into(),
                welded_vertices: 0,
                volume: 1.0,
                stated_volume: 1.0,
            }],
            provenance: provenance(),
        }
    }

    #[test]
    fn round_trips_through_ron() {
        let f = file();
        let text = f.to_ron().unwrap();
        assert!(text.starts_with("Tract("), "{}", &text[..40]);
        assert_eq!(TractFile::from_ron(&text).unwrap(), f);
        assert_eq!(f.path(), ["a", "b"]);
    }

    #[test]
    fn validation_names_the_problem() {
        let mut f = file();
        f.organs[1].id = "a".into();
        assert!(f.validate().unwrap_err().contains("'a' is used twice"));
        let mut f = file();
        f.organs[0].gap_to_next = None;
        assert!(f.validate().unwrap_err().contains("only the last organ"));
        let mut f = file();
        f.organs[0].centreline.pop();
        assert!(f.validate().unwrap_err().contains("two finite centreline points"));
        let mut f = file();
        f.organs[0].joins.clear();
        assert!(f.validate().unwrap_err().contains("one join"));
        let mut f = file();
        f.branches[0].attached_to = "nowhere".into();
        assert!(f.validate().unwrap_err().contains("not on the path"));
    }
}
