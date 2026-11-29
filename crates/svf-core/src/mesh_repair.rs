//! Make a source surface a closed, outward body (`docs/digestive-adaptation.md`, decision D1 and step B2).
//!
//! Two stages, so a caller can work on the cleaned surface before it is capped (the centrelines of step B3 do):
//!
//! 1. [`clean`]: weld vertices at exactly the same position, drop degenerate and repeated triangles, drop fragment
//!    components (by shared edge) below a share of the faces, and orient each component consistently.
//! 2. [`cap`]: close every boundary loop with a fan from the loop's centroid, then turn each closed component outward.
//!
//! [`close`] runs both and checks the result with `region_surface::is_closed_manifold` and a positive volume per
//! component. Every change is counted in the report: nothing is changed silently.

use std::collections::{BTreeMap, HashMap};

use crate::region_surface::{is_closed_manifold, signed_volume, P3};

/// Fragment rule: a component with fewer than this share of the faces is dropped.
pub const DEFAULT_MIN_COMPONENT_SHARE: f64 = 0.02;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepairError {
    /// An edge is used by more than two triangles.
    NonManifoldEdge { a: P3Key, b: P3Key, faces: usize },
    /// A component cannot be oriented consistently (a Möbius-like surface).
    NonOrientable { component: usize },
    /// Nothing is left after cleaning.
    Empty,
    /// The capped result failed the closed-mesh test (a bug if it happens; reported, not hidden).
    NotClosedAfterCapping,
}

/// A vertex position in a form that can be compared and printed exactly (the bits of each coordinate).
pub type P3Key = [u64; 3];

impl std::fmt::Display for RepairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let p = |k: &P3Key| format!("({}, {}, {})", f64::from_bits(k[0]), f64::from_bits(k[1]), f64::from_bits(k[2]));
        match self {
            Self::NonManifoldEdge { a, b, faces } => write!(f, "the edge {} to {} is used by {faces} triangles", p(a), p(b)),
            Self::NonOrientable { component } => write!(f, "component {component} cannot be oriented consistently"),
            Self::Empty => write!(f, "no triangles are left after cleaning"),
            Self::NotClosedAfterCapping => write!(f, "the capped surface is not closed"),
        }
    }
}

impl std::error::Error for RepairError {}

/// A cleaned surface: may still be open.
#[derive(Clone, Debug, PartialEq)]
pub struct Cleaned {
    pub points: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
    /// Vertices merged into another at exactly the same position.
    pub welded_vertices: usize,
    /// Triangles removed because two corners became the same vertex, or because they repeated another triangle.
    pub degenerate_triangles: usize,
    /// Face counts of the dropped fragment components, largest first.
    pub dropped_components: Vec<usize>,
    /// Face counts of the kept components, largest first.
    pub kept_components: Vec<usize>,
    /// Triangles turned over to agree with their neighbours.
    pub flipped_triangles: usize,
}

/// One capped boundary loop.
#[derive(Clone, Debug, PartialEq)]
pub struct CapLoop {
    pub vertices: usize,
    pub perimeter: f64,
    pub area: f64,
    pub centroid: P3,
}

/// A closed, outward surface and what capping it changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Capped {
    pub points: Vec<P3>,
    pub triangles: Vec<[u32; 3]>,
    /// The loops, largest perimeter first.
    pub loops: Vec<CapLoop>,
    /// Area of the surface before capping.
    pub source_area: f64,
    /// Area the caps add.
    pub cap_area: f64,
    /// Enclosed volume of the closed result.
    pub volume: f64,
    /// Components turned over as a whole because they faced inward.
    pub inverted_components: usize,
}

impl Capped {
    /// The share of the closed surface that is cap, from 0 to 1.
    #[must_use]
    pub fn cap_share(&self) -> f64 {
        self.cap_area / (self.source_area + self.cap_area)
    }
}

fn key(p: &P3) -> P3Key {
    // +0.0 and -0.0 are the same position.
    p.map(|v| if v == 0.0 { 0.0_f64.to_bits() } else { v.to_bits() })
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: P3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn triangle_area(points: &[P3], t: &[u32; 3]) -> f64 {
    let [a, b, c] = t.map(|i| points[i as usize]);
    0.5 * length(cross(sub(b, a), sub(c, a)))
}

/// Total area of `triangles`.
#[must_use]
pub fn surface_area(points: &[P3], triangles: &[[u32; 3]]) -> f64 {
    triangles.iter().map(|t| triangle_area(points, t)).sum()
}

fn undirected(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// For each undirected edge, the triangles that use it.
fn edge_faces(triangles: &[[u32; 3]]) -> HashMap<(u32, u32), Vec<usize>> {
    let mut map: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (t, tri) in triangles.iter().enumerate() {
        for k in 0..3 {
            map.entry(undirected(tri[k], tri[(k + 1) % 3])).or_default().push(t);
        }
    }
    map
}

/// Components of `triangles` joined by shared edges, each a list of triangle indices in ascending order; the
/// components are ordered largest first (ties by their first triangle).
#[must_use]
pub fn components(triangles: &[[u32; 3]]) -> Vec<Vec<usize>> {
    let mut parent: Vec<usize> = (0..triangles.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for faces in edge_faces(triangles).values() {
        for w in faces.windows(2) {
            let (a, b) = (find(&mut parent, w[0]), find(&mut parent, w[1]));
            if a != b {
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for t in 0..triangles.len() {
        let root = find(&mut parent, t);
        groups.entry(root).or_default().push(t);
    }
    let mut out: Vec<Vec<usize>> = groups.into_values().collect();
    out.sort_by(|a, b| b.len().cmp(&a.len()).then(a[0].cmp(&b[0])));
    out
}

/// The boundary loops of a consistently oriented surface: each a list of vertices in the order of the triangles'
/// own boundary edges. Every boundary edge is in exactly one loop. At a vertex where two loops touch, the edges are
/// paired in ascending vertex order, so the result is deterministic.
#[must_use]
pub fn boundary_loops(triangles: &[[u32; 3]]) -> Vec<Vec<u32>> {
    let mut directed: HashMap<(u32, u32), usize> = HashMap::new();
    for tri in triangles {
        for k in 0..3 {
            *directed.entry((tri[k], tri[(k + 1) % 3])).or_default() += 1;
        }
    }
    // Boundary half-edges: used one way and never the other.
    let mut outgoing: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &(a, b) in directed.keys() {
        if !directed.contains_key(&(b, a)) {
            outgoing.entry(a).or_default().push(b);
        }
    }
    for list in outgoing.values_mut() {
        list.sort_unstable();
    }
    let mut loops = Vec::new();
    while let Some((&start, _)) = outgoing.iter().find(|(_, v)| !v.is_empty()) {
        let mut loop_ = vec![start];
        let mut current = start;
        loop {
            let next = {
                let list = outgoing.get_mut(&current).expect("a boundary vertex has an outgoing edge");
                list.remove(0)
            };
            if next == start {
                break;
            }
            loop_.push(next);
            current = next;
            if outgoing.get(&current).is_none_or(Vec::is_empty) {
                // An open chain cannot happen on a surface whose boundary edges all pair up; stop rather than spin.
                break;
            }
        }
        loops.push(loop_);
    }
    loops
}

/// Stage 1: weld, drop degenerate and repeated triangles and fragments, orient consistently.
///
/// # Errors
/// An edge used by more than two triangles, a non-orientable component, or nothing left.
pub fn clean(points: &[P3], triangles: &[[u32; 3]], min_component_share: f64) -> Result<Cleaned, RepairError> {
    // Weld exact duplicates, keeping the first index of each position.
    let mut first: HashMap<P3Key, u32> = HashMap::new();
    let mut remap = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        remap.push(*first.entry(key(p)).or_insert(i as u32));
    }
    let welded_vertices = points.len() - first.len();
    let mut seen = std::collections::HashSet::new();
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());
    for t in triangles {
        let t = t.map(|i| remap[i as usize]);
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            continue;
        }
        let mut sorted = t;
        sorted.sort_unstable();
        if seen.insert(sorted) {
            tris.push(t);
        }
    }
    let degenerate_triangles = triangles.len() - tris.len();

    // Edges with more than two triangles cannot be repaired by capping.
    let edges = edge_faces(&tris);
    if let Some((&(a, b), faces)) = edges.iter().filter(|(_, f)| f.len() > 2).min_by_key(|(e, _)| **e) {
        return Err(RepairError::NonManifoldEdge { a: key(&points[a as usize]), b: key(&points[b as usize]), faces: faces.len() });
    }

    // Fragments.
    let comps = components(&tris);
    let total = tris.len() as f64;
    let (kept, dropped): (Vec<_>, Vec<_>) = comps.into_iter().partition(|c| c.len() as f64 >= min_component_share * total);
    if kept.is_empty() {
        return Err(RepairError::Empty);
    }

    // Orient each kept component by a breadth-first walk: a neighbour across edge a->b must use b->a.
    let mut flipped_triangles = 0;
    for (ci, comp) in kept.iter().enumerate() {
        let mut state: HashMap<usize, bool> = HashMap::new(); // triangle -> visited
        state.insert(comp[0], true);
        let mut queue = std::collections::VecDeque::from([comp[0]]);
        while let Some(t) = queue.pop_front() {
            let tri = tris[t];
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                for &n in &edges[&undirected(a, b)] {
                    if n == t {
                        continue;
                    }
                    let nt = tris[n];
                    let same_direction = (0..3).any(|j| nt[j] == a && nt[(j + 1) % 3] == b);
                    if state.contains_key(&n) {
                        if same_direction {
                            return Err(RepairError::NonOrientable { component: ci });
                        }
                    } else {
                        if same_direction {
                            tris[n].swap(1, 2);
                            flipped_triangles += 1;
                        }
                        state.insert(n, true);
                        queue.push_back(n);
                    }
                }
            }
        }
    }

    // Keep the kept triangles in source order, and compact the vertices in first-use order.
    let mut keep_mask = vec![false; tris.len()];
    for c in &kept {
        for &t in c {
            keep_mask[t] = true;
        }
    }
    let mut new_index: HashMap<u32, u32> = HashMap::new();
    let mut new_points = Vec::new();
    let mut new_tris = Vec::new();
    for (t, tri) in tris.iter().enumerate() {
        if !keep_mask[t] {
            continue;
        }
        new_tris.push(tri.map(|v| {
            *new_index.entry(v).or_insert_with(|| {
                new_points.push(points[v as usize]);
                (new_points.len() - 1) as u32
            })
        }));
    }
    Ok(Cleaned {
        points: new_points,
        triangles: new_tris,
        welded_vertices,
        degenerate_triangles,
        dropped_components: dropped.iter().map(Vec::len).collect(),
        kept_components: kept.iter().map(Vec::len).collect(),
        flipped_triangles,
    })
}

/// Stage 2: fan-cap every boundary loop of a cleaned surface from the loop's centroid, then turn any component with
/// negative volume over.
///
/// # Errors
/// The result fails the closed-mesh test.
pub fn cap(cleaned: &Cleaned) -> Result<Capped, RepairError> {
    let mut points = cleaned.points.clone();
    let mut triangles = cleaned.triangles.clone();
    let source_area = surface_area(&points, &triangles);
    let mut loops = Vec::new();
    let mut cap_area = 0.0;
    for loop_ in boundary_loops(&cleaned.triangles) {
        let n = loop_.len() as f64;
        let mut c = [0.0; 3];
        for &v in &loop_ {
            for k in 0..3 {
                c[k] += points[v as usize][k] / n;
            }
        }
        let centre = points.len() as u32;
        points.push(c);
        let mut area = 0.0;
        let mut perimeter = 0.0;
        for i in 0..loop_.len() {
            let (a, b) = (loop_[i], loop_[(i + 1) % loop_.len()]);
            // The surface has a -> b on its boundary, so the cap uses b -> a.
            let t = [b, a, centre];
            area += triangle_area(&points, &t);
            perimeter += length(sub(points[b as usize], points[a as usize]));
            triangles.push(t);
        }
        cap_area += area;
        loops.push(CapLoop { vertices: loop_.len(), perimeter, area, centroid: c });
    }
    loops.sort_by(|a, b| b.perimeter.total_cmp(&a.perimeter));
    if !is_closed_manifold(&triangles) {
        return Err(RepairError::NotClosedAfterCapping);
    }
    // Outward per component (a body may hold several closed shells).
    let mut inverted_components = 0;
    for comp in components(&triangles) {
        let shell: Vec<[u32; 3]> = comp.iter().map(|&t| triangles[t]).collect();
        if signed_volume(&points, &shell) < 0.0 {
            inverted_components += 1;
            for &t in &comp {
                triangles[t].swap(1, 2);
            }
        }
    }
    let volume = signed_volume(&points, &triangles);
    Ok(Capped { points, triangles, loops, source_area, cap_area, volume, inverted_components })
}

/// Both stages with the default fragment rule.
///
/// # Errors
/// As [`clean`] and [`cap`].
pub fn close(points: &[P3], triangles: &[[u32; 3]]) -> Result<(Cleaned, Capped), RepairError> {
    let cleaned = clean(points, triangles, DEFAULT_MIN_COMPONENT_SHARE)?;
    let capped = cap(&cleaned)?;
    Ok((cleaned, capped))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube with 8 shared corners and outward triangles.
    fn cube() -> (Vec<P3>, Vec<[u32; 3]>) {
        let p = vec![
            [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0],
        ];
        let t = vec![
            [0, 2, 1], [0, 3, 2], // bottom (z = 0)
            [4, 5, 6], [4, 6, 7], // top
            [0, 1, 5], [0, 5, 4], // front (y = 0)
            [2, 3, 7], [2, 7, 6], // back
            [1, 2, 6], [1, 6, 5], // right (x = 1)
            [0, 4, 7], [0, 7, 3], // left
        ];
        (p, t)
    }

    #[test]
    fn the_cube_is_closed_and_outward_to_begin_with() {
        let (p, t) = cube();
        assert!(is_closed_manifold(&t));
        assert!((signed_volume(&p, &t) - 1.0).abs() < 1e-12);
        assert!(boundary_loops(&t).is_empty());
    }

    #[test]
    fn a_cube_without_its_top_is_capped_closed_and_outward_with_the_change_measured() {
        let (p, mut t) = cube();
        t.drain(2..4);
        let (cleaned, capped) = close(&p, &t).unwrap();
        assert_eq!(cleaned.flipped_triangles, 0);
        assert!(is_closed_manifold(&capped.triangles));
        assert!((capped.volume - 1.0).abs() < 1e-12, "{}", capped.volume);
        assert_eq!(capped.loops.len(), 1);
        assert_eq!(capped.loops[0].vertices, 4);
        assert!((capped.loops[0].perimeter - 4.0).abs() < 1e-12);
        assert!((capped.cap_area - 1.0).abs() < 1e-12);
        assert!((capped.source_area - 5.0).abs() < 1e-12);
        assert!((capped.cap_share() - 1.0 / 6.0).abs() < 1e-12);
        assert_eq!(capped.loops[0].centroid, [0.5, 0.5, 1.0]);
    }

    #[test]
    fn an_open_tube_gets_both_ends_capped() {
        let n = 24;
        let h = 3.0;
        let mut p = Vec::new();
        for z in [0.0, h] {
            for i in 0..n {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                p.push([a.cos(), a.sin(), z]);
            }
        }
        let mut t = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            t.push([i, j, n + j]);
            t.push([i, n + j, n + i]);
        }
        let (_, capped) = close(&p, &t).unwrap();
        assert_eq!(capped.loops.len(), 2);
        let polygon_area = 0.5 * n as f64 * (std::f64::consts::TAU / n as f64).sin();
        assert!((capped.volume - polygon_area * h).abs() < 1e-9, "{} vs {}", capped.volume, polygon_area * h);
        assert!((capped.cap_area - 2.0 * polygon_area).abs() < 1e-9);
    }

    #[test]
    fn inconsistent_and_inward_faces_are_turned_and_counted() {
        let (p, mut t) = cube();
        t.drain(2..4);
        t[5].swap(1, 2); // one face disagrees with its neighbours
        let (cleaned, capped) = close(&p, &t).unwrap();
        assert_eq!(cleaned.flipped_triangles, 1);
        assert!((capped.volume - 1.0).abs() < 1e-12);
        // The whole surface inside out: oriented consistently already, turned outward as a component.
        let (p, mut t) = cube();
        t.drain(2..4);
        for tri in &mut t {
            tri.swap(1, 2);
        }
        let (_, capped) = close(&p, &t).unwrap();
        assert_eq!(capped.inverted_components, 1);
        assert!((capped.volume - 1.0).abs() < 1e-12);
        assert!(is_closed_manifold(&capped.triangles));
    }

    #[test]
    fn duplicate_vertices_are_welded_and_fragments_dropped_and_counted() {
        // The open cube with every triangle given its own three vertices, plus a far-away lone triangle.
        let (p, mut t) = cube();
        t.drain(2..4);
        let mut q = Vec::new();
        let mut u = Vec::new();
        for tri in &t {
            let base = q.len() as u32;
            for &v in tri {
                q.push(p[v as usize]);
            }
            u.push([base, base + 1, base + 2]);
        }
        let base = q.len() as u32;
        q.extend([[9.0, 9.0, 9.0], [9.5, 9.0, 9.0], [9.0, 9.5, 9.0]]);
        u.push([base, base + 1, base + 2]);
        let cleaned = clean(&q, &u, 0.2).unwrap();
        assert_eq!(cleaned.welded_vertices, q.len() - 11, "8 cube corners and 3 fragment corners stay");
        assert_eq!(cleaned.dropped_components, vec![1]);
        assert_eq!(cleaned.kept_components, vec![10]);
        assert_eq!(cleaned.points.len(), 8);
        let capped = cap(&cleaned).unwrap();
        assert!((capped.volume - 1.0).abs() < 1e-12);
    }

    #[test]
    fn degenerate_and_repeated_triangles_are_dropped() {
        let (p, mut t) = cube();
        t.push([0, 0, 1]);
        t.push([1, 0, 2]); // the same corners as [0, 2, 1]
        let cleaned = clean(&p, &t, 0.0).unwrap();
        assert_eq!(cleaned.degenerate_triangles, 2);
        assert_eq!(cleaned.triangles.len(), 12);
    }

    #[test]
    fn an_edge_shared_by_three_triangles_is_refused() {
        let p = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]];
        let t = vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]];
        let e = clean(&p, &t, 0.0).unwrap_err();
        assert!(matches!(e, RepairError::NonManifoldEdge { faces: 3, .. }), "{e}");
        assert!(e.to_string().contains("used by 3 triangles"));
    }

    #[test]
    fn loops_that_share_a_vertex_are_both_capped() {
        // A pinch: two open cups that share only vertex 0, so two boundary loops meet there.
        let p = vec![
            [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.3, 0.3, 1.0],
            [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [-0.3, -0.3, 1.0],
        ];
        let t = vec![[0, 1, 3], [1, 2, 3], [2, 0, 3], [0, 4, 6], [4, 5, 6], [5, 0, 6]];
        let cleaned = clean(&p, &t, 0.0).unwrap();
        assert_eq!(cleaned.kept_components.len(), 2);
        let capped = cap(&cleaned).unwrap();
        assert_eq!(capped.loops.len(), 2);
        assert!(is_closed_manifold(&capped.triangles));
        assert!(capped.volume > 0.0);
    }

    /// Every gut element the adaptation uses closes outward; the stomach's volume matches the source's own figure.
    /// Runs only when the local dataset is present (`datasets/` is gitignored).
    #[test]
    fn every_bodyparts3d_gut_element_closes_when_present() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../datasets/bodyparts3d/gut-obj");
        if !dir.exists() {
            eprintln!("skipped: {} not present", dir.display());
            return;
        }
        let mut checked = 0;
        for id in (2563..=2628).filter(|id| !(2568..=2570).contains(id)) {
            let path = dir.join(format!("FJ{id}.obj"));
            let mesh = crate::obj_import::read_obj(&path).unwrap();
            let (cleaned, capped) = close(&mesh.points, &mesh.triangles).unwrap_or_else(|e| panic!("FJ{id}: {e}"));
            assert!(is_closed_manifold(&capped.triangles), "FJ{id}");
            let stated: f64 = mesh.header_value("Volume(cm3)").unwrap().parse().unwrap();
            let ours = capped.volume / 1000.0; // mm3 to cm3
            eprintln!(
                "FJ{id}: vertices {} welded {}, faces {} -> {}, shells {}, dropped {:?}, flipped {}, loops {}, cap share {:.2}%, volume {ours:.2} cm3 (stated {stated:.2})",
                mesh.points.len(), cleaned.welded_vertices, mesh.triangles.len(), cleaned.triangles.len(),
                cleaned.kept_components.len(), cleaned.dropped_components, cleaned.flipped_triangles,
                capped.loops.len(), 100.0 * capped.cap_share()
            );
            // Measured facts the adaptation relies on (docs/digestive-adaptation.md, D1): after the weld each element
            // is one closed shell of sphere topology, so nothing is capped, dropped or turned.
            assert!(capped.loops.is_empty() && cleaned.dropped_components.is_empty(), "FJ{id} needed repair");
            assert_eq!(cleaned.kept_components.len(), 1, "FJ{id}");
            assert_eq!(cleaned.points.len(), cleaned.triangles.len() / 2 + 2, "FJ{id} is not of sphere topology");
            assert!(ours > stated && ours < 1.09 * stated, "FJ{id}: {ours} cm3 vs stated {stated}");
            if id == 2564 {
                assert!((ours - stated).abs() < 0.01 * stated, "stomach {ours} cm3 vs stated {stated}");
            }
            checked += 1;
        }
        assert_eq!(checked, 63);
    }
}
