//! The heartbeat item (`docs/svf-prismal-integration.md`): one cycle that ends as it began, so that a host can play it
//! again and again at any speed. The cycle is checked as a cycle (the last picture equals the first), the order of the
//! squeezes, where the blood is, and the host's wrapped time.

use svf_core::item::{compile_str_with, CompiledItem};
use svf_core::kits::circulation::CARDIAC_CYCLE_S;
use svf_core::structure_animation::{Pose, CYCLE_EDGE_S};

fn read(name: &str) -> Result<Vec<u8>, String> {
    let plain = std::path::Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return Err("the file name must be a plain relative path".to_owned());
    }
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/items").join(name)).map_err(|e| e.to_string())
}

fn item() -> CompiledItem {
    compile_str_with(&String::from_utf8(read("heartbeat.item.ron").unwrap()).unwrap(), &read).expect("the heartbeat item compiles")
}

/// Everything a picture shows, without the instant it was made for.
fn same_picture(a: &Pose, b: &Pose) -> bool {
    a.parts == b.parts && a.camera == b.camera && a.caption == b.caption && a.particles == b.particles && a.labels == b.labels && a.key == b.key
}

#[test]
fn the_item_is_one_repeating_cycle_of_the_stated_length() {
    let item = item();
    let timeline = &item.structure.timelines()[0];
    assert!(timeline.repeats());
    assert!((timeline.duration() - CARDIAC_CYCLE_S).abs() < 1e-9, "duration {}", timeline.duration());
}

#[test]
fn the_end_of_the_cycle_is_the_picture_its_start_began_with() {
    let item = item();
    let t = &item.structure.timelines()[0];
    let start = t.pose_at(CYCLE_EDGE_S);
    let end = t.pose_at(CARDIAC_CYCLE_S - CYCLE_EDGE_S);
    assert!(same_picture(&start, &end), "the cycle does not close");
    // A cycle that did nothing would close too: the middle is not that picture.
    assert!(!same_picture(&start, &t.pose_at(1.0)), "nothing happens inside the cycle");
    assert!(start.particles.is_empty() && start.caption.is_some(), "a beat starts at rest, with its caption");
}

#[test]
fn the_atria_squeeze_then_the_ventricles_and_both_sides_together() {
    let item = item();
    let t = &item.structure.timelines()[0];
    let scale = |pose: &Pose, id: &str| pose.parts[item.structure.part_index(id).unwrap()].scale;
    // Atria: 0.1 s to 0.6 s, the most squeezed at 0.35 s. Ventricles: 0.6 s to 1.4 s, the most squeezed at 1.0 s.
    let atrial = t.pose_at(0.35);
    let ventricular = t.pose_at(1.0);
    for atrium in ["ra", "la"] {
        assert!(scale(&atrial, atrium) < 0.95 && scale(&ventricular, atrium) > 0.999, "{atrium}: squeezes with the atria, not the ventricles");
    }
    for ventricle in ["rv", "lv"] {
        assert!(scale(&ventricular, ventricle) < 0.9 && scale(&atrial, ventricle) > 0.999, "{ventricle}: squeezes with the ventricles, not the atria");
    }
    for (a, b) in [("ra", "la"), ("rv", "lv")] {
        assert!((scale(&atrial, a) - scale(&atrial, b)).abs() < 1e-9 && (scale(&ventricular, a) - scale(&ventricular, b)).abs() < 1e-9, "{a} and {b} beat together");
    }
}

#[test]
fn blood_is_in_the_chamber_that_squeezes_and_has_the_colour_of_its_side() {
    let item = item();
    let t = &item.structure.timelines()[0];
    let ids = |time: f64| t.pose_at(time).particles.iter().map(|g| g.id.clone()).collect::<Vec<_>>();
    // Each stage runs a packet along its own passage; the ids carry side (0 right, 1 left) and stage (0 atrium, 1 ventricle, 2 artery).
    let has = |ids: &[String], suffix: &str| ids.iter().any(|i| i.ends_with(suffix));
    let atria = ids(0.35);
    assert!(has(&atria, "-0-0") && has(&atria, "-1-0") && !has(&atria, "-0-1") && !has(&atria, "-0-2"), "{atria:?}");
    let ventricles = ids(1.0);
    assert!(has(&ventricles, "-0-1") && has(&ventricles, "-1-1") && !has(&ventricles, "-0-0"), "{ventricles:?}");
    let ejection = ids(1.6);
    assert!(has(&ejection, "-0-2") && has(&ejection, "-1-2") && !has(&ejection, "-0-1"), "{ejection:?}");
    let pose = t.pose_at(1.6);
    let colour_of = |suffix: &str| pose.particles.iter().find(|g| g.id.ends_with(suffix)).map(|g| g.colour).unwrap();
    let (right, left) = (colour_of("-0-2"), colour_of("-1-2"));
    assert!(right[2] > right[0], "the right side carries oxygen-poor (blue) blood: {right:?}");
    assert!(left[0] > left[2], "the left side carries oxygen-rich (red) blood: {left:?}");
}

#[test]
fn the_host_time_wraps_into_the_cycle_and_stays_off_its_ends() {
    let item = item();
    let t = &item.structure.timelines()[0];
    for time in [0.0, 0.5, 1.7, CARDIAC_CYCLE_S, 7.3, 1000.0] {
        let w = t.wrap_cycle_time(time);
        assert!((CYCLE_EDGE_S..=CARDIAC_CYCLE_S - CYCLE_EDGE_S).contains(&w), "{time} wrapped to {w}");
    }
    assert!((t.wrap_cycle_time(1.25) - t.wrap_cycle_time(1.25 + 4.0 * CARDIAC_CYCLE_S)).abs() < 1e-9);
    assert!((t.wrap_cycle_time(2.0) - 2.0).abs() < 1e-12);
    assert!((t.wrap_cycle_time(-1.0) - (CARDIAC_CYCLE_S - 1.0)).abs() < 1e-9, "negative time wraps too");
    assert!(t.wrap_cycle_time(f64::NAN).is_finite());
}

#[test]
fn an_item_that_does_not_repeat_clamps_instead() {
    let text = String::from_utf8(read("breathing-circulation.item.ron").unwrap()).unwrap();
    let plain = compile_str_with(&text, &read).unwrap();
    let t = &plain.structure.timelines()[0];
    assert!(!t.repeats());
    assert!((t.wrap_cycle_time(t.duration() + 50.0) - t.duration()).abs() < 1e-12);
    assert!(t.wrap_cycle_time(-3.0).abs() < 1e-12);
}
