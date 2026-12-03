//! SVF in a browser canvas: the host-neutral player (`svf-player`) on wasm, a proof of portability, not a product.
//!
//! It plays the water-molecules item, embedded in the module, on `<canvas id="svf-canvas">`. Query string: `?t=<seconds>`
//! shows that moment, paused; `?play=1` plays from there; `?bundle=<file.svfb>` loads that bundle (made by the `bundle` example) instead. It sets `window.svf_frames` to the number of frames drawn, so a
//! test harness can wait for a frame, and `window.svf_error` if the graphics could not start.
#![cfg(target_arch = "wasm32")]

use std::{cell::RefCell, rc::Rc, sync::Arc};

use svf_player::{
    camera_setup::CameraSetup,
    frame::{refresh_overlay, structure_renderer, upload_structure},
    pointer::{PointerButton, PointerController, PointerOutcome},
    structure_view::{StructureScene, ViewOptions},
};
use svf_render::{overlay::TextKit, SceneRenderer};
use wasm_bindgen::{prelude::*, JsCast};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys},
    window::{Window, WindowId},
};

const ITEM: &str = include_str!("../../../fixtures/items/water-molecules.item.ron");

struct Shared {
    scene: StructureScene,
    renderer: Option<SceneRenderer>,
    kit: TextKit,
    pointer: PointerController,
    playing: bool,
    last_ms: Option<f64>,
    frames: u32,
    /// How much of a moving picture to draw (`svf_render::pace`); the picture is drawn in full once it stops.
    governor: svf_render::pace::Governor,
    /// The camera of the last frame, to tell whether the picture moved.
    last_camera: Option<svf_core::camera::Camera3>,
}

struct App {
    shared: Rc<RefCell<Shared>>,
    window: Option<Arc<Window>>,
}

fn now_ms() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

fn publish(name: &str, value: &JsValue) {
    if let Some(w) = web_sys::window() {
        let _ = js_sys::Reflect::set(&w, &JsValue::from_str(name), value);
    }
}

fn query(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    search.trim_start_matches('?').split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == name).then(|| v.to_owned())
    })
}

/// Apply what a pointer gesture produced: a new camera goes to the renderer, a click picks a part and publishes its
/// title as `window.svf_picked` (empty when nothing is under the pointer).
fn apply(s: &mut Shared, window: &Window, outcome: Option<PointerOutcome>) {
    let Some(renderer) = s.renderer.as_mut() else { return };
    match outcome {
        Some(PointerOutcome::Camera(camera)) => {
            if renderer.set_camera(camera).is_ok() {
                s.scene.camera = camera;
                let eye = camera.look_at().position().to_vector();
                publish("svf_eye", &JsValue::from_str(&format!("{:.4},{:.4},{:.4}", eye.x, eye.y, eye.z)));
                window.request_redraw();
            }
        }
        Some(PointerOutcome::Click([x, y])) => {
            let size = window.inner_size();
            let title = renderer
                .camera()
                .ray_from_viewport(x, y, size.width, size.height)
                .ok()
                .and_then(|ray| s.scene.pick(&ray))
                .map_or_else(String::new, |part| s.scene.part_title(part));
            publish("svf_picked", &JsValue::from_str(&title));
        }
        _ => {}
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("svf-canvas"))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("the page needs a canvas with id svf-canvas");
        let attributes = Window::default_attributes().with_canvas(Some(canvas));
        let window = Arc::new(event_loop.create_window(attributes).expect("a window on the canvas"));
        self.window = Some(window.clone());
        let shared = self.shared.clone();
        wasm_bindgen_futures::spawn_local(async move {
            // The scene is borrowed for the whole set-up; events that arrive meanwhile are skipped.
            let made = {
                let guard = shared.borrow();
                structure_renderer(window.clone(), &guard.scene).await
            };
            match made {
                Ok(renderer) => {
                    shared.borrow_mut().renderer = Some(renderer);
                    window.request_redraw();
                }
                Err(error) => {
                    web_sys::console::error_1(&JsValue::from_str(&format!("SVF graphics: {error}")));
                    publish("svf_error", &JsValue::from_str(&error.to_string()));
                }
            }
        });
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else { return };
        let Ok(mut guard) = self.shared.try_borrow_mut() else { return };
        let s = &mut *guard;
        match event {
            WindowEvent::Resized(size) => {
                if let Some(r) = s.renderer.as_mut() {
                    let _ = r.resize(size);
                }
                window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let camera = s.renderer.as_ref().map(|r| *r.camera());
                if let Some(camera) = camera {
                    let outcome = s.pointer.move_to([position.x, position.y], &camera, window.inner_size().height);
                    apply(s, &window, outcome.ok());
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => PointerButton::Other,
                };
                if state == ElementState::Pressed {
                    s.pointer.press(button);
                } else {
                    let outcome = s.pointer.release(button);
                    apply(s, &window, Some(outcome));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / 100.0,
                };
                let camera = s.renderer.as_ref().map(|r| *r.camera());
                if let Some(camera) = camera {
                    let outcome = s.pointer.wheel(notches, &camera);
                    apply(s, &window, outcome.ok());
                }
            }
            WindowEvent::Touch(touch) => {
                let at = [touch.location.x, touch.location.y];
                let camera = s.renderer.as_ref().map(|r| *r.camera());
                let outcome = match touch.phase {
                    TouchPhase::Started => {
                        s.pointer.touch_start(touch.id, at);
                        None
                    }
                    TouchPhase::Moved => camera
                        .and_then(|c| s.pointer.touch_move(touch.id, at, &c, window.inner_size().height).ok()),
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        Some(s.pointer.touch_end(touch.id, touch.phase == TouchPhase::Cancelled))
                    }
                };
                apply(s, &window, outcome);
            }
            WindowEvent::RedrawRequested => {
                let Some(renderer) = s.renderer.as_mut() else { return };
                let now = now_ms();
                if s.playing {
                    // The host page sets how fast scene time runs: `window.svf_speed = 2` is twice as fast (default 1).
                    let speed = web_sys::window()
                        .and_then(|w| js_sys::Reflect::get(&w, &JsValue::from_str("svf_speed")).ok())
                        .and_then(|v| v.as_f64())
                        .filter(|v| v.is_finite() && *v >= 0.0)
                        .unwrap_or(1.0);
                    let dt = s.last_ms.map_or(0.0, |l| (now - l) / 1000.0) * speed;
                    let duration = s.scene.duration().unwrap_or(0.0);
                    let repeats = s.scene.repeats();
                    let t = if repeats { s.scene.time() + dt } else { (s.scene.time() + dt).min(duration) };
                    let shown = if repeats { s.scene.set_cycle_time(t) } else { s.scene.set_time(t) };
                    if shown.is_ok() {
                        let _ = upload_structure(&s.scene, renderer);
                        if let Ok(Some(camera)) = s.scene.timeline_camera() {
                            let _ = renderer.set_camera(camera);
                        }
                    }
                    if t >= duration && !repeats {
                        s.playing = false;
                    }
                }
                s.last_ms = Some(now);
                // Less of a moving picture on a computer too slow for all of it; all of it once it stops.
                let camera = *renderer.camera();
                let moved = s.last_camera.replace(camera).is_some_and(|last| last != camera);
                let scale = s.governor.frame(now, moved || s.playing);
                renderer.set_render_scale(scale);
                renderer.set_sort_allowed(s.governor.sort_allowed());
                renderer.set_sort_exact(s.governor.picture_settled());
                publish("svf_scale", &JsValue::from_f64(f64::from(renderer.render_scale())));
                let size = window.inner_size();
                refresh_overlay(&s.scene, renderer, &mut s.kit, [size.width, size.height]);
                if let Err(error) = renderer.render() {
                    web_sys::console::error_1(&JsValue::from_str(&format!("render: {error}")));
                }
                s.frames += 1;
                publish("svf_frames", &JsValue::from_f64(f64::from(s.frames)));
                publish("svf_time", &JsValue::from_f64(s.scene.time()));
                // A page that is not changing draws nothing (a weak laptop's battery and heat): keep going while the
                // timeline plays, for the first few frames (a test harness waits for them), and until the full-size
                // frame after a gesture has been drawn. A gesture, a resize or a new camera asks for its own redraw.
                if s.playing || s.frames < 10 || s.governor.settle_deadline().is_some() {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }
}

/// Fetch a bundle from `url`, relative to the page.
async fn fetch_bundle(url: &str) -> Result<svf_core::bundle::Bundle, String> {
    let window = web_sys::window().ok_or("no window")?;
    let response: web_sys::Response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|e| format!("fetch {url}: {e:?}"))?
        .dyn_into()
        .map_err(|_| "fetch gave no response".to_owned())?;
    if !response.ok() {
        return Err(format!("fetch {url}: HTTP {}", response.status()));
    }
    let buffer = wasm_bindgen_futures::JsFuture::from(response.array_buffer().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    svf_core::bundle::Bundle::from_bytes(&js_sys::Uint8Array::new(&buffer).to_vec()).map_err(|e| format!("{url}: {e}"))
}

async fn load_structure() -> Result<svf_core::structure::Structure, String> {
    // `?bundle=<file.svfb>` loads an item and its files from one fetch; without it the embedded water item plays.
    match query("bundle") {
        Some(url) => Ok(fetch_bundle(&url).await?.compile().map_err(|e| e.to_string())?.structure),
        None => Ok(svf_core::item::compile_str(ITEM).map_err(|e| e.to_string())?.structure),
    }
}

/// Runs when the module loads.
#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("SVF panicked: {info}")));
    }));
    wasm_bindgen_futures::spawn_local(async {
        let structure = match load_structure().await {
            Ok(structure) => structure,
            Err(error) => {
                web_sys::console::error_1(&JsValue::from_str(&format!("SVF item: {error}")));
                publish("svf_error", &JsValue::from_str(&error));
                return;
            }
        };
        let mut scene = StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None)
            .expect("the item makes a scene");
        let t = query("t").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        scene.load_timeline(0, t).expect("the item has a timeline");
        if let Ok(Some(camera)) = scene.timeline_camera() {
            scene.camera = camera;
        }
        let shared = Rc::new(RefCell::new(Shared {
            scene,
            renderer: None,
            kit: TextKit::new(),
            pointer: PointerController::new(),
            playing: query("play").is_some(),
            last_ms: None,
            frames: 0,
            // `?scale=0.5` draws every moving frame at that scale (the full-size frame still follows when it stops).
            governor: match query("scale").and_then(|v| v.parse::<f32>().ok()) {
                Some(scale) => svf_render::pace::Governor::pinned(1000.0 / 60.0, scale),
                None => svf_render::pace::Governor::new(1000.0 / 60.0),
            },
            last_camera: None,
        }));
        let event_loop = EventLoop::new().expect("an event loop");
        event_loop.set_control_flow(ControlFlow::Poll);
        event_loop.spawn_app(App { shared, window: None });
    });
}
