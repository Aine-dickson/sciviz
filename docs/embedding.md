# Embedding SVF in another program (Mava, Rux, a web page)

Status 2026-12-02 (C9, branch `c9-portable-player`). What is proven, what a host must do, and what is not built yet.

## The contract

1. **Same wgpu version as the host.** SVF is on **wgpu 29.0.4**, the version Rux (through vello 0.9) uses. Two wgpu versions
   cannot share a device or a texture. The version is set once, in the workspace `Cargo.toml`.
2. **Three crates, each usable alone.**
   - `svf-core`: item files, compile (`svf_core::item::compile_str_with`), `pose_at(t)`. No graphics, no files except through
     the reader you pass. Builds for wasm32 and Android.
   - `svf-render`: the renderer. `default-features = false` removes winit, so a host without a window type can use it.
     `Host::Offscreen(OffscreenHost { device, queue, width, height, format })` draws into a texture the renderer owns on
     **your** device (`SceneRenderer::offscreen_texture()`), or into a view you give it (`render_into(&view)`).
     `OffscreenHost::headless(w, h, format)` makes a device of its own, for tools and tests.
   - `svf-player`: the host-neutral player: `StructureScene` (timeline clock, camera, sections, picking, labels) and
     `frame::{structure_renderer, upload_structure, refresh_overlay}`.
3. **Per frame, a host does:** `scene.set_time(t)`; `upload_structure(&scene, &mut renderer)`; set the camera
   (`scene.timeline_camera()` then `renderer.set_camera`); `refresh_overlay(&scene, &mut renderer, &mut kit, size)`;
   `renderer.render()`. The Explorer (`apps/explorer`) and the web demo (`apps/web-demo`) are two small examples.
4. **Colour format.** The shaders and the clear colour assume an **sRGB** target. Give an offscreen host an sRGB texture
   format (`Bgra8UnormSrgb` or `Rgba8UnormSrgb`). A window surface that offers only a plain format (a browser canvas) is drawn
   through an sRGB view automatically. If Rux composes into a non-sRGB texture it must reinterpret the view: not yet tried.
5. **Time is the host's.** A frame is a pure function of the item and the time: the same time gives the same picture on
   every device.

## What is proven (measured 2026-12-02)

| Target | Result |
|---|---|
| Windows desktop, window | the Explorer; 756 tests pass on wgpu 29 |
| Headless, no window (`apps/explorer/examples/offscreen.rs`) | **identical** to the windowed frame: maximum pixel difference 0 over 1,920,000 pixels (2 frames) |
| Browser, WebGPU (`apps/web-demo`, Brave headless) | runs, no errors; background pixel (44, 53, 66) equals the desktop's; **59 frames a second** while playing the water item |
| Browser, WebGL2 fallback | **does not work**: the part renderer needs vertex-stage storage buffers, which WebGL2 lacks (`svf-part-table-layout`) |
| Android | `svf-core`, `svf-player` and `svf-render --no-default-features` **compile** for `aarch64` and `x86_64`; never run on a device or emulator. With winit on, an app must enable winit's `android-native-activity` or `game-activity` feature itself |
| iOS | not attempted (Rux refuses it too) |

Screenshots: `docs/evidence/c9-portable/`. Run the browser proof with `apps/web-demo/README.md`.

## Not built yet

- **WebGL2 support** (needs the per-part table moved off storage buffers). **Planned future feature, not scheduled**
  (decided 2026-12-02): initial clients are expected to be on mid-range or better devices, so the web target is WebGPU-only
  for now. Revisit if learners turn out to be on older phones, older iOS or locked-down school machines.
- **The Rux element** that owns a `Player`, gives it Rux's device, registers the texture as Rux does for video and forwards
  pointer events and time. That belongs in Rux; this document is the contract it needs.
- **Running on a real Android device**: cheapest through Rux's own `rux build --target android` once the element exists.

## Pointer input (built 2026-12-02)

`svf_player::pointer::PointerController` is the one gesture path for every host: `press`, `move_to`, `release`, `wheel` for a
mouse, `touch_start`, `touch_move`, `touch_end` for fingers. Each returns a `PointerOutcome`: a new camera, a hover, a click
or nothing. One finger orbits and a still tap is a click; two fingers pinch to zoom and drag together to pan; the left button
orbits, the middle button pans, the wheel zooms. A host applies the camera and calls `StructureScene::pick` on a click.

Verified with real input, not only unit tests (10 controller tests, 766 workspace tests, 0 failures):
- **Explorer window** (Windows, synthesised mouse events): orbit, wheel zoom in and back out (returns to the identical frame),
  middle-drag pan, hover and click naming the part (`Glass bulb`, `Positive end of the cell`, `no part under cursor`).
  Screenshots: `docs/evidence/c9-portable/explorer-input-*.png`.
- **Browser** (`apps/web-demo/drive_input.py`, headless Chromium, WebGPU): left-drag orbit, wheel, click and drag-is-not-click,
  middle-drag pan, one-finger orbit, two-finger pinch, tap pick: 8 of 8 pass. Screenshots: `web-input-*.png`.
- **Not verified live:** touch in the Explorer window. The `WindowEvent::Touch` wiring compiles and uses the same controller
  calls the browser run exercises, but Windows rejected my touch-injection attempt (error 87), so no real finger event reached it.

## Item bundle (built 2026-12-02)

`svf_core::bundle::Bundle` is one file that holds an item document and every file it names, so a host that cannot read a
folder loads an item from one fetch. Layout: magic `SVFBUNDLE1
`, an entry count, then name and data per entry
(`item.ron` first, the rest in name order), then an FNV-1a hash of everything before it. Writing is deterministic. Reading
refuses a wrong magic or version, a cut-short file, a hash mismatch (damage), names that are not plain file names, duplicate
names and a missing item. `Bundle::pack` compiles the item once with a recording reader, so a bundle holds exactly the files
the item reads (the digestive item: its tract file and mesh, 640 KB; a plain item: none). `Bundle::compile` reads only from
the bundle. The core does no file IO; the tool is `cargo run --release -p svf-core --example bundle -- pack <item.ron> <out.svfb>`
(and `check <file.svfb>`).

Checked: 7 tests in `crates/svf-core/tests/bundle.rs` (round trip, stable bytes, bad bytes refused with the reason, unsafe
names refused, a missing file named in the error, and four items compile from a bundle to exactly the same compiled text as
from files); the digestive bundle loaded in the browser with `?bundle=digestive.svfb` (WebGPU, 34 frames a second,
`docs/evidence/c9-portable/web-bundle-digestive-50.png`). The bundle is not compressed.
