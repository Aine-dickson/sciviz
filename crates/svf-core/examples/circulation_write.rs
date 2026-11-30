//! Write the circulation fixtures (`docs/circulation-adaptation.md`, step B4 follow-up and D6): the BodyParts3D blood
//! vessels, heart chambers and airway, the rib cage and diaphragm, and the HRA lungs as fitted by `circulation_adapt`,
//! in one container, and the circulation file that links them.
//!
//! Usage: `cargo run --release -p svf-core --example circulation_write -- [<bp3d dir>] [<fitted lung dir>] [<out dir>]`
//! Defaults: `datasets/bodyparts3d`, `datasets/circulation/fit` (run `circulation_adapt` first) and `fixtures/items`.
//! Writes `circulation-bp3d.svfmesh` and `circulation.circulation.ron`, and the report to
//! `datasets/circulation/write-report.txt` (not in the repository). The files are written only if every check passes; the tool then exits non-zero.

mod circulation_common;

use std::{collections::BTreeMap, fmt::Write as _, fs, path::{Path, PathBuf}, process};

use circulation_common::{dist, fail, load_concept, load_segments, make_lines, element_table};
use svf_core::{
    circulation::{BloodState, CirculationFile, CirculationSegment, ContextBody, Exchange, Network, Passage},
    mesh_repair,
    obj_import::{read_obj, ObjMesh},
    region_surface::P3,
    structure_mesh::{MeshBody, MeshContainer, Provenance},
};

/// A fragment rule check, from what was measured: the most that cleaning may drop from one body (the rule itself drops
/// a part under 2 % of the faces, so this is about the total) and the most a closed volume may differ from the stated one.
const DROPPED_SHARE_MAX: f64 = 0.02;
const VOLUME_DIFF_MAX: f64 = 0.05;
const TOOL: &str = "circulation_write";
/// A join between two neighbouring segments: the least distance between their vertices (audit section 3 found 2.5 mm).
const JOIN_GAP_MAX_MM: f64 = 2.5;
/// How far the BodyParts3D hilum structures may lie from the fitted lung (the fit's anchors are within 7 mm at the median).
const HILUM_GAP_MAX_MM: f64 = 15.0;

/// The segments that carry oxygen-poor blood; every other blood segment carries oxygen-rich blood.
const POOR: [&str; 8] = ["svc", "ivc-upper", "ivc-lower", "ra", "rv", "pulmonary-trunk", "right-pulmonary-artery", "left-pulmonary-artery"];

fn sha256_of(path: &Path) -> String {
    match process::Command::new("certutil").arg("-hashfile").arg(path).arg("SHA256").output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().nth(1).map(|l| l.replace(' ', "")).unwrap_or_default(),
        _ => String::new(),
    }
}

fn git_commit() -> String {
    let run = |args: &[&str]| process::Command::new("git").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    let head = run(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    // The files this tool writes do not count: a rerun over its own output must give the same bytes.
    let dirty = run(&["status", "--porcelain", "--untracked-files=no", "--", ".", ":!fixtures/items/circulation-bp3d.svfmesh", ":!fixtures/items/circulation.circulation.ron"]).is_some_and(|s| !s.is_empty());
    if dirty { format!("{head}+uncommitted") } else { head }
}

fn round2(p: P3) -> P3 { p.map(|v| (v * 100.0).round() / 100.0) }
fn round3(v: f64) -> f64 { (v * 1000.0).round() / 1000.0 }
fn centre(points: &[P3]) -> P3 {
    let n = points.len() as f64;
    let mut c = [0.0; 3];
    for p in points { for k in 0..3 { c[k] += p[k] / n; } }
    c
}
fn gap(a: &[P3], b: &[P3]) -> f64 { a.iter().map(|&p| b.iter().map(|&q| dist(p, q)).fold(f64::INFINITY, f64::min)).fold(f64::INFINITY, f64::min) }

/// A body closed by `mesh_repair::close`, and what that did.
struct Closed {
    points: Vec<P3>,
    triangles: Vec<[u32; 3]>,
    welded: usize,
    volume: f64,
    stated: Option<f64>,
    caps: usize,
    cap_share: f64,
    /// Face counts of the stray fragments that cleaning dropped (each under the fragment share of the faces).
    dropped: Vec<usize>,
    /// Faces in the source before cleaning.
    source_faces: usize,
    problem: Option<String>,
}

impl Closed {
    fn dropped_faces(&self) -> usize { self.dropped.iter().sum() }
    fn dropped_share(&self) -> f64 { self.dropped_faces() as f64 / self.source_faces.max(1) as f64 }
    /// The words for a note: what was capped and what was dropped.
    fn repairs(&self) -> String {
        let mut parts = Vec::new();
        if self.caps > 0 { parts.push(format!("{} open boundary loop(s) capped; the caps are {:.2} % of the surface", self.caps, 100.0 * self.cap_share)); }
        if !self.dropped.is_empty() { parts.push(format!("{} stray fragment(s) of {} faces in all dropped ({:.2} % of the source's faces)", self.dropped.len(), self.dropped_faces(), 100.0 * self.dropped_share())); }
        parts.join("; ")
    }
}

fn close_mesh(mesh: &ObjMesh) -> Closed {
    let stated = mesh.header_value("Volume(cm3)").and_then(|v| v.parse::<f64>().ok()).map(|v| v * 1000.0);
    match mesh_repair::close(&mesh.points, &mesh.triangles) {
        Ok((cleaned, capped)) => {
            let problem = (cleaned.flipped_triangles > 0 || capped.inverted_components > 0)
                .then(|| format!("{} faces flipped, {} parts inverted", cleaned.flipped_triangles, capped.inverted_components));
            Closed { points: capped.points.clone(), triangles: capped.triangles.clone(), welded: cleaned.welded_vertices, volume: capped.volume, stated, caps: capped.loops.len(), cap_share: capped.cap_share(), dropped: cleaned.dropped_components.clone(), source_faces: mesh.triangles.len(), problem }
        }
        Err(e) => Closed { points: Vec::new(), triangles: Vec::new(), welded: 0, volume: 0.0, stated, caps: 0, cap_share: 0.0, dropped: Vec::new(), source_faces: mesh.triangles.len(), problem: Some(e.to_string()) },
    }
}

fn slug(name: &str) -> String {
    name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().split('-').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-")
}

/// One fitted HRA lung, welded from the segment OBJs `circulation_adapt` wrote.
fn read_lung(dir: &Path, side: char) -> (ObjMesh, Vec<String>) {
    let mut names: Vec<String> = fs::read_dir(dir).unwrap_or_else(|e| fail(TOOL, format!("{}: {e} (run circulation_adapt first)", dir.display())))
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.starts_with(&format!("{side}-")) && n.ends_with(".obj"))
        .collect();
    names.sort();
    if names.is_empty() { fail(TOOL, format!("no fitted lung segments for side '{side}' in {}", dir.display())); }
    let mut index: BTreeMap<[u64; 3], u32> = BTreeMap::new();
    let (mut points, mut triangles, mut leaves) = (Vec::new(), Vec::new(), Vec::new());
    for n in &names {
        let m = read_obj(&dir.join(n)).unwrap_or_else(|e| fail(TOOL, e));
        leaves.push(m.header_value("English name").unwrap_or(n).to_owned());
        let map: Vec<u32> = m.points.iter().map(|&q| *index.entry(q.map(f64::to_bits)).or_insert_with(|| { points.push(q); points.len() as u32 - 1 })).collect();
        triangles.extend(m.triangles.iter().map(|t| t.map(|v| map[v as usize])));
    }
    (ObjMesh { points, triangles, header: Vec::new() }, leaves)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bp_dir = PathBuf::from(args.get(1).map_or("datasets/bodyparts3d", String::as_str));
    let lung_dir = PathBuf::from(args.get(2).map_or("datasets/circulation/fit", String::as_str));
    let out_dir = PathBuf::from(args.get(3).map_or("fixtures/items", String::as_str));
    let mut report = String::new();
    macro_rules! say { ($($t:tt)*) => {{ let _ = writeln!(report, $($t)*); }}; }
    let mut failures: Vec<String> = Vec::new();

    // --- the segments, their lines and closed bodies
    let segs = load_segments(TOOL, &bp_dir);
    let (lines, lines_report, line_failures) = make_lines(&segs);
    failures.extend(line_failures);
    say!("Centrelines: {} passages, see circulation_lines for the table", lines.len());
    let _ = lines_report;
    let mut closed: BTreeMap<&str, Closed> = BTreeMap::new();
    say!("\n{:<30} {:>8} {:>6} {:>5} {:>8} {:>11} {:>11} {:>6}", "segment", "faces", "welded", "caps", "cap %", "volume cm3", "stated cm3", "diff%");
    for (id, seg) in &segs {
        let c = close_mesh(&seg.mesh);
        say!("{id:<30} {:>8} {:>6} {:>5} {:>7.2}% {:>11.2} {:>11} {:>6}", c.triangles.len(), c.welded, c.caps, 100.0 * c.cap_share, c.volume / 1000.0,
            c.stated.map_or("-".to_owned(), |s| format!("{:.2}", s / 1000.0)), c.stated.map_or("-".to_owned(), |s| format!("{:+.1}", 100.0 * (c.volume - s) / s)));
        if let Some(p) = &c.problem { failures.push(format!("{id}: {p}")); }
        if c.dropped_share() > DROPPED_SHARE_MAX { failures.push(format!("{id}: cleaning dropped {:.2} % of the faces, over {:.0} %", 100.0 * c.dropped_share(), 100.0 * DROPPED_SHARE_MAX)); }
        if let Some(s) = c.stated { if (c.volume - s).abs() > VOLUME_DIFF_MAX * s { failures.push(format!("{id}: closed volume {:.2} cm3 differs from the stated {:.2} cm3 by more than {:.0} %", c.volume / 1000.0, s / 1000.0, 100.0 * VOLUME_DIFF_MAX)); } }
        if !c.dropped.is_empty() { say!("  ({id}: {})", c.repairs()); }
        closed.insert(id, c);
    }

    // --- context bodies: the rib cage (ribs, costal cartilages, sternum) and the diaphragm
    let table = element_table(TOOL, &bp_dir);
    let mut context: Vec<(String, String, String, String, Closed, String)> = Vec::new(); // id, name, element, concept, body, note
    for fma in ["FMA7480", "FMA13295"] {
        for (element, name, mesh) in load_concept(TOOL, &bp_dir, &table, fma) {
            let c = close_mesh(&mesh);
            let id = slug(&name);
            let note = c.repairs();
            if let Some(p) = &c.problem { failures.push(format!("{id} ({element}): {p}")); }
            if c.dropped_share() > DROPPED_SHARE_MAX { failures.push(format!("{id} ({element}): cleaning dropped {:.2} % of the faces, over {:.0} %", 100.0 * c.dropped_share(), 100.0 * DROPPED_SHARE_MAX)); }
            context.push((id, name, element, fma.to_owned(), c, note));
        }
    }
    say!("\nContext bodies from BodyParts3D: {} ({} capped; {} with stray fragments dropped, at most {:.2} % of a body's faces)", context.len(), context.iter().filter(|c| c.4.caps > 0).count(), context.iter().filter(|c| !c.4.dropped.is_empty()).count(), 100.0 * context.iter().map(|c| c.4.dropped_share()).fold(0.0, f64::max));
    for (id, _, element, _, c, _) in &context {
        if !c.dropped.is_empty() { say!("  {id} ({element}): {}", c.repairs()); }
        if c.caps > 0 { say!("  {id} ({element}): {} caps, {:.2} % of the surface", c.caps, 100.0 * c.cap_share); }
        if let Some(s) = c.stated { if (c.volume - s).abs() > 0.1 * s { say!("  {id} ({element}): closed volume {:.2} cm3 against stated {:.2} cm3", c.volume / 1000.0, s / 1000.0); } }
    }

    // --- the fitted lungs
    let mut lungs: Vec<(&str, &str, Vec<String>, Closed)> = Vec::new();
    for (side, id, name) in [('r', "right-lung", "Right lung"), ('l', "left-lung", "Left lung")] {
        let (mesh, leaves) = read_lung(&lung_dir, side);
        let c = close_mesh(&mesh);
        say!("{id}: {} segments, {} faces, {} caps ({:.2} % of the surface), volume {:.0} cm3", leaves.len(), c.triangles.len(), c.caps, 100.0 * c.cap_share, c.volume / 1000.0);
        if let Some(p) = &c.problem { failures.push(format!("{id}: {p}")); }
        lungs.push((id, name, leaves, c));
    }

    // --- the frame: Y up (source z), Z anterior, X = Y x Z, centred on the box of everything drawn
    let mut everything: Vec<P3> = closed.values().flat_map(|c| c.points.iter().copied()).collect();
    everything.extend(context.iter().flat_map(|c| c.4.points.iter().copied()));
    everything.extend(lungs.iter().flat_map(|l| l.3.points.iter().copied()));
    let (lo, hi) = everything.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(mut lo, mut hi), p| { for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); } (lo, hi) });
    let c = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    let sternum = context.iter().find(|b| b.1 == "Body of sternum").unwrap_or_else(|| fail(TOOL, "no 'Body of sternum' element to tell front from back"));
    let front = centre(&sternum.4.points)[1] - centre(&closed["lv"].points)[1];
    if front.abs() < 20.0 { failures.push(format!("cannot tell front from back: the sternum and the left ventricle differ by {front:.1} mm in y")); }
    let z_axis = [0.0, if front < 0.0 { -1.0 } else { 1.0 }, 0.0];
    let y_axis = [0.0, 0.0, 1.0];
    let x_axis = [y_axis[1] * z_axis[2] - y_axis[2] * z_axis[1], y_axis[2] * z_axis[0] - y_axis[0] * z_axis[2], y_axis[0] * z_axis[1] - y_axis[1] * z_axis[0]];
    let rows = [x_axis, y_axis, z_axis];
    let apply = |p: P3| rows.map(|r| r[0] * (p[0] - c[0]) + r[1] * (p[1] - c[1]) + r[2] * (p[2] - c[2]));
    let mut matrix = [0.0; 12];
    for (i, r) in rows.iter().enumerate() {
        matrix[i * 4..i * 4 + 3].copy_from_slice(r);
        matrix[i * 4 + 3] = -(r[0] * c[0] + r[1] * c[1] + r[2] * c[2]);
    }
    let left = apply(centre(&closed["lv"].points))[0] - apply(centre(&closed["ra"].points))[0];
    let behind = apply(centre(&sternum.4.points))[2] - apply(centre(&closed["descending-aorta"].points))[2];
    say!("\nFrame: source z is up, anterior is source {}y; left ventricle is {left:.1} mm to the patient's left of the right atrium; the sternum is {behind:.1} mm in front of the descending aorta", if front < 0.0 { "-" } else { "+" });
    if left < 20.0 { failures.push(format!("the left ventricle should lie to the patient's left (+X) of the right atrium; it is {left:.1} mm")); }
    if behind < 30.0 { failures.push(format!("the sternum should lie in front of (+Z of) the descending aorta; it is {behind:.1} mm")); }

    // --- the container
    let mut container = MeshContainer::default();
    let moved = |c: &Closed| -> (Vec<P3>, Vec<[u32; 3]>) { (c.points.iter().map(|&p| apply(p)).collect(), c.triangles.clone()) };
    for (id, c) in &closed { let (points, triangles) = moved(c); container.bodies.push(MeshBody { name: (*id).to_owned(), points, triangles }); }
    for (id, _, _, _, c, _) in &context { let (points, triangles) = moved(c); container.bodies.push(MeshBody { name: id.clone(), points, triangles }); }
    for (id, _, _, c) in &lungs { let (points, triangles) = moved(c); container.bodies.push(MeshBody { name: (*id).to_owned(), points, triangles }); }
    let bytes = container.to_bytes().unwrap_or_else(|e| fail(TOOL, format!("the container is not valid: {e}")));
    MeshContainer::from_bytes(&bytes).unwrap_or_else(|e| fail(TOOL, format!("the written container does not read back: {e}")));

    // --- the circulation file
    let state = |id: &str| -> Option<BloodState> {
        if segs[id].network == Network::Air { None } else if POOR.contains(&id) { Some(BloodState::OxygenPoor) } else { Some(BloodState::OxygenRich) }
    };
    let mut stated_volumes: Vec<(String, f64)> = Vec::new();
    let segments: Vec<CirculationSegment> = segs.iter().map(|(id, s)| {
        let c = &closed[id];
        if let Some(v) = c.stated { stated_volumes.push(((*id).to_owned(), round3(v))); }
        CirculationSegment {
            id: (*id).to_owned(), name: s.name.to_owned(), network: s.network, state: state(id), elements: s.elements.clone(),
            concept: s.concept.to_owned(), source: "BodyParts3D".to_owned(), welded_vertices: c.welded, volume: round3(c.volume), stated_volume: c.stated.map(round3),
        }
    }).collect();
    let passages: Vec<Passage> = lines.iter().map(|l| {
        let line: Vec<P3> = l.points.iter().map(|&p| round2(apply(p))).collect();
        Passage { network: segs[l.segment].network, segment: l.segment.to_owned(), from: l.before.map(str::to_owned), to: l.after.map(str::to_owned), centreline: line, method: l.method, split_levels: l.split_levels }
    }).collect();
    let ids = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let exchanges = vec![
        Exchange {
            id: "lungs".into(), name: "Lung capillaries".into(),
            from: ids(&["right-pulmonary-artery", "left-pulmonary-artery"]),
            to: ids(&["right-superior-pulmonary-vein", "right-inferior-pulmonary-vein", "left-superior-pulmonary-vein", "left-inferior-pulmonary-vein"]),
            note: "The capillary bed in the lungs, where blood takes up oxygen. It is not drawn from data: the sources hold the arteries and veins but not the vessels between them.".into(),
        },
        Exchange {
            id: "body".into(), name: "Body capillaries".into(),
            from: ids(&["descending-aorta"]),
            to: ids(&["svc", "ivc-lower"]),
            note: "The capillary beds of the body, where blood gives up oxygen. It is not drawn from data: the branches of the aorta and the veins that return to the venae cavae are not included, so the whole body is one exchange.".into(),
        },
    ];
    let mut context_entries: Vec<ContextBody> = Vec::new();
    for (id, name, element, concept, c, note) in &context {
        if let Some(v) = c.stated { stated_volumes.push((id.clone(), round3(v))); }
        context_entries.push(ContextBody { id: id.clone(), name: name.clone(), elements: vec![element.clone()], concept: concept.clone(), source: "BodyParts3D".into(), welded_vertices: c.welded, volume: round3(c.volume), stated_volume: c.stated.map(round3), note: note.clone() });
    }
    for (id, name, leaves, c) in &lungs {
        context_entries.push(ContextBody {
            id: (*id).to_owned(), name: (*name).to_owned(), elements: leaves.clone(), concept: "HRA 3D Reference Organ for Lung, Male v1.4, bronchopulmonary segments".into(), source: "HRA".into(),
            welded_vertices: 0, volume: round3(c.volume), stated_volume: None,
            note: format!("From a different man than the rest of the body: scaled and turned to fit this body's hilum and pushed out of its neighbours (circulation_adapt, fit-report.txt); {}", c.repairs()),
        });
    }
    let zip = bp_dir.join("partof_BP3D_4.0_obj_99.zip");
    let glb = Path::new("datasets/hra/lung-male-v1.4/3d-vh-m-lung.glb");
    let file = CirculationFile {
        version: 1,
        name: "Breathing and circulation (BodyParts3D thorax with HRA lungs)".into(),
        units: "mm".into(),
        mesh_file: "circulation-bp3d.svfmesh".into(),
        segments, passages, exchanges, context: context_entries,
        provenance: Provenance {
            dataset: "BodyParts3D 4.0, part-of tree, OBJ reduced by 99% (partof_BP3D_4.0_obj_99.zip): the airway, heart chambers, great vessels, rib cage and diaphragm. HRA 3D Reference Organ for Lung, Male v1.4 (3d-vh-m-lung.glb): both lungs".into(),
            doi: "https://doi.org/10.48539/HBM532.KLZD.394 (HRA lung); BodyParts3D: none recorded, https://dbarchive.biosciencedbc.jp/en/bodyparts3d/download.html".into(),
            licence: "BodyParts3D: CC BY-SA 2.1 Japan (the files' headers) and CC BY 4.0 (the README). HRA lung: CC BY 4.0. This derived geometry is released under CC BY-SA.".into(),
            attribution: "BodyParts3D, © The Database Center for Life Science licensed under CC Attribution 4.0 International. Browne and Schlehlein (2024), 3D Reference Organ for Lung, Male v1.4, Human Reference Atlas, CC BY 4.0. Modified: vertices at the same position merged, open ends capped, re-framed (Y up, Z anterior); the HRA lungs scaled, turned and moved to fit the BodyParts3D hilum.".into(),
            source_sha256: format!("bodyparts3d zip {}; hra glb {}", sha256_of(&zip), sha256_of(glb)),
            tool: "svf-core examples circulation_adapt, circulation_lines and circulation_write".into(),
            tool_commit: git_commit(),
            parameters: vec![
                ("contact_margin_mm".into(), circulation_common::CONTACT_MARGIN_MM.to_string()),
                ("far_patch_share".into(), circulation_common::FAR_SHARE.to_string()),
                ("centreline_spacing_mm".into(), circulation_common::SPACING_MM.to_string()),
                ("keep_field_line_max_splits".into(), circulation_common::KEEP_MAX_SPLITS.to_string()),
                ("fragment_share".into(), mesh_repair::DEFAULT_MIN_COMPONENT_SHARE.to_string()),
            ],
            frame_transform: Some(matrix),
            body_volumes_mm3: stated_volumes,
            modified: true,
        },
    };

    // --- checks on the whole
    say!("\nJoins between neighbouring segments (least distance between their vertices):");
    let mut worst = 0.0_f64;
    for (id, _, after) in circulation_common::PAIRS {
        if let Some(a) = after {
            let g = gap(&segs[id].mesh.points, &segs[a].mesh.points);
            worst = worst.max(g);
            if g > JOIN_GAP_MAX_MM { failures.push(format!("{id} to {a}: {g:.2} mm apart, over {JOIN_GAP_MAX_MM} mm")); }
        }
    }
    say!("  worst {worst:.2} mm (limit {JOIN_GAP_MAX_MM} mm)");
    say!("Hilum: BodyParts3D structures to the fitted lung (least vertex distance):");
    for (lung, parts) in [("right-lung", ["right-main-bronchus", "right-pulmonary-artery", "right-superior-pulmonary-vein", "right-inferior-pulmonary-vein"]), ("left-lung", ["left-main-bronchus", "left-pulmonary-artery", "left-superior-pulmonary-vein", "left-inferior-pulmonary-vein"])] {
        let lung_points = &lungs.iter().find(|l| l.0 == lung).map_or(&[][..], |l| &l.3.points[..]);
        for part in parts {
            let g = gap(&segs[part].mesh.points, lung_points);
            say!("  {part:<30} to {lung}: {g:.1} mm");
            if g > HILUM_GAP_MAX_MM { failures.push(format!("{part} is {g:.1} mm from the {lung}, over {HILUM_GAP_MAX_MM} mm")); }
        }
    }
    let inside_bad: usize = file.passages.iter().map(|p| {
        let body = container.bodies.iter().find(|b| b.name == p.segment).unwrap_or_else(|| fail(TOOL, "a passage names a segment with no body"));
        p.centreline[1..p.centreline.len() - 1].iter().filter(|&&q| svf_core::centreline::winding_number(&body.points, &body.triangles, q).abs() <= 0.5).count()
    }).sum();
    say!("Centreline points (after rounding, in the final frame) outside their closed body: {inside_bad}");
    if inside_bad > 0 { failures.push(format!("{inside_bad} centreline points are outside their closed body")); }
    match file.validate() { Ok(()) => say!("The circulation file validates."), Err(e) => failures.push(format!("validate: {e}")) }
    let lap = ids(&["ra", "rv", "pulmonary-trunk", "right-pulmonary-artery", "right-superior-pulmonary-vein", "la", "lv", "ascending-aorta", "aortic-arch", "descending-aorta", "svc", "ra"]);
    match file.route(Network::Blood, &lap) { Ok(steps) => say!("The figure of eight, as one closed lap: {} steps.", steps.len()), Err(e) => failures.push(format!("the closed lap is refused: {e}")) }
    match file.route(Network::Air, &ids(&["trachea", "left-main-bronchus"])) { Ok(steps) => say!("Air, trachea to left main bronchus: {} steps.", steps.len()), Err(e) => failures.push(format!("the airway route is refused: {e}")) }
    if file.route(Network::Blood, &ids(&["rv", "la"])).is_ok() { failures.push("a flow from the right ventricle straight to the left atrium was accepted".into()); }

    say!("\nChecks: bodies close with no flipped face and at most {:.0} % of faces dropped as stray fragments; closed volumes within {:.0} % of the stated ones; centrelines inside their bodies; joins <= {JOIN_GAP_MAX_MM} mm; hilum <= {HILUM_GAP_MAX_MM} mm; frame (left ventricle left of the right atrium, sternum in front of the aorta); the file validates and routes the figure of eight", 100.0 * DROPPED_SHARE_MAX, 100.0 * VOLUME_DIFF_MAX);
    if failures.is_empty() { say!("RESULT: all checks pass"); } else { for f in &failures { say!("FAILED: {f}"); } }
    let report_dir = PathBuf::from("datasets/circulation");
    fs::create_dir_all(&report_dir).unwrap_or_else(|e| fail(TOOL, e));
    fs::write(report_dir.join("write-report.txt"), &report).unwrap_or_else(|e| fail(TOOL, e));
    print!("{report}");
    if !failures.is_empty() { process::exit(2); }

    let ron = file.to_ron().unwrap_or_else(|e| fail(TOOL, e));
    if CirculationFile::from_ron(&ron).as_ref() != Ok(&file) { fail(TOOL, "the written file does not read back equal"); }
    fs::create_dir_all(&out_dir).unwrap_or_else(|e| fail(TOOL, e));
    fs::write(out_dir.join("circulation-bp3d.svfmesh"), &bytes).unwrap_or_else(|e| fail(TOOL, e));
    fs::write(out_dir.join("circulation.circulation.ron"), &ron).unwrap_or_else(|e| fail(TOOL, e));
    println!("\nWrote circulation-bp3d.svfmesh ({:.2} MB, {} bodies) and circulation.circulation.ron ({} kB) to {}", bytes.len() as f64 / 1e6, container.bodies.len(), ron.len() / 1000, out_dir.display());
}
