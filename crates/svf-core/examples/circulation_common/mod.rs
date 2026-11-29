//! Shared by the circulation tools (`docs/circulation-adaptation.md`): the BodyParts3D segments of the blood network and
//! the airway, and the centreline through each (step B3). Included with `mod circulation_common;`.

#![allow(dead_code)]

use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path, process};

use svf_core::{
    centreline::{centreline, centroid_of, contact_patch, far_patch, resample, winding_number, CentrelineOptions},
    circulation::{Network, PathMethod},
    obj_import::{read_obj, ObjMesh},
    region_surface::P3,
};

pub const CONTACT_MARGIN_MM: f64 = 1.5;
pub const FAR_SHARE: f64 = 0.95;
pub const SPACING_MM: f64 = 5.0;
/// A turn between consecutive 5 mm steps above this is reported (the digestive item's worst was 109 degrees).
pub const TURN_REPORT_DEG: f64 = 60.0;
/// A field line is kept only if every inner point is inside and at most this many of the 64 level sets split.
/// Otherwise the path runs through the join points (C5 decision D4). The turn is reported, not used: a long curving
/// vessel's join path is worse than its clean field line.
pub const KEEP_MAX_SPLITS: usize = 2;

pub fn fail(tool: &str, message: impl std::fmt::Display) -> ! {
    eprintln!("{tool}: {message}");
    process::exit(1);
}

pub fn dist(a: P3, b: P3) -> f64 { ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() }

/// One body of the blood network or the airway, as read from BodyParts3D.
pub struct Segment {
    pub id: &'static str,
    pub name: &'static str,
    pub network: Network,
    /// The FMA concept the elements belong to.
    pub concept: &'static str,
    /// The element ids (`FJ1234`) in the body.
    pub elements: Vec<String>,
    pub mesh: ObjMesh,
}

/// A path through the segment's two openings and its middle, smooth, spaced evenly and pulled inside.
pub fn join_path(points: &[P3], triangles: &[[u32; 3]], entry: &[u32], exit: &[u32], samples: usize) -> Vec<P3> {
    let all: Vec<u32> = (0..points.len() as u32).collect();
    let (c0, c1, middle) = (centroid_of(points, entry), centroid_of(points, exit), centroid_of(points, &all));
    // A quadratic Bezier that passes exactly through the middle: its control point is 2 * middle - (c0 + c1) / 2. It is a
    // smooth U where the two openings lie together and the middle is far (the ventricles), with no cusp.
    let q = [2.0 * middle[0] - 0.5 * (c0[0] + c1[0]), 2.0 * middle[1] - 0.5 * (c0[1] + c1[1]), 2.0 * middle[2] - 0.5 * (c0[2] + c1[2])];
    let line: Vec<P3> = (0..=200).map(|i| {
        let s = f64::from(i) / 200.0;
        let (a, b, c) = ((1.0 - s) * (1.0 - s), 2.0 * s * (1.0 - s), s * s);
        [a * c0[0] + b * q[0] + c * c1[0], a * c0[1] + b * q[1] + c * c1[1], a * c0[2] + b * q[2] + c * c1[2]]
    }).collect();
    let mut line = resample(&line, samples);
    let last = line.len() - 1;
    for q in &mut line[1..last] {
        for _ in 0..60 {
            if winding_number(points, triangles, *q).abs() > 0.5 { break; }
            for a in 0..3 { q[a] += 0.15 * (middle[a] - q[a]); }
        }
    }
    line
}

pub fn max_turn_deg(line: &[P3]) -> f64 {
    let length: f64 = line.windows(2).map(|w| dist(w[0], w[1])).sum();
    let even = resample(line, ((length / SPACING_MM).round() as usize).max(2) + 1);
    even.windows(3).map(|w| {
        let (a, b) = ([w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]], [w[2][0] - w[1][0], w[2][1] - w[1][1], w[2][2] - w[1][2]]);
        let (na, nb) = ((a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt(), (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt());
        (((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (na * nb).max(1e-12)).clamp(-1.0, 1.0)).acos().to_degrees()
    }).fold(0.0, f64::max)
}

/// FMA concept to its element ids, in file order (`partof_element_parts.txt`).
pub fn element_table(tool: &str, dir: &Path) -> BTreeMap<String, Vec<String>> {
    let path = dir.join("partof_element_parts.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| fail(tool, format!("{}: {e}", path.display())));
    let mut table: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() == 3 && c[0].starts_with("FMA") { table.entry(c[0].to_owned()).or_default().push(c[2].trim().to_owned()); }
    }
    table
}

/// Read every element of a concept: (element id, the file's English name, mesh).
pub fn load_concept(tool: &str, dir: &Path, table: &BTreeMap<String, Vec<String>>, fma: &str) -> Vec<(String, String, ObjMesh)> {
    table.get(fma).unwrap_or_else(|| fail(tool, format!("{fma} is not in the element table"))).iter().map(|id| {
        let mesh = read_obj(&dir.join("circ-obj").join(format!("{id}.obj"))).unwrap_or_else(|e| fail(tool, e));
        let name = mesh.header_value("English name").unwrap_or("").to_owned();
        (id.clone(), name, mesh)
    }).collect()
}

/// The segments of the blood network and the airway, by id. Several-element concepts are resolved by name or by which
/// element touches a neighbour, as `docs/circulation-adaptation.md` records under B3.
pub fn load_segments(tool: &str, dir: &Path) -> BTreeMap<&'static str, Segment> {
    let table = element_table(tool, dir);
    let mut segs: BTreeMap<&'static str, Segment> = BTreeMap::new();
    let mut put = |id: &'static str, name: &'static str, network: Network, concept: &'static str, (element, _, mesh): (String, String, ObjMesh)| {
        segs.insert(id, Segment { id, name, network, concept, elements: vec![element], mesh });
    };
    let load = |fma: &str| load_concept(tool, dir, &table, fma);
    let dist_between = |a: &ObjMesh, b: &ObjMesh| a.points.iter().map(|&p| b.points.iter().map(|&q| dist(p, q)).fold(f64::INFINITY, f64::min)).fold(f64::INFINITY, f64::min);
    let touching = |fma: &str, other: &ObjMesh| load(fma).into_iter().min_by(|a, b| dist_between(&a.2, other).total_cmp(&dist_between(&b.2, other))).unwrap_or_else(|| fail(tool, format!("no elements for {fma}")));
    let only = |fma: &str| load(fma).into_iter().next().unwrap_or_else(|| fail(tool, format!("no elements for {fma}")));
    let named = |fma: &str, name: &str| load(fma).into_iter().find(|(_, n, _)| n == name).unwrap_or_else(|| fail(tool, format!("no element named '{name}' in {fma}")));

    use Network::{Air, Blood};
    let ra_part = only("FMA11359");
    let ra = ra_part.2.clone();
    put("ra", "Right atrium", Blood, "FMA11359", ra_part);
    put("rv", "Right ventricle", Blood, "FMA9291", only("FMA9291"));
    let la_part = only("FMA9465");
    let la = la_part.2.clone();
    put("la", "Left atrium", Blood, "FMA9465", la_part);
    put("lv", "Left ventricle", Blood, "FMA9466", only("FMA9466"));
    put("svc", "Superior vena cava", Blood, "FMA4720", only("FMA4720"));
    let ivc_up = touching("FMA10951", &ra);
    let ivc_low = load("FMA10951").into_iter().find(|(id, _, _)| *id != ivc_up.0).unwrap_or_else(|| fail(tool, "the inferior vena cava has one element"));
    put("ivc-upper", "Inferior vena cava, upper part", Blood, "FMA10951", ivc_up);
    put("ivc-lower", "Inferior vena cava, lower part", Blood, "FMA10951", ivc_low);
    put("pulmonary-trunk", "Pulmonary trunk", Blood, "FMA8612", only("FMA8612"));
    put("right-pulmonary-artery", "Right pulmonary artery", Blood, "FMA50872", named("FMA50872", "Right pulmonary artery"));
    put("left-pulmonary-artery", "Left pulmonary artery", Blood, "FMA50873", named("FMA50873", "Left pulmonary artery"));
    put("right-superior-pulmonary-vein", "Right superior pulmonary vein", Blood, "FMA49914", touching("FMA49914", &la));
    put("right-inferior-pulmonary-vein", "Right inferior pulmonary vein", Blood, "FMA49911", touching("FMA49911", &la));
    put("left-superior-pulmonary-vein", "Left superior pulmonary vein", Blood, "FMA49916", touching("FMA49916", &la));
    put("left-inferior-pulmonary-vein", "Left inferior pulmonary vein", Blood, "FMA49913", touching("FMA49913", &la));
    put("ascending-aorta", "Ascending aorta", Blood, "FMA3736", only("FMA3736"));
    put("aortic-arch", "Arch of aorta", Blood, "FMA3768", only("FMA3768"));
    put("descending-aorta", "Descending aorta", Blood, "FMA3784", named("FMA3784", "Descending aorta"));
    put("trachea", "Trachea", Air, "FMA7394", only("FMA7394"));
    put("right-main-bronchus", "Right main bronchus", Air, "FMA7395", only("FMA7395"));
    put("left-main-bronchus", "Left main bronchus", Air, "FMA7396", only("FMA7396"));
    segs
}

/// (segment, the segment before, the segment after); None at an end with no neighbour in the network.
pub const PAIRS: [(&str, Option<&str>, Option<&str>); 26] = [
    ("svc", None, Some("ra")),
    ("ivc-lower", None, Some("ivc-upper")),
    ("ivc-upper", Some("ivc-lower"), Some("ra")),
    ("ra", Some("svc"), Some("rv")),
    ("ra", Some("ivc-upper"), Some("rv")),
    ("rv", Some("ra"), Some("pulmonary-trunk")),
    ("pulmonary-trunk", Some("rv"), Some("right-pulmonary-artery")),
    ("pulmonary-trunk", Some("rv"), Some("left-pulmonary-artery")),
    ("right-pulmonary-artery", Some("pulmonary-trunk"), None),
    ("left-pulmonary-artery", Some("pulmonary-trunk"), None),
    ("right-superior-pulmonary-vein", None, Some("la")),
    ("right-inferior-pulmonary-vein", None, Some("la")),
    ("left-superior-pulmonary-vein", None, Some("la")),
    ("left-inferior-pulmonary-vein", None, Some("la")),
    ("la", Some("right-superior-pulmonary-vein"), Some("lv")),
    ("la", Some("right-inferior-pulmonary-vein"), Some("lv")),
    ("la", Some("left-superior-pulmonary-vein"), Some("lv")),
    ("la", Some("left-inferior-pulmonary-vein"), Some("lv")),
    ("lv", Some("la"), Some("ascending-aorta")),
    ("ascending-aorta", Some("lv"), Some("aortic-arch")),
    ("aortic-arch", Some("ascending-aorta"), Some("descending-aorta")),
    ("descending-aorta", Some("aortic-arch"), None),
    ("trachea", None, Some("right-main-bronchus")),
    ("trachea", None, Some("left-main-bronchus")),
    ("right-main-bronchus", Some("trachea"), None),
    ("left-main-bronchus", Some("trachea"), None),
];

/// The centreline through one segment between two neighbours, and how it was checked.
pub struct Line {
    pub segment: &'static str,
    pub before: Option<&'static str>,
    pub after: Option<&'static str>,
    pub points: Vec<P3>,
    pub method: PathMethod,
    pub split_levels: usize,
}

/// Build and check every line in `PAIRS`. Returns the lines, the report text and the failed checks.
pub fn make_lines(segs: &BTreeMap<&'static str, Segment>) -> (Vec<Line>, String, Vec<String>) {
    let mut report = String::new();
    macro_rules! say { ($($t:tt)*) => {{ let _ = writeln!(report, $($t)*); }}; }
    say!("{:<30} {:<30} {:<30} {:>5} {:>5} {:>8} {:>8} {:>8} {:>6}", "segment", "from", "to", "entry", "exit", "line mm", "inside", "max turn", "path");
    let mut failures: Vec<String> = Vec::new();
    let mut lines = Vec::new();
    let options = CentrelineOptions { levels: 64, smoothing_passes: 2, samples: 48 };
    for (id, before, after) in PAIRS {
        let seg = &segs[id];
        let p = &seg.mesh.points;
        let near = |other: &str| contact_patch(p, &segs[other].mesh.points, CONTACT_MARGIN_MM);
        let (mut entry, mut exit) = match (before, after) {
            (Some(b), Some(a)) => (near(b), near(a)),
            (None, Some(a)) => { let x = near(a); (far_patch(p, &x, FAR_SHARE), x) }
            (Some(b), None) => { let x = near(b); let far = far_patch(p, &x, FAR_SHARE); (x, far) }
            (None, None) => { failures.push(format!("{id}: a segment with no neighbour")); continue; }
        };
        // A vertex in both patches goes to the neighbour it is nearer.
        let shared: Vec<u32> = entry.iter().copied().filter(|v| exit.contains(v)).collect();
        if let (false, Some(b), Some(a)) = (shared.is_empty(), before, after) {
            let to = |v: u32, other: &str| segs[other].mesh.points.iter().map(|&q| dist(p[v as usize], q)).fold(f64::INFINITY, f64::min);
            for &v in &shared { if to(v, b) <= to(v, a) { exit.retain(|&x| x != v); } else { entry.retain(|&x| x != v); } }
            say!("  ({id}: {} shared vertices between the two patches, each given to the nearer neighbour)", shared.len());
        }
        let label = |o: Option<&str>| o.map_or("(far end)".to_owned(), str::to_owned);
        let line = match centreline(p, &seg.mesh.triangles, &entry, &exit, &options) {
            Ok(l) => l,
            Err(e) => { say!("{id:<30} {:<30} {:<30} FAILED: {e}", label(before), label(after)); failures.push(format!("{id} {}->{}: {e}", label(before), label(after))); continue; }
        };
        let inside_count = |l: &[P3]| l[1..l.len() - 1].iter().filter(|&&q| winding_number(p, &seg.mesh.triangles, q).abs() > 0.5).count();
        // The two end points sit on the boundary plane of an opening, so only the inner points are checked, as in C5.
        let field_ok = inside_count(&line.points) == line.points.len() - 2 && line.split_levels <= KEEP_MAX_SPLITS;
        let (points_out, method) = if field_ok { (line.points.clone(), PathMethod::Field) } else { (join_path(p, &seg.mesh.triangles, &entry, &exit, options.samples), PathMethod::Joins) };
        let inner = points_out.len() - 2;
        let inside = inside_count(&points_out);
        let length: f64 = points_out.windows(2).map(|w| dist(w[0], w[1])).sum();
        let max_turn = max_turn_deg(&points_out);
        let name = if method == PathMethod::Field { "field" } else { "joins" };
        say!("{id:<30} {:<30} {:<30} {:>5} {:>5} {length:>8.1} {:>4}/{:<3} {max_turn:>7.0}° {name:>6}   (field line: {} split levels, {:?})", label(before), label(after), entry.len(), exit.len(), inside, inner, line.split_levels, line.weights);
        if inside != inner { failures.push(format!("{id} {}->{} ({name}): {} of {inner} inner points are outside the body", label(before), label(after), inner - inside)); }
        if max_turn > TURN_REPORT_DEG { say!("  note: {id} turns {max_turn:.0} degrees between 5 mm steps (over {TURN_REPORT_DEG}), by the {name} path"); }
        lines.push(Line { segment: id, before, after, points: points_out, method, split_levels: line.split_levels });
    }
    say!("\nChecks: every inner centreline point is inside its segment's closed body (winding number). A field line is kept if it passes that and splits at most {KEEP_MAX_SPLITS} of 64 level sets; otherwise the path runs through the joins (C5 decision D4)");
    if failures.is_empty() { say!("RESULT: all checks pass"); } else { for f in &failures { say!("FAILED: {f}"); } }
    (lines, report, failures)
}
