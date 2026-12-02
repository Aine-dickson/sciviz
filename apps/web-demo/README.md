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
