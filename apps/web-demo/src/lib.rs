//! SVF in a browser canvas: the host-neutral player (`svf-player`) on wasm, a proof of portability, not a product.
//!
//! It plays the water-molecules item, embedded in the module, on `<canvas id="svf-canvas">`. Query string: `?t=<seconds>`
//! shows that moment, paused; `?play=1` plays from there. It sets `window.svf_frames` to the number of frames drawn, so a
//! test harness can wait for a frame, and `window.svf_error` if the graphics could not start.
#![cfg(target_arch = "wasm32")]

use std::{cell::RefCell, rc::Rc, sync::Arc};

use svf_player::{
    camera_setup::CameraSetup,
    frame::{refresh_overlay, structure_renderer, upload_structure},
    structure_view::{StructureScene, ViewOptions},
};
use svf_render::{overlay::TextKit, SceneRenderer};
use wasm_bindgen::{prelude::*, JsCast};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys},
    window::{Window, WindowId},
};

const ITEM: &str = include_str!("../../../fixtures/items/water-molecules.item.ron");

struct Shared {
    scene: StructureScene,
    renderer: Option<SceneRenderer>,
    kit: TextKit,
    playing: bool,
    last_ms: Option<f64>,
    frames: u32,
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
            }
            WindowEvent::RedrawRequested => {
                let Some(renderer) = s.renderer.as_mut() else { return };
                let now = now_ms();
                if s.playing {
                    let dt = s.last_ms.map_or(0.0, |l| (now - l) / 1000.0);
                    let duration = s.scene.duration().unwrap_or(0.0);
                    let t = (s.scene.time() + dt).min(duration);
                    if s.scene.set_time(t).is_ok() {
                        let _ = upload_structure(&s.scene, renderer);
                        if let Ok(Some(camera)) = s.scene.timeline_camera() {
                            let _ = renderer.set_camera(camera);
                        }
                    }
                    if t >= duration {
                        s.playing = false;
                    }
                }
                s.last_ms = Some(now);
                let size = window.inner_size();
                refresh_overlay(&s.scene, renderer, &mut s.kit, [size.width, size.height]);
                if let Err(error) = renderer.render() {
                    web_sys::console::error_1(&JsValue::from_str(&format!("render: {error}")));
                }
                s.frames += 1;
                publish("svf_frames", &JsValue::from_f64(f64::from(s.frames)));
                publish("svf_time", &JsValue::from_f64(s.scene.time()));
                window.request_redraw();
            }
            _ => {}
        }
    }
}

/// Runs when the module loads.
#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("SVF panicked: {info}")));
    }));
    let structure = svf_core::item::compile_str(ITEM).expect("the embedded item compiles").structure;
    let mut scene = StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None)
        .expect("the embedded item makes a scene");
    let t = query("t").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    scene.load_timeline(0, t).expect("the item has a timeline");
    if let Ok(Some(camera)) = scene.timeline_camera() {
        scene.camera = camera;
    }
    let shared = Rc::new(RefCell::new(Shared {
        scene,
        renderer: None,
        kit: TextKit::new(),
        playing: query("play").is_some(),
        last_ms: None,
        frames: 0,
    }));
    let event_loop = EventLoop::new().expect("an event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    event_loop.spawn_app(App { shared, window: None });
}
