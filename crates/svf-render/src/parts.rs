//! The part path of the renderer (`docs/circulation-adaptation.md`, "Performance"): a structure's authored mesh is
//! uploaded once, and each frame only a small table of per-part maps, colours and opacities is written. The vertex
//! shader moves each vertex by its part's map. This module holds the pure work of that path, so it can be tested
//! without a GPU: packing a part's state for the shader, finding which index ranges to draw, and ordering the
//! see-through triangles farthest first.

use bytemuck::{Pod, Zeroable};

/// One part's state as the shader reads it (`mesh_parts.wgsl`, `PartData`): the 3x4 map as rows, the matrix that
/// carries normals (the inverse transpose of the map's linear part) as rows, a colour that replaces the vertex
/// colour when `colour[3]` is 1 (linear light), and the opacity in `opacity[0]`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct PartGpu {
    pub(crate) rows: [[f32; 4]; 3],
    pub(crate) normal_rows: [[f32; 4]; 3],
    pub(crate) colour: [f32; 4],
    pub(crate) opacity: [f32; 4],
}

impl PartGpu {
    /// The identity map, the vertex colours and full opacity: what particles use.
    pub(crate) const IDENTITY: Self = Self {
        rows: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        normal_rows: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
        colour: [0.0; 4],
        opacity: [1.0, 0.0, 0.0, 0.0],
    };

    /// `matrix` is the part's map (rows, f64), `colour` a replacement colour already in linear light, `opacity` 0 to 1.
    pub(crate) fn new(matrix: &[[f64; 4]; 3], colour: Option<[f64; 3]>, opacity: f64) -> Self {
        let normal = normal_matrix(matrix);
        Self {
            rows: matrix.map(|row| row.map(|v| v as f32)),
            normal_rows: normal.map(|row| [row[0] as f32, row[1] as f32, row[2] as f32, 0.0]),
            colour: colour.map_or([0.0; 4], |c| [c[0] as f32, c[1] as f32, c[2] as f32, 1.0]),
            opacity: [opacity as f32, 0.0, 0.0, 0.0],
        }
    }
}

/// The matrix that carries a surface normal under the map: the inverse transpose of its linear part. Only the
/// direction matters (the shader normalises), so a singular map gives the linear part itself.
pub(crate) fn normal_matrix(m: &[[f64; 4]; 3]) -> [[f64; 3]; 3] {
    let a = [[m[0][0], m[0][1], m[0][2]], [m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]];
    // The cofactor matrix is the inverse transpose times the determinant; its direction is what is wanted, and
    // dividing by the determinant's size keeps it near unit size.
    let cofactor = [
        [a[1][1] * a[2][2] - a[1][2] * a[2][1], a[1][2] * a[2][0] - a[1][0] * a[2][2], a[1][0] * a[2][1] - a[1][1] * a[2][0]],
        [a[0][2] * a[2][1] - a[0][1] * a[2][2], a[0][0] * a[2][2] - a[0][2] * a[2][0], a[0][1] * a[2][0] - a[0][0] * a[2][1]],
        [a[0][1] * a[1][2] - a[0][2] * a[1][1], a[0][2] * a[1][0] - a[0][0] * a[1][2], a[0][0] * a[1][1] - a[0][1] * a[1][0]],
    ];
    let det = a[0][0] * cofactor[0][0] + a[0][1] * cofactor[0][1] + a[0][2] * cofactor[0][2];
    if !det.is_finite() || det.abs() < 1e-300 {
        return a;
    }
    let size = det.abs();
    cofactor.map(|row| row.map(|v| v / size))
}

/// Index runs `(first index, index count)` covering the triangles of the listed ranges, in triangle order, with
/// ranges that follow one another joined into one run. `ranges` are `(first triangle, triangle count)`.
pub(crate) fn index_runs(ranges: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut sorted: Vec<(u32, u32)> = ranges.iter().copied().filter(|r| r.1 > 0).collect();
    sorted.sort_unstable();
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for (first, count) in sorted {
        match runs.last_mut() {
            Some(last) if last.0 + last.1 == first * 3 => last.1 += count * 3,
            _ => runs.push((first * 3, count * 3)),
        }
    }
    runs
}

/// The order that draws the triangles with the largest `keys` (squared distances from the eye) first, ties in their
/// given order: the same order as sorting by key, largest first, then by position. A stable radix sort on the keys'
/// bits (finite keys of zero or more order as their bits do), so it costs a few passes over the list, not a
/// comparison sort.
#[cfg(test)]
pub(crate) fn far_first(keys: &[f32]) -> Vec<u32> {
    let n = keys.len();
    // Largest first: sort the complement of the bits ascending.
    let flipped: Vec<u32> = keys.iter().map(|k| !k.max(0.0).to_bits()).collect();
    let mut order: Vec<u32> = (0..n as u32).collect();
    let mut scratch = vec![0u32; n];
    for pass in 0..4 {
        let shift = pass * 8;
        let mut counts = [0usize; 257];
        for &i in &order {
            counts[((flipped[i as usize] >> shift) & 0xff) as usize + 1] += 1;
        }
        if counts.iter().any(|&c| c == n) {
            continue; // every key has the same byte here: this pass would not move anything
        }
        for b in 0..256 {
            counts[b + 1] += counts[b];
        }
        for &i in &order {
            let b = ((flipped[i as usize] >> shift) & 0xff) as usize;
            scratch[counts[b]] = i;
            counts[b] += 1;
        }
        std::mem::swap(&mut order, &mut scratch);
    }
    order
}

/// Buffers the see-through sort reuses from one frame to the next, so a sort allocates nothing once warm.
#[derive(Default)]
pub(crate) struct SortScratch {
    pairs: Vec<(u32, u32)>,
    spare: Vec<(u32, u32)>,
}

/// Bits of the key sorted per radix pass.
const RADIX_BITS: u32 = 8;
const RADIX: usize = 1 << RADIX_BITS;
const PASSES: usize = 32usize.div_ceil(RADIX_BITS as usize);

/// The see-through triangles of the listed ranges as a triangle list (three vertex indices each), farthest from the eye
/// first (ties in range then triangle order): exactly the order `far_first` gives for the same keys. `rows` is each
/// range's placement (a 3x4 matrix) and `ranges` are `(first triangle, triangle count)`; a triangle's centroid is moved by
/// its range's placement and its key is the squared distance of that point from `eye`.
///
/// Made to stream memory: each triangle is one `(key, triangle)` pair, sorted by a stable radix sort whose histograms are
/// all counted while the pairs are made, so each pass only moves pairs, and the pairs are read and written in order
/// instead of the keys being read through an index list. At 300,000 triangles that is the difference between being
/// limited by the cache and not.
pub(crate) fn order_translucent(
    scratch: &mut SortScratch,
    ranges: &[(u32, u32)],
    rows: &[[[f32; 4]; 3]],
    centroids: &[[f32; 3]],
    triangles: &[[u32; 3]],
    eye: [f32; 3],
    out: &mut Vec<[u32; 3]>,
) {
    let SortScratch { pairs, spare } = scratch;
    pairs.clear();
    let mut counts = [[0usize; RADIX + 1]; PASSES];
    for (&(first, count), m) in ranges.iter().zip(rows) {
        for t in first..first + count {
            let c = centroids[t as usize];
            let mut d = 0.0f32;
            for axis in 0..3 {
                let w = m[axis][0] * c[0] + m[axis][1] * c[1] + m[axis][2] * c[2] + m[axis][3];
                d += (w - eye[axis]) * (w - eye[axis]);
            }
            // Largest first: sort the complement of the bits ascending (finite keys of zero or more order as their bits do).
            let key = !d.max(0.0).to_bits();
            for (pass, histogram) in counts.iter_mut().enumerate() {
                histogram[((key >> (pass as u32 * RADIX_BITS)) as usize & (RADIX - 1)) + 1] += 1;
            }
            pairs.push((key, t));
        }
    }
    let n = pairs.len();
    spare.clear();
    spare.resize(n, (0, 0));
    for (pass, histogram) in counts.iter_mut().enumerate() {
        if histogram.iter().any(|&c| c == n) {
            continue; // every key has the same bits here: this pass would not move anything
        }
        for b in 0..RADIX {
            histogram[b + 1] += histogram[b];
        }
        let shift = pass as u32 * RADIX_BITS;
        for &pair in pairs.iter() {
            let b = (pair.0 >> shift) as usize & (RADIX - 1);
            spare[histogram[b]] = pair;
            histogram[b] += 1;
        }
        std::mem::swap(pairs, spare);
    }
    out.clear();
    out.extend(pairs.iter().map(|&(_, t)| triangles[t as usize]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_first_matches_a_comparison_sort_with_ties_in_order() {
        let mut state = 99u64;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        // Many ties (rounded keys) and a spread of sizes, as distances from an eye are.
        let keys: Vec<f32> = (0..5000).map(|i| if i % 3 == 0 { (next() * 50.0).round() } else { next() * 1.0e6 }).collect();
        let mut want: Vec<u32> = (0..keys.len() as u32).collect();
        want.sort_by(|&a, &b| keys[b as usize].total_cmp(&keys[a as usize]).then(a.cmp(&b)));
        assert_eq!(far_first(&keys), want);
        assert!(far_first(&[]).is_empty());
        assert_eq!(far_first(&[2.0, 2.0, 2.0]), vec![0, 1, 2]);
    }

    #[test]
    fn index_runs_join_neighbouring_ranges_and_skip_empty_ones() {
        assert_eq!(index_runs(&[(10, 5), (0, 4), (4, 2), (20, 0), (15, 1)]), vec![(0, 18), (30, 18)]);
        assert!(index_runs(&[]).is_empty());
    }

    #[test]
    fn normals_follow_a_turn_and_ignore_a_uniform_scale() {
        // A quarter turn about z with scale 2 and a shift: a normal along x goes to y.
        let m = [[0.0, -2.0, 0.0, 5.0], [2.0, 0.0, 0.0, -1.0], [0.0, 0.0, 2.0, 3.0]];
        let n = normal_matrix(&m);
        let x = [n[0][0], n[1][0], n[2][0]];
        let len = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
        assert!((x[0] / len).abs() < 1e-12 && (x[1] / len - 1.0).abs() < 1e-12 && (x[2] / len).abs() < 1e-12, "{x:?}");
        // A stretch along x turns a slanted normal towards x, as the inverse transpose does.
        let stretch = [[2.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let s = normal_matrix(&stretch);
        let v = [s[0][0] + s[0][1], s[1][0] + s[1][1], s[2][0] + s[2][1]];
        assert!(v[0] < v[1], "{v:?}");
        let packed = PartGpu::new(&m, Some([0.5, 0.25, 0.125]), 0.35);
        assert_eq!(packed.rows[0], [0.0, -2.0, 0.0, 5.0]);
        assert_eq!(packed.colour, [0.5, 0.25, 0.125, 1.0]);
        assert_eq!(packed.opacity[0], 0.35);
        assert_eq!(PartGpu::new(&m, None, 1.0).colour[3], 0.0);
    }

    /// A few ranges of random centroids under random placements, as `sort_part_translucent` meets them.
    fn scene(triangles_per_range: u32, ranges: u32, seed: u64) -> (Vec<(u32, u32)>, Vec<[[f32; 4]; 3]>, Vec<[f32; 3]>, Vec<[u32; 3]>) {
        let mut state = seed;
        let mut next = move || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let total = triangles_per_range * ranges;
        let centroids: Vec<[f32; 3]> = (0..total).map(|_| [next() * 100.0 - 50.0, next() * 100.0 - 50.0, next() * 100.0 - 50.0]).collect();
        let indices: Vec<[u32; 3]> = (0..total).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect();
        let spans: Vec<(u32, u32)> = (0..ranges).map(|r| (r * triangles_per_range, triangles_per_range)).collect();
        let rows: Vec<[[f32; 4]; 3]> = (0..ranges)
            .map(|_| {
                let s = 0.8 + next() * 0.4;
                [[s, 0.0, 0.0, next() * 20.0 - 10.0], [0.0, s, 0.0, next() * 20.0 - 10.0], [0.0, 0.0, s, next() * 20.0 - 10.0]]
            })
            .collect();
        (spans, rows, centroids, indices)
    }

    /// What `sort_part_translucent` did before: keys, `far_first`, gather.
    fn old_order(ranges: &[(u32, u32)], rows: &[[[f32; 4]; 3]], centroids: &[[f32; 3]], indices: &[[u32; 3]], eye: [f32; 3]) -> Vec<[u32; 3]> {
        let mut keys = Vec::new();
        let mut triangles = Vec::new();
        for (&(first, count), m) in ranges.iter().zip(rows) {
            for t in first..first + count {
                let c = centroids[t as usize];
                let mut d = 0.0f32;
                for axis in 0..3 {
                    let w = m[axis][0] * c[0] + m[axis][1] * c[1] + m[axis][2] * c[2] + m[axis][3];
                    d += (w - eye[axis]) * (w - eye[axis]);
                }
                keys.push(d);
                triangles.push(t);
            }
        }
        let mut sorted = Vec::new();
        for i in far_first(&keys) {
            let t = triangles[i as usize] as usize;
            sorted.push(indices[t]);
        }
        sorted
    }

    #[test]
    fn the_pair_sort_gives_the_order_the_index_sort_gave() {
        let mut scratch = SortScratch::default();
        let mut out = Vec::new();
        for (seed, per_range, ranges) in [(1, 500, 7), (2, 3, 4), (3, 1, 1), (4, 2000, 3)] {
            let (spans, rows, centroids, indices) = scene(per_range, ranges, seed);
            for eye in [[0.0, 0.0, 200.0], [30.0, -40.0, 10.0], [-500.0, 20.0, 0.0]] {
                order_translucent(&mut scratch, &spans, &rows, &centroids, &indices, eye, &mut out);
                assert_eq!(out, old_order(&spans, &rows, &centroids, &indices, eye), "seed {seed}, eye {eye:?}");
            }
        }
        // Equal keys keep range then triangle order, and nothing at all gives nothing.
        let same = vec![[1.0, 2.0, 3.0]; 5];
        let identity = [[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]];
        let five: Vec<[u32; 3]> = (0..5).map(|t| [t * 3, t * 3 + 1, t * 3 + 2]).collect();
        order_translucent(&mut scratch, &[(0, 5)], &identity, &same, &five, [0.0; 3], &mut out);
        assert_eq!(out, five);
        order_translucent(&mut scratch, &[], &[], &[], &[], [0.0; 3], &mut out);
        assert!(out.is_empty());
    }

    /// Timing, not a check: `cargo test --release -p svf-render sort_timing -- --ignored --nocapture`.
    #[test]
    #[ignore = "a timing, run by hand"]
    fn sort_timing_at_300k_triangles() {
        let (spans, rows, centroids, indices) = scene(4925, 64, 9);
        let eyes = [[0.0, 0.0, 200.0], [30.0, -40.0, 10.0], [-120.0, 20.0, 60.0], [5.0, 5.0, 5.0]];
        let mut scratch = SortScratch::default();
        let mut out = Vec::new();
        let (mut old_ms, mut new_ms) = (0.0, 0.0);
        let rounds = 20;
        for round in 0..rounds {
            let eye = eyes[round % eyes.len()];
            let started = std::time::Instant::now();
            let old = old_order(&spans, &rows, &centroids, &indices, eye);
            old_ms += started.elapsed().as_secs_f64() * 1000.0;
            let started = std::time::Instant::now();
            order_translucent(&mut scratch, &spans, &rows, &centroids, &indices, eye, &mut out);
            new_ms += started.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(old, out);
        }
        eprintln!("315,200 triangles: index sort {:.1} ms, pair sort {:.1} ms (mean of {rounds})", old_ms / rounds as f64, new_ms / rounds as f64);
    }
}
