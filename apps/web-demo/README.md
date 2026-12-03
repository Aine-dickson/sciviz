# SVF in a browser (a proof)

The host-neutral player on wasm, drawing the water-molecules item on a canvas. Not a product: one embedded item. Input works: left-drag orbits, middle-drag pans, the wheel zooms, a click picks (`window.svf_picked`), one finger orbits, two fingers pinch and pan.

Build and run (from the repository root; needs `wasm-bindgen` 0.2.126 on the PATH and Python with `websockets`):

```
cargo build --release -p svf-web-demo --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --out-dir apps/web-demo/pkg target/wasm32-unknown-unknown/release/svf_web_demo.wasm
python apps/web-demo/drive.py 26 out.png            # one frame at 26 s, headless, prints what the page reported
python apps/web-demo/drive.py 12 out.png --play --frames 400   # plays, prints frames a second
python apps/web-demo/drive_input.py out                         # sends real mouse and touch events, checks the camera and picks
```

To look at it yourself, serve `apps/web-demo` (`python -m http.server -d apps/web-demo 8000`) and open
`http://localhost:8000/?t=26` (paused at 26 s) or `?play=1` (plays). Add `&nogpu=1` to hide WebGPU: the WebGL2 fallback is
known not to work yet (`docs/embedding.md`).

`?bundle=<file.svfb>` loads an item bundle (made with `cargo run --release -p svf-core --example bundle -- pack <item.ron> <out.svfb>`, put beside `index.html`) instead of the embedded water item: `python apps/web-demo/drive.py 50 out.png --bundle digestive.svfb`.

Frame pacing: a page that is not changing (paused, no input) stops drawing after its first frames, and a gesture, a resize or `?play=1` wakes it. While the picture moves, `svf_render::pace::Governor` may draw less of it on a slow computer; once it stops, the next frame is full size. `window.svf_scale` is the scale of the last frame (1 is full size). `?scale=0.5` pins the moving scale, which `drive_input.py` uses to check the settle path. A test harness that waits for more than the first 10 frames of a paused page will wait forever.
