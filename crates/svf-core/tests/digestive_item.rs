//! The digestive tract as an item document (`docs/digestive-adaptation.md`, B5 and B6). The biology kit owns the
//! rule: food passes only from an organ to the next one on the tract, along that organ's stored centreline, at a
//! fixed speed, one organ after another. These tests check the rule on the compiled output.

use std::collections::HashMap;

use svf_core::item::{compile_str, compile_str_with, CompiledItem, ItemError, Level};
use svf_core::kits::biology::{FOOD_SPEED_MM_S, ORGAN_OPACITY};
use svf_core::structure::{Geometry, Structure};
use svf_core::structure_animation::ActionDocument;
use svf_core::tract::TractFile;

const ITEM: &str = include_str!("../../../fixtures/items/digestive.item.ron");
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

fn compile() -> CompiledItem {
    compile_str_with(ITEM, &read).expect("the digestive item compiles")
}

fn tract() -> TractFile {
    TractFile::from_ron(&String::from_utf8(read("digestive-bp3d.tract.ron").unwrap()).unwrap()).unwrap()
}

/// The item with its story replaced by one beat doing `verbs`.
fn item_with(verbs: &str) -> Result<CompiledItem, ItemError> {
    let text = format!(
        "Item(id: \"d\", title: \"t\", subject: Biology, idea: \"i\", reference: \"r\", \
         objects: [Tract(id: \"gut\", file: \"digestive-bp3d.tract.ron\")], \
         story: [Beat(say: \"Food moves along.\", do: [{verbs}])])"
    );
    compile_str_with(&text, &read)
}

fn error_of(verbs: &str) -> String {
    match item_with(verbs) {
        Ok(_) => panic!("{verbs} should be refused"),
        Err(e) => e.to_string(),
    }
}

fn length(line: &[[f64; 3]]) -> f64 {
    line.windows(2).map(|w| dist(w[0], w[1])).sum()
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Distance from `p` to the segment `a`-`b`.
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

#[test]
fn the_item_compiles_every_organ_is_a_see_through_mesh_with_fidelity_and_a_description() {
    let item = compile();
    let tract = tract();
    for organ in tract.organs.iter().map(|o| &o.id).chain(tract.branches.iter().map(|b| &b.id)) {
        let part = item.structure.parts().iter().find(|p| p.id() == organ).unwrap_or_else(|| panic!("{organ} is a part"));
        assert!(matches!(part.geometry(), Some(Geometry::Mesh { body, .. }) if body == organ), "{organ} uses its body");
        assert!((part.opacity() - ORGAN_OPACITY).abs() < 1e-12, "{organ} is see-through so food shows");
        assert!(part.description().len() > 30, "{organ} has a description a learner can read");
        let (_, f) = item.fidelity.iter().find(|(id, _)| id == organ).unwrap_or_else(|| panic!("{organ} has fidelity"));
        assert_eq!((f.form, f.behaviour, f.appearance), (Level::F3, Level::F1, Level::F1), "{organ}");
        assert!(f.source.contains("BodyParts3D") && f.source.contains("CC BY-SA"), "{organ}: {}", f.source);
        assert!(item.names.get(organ).unwrap().label.is_some(), "{organ} has a label");
    }
    assert_eq!(item.structure.parts().len(), 1 + 1 + 2 + tract.organs.len() + tract.branches.len(), "root, tract, two groups, organs");
    for group in ["small-intestine", "large-intestine"] {
        let label = item.names.get(group).unwrap().label.as_ref().expect("a group label");
        assert!(label.at.is_some(), "{group} is anchored on a visible organ of its own");
    }
    assert!(item.notes.iter().any(|n| n.contains("outer walls only")) && item.notes.iter().any(|n| n.contains("CC BY-SA")));
}

#[test]
fn the_compiled_file_reads_back_and_the_geometry_is_closed() {
    let item = compile();
    let text = item.to_ron();
    let back = Structure::from_ron_with(&text, &read).expect("the compiled file parses and validates with its mesh");
    assert_eq!(back.parts().len(), item.structure.parts().len());
    assert_eq!(back.timelines()[0].duration(), item.structure.timelines()[0].duration());
    let geometry = item.structure.build_geometry().unwrap();
    let mut directed: HashMap<(u32, u32), usize> = HashMap::new();
    for t in geometry.mesh().indices().chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *directed.entry((a, b)).or_default() += 1;
        }
    }
    assert!(directed.iter().all(|(&(a, b), &n)| n == 1 && directed.get(&(b, a)) == Some(&1)), "every body is closed");
}

#[test]
fn each_flow_runs_along_its_organs_centreline_for_length_over_speed_and_one_organ_follows_the_last() {
    let item = compile();
    let tract = tract();
    for beat in &item.document.timelines[0].scenes[0].beats {
        let flows: Vec<_> = beat
            .actions
            .iter()
            .filter_map(|a| match a {
                ActionDocument::Flow { id, path, speed, for_s, at_s, lateral, .. } => Some((id, path, *speed, *for_s, *at_s, *lateral)),
                _ => None,
            })
            .collect();
        let mut clock = 0.0;
        for (id, path, speed, for_s, at_s, lateral) in &flows {
            let organ = tract.organs.iter().find(|o| id.contains(&format!("-{}-", o.id))).unwrap_or_else(|| panic!("{id} names an organ"));
            let path: Vec<[f64; 3]> = path.iter().map(|p| [p.0, p.1, p.2]).collect();
            assert_eq!(path, organ.centreline, "{id} follows the stored centreline");
            assert!((speed - FOOD_SPEED_MM_S).abs() < 1e-12 && *lateral <= LATERAL_MM + 1e-12);
            assert!((for_s - length(&organ.centreline) / FOOD_SPEED_MM_S).abs() < 1e-9, "{id} runs for its length over its speed");
            assert!((at_s - clock).abs() < 1e-9, "{id} starts when the last organ's food ends ({at_s} vs {clock})");
            clock = at_s + for_s;
        }
        if !flows.is_empty() {
            // The compiler gives a beat its verbs' time plus a second to look.
            let length_s = beat.length_s.expect("a compiled beat has a length");
            assert!(length_s >= clock + 1.0 - 1e-9, "beat '{}' lasts {length_s} s for food that runs {clock} s", beat.id);
        }
    }
}

#[test]
fn food_is_in_one_organ_at_a_time_inside_its_pipe_and_the_organs_come_in_path_order() {
    let item = compile();
    let tract = tract();
    let s = &item.structure;
    let timeline = &s.timelines()[0];
    let mut first_seen: Vec<(String, f64)> = Vec::new();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let steps = (timeline.duration() * 5.0).round() as u32;
    for step in 0..=steps {
        let time = f64::from(step) * 0.2;
        let pose = timeline.pose_at(time);
        // Within a beat food is in one organ at a time; at an instant between two organs both may draw.
        assert!(pose.particles.len() <= 2, "{} groups at {time}", pose.particles.len());
        for group in &pose.particles {
            let organ = tract.organs.iter().find(|o| group.id.contains(&format!("-{}-", o.id))).unwrap_or_else(|| panic!("{}", group.id));
            for p in &group.positions {
                let d = to_line(*p, &organ.centreline);
                assert!(d <= LATERAL_MM + 1e-6, "{} particle {d:.2} mm from the centreline at {time}", group.id);
            }
            if !first_seen.iter().any(|(o, _)| *o == organ.id) {
                first_seen.push((organ.id.clone(), time));
            }
        }
    }
    // Every path organ is visited, each once, in path order, and no organ before the one it follows.
    let visited: Vec<&str> = first_seen.iter().map(|(o, _)| o.as_str()).collect();
    assert_eq!(visited, tract.organs.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), "every organ, once, in path order");
    assert!(first_seen.windows(2).all(|w| w[1].1 > w[0].1));
    assert!(!visited.contains(&"appendix"), "the appendix is beside the path, so food does not enter it");
}

#[test]
fn the_key_names_the_food_while_it_flows_and_organs_light_up_as_it_passes() {
    let item = compile();
    let t = &item.structure.timelines()[0];
    let beat = |id: &str| t.beats().iter().find(|b| b.beat == id).unwrap().clone();
    let duodenum = beat("duodenum");
    let pose = t.pose_at(duodenum.start + 1.0);
    assert!(pose.key.iter().any(|k| k.text == "Partly digested food (chyme)"), "{:?}", pose.key);
    let part = |name: &str| item.structure.part_index(name).unwrap();
    assert!(pose.parts[part("duodenum")].highlighted && !pose.parts[part("stomach")].highlighted);
    // Later in the jejunum beat the first section stays lit while the next is entered.
    let jejunum = beat("jejunum");
    let later = t.pose_at(jejunum.start + 4.0);
    assert!(later.parts[part("proximal-jejunum")].highlighted && later.parts[part("middle-jejunum")].highlighted);
    // Between the flows (the overview) nothing is lit and no food shows.
    let overview = t.pose_at(1.0);
    assert!(overview.particles.is_empty() && overview.parts.iter().all(|p| !p.highlighted));
}

#[test]
fn a_flow_that_skips_reverses_or_misnames_an_organ_is_refused_with_the_names() {
    let skip = error_of("Flow(food: \"food\", along: [\"stomach\", \"proximal-jejunum\"])");
    assert!(skip.contains("'stomach' to 'proximal-jejunum'") && skip.contains("not next to each other"), "{skip}");
    assert!(skip.contains("after 'stomach' comes 'duodenum'"), "{skip}");
    let back = error_of("Flow(food: \"food\", along: [\"duodenum\", \"stomach\"])");
    assert!(back.contains("'duodenum' to 'stomach'") && back.contains("after 'duodenum' comes 'proximal-jejunum'"), "{back}");
    let end = error_of("Flow(food: \"waste\", along: [\"rectum\", \"oesophagus\"])");
    assert!(end.contains("after 'rectum' comes nothing"), "{end}");
    let branch = error_of("Flow(food: \"food\", along: [\"caecum\", \"appendix\"])");
    assert!(branch.contains("'appendix' is not on the path") && branch.contains("oesophagus, stomach, duodenum"), "{branch}");
    let unknown = error_of("Flow(food: \"food\", along: [\"colon\"])");
    assert!(unknown.contains("'colon' is not on the path") && unknown.contains("descending-colon, rectum"), "{unknown}");
    let nothing = error_of("Flow(food: \"food\", along: [])");
    assert!(nothing.contains("at least one organ"), "{nothing}");
    let drink = error_of("Flow(food: \"soup\", along: [\"stomach\"])");
    assert!(drink.contains("'soup' is not a food") && drink.contains("food, chyme, waste"), "{drink}");
    // The same words, the right way round, compile.
    item_with("Flow(food: \"food\", along: [\"stomach\", \"duodenum\", \"proximal-jejunum\"])").expect("adjacent organs compile");
}

#[test]
fn the_same_organ_can_be_flowed_twice_and_each_flow_has_its_own_emitter() {
    let item = item_with("Flow(food: \"food\", along: [\"stomach\"]), Flow(food: \"chyme\", along: [\"stomach\"])").unwrap();
    let ids: Vec<String> = item.document.timelines[0].scenes[0].beats[0]
        .actions
        .iter()
        .filter_map(|a| if let ActionDocument::Flow { id, .. } = a { Some(id.clone()) } else { None })
        .collect();
    assert_eq!(ids, ["food-stomach-1", "chyme-stomach-2"]);
}

#[test]
fn missing_files_and_other_kits_are_refused_in_words() {
    let no_files = compile_str(ITEM).unwrap_err().to_string();
    assert!(no_files.contains("cannot read 'digestive-bp3d.tract.ron'") && no_files.contains("compile_str_with"), "{no_files}");
    let no_mesh = compile_str_with(ITEM, &|name: &str| if name.ends_with(".svfmesh") { Err("gone".to_owned()) } else { read(name) }).unwrap_err().to_string();
    assert!(no_mesh.contains("digestive-bp3d.svfmesh") && no_mesh.contains("gone"), "{no_mesh}");
    let mixed = ITEM.replace("Tract(id: \"digestive-tract\", file: \"digestive-bp3d.tract.ron\"),", "Tract(id: \"digestive-tract\", file: \"digestive-bp3d.tract.ron\"), Cell(id: \"cell\"),");
    assert!(compile_str_with(&mixed, &read).unwrap_err().to_string().contains("cannot be mixed"));
    let clash = ITEM.replace("id: \"digestive-tract\"", "id: \"digestive\"");
    assert!(compile_str_with(&clash, &read).unwrap_err().to_string().contains("not the item's id"));
}
