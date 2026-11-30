//! The circulation kit (`docs/circulation-adaptation.md`, B5). Its rules are checked on the compiled output: blood
//! passes only along the file's links, takes its colour from the segment's state, and pauses at an exchange; a breath
//! goes in only from rest; the authored thorax is full inspiration and rest is derived from it.

use svf_core::centreline::winding_number;
use svf_core::circulation::{BloodState, CirculationFile};
use svf_core::item::{compile_str_with, CompiledItem, ItemError, Level};
use svf_core::kits::circulation::{rib_hinge, AIR_SPEED_MM_S, BLOOD_SPEED_MM_S, BREATH_S, DIAPHRAGM_MM, EXCHANGE_S, REST_LUNG_SCALE, RIB_TURN_DEG};
use svf_core::structure::{Geometry, Structure};
use svf_core::structure_animation::{ActionDocument, Pose};
use svf_core::structure_mesh::MeshContainer;

const LATERAL_MM: f64 = 2.5;

fn folder() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/items")
}

fn read(name: &str) -> Result<Vec<u8>, String> {
    let plain = std::path::Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return Err("the file name must be a plain relative path".to_owned());
    }
    std::fs::read(folder().join(name)).map_err(|e| e.to_string())
}

fn file() -> CirculationFile {
    CirculationFile::from_ron(&String::from_utf8(read("circulation.circulation.ron").unwrap()).unwrap()).unwrap()
}

fn container() -> MeshContainer {
    MeshContainer::from_bytes(&read("circulation-bp3d.svfmesh").unwrap()).unwrap()
}

fn compile(story: &str) -> Result<CompiledItem, ItemError> {
    let text = format!(
        "Item(id: \"c\", title: \"t\", subject: Biology, idea: \"i\", reference: \"r\", \
         objects: [Circulation(id: \"body\", file: \"circulation.circulation.ron\")], story: [{story}])"
    );
    compile_str_with(&text, &read)
}

fn one_beat(verbs: &str) -> Result<CompiledItem, ItemError> {
    compile(&format!("Beat(say: \"Something happens here.\", do: [{verbs}])"))
}

fn error_of(verbs: &str) -> String {
    match one_beat(verbs) {
        Ok(_) => panic!("{verbs} should be refused"),
        Err(e) => e.to_string(),
    }
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn length(line: &[[f64; 3]]) -> f64 {
    line.windows(2).map(|w| dist(w[0], w[1])).sum()
}

fn to_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2).clamp(0.0, 1.0);
    dist(p, [a[0] + t * ab[0], a[1] + t * ab[1], a[2] + t * ab[2]])
}

fn to_line(p: [f64; 3], line: &[[f64; 3]]) -> f64 {
    line.windows(2).map(|w| to_segment(p, w[0], w[1])).fold(f64::INFINITY, f64::min)
}

/// Every flow of the item: id, start (absolute), seconds, colour, path.
type FlowRow = (String, f64, f64, (f64, f64, f64), Vec<[f64; 3]>);

fn flows(item: &CompiledItem) -> Vec<FlowRow> {
    let mut out = Vec::new();
    let mut start = 0.0;
    for beat in &item.document.timelines[0].scenes[0].beats {
        for a in &beat.actions {
            if let ActionDocument::Flow { id, at_s, for_s, colour, path, .. } = a {
                out.push((id.clone(), start + at_s, *for_s, *colour, path.iter().map(|p| [p.0, p.1, p.2]).collect()));
            }
        }
        start += beat.length_s.unwrap();
    }
    out
}

#[test]
fn every_segment_and_body_is_a_part_with_fidelity_and_the_lungs_say_they_are_from_another_man() {
    let item = one_beat("Breathe(In)").unwrap();
    let f = file();
    for s in &f.segments {
        let part = item.structure.parts().iter().find(|p| p.id() == s.id).unwrap_or_else(|| panic!("{} is a part", s.id));
        assert!(matches!(part.geometry(), Some(Geometry::Mesh { body, .. }) if *body == s.id));
        assert!(part.description().len() > 30, "{}", s.id);
        let (_, fid) = item.fidelity.iter().find(|(id, _)| *id == s.id).unwrap();
        assert_eq!((fid.form, fid.behaviour, fid.appearance), (Level::F3, Level::F1, Level::F1), "{}", s.id);
        assert!(item.names.get(&s.id).unwrap().label.is_some());
    }
    for c in &f.context {
        assert!(item.structure.parts().iter().any(|p| p.id() == c.id), "{} is a part", c.id);
    }
    let (_, lung) = item.fidelity.iter().find(|(id, _)| id == "right-lung").unwrap();
    assert_eq!(lung.form, Level::F2);
    assert!(lung.source.contains("different man") && lung.source.contains("HRA"), "{}", lung.source);
    let (_, rib) = item.fidelity.iter().find(|(id, _)| id == "left-fifth-rib").unwrap();
    assert_eq!((rib.form, rib.behaviour), (Level::F3, Level::F1));
    let (_, dia) = item.fidelity.iter().find(|(id, _)| id == "diaphragm").unwrap();
    assert_eq!(dia.behaviour, Level::F0);
    assert!(item.notes.iter().any(|n| n.contains("different man")) && item.notes.iter().any(|n| n.contains("not in the data")));
    // The compiled file reads back with its meshes.
    Structure::from_ron_with(&item.to_ron(), &read).expect("the compiled file parses and validates with its mesh");
}

#[test]
fn blood_takes_its_colour_from_each_segments_state_and_the_exchanges_pause_with_a_key() {
    let lap = "[\"ra\", \"rv\", \"pulmonary-trunk\", \"right-pulmonary-artery\", \"right-superior-pulmonary-vein\", \"la\", \"lv\", \"ascending-aorta\", \"aortic-arch\", \"descending-aorta\", \"svc\", \"ra\"]";
    let item = one_beat(&format!("Flow(food: \"blood\", along: {lap})")).unwrap();
    let f = file();
    let fl = flows(&item);
    assert_eq!(fl.len(), 11, "one flow for each segment of the lap");
    let mut clock = 0.0;
    let mut pauses = 0;
    for (id, at, for_s, colour, path) in &fl {
        let seg = f.segments.iter().find(|s| id.contains(&format!("-{}-", s.id))).unwrap_or_else(|| panic!("{id}"));
        let rich = seg.state == Some(BloodState::OxygenRich);
        assert!(if rich { colour.0 > colour.2 } else { colour.2 > colour.0 }, "{id}: red when rich, blue when poor");
        assert!((for_s - length(path) / BLOOD_SPEED_MM_S).abs() < 1e-9);
        if (at - clock).abs() > 1e-9 {
            assert!((at - clock - EXCHANGE_S).abs() < 1e-9, "{id} starts after the pause: {at} vs {clock}");
            pauses += 1;
        }
        clock = at + for_s;
    }
    assert_eq!(pauses, 2, "the lap crosses both exchanges");
    let t = &item.structure.timelines()[0];
    // Both exchanges are named in the key as not drawn from data.
    let mut seen: Vec<String> = Vec::new();
    for step in 0..((t.duration() * 10.0) as u32) {
        for k in t.pose_at(f64::from(step) * 0.1).key {
            if k.text.contains("not drawn from data") && !seen.contains(&k.text) {
                seen.push(k.text);
            }
        }
    }
    assert_eq!(seen, ["Lung capillaries (not drawn from data)", "Body capillaries (not drawn from data)"]);
}

#[test]
fn blood_is_always_inside_its_pipe_and_the_segments_come_in_lap_order() {
    let item = one_beat("Flow(food: \"blood\", along: [\"svc\", \"ra\", \"rv\", \"pulmonary-trunk\", \"left-pulmonary-artery\"])").unwrap();
    let f = file();
    let t = &item.structure.timelines()[0];
    let mut first_seen: Vec<String> = Vec::new();
    for step in 0..=((t.duration() * 5.0) as u32) {
        let pose = t.pose_at(f64::from(step) * 0.2);
        for g in pose.particles.iter().filter(|g| g.id.starts_with("blood-")) {
            let seg = f.segments.iter().find(|s| g.id.contains(&format!("-{}-", s.id))).unwrap();
            let passage = f.passages.iter().find(|p| p.segment == seg.id).unwrap();
            for p in &g.positions {
                assert!(to_line(*p, &passage.centreline) <= LATERAL_MM + 1e-6, "{} at {}", g.id, f64::from(step) * 0.2);
            }
            if !first_seen.contains(&seg.id) {
                first_seen.push(seg.id.clone());
            }
        }
    }
    assert_eq!(first_seen, ["svc", "ra", "rv", "pulmonary-trunk", "left-pulmonary-artery"]);
}

#[test]
fn a_flow_that_skips_reverses_or_misnames_a_segment_is_refused_with_the_names() {
    let skip = error_of("Flow(food: \"blood\", along: [\"rv\", \"la\"])");
    assert!(skip.contains("'rv' to 'la'") && skip.contains("not linked") && skip.contains("after 'rv' comes 'pulmonary-trunk'"), "{skip}");
    let back = error_of("Flow(food: \"blood\", along: [\"rv\", \"ra\"])");
    assert!(back.contains("'rv' to 'ra'"), "{back}");
    let twice = error_of("Flow(food: \"blood\", along: [\"svc\", \"ra\", \"rv\", \"ra\"])");
    assert!(twice.contains("appears twice") || twice.contains("not linked"), "{twice}");
    let ambiguous = error_of("Flow(food: \"blood\", along: [\"ra\", \"rv\"])");
    assert!(ambiguous.contains("more than one path through 'ra'") && ambiguous.contains("closed lap"), "{ambiguous}");
    let wrong_network = error_of("Flow(food: \"air\", along: [\"trachea\", \"rv\"])");
    assert!(wrong_network.contains("'rv' is in the Blood network"), "{wrong_network}");
    let nothing = error_of("Flow(food: \"blood\", along: [])");
    assert!(nothing.contains("at least one segment"), "{nothing}");
    let soup = error_of("Flow(food: \"soup\", along: [\"ra\"])");
    assert!(soup.contains("'soup' is not a flow") && soup.contains("blood, air"), "{soup}");
    // The right way round compiles, with an exchange in the middle.
    one_beat("Flow(food: \"blood\", along: [\"pulmonary-trunk\", \"left-pulmonary-artery\", \"left-superior-pulmonary-vein\", \"la\"])").expect("an exchange links an artery to a vein");
    one_beat("Flow(food: \"blood\", along: [\"svc\", \"ra\", \"rv\"])").expect("naming the neighbour settles the right atrium");
}

#[test]
fn a_breath_goes_in_only_from_rest_and_out_only_after_a_breath_in() {
    let again = compile("Beat(say: \"One breath in.\", do: [Breathe(In)]), Beat(say: \"And another breath in.\", do: [Breathe(In)])").unwrap_err().to_string();
    assert!(again.contains("already full"), "{again}");
    let out = error_of("Breathe(Out)");
    assert!(out.contains("at rest"), "{out}");
    compile("Beat(say: \"One breath in.\", do: [Breathe(In)]), Beat(say: \"And one breath out.\", do: [Breathe(Out)]), Beat(say: \"And in again.\", do: [Breathe(In)])").expect("in, out, in");
}

#[test]
fn the_story_starts_at_rest_a_breath_in_returns_to_the_authored_thorax_and_a_breath_out_to_rest() {
    let item = compile("Beat(say: \"At rest the lungs are small and the diaphragm is up.\"), Beat(say: \"Breathe in.\", do: [Breathe(In)]), Beat(say: \"Breathe out.\", do: [Breathe(Out)])").unwrap();
    let t = &item.structure.timelines()[0];
    let part = |name: &str| item.structure.part_index(name).unwrap();
    let beats = t.beats();
    let rest = t.pose_at(1.0);
    let full = t.pose_at(beats[1].start + BREATH_S + 0.5);
    let back = t.pose_at(beats[2].start + BREATH_S + 0.5);
    let c = container();
    for lung in ["right-lung", "left-lung"] {
        // At rest the lung is scaled about its box centre and lifted so that the top of its box stays put.
        let points = &c.body(lung).unwrap().points;
        let (lo, hi) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
        let lift = (1.0 - REST_LUNG_SCALE) * 0.5 * (hi - lo);
        assert!((rest.parts[part(lung)].offset[1] - lift).abs() < 1e-9 && rest.parts[part(lung)].offset[1] > 10.0, "{lung} is lifted at rest");
        assert!(full.parts[part(lung)].offset[1].abs() < 1e-9, "{lung} is where it was drawn when full");
        assert!((rest.parts[part(lung)].scale - REST_LUNG_SCALE).abs() < 1e-9, "{lung} at rest");
        assert!((full.parts[part(lung)].scale - 1.0).abs() < 1e-9, "{lung} full");
        assert!((back.parts[part(lung)].scale - REST_LUNG_SCALE).abs() < 1e-9, "{lung} back at rest");
    }
    assert!((rest.parts[part("diaphragm")].offset[1] - DIAPHRAGM_MM).abs() < 1e-9, "the diaphragm is up at rest");
    assert!(full.parts[part("diaphragm")].offset[1].abs() < 1e-9, "and at its authored place when full");
    assert!((back.parts[part("diaphragm")].offset[1] - DIAPHRAGM_MM).abs() < 1e-9);
    for rib in ["left-first-rib", "right-twelfth-rib"] {
        let turn = |p: &Pose| p.parts[part(rib)].turns.iter().map(|t| t.1).sum::<f64>();
        assert!((turn(&rest) + RIB_TURN_DEG).abs() < 1e-9, "{rib} is turned down at rest");
        assert!(turn(&full).abs() < 1e-9, "{rib} is at its authored angle when full");
        assert!((turn(&back) + RIB_TURN_DEG).abs() < 1e-9);
    }
    // Halfway through the breath in, the lungs are between the two sizes.
    let half = t.pose_at(beats[1].start + 0.5 * BREATH_S);
    let s = half.parts[part("left-lung")].scale;
    assert!(s > REST_LUNG_SCALE + 0.05 && s < 1.0 - 0.05, "{s}");
}

#[test]
fn every_rib_turns_about_the_line_through_its_ends_and_the_turn_lifts_it() {
    let f = file();
    let c = container();
    let ribs: Vec<&str> = f.context.iter().filter(|c| c.id.ends_with("-rib")).map(|c| c.id.as_str()).collect();
    assert_eq!(ribs.len(), 24);
    for id in &ribs {
        let points = &c.body(id).unwrap().points;
        let (hinge, axis) = rib_hinge(points);
        assert!((axis.iter().map(|v| v * v).sum::<f64>().sqrt() - 1.0).abs() < 1e-9, "{id}: unit axis");
        assert!(points.iter().any(|&p| dist(p, hinge) < 1e-9), "{id}: the hinge is a rib vertex");
        // The far end lies on the hinge line, and is the end nearer the front.
        let end = points.iter().copied().max_by(|a, b| dist(*a, hinge).total_cmp(&dist(*b, hinge))).unwrap();
        let far = dist(end, hinge);
        let on_line = [1.0, -1.0].map(|s| dist(end, [0, 1, 2].map(|k| hinge[k] + s * axis[k] * far))).into_iter().fold(f64::INFINITY, f64::min);
        assert!(on_line < 0.02 * far, "{id}: far end {on_line:.2} mm off the hinge line");
        assert!(hinge[2] <= end[2], "{id}: the hinge is the end nearer the spine");
        // A turn by the rib angle about that line raises the middle of the rib.
        let n = points.len() as f64;
        let mid = points.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n]);
        let rel = [mid[0] - hinge[0], mid[1] - hinge[1], mid[2] - hinge[2]];
        let (s, co) = RIB_TURN_DEG.to_radians().sin_cos();
        let kv = [axis[1] * rel[2] - axis[2] * rel[1], axis[2] * rel[0] - axis[0] * rel[2], axis[0] * rel[1] - axis[1] * rel[0]];
        let kd = axis[0] * rel[0] + axis[1] * rel[1] + axis[2] * rel[2];
        let turned = [0, 1, 2].map(|k| hinge[k] + rel[k] * co + kv[k] * s + axis[k] * kd * (1.0 - co));
        // Measured with this data: ribs 2 to 11 lift 1.4 to 2.8 mm for 6 degrees, the first rib 0.04 to 0.08 mm (it is
        // nearly fixed in a real chest too), the twelfth 0.8 mm. The lower ribs also swing out, the upper ones hardly.
        let lift = turned[1] - mid[1];
        let out = turned[0].abs() - mid[0].abs();
        assert!(lift > 0.0, "{id}: lifts by {lift:.2} mm");
        if !id.ends_with("first-rib") && !id.ends_with("twelfth-rib") {
            assert!(lift > 1.0, "{id}: lifts by {lift:.2} mm");
        }
        assert!(out > -0.3, "{id}: moves {out:.2} mm in");
    }
}

#[test]
fn a_breath_sends_air_down_the_airway_inside_its_tubes_and_into_the_lungs_and_up_again() {
    let item = compile("Beat(say: \"Breathe in.\", do: [Breathe(In)]), Beat(say: \"Breathe out.\", do: [Breathe(Out)])").unwrap();
    let f = file();
    let c = container();
    let t = &item.structure.timelines()[0];
    let beats = t.beats();
    let fl = flows(&item);
    assert!(fl.iter().all(|(_, _, for_s, _, path)| (for_s - length(path) / AIR_SPEED_MM_S).abs() < 1e-9));
    let trachea = f.passages.iter().find(|p| p.segment == "trachea" && p.to.as_deref() == Some("left-main-bronchus")).unwrap();
    // Going in, the trachea's flow comes first and runs the way the passage runs; going out it runs backwards, last.
    let air_in = fl.iter().find(|(id, ..)| id.starts_with("air-in-trachea-left")).unwrap();
    assert_eq!(air_in.4, trachea.centreline);
    assert!(air_in.1.abs() < 1e-9);
    let air_out = fl.iter().find(|(id, ..)| id.starts_with("air-out-trachea-left")).unwrap();
    assert_eq!(air_out.4, trachea.centreline.iter().rev().copied().collect::<Vec<_>>());
    let bronchus_out = fl.iter().find(|(id, ..)| id.starts_with("air-out-left-main-bronchus")).unwrap();
    assert!(bronchus_out.1 < air_out.1 && bronchus_out.1 >= beats[1].start, "out of the lung and up the bronchus before up the trachea");
    // Air in the trachea stays in its tube; air in a lung stays inside that lung at its resting size.
    for step in 0..=((t.duration() * 5.0) as u32) {
        let time = f64::from(step) * 0.2;
        for g in &t.pose_at(time).particles {
            if g.id.contains("trachea-left") {
                for p in &g.positions {
                    assert!(to_line(*p, &trachea.centreline) <= LATERAL_MM + 1e-6, "{} at {time}", g.id);
                }
            }
            if g.id.contains("-lung-") {
                let side = if g.id.starts_with("air-right") { "right-lung" } else { "left-lung" };
                let body = c.body(side).unwrap();
                let (lo, hi) = body.points.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(mut lo, mut hi), p| {
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                    (lo, hi)
                });
                // The lung at this moment: scaled about its box centre and lifted, between rest and full.
                let centre = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]));
                let pose = &t.pose_at(time).parts[item.structure.part_index(side).unwrap()];
                let now: Vec<[f64; 3]> = body.points.iter().map(|p| [0, 1, 2].map(|k| centre[k] + pose.scale * (p[k] - centre[k]) + pose.offset[k])).collect();
                let lift = (1.0 - REST_LUNG_SCALE) * (hi[1] - centre[1]);
                let rest: Vec<[f64; 3]> = body.points.iter().map(|p| [0, 1, 2].map(|k| centre[k] + REST_LUNG_SCALE * (p[k] - centre[k]) + if k == 1 { lift } else { 0.0 })).collect();
                for p in &g.positions {
                    assert!(winding_number(&now, &body.triangles, *p) > 0.5, "{} at {time} is outside the {side} as it is then", g.id);
                    assert!(winding_number(&rest, &body.triangles, *p) > 0.5, "{} at {time} is outside the resting {side}", g.id);
                }
            }
        }
    }
    // The breath in puts air in the lungs; the key names it.
    let during = t.pose_at(beats[0].start + 0.9 * BREATH_S);
    assert!(during.particles.iter().any(|g| g.id.contains("-lung-")) && during.key.iter().any(|k| k.text == "Air"));
}

#[test]
fn other_kits_cannot_be_mixed_in_and_a_missing_file_is_refused_in_words() {
    let mixed = "Item(id: \"c\", title: \"t\", subject: Biology, idea: \"i\", reference: \"r\", objects: [Circulation(id: \"body\", file: \"circulation.circulation.ron\"), Cell(id: \"cell\")], story: [Beat(say: \"Words here.\")])";
    assert!(compile_str_with(mixed, &read).unwrap_err().to_string().contains("cannot be mixed"));
    let clash = "Item(id: \"c\", title: \"t\", subject: Biology, idea: \"i\", reference: \"r\", objects: [Circulation(id: \"heart\", file: \"circulation.circulation.ron\")], story: [Beat(say: \"Words here.\")])";
    assert!(compile_str_with(clash, &read).unwrap_err().to_string().contains("clashes with a part id"));
    let tract_verb = "Item(id: \"c\", title: \"t\", subject: Biology, idea: \"i\", reference: \"r\", objects: [Tract(id: \"gut\", file: \"digestive-bp3d.tract.ron\")], story: [Beat(say: \"Words here.\", do: [Breathe(In)])])";
    assert!(compile_str_with(tract_verb, &read).unwrap_err().to_string().contains("not a biology verb"));
    let no_files = svf_core::item::compile_str("Item(id: \"c\", title: \"t\", subject: Biology, idea: \"i\", reference: \"r\", objects: [Circulation(id: \"body\", file: \"circulation.circulation.ron\")], story: [Beat(say: \"Words here.\")])").unwrap_err().to_string();
    assert!(no_files.contains("cannot read 'circulation.circulation.ron'"), "{no_files}");
}

#[test]
fn the_real_item_compiles_with_eight_beats_and_every_rule_holding() {
    let item = compile_str_with(include_str!("../../../fixtures/items/breathing-circulation.item.ron"), &read).expect("the breathing item compiles");
    let beats = &item.document.timelines[0].scenes[0].beats;
    // One beat to set the rest state is not added: rest is set inside the first beat.
    assert_eq!(beats.len(), 8, "the design's D8 has eight beats");
    let total: f64 = beats.iter().map(|b| b.length_s.unwrap()).sum();
    eprintln!("beats: {:?}, total {total:.1} s", beats.iter().map(|b| b.length_s.unwrap()).collect::<Vec<_>>());
    assert!(total > 30.0 && total < 240.0, "{total}");
    // Both exchanges are keyed as not drawn from data somewhere in the story.
    let t = &item.structure.timelines()[0];
    let mut seen = 0;
    for step in 0..((t.duration() * 5.0) as u32) {
        if t.pose_at(f64::from(step) * 0.2).key.iter().any(|k| k.text.contains("not drawn from data")) {
            seen += 1;
        }
    }
    assert!(seen > 0);
    Structure::from_ron_with(&item.to_ron(), &read).expect("the compiled item parses with its mesh");
}

#[test]
fn the_part_box_search_finds_the_same_first_hit_as_the_whole_mesh_search() {
    use svf_core::ray::{intersect_mesh, Ray3};
    use svf_core::spatial::{WorldPoint3, WorldVector3};
    let item = one_beat("Breathe(In)").unwrap();
    let geometry = item.structure.build_geometry().expect("the whole item builds");
    let mut state = 12345u64;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 33) as f64) / f64::from(1u32 << 31) - 0.5
    };
    let mut hits = 0;
    for _ in 0..60 {
        let origin = WorldPoint3::new(next() * 600.0, next() * 600.0, 700.0 + next() * 200.0);
        let target = [next() * 300.0, next() * 400.0, 0.0];
        let dir = WorldVector3::new(target[0] - origin.to_array()[0], target[1] - origin.to_array()[1], target[2] - origin.to_array()[2]);
        let ray = Ray3::new(origin, dir).unwrap();
        let slow = intersect_mesh(&ray, geometry.mesh());
        let fast = geometry.first_hit(&ray);
        assert_eq!(slow.map(|h| h.triangle_index()), fast.map(|h| h.triangle_index()));
        assert_eq!(slow.map(|h| h.distance()), fast.map(|h| h.distance()));
        hits += usize::from(slow.is_some());
    }
    assert!(hits > 15, "only {hits} of 60 rays hit anything");
}

/// The posed points of every part with geometry, by part id.
fn posed_parts(item: &CompiledItem, pose: &Pose) -> std::collections::BTreeMap<String, Vec<[f64; 3]>> {
    let posed = item.structure.build_geometry().expect("the item builds").apply_pose(pose);
    let vertices: Vec<[f64; 3]> = posed.mesh().vertices().iter().map(|p| p.to_array()).collect();
    let indices = posed.mesh().indices();
    let mut out = std::collections::BTreeMap::new();
    for r in posed.ranges() {
        let mut used: Vec<u32> = indices[r.first_triangle * 3..(r.first_triangle + r.triangle_count) * 3].to_vec();
        used.sort_unstable();
        used.dedup();
        out.insert(item.structure.parts()[r.part_index].id().to_owned(), used.iter().map(|&i| vertices[i as usize]).collect());
    }
    out
}

/// The hand test's measure (2026-11-29): lung points beyond the ribs' sideways extent at their own height, in 10 mm
/// slices of +Y (up). Returns how many and the worst distance.
fn beyond_the_ribs(ribs: &[[f64; 3]], lung: &[[f64; 3]]) -> (usize, f64) {
    let mut range: std::collections::BTreeMap<i64, (f64, f64)> = std::collections::BTreeMap::new();
    for p in ribs {
        let e = range.entry((p[1] / 10.0).floor() as i64).or_insert((f64::INFINITY, f64::NEG_INFINITY));
        e.0 = e.0.min(p[0]);
        e.1 = e.1.max(p[0]);
    }
    let (mut count, mut worst) = (0, 0.0_f64);
    for p in lung {
        if let Some(&(lo, hi)) = range.get(&((p[1] / 10.0).floor() as i64)) {
            let out = (lo - p[0]).max(p[0] - hi);
            if out > 0.0 {
                count += 1;
                worst = worst.max(out);
            }
        }
    }
    (count, worst)
}

/// Lung points under the diaphragm: in a 4 mm column of X and Z, a lung point lower than the diaphragm's highest point
/// there by more than `slack`. The diaphragm is a sheet, so this is the test a sheet allows.
fn under_the_diaphragm(diaphragm: &[[f64; 3]], lung: &[[f64; 3]], slack: f64) -> (usize, f64) {
    let key = |p: &[f64; 3]| ((p[0] / 4.0).floor() as i64, (p[2] / 4.0).floor() as i64);
    let mut top: std::collections::HashMap<(i64, i64), f64> = std::collections::HashMap::new();
    for p in diaphragm {
        let e = top.entry(key(p)).or_insert(f64::NEG_INFINITY);
        *e = e.max(p[1]);
    }
    let (mut count, mut worst) = (0, 0.0_f64);
    for p in lung {
        if let Some(&y) = top.get(&key(p)) {
            if y - p[1] > slack {
                count += 1;
                worst = worst.max(y - p[1]);
            }
        }
    }
    (count, worst)
}

#[test]
fn the_lungs_stay_inside_the_ribs_and_above_the_diaphragm_at_rest_and_at_full_inspiration() {
    let item = compile("Beat(say: \"At rest the lungs are small.\"), Beat(say: \"Breathe in.\", do: [Breathe(In)])").unwrap();
    let t = &item.structure.timelines()[0];
    let full_at = t.beats()[1].start + BREATH_S + 0.5;
    for (when, time) in [("rest", 1.0), ("halfway through the breath in", full_at - 0.5 - 0.5 * BREATH_S), ("full inspiration", full_at)] {
        let parts = posed_parts(&item, &t.pose_at(time));
        let ribs: Vec<[f64; 3]> = parts.iter().filter(|(id, _)| id.ends_with("-rib")).flat_map(|(_, p)| p.iter().copied()).collect();
        for lung in ["right-lung", "left-lung"] {
            let (beyond, worst) = beyond_the_ribs(&ribs, &parts[lung]);
            let (under, deepest) = under_the_diaphragm(&parts["diaphragm"], &parts[lung], 0.0);
            let low = |pts: &[[f64; 3]]| pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
            let high = |pts: &[[f64; 3]]| pts.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
            eprintln!("{when}, {lung}: {beyond} points beyond the ribs (worst {worst:.1} mm), {under} under the diaphragm (deepest {deepest:.1} mm); lowest {:.1} mm, highest {:.1} mm, lift {:.1} mm", low(&parts[lung]), high(&parts[lung]), t.pose_at(time).parts[item.structure.part_index(lung).unwrap()].offset[1]);
            assert_eq!(beyond, 0, "{lung} at {when}: {beyond} points beyond the ribs, worst {worst:.1} mm");
            assert_eq!(under, 0, "{lung} at {when}: {under} points under the diaphragm, deepest {deepest:.1} mm");
        }
    }
}

#[test]
fn moving_parts_by_their_maps_and_casting_rays_in_each_parts_frame_match_posing_every_vertex() {
    use svf_core::ray::Ray3;
    use svf_core::spatial::{WorldPoint3, WorldVector3};
    use svf_core::structure_animation::apply_matrix;
    let item = compile("Beat(say: \"At rest the lungs are small.\"), Beat(say: \"Breathe in.\", do: [Breathe(In)])").unwrap();
    let t = &item.structure.timelines()[0];
    let base = item.structure.build_geometry().expect("the whole item builds");
    let mut state = 777u64;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((state >> 33) as f64) / f64::from(1u32 << 31) - 0.5
    };
    // At rest, halfway through the breath in (lungs, ribs and diaphragm all moving) and full.
    let full_at = t.beats()[1].start + BREATH_S + 0.5;
    for time in [1.0, full_at - 0.5 - 0.5 * BREATH_S, full_at] {
        let pose = t.pose_at(time);
        let posed = base.apply_pose(&pose);
        let maps = base.part_matrices(&pose);
        let idx = base.mesh().indices();
        let mut worst = 0.0_f64;
        for (k, r) in base.ranges().iter().enumerate() {
            for &i in &idx[r.first_triangle * 3..(r.first_triangle + r.triangle_count) * 3] {
                let want = posed.mesh().vertices()[i as usize].to_array();
                let got = apply_matrix(&maps[k], base.mesh().vertices()[i as usize].to_array());
                worst = worst.max(dist(want, got));
            }
        }
        assert!(worst < 1e-9, "at {time} s a vertex is {worst} mm from where posing puts it");
        let mut hits = 0;
        for _ in 0..60 {
            let origin = WorldPoint3::new(next() * 600.0, next() * 600.0, 700.0 + next() * 200.0);
            let target = [next() * 300.0, next() * 400.0, 0.0];
            let o = origin.to_array();
            let ray = Ray3::new(origin, WorldVector3::new(target[0] - o[0], target[1] - o[1], target[2] - o[2])).unwrap();
            let slow = posed.first_hit(&ray);
            let fast = base.first_hit_posed(&ray, &maps);
            assert_eq!(slow.map(|h| h.triangle_index()), fast.map(|h| h.triangle_index()), "at {time} s");
            if let (Some(a), Some(b)) = (slow, fast) {
                assert!((a.distance() - b.distance()).abs() < 1e-6);
                hits += 1;
            }
        }
        assert!(hits > 10, "{hits} of 60 rays hit");
    }
}
