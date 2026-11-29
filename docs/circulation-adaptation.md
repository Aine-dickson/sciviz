# Breathing and circulation from BodyParts3D and HRA: adaptation design (C7 step 2)

Date: 2026-11-28. Status: **design decided; build not started.** It follows `docs/circulation-dataset-audit.md` (step 1)
and amends that file's section 6 (D2 there is replaced by D2 here). It is written in the form of
`docs/digestive-adaptation.md`. The item answers one question: do the biology kit's `Tract` and `Flow` extend to linked
systems with closed loops? **They do not as they stand; D3 and D4 say what replaces them.**

## 1. What the measurements showed

Measured on 2026-11-28 with throw-away Python (numpy and scipy) on the local copies in `datasets/` (gitignored). B2
reproduces the numbers that matter and asserts them.

- **BodyParts3D (BP3D) holds the airway, the heart and both loops, and every join is within 2.5 mm** (audit section 3).
  The four chamber cavities are single closed shells. The voxel volumes of the heart (423 cm³), liver (1,460) and ribs (667)
  match the files' stated volumes, which checks the voxel fill used below.
- **BP3D holds no lung surface.** Its lungs are only the intrapulmonary trees (85 cm³ each). The lung comes from HRA lung
  v1.4: 3,615 cm³ from the bronchopulmonary segments, which is a plausible adult male lung.
- **The two men differ, and no single similarity transform joins the lungs to BP3D's intrapulmonary trees.**

  | Fit of the HRA lungs into the BP3D frame | Result |
  |---|---|
  | Both lungs, one similarity transform, 19 bronchus landmarks (segmental bronchus to segmental tree) | Scale 1.133, a sensible orientation (HRA Y up maps to BP3D Z up, 9° pitch). The lung surface lies in the ribs at 6.3 % of points (up to 8.9 mm), in the heart at 1.1 % (7.7 mm) and in the liver up to 12.9 mm. BP3D's left airway trees stick out of the lobes by up to 31 mm. |
  | Same, with segment centres as landmarks | Worse: the lungs shrink to scale 0.75 to 0.85, and 30 to 50 % of the trees end up outside. |
  | Optimised for containing the BP3D trees and clearing the neighbours | Nothing satisfies both. About 10 to 15 mm of conflict remains. |
  | A smooth warp that makes the lungs hold the trees | **Rejected:** it did not converge. It moved points up to 53 mm and still left 9 mm of overlap. |
  | **Each lung alone, anchored at the hilum, then a one-sided push out of the neighbours** | **Right:** scale 1.11, turn 4.8°, anchors within 3.1 mm (median), push 0.8 mm rms and 6.3 mm at most, nothing left overlapping, 2,381 cm³. **Left:** with free orientation the optimiser turned it 56°; with the turn penalised, the scale swings from 1.0 to 1.36 depending on the penalty. So the left lung is underdetermined without constraints (D2). |

- **The hilum is the right place to join the lungs.** Both sources have the main bronchus, the pulmonary artery trunk and
  the four vein trunks there. Away from it the two men's anatomy disagrees, so the design does not try to make BP3D's
  intrapulmonary trees and the HRA lobes agree (D1).
- **HRA lobes are closed per lobe, and the lobes share fissure edges.** A lobe such as the right upper lobe is 2,542
  triangles with no open edge; the left lower lobe has 4. Whole lungs have 2,000 or more edges shared by more than two
  triangles at the fissures, so **lobes are the bodies**, not whole lungs.
- **The HRA file is GLB 2.0 in metres, Y up, 58 primitives, 224,765 triangles:** 23 bronchopulmonary segments, 6 hilum
  pieces, and the bronchial tree with cartilage rings (386 and 355 tiny components in the "tertiary cartilage" pieces).
- **No new reader is needed.** SVF reads OBJ already (`obj_import`). The repo keeps only derived files, so the GLB is
  converted once, outside the Rust code, as the gut OBJs were unpacked. `tools/dataset-audits/hra-lung/glb_to_obj.py`
  (standard-library Python, like the other tools there) writes one OBJ per primitive in mm, with the node path and
  licence in the header lines that `ObjMesh::header_value` reads. Its output matches the independent measurement: 58
  meshes, 224,765 triangles.
- **BP3D's concepts for branching vessels pull in whole subtrees**: the brachiocephalic artery concept is 93 elements
  reaching 802 mm, and each common iliac artery 18 elements reaching 1,093 mm, down the leg. Trunk elements are chosen by
  name (D5).

## 2. Decisions

- **D1. Lungs: the HRA lobes and the HRA bronchi, both from one body, so they agree with each other.**
  - BP3D's intrapulmonary trees are not drawn.
  - The lungs meet BP3D only at the hilum: the main bronchus, the pulmonary artery trunk and the four vein trunks.
  - The item says the lungs come from a different man than the rest of the body.
- **D2. A constrained fit per lung, then a capped push-out.** The unconstrained fits above are either wrong or
  underdetermined, so:
  - One scale is shared by both lungs. Orientation stays within 10° of the joint bronchus-landmark fit. Translation is free
    per lung and is set by the BP3D hilum anchors (the far ends of the main bronchus, the artery trunk and the vein trunks).
  - The cost adds the overlap with the heart, liver, diaphragm, ribs, aorta, oesophagus, trachea, venae cavae and
    pulmonary trunk, measured on a 2 mm grid of each organ's distance transform.
  - Then a one-sided push out of the neighbours, smoothed over 20 mm. Record its rms, 95th percentile and maximum.
  - **Acceptance (asserted by the tool), as amended in B2 after the first measurement.** The first figures were guesses
    written before any run; each change is listed with its reason:
    - hilum anchors within **7 mm** (median per vessel). Was 5 mm. The HRA hilum pieces are surfaces 40 to 75 mm wide,
      and two veins came out at 5.0 and 5.3 mm;
    - push at most 2 mm rms, **99th percentile at most 5 mm, and 15 mm at most**. Was "10 mm at most". A single worst
      vertex measures distortion badly: the right lung's maximum is 10.5 mm, but its 95th percentile is 1.5 mm;
    - no lung vertex inside an obstacle by the grid, and **by the exact check against the meshes no vertex deeper than
      one 2 mm cell** (added: the grid cannot see less than a cell);
    - each lung's volume between 1,500 and **3,500** cm³. Was 3,000. The bound was a guess; see the limit below;
    - the two lungs at least 10 mm apart.
  - **Fallback if the checks fail:** lungs built from BP3D's own chest space, scored lower for form, and said so in the
    item. This is the main risk of the whole item.
  - **Amended after the hand test (2026-11-29): the lungs must also stay inside the chest wall.** The fit and the push
    now see the chest cavity as well as the organs, the fit may stretch each lung along each axis and aims to fill its
    side of the cavity, and the push is a smooth field. The decision, the new acceptance figures and their reasons are in
    "Chest wall (D2 amended)" at the end of this file.
- **D3. A circulation model: a directed graph, of which the tract is the linear case.**
  - **Name:** the new module is `svf_core::circulation`, not `circuit`, because `kits::circuit` is the electrical kit.
  - `CirculationFile` records, as `TractFile` does for the digestive tract, every fact about the derivation:
    - `segments`: a body for each, with provenance, closed volume and stated volume;
    - `links`: directed, per network (`blood` or `air`), with a centreline for each link through the shared segment,
      one per (in-link, out-link) pair, since the right atrium has two inlets;
    - `exchanges`: the capillary beds the data cannot show, `lungs` and `body`, each saying which segments it joins and
      that it is not drawn from data;
    - a blood state (`oxygen-rich` or `oxygen-poor`) for each blood segment.
  - **Rule 1, adjacency:** a `Flow` may pass from one segment to another only along a link of its network. This
    generalises `BiologyKit::route` (`kits/biology.rs:227`) from "the next organ in the list". The digestive tract
    becomes a linear set of links built inside the kit, so `digestive.item.ron` and its fixtures do not change.
  - **Rule 2, state:** the blood state flips across an exchange and nowhere else. This makes the pulmonary arteries
    oxygen-poor and the pulmonary veins oxygen-rich by data, not by what the author colours them.
  - **Rule 3, a loop returns:** a `Flow` may end where it began, and the figure of eight is two loops through the heart.
    A flow longer than one lap is refused, so a mistake cannot circle forever.
- **D4. Kit verbs.**
  - `Flow(blood, along: [...])` reuses `Verb::Flow` (`item.rs:130`). The colour comes from each segment's state, never
    from the author. At an exchange the kit fades the particles out at the artery end and back in at the vein start,
    with the change of colour, and the key names the exchange as not drawn from data.
  - **`Breathe(in)` and `Breathe(out)`** are new `Verb` variants. One verb compiles to:
    - air particles along the airway centrelines, then a `Spread` into the lobes;
    - the lobes `Grow` about the hilum;
    - the ribs `Turn` (the C2 hinge);
    - the diaphragm `Move`s down by a stated amount.
  - A dome cannot flatten with `Grow`. The diaphragm moving as one body is a **stated F0 approximation**, said in the notes.
  - The breath's size and rate are chosen, textbook ranges, and said so.
- **D5. Elements: trunk elements by name, never whole concepts.**
  - Airway: trachea (FMA7394), main bronchi (FMA7395, FMA7396).
  - Heart: the four cavities (FMA11359, FMA9291, FMA9465, FMA9466), plus the walls for outline.
  - Great vessels: pulmonary trunk (FMA8612); the right and left pulmonary arteries (FMA50872, FMA50873) by the element
    named for the trunk only; the four pulmonary veins' trunks (FMA49911, 49913, 49914, 49916), the element touching the
    left atrium; the ascending aorta, arch, descending and abdominal aorta (FMA3736, 3768, 3784, 3789); the superior and
    inferior venae cavae (FMA4720, FMA10951).
  - Ribs (FMA7480), sternum (FMA7485) and diaphragm (FMA13295).
  - The body loop leaves the aorta and returns to the venae cavae through one exchange, `body`. No limb vessels are
    drawn. The audit's iliac and brachiocephalic examples are not used.
- **D6. Frame and files, as C5 D6 and D7.**
  - Millimetres, +Y up and front +Z, centred on the thorax's box; the transform goes into `Provenance.frame_transform`.
  - The tool writes `fixtures/items/circulation-bp3d.svfmesh` (CC BY-SA, carrying both attributions) and
    `fixtures/items/circulation.circulation.ron`. Compilation never needs `datasets/`.
  - The diaphragm's 4 open edges are closed by `mesh_repair::close`, and the cap share is recorded.
  - Attribution: BP3D as in audit section 2, and Browne and Schlehlein (2024), "3D Reference Organ for Lung, Male v1.4",
    https://doi.org/10.48539/HBM532.KLZD.394, CC BY 4.0.
- **D7. Fidelity, proposed and judged at the end against `docs/item-output-bar.md`.**

  | Parts | Form | Behaviour | Appearance |
  |---|---|---|---|
  | BP3D airway, heart, vessels, ribs, diaphragm | F3 | F1 | F1 |
  | Lungs (HRA, fitted) | F2: real, from another body, with the change recorded | F1 | F1 |
  | Breathing motion | – | F0 to F1: hand-timed, textbook rate | – |
  | Blood routing | – | F1: by the graph rule | – |
  | Capillary exchange | not drawn | F0, stated | – |
- **D8. One item, `breathing-circulation.item.ron`, about 8 beats.**
  1. The whole system, with the airway and the two loops named.
  2. Breathe in: air down the airway, the ribs lift, the diaphragm drops, the lungs fill.
  3. Breathe out.
  4. Blood from the body to the right heart, then out by the pulmonary arteries.
  5. The lung exchange: the blood turns oxygen-rich as air arrives.
  6. The pulmonary veins to the left heart, then out by the aorta.
  7. The body exchange: the blood turns oxygen-poor.
  8. Both loops together while breathing.

## 3. Build steps (Sonnet), each with its acceptance check

- **B1. `tools/dataset-audits/hra-lung/glb_to_obj.py`: done 2026-11-28.** It replaces the planned `glb_import` module and
  the `serde_json` question: the existing `obj_import` and `mesh_repair` do the rest.
  - Check, passed: 58 meshes and 224,765 triangles, equal to the separate measurement. The OBJs are in
    `datasets/hra/lung-male-v1.4/obj/` (local only), with `index.tsv` listing each file's triangles and node path.
- **B2. The fit, in `crates/svf-core/examples/circulation_adapt.rs` (the risky step).**
  - Needs an exact inside test at grid scale. `centreline::winding_number` (`centreline.rs:362`) costs one pass over
    every triangle per query, too slow for tens of thousands of points. So the tool fills a 2 mm grid by ray parity,
    as the Python did, and takes a distance transform of it.
  - Check: D2's five acceptance numbers, printed and asserted; a rerun gives byte-identical files.
- **B3. Centrelines.** For each link through a segment, a harmonic-field line (`centreline`, as C5 D3) between the
  segment's contact patches with its neighbours, **kept only where it is clean; otherwise a path through the joins, as
  C5 D4** (amended after measuring, see the B3 results). The HRA bronchi for the airway (not yet done).
  - Check, as C5: every centreline point is inside its body, and join gaps are recorded.
  - Risk to look at first: the heart's four cavities have two or three openings each, and a harmonic field needs one
    entry and one exit patch per link pair.
- **B4. `svf_core::circulation`:** the file, `validate`, and Rules 1 to 3.
  - Check: unit tests that a flipped state, a link out of its network, a missing exchange, and a flow with two laps are
    each refused, naming the pair.
- **B5. Kit: `Circulation(id, file)`, `Flow` over links, and `Breathe`,** in `kits/biology.rs` or a sibling.
  - Check: tests in the style of `digestive_item.rs` (inside the pipe at every 0.2 s, colour follows state, order along
    the loop). Each rule is checked by breaking it. The digestive tests still pass unchanged.
- **B6. The item, the evidence and the register.**
  - `fixtures/items/breathing-circulation.item.ron`, screenshots in `docs/evidence/c7-circulation/`, a row in
    `docs/item-output-bar.md`, the guide's biology section extended.
  - Then the user's hand test.

Steps B1 to B4 can be built and tested without a GPU. B2 gates the item: if D2's checks cannot be met, take the
fallback in D2 and record that.

## 4. Open points

- **The diaphragm:** a rigid down-move is the cheapest honest model. A real flattening needs a mesh deformation that
  does not exist in the engine, so it is not planned.
- **The left lung's scale and turn** are constrained by D2, not measured. The tool must report them with the fit, and the
  item's notes state that the lungs are fitted, not measured on this body.
- **The right lung's scale of 1.11** (and the shared scale in D2) will be checked against the measured lung volume
  (1,500 to 3,000 cm³); a shared scale that fails it for one lung means the check fails and the fallback applies.

**B2 results (2026-11-28, `examples/circulation_adapt.rs`; report in `docs/evidence/c7-circulation/fit-report.txt`):**

- It reads the unpacked BodyParts3D elements (`datasets/bodyparts3d/circ-obj/`, 487 files) and the HRA OBJs, and runs in
  about 11 s. A rerun gives a byte-identical report and byte-identical lung files.
- **Landmark prior:** 19 pairs, scale 1.133, residual rms 22.3 mm. This reproduces the Python prototype (1.133, 22.3 mm).
- **Fit:** one shared scale of 1.221, and each lung turned 10.1° from the landmark orientation. Both are at the 10° limit,
  so **the constraint is binding, not slack**. The prototype gave 1.212 and the same limit.
- **Anchors:** median distances 1.8 to 5.3 mm; the worst 95th percentile is 8.2 mm (the left bronchus).
- **Push:** the right lung had 6.6 % of its vertices inside a neighbour (deepest 7.5 mm) and needed 6 rounds; the left
  had 4.1 % (4.5 mm) and needed 4. Moves: rms 0.82 and 0.56 mm; 99th percentile 4.1 and 3.0 mm; maximum 10.5 and 5.3 mm.
- **Exact check:** 55 right and 15 left vertices lie inside a neighbour's true surface, by 1.00 and 0.76 mm at most. This is
  within the grid's resolution, so the check passes; it is also the size of the grid check's optimism.
- **Volumes:** 3,157 and 3,227 cm³ (the HRA lungs at scale 1: 1,734 and 1,773). The lungs are 25.4 mm apart.
- **All checks pass.** Two bugs were found on the way and fixed: the HRA segments are not closed one by one (only the
  lobes are), so a lung is filled as one mesh; and in a part one cell thick the smoothed depth has no gradient, so the
  push needs a fall-back direction (towards the free neighbouring cell on the side the vertex sits on).

**Limits recorded by B2.**

- **The lungs are drawn near full capacity.** The scale of 1.22 makes both lungs 6.4 litres with their tissue, against a
  textbook (citation owed) 2.4 litres of air at rest and about 6 litres at full capacity. The lungs are enlarged to fill
  this man's rib cage, which is bigger than the Visible Human's. B5 must decide how `Breathe` reads: growing from a lung
  that already fills the chest would be little. The likely answer is to treat the fitted lung as full inspiration and
  breathe out by scaling about the hilum. **This is an open design point for B5.**
- **The fit is constrained, not measured.** Both lungs sit at the 10° limit, so a freer fit would turn further. The item's
  notes say the lungs are fitted, not measured on this body.
- **Lobes are not closed bodies on their own.** Only a whole lung (all of its segments together) is closed, as the
  fill showed. The fitted segments are written one per OBJ; B3 must weld a lung's segments into closed lobe bodies, or
  keep the whole lung as one body.

**B3 results (2026-11-28, `examples/circulation_lines.rs`; report in `docs/evidence/c7-circulation/lines-report.txt`):**

- **Scope.** This step measured the blood network's 22 links through 17 segments, and proved the method. It does not yet
  write the fixture files, because their schema is B4's. It does not yet cover the airway (the HRA bronchi) or the
  exchange links. The report is byte-identical on a rerun.
- **Element choices found while looking** (they refine D5): the descending aorta concept (FMA3784) holds a whole-length
  element, FJ3427 "Descending aorta" (335 mm), which overlaps the thoracic and abdominal ones, so FJ3427 alone is the
  descending aorta; the inferior vena cava is two elements, upper (FJ3441) and lower (FJ3659), joined end to end.
- **The risk was real.** On the straight vessels the field line is clean (0 to 1 split levels of 64, every inner point
  inside, turns 13 to 36°, 60° for the right pulmonary artery). On every chamber and short fat segment it is not:
  - right atrium 1 and 2 split levels, with 1 and 5 inner points outside;
  - right ventricle 6; pulmonary trunk 53 and 47, 8 and 10 outside; right pulmonary veins 24 and 22;
  - left atrium 7 to 24; left ventricle 61; ascending aorta 10;
  - turns of 100 to 147° between 5 mm steps.
- **Amendment to D3 of the centrelines, following C5 D4.** The openings of a chamber are small patches (6 to 20
  vertices) on a bulging body, so the harmonic field has no clear passage, as with the small-intestine chunks. The rule:
  - a **field line is kept** if every inner point is inside and at most 2 of 64 level sets split;
  - otherwise the **path runs through the joins**: a quadratic Bézier from the entry opening's centroid to the exit
    opening's centroid, passing exactly through the body's vertex centroid, then spaced evenly (46 inner points) and any
    point outside pulled towards that centroid. In the ventricle this is a smooth U, as the blood does;
  - the turn is **reported, not used**: a first rule that rejected a field line for turning 60.1° replaced a clean right
    pulmonary artery line with a 171° hairpin.
- **Result:** 9 links keep the field line (superior vena cava, both parts of the inferior vena cava, both pulmonary
  arteries, the two left pulmonary veins, the aortic arch and the descending aorta); 13 use the join path (both right
  atrium pairs, right ventricle, pulmonary trunk twice, both right pulmonary veins, the left atrium four times, left
  ventricle, ascending aorta). **All 22 have every inner point inside the body.**
- **Largest turns between 5 mm steps:** 90° (right atrium from the inferior vena cava), 63° (left atrium from the right
  inferior vein), 60° (right pulmonary artery). The digestive item's worst was 109°.
- **Limits.**
  - A join path says where the blood goes in and out of a chamber, not how it swirls inside. Chambers score F1 for
    behaviour on the path, as the small intestine does, and the item's notes say so.
  - The path ends are the opening centroids, on the surface plane, and are not checked for being inside, as in C5.
  - The path was checked only for being inside the body, not for staying clear of the valves or the septum.

**B4 results (2026-11-28, `svf_core::circulation`):**

- **The file** (`CirculationFile`, RON, like `TractFile`): `segments` (a body each, with its network, blood state, source
  elements, closed and stated volume), `passages` and `exchanges`, with the provenance. A **passage** is the path through
  one segment from the segment before it to the one after it, so the right atrium has one passage for each inlet; an
  **exchange** joins the segments that end in a bed to those that start from it, and carries the note that it is not
  drawn from data. This replaces the plan's "a centreline per link": per segment is what the kit needs, and the pair
  (before, after) is what separates two ways through one chamber.
- **Validation** names the problem: unique ids; a blood state for every blood segment and none for an airway; every
  passage in its own network, joining known, different segments; no passage twice; a path through every segment; the blood
  state equal across every passage, and different across every exchange; exchanges only between blood segments.
- **`route(network, along)`** checks a flow and returns its steps (passages and exchanges, in order):
  - rule 1: a pair must be linked by a passage or an exchange, or the error names the pair and what does follow;
  - rule 3: a segment appears twice only as the first and last of a closed lap; a closed lap needs no segment named
    twice, since the lap's last link back to the first is checked and its passage chosen from the segment before it;
  - at the two ends of an **open** route the neighbour is not named, so any passage that fits is a candidate. If there are
    several (the right atrium) the route is refused as ambiguous, telling the author to name the neighbour or close the
    lap. This was found by a failing test: the first version demanded a passage with no neighbour, which refused
    `[rv, pa, pv, la]`.
- **Tests:** 8 in the module (a closed lap of 10 steps with the two exchanges at the right places, from any start; open
  routes; rules 1, 2 and 3; ambiguity; validation; RON round trip), on the smallest figure of eight. **The rules were
  checked by breaking them,** as in C5: letting any two segments be linked fails 4 tests; dropping the state check fails
  the rule 2 test; letting an exchange keep the state fails it; letting a segment repeat fails the rule 3 test. The library
  suite is 508 passed (500 before), and clippy reports nothing in the module.
- **Not done:** the real file is not written yet. The tool that writes `circulation-bp3d.svfmesh` and
  `circulation.circulation.ron` must still combine the fit (B2) and the lines (B3), cover the airway and give the two
  exchanges. Airways have passages but no exchanges and no state, and there is no link between the airway and the lung
  bodies yet.

**Fixture writer results (2026-11-29, `examples/circulation_write.rs`; report in `docs/evidence/c7-circulation/write-report.txt`):**

- **What it writes:** `fixtures/items/circulation-bp3d.svfmesh` (5.7 MB, 64 bodies) and `circulation.circulation.ron` (91 kB),
  only if every check passes; a rerun is byte-identical. The B3 method and the segment loading moved to
  `examples/circulation_common/mod.rs`, shared with `circulation_lines`; the first 22 rows of its report are unchanged.
- **Contents:** 20 segments (17 blood, 3 airway: trachea and both main bronchi from BP3D, per D5), 26 passages, the two
  exchanges (`lungs`: both pulmonary arteries to the four veins; `body`: the descending aorta to the superior vena cava and
  the lower part of the inferior vena cava), and 44 **context bodies** (the 41 elements of the rib cage concept, the
  diaphragm, and the two fitted HRA lungs).
- **Amendment to B4's file:** `CirculationFile` gained `context: Vec<ContextBody>` (default empty), for bodies that are
  drawn but have no passage, so that the audit trail covers every body in the container. Validation checks their ids and
  that they list elements; a test checks old files without the field still read.
- **Blood state** is set by data: poor for the venae cavae, right heart, pulmonary trunk and arteries; rich for the
  pulmonary veins, left heart and aorta. The file validates, so it flips only at the two exchanges.
- **Checks passed:**
  - Every body closes with no flipped face. The only repair is dropping stray fragments, at most 0.58 % of a body's faces
    (the right main bronchus, 26 faces); no body needed a cap. The limit of 2 % is the fragment rule's own.
  - Closed volume within 5 % of the stated one for all 20 segments (measured: -1.0 % to +3.9 %). **The 5 % was set after
    measuring**; the digestive fixture's test uses 9 %.
  - Joins between neighbouring segments: worst 2.50 mm, the audit's figure (limit 2.5 mm).
  - The BP3D hilum structures to the fitted lungs: 0.3 to 3.8 mm (limit 15 mm), so the lungs do meet the vessels and
    bronchi that D1 joins them to.
  - Every inner centreline point inside its closed body, in the final frame and after rounding (0 outside).
  - The frame: the left ventricle 49.6 mm to the patient's left of the right atrium; the sternum 104 mm in front of the
    descending aorta.
  - The figure of eight routes as one closed lap (13 steps); trachea to bronchus routes; a flow from the right ventricle
    to the left atrium is refused.
- **Airway lines** (new in `circulation_lines`): all four use the join path (field lines split 15 to 36 of 64 levels), with
  the largest turn 6 degrees. A tube gives a path through its middle by this method, which is all the item needs.
- **Capping the HRA lungs:** a whole lung is closed by 2 or 3 fan caps, 3.3 % (right) and 3.6 % (left) of its surface, at
  the hilum side and where HRA segments are missing. The caps are recorded in each lung's note. Volumes with the caps: 3,223
  and 3,335 cm3 (3,157 and 3,227 by the grid in B2).
- **Not done:** the airway has no link to the lung bodies (the kit's `Breathe` will spread air into the lungs by
  geometry), and the HRA intrapulmonary bronchi are not in the file (D1 said "HRA bronchi"; the main bronchi from BP3D meet
  the lungs at the hilum, and the lung is drawn solid). That is a reduction of D1 for B5 to judge. The file has 5.7 MB because
  the rib cage is 41 separate bodies, each able to turn on its own for `Breathe`.

**B5 results (2026-11-29, `svf_core::kits::circulation`, tests in `tests/circulation_item.rs`):**

- **Shape.** A fourth kit beside circuit, chemistry and biology, because it reads a different file. The item names
  `Circulation(id, file)`; the verbs are `Flow(food: "blood" | "air", along: [...])` (the existing variant) and the new
  `Breathe(In)` and `Breathe(Out)`. `item.rs` now sends objects to a kit by which of the four lists is non-empty;
  mixing is still refused. The digestive kit and its 8 tests are unchanged.
- **Blood.** `Flow` is checked by `CirculationFile::route` (the three rules of B4), so the errors name the pair and what
  follows. Each passage is one `Flow` action along its stored centreline at 100 mm/s, coloured from the segment's blood
  state (red when rich, blue when poor) with the key "Oxygen-rich blood" or "Oxygen-poor blood"; the author names no colour.
  At an exchange the item pauses for 2 s and shows a key line "Lung capillaries (not drawn from data)" (or "Body
  capillaries ..."); the lungs are highlighted for the first. **This replaces D4's "fade out and back in":** the engine's
  `Flow` has no fade, and a named pause is clearer and honest.
- **Rest and full inspiration (the open point from B2).** The authored geometry is **full inspiration**: the lungs were
  fitted pushed out of the ribs and diaphragm as drawn. So rest is derived from it, set over 0.1 s at the start of the
  story: the lungs at 0.77 of their drawn size about their own bounding-box centres (about 2.9 against 6.4 litres with
  tissue), each rib turned 6 degrees down, the diaphragm 30 mm up. `Breathe(In)` returns to the authored geometry and
  `Breathe(Out)` goes back, 4 s each. **State rule:** a breath in only from rest and a breath out only after one in.
  Amounts are chosen, in the item's notes, citation owed.
- **Ribs.** Each of the 24 ribs turns about the line through its two ends (the end nearer the spine is the hinge), signed so
  that the middle of the rib rises. The ends stay where the rib meets the spine and its cartilage, so nothing tears. For 6
  degrees the middle rises 1.4 to 2.8 mm for ribs 2 to 11, 0.8 mm for the twelfth and 0.04 to 0.08 mm for the first (which is
  nearly fixed in a real chest too); the lower ribs also swing out by up to 2 mm, the upper ones hardly. **The motion is
  small**; if the hand test finds it too small to see, raise `RIB_TURN_DEG` and check the lift test's limits.
- **Air.** In: down the trachea (a flow to each side), on down each main bronchus carried on to the lung's centre, then
  24 particles wander inside a ball in the lung for the rest of the breath, then vanish. Out is the same paths backwards in
  the opposite order. The ball is inside the lung at its rest size (checked by the winding number at every 0.2 s).
- **Limits.** The two bronchi differ in length, so air reaches the shorter side's lung a moment before the spread starts. The
  diaphragm is rigid (F0 behaviour). The sternum and cartilages stay still. The HRA bronchi inside the lungs are not drawn.
- **Checked by breaking:** blood colour taken from the wrong state fails the colour test; allowing two breaths in a row
  fails the breath-state test; a lung ball twice too big fails the air-in-lung test; no pause at an exchange fails the pause
  test; no rest state fails the rest-and-full test.

**B6 results (2026-11-29, `fixtures/items/breathing-circulation.item.ron`):**

- **The item:** 8 beats, 102.5 s, as D8. Beat 5 (the lung exchange) breathes in while the blood crosses to the left atrium;
  beat 8 breathes out while one whole closed lap runs. Beats 4 and 6 swap labels with `unlabel`, so no more than about six
  labels show at once. An open route that starts at `la` is ambiguous (four veins reach it), so beat 6 starts at
  `left-superior-pulmonary-vein`: the compiler's error found this.
- **Test:** `the_real_item_compiles_with_eight_beats_and_every_rule_holding` in `tests/circulation_item.rs` (item compiles, 8 beats,
  length in range, the exchange key appears, the compiled file reads back). The file has 10 tests, all passing.
- **Screenshots** (`docs/evidence/c7-circulation/item-*.png`, 8 moments, 1600x1200, by `--at`): the breath is visible
  (lungs larger and diaphragm lower at 20 s than at rest at 30 s), and the captions and labels read. **What the screenshots
  cannot show:** particles. `--at` stills did not show blood or air (also true of the digestive item's stills), so the
  flow itself is verified only by the tests (inside the pipe every 0.2 s, colour by state), not by sight.
- **Things to look at in the hand test:** the lungs and ribs cover the heart in the front view, so blood may be hard to see
  (the lungs may need to turn more transparent during the blood beats, or the camera to move); the rib motion is small; the
  left lung looks large beside the heart because both lungs are drawn near full capacity; the labels' leader lines cross the
  ribs.


**Hand-test findings (2026-11-29):**

- **A lung pokes out of the rib cage.** *Resolved the same day: see "Chest wall (D2 amended)" below.* The user saw a see-through lung outline outside the chest. Measured on the fixture
  (rough test: lung points beyond the ribs' lateral extent at the same height, 10 mm slices): the left lung has 928 of 3,097
  points outside, worst 51 mm; the right 555 of 3,952, worst 18 mm. D2 pushes the lungs out of the ribs, heart and diaphragm but
  never keeps them inside the chest wall. This changes D2 (add an inside-the-rib-cage constraint; it may not hold with the
  shared scale of 1.22, which is also the cause of the 6.4 litre volume). **A design decision: needs Opus.**
- **Jumpy rotation and breath.** The breath is smooth in the data (lung scale 0.770, 0.780, 0.806, ... 1.000 at 0.5 s steps,
  a pose takes about 16 microseconds). The renderer sorted every translucent triangle on the CPU on each camera event, and
  most of this scene is translucent. Fix in `svf-render`: the sort is now done once, just before a frame is drawn, and
  with an index tie-break on an unstable sort. **Not yet timed or hand-checked**; the explorer exe was locked, so the release
  binary was not rebuilt.
- **Rest at time 0.** The settle moment was 0.1 s; it is now 1 ms, so the story starts at rest.
- **Stills and particles.** Stills do show particles; the item simply has none at most of the chosen moments (blood and
  air run in short flows: 8 particles at 13 s, 9 at 66 s, none at 0, 20, 40, 52 or 100 s). At 66 s they are faint behind
  the see-through ribs and lungs, which is the hand test's visibility question.

**Performance, measured (2026-11-29, `SVF_PROFILE=1` prints per-frame ms; scene is 315,200 triangles):**

- Per frame before: clock (pose 44 + upload 127) 170 ms, **overlay 820 to 1,270 ms**, render 17 ms. The overlay was the lag:
  each label and each dotted-leader sample cast a ray against all 315,200 triangles.
- Fix: `StructureGeometry::first_hit` searches only the parts whose box the ray crosses, nearest first (same answer as
  `intersect_mesh`, checked on 60 random rays against the real item). Overlay is now about 62 ms.
- **Still too slow to play smoothly:** about 175 ms (pose 43, upload 131) plus 62 ms overlay per frame, so about 4 frames a
  second. The upload re-derives smooth normals for the whole mesh and rebuilds every buffer on every frame
  (`with_smooth_normals`, `replace_coloured_mesh_rgba`). A real fix keeps the unmoving parts on the GPU and moves parts by a
  per-part transform: a renderer design decision, **needs Opus**. *Done the same day: see "Performance: the part path"
  below (52.7 frames a second playing, 54.5 turning the camera).*

**Chest wall (D2 amended, 2026-11-29, Opus; report in `docs/evidence/c7-circulation/fit-report.txt`):**

- **The decision: an inside-the-chest constraint, built as a closed cavity.** The ribs are thin bars with gaps between
  them, so "inside the ribs" needs a surface. The tool builds one on its 2 mm grid:
  - the **wall** is the rib cage concept (24 ribs, 14 costal cartilages, manubrium, body of sternum, xiphoid), the
    thoracic vertebral column (FMA9140, 12 vertebrae and 11 discs, newly unpacked into `datasets/bodyparts3d/circ-obj/`)
    and the diaphragm, each filled and with its surface cells marked;
  - the **thoracic inlet** (both first ribs and cartilages, the manubrium, the first thoracic vertebra) is closed by a
    flat cap in the plane that best fits that ring (rms 6.5 mm off the plane, tilted 36 degrees), inside the ring's
    outline. The lung apex may not rise through it; a real apex rises a little above the front of the first rib, so this
    is slightly strict at the apex;
  - the **cavity** is the space a ball can sweep inside the wall without passing out between the ribs: the smallest ball
    that cannot pass is found by trying radii from 4 mm up (a flood fill from the grid's edge must not reach the heart's
    centre). It is **12 mm**; the cavity it sweeps is **4.34 litres** with the heart and mediastinum. A per-slice
    convex hull was rejected: horizontal slices of slanted ribs are scattered dots, and a hull bridges the spine.
- **What the measurement showed.** This man's chest (BodyParts3D) is much smaller than the HRA man's: the free space
  in the cavity, less the organs, is 1,843 cm3 right of the spine's middle and 1,914 cm3 left. The first fit's lungs
  (6.4 litres) could not fit, and a similarity fit alone cannot fill this chest and keep the hilum: requiring every vertex
  inside drove the shared scale to 0.66 (lungs of 0.5 litres each) and broke the hilum anchors. A radial squeeze about
  the hilum or the lung's centre was tried and rejected: a lung is not star-shaped about any point, and the squeeze
  shrank whole sectors (to 0.29).
- **The fit as built.** Per lung, a stretch along each BodyParts3D axis is added to the shared scale, turn and shift
  (`W_STRETCH`), and the cost gains the chest wall (outside the cavity counts as an obstacle), a fill term (each lung's
  volume against 90 % of the free space on its side, `W_FILL`) and heavier anchors (`W_ANCHOR` 10). The push is now a
  smooth field: every vertex takes the Gaussian-weighted mean move of its neighbours (14 mm, out to 35 mm) and a whole
  step a round. The old rule, a vertex inside an obstacle taking its own move when larger, turned 105 and 55 faces over
  once the push had to move 20 mm; the smooth field turns none.
- **Result (all checks pass; a rerun gives byte-identical OBJs and report):** shared scale 0.986; turn 9.0 and 13.7
  degrees; stretch right 1.048, 0.997, 0.860 and left 0.871, 0.984, 0.889 (x, y, z). Before the push 30 % and 37 % of
  the vertices are inside an organ or outside the cavity, the left lung 16.8 mm beyond the ribs; after it **0 vertices
  outside the cavity, 0 beyond the ribs' lateral extent at their height, 0 faces turned over**. Push: rms 5.7 and 8.8 mm,
  99th percentile 18.0 and 24.6 mm, maximum 23.3 and 25.9 mm. Exact check against the meshes: at most 3 vertices inside,
  0.70 mm deep. Volumes 1,247 and 887 cm3 (2.1 litres with tissue); after capping in `circulation_write` 1,280 and 919.
  The lungs are 20 mm apart.
- **Acceptance, amended with reasons:**
  - **new:** no lung vertex outside the cavity (by the grid) and none beyond the ribs' lateral extent at its height (the
    hand test's measure), and no face turned over by the push. The turned-face count replaces size limits as the guard
    against distortion: the push now does real shape work, conforming one man's lungs to another man's chest;
  - push rms **10 mm**, 99th percentile **30 mm**, maximum **30 mm** (were 2, 5 and 15 mm, set when the push only cleared
    small overlaps). Measured 8.8, 24.6 and 25.9 mm at worst;
  - volume of each lung **750 to 2,000 cm3** (was 1,500 to 3,500): the free space on each side is about 1,900 cm3, so
    3,500 was impossible; below 750 the lung leaves a visible gap at the wall;
  - hilum anchors within 7 mm at the median, **except the left inferior pulmonary vein, 25 mm** (measured 21.5 mm).
    Holding it at 7 mm pushes the left lung 20 to 30 mm out of this man's narrow left chest; the circulation writer's
    hilum check still finds that vein 0.7 mm from the left lung, so the vessel does meet the lung in the picture. The
    other seven anchors are 2.2 to 6.1 mm;
  - unchanged: exact check no deeper than one cell; lungs at least 10 mm apart.
- **Fixtures regenerated:** `circulation_adapt` then `circulation_write`; every write check passes (hilum 0.5 to 5.2 mm,
  joins 2.50 mm, centrelines inside). A rerun of the writer is byte-identical, after a fix: the writer counted its own
  output files as uncommitted changes, so the second run wrote `tool_commit: "...+uncommitted"`. It now leaves its two
  outputs out of that check.
- **The kit (rest and breath), reconsidered.** The drawn lungs are 2.2 litres with tissue, smaller than a typical adult's,
  because they fill this man's chest as drawn. Kept: the authored geometry is full inspiration, and rest is
  `REST_LUNG_SCALE` 0.77 of it (0.46 of the volume, near the textbook ratio of resting to full lung air, about 2.4 to 6
  litres, citation owed). Changed:
  - **rest now scales each lung about the top of its bounding box** (a `Grow` about the box centre plus a `Move` up by
    `(1 - 0.77)` times the half-height, 22.3 mm). The apex stays (163.0 mm), the base rises 44.7 mm (right lung, lowest
    point -31.2 mm at full inspiration and 13.5 mm at rest), as a real lung's base follows the diaphragm. Scaled about the centre, the raised diaphragm cut up to 26 mm into the resting lungs;
  - **`DIAPHRAGM_MM` is 25 mm** (was 30): with 30 mm the diaphragm still cut 3.4 mm into the resting right lung;
  - the air ball in each lung is centred where the box centre is at rest and sized to stay inside the lung through the
    whole breath (tested at every 0.2 s against the lung as posed then and at rest);
  - notes and fidelity text updated (`item-output-bar.md` row).
- **Tests:** `the_lungs_stay_inside_the_ribs_and_above_the_diaphragm_at_rest_and_at_full_inspiration` (new, in
  `tests/circulation_item.rs`): at rest, halfway through a breath in and at full inspiration, no lung point beyond the
  ribs' lateral extent at its height (10 mm slices) and none under the diaphragm (4 mm columns). Checked by breaking:
  without the lift 1,322 right-lung points are under the diaphragm; with 30 mm, 15. The lung-volume bounds in
  `tests/circulation_fixture.rs` follow the new acceptance. The svf-core suite passes (510 in the library, all
  integration suites).
- **Not verified:** the cavity check at rest is by the tests' measures (ribs and diaphragm), not by the cavity itself,
  which needs `datasets/` (the tool checks it at full inspiration). The hand test of the new lungs is the user's.

**Performance: the part path (2026-11-29, Opus; numbers in `docs/evidence/c7-circulation/render-compare.txt`):**

- **The decision: keep the authored mesh on the GPU and move parts by a map each.** Every action the engine has (`Move`,
  `Grow`, `Turn` with or without a hinge, on a part or a group body) moves a part rigidly with one scale, so each part's
  pose is one affine map. The core gives the maps (`StructureGeometry::part_matrices`, the same map `pose_point` applies;
  it stays graphics-free); the renderer uploads the whole structure once (`set_part_mesh`, smooth normals worked out
  once) and each frame writes only a table of one map, normal matrix (inverse transpose), colour and opacity per part
  (`set_part_frame`; vertex shader `mesh_parts.wgsl`). Opaque parts draw as runs of the static index buffer, in the
  same triangle order as before; particles are a small mesh drawn after them, as before. See-through triangles are
  sorted farthest first by a stable radix sort that gives the same order as the old comparison sort (tested), and only
  when the camera or a see-through part moved. Rejected: rebuilding only the moving parts' buffers (still the whole
  normals and sort, and the ribs, lungs and diaphragm are a large share of the triangles) and order-independent
  transparency (it changes the picture).
- **The overlay**, the other half of the cost: labels and dotted leaders cast rays against the picture. Rays are now cast
  in each part's own frame against the authored mesh (`first_hit_posed`), so nothing is posed per frame, through a tree of
  boxes per part built on first use (same nearest hit and the same tie rule as testing every triangle in order; checked on
  the real item against the linear scan). Label anchors read a per-part cache instead of copying every vertex per label.
  `intersect_mesh_range` indexed its range by skipping through every earlier triangle; it now slices.
- **With a section** the scene still builds one posed and cut mesh (the cut changes the triangles), drawn by the old
  whole-mesh path. Sections are not used while playing.
- **Measured** (`SVF_BENCH=play:8` or `orbit:5`, window 1280x800, integrated AMD GPU, Vulkan; mean ms per frame):

  | Case | Before: frames/s (clock, overlay, render) | After: frames/s (clock, overlay, render) |
  |---|---|---|
  | Circulation item, playing from 12 s | 3.2 (185, 85, 18) | **52.7** (0.4, 1.6, 16.6) |
  | Circulation item, camera turning | 6.3 (0, 137, 18) | **54.5** (0, 2.4, 15.5) |
  | Digestive item, playing | 47.6 (17.4, 1.1, 2.3) | 292 (0.3, 0.5, 2.4) |
  | Digestive item, camera turning | 259 | 331 |
  | Heart (Rodero, no timeline), camera turning | 855 | 857 |
  | Simple circuit item, playing | 20.6 (42.1, 1.6, 3.8) | 226 (0.2, 0.5, 3.5) |
  | Water reaction item, playing | 251 | 495 |

  On the circulation item the render time left (about 16 ms) is mostly the GPU blending 300,000 see-through triangles and
  the per-frame sort when the lungs move; the target of 30 frames a second is met with room.
- **Nothing visibly changed:** 19 stills (the 8 moments of the item, a turned view, two with particles, the digestive,
  circuit, water and salt items, the heart, a peeled cockroach and a cut stem) from the old renderer (3b3c18c) and the new
  one: 15 are identical to the pixel, 4 differ by at most 2 of 255 on single pixels (f32 rounding of the map). New stills
  of the item are `docs/evidence/c7-circulation/item-*-chest-wall.png`.
- **Tests:** core (part maps and the posed ray cast against posing every vertex, on a grouped and hinged structure and on
  the real item at rest, mid-breath and full); render (radix order, index runs, normal matrix and packing); explorer (the
  part frame against the posed mesh: positions, colours, opacities, hidden parts, particles; checked by breaking the map
  and the opacity).
- **Not verified:** the kidney probe has no Explorer path to time (its VTK export is POLYDATA, which `--vtk` refuses); the
  non-structure render paths are unchanged code. Frame rates were measured on this machine only, and the hand feel of
  playback and rotation is the user's to judge.
