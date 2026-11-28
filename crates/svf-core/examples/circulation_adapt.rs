//! Fit the HRA lungs into the BodyParts3D thorax (`docs/circulation-adaptation.md`, steps D2 and B2).
//!
//! Usage: `cargo run --release -p svf-core --example circulation_adapt -- [<bp3d dir>] [<hra obj dir>] [<out dir>]`
//! Defaults: `datasets/bodyparts3d` (with `partof_element_parts.txt` and the elements unpacked into `circ-obj/`),
//! `datasets/hra/lung-male-v1.4/obj` (written by `tools/dataset-audits/hra-lung/glb_to_obj.py`) and `datasets/circulation/fit`.
//!
//! Each lung is fitted on its own at the hilum, with one scale shared by both lungs and an orientation within
//! `MAX_TURN_DEG` of the landmark fit of the bronchial trees. Then any lung vertex still inside a neighbouring organ is
//! pushed out. The report goes to stdout and to `<out dir>/fit-report.txt`; the fitted segments are written as OBJ files.
//! The tool exits non-zero, after writing the report, if a check in `CHECKS` fails.

use std::{collections::{BTreeMap, HashMap}, fmt::Write as _, fs, path::{Path, PathBuf}, process};

use svf_core::{centreline::winding_number, obj_import::{read_obj, ObjMesh}, region_surface::P3};

/// Grid spacing for the obstacle, lung and hilum grids, in millimetres.
const H: f64 = 2.0;
const MAX_TURN_DEG: f64 = 10.0;
const FAR_SHARE: f64 = 0.85;
const PUSH_RADIUS: f64 = 20.0;
const PUSH_SIGMA: f64 = 8.0;
const PUSH_ROUNDS: usize = 120;
const RESTARTS: usize = 12;

/// The checks (D2 as amended in B2, see the design's results section).
const ANCHOR_MEDIAN_MAX_MM: f64 = 7.0;
const PUSH_RMS_MAX_MM: f64 = 2.0;
const PUSH_P99_MAX_MM: f64 = 5.0;
const PUSH_MAX_MM: f64 = 15.0;
const LUNG_VOLUME_CM3: (f64, f64) = (1500.0, 3500.0);
const LUNG_GAP_MIN_MM: f64 = 10.0;

/// Organs the lungs must stay out of (FMA concept ids).
const OBSTACLES: [(&str, &str); 10] = [
    ("heart", "FMA7088"), ("liver", "FMA7197"), ("diaphragm", "FMA13295"), ("ribs", "FMA7480"), ("aorta", "FMA3734"),
    ("oesophagus", "FMA7131"), ("trachea", "FMA7394"), ("superior vena cava", "FMA4720"), ("inferior vena cava", "FMA10951"),
    ("pulmonary trunk", "FMA8612"),
];

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("circulation_adapt: {message}");
    process::exit(1);
}

// ------------------------------------------------------------------ small vector and matrix helpers

type M3 = [[f64; 3]; 3];

fn sub(a: P3, b: P3) -> P3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn add(a: P3, b: P3) -> P3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn mul(a: P3, s: f64) -> P3 { [a[0] * s, a[1] * s, a[2] * s] }
fn dot(a: P3, b: P3) -> f64 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn norm(a: P3) -> f64 { dot(a, a).sqrt() }
fn dist(a: P3, b: P3) -> f64 { norm(sub(a, b)) }
fn apply(m: &M3, v: P3) -> P3 { [dot(m[0], v), dot(m[1], v), dot(m[2], v)] }
fn apply_t(m: &M3, v: P3) -> P3 { [m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2], m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2], m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2]] }
fn matmul(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 { for j in 0..3 { r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum(); } }
    r
}
fn mean(points: &[P3]) -> P3 {
    let s = points.iter().fold([0.0; 3], |a, &p| add(a, p));
    mul(s, 1.0 / points.len() as f64)
}
/// Rotation by the rotation vector `r` (axis times angle, radians).
fn rodrigues(r: P3) -> M3 {
    let angle = norm(r);
    if angle < 1e-12 { return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]; }
    let k = mul(r, 1.0 / angle);
    let (s, c) = angle.sin_cos();
    let kx = [[0.0, -k[2], k[1]], [k[2], 0.0, -k[0]], [-k[1], k[0], 0.0]];
    let kk = matmul(&kx, &kx);
    let mut m = [[0.0; 3]; 3];
    for i in 0..3 { for j in 0..3 { m[i][j] = f64::from(u8::from(i == j)) + s * kx[i][j] + (1.0 - c) * kk[i][j]; } }
    m
}

/// Horn's method: the scale and rotation that carry `src` onto `dst` in the least-squares sense, about their centroids.
fn horn(src: &[P3], dst: &[P3]) -> (f64, M3) {
    let (cs, cd) = (mean(src), mean(dst));
    let mut s = [[0.0; 3]; 3];
    let mut var = 0.0;
    for (a, b) in src.iter().zip(dst) {
        let (a, b) = (sub(*a, cs), sub(*b, cd));
        var += dot(a, a);
        for i in 0..3 { for j in 0..3 { s[i][j] += a[i] * b[j]; } }
    }
    let n = [
        [s[0][0] + s[1][1] + s[2][2], s[1][2] - s[2][1], s[2][0] - s[0][2], s[0][1] - s[1][0]],
        [s[1][2] - s[2][1], s[0][0] - s[1][1] - s[2][2], s[0][1] + s[1][0], s[2][0] + s[0][2]],
        [s[2][0] - s[0][2], s[0][1] + s[1][0], -s[0][0] + s[1][1] - s[2][2], s[1][2] + s[2][1]],
        [s[0][1] - s[1][0], s[2][0] + s[0][2], s[1][2] + s[2][1], -s[0][0] - s[1][1] + s[2][2]],
    ];
    let q = top_eigenvector(n);
    let (w, x, y, z) = (q[0], q[1], q[2], q[3]);
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    let along: f64 = src.iter().zip(dst).map(|(a, b)| dot(sub(*b, cd), apply(&r, sub(*a, cs)))).sum();
    (along / var, r)
}

/// The eigenvector of the largest eigenvalue of a symmetric 4 by 4 matrix, by cyclic Jacobi sweeps.
fn top_eigenvector(mut a: [[f64; 4]; 4]) -> [f64; 4] {
    let mut v = [[0.0; 4]; 4];
    for (i, row) in v.iter_mut().enumerate() { row[i] = 1.0; }
    for _ in 0..60 {
        let off: f64 = (0..4).flat_map(|i| (0..4).map(move |j| (i, j))).filter(|(i, j)| i != j).map(|(i, j)| a[i][j] * a[i][j]).sum();
        if off < 1e-24 { break; }
        for p in 0..3 {
            for q in p + 1..4 {
                if a[p][q].abs() < 1e-300 { continue; }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let (c, s) = (1.0 / (t * t + 1.0).sqrt(), t / (t * t + 1.0).sqrt());
                for k in 0..4 { let (x, y) = (a[k][p], a[k][q]); a[k][p] = c * x - s * y; a[k][q] = s * x + c * y; }
                for k in 0..4 { let (x, y) = (a[p][k], a[q][k]); a[p][k] = c * x - s * y; a[q][k] = s * x + c * y; }
                for k in 0..4 { let (x, y) = (v[k][p], v[k][q]); v[k][p] = c * x - s * y; v[k][q] = s * x + c * y; }
            }
        }
    }
    let best = (0..4).max_by(|&i, &j| a[i][i].total_cmp(&a[j][j])).unwrap_or(0);
    [v[0][best], v[1][best], v[2][best], v[3][best]]
}

// ------------------------------------------------------------------ grids

/// A regular grid of cubic cells of side `H`, with the first cell's corner at `lo`.
#[derive(Clone)]
struct Grid { lo: P3, n: [usize; 3] }

impl Grid {
    fn around(lo: P3, hi: P3) -> Self {
        let n = |a: usize| (((hi[a] - lo[a]) / H).ceil() as usize).max(1);
        Self { lo, n: [n(0), n(1), n(2)] }
    }
    fn len(&self) -> usize { self.n[0] * self.n[1] * self.n[2] }
    fn index(&self, i: usize, j: usize, k: usize) -> usize { (i * self.n[1] + j) * self.n[2] + k }
    /// The cell holding `p`, clamped to the grid.
    fn cell(&self, p: P3) -> [usize; 3] {
        let c = |a: usize| (((p[a] - self.lo[a]) / H).floor().max(0.0) as usize).min(self.n[a] - 1);
        [c(0), c(1), c(2)]
    }
    fn at(&self, values: &[f32], p: P3) -> f64 {
        let c = self.cell(p);
        f64::from(values[self.index(c[0], c[1], c[2])])
    }
}

/// Set the cells inside one closed mesh, by casting a ray along z through every column of cell centres.
fn fill(g: &Grid, points: &[P3], triangles: &[[u32; 3]], occupied: &mut [bool]) {
    let mut columns: HashMap<(usize, usize), Vec<f64>> = HashMap::new();
    for t in triangles {
        let (a, b, c) = (points[t[0] as usize], points[t[1] as usize], points[t[2] as usize]);
        let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if d.abs() < 1e-12 { continue; }
        let range = |axis: usize| {
            let lo = a[axis].min(b[axis]).min(c[axis]);
            let hi = a[axis].max(b[axis]).max(c[axis]);
            (((lo - g.lo[axis]) / H - 0.5).floor() as i64, ((hi - g.lo[axis]) / H - 0.5).ceil() as i64)
        };
        let (x0, x1) = range(0);
        let (y0, y1) = range(1);
        for i in x0.max(0)..=x1.min(g.n[0] as i64 - 1) {
            let x = g.lo[0] + (i as f64 + 0.5) * H + 1e-5;
            for j in y0.max(0)..=y1.min(g.n[1] as i64 - 1) {
                let y = g.lo[1] + (j as f64 + 0.5) * H + 1.3e-5;
                let l1 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
                let l2 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
                let l3 = 1.0 - l1 - l2;
                if l1 >= 0.0 && l2 >= 0.0 && l3 >= 0.0 {
                    columns.entry((i as usize, j as usize)).or_default().push(l1 * a[2] + l2 * b[2] + l3 * c[2]);
                }
            }
        }
    }
    for ((i, j), mut zs) in columns {
        zs.sort_by(f64::total_cmp);
        let ks: Vec<usize> = zs.iter().map(|z| (((z - g.lo[2]) / H).round().max(0.0) as usize).min(g.n[2])).collect();
        for pair in ks.chunks_exact(2) {
            for k in pair[0]..pair[1] { occupied[g.index(i, j, k)] = true; }
        }
    }
}

/// Distance, in millimetres, from every cell to the nearest cell with `feature` set (exact Euclidean, by separable
/// lower envelopes of parabolas, Felzenszwalb and Huttenlocher).
fn distance_to(g: &Grid, feature: &[bool]) -> Vec<f32> {
    const FAR: f64 = 1e18;
    let mut f: Vec<f64> = feature.iter().map(|&b| if b { 0.0 } else { FAR }).collect();
    for axis in 0..3 {
        let len = g.n[axis];
        let (mut line, mut out) = (vec![0.0; len], vec![0.0; len]);
        let (mut v, mut z) = (vec![0usize; len], vec![0.0; len + 1]);
        let (a, b) = match axis { 0 => (1, 2), 1 => (0, 2), _ => (0, 1) };
        for p in 0..g.n[a] {
            for q in 0..g.n[b] {
                let at = |t: usize| match axis { 0 => g.index(t, p, q), 1 => g.index(p, t, q), _ => g.index(p, q, t) };
                for t in 0..len { line[t] = f[at(t)]; }
                let mut k = 0usize;
                let mut s;
                v[0] = 0; z[0] = f64::NEG_INFINITY; z[1] = f64::INFINITY;
                for t in 1..len {
                    loop {
                        s = ((line[t] + (t * t) as f64) - (line[v[k]] + (v[k] * v[k]) as f64)) / (2.0 * t as f64 - 2.0 * v[k] as f64);
                        if s <= z[k] && k > 0 { k -= 1; } else { break; }
                    }
                    if s <= z[k] { v[k] = t; continue; }
                    k += 1; v[k] = t; z[k] = s; z[k + 1] = f64::INFINITY;
                }
                k = 0;
                for t in 0..len {
                    while z[k + 1] < t as f64 { k += 1; }
                    let dx = t as f64 - v[k] as f64;
                    out[t] = dx * dx + line[v[k]];
                }
                for t in 0..len { f[at(t)] = out[t]; }
            }
        }
    }
    f.iter().map(|&d2| (d2.min(FAR).sqrt() * H) as f32).collect()
}

// ------------------------------------------------------------------ the data

/// FMA concept id to its element ids, in file order, from `partof_element_parts.txt`.
fn element_table(dir: &Path) -> BTreeMap<String, Vec<String>> {
    let path = dir.join("partof_element_parts.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
    let mut table: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() == 3 && parts[0].starts_with("FMA") { table.entry(parts[0].to_owned()).or_default().push(parts[2].trim().to_owned()); }
    }
    table
}

struct Named { name: String, mesh: ObjMesh }

fn concept(table: &BTreeMap<String, Vec<String>>, dir: &Path, fma: &str) -> Vec<Named> {
    let ids = table.get(fma).unwrap_or_else(|| fail(format!("{fma} is not in partof_element_parts.txt")));
    ids.iter().map(|id| {
        let path = dir.join("circ-obj").join(format!("{id}.obj"));
        let mesh = read_obj(&path).unwrap_or_else(|e| fail(format!("{e} (unpack the elements of {fma} into circ-obj/)")));
        Named { name: mesh.header_value("English name").unwrap_or("").to_owned(), mesh }
    }).collect()
}

fn all_points(parts: &[&Named]) -> Vec<P3> { parts.iter().flat_map(|n| n.mesh.points.iter().copied()).collect() }

/// The points at least `FAR_SHARE` as far from `from` as the farthest point.
fn far_end(points: &[P3], from: P3) -> Vec<P3> {
    let far = points.iter().map(|&p| dist(p, from)).fold(0.0, f64::max);
    points.iter().copied().filter(|&p| dist(p, from) >= FAR_SHARE * far).collect()
}

fn nearest(points: &[P3], p: P3) -> f64 { points.iter().map(|&q| dist(p, q)).fold(f64::INFINITY, f64::min) }

fn key_bp(name: &str) -> String {
    let n = name.to_lowercase();
    let side = if n.starts_with("left") || n.contains("lingular") { 'l' } else { 'r' };
    let n = n.strip_prefix("left ").or_else(|| n.strip_prefix("right ")).unwrap_or(&n).replace(" segmental bronchial tree", "").replace(" bronchial tree", "");
    let n = match n.as_str() { "superior lingular" => "lingula superior".to_owned(), "inferior lingular" => "lingula inferior".to_owned(), _ => n };
    format!("{side}:{n}")
}

fn key_hra(path: &str) -> Option<String> {
    if !path.contains("tertiary_bronchi_") { return None; }
    let leaf = path.rsplit('/').next()?.strip_prefix("VH_M_")?;
    let (side, rest) = if let Some(r) = leaf.strip_prefix("left_") { ('l', r) } else { ('r', leaf.strip_prefix("right_")?) };
    Some(format!("{side}:{}", rest.strip_suffix("_bronchus").unwrap_or(rest).replace('_', " ")))
}

/// One HRA lung: its segments (as unique vertices), and the points the fit uses.
struct Lung {
    side: char,
    /// Unique vertices (rounded to 1 micrometre), and each segment's triangles in them, with the node path.
    vertices: Vec<P3>,
    segments: Vec<(String, Vec<[u32; 3]>)>,
    hilum: Vec<P3>,
    anchors: Vec<(String, Vec<P3>)>,
}

fn load_lung(hra_dir: &Path, side: char, anchors: Vec<(String, Vec<P3>)>) -> Lung {
    let index_path = hra_dir.join("index.tsv");
    let index = fs::read_to_string(&index_path).unwrap_or_else(|e| fail(format!("{}: {e}", index_path.display())));
    let marker = format!("VH_M_lungs_{}/", side.to_ascii_uppercase());
    let mut unique: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    let mut raw: Vec<(String, Vec<P3>, Vec<[u32; 3]>)> = Vec::new();
    let mut hilum = Vec::new();
    for line in index.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 3 || !cols[2].contains(&marker) { continue; }
        let is_segment = cols[2].ends_with("bronchopulmonary_segment");
        if !is_segment && !cols[2].contains("hilum") { continue; }
        let mesh = read_obj(&hra_dir.join(cols[0])).unwrap_or_else(|e| fail(e));
        if is_segment {
            for p in &mesh.points { unique.insert([(p[0] * 1000.0).round() as i64, (p[1] * 1000.0).round() as i64, (p[2] * 1000.0).round() as i64], 0); }
            raw.push((cols[2].to_owned(), mesh.points, mesh.triangles));
        } else {
            hilum.extend(mesh.points);
        }
    }
    let keys: Vec<[i64; 3]> = unique.keys().copied().collect();
    for (i, k) in keys.iter().enumerate() { unique.insert(*k, i); }
    let vertices: Vec<P3> = keys.iter().map(|k| [k[0] as f64 / 1000.0, k[1] as f64 / 1000.0, k[2] as f64 / 1000.0]).collect();
    let segments = raw.into_iter().map(|(path, points, triangles)| {
        let map: Vec<u32> = points.iter().map(|p| unique[&[(p[0] * 1000.0).round() as i64, (p[1] * 1000.0).round() as i64, (p[2] * 1000.0).round() as i64]] as u32).collect();
        (path, triangles.iter().map(|t| [map[t[0] as usize], map[t[1] as usize], map[t[2] as usize]]).collect())
    }).collect();
    if hilum.is_empty() { fail(format!("no hilum pieces for the {side} lung in {}", index_path.display())); }
    Lung { side, vertices, segments, hilum, anchors }
}

// ------------------------------------------------------------------ the fit

struct Pose { scale: f64, rotation: M3, shift: P3, turn_deg: f64 }

struct Fit<'a> {
    prior: M3,
    prior_scale: f64,
    lungs: &'a [Lung; 2],
    centre_hra: [P3; 2],
    centre_bp: [P3; 2],
    obstacle: &'a Grid,
    depth: &'a [f32],
    hilum_grids: [(Grid, Vec<f32>); 2],
    anchor_weight: [Vec<f64>; 2],
}

impl Fit<'_> {
    fn poses(&self, x: &[f64; 13]) -> [Pose; 2] {
        let scale = self.prior_scale * x[0].exp();
        let one = |k: usize| {
            let r = [x[1 + 6 * k], x[2 + 6 * k], x[3 + 6 * k]];
            Pose { scale, rotation: matmul(&rodrigues(r), &self.prior), shift: add(self.centre_bp[k], [x[4 + 6 * k], x[5 + 6 * k], x[6 + 6 * k]]), turn_deg: norm(r).to_degrees() }
        };
        [one(0), one(1)]
    }
    fn forward(&self, k: usize, pose: &Pose, p: P3) -> P3 { add(mul(apply(&pose.rotation, sub(p, self.centre_hra[k])), pose.scale), pose.shift) }
    fn cost(&self, x: &[f64; 13]) -> f64 {
        let poses = self.poses(x);
        let mut total = 0.0;
        for (k, pose) in poses.iter().enumerate() {
            let lung = &self.lungs[k];
            let overlap: f64 = lung.vertices.iter().map(|&p| { let d = self.obstacle.at(self.depth, self.forward(k, pose, p)); d * d }).sum::<f64>() / lung.vertices.len() as f64;
            let (grid, to_hilum) = &self.hilum_grids[k];
            let mut anchors = 0.0;
            let mut at = 0;
            for (_, part) in &lung.anchors {
                for &a in part {
                    let back = add(apply_t(&pose.rotation, mul(sub(a, pose.shift), 1.0 / pose.scale)), self.centre_hra[k]);
                    let d = grid.at(to_hilum, back) * pose.scale;
                    anchors += self.anchor_weight[k][at] * d * d;
                    at += 1;
                }
            }
            total += 20.0 * overlap + anchors + 5.0 * (pose.turn_deg - MAX_TURN_DEG).max(0.0).powi(2);
        }
        total
    }
}

/// A fixed pseudo-random sequence, so reruns are identical.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((self.0 >> 11) as f64) / ((1u64 << 53) as f64) }
    fn normal(&mut self) -> f64 { (0..12).map(|_| self.next()).sum::<f64>() - 6.0 }
}

/// Compass search: try each coordinate both ways, halve the steps when nothing improves.
fn compass(fit: &Fit, start: [f64; 13]) -> ([f64; 13], f64) {
    let first = [0.05, 0.03, 0.03, 0.03, 5.0, 5.0, 5.0, 0.03, 0.03, 0.03, 5.0, 5.0, 5.0];
    let floor = [0.001, 0.0005, 0.0005, 0.0005, 0.25, 0.25, 0.25, 0.0005, 0.0005, 0.0005, 0.25, 0.25, 0.25];
    let (mut x, mut step) = (start, first);
    let mut best = fit.cost(&x);
    for _ in 0..4000 {
        let mut moved = false;
        for i in 0..13 {
            for sign in [1.0, -1.0] {
                let mut y = x;
                y[i] += sign * step[i];
                let c = fit.cost(&y);
                if c < best { best = c; x = y; moved = true; }
            }
        }
        if !moved {
            if (0..13).all(|i| step[i] <= floor[i]) { break; }
            for i in 0..13 { step[i] = (step[i] * 0.5).max(floor[i]); }
        }
    }
    (x, best)
}

/// Spatial hash over points for fixed-radius neighbour lists.
fn neighbours(points: &[P3], radius: f64) -> Vec<Vec<u32>> {
    let key = |p: P3| [(p[0] / radius).floor() as i64, (p[1] / radius).floor() as i64, (p[2] / radius).floor() as i64];
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    for (i, &p) in points.iter().enumerate() { cells.entry(key(p)).or_default().push(i as u32); }
    points.iter().map(|&p| {
        let c = key(p);
        let mut found: Vec<u32> = Vec::new();
        for dx in -1..=1 { for dy in -1..=1 { for dz in -1..=1 {
            if let Some(list) = cells.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) {
                found.extend(list.iter().copied().filter(|&j| dist(points[j as usize], p) <= radius));
            }
        } } }
        found.sort_unstable();
        found
    }).collect()
}

/// The unit direction of steepest decrease of the smoothed depth, at `p`, pointing out of the obstacles.
///
/// In a part one cell thick the smoothed depth is symmetric and its gradient vanishes. There the direction is towards
/// the free neighbouring cell on the side of the cell centre that `p` lies on.
fn outward(g: &Grid, depth: &[f32], smooth: &[f32], p: P3) -> P3 {
    let c = g.cell(p);
    let at = |i: usize, j: usize, k: usize| f64::from(smooth[g.index(i.min(g.n[0] - 1), j.min(g.n[1] - 1), k.min(g.n[2] - 1))]);
    let (i, j, k) = (c[0].max(1), c[1].max(1), c[2].max(1));
    let grad = [at(i + 1, j, k) - at(i - 1, j, k), at(i, j + 1, k) - at(i, j - 1, k), at(i, j, k + 1) - at(i, j, k - 1)];
    if norm(grad) > 1e-6 { return mul(grad, -1.0 / norm(grad)); }
    let centre = [g.lo[0] + (c[0] as f64 + 0.5) * H, g.lo[1] + (c[1] as f64 + 0.5) * H, g.lo[2] + (c[2] as f64 + 0.5) * H];
    let off = sub(p, centre);
    let mut best = ([0.0; 3], f64::NEG_INFINITY);
    for axis in 0..3 {
        for sign in [-1.0_f64, 1.0] {
            let mut n = [c[0] as i64, c[1] as i64, c[2] as i64];
            n[axis] += sign as i64;
            if (0..3).any(|a| n[a] < 0 || n[a] >= g.n[a] as i64) || depth[g.index(n[0] as usize, n[1] as usize, n[2] as usize)] > 0.0 { continue; }
            let mut dir = [0.0; 3];
            dir[axis] = sign;
            if sign * off[axis] > best.1 { best = (dir, sign * off[axis]); }
        }
    }
    best.0
}

/// A 1-2-1 blur along each axis.
fn blur(g: &Grid, values: &[f32]) -> Vec<f32> {
    let mut cur = values.to_vec();
    for axis in 0..3 {
        let mut next = cur.clone();
        for i in 0..g.n[0] { for j in 0..g.n[1] { for k in 0..g.n[2] {
            let at = |d: i64| {
                let mut c = [i, j, k];
                c[axis] = (c[axis] as i64 + d).clamp(0, g.n[axis] as i64 - 1) as usize;
                cur[g.index(c[0], c[1], c[2])]
            };
            next[g.index(i, j, k)] = 0.25 * at(-1) + 0.5 * at(0) + 0.25 * at(1);
        } } }
        cur = next;
    }
    cur
}

/// The distance from `p` to the triangle `abc` (Ericson, Real-Time Collision Detection, 5.1.5).
fn point_triangle(p: P3, a: P3, b: P3, c: P3) -> f64 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 { return dist(p, a); }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 { return dist(p, b); }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 { return dist(p, add(a, mul(ab, d1 / (d1 - d3)))); }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 { return dist(p, c); }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 { return dist(p, add(a, mul(ac, d2 / (d2 - d6)))); }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return dist(p, add(b, mul(sub(c, b), w)));
    }
    let denom = 1.0 / (va + vb + vc);
    dist(p, add(a, add(mul(ab, vb * denom), mul(ac, vc * denom))))
}

/// Exact check against the obstacle meshes themselves, not the grid: how many of `points` lie inside one (winding
/// number over one half), and the deepest, as the distance to that mesh's surface.
fn exact_penetration(obstacles: &[Named], points: &[P3]) -> (usize, f64) {
    let boxes: Vec<(P3, P3)> = obstacles.iter().map(|o| {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in &o.mesh.points { for a in 0..3 { lo[a] = lo[a].min(p[a]); hi[a] = hi[a].max(p[a]); } }
        (lo, hi)
    }).collect();
    let (mut count, mut deepest) = (0, 0.0_f64);
    for &p in points {
        let mut worst: Option<f64> = None;
        for (o, (lo, hi)) in obstacles.iter().zip(&boxes) {
            if (0..3).any(|a| p[a] < lo[a] || p[a] > hi[a]) || winding_number(&o.mesh.points, &o.mesh.triangles, p).abs() < 0.5 { continue; }
            let d = o.mesh.triangles.iter().map(|t| point_triangle(p, o.mesh.points[t[0] as usize], o.mesh.points[t[1] as usize], o.mesh.points[t[2] as usize])).fold(f64::INFINITY, f64::min);
            worst = Some(worst.map_or(d, |w| w.max(d)));
        }
        if let Some(d) = worst { count += 1; deepest = deepest.max(d); }
    }
    (count, deepest)
}

fn percentile(sorted: &[f64], q: f64) -> f64 { sorted[(((sorted.len() - 1) as f64) * q).round() as usize] }

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bp_dir = PathBuf::from(args.get(1).map_or("datasets/bodyparts3d", String::as_str));
    let hra_dir = PathBuf::from(args.get(2).map_or("datasets/hra/lung-male-v1.4/obj", String::as_str));
    let out_dir = PathBuf::from(args.get(3).map_or("datasets/circulation/fit", String::as_str));
    let mut report = String::new();
    macro_rules! say { ($($t:tt)*) => {{ let _ = writeln!(report, $($t)*); }}; }
    let table = element_table(&bp_dir);

    // --- BP3D: the obstacles
    let g = Grid::around([-170.0, -250.0, 950.0], [180.0, 30.0, 1430.0]);
    let mut occupied = vec![false; g.len()];
    say!("Obstacles (BodyParts3D, grid {} x {} x {} cells of {H} mm)", g.n[0], g.n[1], g.n[2]);
    let mut obstacle_meshes: Vec<Named> = Vec::new();
    for (name, fma) in OBSTACLES {
        for part in concept(&table, &bp_dir, fma) { fill(&g, &part.mesh.points, &part.mesh.triangles, &mut occupied); obstacle_meshes.push(part); }
        say!("  {name:<20} {fma}");
    }
    let outside: Vec<bool> = occupied.iter().map(|&b| !b).collect();
    let depth: Vec<f32> = distance_to(&g, &outside).iter().zip(&occupied).map(|(&d, &o)| if o { d } else { 0.0 }).collect();
    let smooth = blur(&g, &depth);

    // --- landmarks: the orientation prior
    let mut trees: BTreeMap<String, Vec<P3>> = BTreeMap::new();
    for fma in ["FMA7309", "FMA7310"] {
        for part in concept(&table, &bp_dir, fma) {
            if part.name.to_lowercase().contains("bronchial tree") { trees.entry(key_bp(&part.name)).or_default().extend(part.mesh.points.iter().copied()); }
        }
    }
    let index = fs::read_to_string(hra_dir.join("index.tsv")).unwrap_or_else(|e| fail(format!("{}/index.tsv: {e}", hra_dir.display())));
    let mut hra_marks: BTreeMap<String, P3> = BTreeMap::new();
    for line in index.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() == 3 {
            if let Some(key) = key_hra(cols[2]) { hra_marks.insert(key, mean(&read_obj(&hra_dir.join(cols[0])).unwrap_or_else(|e| fail(e)).points)); }
        }
    }
    let pairs: Vec<(&String, P3, P3)> = hra_marks.iter().filter_map(|(k, &a)| trees.get(k).map(|t| (k, a, mean(t)))).collect();
    let (prior_scale, prior) = horn(&pairs.iter().map(|p| p.1).collect::<Vec<_>>(), &pairs.iter().map(|p| p.2).collect::<Vec<_>>());
    say!("\nLandmark fit of the bronchial trees: {} pairs, scale {prior_scale:.3}", pairs.len());
    let (from, to) = (mean(&pairs.iter().map(|p| p.1).collect::<Vec<_>>()), mean(&pairs.iter().map(|p| p.2).collect::<Vec<_>>()));
    let landmark_rms = (pairs.iter().map(|p| dist(add(mul(apply(&prior, sub(p.1, from)), prior_scale), to), p.2).powi(2)).sum::<f64>() / pairs.len() as f64).sqrt();
    say!("  landmark residual rms {landmark_rms:.1} mm (a single transform for both lungs does not hold, which is why each lung is fitted at its hilum)");

    // --- BP3D: the hilum anchors
    let trachea = concept(&table, &bp_dir, "FMA7394");
    let trachea_points = all_points(&trachea.iter().collect::<Vec<_>>());
    let carina = *trachea_points.iter().min_by(|a, b| a[2].total_cmp(&b[2])).unwrap_or_else(|| fail("no trachea"));
    let atrium = concept(&table, &bp_dir, "FMA9465");
    let atrium_points = all_points(&atrium.iter().collect::<Vec<_>>());
    let atrium_centre = mean(&atrium_points);
    let trunk = concept(&table, &bp_dir, "FMA8612");
    let trunk_centre = mean(&all_points(&trunk.iter().collect::<Vec<_>>()));
    let mut lungs = Vec::new();
    for (side, bronchus, artery, artery_name, veins) in [
        ('r', "FMA7395", "FMA50872", "Right pulmonary artery", ["FMA49914", "FMA49911"]),
        ('l', "FMA7396", "FMA50873", "Left pulmonary artery", ["FMA49916", "FMA49913"]),
    ] {
        let mut anchors = Vec::new();
        let b = concept(&table, &bp_dir, bronchus);
        anchors.push(("bronchus".to_owned(), far_end(&all_points(&b.iter().collect::<Vec<_>>()), carina)));
        let a = concept(&table, &bp_dir, artery);
        let trunk_part = a.iter().find(|n| n.name == artery_name).unwrap_or_else(|| fail(format!("no element named '{artery_name}' in {artery}")));
        anchors.push(("pulmonary artery".to_owned(), far_end(&trunk_part.mesh.points, trunk_centre)));
        for vein in veins {
            let parts = concept(&table, &bp_dir, vein);
            let touching = parts.iter().min_by(|x, y| {
                let d = |n: &Named| n.mesh.points.iter().map(|&p| nearest(&atrium_points, p)).fold(f64::INFINITY, f64::min);
                d(x).total_cmp(&d(y))
            }).unwrap_or_else(|| fail(format!("no elements for {vein}")));
            anchors.push((format!("pulmonary vein {vein}"), far_end(&touching.mesh.points, atrium_centre)));
        }
        lungs.push(load_lung(&hra_dir, side, anchors));
    }
    let lungs: [Lung; 2] = lungs.try_into().unwrap_or_else(|_| fail("two lungs expected"));

    // --- the fit
    let hilum_grids = [0, 1].map(|k| {
        let h = &lungs[k].hilum;
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in h { for a in 0..3 { lo[a] = lo[a].min(p[a]); hi[a] = hi[a].max(p[a]); } }
        let grid = Grid::around(sub(lo, [100.0; 3]), add(hi, [100.0; 3]));
        let mut feature = vec![false; grid.len()];
        for &p in h { let c = grid.cell(p); feature[grid.index(c[0], c[1], c[2])] = true; }
        let values = distance_to(&grid, &feature);
        (grid, values)
    });
    let anchor_weight = [0, 1].map(|k| {
        let mut w: Vec<f64> = lungs[k].anchors.iter().flat_map(|(_, part)| vec![1.0 / part.len() as f64; part.len()]).collect();
        let total: f64 = w.iter().sum();
        for x in &mut w { *x /= total; }
        w
    });
    let centre_hra = [mean(&lungs[0].hilum), mean(&lungs[1].hilum)];
    let centre_bp = [0, 1].map(|k| mean(&lungs[k].anchors.iter().flat_map(|(_, p)| p.iter().copied()).collect::<Vec<_>>()));
    let fit = Fit { prior, prior_scale, lungs: &lungs, centre_hra, centre_bp, obstacle: &g, depth: &depth, hilum_grids, anchor_weight };
    let mut rng = Lcg(20_261_128);
    let (mut best, mut best_cost) = compass(&fit, [0.0; 13]);
    for _ in 1..RESTARTS {
        let scale = [0.05, 0.03, 0.03, 0.03, 5.0, 5.0, 5.0, 0.03, 0.03, 0.03, 5.0, 5.0, 5.0];
        let mut start = best;
        for i in 0..13 { start[i] += rng.normal() * scale[i]; }
        let (x, c) = compass(&fit, start);
        if c < best_cost { best = x; best_cost = c; }
    }
    let poses = fit.poses(&best);
    say!("\nFit (cost {best_cost:.3}): shared scale {:.3}; turn from the landmark orientation: right {:.1} deg, left {:.1} deg", poses[0].scale, poses[0].turn_deg, poses[1].turn_deg);

    // --- the push, per lung, and the measurements
    let mut failures: Vec<String> = Vec::new();
    let mut fitted: Vec<Vec<P3>> = Vec::new();
    let mut volumes = [0.0; 2];
    for (k, lung) in lungs.iter().enumerate() {
        let name = if lung.side == 'r' { "Right" } else { "Left" };
        let start: Vec<P3> = lung.vertices.iter().map(|&p| fit.forward(k, &poses[k], p)).collect();
        let hilum: Vec<P3> = lung.hilum.iter().map(|&p| fit.forward(k, &poses[k], p)).collect();
        say!("\n{name} lung ({} vertices, {} segments)", start.len(), lung.segments.len());
        for (part, points) in &lung.anchors {
            let mut d: Vec<f64> = points.iter().map(|&a| nearest(&hilum, a)).collect();
            d.sort_by(f64::total_cmp);
            let median = percentile(&d, 0.5);
            say!("  anchor {part:<28} median {median:5.1} mm, 95th percentile {:5.1} mm", percentile(&d, 0.95));
            if median > ANCHOR_MEDIAN_MAX_MM { failures.push(format!("{name} {part}: median anchor distance {median:.1} mm is over {ANCHOR_MEDIAN_MAX_MM} mm")); }
        }
        let inside = start.iter().filter(|&&p| g.at(&depth, p) > 0.0).count();
        say!("  before the push: {inside} vertices ({:.1} %) inside a neighbour, deepest {:.1} mm", 100.0 * inside as f64 / start.len() as f64, start.iter().map(|&p| g.at(&depth, p)).fold(0.0, f64::max));
        let near = neighbours(&start, PUSH_RADIUS);
        let weights: Vec<Vec<f64>> = near.iter().enumerate().map(|(i, list)| list.iter().map(|&j| (-(dist(start[j as usize], start[i]).powi(2)) / (2.0 * PUSH_SIGMA * PUSH_SIGMA)).exp()).collect()).collect();
        let mut points = start.clone();
        let mut rounds = 0;
        for round in 0..PUSH_ROUNDS {
            rounds = round;
            let raw: Vec<Option<P3>> = points.iter().map(|&p| { let d = g.at(&depth, p); (d > 0.0).then(|| mul(outward(&g, &depth, &smooth, p), d + 1.0)) }).collect();
            if raw.iter().all(Option::is_none) { break; }
            // Every vertex takes the smoothed move of its neighbourhood; one inside a neighbour takes its own move when
            // that is the larger, so the push never stalls on the smoothing.
            let moves: Vec<P3> = (0..points.len()).map(|i| {
                let (mut s, mut w) = ([0.0; 3], 0.0);
                for (n, &j) in near[i].iter().enumerate() { if let Some(rj) = raw[j as usize] { s = add(s, mul(rj, weights[i][n])); } w += weights[i][n]; }
                let smoothed = mul(s, 1.0 / w);
                match raw[i] { Some(r) if norm(smoothed) < norm(r) => r, _ => smoothed }
            }).collect();
            for (p, m) in points.iter_mut().zip(&moves) { *p = add(*p, mul(*m, 0.5)); }
        }
        let left_inside = points.iter().filter(|&&p| g.at(&depth, p) > 0.0).count();
        let mut moved: Vec<f64> = points.iter().zip(&start).map(|(&a, &b)| dist(a, b)).collect();
        let rms = (moved.iter().map(|d| d * d).sum::<f64>() / moved.len() as f64).sqrt();
        moved.sort_by(f64::total_cmp);
        let max = *moved.last().unwrap_or(&0.0);
        let p99 = percentile(&moved, 0.99);
        let over5 = moved.iter().filter(|&&d| d > 5.0).count();
        say!("  push: {rounds} rounds; {left_inside} vertices left inside a neighbour; moved rms {rms:.2} mm, 95th percentile {:.1} mm, 99th {p99:.1} mm, maximum {max:.1} mm; {over5} vertices moved over 5 mm", percentile(&moved, 0.95));
        if p99 > PUSH_P99_MAX_MM { failures.push(format!("{name}: push 99th percentile {p99:.1} mm is over {PUSH_P99_MAX_MM} mm")); }
        if left_inside > 0 { failures.push(format!("{name}: {left_inside} vertices still inside a neighbour")); }
        let (exact, deepest) = exact_penetration(&obstacle_meshes, &points);
        say!("  exact check against the meshes: {exact} vertices inside a neighbour, deepest {deepest:.2} mm (the grid cannot see less than one cell, {H} mm)");
        if deepest > H { failures.push(format!("{name}: a vertex is {deepest:.2} mm inside a neighbour, more than one grid cell")); }
        if rms > PUSH_RMS_MAX_MM { failures.push(format!("{name}: push rms {rms:.2} mm is over {PUSH_RMS_MAX_MM} mm")); }
        if max > PUSH_MAX_MM { failures.push(format!("{name}: push maximum {max:.1} mm is over {PUSH_MAX_MM} mm")); }
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in &points { for a in 0..3 { lo[a] = lo[a].min(p[a]); hi[a] = hi[a].max(p[a]); } }
        let vg = Grid::around(sub(lo, [10.0; 3]), add(hi, [10.0; 3]));
        let mut solid = vec![false; vg.len()];
        // The segments are not closed one by one (only the lobes are), so the lung is filled as one mesh.
        let all: Vec<[u32; 3]> = lung.segments.iter().flat_map(|(_, tris)| tris.iter().copied()).collect();
        fill(&vg, &points, &all, &mut solid);
        volumes[k] = solid.iter().filter(|&&b| b).count() as f64 * H.powi(3) / 1000.0;
        say!("  volume {:.0} cm3 (HRA as supplied: {:.0} cm3 at scale 1)", volumes[k], volumes[k] / poses[k].scale.powi(3));
        if volumes[k] < LUNG_VOLUME_CM3.0 || volumes[k] > LUNG_VOLUME_CM3.1 { failures.push(format!("{name}: volume {:.0} cm3 is outside {} to {}", volumes[k], LUNG_VOLUME_CM3.0, LUNG_VOLUME_CM3.1)); }
        fitted.push(points);
    }
    let gap = fitted[0].iter().map(|&p| nearest(&fitted[1], p)).fold(f64::INFINITY, f64::min);
    say!("\nClosest points of the two lungs: {gap:.1} mm");
    if gap < LUNG_GAP_MIN_MM { failures.push(format!("the lungs are {gap:.1} mm apart, under {LUNG_GAP_MIN_MM} mm")); }
    say!("Total volume of both lungs, tissue included: {:.0} cm3. For comparison, textbook figures (citation owed): about 2.4 litres of air in both lungs at rest and about 6 litres at full capacity, so this fit is drawn near full capacity", volumes[0] + volumes[1]);
    say!("\nChecks: anchors <= {ANCHOR_MEDIAN_MAX_MM} mm, push rms <= {PUSH_RMS_MAX_MM} mm, 99th percentile <= {PUSH_P99_MAX_MM} mm, maximum <= {PUSH_MAX_MM} mm, no vertex deeper than one cell inside a neighbour (exact check), volumes {} to {} cm3, lungs >= {LUNG_GAP_MIN_MM} mm apart", LUNG_VOLUME_CM3.0, LUNG_VOLUME_CM3.1);
    if failures.is_empty() { say!("RESULT: all checks pass"); } else { for f in &failures { say!("FAILED: {f}"); } }

    // --- write
    fs::create_dir_all(&out_dir).unwrap_or_else(|e| fail(format!("{}: {e}", out_dir.display())));
    for (k, lung) in lungs.iter().enumerate() {
        for (n, (path, tris)) in lung.segments.iter().enumerate() {
            let leaf = path.rsplit('/').next().unwrap_or("segment");
            let mut text = format!("# Source : HRA 3D Reference Organ for Lung, Male v1.4, fitted into the BodyParts3D frame (circulation_adapt)\n# Licence : CC BY 4.0\n# Node path : {path}\n# English name : {leaf}\n");
            let mut used: Vec<u32> = tris.iter().flatten().copied().collect();
            used.sort_unstable();
            used.dedup();
            for &v in &used { let p = fitted[k][v as usize]; let _ = writeln!(text, "v {:.4} {:.4} {:.4}", p[0], p[1], p[2]); }
            for t in tris { let at = |v: u32| used.binary_search(&v).unwrap_or(0) + 1; let _ = writeln!(text, "f {} {} {}", at(t[0]), at(t[1]), at(t[2])); }
            fs::write(out_dir.join(format!("{}-{n:02}-{leaf}.obj", lung.side)), text).unwrap_or_else(|e| fail(e));
        }
    }
    fs::write(out_dir.join("fit-report.txt"), &report).unwrap_or_else(|e| fail(e));
    print!("{report}");
    if !failures.is_empty() { process::exit(2); }
}
