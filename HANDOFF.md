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
- **Rux stress, two leaks found and fixed (2026-12-02/03; Rux commits `05d0702`, `9fe6ad9` on `build/v0.10`, local, not pushed).** Probe:
  `C:/Users/USER/Mobile/rux-harness/svf-stream` (SVF heartbeat PNGs into an `<image>` as data URLs; or K vector curves of N points
  as `<path>`, the way a Prismal frame would be drawn). Owner's rule: **no new Rux element** (only after a proven global need); fix
  Rux's general paths. (1) `IMAGE_SIZES` kept every `src` whole: 10.5 MB/s at 640x400 unique pictures. (2) `converted` (list
  conversion memo) kept a copy of every dead list of 16+ items: 10.5 MB/s at 100 curves of 200 points. Both fixed, tested, driven
  in a release build: pictures level at about 490 MB (decoded-picture budget), 100 curves flat at about 256 MB, 20 curves flat at
  218 MB. Rux frame profile (release, desktop, AMD iGPU): 100 curves x 200 points (20,000 points a frame) patch 6.3 + layout 1.1 +
  scene 0.9 + gpu 8.6 ms, worst 21.9 ms, so 30 fps holds; 640x400 pictures: patch 4.2 + scene 5.9 + gpu 3.7 ms. A real Prismal
  frame is about 1.3 KB (5 representations, 1 series), far below the curve stress. **Conclusion:** Rux can carry Prismal frames as
  `<path>` and text now. SVF pictures can pass through `<image>` for a probe, but SVF itself renders 640x400 in 50 ms on this iGPU
  (`apps/explorer/examples/frames_dump.rs`), so about 20 fps before Rux; a shared-texture path is still the way to full rate and
  is a Rux feature decision (the owner's rule applies). **Not driven:** Android, the web, a phone, Mava's real `<path>` drawing of a
  Prismal frame (Mava F11 is not built). Browser proof of the heartbeat: `docs/evidence/c11-browser-heartbeat/`, `window.svf_speed`.
  **Uncommitted in SVF (branch `c10-heartbeat-cycle`):** `frames_dump.rs`, the web-demo speed hook and `drive.py --speed-test`,
  this handoff, the evidence folder. Disk: C: was 100% full; cleared four `rux-harness` Android targets (22 GB); about 6 GB free.
- **SVF frame cost profile (2026-12-03, heartbeat item, AMD iGPU, release; `frames_dump --no-encode` now prints per-stage ms).**
  Goal set by the user: sharp at high zoom/resolution for students, and it must run on weak school computers. CPU scene eval +
  upload are about 0.2 ms, overlay 2.6 ms: not the problem. `capture_rgba8` (offscreen probe path only) costs 28 ms at 640x400,
  32 ms at 1080p, 101 ms at 4K. Parts: **translucent sort 11-18 ms every frame, any resolution** (315,200 translucent triangles,
  64 ranges, already a radix sort over cached centroids, re-run on every camera change); GPU 15 ms at 640x400 rising to 66 ms at
  4K (fill-rate); at 4K also 27 ms per-frame texture/buffer allocation and 20 ms per-pixel CPU channel swap (probe-only costs).
  Plan, in order: (1) sort only when the eye has moved enough, and off the render thread; (2) reuse capture targets, swizzle on
  the GPU or skip it (probe path); (3) dynamic resolution while the camera moves, full quality still frame on stop; (4) LOD for
  the 315k-triangle translucent shell (most triangles are sub-pixel at 1080p); (5) test weighted OIT only if (1) and (4) fall short,
  since it adds fill-rate on weak GPUs; (6) the shared-texture path into Rux is a Rux owner decision. Budgets: 60 fps at 1080p on
  this iGPU, 30 fps at 4K, still frame within 100 ms of stopping.
  **Step 1 done (uncommitted, `c10-heartbeat-cycle`):** `SceneRenderer::set_sort_tolerance` (default 1 % of the eye's distance
  from its target); the part path re-sorts only when the eye or a see-through part drifted past it, or the see-through set or an
  opacity changed (`sort_drifted`, tested). Heartbeat at 1080p, 90 frames/cycle: 25.3 ms (tolerance 0) to 22.2 ms (1 %) to
  18.6 ms (3 %); at 1 % the frames are bit-identical to the exact sort, at 3 % at most 7/255 off. Modest, because the beating
  heart moves a see-through part more than 1 % on most frames. Remaining 1080p cost is GPU fill plus the sort that still runs.
  **Step 2 done (2026-12-03, committed on `c10-heartbeat-cycle`):** dynamic resolution. `SceneRenderer::set_render_scale`
  (scene drawn into the top-left of a full-size texture, enlarged by `upscale.wgsl`, overlay drawn after at full size; 1.0 is
  the old path, bit-identical), `svf_render::pace::Governor` (pure policy, 10 unit tests: steps down on slow frames, **keeps a step
  only if it helped by 10 %**, climbs back, pauses between gestures ignored, full-size frame 150 ms after the picture stops),
  wired into the explorer (`SVF_RENDER_SCALE`, `SVF_TARGET_FPS`, `SVF_SORT_TOLERANCE`, bench prints the scales used) and the web
  demo (also stops drawing when idle; `svf_scale`; `?scale=` pins it; `drive_input.py` checks the idle and settle paths in a real
  browser: all pass). Screenshots always full size. Evidence: `docs/evidence/c12-dynamic-resolution/`. 792 tests pass.
  **Correction of the 50 ms figure:** that was the offscreen capture path (per-frame buffer allocation, synchronous full-size readback,
  CPU colour swap), the path the Rux `<image>` probe uses. The live explorer window draws the heartbeat at about 6 ms a frame
  (about 145 fps) at full size on this iGPU; a fixed 0.5 scale gives 4.6 ms.
  **What the live bench shows (explorer, heartbeat, release, this iGPU):** orbiting costs 22 ms a frame (45 fps) at full size,
  and a fixed 0.5 scale does not help (20.9 ms): the cost is the 315k-triangle see-through sort, not pixels. With the sort never
  re-run the same orbit is 5.9 ms (161 fps); tolerance 5 % gives median 6.0 ms but 95th 25.9 ms. The governor
  correctly tried 0.85 during orbit, saw no gain, reverted and held. So the governor serves pixel-bound machines (weak GPUs,
  4K); the orbit stall needs step 3.
  **Step 3 done (2026-12-03, committed): the sort.** (1) `parts::order_translucent`: pair radix sort (8-bit digits, histograms
  counted while the keys are made, `[u32;3]` triangle gather, buffers reused): **exact, bit-identical frames**, 21.3 ms to 8.9 ms
  for 315,200 triangles (`cargo test --release -p svf-render sort_timing -- --ignored --nocapture`); the old `far_first` is
  now the test reference. Orbit in the explorer with an exact sort every frame: 22.3 ms to 15.1 ms (65 fps). (2) Sort throttle:
  `SceneRenderer::set_sort_allowed` and `Governor::sort_allowed`; when a scale step does not help the governor tries throttling
  the sort of a moving picture to one per 100 ms (exact again the moment it stops), keeps it only if it helped by 10 %, lifts it
  first when the load drops. Orbit with the governor and `SVF_TARGET_FPS=120`: **124.7 fps, median 6.3 ms, 95th 20.4 ms, scale
  stayed 1.0** (was 45 fps). 797 tests pass; browser `drive_input.py` passes.
  **Exact at rest:** `SceneRenderer::set_sort_exact` / `Governor::picture_settled`: once the picture has stood still for 150 ms
  the sort ignores the 1 % drift tolerance, so a stopped picture has the exact order. Every trade-off now self-corrects within
  about 150 ms of stopping (user's criterion: not permanent, under a second).
  **Not tested on a weak machine; only simulated (`SVF_TARGET_FPS`).** Remaining options, not needed on this machine: sort off
  the render thread (native only), LOD for the 315k shell (content decision), order-independent transparency (changes the look;
  owner's decision), MSAA for the still frame, the capture-path fixes (target reuse, GPU swizzle) and the Rux shared texture
  (only the Rux image path needs them). **Next action:** the user hand-tests orbit and zoom on the heartbeat
  (`svf-explorer --structure fixtures\items\heartbeat.item.ron --timeline story`, a build from this branch; the explorer
  exe in `target/release` was locked by running windows, so the fresh one is `target/release/deps/svf_explorer.exe`), and says if
  the stale order during fast motion is visible anywhere; then decide whether to merge `c10-heartbeat-cycle`.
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
