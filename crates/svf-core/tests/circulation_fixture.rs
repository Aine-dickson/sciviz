//! The committed circulation fixture (`docs/circulation-adaptation.md`, D6): written by `examples/circulation_write.rs`
//! from BodyParts3D and the fitted HRA lungs, checked here without the datasets.

use svf_core::{
    centreline::winding_number,
    circulation::{BloodState, CirculationFile, Network, Step},
    structure_mesh::MeshContainer,
};

fn load() -> (CirculationFile, MeshContainer) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/items");
    let file = CirculationFile::from_ron(&std::fs::read_to_string(dir.join("circulation.circulation.ron")).unwrap()).unwrap();
    let bytes = std::fs::read(dir.join(&file.mesh_file)).unwrap();
    (file, MeshContainer::from_bytes(&bytes).unwrap())
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn every_segment_and_context_body_is_in_the_container_and_nothing_else() {
    let (file, mesh) = load();
    mesh.validate().unwrap();
    let mut expected: Vec<&str> = file.segments.iter().map(|s| s.id.as_str()).chain(file.context.iter().map(|c| c.id.as_str())).collect();
    let mut names: Vec<&str> = mesh.bodies.iter().map(|b| b.name.as_str()).collect();
    expected.sort_unstable();
    names.sort_unstable();
    assert_eq!(names, expected);
    assert_eq!((file.segments.len(), file.context.len()), (20, 44));
    assert!(file.context.iter().any(|c| c.id == "right-lung" && c.source == "HRA" && c.note.contains("different man")));
    assert!(file.provenance.modified && file.provenance.attribution.contains("Browne and Schlehlein"));
    assert_eq!(file.units, "mm");
}

#[test]
fn the_blood_state_follows_the_data_and_flips_only_at_the_two_exchanges() {
    let (file, _) = load();
    let state = |id: &str| file.segments.iter().find(|s| s.id == id).unwrap().state;
    assert_eq!(state("rv"), Some(BloodState::OxygenPoor));
    assert_eq!(state("right-pulmonary-artery"), Some(BloodState::OxygenPoor));
    assert_eq!(state("left-inferior-pulmonary-vein"), Some(BloodState::OxygenRich));
    assert_eq!(state("lv"), Some(BloodState::OxygenRich));
    assert_eq!(state("descending-aorta"), Some(BloodState::OxygenRich));
    assert_eq!(state("svc"), Some(BloodState::OxygenPoor));
    assert_eq!(state("trachea"), None);
    assert_eq!(file.exchanges.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["lungs", "body"]);
    assert!(file.exchanges.iter().all(|e| e.note.contains("not drawn from data")));
}

#[test]
fn the_figure_of_eight_is_one_lap_through_both_exchanges_and_a_shortcut_is_refused() {
    let (file, _) = load();
    let lap = ids(&["ra", "rv", "pulmonary-trunk", "left-pulmonary-artery", "left-superior-pulmonary-vein", "la", "lv", "ascending-aorta", "aortic-arch", "descending-aorta", "ivc-lower", "ivc-upper", "ra"]);
    let steps = file.route(Network::Blood, &lap).unwrap();
    assert_eq!(steps.iter().filter(|s| matches!(s, Step::Exchange(_))).count(), 2);
    assert_eq!(steps.len(), 12 + 2);
    assert!(file.route(Network::Blood, &ids(&["rv", "la"])).unwrap_err().contains("not linked"));
    assert_eq!(file.route(Network::Air, &ids(&["trachea", "right-main-bronchus"])).unwrap().len(), 2);
    assert!(file.route(Network::Air, &ids(&["trachea", "rv"])).is_err());
}

#[test]
fn every_inner_centreline_point_is_inside_its_body() {
    let (file, mesh) = load();
    for p in &file.passages {
        let body = mesh.body(&p.segment).unwrap();
        for (i, &q) in p.centreline[1..p.centreline.len() - 1].iter().enumerate() {
            let w = winding_number(&body.points, &body.triangles, q);
            assert!(w > 0.5, "{} (from {:?}) point {}: winding {w:.3}", p.segment, p.from, i + 1);
        }
    }
}

#[test]
fn the_frame_puts_the_heart_on_the_left_the_head_up_and_the_front_forward() {
    let (file, mesh) = load();
    let centre = |id: &str| {
        let b = mesh.body(id).unwrap();
        let n = b.points.len() as f64;
        b.points.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n])
    };
    assert!(centre("lv")[0] > centre("ra")[0] + 20.0, "the left ventricle is on the patient's left (+X)");
    assert!(centre("trachea")[1] > centre("lv")[1] + 40.0, "the trachea is above the heart (+Y up)");
    assert!(centre("body-of-sternum")[2] > centre("descending-aorta")[2] + 30.0, "the sternum is in front (+Z)");
    assert!(file.provenance.frame_transform.is_some());
}

#[test]
fn closed_volumes_are_near_the_stated_ones_and_the_lungs_fill_the_chest() {
    let (file, _) = load();
    for s in &file.segments {
        let stated = s.stated_volume.unwrap();
        assert!(((s.volume - stated) / stated).abs() < 0.05, "{}: volume {} vs stated {stated}", s.id, s.volume);
    }
    for id in ["right-lung", "left-lung"] {
        let v = file.context.iter().find(|c| c.id == id).unwrap().volume / 1000.0;
        // The lungs fill this man's chest as drawn (circulation_adapt measures it at 4.3 litres with the heart), so each
        // is about a litre, not the 1.5 to 3.5 litres of the first fit, which bulged out of the ribs.
        assert!((750.0..2000.0).contains(&v), "{id}: {v} cm3");
    }
}
