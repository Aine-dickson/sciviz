//! The committed digestive tract fixture (`docs/digestive-adaptation.md`, B4): written by
//! `examples/digestive_adapt.rs` from BodyParts3D, checked here without the dataset.

use svf_core::{centreline::winding_number, structure_mesh::MeshContainer, tract::TractFile};

fn load() -> (TractFile, MeshContainer) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/structures");
    let tract = TractFile::from_ron(&std::fs::read_to_string(dir.join("digestive-bp3d.tract.ron")).unwrap()).unwrap();
    let bytes = std::fs::read(dir.join(&tract.mesh_file)).unwrap();
    (tract, MeshContainer::from_bytes(&bytes).unwrap())
}

#[test]
fn the_path_runs_mouth_end_to_rectum_through_the_small_intestine_sections() {
    let (tract, _) = load();
    assert_eq!(
        tract.path(),
        [
            "oesophagus", "stomach", "duodenum", "proximal-jejunum", "middle-jejunum", "distal-jejunum",
            "proximal-ileum", "middle-ileum", "distal-ileum", "caecum", "ascending-colon", "transverse-colon",
            "descending-colon", "rectum"
        ]
    );
    let chunks: usize = tract.organs.iter().filter(|o| o.elements.len() > 1).map(|o| o.elements.len()).sum();
    assert_eq!(chunks, 54, "55 small-intestine chunks, of which FJ2599 is the caecum");
    assert_eq!(tract.branches.len(), 1);
    assert_eq!(tract.branches[0].attached_to, "caecum");
    assert_eq!(tract.units, "mm");
    assert!(tract.provenance.modified && tract.provenance.licence.contains("CC BY-SA"));
}

#[test]
fn every_body_is_closed_and_named_for_an_organ_or_branch() {
    let (tract, mesh) = load();
    let ids: Vec<&str> = tract.organs.iter().map(|o| o.id.as_str()).chain(tract.branches.iter().map(|b| b.id.as_str())).collect();
    let names: Vec<&str> = mesh.bodies.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ids);
    mesh.validate().unwrap();
}

#[test]
fn joins_and_gaps_are_small_and_volumes_near_the_stated_ones() {
    let (tract, _) = load();
    for o in &tract.organs {
        // The worst small-intestine join is 1.52 mm (design section 1).
        assert!(o.joins.iter().all(|&g| g <= 1.6), "{}: a join over 1.6 mm: {:?}", o.id, o.joins);
        assert!(o.gap_to_next.is_none_or(|g| g < 3.0), "{}: gap to the next organ {:?}", o.id, o.gap_to_next);
        let diff = (o.volume - o.stated_volume) / o.stated_volume;
        assert!((0.0..0.09).contains(&diff), "{}: volume {} vs stated {}", o.id, o.volume, o.stated_volume);
    }
}

#[test]
fn every_inner_centreline_point_is_inside_its_organ() {
    let (tract, mesh) = load();
    for o in &tract.organs {
        let body = mesh.body(&o.id).unwrap();
        for (i, &q) in o.centreline[1..o.centreline.len() - 1].iter().enumerate() {
            let w = winding_number(&body.points, &body.triangles, q);
            assert!(w > 0.5, "{} point {}: winding {w:.3}", o.id, i + 1);
        }
        // Consecutive organs meet: one's end is within a few millimetres of the next one's start.
        if let Some(next) = tract.organs.iter().skip_while(|x| x.id != o.id).nth(1) {
            let (a, b) = (o.centreline.last().unwrap(), next.centreline[0]);
            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            assert!(d < 5.0, "{} to {}: the centrelines are {d:.1} mm apart", o.id, next.id);
        }
    }
}
