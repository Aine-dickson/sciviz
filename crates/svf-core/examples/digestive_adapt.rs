//! Adapt the BodyParts3D digestive tract (`docs/digestive-adaptation.md`, step B4).
//!
//! Usage: `cargo run --release -p svf-core --example digestive_adapt -- [<gut-obj dir>] [<out dir>]`
//! Defaults: `datasets/bodyparts3d/gut-obj` (FJ2563.obj to FJ2628.obj unpacked from `partof_BP3D_4.0_obj_99.zip`) and
//! `fixtures/structures`. Writes `digestive-bp3d.svfmesh` and `digestive-bp3d.tract.ron` and prints the report.
//! Stops, naming the element, on any check that fails.

use std::{collections::HashMap, fs, path::Path, process};

use svf_core::{
    centreline::{centreline, contact_patch, far_patch, resample, winding_number, CentrelineOptions, Weights},
    mesh_repair,
    obj_import::read_obj,
    region_surface::P3,
    structure_mesh::{MeshBody, MeshContainer, Provenance},
    tract::{TractBranch, TractFile, TractOrgan},
};

const CONTACT_MARGIN_MM: f64 = 1.5;
const FAR_SHARE: f64 = 0.95;
const SPACING_MM: f64 = 5.0;

/// The small intestine's sections in the source's order (FMA concepts in `partof_element_parts.txt`).
const SECTIONS: [(&str, &str, &str, &[u32]); 6] = [
    ("proximal-jejunum", "Proximal jejunum", "FMA16981", &[2606, 2617, 2622, 2623, 2624, 2625, 2626, 2627]),
    ("middle-jejunum", "Middle jejunum", "FMA16982", &[2607, 2608, 2609, 2610, 2628]),
    ("distal-jejunum", "Distal jejunum", "FMA16983", &[2611, 2612, 2613, 2614, 2615, 2616, 2618, 2619, 2620, 2621]),
    ("proximal-ileum", "Proximal ileum", "FMA14964", &[2574, 2575, 2585, 2596, 2600, 2601, 2602, 2603, 2604, 2605]),
    ("middle-ileum", "Middle ileum", "FMA14965", &[2576, 2577, 2578, 2579, 2580, 2581, 2582, 2583, 2584, 2586]),
    // FJ2599 is listed under both distal ileum and caecum; it is the caecum body (design section 1).
    ("distal-ileum", "Distal ileum", "FMA14966", &[2587, 2588, 2589, 2590, 2591, 2592, 2593, 2594, 2595, 2597, 2598, 2599]),
];
const SMALL_FIRST: u32 = 2606; // touches the duodenum
const SMALL_LAST: u32 = 2599; // touches the ascending colon
const CAECUM: u32 = 2599;

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("digestive_adapt: {message}");
    process::exit(1);
}

struct Element {
    points: Vec<P3>,
    triangles: Vec<[u32; 3]>,
    welded: usize,
    volume: f64,
    stated: f64,
}

fn load(dir: &Path, id: u32) -> Element {
    let path = dir.join(format!("FJ{id}.obj"));
    let mesh = read_obj(&path).unwrap_or_else(|e| fail(e));
    let (cleaned, capped) = mesh_repair::close(&mesh.points, &mesh.triangles).unwrap_or_else(|e| fail(format!("FJ{id}: {e}")));
    if !capped.loops.is_empty() || !cleaned.dropped_components.is_empty() || cleaned.flipped_triangles > 0 || capped.inverted_components > 0 {
        fail(format!(
            "FJ{id} needed repair beyond a weld ({} caps, dropped {:?}, {} flipped, {} inverted); the design assumes none",
            capped.loops.len(), cleaned.dropped_components, cleaned.flipped_triangles, capped.inverted_components
        ));
    }
    let stated = mesh
        .header_value("Volume(cm3)")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or_else(|| fail(format!("FJ{id}: no Volume(cm3) in the header")))
        * 1000.0;
    Element { points: capped.points, triangles: capped.triangles, welded: cleaned.welded_vertices, volume: capped.volume, stated }
}

fn dist(a: P3, b: P3) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn least_gap(a: &Element, b: &Element) -> f64 {
    a.points.iter().map(|p| b.points.iter().map(|q| dist(*p, *q)).fold(f64::INFINITY, f64::min)).fold(f64::INFINITY, f64::min)
}

fn centre(points: &[P3]) -> P3 {
    let n = points.len() as f64;
    let mut c = [0.0; 3];
    for p in points {
        for k in 0..3 {
            c[k] += p[k] / n;
        }
    }
    c
}

/// Least-total-gap path through every node from `s` to `e` (Held-Karp), for each `(s, e)`.
fn all_pairs_paths(nodes: &[u32], gap: &dyn Fn(u32, u32) -> f64) -> HashMap<(u32, u32), (f64, Vec<u32>)> {
    let n = nodes.len();
    let full = (1usize << n) - 1;
    let mut out = HashMap::new();
    for s in 0..n {
        let mut cost = vec![f64::INFINITY; (1 << n) * n];
        let mut prev = vec![usize::MAX; (1 << n) * n];
        cost[(1 << s) * n + s] = 0.0;
        for mask in 1..=full {
            if mask & (1 << s) == 0 {
                continue;
            }
            for j in 0..n {
                let c = cost[mask * n + j];
                if !c.is_finite() {
                    continue;
                }
                for k in 0..n {
                    if mask & (1 << k) != 0 {
                        continue;
                    }
                    let (m2, c2) = (mask | (1 << k), c + gap(nodes[j], nodes[k]));
                    if c2 < cost[m2 * n + k] {
                        cost[m2 * n + k] = c2;
                        prev[m2 * n + k] = j;
                    }
                }
            }
        }
        for e in 0..n {
            if e == s && n > 1 {
                continue;
            }
            let mut path = Vec::new();
            let (mut mask, mut j) = (full, e);
            while j != usize::MAX {
                path.push(nodes[j]);
                let pj = prev[mask * n + j];
                mask &= !(1 << j);
                j = pj;
            }
            path.reverse();
            out.insert((nodes[s], nodes[e]), (cost[full * n + e], path));
        }
    }
    out
}

/// The small intestine order: sections in order, the least-gap chain inside each, from SMALL_FIRST to SMALL_LAST.
fn small_intestine_order(gap: &dyn Fn(u32, u32) -> f64) -> Vec<Vec<u32>> {
    let tables: Vec<_> = SECTIONS.iter().map(|s| all_pairs_paths(s.3, gap)).collect();
    // layer: end node -> (cost, paths per section)
    let mut layer: Vec<(u32, f64, Vec<Vec<u32>>)> = Vec::new();
    for (&(s, e), (c, p)) in &tables[0] {
        if s == SMALL_FIRST {
            layer.push((e, *c, vec![p.clone()]));
        }
    }
    for t in &tables[1..] {
        let mut next: HashMap<u32, (f64, Vec<Vec<u32>>)> = HashMap::new();
        for (e_prev, c_prev, paths) in &layer {
            for (&(s, e), (c, p)) in t {
                let total = c_prev + gap(*e_prev, s) + c;
                let better = next.get(&e).is_none_or(|(best, _)| total < *best);
                if better {
                    let mut ps = paths.clone();
                    ps.push(p.clone());
                    next.insert(e, (total, ps));
                }
            }
        }
        layer = next.into_iter().map(|(e, (c, p))| (e, c, p)).collect();
        layer.sort_by_key(|l| l.0);
    }
    layer.into_iter().find(|l| l.0 == SMALL_LAST).map(|l| l.2).unwrap_or_else(|| fail("no chain ends at the caecum"))
}

/// The organs on the path, each with its element ids in order.
struct OrganSpec {
    id: String,
    name: String,
    concept: String,
    elements: Vec<u32>,
}

fn sha256_of(path: &Path) -> String {
    match process::Command::new("certutil").arg("-hashfile").arg(path).arg("SHA256").output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().nth(1).map(|l| l.replace(' ', "")).unwrap_or_default(),
        _ => String::new(),
    }
}

fn git_commit() -> String {
    let run = |args: &[&str]| {
        process::Command::new("git").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let head = run(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    let dirty = run(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    if dirty { format!("{head}+uncommitted") } else { head }
}

/// Where two touching elements meet: the midpoint of their facing contact patches' centroids.
fn join_point(a: &Element, b: &Element) -> P3 {
    let pa = svf_core::centreline::centroid_of(&a.points, &contact_patch(&a.points, &b.points, CONTACT_MARGIN_MM));
    let pb = svf_core::centreline::centroid_of(&b.points, &contact_patch(&b.points, &a.points, CONTACT_MARGIN_MM));
    [0, 1, 2].map(|k| 0.5 * (pa[k] + pb[k]))
}

/// Chaikin corner cutting, ends kept: rounds the corners of a polyline, staying inside its points' hull.
fn chaikin(line: &[P3], passes: usize) -> Vec<P3> {
    let mut current = line.to_vec();
    for _ in 0..passes {
        let mut next = vec![current[0]];
        for w in current.windows(2) {
            next.push([0, 1, 2].map(|k| 0.75 * w[0][k] + 0.25 * w[1][k]));
            next.push([0, 1, 2].map(|k| 0.25 * w[0][k] + 0.75 * w[1][k]));
        }
        next.push(*current.last().expect("a line has points"));
        current = next;
    }
    current
}

fn round(p: P3) -> P3 {
    p.map(|v| (v * 100.0).round() / 100.0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = Path::new(args.get(1).map_or("datasets/bodyparts3d/gut-obj", String::as_str)).to_path_buf();
    let out_dir = Path::new(args.get(2).map_or("fixtures/structures", String::as_str)).to_path_buf();
    if !dir.exists() {
        fail(format!("{} not found: unpack FJ2563.obj to FJ2628.obj from partof_BP3D_4.0_obj_99.zip there", dir.display()));
    }

    // Every element used (the taeniae FJ2568 to FJ2570 are left out).
    let ids: Vec<u32> = (2563..=2628).filter(|id| !(2568..=2570).contains(id)).collect();
    let elements: HashMap<u32, Element> = ids.iter().map(|&id| (id, load(&dir, id))).collect();
    let gaps: std::cell::RefCell<HashMap<(u32, u32), f64>> = std::cell::RefCell::new(HashMap::new());
    let gap = |a: u32, b: u32| -> f64 {
        let key = (a.min(b), a.max(b));
        if let Some(&g) = gaps.borrow().get(&key) {
            return g;
        }
        let (ea, eb) = (&elements[&a], &elements[&b]);
        let g = if dist(centre(&ea.points), centre(&eb.points)) > 200.0 { f64::INFINITY } else { least_gap(ea, eb) };
        gaps.borrow_mut().insert(key, g);
        g
    };
    let lookup = &gap;

    let order = small_intestine_order(&gap);
    let mut organs: Vec<OrganSpec> = vec![
        OrganSpec { id: "oesophagus".into(), name: "Oesophagus".into(), concept: "FMA7131".into(), elements: vec![2563] },
        OrganSpec { id: "stomach".into(), name: "Stomach".into(), concept: "FMA7148".into(), elements: vec![2564] },
        OrganSpec { id: "duodenum".into(), name: "Duodenum".into(), concept: "FMA7206".into(), elements: vec![2573] },
    ];
    for (section, chunks) in SECTIONS.iter().zip(&order) {
        let chunks: Vec<u32> = chunks.iter().copied().filter(|&c| c != CAECUM).collect();
        organs.push(OrganSpec { id: section.0.into(), name: section.1.into(), concept: section.2.into(), elements: chunks });
    }
    for (id, name, concept, element) in [
        ("caecum", "Caecum", "FMA14541", 2599),
        ("ascending-colon", "Ascending colon", "FMA14545", 2566),
        ("transverse-colon", "Transverse colon", "FMA14546", 2572),
        ("descending-colon", "Descending colon (with the sigmoid colon)", "FMA14547", 2567),
        ("rectum", "Rectum", "FMA14544", 2571),
    ] {
        organs.push(OrganSpec { id: id.into(), name: name.into(), concept: concept.into(), elements: vec![element] });
    }

    // Report the order against the FJ numbering.
    println!("Small intestine order (sections from the source, least-gap chain inside each):");
    let mut departures = 0;
    for (section, chunks) in SECTIONS.iter().zip(&order) {
        let d = chunks.windows(2).filter(|w| w[1] < w[0]).count();
        departures += d;
        println!("  {:<17} {}  ({} departures from FJ order)", section.0, chunks.iter().map(|c| format!("FJ{c}")).collect::<Vec<_>>().join(" "), d);
    }
    let flat: Vec<u32> = order.iter().flatten().copied().collect();
    let joins: Vec<f64> = flat.windows(2).map(|w| lookup(w[0], w[1])).collect();
    let total: f64 = joins.iter().sum();
    let worst = joins.iter().copied().fold(0.0, f64::max);
    println!(
        "  {} joins, total {total:.1} mm, worst {worst:.1} mm, over 1 mm: {}, over 3 mm: {}; departures from FJ order: {departures}",
        joins.len(), joins.iter().filter(|&&g| g > 1.0).count(), joins.iter().filter(|&&g| g > 3.0).count()
    );
    if worst > 3.0 {
        fail(format!("a small-intestine join is {worst:.1} mm; the design expects 1.5 mm or less"));
    }

    // Frame: Y up (source z), Z anterior, X = Y x Z; centred on the whole tract's bounding box.
    let all: Vec<P3> = ids.iter().flat_map(|id| elements[id].points.iter().copied()).collect();
    let (lo, hi) = all.iter().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(mut lo, mut hi), p| {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
        (lo, hi)
    });
    let c = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    let front = centre(&elements[&2572].points)[1] - centre(&elements[&2571].points)[1];
    if front.abs() < 30.0 {
        fail(format!("cannot tell front from back: transverse colon and rectum differ by {front:.1} mm in y"));
    }
    let z_axis = [0.0, front.signum(), 0.0]; // anterior: towards the transverse colon from the rectum
    let y_axis = [0.0, 0.0, 1.0];
    let x_axis = [y_axis[1] * z_axis[2] - y_axis[2] * z_axis[1], y_axis[2] * z_axis[0] - y_axis[0] * z_axis[2], y_axis[0] * z_axis[1] - y_axis[1] * z_axis[0]];
    let rows = [x_axis, y_axis, z_axis];
    let apply = |p: P3| rows.map(|r| r[0] * (p[0] - c[0]) + r[1] * (p[1] - c[1]) + r[2] * (p[2] - c[2]));
    let mut matrix = [0.0; 12];
    for (i, r) in rows.iter().enumerate() {
        matrix[i * 4..i * 4 + 3].copy_from_slice(r);
        matrix[i * 4 + 3] = -(r[0] * c[0] + r[1] * c[1] + r[2] * c[2]);
    }
    let left = apply(centre(&elements[&2567].points))[0] - apply(centre(&elements[&2566].points))[0];
    if left < 50.0 {
        fail(format!("the descending colon should be on the patient's left (+X) of the ascending colon; it is {left:.1} mm"));
    }
    println!("Frame: Y up, Z anterior (source y sign {:+}), X towards the patient's left; descending colon {left:.0} mm left of ascending", front.signum());

    // Centrelines, element by element along the whole path.
    let sequence: Vec<u32> = organs.iter().flat_map(|o| o.elements.iter().copied()).collect();
    let options = CentrelineOptions::default();
    let mut element_lines: HashMap<u32, (Vec<P3>, Weights, usize)> = HashMap::new();
    for (i, &id) in sequence.iter().enumerate() {
        let e = &elements[&id];
        let prev = (i > 0).then(|| sequence[i - 1]);
        let next = sequence.get(i + 1).copied();
        let entry = prev.map(|p| contact_patch(&e.points, &elements[&p].points, CONTACT_MARGIN_MM));
        let exit = next.map(|n| contact_patch(&e.points, &elements[&n].points, CONTACT_MARGIN_MM));
        let (entry, exit) = match (entry, exit) {
            (Some(a), Some(b)) => (a, b),
            (None, Some(b)) => (far_patch(&e.points, &b, FAR_SHARE), b),
            (Some(a), None) => {
                let b = far_patch(&e.points, &a, FAR_SHARE);
                (a, b)
            }
            (None, None) => fail("a path of one element"),
        };
        // A small element can touch both neighbours close together: a vertex in both patches goes to the neighbour
        // it is nearer (reported; an emptied patch stops the tool).
        let (mut entry, mut exit) = (entry, exit);
        let shared: Vec<u32> = entry.iter().copied().filter(|v| exit.contains(v)).collect();
        if !shared.is_empty() {
            let (p, n) = (prev.expect("a shared vertex needs two neighbours"), next.expect("a shared vertex needs two neighbours"));
            let near = |v: u32, other: u32| elements[&other].points.iter().map(|q| dist(e.points[v as usize], *q)).fold(f64::INFINITY, f64::min);
            for &v in &shared {
                if near(v, p) <= near(v, n) {
                    exit.retain(|&x| x != v);
                } else {
                    entry.retain(|&x| x != v);
                }
            }
            println!("FJ{id}: {} vertices touched both neighbours, each given to the nearer ({} entry, {} exit left)", shared.len(), entry.len(), exit.len());
            if entry.is_empty() || exit.is_empty() {
                fail(format!("FJ{id}: a patch is empty after sharing out its vertices"));
            }
        }
        let line = centreline(&e.points, &e.triangles, &entry, &exit, &options).unwrap_or_else(|err| fail(format!("FJ{id}: {err}")));
        element_lines.insert(id, (line.points, line.weights, line.split_levels));
    }

    // Bodies, organs and the report.
    let mut container = MeshContainer::default();
    let mut tract_organs = Vec::new();
    let mut stated_volumes = Vec::new();
    println!("\n{:<18} {:>5} {:>7} {:>7} {:>11} {:>11} {:>6} {:>8} {:>7} {:>8} {:>10}", "organ", "elems", "faces", "welded", "volume cm3", "stated cm3", "diff%", "line mm", "splits", "inside", "gap next");
    let mut outside_total = 0;
    let mut pulled = 0;
    for (k, organ) in organs.iter().enumerate() {
        let mut body = MeshBody { name: organ.id.clone(), points: Vec::new(), triangles: Vec::new() };
        let mut line: Vec<P3> = Vec::new();
        let (mut welded, mut volume, mut stated, mut splits) = (0, 0.0, 0.0, 0);
        let mut weights = Vec::new();
        for &id in &organ.elements {
            let e = &elements[&id];
            let base = body.points.len() as u32;
            body.points.extend(e.points.iter().map(|&p| apply(p)));
            body.triangles.extend(e.triangles.iter().map(|t| t.map(|v| v + base)));
            welded += e.welded;
            volume += e.volume;
            stated += e.stated;
            if organ.elements.len() == 1 {
                let (points, w, s) = &element_lines[&id];
                splits += s;
                weights.push(format!("{w:?}"));
                line.extend(points.iter().map(|&p| apply(p)));
            }
        }
        if organ.elements.len() > 1 {
            // A section of small-intestine chunks, each about as long as the tube is wide: a path inside one chunk is
            // not defined at this resolution, so the path runs through the joins (design D3, amended in B4).
            let position = sequence.iter().position(|&s| s == organ.elements[0]).expect("in the sequence");
            let before = sequence[position - 1];
            let after = sequence[position + organ.elements.len()];
            let mut joins_at = vec![join_point(&elements[&before], &elements[&organ.elements[0]])];
            for w in organ.elements.windows(2) {
                joins_at.push(join_point(&elements[&w[0]], &elements[&w[1]]));
            }
            joins_at.push(join_point(&elements[organ.elements.last().unwrap()], &elements[&after]));
            let rounded = chaikin(&joins_at.iter().map(|&p| apply(p)).collect::<Vec<_>>(), 3);
            let length: f64 = rounded.windows(2).map(|w| dist(w[0], w[1])).sum();
            line = resample(&rounded, ((length / SPACING_MM).ceil() as usize + 1).max(2));
            weights.push("joins".to_owned());
            // Pull any point that falls outside towards the chunks' own field lines (all inside), by the least move
            // that brings it in.
            let interior: Vec<P3> =
                organ.elements.iter().flat_map(|id| element_lines[id].0.iter().map(|&p| apply(p))).collect();
            let inside = |q: P3| winding_number(&body.points, &body.triangles, q) > 0.5;
            let pull = |line: &mut Vec<P3>| -> usize {
                let mut moved = 0;
                let n = line.len();
                for q in &mut line[1..n - 1] {
                    if inside(*q) {
                        continue;
                    }
                    let target = *interior
                        .iter()
                        .min_by(|a, b| dist(**a, *q).total_cmp(&dist(**b, *q)))
                        .expect("the chunks have field lines");
                    let (mut lo, mut hi) = (0.0, 1.0);
                    for _ in 0..24 {
                        let mid = 0.5 * (lo + hi);
                        if inside([0, 1, 2].map(|k| q[k] + mid * (target[k] - q[k]))) { hi = mid } else { lo = mid }
                    }
                    let s = (hi + 0.1).min(1.0); // a little past the surface, so the point is clearly inside
                    *q = [0, 1, 2].map(|k| q[k] + s * (target[k] - q[k]));
                    moved += 1;
                }
                moved
            };
            // Pull, smooth away the kinks the pull leaves, and pull again; the last step is a pull.
            for _ in 0..4 {
                pulled += pull(&mut line);
                svf_core::centreline::smooth(&mut line, 2);
            }
            pulled += pull(&mut line);
        }
        let length: f64 = line.windows(2).map(|w| dist(w[0], w[1])).sum();
        let samples = ((length / SPACING_MM).ceil() as usize + 1).max(2);
        // A section's path is already spaced (and pulled inside after spacing); resampling again could undo that.
        let line: Vec<P3> = if organ.elements.len() > 1 { line } else { resample(&line, samples) }.into_iter().map(round).collect();
        let joins: Vec<f64> = organ.elements.windows(2).map(|w| (gap(w[0], w[1]) * 100.0).round() / 100.0).collect();
        let gap_to_next = organs.get(k + 1).map(|n| {
            let g = gap(*organ.elements.last().unwrap(), n.elements[0]);
            (g * 100.0).round() / 100.0
        });
        weights.sort();
        weights.dedup();
        // Inner points (the two ends lie on contact patches, on the surface) inside the organ's own body.
        let inner = &line[1..line.len() - 1];
        let inside = inner.iter().filter(|&&q| winding_number(&body.points, &body.triangles, q) > 0.5).count();
        outside_total += inner.len() - inside;
        // How far outside: distance to the nearest body vertex, an upper bound on the distance to the surface.
        let worst_outside = inner
            .iter()
            .filter(|&&q| winding_number(&body.points, &body.triangles, q) <= 0.5)
            .map(|&q| body.points.iter().map(|&p| dist(p, q)).fold(f64::INFINITY, f64::min))
            .fold(0.0, f64::max);
        if worst_outside > 0.0 {
            println!("  {}: outside points at most {worst_outside:.1} mm from the surface (nearest vertex)", organ.id);
        }
        // Turning between consecutive 5 mm steps: a coil bends smoothly; a zigzag shows as sharp turns.
        let turns: Vec<f64> = line
            .windows(3)
            .map(|w| {
                let (a, b) = ([0, 1, 2].map(|k| w[1][k] - w[0][k]), [0, 1, 2].map(|k| w[2][k] - w[1][k]));
                let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (dist(w[0], w[1]) * dist(w[1], w[2])).max(1e-12);
                d.clamp(-1.0, 1.0).acos().to_degrees()
            })
            .collect();
        let sharp = turns.iter().filter(|&&t| t > 60.0).count();
        let max_turn = turns.iter().copied().fold(0.0, f64::max);
        println!("  {}: turns over 60 degrees {sharp}, largest {max_turn:.0} degrees", organ.id);
        println!(
            "{:<18} {:>5} {:>7} {:>7} {:>11.2} {:>11.2} {:>+6.1} {:>8.0} {:>7} {:>8} {:>10}",
            organ.id, organ.elements.len(), body.triangles.len(), welded, volume / 1000.0, stated / 1000.0,
            100.0 * (volume - stated) / stated, length, splits, format!("{inside}/{}", inner.len()),
            gap_to_next.map_or("-".to_owned(), |g| format!("{g:.2} mm"))
        );
        stated_volumes.push((organ.id.clone(), (stated * 1000.0).round() / 1000.0));
        tract_organs.push(TractOrgan {
            id: organ.id.clone(),
            name: organ.name.clone(),
            elements: organ.elements.iter().map(|e| format!("FJ{e}")).collect(),
            concept: organ.concept.clone(),
            centreline: line,
            joins,
            gap_to_next,
            welded_vertices: welded,
            volume: (volume * 1000.0).round() / 1000.0,
            stated_volume: (stated * 1000.0).round() / 1000.0,
            weights: weights.join("+"),
            split_levels: splits,
        });
        container.bodies.push(body);
    }
    println!("Centreline points outside their organ: {outside_total}; small-intestine path points pulled inside: {pulled}");
    // The appendix, beside the path.
    let appendix = &elements[&2565];
    let attach_gap = gap(2565, CAECUM);
    println!("appendix: beside the caecum (gap {attach_gap:.2} mm), {} faces, {:.2} cm3 (stated {:.2})", appendix.triangles.len(), appendix.volume / 1000.0, appendix.stated / 1000.0);
    container.bodies.push(MeshBody { name: "appendix".into(), points: appendix.points.iter().map(|&p| apply(p)).collect(), triangles: appendix.triangles.clone() });
    stated_volumes.push(("appendix".into(), (appendix.stated * 1000.0).round() / 1000.0));
    let branches = vec![TractBranch {
        id: "appendix".into(),
        name: "Appendix".into(),
        elements: vec!["FJ2565".into()],
        concept: "FMA14542".into(),
        attached_to: "caecum".into(),
        welded_vertices: appendix.welded,
        volume: (appendix.volume * 1000.0).round() / 1000.0,
        stated_volume: (appendix.stated * 1000.0).round() / 1000.0,
    }];

    let bytes = container.to_bytes().unwrap_or_else(|e| fail(e));
    MeshContainer::from_bytes(&bytes).unwrap_or_else(|e| fail(format!("the written container does not read back: {e}")));
    let zip = dir.parent().unwrap_or(&dir).join("partof_BP3D_4.0_obj_99.zip");
    let tract = TractFile {
        version: 1,
        name: "Digestive tract (BodyParts3D, one adult male)".into(),
        units: "mm".into(),
        mesh_file: "digestive-bp3d.svfmesh".into(),
        organs: tract_organs,
        branches,
        provenance: Provenance {
            dataset: "BodyParts3D 4.0, part-of tree, OBJ reduced by 99% (partof_BP3D_4.0_obj_99.zip), elements FJ2563 to FJ2628 without the taeniae FJ2568 to FJ2570".into(),
            doi: "none recorded; https://dbarchive.biosciencedbc.jp/en/bodyparts3d/download.html".into(),
            licence: "CC BY-SA 2.1 Japan (the files' headers) and CC BY 4.0 (the README); this derived geometry is released under CC BY-SA".into(),
            attribution: "BodyParts3D, © The Database Center for Life Science licensed under CC Attribution 4.0 International. Modified: vertices at the same position merged, re-framed (Y up, Z anterior), small intestine grouped into its six sections.".into(),
            source_sha256: sha256_of(&zip),
            tool: "svf-core example digestive_adapt".into(),
            tool_commit: git_commit(),
            parameters: vec![
                ("contact_margin_mm".into(), CONTACT_MARGIN_MM.to_string()),
                ("far_patch_share".into(), FAR_SHARE.to_string()),
                ("levels".into(), options.levels.to_string()),
                ("smoothing_passes".into(), options.smoothing_passes.to_string()),
                ("centreline_spacing_mm".into(), SPACING_MM.to_string()),
                ("fragment_share".into(), mesh_repair::DEFAULT_MIN_COMPONENT_SHARE.to_string()),
            ],
            frame_transform: Some(matrix),
            body_volumes_mm3: stated_volumes,
            modified: true,
        },
    };
    let ron = tract.to_ron().unwrap_or_else(|e| fail(e));
    fs::create_dir_all(&out_dir).unwrap_or_else(|e| fail(e));
    fs::write(out_dir.join("digestive-bp3d.svfmesh"), &bytes).unwrap_or_else(|e| fail(e));
    fs::write(out_dir.join("digestive-bp3d.tract.ron"), &ron).unwrap_or_else(|e| fail(e));
    println!(
        "\nWrote digestive-bp3d.svfmesh ({:.2} MB, {} bodies) and digestive-bp3d.tract.ron ({} kB) to {}",
        bytes.len() as f64 / 1e6, container.bodies.len(), ron.len() / 1000, out_dir.display()
    );
}
