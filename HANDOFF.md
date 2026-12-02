# SVF handoff

Last updated: 2026-12-02 (C8 and C9 merged). Keep this file short. History lives in `docs/archive/HANDOFF-history-to-2026-11-23.md`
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
  - Merged (#86). The gut OBJs are unpacked to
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

- **C9, a portable player: merged (#90, 2026-12-02).** Plan:
  `C:/Users/USER/.claude/plans/partitioned-dreaming-wind-of-5191df2f-e46d-4c64-ab04-dba11c83c1c7.md`. Contract and results:
  `docs/embedding.md`. Done: SVF on **wgpu 29** (Rux's version); renderer draws to a window or a host-owned texture, winit
  optional; new crate `svf-player` (scene, camera, frame glue, moved out of the Explorer); headless example identical to the
  windowed frame; `apps/web-demo` runs in a browser on WebGPU at 59 frames a second; Android compile-checked.
  Pointer input (mouse and touch) is now in `svf-player::pointer`, used by the Explorer and `apps/web-demo`; verified with real
  input in the Explorer window and in a browser (`docs/embedding.md`, "Pointer input"). Touch in the Explorer window is
  compile-checked only.
  The item bundle (B3) is built too: `svf_core::bundle`, the `bundle` example, `?bundle=` in the web demo (`docs/embedding.md`, "Item bundle").
  **Not done:** WebGL2 (the part path needs vertex storage buffers), anything on a real Android device, the Rux element.
  **Next action:** the user chooses (see the candidates below). The Rux element is Rux's side.
- **Decision (2026-12-02): WebGL2 is a planned future feature, not scheduled.** Initial clients are expected to be on mid-range
  or better devices, so the web target is WebGPU-only for now. Revisit if learners turn out to be on older phones or school
  hardware. Cost: a second part-drawing path without storage buffers (`docs/embedding.md`). Deadline pressure: no further
  optimising for now.
- **C8** (glass of water, `kits::matter`) is merged (#89, 2026-12-02).
- Mava is built in **Ruxlang** (the user's UI language, `Mobile/UI research`). The brief for the Mava session is `docs/svf-for-mava.md`.
- C7 and C5 are merged (#86, #87, #88). C6 (the user writes one item from `docs/authoring-guide.md` unaided and notes the
  cost, guide section 7) can run at any time; the guide now covers the matter kit too.
- Candidates, for the user to choose: ice and steam in the same kit (states of matter), a second item per kit to
  prove generality, or the SVF/Prismal integration. **Integration:** design note `docs/svf-prismal-integration.md` (PR `docs/svf-prismal-integration`, not merged). Mava is the
  integration point; the first case is heart rate against exercise, SVF told a cardiac phase as scene time. **C10 (branch
  `c10-heartbeat-cycle`, not merged, user has not seen it live):** the SVF side is built: repeating items (`repeats: true`,
  `set_cycle_time`), the circulation kit's `Heartbeat`, `fixtures/items/heartbeat.item.ron`, 7 tests (6 in svf-core, 1 in svf-player), 780 pass in the workspace,
  stills in `docs/evidence/c10-heartbeat/`. Next: the user watches it (`svf-explorer --structure fixtures\items\heartbeat.item.ron
  --timeline story`, it loops); then the browser proof. **Prismal side done 2026-12-02** (repo C:/Users/USER/Prismal, branch `host-typed-observations`, commit
  a97df9b, local only, not pushed): `observation_data` (MS-001, D-108), `live` read at the instant shown, and
  `examples/heart-rate.md`; Prismal tests pass (391). The user allowed Claude to work in Prismal for SVF-related changes; Prismal's
  rules apply there (no AI attribution, no em dashes, register entries).
- Regenerating the gut fixtures needs `datasets/bodyparts3d/gut-obj/` (unpacked from the zip, local only).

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
