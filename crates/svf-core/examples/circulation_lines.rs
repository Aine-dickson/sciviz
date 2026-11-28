//! Centrelines through the blood network of the BodyParts3D thorax (`docs/circulation-adaptation.md`, step B3).
//!
//! Usage: `cargo run --release -p svf-core --example circulation_lines -- [<bp3d dir>] [<out dir>]`
//! Defaults: `datasets/bodyparts3d` (with `partof_element_parts.txt` and the elements unpacked into `circ-obj/`) and
//! `datasets/circulation/lines`. For every pair of neighbouring segments it takes the contact patches with the one
//! before and the one after, builds a harmonic-field centreline through the segment, and checks it. The report goes to
//! stdout and `<out dir>/lines-report.txt`. The tool exits non-zero, after the report, if a check fails.

use std::{collections::BTreeMap, fmt::Write as _, fs, path::PathBuf, process};

use svf_core::{
    centreline::{centreline, centroid_of, contact_patch, far_patch, resample, winding_number, CentrelineOptions},
    obj_import::{read_obj, ObjMesh},
    region_surface::P3,
};

const CONTACT_MARGIN_MM: f64 = 1.5;
const FAR_SHARE: f64 = 0.95;
const SPACING_MM: f64 = 5.0;
/// A turn between consecutive 5 mm steps above this is reported (the digestive item's worst was 109 degrees).
const TURN_REPORT_DEG: f64 = 60.0;
/// A field line is kept only if every inner point is inside and at most this many of the 64 level sets split.
/// Otherwise the path runs through the join points (C5 decision D4). The turn is reported, not used: a long curving
/// vessel's join path is worse than its clean field line.
const KEEP_MAX_SPLITS: usize = 2;

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("circulation_lines: {message}");
    process::exit(1);
}

fn dist(a: P3, b: P3) -> f64 { ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() }

struct Segment { id: &'static str, name: String, mesh: ObjMesh }

/// A path through the segment's two openings and its middle, smooth, spaced evenly and pulled inside.
fn join_path(points: &[P3], triangles: &[[u32; 3]], entry: &[u32], exit: &[u32], samples: usize) -> Vec<P3> {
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

fn max_turn_deg(line: &[P3]) -> f64 {
    let length: f64 = line.windows(2).map(|w| dist(w[0], w[1])).sum();
    let even = resample(line, ((length / SPACING_MM).round() as usize).max(2) + 1);
    even.windows(3).map(|w| {
        let (a, b) = ([w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]], [w[2][0] - w[1][0], w[2][1] - w[1][1], w[2][2] - w[1][2]]);
        let (na, nb) = ((a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt(), (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt());
        (((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (na * nb).max(1e-12)).clamp(-1.0, 1.0)).acos().to_degrees()
    }).fold(0.0, f64::max)
}

fn put(segs: &mut BTreeMap<&'static str, Segment>, id: &'static str, (name, mesh): (String, ObjMesh)) {
    segs.insert(id, Segment { id, name, mesh });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(args.get(1).map_or("datasets/bodyparts3d", String::as_str));
    let out_dir = PathBuf::from(args.get(2).map_or("datasets/circulation/lines", String::as_str));
    let text = fs::read_to_string(dir.join("partof_element_parts.txt")).unwrap_or_else(|e| fail(format!("partof_element_parts.txt: {e}")));
    let mut table: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for line in text.lines() {
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() == 3 && c[0].starts_with("FMA") { table.entry(c[0]).or_default().push(c[2].trim()); }
    }
    let load = |fma: &str| -> Vec<(String, ObjMesh)> {
        table.get(fma).unwrap_or_else(|| fail(format!("{fma} is not in the element table"))).iter().map(|id| {
            let mesh = read_obj(&dir.join("circ-obj").join(format!("{id}.obj"))).unwrap_or_else(|e| fail(e));
            (format!("{id} {}", mesh.header_value("English name").unwrap_or("")), mesh)
        }).collect()
    };
    let touching = |fma: &str, other: &ObjMesh| -> (String, ObjMesh) {
        load(fma).into_iter().min_by(|a, b| {
            let d = |m: &ObjMesh| m.points.iter().map(|&p| other.points.iter().map(|&q| dist(p, q)).fold(f64::INFINITY, f64::min)).fold(f64::INFINITY, f64::min);
            d(&a.1).total_cmp(&d(&b.1))
        }).unwrap_or_else(|| fail(format!("no elements for {fma}")))
    };
    let only = |fma: &str| -> (String, ObjMesh) { load(fma).into_iter().next().unwrap_or_else(|| fail(format!("no elements for {fma}"))) };
    let named = |fma: &str, name: &str| -> (String, ObjMesh) {
        load(fma).into_iter().find(|(n, _)| n.ends_with(name)).unwrap_or_else(|| fail(format!("no element named '{name}' in {fma}")))
    };

    let mut segs: BTreeMap<&'static str, Segment> = BTreeMap::new();
    put(&mut segs, "ra", only("FMA11359"));
    put(&mut segs, "rv", only("FMA9291"));
    put(&mut segs, "la", only("FMA9465"));
    put(&mut segs, "lv", only("FMA9466"));
    put(&mut segs, "svc", only("FMA4720"));
    let ra = segs["ra"].mesh.clone();
    let ivc_up = touching("FMA10951", &ra);
    let ivc_low = load("FMA10951").into_iter().find(|(n, _)| *n != ivc_up.0).unwrap_or_else(|| fail("the inferior vena cava has one element"));
    put(&mut segs, "ivc-upper", ivc_up);
    put(&mut segs, "ivc-lower", ivc_low);
    put(&mut segs, "pulmonary-trunk", only("FMA8612"));
    put(&mut segs, "right-pulmonary-artery", named("FMA50872", "Right pulmonary artery"));
    put(&mut segs, "left-pulmonary-artery", named("FMA50873", "Left pulmonary artery"));
    let la = segs["la"].mesh.clone();
    put(&mut segs, "right-superior-pulmonary-vein", touching("FMA49914", &la));
    put(&mut segs, "right-inferior-pulmonary-vein", touching("FMA49911", &la));
    put(&mut segs, "left-superior-pulmonary-vein", touching("FMA49916", &la));
    put(&mut segs, "left-inferior-pulmonary-vein", touching("FMA49913", &la));
    put(&mut segs, "ascending-aorta", only("FMA3736"));
    put(&mut segs, "aortic-arch", only("FMA3768"));
    put(&mut segs, "descending-aorta", named("FMA3784", "Descending aorta"));

    // (segment, the segment before, the segment after); None at an end with no neighbour in the network.
    let pairs: [(&str, Option<&str>, Option<&str>); 22] = [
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
    ];

    let mut report = String::new();
    macro_rules! say { ($($t:tt)*) => {{ let _ = writeln!(report, $($t)*); }}; }
    say!("{:<30} {:<30} {:<30} {:>5} {:>5} {:>8} {:>8} {:>8} {:>6}", "segment", "from", "to", "entry", "exit", "line mm", "inside", "max turn", "path");
    let mut failures: Vec<String> = Vec::new();
    let options = CentrelineOptions { levels: 64, smoothing_passes: 2, samples: 48 };
    for (id, before, after) in pairs {
        let seg = &segs[id];
        let p = &seg.mesh.points;
        let near = |other: &str| contact_patch(p, &segs[other].mesh.points, CONTACT_MARGIN_MM);
        let (mut entry, mut exit) = match (before, after) {
            (Some(b), Some(a)) => (near(b), near(a)),
            (None, Some(a)) => { let x = near(a); (far_patch(p, &x, FAR_SHARE), x) }
            (Some(b), None) => { let x = near(b); let far = far_patch(p, &x, FAR_SHARE); (x, far) }
            (None, None) => fail("a segment with no neighbour"),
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
        let (points_out, method) = if field_ok { (line.points.clone(), "field") } else { (join_path(p, &seg.mesh.triangles, &entry, &exit, options.samples), "joins") };
        let inner = points_out.len() - 2;
        let inside = inside_count(&points_out);
        let length: f64 = points_out.windows(2).map(|w| dist(w[0], w[1])).sum();
        let max_turn = max_turn_deg(&points_out);
        say!("{id:<30} {:<30} {:<30} {:>5} {:>5} {length:>8.1} {:>4}/{:<3} {max_turn:>7.0}° {method:>6}   (field line: {} split levels, {:?})", label(before), label(after), entry.len(), exit.len(), inside, inner, line.split_levels, line.weights);
        if inside != inner { failures.push(format!("{id} {}->{} ({method}): {} of {inner} inner points are outside the body", label(before), label(after), inner - inside)); }
        if max_turn > TURN_REPORT_DEG { say!("  note: {id} turns {max_turn:.0} degrees between 5 mm steps (over {TURN_REPORT_DEG}), by the {method} path"); }
    }
    say!("\nChecks: every inner centreline point is inside its segment's closed body (winding number). A field line is kept if it passes that and splits at most {KEEP_MAX_SPLITS} of 64 level sets; otherwise the path runs through the joins (C5 decision D4)");
    if failures.is_empty() { say!("RESULT: all checks pass"); } else { for f in &failures { say!("FAILED: {f}"); } }
    fs::create_dir_all(&out_dir).unwrap_or_else(|e| fail(format!("{}: {e}", out_dir.display())));
    fs::write(out_dir.join("lines-report.txt"), &report).unwrap_or_else(|e| fail(e));
    print!("{report}");
    for s in segs.values() { let _ = (&s.id, &s.name); }
    if !failures.is_empty() { process::exit(2); }
}
