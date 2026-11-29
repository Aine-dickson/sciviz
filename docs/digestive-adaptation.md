# Digestive tract from BodyParts3D: adaptation design (C5 step 2)

Date: 2026-11-23. Status: **design decided; build not started.** It follows `docs/biology-dataset-audit.md` (step 1) and
replaces that file's section 4 plan where the two differ. The user decided on 2026-11-23 that share-alike output is accepted
and that the small intestine is in scope.

## 1. What the measurements showed

These were measured on 2026-11-23 from the 99%-reduced OBJ files, with scripts kept outside the repo. The numbers are
reproduced by the tool in step B2.

- **The organs touch end to end.** The chain oesophagus (FJ2563), stomach (FJ2564), duodenum (FJ2573), first jejunum chunk
  (FJ2606) has gaps under 1 mm at every join. The large intestine chain is caecum (FJ2599), ascending colon (FJ2566),
  transverse colon (FJ2572), descending colon (FJ2567), rectum (FJ2571). The caecum to ascending colon gap is under 3 mm;
  the others are under 1 mm.
- **Every element is closed. No organ is open at its ends** (found in step B2). The loops and pieces first measured were
  seams of duplicated vertices; after an exact weld, all 63 elements are single closed shells (V = F/2 + 2). The cardia,
  pylorus and the tube ends are not marked in the mesh. So **open end loops cannot be used to find where an organ begins
  and ends**, as the audit's section 4.4 assumed, and plane slicing has no starting ring.
- **The small intestine is 55 chunks, not about 30.** It is the duodenum, 23 jejunum chunks (FJ2606 to FJ2628) and 32 ileum
  chunks (FJ2574 to FJ2605). Each chunk is a lumpy piece of about 150 to 450 faces and 25 to 80 mm across. The chunks are
  packed against neighbouring loops of the coil, so contact alone does not give their order.
- **The source gives the order in six sections:** proximal, middle and distal jejunum, then proximal, middle and distal
  ileum, as FMA concepts in `partof_element_parts.txt`. Inside each section, the order with the least total gap (exact
  search, Held-Karp) runs from FJ2606 to FJ2599.
  - Every one of its 54 joins is **1.52 mm or less**, and the total is 39 mm.
  - It almost matches the FJ numbering. There are three departures: FJ2628 leads the middle jejunum, FJ2612 and FJ2613
    swap, and FJ2575 ends the proximal ileum.
  - Two independent signals, contact and the source's numbering, agree on the order.
- **FJ2599 is listed under both distal ileum and caecum.** The appendix (FJ2565) touches it, which shows it is the caecum
  region.
- **FJ2568, FJ2569 and FJ2570 are the colon's taeniae** (muscle bands; 1,000 to 2,000 open loops each). They are left out.
- **BodyParts3D has no separate sigmoid colon.** The descending colon (FJ2567, 239 mm tall) carries it.

## 2. Decisions

- **D1. Bodies are solid organs, as the source models them.** The source holds closed outer surfaces, with no inner
  wall, so the lumen is not modelled, as for the heart's vessels. The flow is drawn on the centreline inside the body, and
  the item shows it with the existing opacity or a section.
  - `mesh_repair::close` welds exact duplicates and checks closed and outward. Capping (a fan from the centroid) and the
    fragment rule (under 2% of faces) stay as a safety net; on this data they do nothing.
  - The tool records, per body, the welded vertices, the caps (0), the dropped pieces (none), and the closed volume
    against the file's stated volume. This is the "measured change from the source": a weld only, with no position
    moved.
  - Correction: the earlier "volume the caps add" is not well defined for an open surface, because that volume depends
    on where the origin is. The measure is the cap area instead (`Capped::cap_share`).
- **D2. An organ's two ends are its contact patches with the organs before and after it.** A patch is the vertices within
  (least distance + 1.5 mm) of the neighbour.
  - The tract has two outer ends, the oesophagus top and the rectum bottom, with no neighbour there. There, the end is
    the vertices whose distance from the inner patch's centroid is at least 95% of the greatest such distance.
  - This works the same way for tubes, for the stomach, and for chunks.
- **D3. Centrelines come from a harmonic field, not plane slicing.**
  - Solve Laplace's equation on the surface: u = 0 on the entry patch and u = 1 on the exit patch. Use cotangent weights
    with negatives clamped to a small positive value, and solve by conjugate gradient. The surface is closed, so the two
    patches are its only boundary conditions.
  - Take N level sets of u (each a ring around the tube) and use each ring's length-weighted centroid as a point.
  - Then smooth lightly and resample at even arc length. The smoothing is Taubin smoothing (λ 0.5, μ −0.53, two
    passes): plain averaging pulled a tight helix 0.26 r towards its axis and cut its length by 3%; Taubin keeps the
    length to 0.7%.
  - This needs no step size, does not cut neighbouring coil loops at tight bends (a plane would), and handles the bag-shaped
    stomach.
  - Solve on the welded mesh. Since nothing is capped on this data, no cap fan can bend the field.
- **D4. Small-intestine order: the source's sections, then the least-gap chain inside each** (section 1). The tool computes
  it, records it with its gaps, and checks it against the FJ numbering.
  - **Amended in B4: a section's path runs through the joins, not through per-chunk centrelines.**
  - Why: a chunk is about as long as the tube is wide, so a path inside one chunk is not defined at this resolution.
    Where a chunk's two neighbours touch it close together (7 mm apart on a 45 mm chunk), its own field line ran out
    into the lump and came back. Those turns reached 176°, and 35% of the chunks' levels split.
  - What it does instead:
    - The path goes through the join points. A join point is the midpoint of the two facing contact patches' centroids.
    - The corners are rounded (Chaikin, 3 passes), and the path is spaced at 5 mm.
    - Any point outside the body is pulled towards the chunks' own field lines, which are all inside, by the least move
      that brings it in. This alternates with Taubin smoothing, 4 rounds, ending on a pull.
  - Result: no point is outside, and the largest turn is 109°, with 9 turns over 60° in all six sections. The
    single-element organs keep their D3 centrelines, with no turn over 49°.
- **D5. Bodies for teaching, chunks for provenance.** The small intestine is **six bodies, one per section**. Each body is
  the union of its capped chunks; disjoint closed shells keep the body closed. Each body's provenance lists its FJ IDs.
  The other organs are one body each:
  - oesophagus, stomach, duodenum;
  - caecum (FJ2599), appendix (FJ2565);
  - ascending, transverse and descending colon (the descending including the sigmoid), and rectum.
- **D6. Frame:**
  - the units stay millimetres, like the heart's, so the transform is rigid, as `Provenance.frame_transform` requires
    (amended in B4; the plan said centimetres);
  - the source's z up becomes +Y;
  - the body's front is +Z, and X = Y × Z is the patient's left, which is the viewer's right in a front view;
  - the whole tract is centred on its bounding box.

  The tool determines front from the anatomy and asserts it: the transverse colon lies in front of the rectum, and the
  descending colon lies to the patient's left of the ascending colon (164 mm). The transform goes into
  `Provenance.frame_transform`.
- **D7. The repo carries derived files only.**
  - The tool reads `datasets/bodyparts3d/` (local and gitignored) and writes `fixtures/items/digestive-bp3d.svfmesh`
    (CC BY-SA, 0.60 MB) plus `fixtures/items/digestive-bp3d.tract.ron` (a `svf_core::tract::TractFile`).
  - The centrelines file holds the points and, per organ, the order, the gaps and the source IDs.
  - Item compilation never needs the dataset, so a fresh checkout builds and tests without it.
  - Attribution follows the audit's section 2.
- **D8. Fidelity, proposed and judged at the end against `docs/item-output-bar.md`:**
  - form F3: measured geometry, with the change recorded;
  - flow path F2: from the source geometry, with the small-intestine order supported by two agreeing signals;
  - flow timing: unchanged from the PoC (textbook ranges).
  - The organs are of one adult male; that limit goes in the item's reference.

## 3. Build steps (Sonnet), each with its acceptance check

- **B1. `svf_core::obj_import`:** read `v` and `f` lines (polygons fanned, `v/vt/vn` forms accepted), with errors that
  name the line.
  - Check: unit tests on a small OBJ text, plus reading FJ2564 gives 1,810 faces.
- **B2. `svf_core::mesh_repair` (new module):**
  - components by shared edge, with the drop threshold;
  - boundary loops;
  - centroid-fan capping;
  - added-volume measurement.
  - Check: a cube with one face removed comes back closed (`is_closed_manifold`) and outward (positive `signed_volume`),
    and the added volume is reported correctly. On every gut element after the drop rule, the result is closed and
    outward. Any element that fails stops the tool and is named.
- **B3. `svf_core::centreline` (new module):**
  - harmonic field;
  - level-set rings;
  - centroids, smoothing and resampling;
  - contact patches between two meshes.
  - Checks. The real organs are closed, so the closed cases are the ones that matter:
    - **closed quarter-torus tube** (the open one with its two ends closed), with patches at the ends: the same
      tolerances as the open one, away from the end caps;
    - **open quarter-torus tube** (core radius R = 10, tube radius r = 2): every point within 0.1·r of the core circle;
      ends within 0.2·r of the analytic end centres;
    - **closed capsule** with patches at its poles: points within 0.1·r of the axis;
    - **coiled helix tube** whose turns nearly touch: no point jumps to the neighbouring turn (each point within 0.2·r of
      the helix).
- **B4. Tool `crates/svf-core/examples/digestive_adapt.rs`:**
  - reads the dataset;
  - applies D1 to D6;
  - writes the two fixture files;
  - prints a report (per body: faces in and out, components dropped, caps, volume added; chain gaps; order versus FJ
    numbering).
  - Check: the report's order and gaps match section 1. The written container passes `structure_mesh` validation. Rerunning
    gives byte-identical output.
- **B5. Biology kit, `svf_core::kits::biology`:**
  - `Tract(id, file)` takes every organ's geometry from the container (amended in B5: one object for the whole tract,
    not an `Organ` per organ, since the organs come from the tract file and their order is part of it);
  - `Flow(food, along: [organ ids])` follows the stored centrelines in order and fails, naming the organ, if a pair is not
    adjacent in the stored chain.
  - Check: kit tests plus a compiled-item test, as for the circuit and chemistry kits.
- **B6. Re-author the digestive item** as `fixtures/items/digestive.item.ron`:
  - all organs labelled;
  - the flow from mouth end to rectum;
  - the small intestine's sections highlighted in turn as the food passes.
  - Check: it compiles and plays in the Explorer, with screenshots in `docs/evidence/c5-digestive/` that Claude looks at.
    Its fidelity is scored and its audit recorded with the item. The user then hand-tests it.

**B3 results (2026-11-23, `svf_core::centreline`):**

| Case | Worst distance from the exact curve | Limit | Length |
|---|---|---|---|
| Open quarter torus | 0.0014 | 0.2 | 15.706 against 15.708 |
| Closed quarter torus, away from the ends | 0.0018 | 0.2 | – |
| Closed quarter torus, including the cap ends | 0.21 | – | – |
| Closed capsule | 8e-15 | 0.2 | – |
| Tight helix, turns 0.4 apart | 0.12 | 0.2, the design's 0.4 tightened | 150.4 against 151.4 |

The figures are for r = 2. The ends of the closed torus sit at the patch centroids, so the third row's larger figure is expected.
On the real data:

- the oesophagus (281 mm), stomach (194 mm) and duodenum (201 mm) each give 63 rings with no splits, using cotangent
  weights;
- every centreline point is inside its organ, by winding number. That includes the stomach, which was only to be reported.

**B4 results (2026-11-23, `examples/digestive_adapt.rs`):**

- The order and gaps reproduce section 1 exactly: the same 55-chunk order, 39.2 mm in all, worst join 1.52 mm, and three
  departures from the FJ numbering.
- Small chunks whose neighbours touch them close together had 1 or 2 vertices in both patches, 14 chunks in all. Each such
  vertex goes to the nearer neighbour, and the tool prints each case.
- No element needed repair beyond the weld; the tool stops if one does.
- Volumes:
  - the single-element organs are 0.5–2.2% above their stated volumes (the caecum, a small element, 3.8%);
  - the small-intestine sections are 4.2–4.8% above.
- Centreline lengths:
  - oesophagus 281 mm, stomach 194, duodenum 201;
  - small intestine 1,288 mm over its six sections (180, 146, 258, 255, 218 and 231). This is the coil as packed in the
    data, not the about 6 m of a living gut;
  - caecum 47, ascending colon 180, transverse colon 200, descending colon 279, rectum 120.
- Every inner centreline point is inside its organ, by winding number.
- The container is 0.60 MB with 15 bodies; the tract file is 36 kB.
- A rerun gives byte-identical files.
- `tests/digestive_tract_fixture.rs` checks the committed files without the dataset: the path, closed bodies, joins and
  gaps, volumes, points inside, and ends that meet.

**B5 and B6 results (2026-11-23, `kits::biology`, `fixtures/items/digestive.item.ron`):**

- The kit's design, tests and limits are in `docs/item-document.md` section 10. The fixtures moved to `fixtures/items/`,
  beside the item, because an item's files are looked up next to it.
- The compiler gained `compile_str_with` / `compile_with`, which take a file reader. The Explorer passes its own, so
  the item opens directly.
- **A renderer crash found and fixed.** `encode_scene` took a slice of the opaque index buffer even when it was empty.
  The digestive item is the first with every part see-through, so at the start and end (no food moving) nothing was
  opaque and wgpu panicked: in screenshots, and in the window on its first frame. The draw is now skipped when the
  buffer is empty. A GPU is needed to test it, so it is checked by taking the stills at those moments (exit 0, images
  written); the tests cannot run it.
- Food: 6 mm particles with 2.5 mm lateral spread, bright colours (organs at 0.35 opacity) to read against the organs.
  The first sizes, 2.5 mm and 4.5 mm particles, were hard to see in the stills.
- The group labels are anchored on the middle of the middle jejunum and the ascending colon, because the default anchor
  put "Large intestine" on the small-intestine coils.
- The item: 9 beats, 100 s, 45 lines. Evidence: `docs/evidence/c5-digestive/` (eleven stills: ten along the story and a
  close-up of the descending colon with waste), each looked at by Claude in its final build, except the stomach and the
  full-size rectum, which were seen in the build before the last colour change (waste) or particle size.
- Visibility limit: where food sits behind several see-through organs (the waste in the descending colon, behind the ileum
  coils) the particles are faint at full size. A close-up shows them (`rectum-close.png`).
- Fidelity as scored: form F3, behaviour F1, appearance F1, for each of the 15 organ parts. Added to
  `docs/item-output-bar.md`.
- **Not yet done: the user's hand test** (look at the flow through the small intestine, where the path turns up to 109°,
  and at the pace, the captions and the labels).

B3 was the only step with real numerical risk. If the cotangent field had misbehaved on the coarse chunks, the plan was to
use uniform weights; it did not, on the single-element organs.
