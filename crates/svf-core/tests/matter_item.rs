//! The matter kit's item (docs/particle-view.md): a glass of water and a zoom into the molecules. The kit's rule is
//! checked on the compiled output: molecules are shown, and move, exactly while the camera is in the zoom box.

use std::collections::HashMap;

use svf_core::chemistry_library::{H_O_H_DEG, O_H};
use svf_core::item::{compile_str, CompiledItem};
use svf_core::kits::matter::{magnification, mm_per_angstrom, molecule_count, ZOOM_FACTOR, ZOOM_S};

const ITEM: &str = include_str!("../../../fixtures/items/water-molecules.item.ron");

fn item() -> CompiledItem {
    compile_str(ITEM).expect("the water item compiles")
}

fn assert_closed(indices: &[u32]) {
    let mut directed: HashMap<(u32, u32), usize> = HashMap::new();
    for t in indices.chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *directed.entry((a, b)).or_default() += 1;
        }
    }
    for (&(a, b), &n) in &directed {
        assert_eq!(n, 1, "directed edge ({a},{b}) used {n} times");
        assert_eq!(directed.get(&(b, a)), Some(&1), "edge ({a},{b}) has no opposite edge");
    }
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn beat(c: &CompiledItem, id: &str) -> (f64, f64) {
    let b = c.structure.timelines()[0].beats().iter().find(|b| b.beat == id).unwrap_or_else(|| panic!("no beat {id}"));
    (b.start, b.end)
}

fn pose(c: &CompiledItem, t: f64) -> svf_core::structure_animation::Pose {
    c.structure.timelines()[0].pose_at(t)
}

#[test]
fn the_molecules_are_shown_while_the_camera_is_in_the_box_and_only_then() {
    let c = item();
    let (zoom_in, _) = beat(&c, "zoom-in");
    let (zoom_out, _) = beat(&c, "zoom-out");
    let duration = c.structure.timelines()[0].duration();
    let mut t = 0.0;
    while t <= duration {
        let shown = !pose(&c, t).particles.is_empty();
        let expected = (zoom_in + 0.55 * ZOOM_S..zoom_out + 0.45 * ZOOM_S).contains(&t);
        if (t - (zoom_in + 0.55 * ZOOM_S)).abs() > 0.06 && (t - (zoom_out + 0.45 * ZOOM_S)).abs() > 0.06 {
            assert_eq!(shown, expected, "at {t:.1} s");
        }
        t += 0.1;
    }
}

#[test]
fn every_molecule_is_water_at_the_library_shape_in_the_density_of_the_liquid() {
    let c = item();
    let (inside, _) = beat(&c, "moving");
    let p = pose(&c, inside + 3.0);
    let group = &p.particles[0];
    assert_eq!(group.positions.len(), molecule_count());
    assert_eq!(molecule_count(), 112, "33.3 per cubic nanometre in 1.5 nm cubed");
    let m = group.molecule.expect("molecules");
    let scale = mm_per_angstrom();
    assert!((m.bond_length - O_H * scale).abs() < 1e-12);
    assert!((m.angle_deg - H_O_H_DEG).abs() < 1e-12);
    for i in 0..group.positions.len() {
        let [a, b] = m.end_offsets(i);
        assert!((dist(a, [0.0; 3]) - O_H * scale).abs() < 1e-9);
        assert!((dist(b, [0.0; 3]) - O_H * scale).abs() < 1e-9);
        let angle = ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (dist(a, [0.0; 3]) * dist(b, [0.0; 3]))).acos().to_degrees();
        assert!((angle - H_O_H_DEG).abs() < 1e-6, "{angle}");
    }
    assert!((magnification() - 1.333e6).abs() < 1e4);
}

#[test]
fn the_molecules_never_stop_moving_never_overlap_their_centres_and_stay_in_the_box() {
    let c = item();
    let (from, to) = (beat(&c, "molecules").0, beat(&c, "moving").1);
    let gap = 2.4 * mm_per_angstrom();
    let (mut t, mut previous) = (from, pose(&c, from).particles[0].positions.clone());
    while t < to {
        t += 0.5;
        let p = pose(&c, t);
        let now = &p.particles[0].positions;
        let moved = now.iter().zip(&previous).filter(|(a, b)| dist(**a, **b) > 1e-9).count();
        assert!(moved > now.len() / 2, "only {moved} of {} moved in half a second at {t:.1} s", now.len());
        for (i, a) in now.iter().enumerate() {
            assert!((0.0..=2.0).contains(&(a[0] + 1.0)) && (44.0..=46.0).contains(&a[1]) && (-1.0..=1.0).contains(&a[2]), "{a:?}");
            assert!(now[..i].iter().all(|b| dist(*a, *b) >= gap - 1e-9), "centres closer than {gap} at {t:.1} s");
        }
        previous = now.clone();
    }
}

#[test]
fn the_camera_flies_to_the_box_and_back_and_the_glass_fades_out_and_in() {
    let c = item();
    let (zoom_in, _) = beat(&c, "zoom-in");
    let (zoom_out, _) = beat(&c, "zoom-out");
    let cam = |t: f64| pose(&c, t).camera.expect("camera");
    assert_eq!(cam(0.0).zoom, 1.0);
    assert!(cam(0.0).target.is_some());
    // Mid-flight it is between, at the end it has arrived; the zoom stays inside the Explorer's limit of 100.
    assert!(cam(zoom_in + ZOOM_S / 2.0).zoom > 1.0 && cam(zoom_in + ZOOM_S / 2.0).zoom < ZOOM_FACTOR);
    let arrived = cam(zoom_in + ZOOM_S);
    assert!((arrived.zoom - ZOOM_FACTOR).abs() < 1e-9 && ZOOM_FACTOR <= 100.0);
    assert_eq!(arrived.target, Some([0.0, 45.0, 0.0]));
    let home = cam(zoom_out + ZOOM_S);
    assert!((home.zoom - 1.0).abs() < 1e-9);
    // The glass and water: drawn at the start, gone when inside, back at the end.
    let drawn = |t: f64, part: &str| {
        let s = &c.structure;
        let i = s.parts().iter().position(|p| p.id() == part).unwrap();
        {
            let pp = &pose(&c, t).parts[i];
            if pp.shown { pp.opacity } else { 0.0 }
        }
    };
    for part in ["glass-wall", "glass-water"] {
        assert!(drawn(0.0, part) > 0.1, "{part} at the start");
        assert!(drawn(zoom_in + ZOOM_S + 0.1, part) < 1e-9, "{part} inside");
        assert!(drawn(zoom_out + ZOOM_S + 0.1, part) > 0.1, "{part} at the end");
    }
}

#[test]
fn the_rules_refuse_misuse_with_a_reason() {
    let bad = |from: &str, to: &str| compile_str(&ITEM.replace(from, to)).unwrap_err().to_string();
    // Zooming in twice, out without being in, an unknown glass, a zoom in the very first beat.
    assert!(bad("do: [ZoomOut(\"glass\")]", "do: [ZoomIn(\"glass\")]").contains("already in"));
    assert!(bad("do: [ZoomIn(\"glass\")]", "do: [ZoomOut(\"glass\")]").contains("not in the zoom box"));
    assert!(bad("ZoomIn(\"glass\")", "ZoomIn(\"cup\")").contains("not a glass"));
    assert!(bad("label: [\"glass.wall\", \"glass.water\"]),", "label: [\"glass.wall\"], do: [ZoomIn(\"glass\")]),").contains("beat before"));
    assert!(bad("label: [\"glass.zoom-box\"],", "label: [\"glass.lid\"],").contains("unknown name"));
}

#[test]
fn every_drawn_frame_is_closed_the_key_names_both_atoms_and_the_box_is_hidden_until_the_zoom() {
    let c = item();
    let s = &c.structure;
    let duration = s.timelines()[0].duration();
    let (zoom_in, _) = beat(&c, "zoom-in");
    let box_index = s.parts().iter().position(|p| p.id() == "glass-zoom-box").unwrap();
    let mut t = 0.0;
    while t <= duration {
        let p = pose(&c, t);
        let visible: Vec<usize> = (0..s.parts().len())
            .filter(|&i| p.parts[i].shown && p.parts[i].opacity > 0.0)
            .collect();
        let drawn = s.build_geometry_for(&visible).unwrap().apply_pose(&p).with_particles(&p.particles);
        assert_closed(drawn.mesh().indices());
        if t < zoom_in - 0.05 {
            assert!(!p.parts[box_index].shown, "the box is hidden before the zoom, at {t:.1} s");
        }
        let texts: Vec<&str> = p.key.iter().map(|k| k.text.as_str()).collect();
        if p.particles.is_empty() {
            assert!(texts.is_empty(), "no key without molecules at {t:.1} s: {texts:?}");
        } else {
            assert!(texts.iter().any(|x| x.contains("Oxygen")) && texts.iter().any(|x| x.contains("Hydrogen")), "{texts:?}");
        }
        t += 1.0;
    }
}

#[test]
fn the_file_header_states_the_magnification_and_the_fidelity_is_recorded() {
    let c = item();
    let notes = c.notes.join(" ");
    assert!(notes.contains("1.3 million times"), "{notes}");
    assert!(notes.contains("not a simulation"), "{notes}");
    assert!(c.fidelity.iter().any(|(id, _)| id == "glass-water"));
}
