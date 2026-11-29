# SVF handoff

Last updated: 2026-11-29 (C7: the chest-wall fit and the part-path renderer after hand test 1; see the C7 paragraph). Keep this file short. History lives in `docs/archive/HANDOFF-history-to-2026-11-23.md`
(everything up to this date) and `docs/MILESTONES.md`. Design contracts live in `docs/<feature>.md`.

## Objective

SVF (Scientific Visualization Framework) is a Rust workspace that shows *what something is and how its parts relate*, for
learners. It is the visualisation layer for Mava lessons, built standalone. Target: begin building lessons in January 2027,
with about 75% confidence that SVF produces valuable output across several subjects (`docs/EDUCATIONAL-DIRECTION.md`,
`docs/item-output-bar.md`, `docs/svf-prismal-boundary.md`).

## State

- Workspace: `svf-core` (f64, graphics-free), `svf-render` (wgpu 30, overlay text with fontdue and DejaVu Sans),
  `apps/explorer` (winit host).
- Built:
  - structures (RON) with blocks, sections, peeling, views and relations;
  - the adapted heart (Rodero case 01, F3 form);
  - the KiTS kidney capability probe (paused);
  - timelines (actions, particles, camera, opacity);
  - labels, colour key and in-picture captions;
  - twelve proof-of-concept items in biology, chemistry and physics.
- The proof-of-concept items have done their job: the **authoring convention is agreed** (`docs/authoring-convention.md`,
  decisions in section 9). Items are now polished towards reality through kits, one fidelity level at a time.
- **C1 to C4 are merged into `main`** (#84, #85, squash-merged on 2026-11-23 with the user's OK).
  - C1 is the fidelity scores (`docs/item-output-bar.md`).
  - C2 is the engine gaps: smooth shading, the `Turn` hinge, rounded routes, group `Grow`/`Turn`, and `Cone`.
    Specs: `docs/animation-design.md` sections 27 to 30.
  - C3 and C4 are item documents (`fixtures/items/*.item.ron`), compiled through kits (`svf_core::item`,
    `kits::{circuit, chemistry}`). Design: `docs/item-document.md`.
  - The user hand-tested the three re-authored items live. They work. The labels drifted after a resize; that is fixed
    (the live camera now takes the surface aspect).
- **C5:**
  - Step 1, the audit, is done: `docs/biology-dataset-audit.md`. The user decided that share-alike output is accepted and
    that the small intestine is in scope.
  - The **step 2 design is decided: `docs/digestive-adaptation.md`**. It covers the measurements, decisions D1 to D8, and
    build steps B1 to B6 with acceptance checks. **B1 to B6 are all built** (results at the end of that file).
  - What exists: `obj_import`, `mesh_repair`, `centreline`, `tract`, the biology kit (`kits::biology`, design in
    `docs/item-document.md` section 10), the tool `examples/digestive_adapt.rs`, the fixtures and the item
    `fixtures/items/digestive.item.ron` (9 beats, 100 s). Fidelity: form F3, behaviour F1, appearance F1.
  - The compiler now takes a file reader (`compile_str_with`), and the tract fixtures live in `fixtures/items/`.
  - A renderer crash was found and fixed on the way: a frame with no opaque triangles (all parts see-through, no particles)
    panicked in `encode_scene`.
  - Work is on branch `c5-digestive-adaptation` (local, not pushed, no PR). The gut OBJs are unpacked to
    `datasets/bodyparts3d/gut-obj/` (local only).
- **C6 is prepared:** `docs/authoring-guide.md` is the page the user writes an item from.
- **Nothing is merged without the user's explicit OK.** Never force-push. For stacked PRs that are squash-merged: retarget
  the next PR, then `git merge -s ours origin/main` into its head, after checking that main's tree equals the previous head.

## Decisions not to revisit

- The five item layers, the rules of the convention, and fidelity F0 to F3 per part on form, behaviour and appearance.
- Kits own domain rules; authors do not animate consequences by hand. The item document is RON and compiles to structure files.
- Datasets: any source is allowed when its copyright and licence terms are honoured (attribution; share-alike for derived
  geometry). Each source is audited before use, and the audit is recorded with the item.
- Labels: core computes the overlay and its layout, and the host draws it. The Explorer uses fontdue and DejaVu Sans.
- Animation is an SVF capability. The SVF/Prismal line is whether the learner runs an experiment.
- Claude leads technical direction; merges need the user's OK.

## Standing rules

- Never claim a build, test or runtime result without evidence. Keep "implemented" separate from "user-validated".
- Do not run `cargo fmt` or make formatting-only commits.
- Do not pop or drop the two stashes (`stash@{0}` is M6.1 formatting, `stash@{1}` is the pre-picking backup).
- `datasets/` is local only and gitignored: never commit patient or imaging data.
- Write multi-line or apostrophe-containing shell scripts to a file before running them. `curl` needs `--ssl-no-revoke` here.

## Known issues

- Known warnings (not blocking): unused `VectorSource3::new`, `prepare_imported_scene_with_options/_with_vectors`, and the
  `VseprDemo` fields.
- Labels: the reference axis shows faintly through the caption panel; key swatches look lighter than the lit particles.
- KiTS licence unresolved (CC BY-NC-SA vs CC BY 3.0); the kidney stays a paused probe.
- Still owed by the user: caption wording and pacing, and citations for the authored items. The three re-authored items
  have been seen live; the other proof-of-concept timelines have not.
- PR #41 (VSEPR schematic view) is **superseded**: `main` already has `vsepr_view.rs` in a newer form (checked 2026-11-23).
  Closing it is the user's call.
- A `Grow`/`Turn` on a part that has children now takes the children with it (group transforms); a parent that owns geometry
  cannot be scaled alone. Smooth shading is not applied to the plain `SceneRenderer::new` path (the parametric demo).

## Exact next action

- **Priority from 2026-11-28 (the user): breathing and circulation (C7), then the water and particle view.**
  - **C7 step 2, the design, is written: `docs/circulation-adaptation.md`** (branch `c7-circulation-audit`, local, no
    PR). Decisions D1 to D8, build steps B1 to B6. Key findings: a single similarity fit of the HRA lungs fails (up to
    31 mm conflict), so each lung is fitted at the hilum and pushed out of its neighbours; `Tract`/`Flow` need a graph
    model (`svf_core::circulation`, not `circuit`, which is the electrical kit). **B1, B2 and the blood-network part of B3 are done** (B3: `examples/circulation_lines.rs`; 22 links, 9 on a harmonic-field line and 13 on a join path
    as in C5 D4, all inner points inside; report in `docs/evidence/c7-circulation/lines-report.txt`; the airway, the exchange links and the written fixture files are not done).
    **B4 is done:** `svf_core::circulation` (the file and its three rules, 8 tests, rules checked by breaking them; library suite 508 passed). **The fixture writer is done (2026-11-29):** `examples/circulation_write.rs` writes `fixtures/items/circulation-bp3d.svfmesh` and `circulation.circulation.ron` (20 segments incl. the airway, 26 passages, 2 exchanges, 44 context bodies: rib cage, diaphragm, fitted HRA lungs; all checks pass, byte-identical rerun, `tests/circulation_fixture.rs` 6 tests, whole suite 611 passed; results in the design's last section). `CirculationFile` gained `context`. **B5, the kit, is built (2026-11-29):** `svf_core::kits::circulation` (`Circulation(id, file)`, `Flow(blood|air)` over links, `Breathe(In|Out)`; authored geometry = full inspiration, rest derived; tests/circulation_item.rs 9 tests, rules checked by breaking; results in the design's last section). C5 was merged (#86); C7 is PR #87 (B1 to the fixtures; B5 not yet pushed). **B6 is built (2026-11-29):** `fixtures/items/breathing-circulation.item.ron` (8 beats, 102.5 s, test added, 10 tests pass), screenshots in `docs/evidence/c7-circulation/`, a register row and the guide section. **Hand test 1 (2026-11-29) found the lungs poking out of the rib cage and playback at about 4 frames a second; both are fixed (Opus, 2026-11-29, commits 774ce90 onwards):** D2 amended (the fit keeps the lungs inside a chest cavity closed from the ribs, spine, diaphragm and a capped inlet; 0 lung points outside at rest, mid-breath and full; rest now shrinks each lung about its top, diaphragm 25 mm; design section "Chest wall (D2 amended)"), and a part-path renderer (authored mesh on the GPU once, one map per part per frame; 52.7 frames a second playing, 54.5 turning, was 3.2 and 6.3; 19 stills unchanged to within 2/255; section "Performance: the part path"). Stills do show particles; the item has few moments with any. `SVF_BENCH=play:<s>|orbit:<s>` times frames. **Next: the user rebuilds (`cargo build --release -p svf-explorer`, after closing the running Explorer) and repeats the hand test** (`target\release\svf-explorer.exe --structure fixtures\items\breathing-circulation.item.ron --timeline story`); look at the new lung shape, blood visibility behind the lungs and ribs, and the rib motion. Then push C7 and update PR #87; then the water and particle view. Earlier: B1 and B2 (B2: `examples/circulation_adapt.rs`, all checks pass, rerun byte-identical, report in
    `docs/evidence/c7-circulation/fit-report.txt`; acceptance figures were amended after measuring, with reasons in the
    design). **Open point for B5: the fit draws the lungs near full capacity
    (6.4 L), see the design's B2 limits.** B1: no GLB reader was needed. `tools/dataset-audits/hra-lung/glb_to_obj.py` converts the HRA
    file to OBJs that the existing `obj_import` reads (the user pointed this out). The risky step, B2, passed, so the HRA lungs are used and the fallback is not needed.
  - The C7 step 1 audit is done: `docs/circulation-dataset-audit.md`.
    - BodyParts3D is the backbone. Every join on both loops is within 2.5 mm, and the chamber cavities are closed.
    - BodyParts3D has no lung surface, so the lung lobes come from HRA lung v1.4 (CC BY 4.0), fitted into the
      BodyParts3D frame.
    - `Tract`/`Flow` lack cycles, forks and exchange (section 5 of the audit).
  - Next is the step 2 design, `docs/circulation-adaptation.md` (Opus). It starts by measuring the HRA-to-BodyParts3D
    bronchus fit. The HRA GLB and its OBJs are in `datasets/hra/lung-male-v1.4/` (local only).
- Point 0 below is done: the label fix is committed (`b78b66a`). The C5 PR is still not opened; the branch is not pushed.

0. 2026-11-28: the user hand-tested the digestive item; the only complaint was label tips that looked to sit on
   foreground organs. Fixed with dotted leaders over covering parts (`docs/labels.md` section 4, "Depth cue"); the user
   rebuilt and confirmed the labels look right. The change is **uncommitted** on `c5-digestive-adaptation`
   (`overlay.rs`, `structure_view.rs`, `main.rs`, `labels.md`). Next: commit it, then open the PR.
1. **The user hand-tests the digestive item** (remaining points; labels are now done):
   `target\release\svf-explorer.exe --structure fixtures\items\digestive.item.ron --timeline story`. Look at:
   - the food through the small intestine, where the path turns up to 109°;
   - the pace (60 mm/s for every organ), caption wording and the labels;
   - whether the food is easy enough to see through the see-through organs (waste in the descending colon is faint at full
     size);
   - rotating and zooming (the rectum lies behind the ileum coils in a front view).
2. **Then:** if it is fine, open a PR for `c5-digestive-adaptation` (it contains B1 to B6, the renderer fix, the docs and
   the evidence); merge only with the user's OK. Changes the user asks for in the item are Sonnet work.
3. **C6, the user:** write one item from `docs/authoring-guide.md` with no help, and note the cost (section 7 of the guide).
   It can run at any time. The guide now covers the biology kit (`Tract`, `Flow`, the organ names); its example was
   compiled to check it. An item file with a byte-order mark (PowerShell's `Set-Content -Encoding utf8` writes one) now
   compiles; before, the error was an unhelpful "1:1: Expected opening `(`".
4. Regenerating the fixtures needs `datasets/bodyparts3d/gut-obj/` (FJ2563 to FJ2628, unpacked from the zip).

## Verified

- `cargo test --workspace --release --no-fail-fast`: 0 failures at `cad08f5` on `c3-circuit-kit` (core 476, render 23,
  explorer 87, every fixture suite, plus `simple_circuit_item` 9 and `chemistry_items` 6).
- 2026-11-23: the user hand-tested the three items live ("works"); only labels glitched. Fixed in `2594e48`, user confirmed labels track:
  `SceneRenderer::set_camera` now takes the surface aspect, so views and timeline cameras (fitted at 1280:800) no longer
  draw the scene at a different aspect from the label overlay after a resize. Workspace tests: 670 passed, 0 failed.
- 2026-11-23, `c5-digestive-adaptation`: `cargo test --workspace --release --no-fail-fast` passes, 706 tests in 23 suites
  (including `digestive_item` 8 and `digestive_tract_fixture` 4). The biology
  kit's rule tests were checked by breaking the rule (adjacency, highlight, organ-to-organ timing): each break fails them.
- The renderer fix for an empty opaque buffer cannot be unit-tested without a GPU. It is checked by the stills at the
  start and end of the digestive item (no food, nothing opaque), which crashed before and now write images.
- Screenshots of each item, looked at by Claude, are in `docs/evidence/` (`c5-digestive/` for the digestive item). None have
  been judged live by the user.
