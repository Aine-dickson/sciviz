# SVF handoff

Last updated: 2026-11-23 (after C1 to C4 were merged and the C5 step 2 design was written). Keep this file short. History lives in `docs/archive/HANDOFF-history-to-2026-11-23.md`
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
    build steps B1 to B6 with acceptance checks.
  - Work is on branch `c5-digestive-adaptation`. The gut OBJs are unpacked to `datasets/bodyparts3d/gut-obj/` (local
    only).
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

1. **C5 build, on Sonnet:** steps B5 and B6 of `docs/digestive-adaptation.md` section 3, on `c5-digestive-adaptation`.
   - B1 to B4 are done. The fixtures `fixtures/structures/digestive-bp3d.svfmesh` and `digestive-bp3d.tract.ron` are
     committed: 14 path organs and the appendix, made with tool commit `0f0f854`. Results are after section 3 of the
     design.
   - B5's kit reads the tract file (`svf_core::tract::TractFile`), not the dataset. The `Flow` joins consecutive organs'
     centrelines; their ends are within 5 mm (the fixture test checks this).
   - The small-intestine paths run through the chunk joins (D4 as amended): all points are inside, but the largest
     turn is 109°. Look at the flow there in B6's screenshots.
   - Regenerating the fixtures needs `datasets/bodyparts3d/gut-obj/` (FJ2563 to FJ2628, unpacked from the zip).
   - B2 found that after an exact weld **every gut element is already a closed single shell**. Nothing is capped, so the
     outer tract ends use D2's farthest-vertices rule, and B3's closed test cases are the ones that matter. Each step has its acceptance check; commit per step. Escalate to Opus ("needs Opus") only if
   the B3 centreline checks fail in a way the fallback there does not cover, or if a measurement contradicts section 1.
2. **C6, the user:** write one item from `docs/authoring-guide.md` with no help, and note the cost (section 7 of the guide).
   It can run at any time.

## Verified

- `cargo test --workspace --release --no-fail-fast`: 0 failures at `cad08f5` on `c3-circuit-kit` (core 476, render 23,
  explorer 87, every fixture suite, plus `simple_circuit_item` 9 and `chemistry_items` 6).
- 2026-11-23: the user hand-tested the three items live ("works"); only labels glitched. Fixed in `2594e48`, user confirmed labels track:
  `SceneRenderer::set_camera` now takes the surface aspect, so views and timeline cameras (fitted at 1280:800) no longer
  draw the scene at a different aspect from the label overlay after a resize. Workspace tests: 670 passed, 0 failed.
- Screenshots of each item, looked at by Claude, are in `docs/evidence/`. None have been judged live by the user.
