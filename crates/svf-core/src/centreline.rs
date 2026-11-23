//! Centrelines of tube-like and bag-like surfaces from a harmonic field (`docs/digestive-adaptation.md`, D2, D3, B3).
//!
//! On a surface, solve Laplace's equation with u = 0 on an entry patch and u = 1 on an exit patch. On a closed surface
//! with two disc-like patches (an annulus), a harmonic field with constant values on the two boundaries has no
//! interior critical points, so each level set is one ring around the tube. The length-weighted centroid of each ring
//! is a centreline point. The field depends only on the surface itself, so neighbouring loops of a coil cannot capture
//! a ring the way a slicing plane can.
//!
//! The discrete field uses cotangent weights with negative weights clamped to a small positive value (so a discrete
//! maximum principle holds), solved by Jacobi-preconditioned conjugate gradient. A level set that breaks into several
//! rings is counted (`split_levels`); [`centreline`] then retries with uniform weights and keeps the better result,
//! recording which it used.

use std::collections::HashMap;

use crate::region_surface::P3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CentrelineError {
    /// The entry or exit patch is empty.
    EmptyPatch,
    /// The two patches share a vertex.
    PatchesOverlap,
    /// A vertex index is outside the points.
    BadIndex,
    /// Conjugate gradient did not converge.
    NoConvergence { iterations: usize },
    /// No level set crossed the surface (the patches cover it all).
    NoRings,
}

impl std::fmt::Display for CentrelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyPatch => write!(f, "an end patch has no vertices"),
            Self::PatchesOverlap => write!(f, "the entry and exit patches share a vertex"),
            Self::BadIndex => write!(f, "a vertex index is outside the points"),
            Self::NoConvergence { iterations } => write!(f, "the harmonic field did not converge in {iterations} iterations"),
            Self::NoRings => write!(f, "no level set crosses the surface between the patches"),
        }
    }
}

impl std::error::Error for CentrelineError {}

/// Edge weights of the Laplacian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weights {
    /// Cotangent weights, negatives clamped (the default; close to the smooth Laplace-Beltrami operator).
    Cotangent,
    /// Every edge weighs 1 (the fallback; insensitive to badly shaped triangles).
    Uniform,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CentrelineOptions {
    /// Level sets taken between the two patches.
    pub levels: usize,
    /// Passes of light smoothing (each moves an inner point a quarter of the way to its neighbours' mean).
    pub smoothing_passes: usize,
    /// Points in the result, evenly spaced by arc length, ends included.
    pub samples: usize,
}

impl Default for CentrelineOptions {
    fn default() -> Self {
        Self { levels: 64, smoothing_passes: 2, samples: 48 }
    }
}

/// A centreline from the entry patch to the exit patch.
#[derive(Clone, Debug, PartialEq)]
pub struct Centreline {
    /// From the entry patch's centroid to the exit patch's centroid, evenly spaced.
    pub points: Vec<P3>,
    /// The weights the kept result used.
    pub weights: Weights,
    /// Level sets that broke into more than one ring (their points use all rings' segments).
    pub split_levels: usize,
    /// Level sets that crossed the surface.
    pub rings: usize,
}

impl Centreline {
    /// Total length.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.points.windows(2).map(|w| dist(w[0], w[1])).sum()
    }
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dist(a: P3, b: P3) -> f64 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

fn lerp(a: P3, b: P3, t: f64) -> P3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// The mean of some points.
#[must_use]
pub fn centroid_of(points: &[P3], vertices: &[u32]) -> P3 {
    let n = vertices.len() as f64;
    let mut c = [0.0; 3];
    for &v in vertices {
        for k in 0..3 {
            c[k] += points[v as usize][k] / n;
        }
    }
    c
}

/// The vertices of surface A within `margin` of the closest approach between A's and B's vertices: where A touches B.
/// Ascending vertex order. Empty only when either surface has no points.
#[must_use]
pub fn contact_patch(a: &[P3], b: &[P3], margin: f64) -> Vec<u32> {
    let nearest: Vec<f64> = a.iter().map(|p| b.iter().map(|q| dist(*p, *q)).fold(f64::INFINITY, f64::min)).collect();
    let least = nearest.iter().copied().fold(f64::INFINITY, f64::min);
    (0..a.len() as u32).filter(|&i| nearest[i as usize] <= least + margin).collect()
}

/// For an end with no neighbour: the vertices whose distance from the centroid of `from` is at least `share` of the
/// greatest such distance. Ascending vertex order.
#[must_use]
pub fn far_patch(points: &[P3], from: &[u32], share: f64) -> Vec<u32> {
    let c = centroid_of(points, from);
    let d: Vec<f64> = points.iter().map(|p| dist(*p, c)).collect();
    let far = d.iter().copied().fold(0.0, f64::max);
    (0..points.len() as u32).filter(|&i| d[i as usize] >= share * far).collect()
}

/// Symmetric edge weights of the surface Laplacian.
fn edge_weights(points: &[P3], triangles: &[[u32; 3]], weights: Weights) -> HashMap<(u32, u32), f64> {
    let mut w: HashMap<(u32, u32), f64> = HashMap::new();
    for t in triangles {
        for k in 0..3 {
            let (i, j, o) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let key = (i.min(j), i.max(j));
            let value = match weights {
                Weights::Uniform => 0.5, // each interior edge is seen from two triangles
                Weights::Cotangent => {
                    let (a, b) = (sub(points[i as usize], points[o as usize]), sub(points[j as usize], points[o as usize]));
                    let s = dot(cross(a, b), cross(a, b)).sqrt();
                    if s > 0.0 { 0.5 * dot(a, b) / s } else { 0.0 }
                }
            };
            *w.entry(key).or_default() += value;
        }
    }
    if weights == Weights::Cotangent {
        let positive: Vec<f64> = w.values().copied().filter(|&v| v > 0.0).collect();
        let mean = if positive.is_empty() { 1.0 } else { positive.iter().sum::<f64>() / positive.len() as f64 };
        let floor = 1e-3 * mean;
        for v in w.values_mut() {
            *v = v.max(floor);
        }
    }
    w
}

/// The harmonic field: u = 0 on `zero`, u = 1 on `one`, discrete Laplace equation elsewhere.
///
/// # Errors
/// Empty or overlapping patches, a bad index, or no convergence.
pub fn harmonic_field(points: &[P3], triangles: &[[u32; 3]], zero: &[u32], one: &[u32], weights: Weights) -> Result<Vec<f64>, CentrelineError> {
    if zero.is_empty() || one.is_empty() {
        return Err(CentrelineError::EmptyPatch);
    }
    let n = points.len();
    if zero.iter().chain(one).chain(triangles.iter().flatten()).any(|&v| v as usize >= n) {
        return Err(CentrelineError::BadIndex);
    }
    let mut fixed: Vec<Option<f64>> = vec![None; n];
    for &v in zero {
        fixed[v as usize] = Some(0.0);
    }
    for &v in one {
        if fixed[v as usize].is_some() {
            return Err(CentrelineError::PatchesOverlap);
        }
        fixed[v as usize] = Some(1.0);
    }
    // Free unknowns.
    let free: Vec<usize> = (0..n).filter(|&v| fixed[v].is_none()).collect();
    let mut slot = vec![usize::MAX; n];
    for (k, &v) in free.iter().enumerate() {
        slot[v] = k;
    }
    let m = free.len();
    let mut diag = vec![0.0; m];
    let mut rhs = vec![0.0; m];
    let mut off: Vec<Vec<(usize, f64)>> = vec![Vec::new(); m];
    let mut ws: Vec<((u32, u32), f64)> = edge_weights(points, triangles, weights).into_iter().collect();
    ws.sort_by(|a, b| a.0.cmp(&b.0)); // deterministic summation order
    for ((i, j), w) in ws {
        for (a, b) in [(i as usize, j as usize), (j as usize, i as usize)] {
            if slot[a] == usize::MAX {
                continue;
            }
            diag[slot[a]] += w;
            match fixed[b] {
                Some(value) => rhs[slot[a]] += w * value,
                None => off[slot[a]].push((slot[b], w)),
            }
        }
    }
    // Jacobi-preconditioned conjugate gradient on (D - W) x = rhs.
    let apply = |x: &[f64], out: &mut [f64]| {
        for r in 0..m {
            out[r] = diag[r] * x[r] - off[r].iter().map(|&(c, w)| w * x[c]).sum::<f64>();
        }
    };
    let mut x = vec![0.5; m];
    let mut ax = vec![0.0; m];
    apply(&x, &mut ax);
    let mut r: Vec<f64> = (0..m).map(|k| rhs[k] - ax[k]).collect();
    let mut z: Vec<f64> = (0..m).map(|k| if diag[k] > 0.0 { r[k] / diag[k] } else { r[k] }).collect();
    let mut p = z.clone();
    let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
    let norm_b = rhs.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
    let max_iter = 20 * m.max(50);
    let mut ap = vec![0.0; m];
    let mut converged = m == 0;
    for _ in 0..max_iter {
        if r.iter().map(|v| v * v).sum::<f64>().sqrt() <= 1e-11 * norm_b {
            converged = true;
            break;
        }
        apply(&p, &mut ap);
        let pap: f64 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
        if pap <= 0.0 {
            break;
        }
        let alpha = rz / pap;
        for k in 0..m {
            x[k] += alpha * p[k];
            r[k] -= alpha * ap[k];
        }
        for k in 0..m {
            z[k] = if diag[k] > 0.0 { r[k] / diag[k] } else { r[k] };
        }
        let rz_new: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let beta = rz_new / rz;
        rz = rz_new;
        for k in 0..m {
            p[k] = z[k] + beta * p[k];
        }
    }
    if !converged && r.iter().map(|v| v * v).sum::<f64>().sqrt() > 1e-11 * norm_b {
        return Err(CentrelineError::NoConvergence { iterations: max_iter });
    }
    Ok((0..n).map(|v| fixed[v].unwrap_or_else(|| x[slot[v]])).collect())
}

/// One level set: the length-weighted centroid of its longest ring, and how many separate rings it has. `None` when
/// it does not cross. When a level splits (a small extra ring near a patch edge, typically), the longest ring is the
/// one around the tube.
fn level_ring(points: &[P3], triangles: &[[u32; 3]], u: &[f64], level: f64) -> Option<(P3, usize)> {
    let mut segments: Vec<((u32, u32), (u32, u32))> = Vec::new();
    let mut weighted: Vec<(P3, f64)> = Vec::new(); // per segment: midpoint and length
    for t in triangles {
        let above = t.map(|v| u[v as usize] >= level);
        if above[0] == above[1] && above[1] == above[2] {
            continue;
        }
        let mut ends = Vec::with_capacity(2);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if above[k] != above[(k + 1) % 3] {
                let (ua, ub) = (u[a as usize], u[b as usize]);
                let s = (level - ua) / (ub - ua);
                ends.push(((a.min(b), a.max(b)), lerp(points[a as usize], points[b as usize], s)));
            }
        }
        if ends.len() == 2 {
            weighted.push((lerp(ends[0].1, ends[1].1, 0.5), dist(ends[0].1, ends[1].1)));
            segments.push((ends[0].0, ends[1].0));
        }
    }
    if segments.is_empty() {
        return None;
    }
    // Rings: segments joined where they share a crossed edge.
    let mut ids: HashMap<(u32, u32), usize> = HashMap::new();
    for (a, b) in &segments {
        for e in [a, b] {
            let next = ids.len();
            ids.entry(*e).or_insert(next);
        }
    }
    let mut parent: Vec<usize> = (0..ids.len()).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for (a, b) in &segments {
        let (x, y) = (find(&mut parent, ids[a]), find(&mut parent, ids[b]));
        if x != y {
            parent[x.max(y)] = x.min(y);
        }
    }
    let rings = (0..parent.len()).filter(|&i| find(&mut parent, i) == i).count();
    // Length and weighted sum per ring; keep the longest (ties: the ring found first, so the result is deterministic).
    let mut per_ring: Vec<(usize, f64, P3)> = Vec::new();
    for (seg, &(mid, len)) in segments.iter().zip(&weighted) {
        let root = find(&mut parent, ids[&seg.0]);
        let entry = match per_ring.iter_mut().find(|r| r.0 == root) {
            Some(r) => r,
            None => {
                per_ring.push((root, 0.0, [0.0; 3]));
                per_ring.last_mut().expect("just pushed")
            }
        };
        entry.1 += len;
        for k in 0..3 {
            entry.2[k] += mid[k] * len;
        }
    }
    let best = per_ring.iter().fold(None::<&(usize, f64, P3)>, |b, r| if b.is_none_or(|b| r.1 > b.1) { Some(r) } else { b })?;
    if best.1 <= 0.0 {
        return None;
    }
    Some((best.2.map(|s| s / best.1), rings))
}

/// Taubin smoothing (a shrinking step, then a slightly larger inflating one): removes point-to-point jitter without
/// pulling a curve towards its centre of curvature, as plain averaging does. The ends stay put.
pub fn smooth(line: &mut [P3], passes: usize) {
    const LAMBDA: f64 = 0.5;
    const MU: f64 = -0.53;
    for _ in 0..passes {
        for factor in [LAMBDA, MU] {
            let old = line.to_vec();
            for i in 1..line.len().saturating_sub(1) {
                for k in 0..3 {
                    line[i][k] = old[i][k] + factor * (0.5 * (old[i - 1][k] + old[i + 1][k]) - old[i][k]);
                }
            }
        }
    }
}

/// Generalised winding number of a closed outward surface around `q`: about 1 inside, 0 outside (sums over
/// several closed shells, so 0.5 is the inside threshold for a body made of shells that touch).
#[must_use]
pub fn winding_number(points: &[P3], triangles: &[[u32; 3]], q: P3) -> f64 {
    let mut total = 0.0;
    for t in triangles {
        let [a, b, c] = t.map(|v| sub(points[v as usize], q));
        let (la, lb, lc) = (dot(a, a).sqrt(), dot(b, b).sqrt(), dot(c, c).sqrt());
        let num = dot(a, cross(b, c));
        let den = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
        total += 2.0 * num.atan2(den);
    }
    total / (4.0 * std::f64::consts::PI)
}

/// `samples` points evenly spaced by arc length along a polyline, ends included.
#[must_use]
pub fn resample(line: &[P3], samples: usize) -> Vec<P3> {
    if line.len() < 2 || samples < 2 {
        return line.to_vec();
    }
    let mut cumulative = vec![0.0];
    for w in line.windows(2) {
        cumulative.push(cumulative.last().unwrap() + dist(w[0], w[1]));
    }
    let total = *cumulative.last().unwrap();
    let mut out = Vec::with_capacity(samples);
    let mut seg = 0;
    for s in 0..samples {
        let target = total * s as f64 / (samples - 1) as f64;
        while seg + 1 < line.len() - 1 && cumulative[seg + 1] < target {
            seg += 1;
        }
        let span = cumulative[seg + 1] - cumulative[seg];
        let t = if span > 0.0 { ((target - cumulative[seg]) / span).clamp(0.0, 1.0) } else { 0.0 };
        out.push(lerp(line[seg], line[seg + 1], t));
    }
    out
}

fn trace(points: &[P3], triangles: &[[u32; 3]], entry: &[u32], exit: &[u32], options: &CentrelineOptions, weights: Weights) -> Result<Centreline, CentrelineError> {
    let u = harmonic_field(points, triangles, entry, exit, weights)?;
    let mut line = vec![centroid_of(points, entry)];
    let mut split_levels = 0;
    let mut rings = 0;
    for k in 1..options.levels {
        let level = k as f64 / options.levels as f64;
        if let Some((c, count)) = level_ring(points, triangles, &u, level) {
            line.push(c);
            rings += 1;
            if count > 1 {
                split_levels += 1;
            }
        }
    }
    if rings == 0 {
        return Err(CentrelineError::NoRings);
    }
    line.push(centroid_of(points, exit));
    smooth(&mut line, options.smoothing_passes);
    Ok(Centreline { points: resample(&line, options.samples), weights, split_levels, rings })
}

/// The centreline from `entry` to `exit`. Uses cotangent weights; if any level set splits, retries with uniform
/// weights and keeps whichever has fewer split levels (cotangent on a tie).
///
/// # Errors
/// As [`harmonic_field`], or no level set crosses.
pub fn centreline(points: &[P3], triangles: &[[u32; 3]], entry: &[u32], exit: &[u32], options: &CentrelineOptions) -> Result<Centreline, CentrelineError> {
    let cot = trace(points, triangles, entry, exit, options, Weights::Cotangent)?;
    if cot.split_levels == 0 {
        return Ok(cot);
    }
    let uni = trace(points, triangles, entry, exit, options, Weights::Uniform)?;
    Ok(if uni.split_levels < cot.split_levels { uni } else { cot })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, TAU};

    /// A tube swept along `curve(s)` for s in [0, 1] with a frame from `normal(s)`, radius r, open at both ends.
    /// Returns points, triangles, and the vertex rings at each end.
    fn tube(curve: impl Fn(f64) -> P3, normal: impl Fn(f64) -> P3, r: f64, along: usize, around: usize) -> (Vec<P3>, Vec<[u32; 3]>, Vec<u32>, Vec<u32>) {
        let mut p = Vec::new();
        for i in 0..=along {
            let s = i as f64 / along as f64;
            let c = curve(s);
            let h = 1e-6;
            let tangent = {
                let d = sub(curve((s + h).min(1.0)), curve((s - h).max(0.0)));
                let l = dot(d, d).sqrt();
                d.map(|v| v / l)
            };
            let n0 = normal(s);
            let n = {
                let d = dot(n0, tangent);
                let v = sub(n0, tangent.map(|t| t * d));
                let l = dot(v, v).sqrt();
                v.map(|x| x / l)
            };
            let b = cross(tangent, n);
            for j in 0..around {
                let a = TAU * j as f64 / around as f64;
                p.push([0, 1, 2].map(|k| c[k] + r * (a.cos() * n[k] + a.sin() * b[k])));
            }
        }
        let mut t = Vec::new();
        let idx = |i: usize, j: usize| (i * around + j % around) as u32;
        for i in 0..along {
            for j in 0..around {
                t.push([idx(i, j), idx(i + 1, j), idx(i + 1, j + 1)]);
                t.push([idx(i, j), idx(i + 1, j + 1), idx(i, j + 1)]);
            }
        }
        let first = (0..around as u32).collect();
        let last = ((along * around) as u32..((along + 1) * around) as u32).collect();
        (p, t, first, last)
    }

    const R: f64 = 10.0;
    const RT: f64 = 2.0;

    fn quarter_torus(s: f64) -> P3 {
        let phi = FRAC_PI_2 * s;
        [R * phi.cos(), R * phi.sin(), 0.0]
    }

    fn torus_core_distance(p: P3) -> f64 {
        ((p[0] * p[0] + p[1] * p[1]).sqrt() - R).hypot(p[2])
    }

    #[test]
    fn an_open_quarter_torus_gives_its_core_circle() {
        let (p, t, a, b) = tube(quarter_torus, |_| [0.0, 0.0, 1.0], RT, 60, 24);
        let c = centreline(&p, &t, &a, &b, &CentrelineOptions::default()).unwrap();
        assert_eq!((c.weights, c.split_levels), (Weights::Cotangent, 0));
        let worst = c.points.iter().map(|&q| torus_core_distance(q)).fold(0.0, f64::max);
        eprintln!("open torus: worst {worst:.4} (limit {:.2}), length {:.3}", 0.1 * RT, c.length());
        assert!(worst < 0.1 * RT, "worst distance from the core {worst}");
        assert!(dist(c.points[0], quarter_torus(0.0)) < 0.2 * RT);
        assert!(dist(*c.points.last().unwrap(), quarter_torus(1.0)) < 0.2 * RT);
        let analytic = FRAC_PI_2 * R;
        assert!((c.length() - analytic).abs() < 0.03 * analytic, "length {} vs {analytic}", c.length());
    }

    #[test]
    fn a_closed_quarter_torus_gives_its_core_circle_away_from_the_caps() {
        let (p, t, _, _) = tube(quarter_torus, |_| [0.0, 0.0, 1.0], RT, 60, 24);
        let (_, closed) = crate::mesh_repair::close(&p, &t).unwrap();
        // The end patches: the two cap centres and the rings around them, as contact with a neighbour would give.
        let near = |target: P3| -> Vec<u32> {
            (0..closed.points.len() as u32).filter(|&v| dist(closed.points[v as usize], target) <= RT * 1.01).collect()
        };
        let (a, b) = (near(quarter_torus(0.0)), near(quarter_torus(1.0)));
        assert!(a.len() > 20 && b.len() > 20);
        let c = centreline(&closed.points, &closed.triangles, &a, &b, &CentrelineOptions::default()).unwrap();
        assert_eq!(c.split_levels, 0);
        let inner = &c.points[3..c.points.len() - 3];
        let worst = inner.iter().map(|&q| torus_core_distance(q)).fold(0.0, f64::max);
        let all = c.points.iter().map(|&q| torus_core_distance(q)).fold(0.0, f64::max);
        eprintln!("closed torus: worst inner {worst:.4}, worst including the cap ends {all:.4} (limit {:.2})", 0.1 * RT);
        assert!(worst < 0.1 * RT, "worst distance from the core {worst}");
        assert!(dist(c.points[0], quarter_torus(0.0)) < 0.2 * RT);
        assert!(dist(*c.points.last().unwrap(), quarter_torus(1.0)) < 0.2 * RT);
    }

    #[test]
    fn a_closed_capsule_gives_its_axis() {
        // Cylinder radius 2, length 12 along z, closed with hemispheres: a latitude-longitude sphere stretched.
        let (rings, around) = (40, 24);
        let mut p = vec![[0.0, 0.0, -6.0 - RT]];
        for i in 1..rings {
            let theta = std::f64::consts::PI * i as f64 / rings as f64; // 0 at the bottom pole
            let z = -RT * theta.cos();
            let rho = RT * theta.sin();
            let z = if z < 0.0 { z - 6.0 } else { z + 6.0 };
            for j in 0..around {
                let a = TAU * j as f64 / around as f64;
                p.push([rho * a.cos(), rho * a.sin(), z]);
            }
        }
        p.push([0.0, 0.0, 6.0 + RT]);
        let top = (p.len() - 1) as u32;
        let ring = |i: usize, j: usize| (1 + (i - 1) * around + j % around) as u32;
        let mut t = Vec::new();
        for j in 0..around {
            t.push([0, ring(1, j + 1), ring(1, j)]);
            t.push([top, ring(rings - 1, j), ring(rings - 1, j + 1)]);
        }
        for i in 1..rings - 1 {
            for j in 0..around {
                t.push([ring(i, j), ring(i, j + 1), ring(i + 1, j + 1)]);
                t.push([ring(i, j), ring(i + 1, j + 1), ring(i + 1, j)]);
            }
        }
        assert!(crate::region_surface::is_closed_manifold(&t));
        assert!(crate::region_surface::signed_volume(&p, &t) > 0.0);
        let a: Vec<u32> = (0..p.len() as u32).filter(|&v| p[v as usize][2] < -6.0 - 0.5 * RT).collect();
        let b: Vec<u32> = (0..p.len() as u32).filter(|&v| p[v as usize][2] > 6.0 + 0.5 * RT).collect();
        let c = centreline(&p, &t, &a, &b, &CentrelineOptions::default()).unwrap();
        assert_eq!(c.split_levels, 0);
        let worst = c.points.iter().map(|q| q[0].hypot(q[1])).fold(0.0, f64::max);
        eprintln!("capsule: worst {worst:.2e} (limit {:.2}), length {:.3}", 0.1 * RT, c.length());
        assert!(worst < 0.1 * RT, "worst distance from the axis {worst}");
        assert!(c.points.windows(2).all(|w| w[1][2] > w[0][2]), "the points run from entry to exit");
    }

    #[test]
    fn a_tight_helix_does_not_jump_between_turns() {
        // Three turns, pitch 4.4 with tube radius 2: neighbouring turns are 0.4 apart.
        let (turns, radius, pitch) = (3.0, 8.0, 4.4);
        let helix = move |s: f64| {
            let a = TAU * turns * s;
            [radius * a.cos(), radius * a.sin(), pitch * turns * s]
        };
        let (p, t, a, b) = tube(helix, |_| [0.0, 0.0, 1.0], RT, 240, 20);
        let c = centreline(&p, &t, &a, &b, &CentrelineOptions { samples: 120, ..CentrelineOptions::default() }).unwrap();
        assert_eq!(c.split_levels, 0);
        let dense: Vec<P3> = (0..=6000).map(|i| helix(i as f64 / 6000.0)).collect();
        let worst = c
            .points
            .iter()
            .map(|&q| dense.iter().map(|&h| dist(q, h)).fold(f64::INFINITY, f64::min))
            .fold(0.0, f64::max);
        // The design's limit is 0.2 r; this holds 0.1 r, so a regression shows (Taubin smoothing keeps it near 0.06 r).
        let analytic = turns * (TAU * radius).hypot(pitch);
        eprintln!("helix: worst {worst:.4} (limit {:.2}), length {:.2} (analytic {analytic:.2})", 0.1 * RT, c.length());
        assert!(worst < 0.1 * RT, "worst distance from the helix {worst}");
        assert!((c.length() - analytic).abs() < 0.02 * analytic, "length {} vs {analytic}", c.length());
        // Monotone progress: height never goes back by more than a fraction of a turn.
        assert!(c.points.windows(2).all(|w| w[1][2] > w[0][2] - 0.1), "the line runs along the coil");
    }

    #[test]
    fn contact_and_far_patches() {
        let a = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
        let b = vec![[3.5, 0.0, 0.0], [4.0, 0.0, 0.0]];
        assert_eq!(contact_patch(&a, &b, 1.5), vec![2, 3]);
        assert_eq!(far_patch(&a, &[3], 0.95), vec![4]);
    }

    #[test]
    fn bad_inputs_are_refused() {
        let (p, t, a, b) = tube(quarter_torus, |_| [0.0, 0.0, 1.0], RT, 10, 8);
        assert_eq!(harmonic_field(&p, &t, &[], &b, Weights::Cotangent), Err(CentrelineError::EmptyPatch));
        assert_eq!(harmonic_field(&p, &t, &a, &a, Weights::Cotangent), Err(CentrelineError::PatchesOverlap));
        assert_eq!(harmonic_field(&p, &t, &[9999], &b, Weights::Cotangent), Err(CentrelineError::BadIndex));
    }

    #[test]
    fn the_winding_number_tells_inside_from_outside() {
        let (p, t, _, _) = tube(quarter_torus, |_| [0.0, 0.0, 1.0], RT, 30, 16);
        let (_, closed) = crate::mesh_repair::close(&p, &t).unwrap();
        let inside = winding_number(&closed.points, &closed.triangles, quarter_torus(0.5));
        let outside = winding_number(&closed.points, &closed.triangles, [0.0, 0.0, 0.0]);
        assert!((inside - 1.0).abs() < 1e-9 && outside.abs() < 1e-9, "{inside} {outside}");
    }

    /// Smoke test on the real upper tract when the local dataset is present: no split rings, and the share of
    /// centreline points inside each organ. Reports; asserts only that the tubes stay inside.
    #[test]
    fn the_upper_tract_centrelines_when_present() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../datasets/bodyparts3d/gut-obj");
        if !dir.exists() {
            eprintln!("skipped: {} not present", dir.display());
            return;
        }
        let load = |id: u32| {
            let m = crate::obj_import::read_obj(&dir.join(format!("FJ{id}.obj"))).unwrap();
            crate::mesh_repair::close(&m.points, &m.triangles).unwrap().1
        };
        let (oes, sto, duo, jej) = (load(2563), load(2564), load(2573), load(2606));
        let margin = 1.5;
        let oes_exit = contact_patch(&oes.points, &sto.points, margin);
        let oes_entry = far_patch(&oes.points, &oes_exit, 0.95);
        let cases = [
            ("oesophagus", &oes, oes_entry, oes_exit, true),
            ("stomach", &sto, contact_patch(&sto.points, &oes.points, margin), contact_patch(&sto.points, &duo.points, margin), false),
            ("duodenum", &duo, contact_patch(&duo.points, &sto.points, margin), contact_patch(&duo.points, &jej.points, margin), true),
        ];
        for (name, organ, entry, exit, tube_like) in cases {
            let c = centreline(&organ.points, &organ.triangles, &entry, &exit, &CentrelineOptions::default())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let inner = &c.points[1..c.points.len() - 1];
            let inside = inner.iter().filter(|&&q| winding_number(&organ.points, &organ.triangles, q) > 0.5).count();
            eprintln!(
                "{name}: patches {} and {} vertices, {:?}, rings {}, split levels {}, length {:.0} mm, inside {inside}/{}",
                entry.len(), exit.len(), c.weights, c.rings, c.split_levels, c.length(), inner.len()
            );
            if tube_like {
                assert_eq!(inside, inner.len(), "{name}: a centreline point is outside the organ");
            }
        }
    }

    #[test]
    fn resampling_spaces_points_evenly() {
        let line = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 3.0, 0.0]];
        let r = resample(&line, 5);
        assert_eq!(r.len(), 5);
        assert_eq!(r[0], [0.0, 0.0, 0.0]);
        assert_eq!(r[4], [1.0, 3.0, 0.0]);
        let steps: Vec<f64> = r.windows(2).map(|w| dist(w[0], w[1])).collect();
        assert!(steps.iter().all(|s| (s - 1.0).abs() < 1e-12), "{steps:?}");
    }
}
