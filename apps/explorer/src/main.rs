use std::sync::Arc;

mod screenshot;
mod vtk_loading;
mod vsepr_demo;

use svf_player::pointer::{PointerButton, PointerController, PointerOutcome};
use svf_player::structure_view;
use vtk_loading::ImportedScene;

use svf_core::{
    camera_navigation::{self, CameraNavigationConfig},
    dataset::Dataset,
    fields::{
        FieldAssociation, FieldMetadata, ScalarField, VectorBasis3, VectorField3, VectorValue3,
    },
    geometry::{PointSet3, TriangleMesh3},
    isosurface::{extract_tetrahedral_isosurface, Isosurface3},
    isosurface_field_transfer::{map_transferred_scalar_field, transfer_point_scalar_field, MappedIsosurface3},
    sampling::{
        Domain1D, Domain2D, SampleValue, SampledSurface3, SamplingSpec2D, StructuredGrid2D,
        sample_scalar_2d,
    },
    scalar_visualization::{
        ColorMap, ColorRgba, MappedSurface3, ScalarRangeMode, SurfaceProvenance3,
        map_scalar_field,
    },
    spatial::WorldPoint3,
    surface_inspection::{inspect_boundary_surface, inspect_isosurface, InspectedEntity3},
    surface_triangulation::TriangulatedSurface3,
    vector_glyphs::{build_vector_glyphs, VectorGlyphSet3, VectorScalePolicy3},
    vector_visualization::{analyze_vector_sources, resolve_vector_sources},
    unstructured::{CellType3, UnstructuredGrid3},
};
use svf_render::SceneRenderer;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

const INITIAL_AMPLITUDE: f64 = 1.0;
const AMPLITUDE_STEP: f64 = 0.25;
const MAX_AMPLITUDE: f64 = 3.0;
const MIN_AMPLITUDE: f64 = 0.0;

/// Keyboard commands of the structure view.
#[derive(Clone, Copy, Debug, PartialEq)]
enum StructureCommand {
    Isolate,
    ShowAll,
    CycleSection,
    MoveSection(f64),
    FlipSection,
    Peel,
    Restore,
    NextView,
}

/// Keyboard commands of the timeline player.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TimelineCommand {
    TogglePlay,
    Scrub(f64),
    Beat(bool),
    Rewind,
    NextTimeline,
}

/// Seconds a Left or Right key press moves the timeline.
const SCRUB_STEP_S: f64 = 0.5;

/// A timed run for measuring (`SVF_BENCH=play:<seconds>` plays the loaded timeline, `SVF_BENCH=orbit:<seconds>` turns
/// the camera a little every frame); it prints a summary of the frames and exits.
#[derive(Clone, Debug)]
struct Bench {
    orbit: bool,
    seconds: f64,
    started: Option<std::time::Instant>,
    last: Option<std::time::Instant>,
    /// Per frame: clock, overlay, render and the whole frame interval, in milliseconds.
    frames: Vec<[f64; 4]>,
    /// The render scale each of those frames was drawn at.
    scales: Vec<f32>,
}

impl Bench {
    fn from_env() -> Option<Self> {
        let value = std::env::var("SVF_BENCH").ok()?;
        let (kind, seconds) = value.split_once(':')?;
        Some(Self { orbit: kind == "orbit", seconds: seconds.parse().ok()?, started: None, last: None, frames: Vec::new(), scales: Vec::new() })
    }

    fn summary(&self) -> String {
        let column = |k: usize| {
            let mut v: Vec<f64> = self.frames.iter().map(|f| f[k]).collect();
            v.sort_by(f64::total_cmp);
            let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
            let at = |q: f64| v.get(((v.len().saturating_sub(1)) as f64 * q).round() as usize).copied().unwrap_or(0.0);
            format!("mean {mean:.1}, median {:.1}, 95th {:.1}, max {:.1}", at(0.5), at(0.95), at(1.0))
        };
        let mut used: Vec<(f32, usize)> = Vec::new();
        for &scale in &self.scales {
            match used.iter_mut().find(|(s, _)| (*s - scale).abs() < 1e-3) {
                Some((_, n)) => *n += 1,
                None => used.push((scale, 1)),
            }
        }
        used.sort_by(|a, b| b.0.total_cmp(&a.0));
        let scales = used.iter().map(|(s, n)| format!("{s:.2} x{n}")).collect::<Vec<_>>().join(", ");
        let wall = self.started.zip(self.last).map_or(0.0, |(a, b)| (b - a).as_secs_f64());
        format!(
            "bench {}: {} frames in {wall:.2} s = {:.1} frames/s\n  clock ms: {}\n  overlay ms: {}\n  render ms: {}\n  frame interval ms: {}
  render scales: {scales}",
            if self.orbit { "orbit" } else { "play" },
            self.frames.len(),
            self.frames.len() as f64 / wall.max(1e-9),
            column(0),
            column(1),
            column(2),
            column(3)
        )
    }
}

/// Cost of the frames played since Space: building the pose and uploading it.
#[derive(Clone, Copy, Debug, Default)]
struct FrameStats {
    frames: u32,
    pose: std::time::Duration,
    upload: std::time::Duration,
    worst: std::time::Duration,
}

impl FrameStats {
    fn add(&mut self, pose: std::time::Duration, upload: std::time::Duration) {
        self.frames += 1;
        self.pose += pose;
        self.upload += upload;
        self.worst = self.worst.max(pose + upload);
    }

    fn report(&self) -> String {
        if self.frames == 0 {
            return "Paused.".to_owned();
        }
        let n = f64::from(self.frames);
        format!(
            "Played {} frames: pose {:.2} ms + upload {:.2} ms per frame on average, worst {:.2} ms (excludes drawing).",
            self.frames,
            self.pose.as_secs_f64() * 1000.0 / n,
            self.upload.as_secs_f64() * 1000.0 / n,
            self.worst.as_secs_f64() * 1000.0,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ExplorerMode {
    #[default]
    Parametric,
    Unstructured,
    StructuredScalar,
    UnstructuredScalar,
    Vectors,
    CellVectors,
    Isosurface,
    ColoredIsosurface,
    Imported,
    Vsepr,
    Structure,
}

impl ExplorerMode {
    fn window_title(self, amplitude: f64) -> String {
        match self {
            Self::Parametric => window_title(amplitude),
            Self::Unstructured => {
                "Scientific Visualization Framework — Unstructured volume (hex + tetra)"
                    .to_owned()
            }
            Self::StructuredScalar => {
                "Scientific Visualization Framework — Structured point scalar".to_owned()
            }
            Self::UnstructuredScalar => {
                "Scientific Visualization Framework — Unstructured cell scalar".to_owned()
            }
            Self::Vectors => {
                "Scientific Visualization Framework — 3D vector field glyphs".to_owned()
            }
            Self::CellVectors => {
                "Scientific Visualization Framework — structured cell vector glyphs".to_owned()
            }
            Self::Isosurface => {
                "Scientific Visualization Framework — tetrahedral isosurface (iso=0)".to_owned()
            }
            Self::ColoredIsosurface => {
                "Scientific Visualization Framework — colored tetrahedral isosurface".to_owned()
            }
            Self::Imported => "Scientific Visualization Framework — imported VTK dataset".to_owned(),
            Self::Vsepr => "SVF VSEPR schematic — left CH4: tetrahedral | right H2O: bent".to_owned(),
            Self::Structure => "SVF structure".to_owned(),
        }
    }
}

struct Explorer {
    window: Option<Arc<Window>>,
    renderer: Option<SceneRenderer>,
    mode: ExplorerMode,
    amplitude: f64,
    surface: Option<SampledSurface3>,
    _triangulated_surface: Option<TriangulatedSurface3>,
    _scalar_dataset: Option<Dataset>,
    _surface_provenance: Option<SurfaceProvenance3>,
    _mapped_surface: Option<MappedSurface3>,
    _vector_dataset: Option<Dataset>,
    _vector_glyphs: Option<VectorGlyphSet3>,
    _isosurface_dataset: Option<Dataset>,
    _isosurface: Option<Isosurface3>,
    _mapped_isosurface: Option<MappedIsosurface3>,
    imported_scene: Option<ImportedScene>,
    structure_scene: Option<structure_view::StructureScene>,
    /// Part index of the last click that hit a part (target of `I`).
    selected_part: Option<usize>,
    /// Drag, wheel and click gestures (host-neutral, in `svf-player`).
    pointer: PointerController,
    /// Render one frame to this PNG and exit (stage 5b).
    screenshot_path: Option<std::path::PathBuf>,
    /// Process exit code to use after the event loop ends.
    exit_code: i32,
    /// When the timeline clock last advanced (while playing).
    last_tick: Option<std::time::Instant>,
    frame_stats: FrameStats,
    /// Font and glyph atlas for the overlay (labels, key, caption).
    text_kit: svf_render::overlay::TextKit,
    bench: Option<Bench>,
    /// Chooses how much of a moving picture to draw (`svf_render::pace`); the picture is drawn in full once it stops.
    governor: svf_render::pace::Governor,
    /// `SVF_RENDER_SCALE=<0.25..1>` draws every frame at that scale and switches the governor off (for measuring).
    fixed_scale: Option<f32>,
    /// The camera of the last frame, to tell whether the picture moved.
    last_camera: Option<svf_core::camera::Camera3>,
    /// The clock the governor's times are read from.
    started: std::time::Instant,
    /// `SVF_SORT_TOLERANCE=<fraction>` (for measuring) has been given to the renderer.
    tolerance_applied: bool,
}

impl Default for Explorer {
    fn default() -> Self {
        Self::new(ExplorerMode::default())
    }
}

impl Explorer {
    fn new(mode: ExplorerMode) -> Self {
        Self {
            window: None,
            renderer: None,
            mode,
            amplitude: INITIAL_AMPLITUDE,
            surface: None,
            _triangulated_surface: None,
            _scalar_dataset: None,
            _surface_provenance: None,
            _mapped_surface: None,
            _vector_dataset: None,
            _vector_glyphs: None,
            _isosurface_dataset: None,
            _isosurface: None,
            _mapped_isosurface: None,
            imported_scene: None,
            structure_scene: None,
            selected_part: None,
            pointer: PointerController::new(),
            screenshot_path: None,
            exit_code: 0,
            last_tick: None,
            frame_stats: FrameStats::default(),
            text_kit: svf_render::overlay::TextKit::new(),
            bench: None,
            governor: svf_render::pace::Governor::new(1000.0 / std::env::var("SVF_TARGET_FPS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0).unwrap_or(60.0)),
            fixed_scale: std::env::var("SVF_RENDER_SCALE").ok().and_then(|v| v.parse().ok()),
            last_camera: None,
            started: std::time::Instant::now(),
            tolerance_applied: false,
        }
    }

    /// Rebuild the overlay (caption, key, labels) of a structure scene for a
    /// `size` target. The camera keeps the renderer's look-at with the target's aspect.
    fn refresh_overlay(&mut self, size: [u32; 2]) {
        let (Some(scene), Some(renderer)) = (self.structure_scene.as_ref(), self.renderer.as_mut()) else {
            return;
        };
        svf_player::frame::refresh_overlay(scene, renderer, &mut self.text_kit, size);
    }

    fn inspect_cursor_position(&mut self, log_details: bool) {
        if self.mode == ExplorerMode::Imported {
            self.inspect_imported_cursor_position(log_details);
            return;
        }
        if self.mode == ExplorerMode::Structure {
            self.inspect_structure_cursor_position(log_details);
            return;
        }

        if matches!(
            self.mode,
            ExplorerMode::Unstructured | ExplorerMode::UnstructuredScalar
        ) {
            if log_details {
                eprintln!(
                    "Unstructured surface inspection is not implemented in this increment"
                );
            }
            return;
        }

        let (Some(window), Some(renderer), Some(surface), Some([x, y])) = (
            self.window.as_ref(),
            self.renderer.as_ref(),
            self.surface.as_ref(),
            self.pointer.cursor(),
        ) else {
            if log_details {
                eprintln!("Surface inspection click received, but no cursor position is available");
            }
            return;
        };

        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            if log_details {
                eprintln!("Surface inspection unavailable: viewport has zero area");
            }
            return;
        }
        if log_details {
            eprintln!(
                "Surface inspection click: pixel=({x:.1}, {y:.1}), viewport={}x{}",
                size.width, size.height
            );
        }

        let ray = match renderer
            .camera()
            .ray_from_viewport(x, y, size.width, size.height)
        {
            Ok(ray) => ray,
            Err(error) => {
                window.set_title(&format!(
                    "{} | inspection ray error: {error}",
                    self.mode.window_title(self.amplitude)
                ));
                if log_details {
                    eprintln!("Surface inspection ray error: {error}");
                }
                return;
            }
        };

        match surface.inspect_ray(&ray) {
            Some(hit) => {
                let [domain_x, domain_y] = hit.domain_coordinates();
                let [grid_x, grid_y] = hit.grid_coordinates();
                let cell = hit.source_cell();
                window.set_title(&format!(
                    "{} | hover x={domain_x:.3}, y={domain_y:.3}, f={:.3}",
                    self.mode.window_title(self.amplitude),
                    hit.scalar_value(),
                ));
                if log_details {
                    eprintln!(
                        "Surface inspection HIT: world={:?}, domain=({domain_x:.6}, {domain_y:.6}), \
                         grid=({grid_x:.3}, {grid_y:.3}), scalar={:.6}, cell=({}, {}), \
                         triangle={}, barycentric={:?}",
                        hit.world_position().to_array(),
                        hit.scalar_value(),
                        cell.x(),
                        cell.y(),
                        hit.triangle_index(),
                        hit.barycentric(),
                    );
                }
            }
            None => {
                window.set_title(&format!(
                    "{} | hover: no surface",
                    self.mode.window_title(self.amplitude)
                ));
                if log_details {
                    eprintln!("Surface inspection MISS: ray did not intersect the sampled surface");
                }
            }
        }
    }

    /// Hover shows the part name in the title; a click also selects it and
    /// prints its path and description.
    fn inspect_structure_cursor_position(&mut self, click: bool) {
        let (Some(window), Some(renderer), Some(scene), Some([x, y])) = (
            self.window.as_ref(),
            self.renderer.as_ref(),
            self.structure_scene.as_ref(),
            self.pointer.cursor(),
        ) else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let state = scene.state_text();
        let ray = match renderer.camera().ray_from_viewport(x, y, size.width, size.height) {
            Ok(ray) => ray,
            Err(error) => {
                window.set_title(&structure_title(&format!("pick ray error: {error}"), &state));
                return;
            }
        };
        match scene.pick(&ray) {
            Some(part) => {
                window.set_title(&structure_title(&scene.part_title(part), &state));
                if click {
                    eprintln!("{}", scene.part_path(part));
                    eprintln!("  {}", scene.part_description(part));
                    for line in scene.relation_lines(part) {
                        eprintln!("  - {line}");
                    }
                    self.selected_part = Some(part);
                }
            }
            None => {
                window.set_title(&structure_title("no part under cursor", &state));
                if click {
                    eprintln!("No part under the cursor");
                    self.selected_part = None;
                }
            }
        }
    }

    /// Send the scene's current picture to the renderer: by the part path (the authored mesh stays on the GPU and
    /// only each part's map, colour and opacity are sent), or, with a section, as one posed and cut mesh.
    fn upload_structure(scene: &structure_view::StructureScene, renderer: &mut SceneRenderer) -> Result<(), svf_render::RenderError> {
        svf_player::frame::upload_structure(scene, renderer)
    }

    /// Send the scene's current picture (and optionally its camera) to the
    /// renderer and refresh the title. Returns false if the renderer refused.
    fn push_structure(&mut self, with_camera: bool) -> bool {
        let (Some(scene), Some(renderer)) = (self.structure_scene.as_ref(), self.renderer.as_mut()) else {
            return false;
        };
        if let Err(error) = Self::upload_structure(scene, renderer) {
            eprintln!("Cannot update the displayed structure: {error}");
            return false;
        }
        if with_camera {
            match scene.timeline_camera() {
                Ok(Some(camera)) => {
                    if let Err(error) = renderer.set_camera(camera) {
                        eprintln!("Cannot move the timeline camera: {error}");
                    }
                }
                Ok(None) => {}
                Err(error) => eprintln!("Timeline camera: {error}"),
            }
        }
        if let Some(window) = self.window.as_ref() {
            window.set_title(&structure_title("", &scene.state_text()));
            window.request_redraw();
        }
        true
    }

    /// Timeline keys: Space, Left/Right, `,`/`.`, Home, `T`.
    fn timeline_command(&mut self, command: TimelineCommand) {
        let Some(scene) = self.structure_scene.as_mut() else {
            return;
        };
        if !scene.has_timelines() {
            eprintln!("This structure has no timelines.");
            return;
        }
        let result: Result<Option<String>, String> = (|| match command {
            TimelineCommand::TogglePlay => {
                if scene.playing {
                    scene.playing = false;
                    return Ok(Some(self.frame_stats.report()));
                }
                if !scene.has_timeline_loaded() {
                    scene.next_timeline()?;
                }
                let duration = scene.duration().unwrap_or(0.0);
                if scene.time() >= duration {
                    scene.set_time(0.0)?;
                }
                scene.playing = true;
                self.last_tick = Some(std::time::Instant::now());
                self.frame_stats = FrameStats::default();
                Ok(None)
            }
            TimelineCommand::Scrub(seconds) => {
                if !scene.has_timeline_loaded() {
                    scene.next_timeline()?;
                }
                scene.set_time(scene.time() + seconds)?;
                Ok(None)
            }
            TimelineCommand::Beat(forward) => {
                if !scene.has_timeline_loaded() {
                    scene.next_timeline()?;
                }
                let target = scene.beat_time(forward).ok_or("no timeline is loaded")?;
                scene.set_time(target)?;
                Ok(None)
            }
            TimelineCommand::Rewind => {
                if !scene.has_timeline_loaded() {
                    scene.next_timeline()?;
                }
                scene.set_time(0.0)?;
                Ok(None)
            }
            TimelineCommand::NextTimeline => {
                scene.playing = false;
                scene.next_timeline().map(Some)
            }
        })();
        match result {
            Ok(message) => {
                if let Some(message) = message {
                    eprintln!("{message}");
                }
                self.push_structure(true);
            }
            Err(error) => eprintln!("{error}"),
        }
    }

    /// Advance the clock one frame while playing; stops at the end of the timeline.
    fn advance_clock(&mut self) {
        let Some(scene) = self.structure_scene.as_mut() else {
            return;
        };
        if !scene.playing {
            return;
        }
        let now = std::time::Instant::now();
        let elapsed = self.last_tick.replace(now).map_or(0.0, |last| (now - last).as_secs_f64());
        let target = scene.time() + elapsed;
        let started = std::time::Instant::now();
        let end = scene.duration().unwrap_or(0.0);
        // A repeating timeline (a heartbeat) plays round and round; any other stops at its end.
        let repeats = scene.repeats();
        let shown = if repeats { scene.set_cycle_time(target) } else { scene.set_time(target) };
        if let Err(error) = shown {
            eprintln!("{error}");
            scene.playing = false;
        } else if target >= end && !repeats {
            scene.playing = false;
        }
        let posed = started.elapsed();
        let finished = !scene.playing;
        let uploaded = std::time::Instant::now();
        self.push_structure(true);
        self.frame_stats.add(posed, uploaded.elapsed());
        if finished {
            eprintln!("{}", self.frame_stats.report());
        }
    }

    /// Run one structure command (`I`, `A`, `S`, `[`, `]`, `F`, `P`, `R`),
    /// then push the new mesh to the renderer and refresh the title.
    fn structure_command(&mut self, command: StructureCommand) {
        let Some(scene) = self.structure_scene.as_mut() else {
            return;
        };
        if scene.playing {
            eprintln!("Pause (Space) before changing the view; cuts are disabled while playing.");
            return;
        }
        let result = match command {
            StructureCommand::Isolate => match self.selected_part {
                Some(part) => scene.isolate(part),
                None => Err("click a part first, then press I".to_owned()),
            },
            StructureCommand::ShowAll => scene.show_all(),
            StructureCommand::CycleSection => scene.cycle_section(),
            StructureCommand::MoveSection(steps) => scene.move_section(steps),
            StructureCommand::FlipSection => scene.flip_section(),
            StructureCommand::Peel => scene.peel(),
            StructureCommand::Restore => scene.restore(),
            StructureCommand::NextView => scene.next_view(),
        };
        let message = match result {
            Ok(message) => message,
            Err(error) => {
                eprintln!("{error}");
                return;
            }
        };
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        if let Err(error) = Self::upload_structure(scene, renderer) {
            eprintln!("Cannot update the displayed structure: {error}");
            return;
        }
        if matches!(command, StructureCommand::NextView) {
            if let Err(error) = renderer.set_camera(scene.camera) {
                eprintln!("Cannot move the camera to the view: {error}");
                return;
            }
        }
        eprintln!("{message}");
        if let Some(window) = self.window.as_ref() {
            window.set_title(&structure_title("", &scene.state_text()));
            window.request_redraw();
        }
    }

    fn inspect_imported_cursor_position(&self, log_details: bool) {
        let (Some(window), Some(renderer), Some(scene), Some([x, y])) = (
            self.window.as_ref(),
            self.renderer.as_ref(),
            self.imported_scene.as_ref(),
            self.pointer.cursor(),
        ) else {
            if log_details {
                eprintln!("Imported-surface inspection unavailable: cursor, window, renderer, or dataset is missing");
            }
            return;
        };

        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            if log_details {
                eprintln!("Imported-surface inspection unavailable: viewport has zero area");
            }
            return;
        }
        let ray = match renderer.camera().ray_from_viewport(x, y, size.width, size.height) {
            Ok(ray) => ray,
            Err(error) => {
                window.set_title(&format!("{} | inspection ray error", self.mode.window_title(self.amplitude)));
                if log_details {
                    eprintln!("Imported-surface inspection ray error: {error}");
                }
                return;
            }
        };

        let result = if let Some(isosurface) = scene.isosurface.as_ref() {
            inspect_isosurface(&scene.dataset, isosurface, &ray)
        } else {
            inspect_boundary_surface(&scene.dataset, &scene.surface, &ray)
        };

        match result {
            Err(error) => {
                window.set_title(&format!("{} | inspection error", self.mode.window_title(self.amplitude)));
                if log_details {
                    eprintln!("Imported-surface inspection error: {error}");
                }
            }
            Ok(None) => {
                window.set_title(&format!("{} | hover: no surface", self.mode.window_title(self.amplitude)));
                if log_details {
                    eprintln!("Imported-surface inspection MISS: ray did not intersect the visible scientific surface");
                }
            }
            Ok(Some(hit)) => {
                let (kind, cell_id) = match hit.entity() {
                    InspectedEntity3::BoundaryFace { source_cell_id, .. } => ("boundary", source_cell_id),
                    InspectedEntity3::IsosurfaceTriangle { source_cell_id } => ("isosurface", source_cell_id),
                };
                let first_value = hit.scalar_values().first()
                    .map(|value| format!(" | {}={:?}", value.name(), value.value()))
                    .unwrap_or_default();
                window.set_title(&format!(
                    "{} | {kind} cell {cell_id} at ({:.3}, {:.3}, {:.3}){}",
                    self.mode.window_title(self.amplitude),
                    hit.world_position().to_array()[0],
                    hit.world_position().to_array()[1],
                    hit.world_position().to_array()[2],
                    first_value,
                ));
                if log_details {
                    eprintln!(
                        "Imported scientific surface HIT: representation={kind}, entity={:?}, \
                         triangle={}, distance={:.9}, world={:?}, barycentric={:?}",
                        hit.entity(),
                        hit.triangle_index(),
                        hit.distance(),
                        hit.world_position().to_array(),
                        hit.barycentric(),
                    );
                    for value in hit.scalar_values() {
                        eprintln!(
                            "  scalar '{}' association={:?} units={:?} value={:?}",
                            value.name(), value.association(), value.units(), value.value()
                        );
                    }
                }
            }
        }
    }

    /// Apply the outcome of a pointer gesture: a new camera goes to the renderer and the window redraws.
    fn apply_pointer(&mut self, outcome: PointerOutcome) {
        match outcome {
            PointerOutcome::Camera(camera) => {
                let Some(renderer) = self.renderer.as_mut() else { return };
                if let Err(error) = renderer.set_camera(camera) {
                    eprintln!("Camera navigation failed: {error}");
                    return;
                }
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            PointerOutcome::Hover(_) => self.inspect_cursor_position(false),
            PointerOutcome::Click(_) => self.inspect_cursor_position(true),
            PointerOutcome::None => {}
        }
    }

    /// Orbit the camera by a pixel delta (the orbit benchmark).
    fn orbit_by(&mut self, delta_x: f64, delta_y: f64) -> Result<(), Box<dyn std::error::Error>> {
        let Some(renderer) = self.renderer.as_mut() else { return Ok(()) };
        let updated = camera_navigation::orbit(renderer.camera(), delta_x, delta_y, CameraNavigationConfig::default())?;
        renderer.set_camera(updated)?;
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
        Ok(())
    }

    fn adjust_amplitude(&mut self, delta: f64) -> Result<(), Box<dyn std::error::Error>> {
        if self.mode != ExplorerMode::Parametric {
            return Ok(());
        }

        let amplitude = (self.amplitude + delta).clamp(MIN_AMPLITUDE, MAX_AMPLITUDE);
        if (amplitude - self.amplitude).abs() <= f64::EPSILON {
            return Ok(());
        }

        // Re-evaluate the mathematical model and regenerate its CPU-side mesh.
        // The renderer keeps its pipelines, camera, grid, axes, and depth target.
        let surface = demo_surface(amplitude)?;
        let Some(renderer) = self.renderer.as_mut() else {
            return Ok(());
        };
        renderer.update_mesh(surface.mesh())?;
        self.surface = Some(surface);

        self.amplitude = amplitude;
        if let Some(window) = self.window.as_ref() {
            window.set_title(&self.mode.window_title(amplitude));
            window.request_redraw();
        }
        Ok(())
    }
}

impl ApplicationHandler for Explorer {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let attributes = Window::default_attributes()
            .with_title(self.mode.window_title(self.amplitude))
            .with_inner_size(PhysicalSize::new(1280, 800));

        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                eprintln!("Failed to create SVF Explorer window: {error}");
                event_loop.exit();
                return;
            }
        };

        let renderer_result: Result<SceneRenderer, Box<dyn std::error::Error>> = (|| {
            match self.mode {
                ExplorerMode::Parametric => {
                    let surface = demo_surface(self.amplitude)?;
                    let renderer =
                        pollster::block_on(SceneRenderer::new(window.clone(), surface.mesh()))?;
                    self.surface = Some(surface);
                    Ok(renderer)
                }
                ExplorerMode::Unstructured => {
                    let (surface, mesh) = demo_unstructured_surface()?;
                    let renderer =
                        pollster::block_on(SceneRenderer::new(window.clone(), &mesh))?;
                    self._triangulated_surface = Some(surface);
                    Ok(renderer)
                }
                ExplorerMode::StructuredScalar => {
                    let (dataset, surface, provenance, mapped) =
                        demo_structured_scalar_surface()?;
                    let renderer = pollster::block_on(
                        SceneRenderer::new_with_mapped_surface(window.clone(), &mapped),
                    )?;
                    self.surface = Some(surface);
                    self._scalar_dataset = Some(dataset);
                    self._surface_provenance = Some(provenance);
                    self._mapped_surface = Some(mapped);
                    Ok(renderer)
                }
                ExplorerMode::UnstructuredScalar => {
                    let (dataset, surface, provenance, mapped) =
                        demo_unstructured_scalar_surface()?;
                    let renderer = pollster::block_on(
                        SceneRenderer::new_with_mapped_surface(window.clone(), &mapped),
                    )?;
                    self._triangulated_surface = Some(surface);
                    self._scalar_dataset = Some(dataset);
                    self._surface_provenance = Some(provenance);
                    self._mapped_surface = Some(mapped);
                    Ok(renderer)
                }
                ExplorerMode::Vectors => {
                    let surface = demo_surface(self.amplitude)?;
                    let (dataset, glyphs) = demo_vector_glyphs()?;
                    let renderer = pollster::block_on(SceneRenderer::new_with_vector_glyphs(
                        window.clone(),
                        surface.mesh(),
                        &glyphs,
                    ))?;
                    self.surface = Some(surface);
                    self._vector_dataset = Some(dataset);
                    self._vector_glyphs = Some(glyphs);
                    Ok(renderer)
                }
                ExplorerMode::CellVectors => {
                    let (dataset, surface, glyphs) = demo_cell_vector_glyphs()?;
                    let renderer = pollster::block_on(SceneRenderer::new_with_vector_glyphs(
                        window.clone(),
                        surface.mesh(),
                        &glyphs,
                    ))?;
                    self.surface = Some(surface);
                    self._vector_dataset = Some(dataset);
                    self._vector_glyphs = Some(glyphs);
                    Ok(renderer)
                }
                ExplorerMode::Isosurface => {
                    let (dataset, isosurface) = demo_tetrahedral_isosurface()?;
                    let renderer = pollster::block_on(SceneRenderer::new(
                        window.clone(),
                        isosurface.mesh(),
                    ))?;
                    self._isosurface_dataset = Some(dataset);
                    self._isosurface = Some(isosurface);
                    Ok(renderer)
                }
                ExplorerMode::ColoredIsosurface => {
                    let (dataset, isosurface, mapped) = demo_colored_tetrahedral_isosurface()?;
                    let renderer = pollster::block_on(SceneRenderer::new_with_mapped_isosurface(
                        window.clone(),
                        &mapped,
                    ))?;
                    self._isosurface_dataset = Some(dataset);
                    self._isosurface = Some(isosurface);
                    self._mapped_isosurface = Some(mapped);
                    Ok(renderer)
                }
                ExplorerMode::Vsepr => {
                    let demo = vsepr_demo::VseprDemo::build()?;
                    eprintln!("SVF VSEPR schematic sample");
                    eprintln!("  Left: methane (CH4), 4 bonding-pair domains, tetrahedral molecular shape");
                    eprintln!("  Right: water (H2O), 2 bonding-pair + 2 lone-pair domains, bent molecular shape");
                    eprintln!("  Marker legend: octahedral = bonding pair; tetrahedral = lone pair");
                    eprintln!("  Domain markers show electron-domain arrangement only; no molecular bonds or H-O-H angle are depicted.");
                    let renderer = pollster::block_on(
                        SceneRenderer::new(window.clone(), &demo.mesh),
                    )?;
                    Ok(renderer)
                }
                ExplorerMode::Structure => {
                    let scene = self.structure_scene.as_ref()
                        .ok_or("structure was not prepared before window creation")?;
                    let mut renderer = pollster::block_on(SceneRenderer::new_with_coloured_mesh_rgba(
                        window.clone(), scene.mesh(), scene.rgba(),
                    ))?;
                    renderer.set_camera(scene.camera)?;
                    // From here on the structure is drawn by the part path (unless a section cuts it).
                    Self::upload_structure(scene, &mut renderer)?;
                    Ok(renderer)
                }
                ExplorerMode::Imported => {
                    let scene = self.imported_scene.as_ref()
                        .ok_or("imported VTK scene was not prepared before window creation")?;
                    let mut renderer = if let Some(axial) = scene.axial_glyphs.as_ref() {
                        pollster::block_on(SceneRenderer::new_with_axial_glyphs(
                            window.clone(), &scene.mesh, scene.mapped_surface.as_ref(), axial,
                        ))?
                    } else if let Some(glyphs) = scene.vector_glyphs.as_ref() {
                        if let Some(mapped) = scene.mapped_surface.as_ref() {
                            pollster::block_on(SceneRenderer::new_with_mapped_surface_and_vectors(window.clone(), mapped, glyphs))?
                        } else {
                            pollster::block_on(SceneRenderer::new_with_vector_glyphs(window.clone(), &scene.mesh, glyphs))?
                        }
                    } else if let Some(mapped) = scene.mapped_isosurface.as_ref() {
                        pollster::block_on(SceneRenderer::new_with_mapped_isosurface_and_edges(window.clone(), mapped))?
                    } else if let Some(mapped) = scene.mapped_surface.as_ref() {
                        pollster::block_on(SceneRenderer::new_with_mapped_surface(window.clone(), mapped))?
                    } else {
                        pollster::block_on(SceneRenderer::new(window.clone(), &scene.mesh))?
                    };
                    renderer.set_camera(scene.camera)?;
                    Ok(renderer)
                }
            }
        })();

        match renderer_result {
            Ok(renderer) => {
                self.pointer.fit_limits_to(renderer.camera());
                self.renderer = Some(renderer);
                self.window = Some(window.clone());
                if let Some(path) = self.screenshot_path.clone() {
                    self.refresh_overlay([screenshot::CAPTURE_WIDTH, screenshot::CAPTURE_HEIGHT]);
                    let renderer = self.renderer.as_mut().expect("renderer was just stored");
                    match screenshot::capture_to_png(renderer, &path) {
                        Ok((width, height)) => {
                            eprintln!("wrote {} ({width}x{height})", path.display());
                        }
                        Err(error) => {
                            eprintln!("{error}");
                            self.exit_code = 1;
                        }
                    }
                    event_loop.exit();
                    return;
                }
                window.request_redraw();
            }
            Err(error) => {
                eprintln!("Failed to initialize SVF graphics: {error}");
                event_loop.exit();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let playing = self.structure_scene.as_ref().is_some_and(|scene| scene.playing);
        // Not playing, but the last frame was drawn below full size: wake once the picture has stood still long
        // enough and draw the full-size frame.
        let settle_at = if playing || self.fixed_scale.is_some() {
            None
        } else {
            self.governor.settle_deadline().map(|ms| self.started + std::time::Duration::from_secs_f64(ms / 1000.0))
        };
        event_loop.set_control_flow(match settle_at {
            _ if playing => ControlFlow::Poll,
            Some(at) if std::time::Instant::now() < at => ControlFlow::WaitUntil(at),
            _ => ControlFlow::Wait,
        });
        if settle_at.is_some_and(|at| std::time::Instant::now() >= at) {
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
        }
        if playing {
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if !self
            .window
            .as_ref()
            .is_some_and(|window| window.id() == window_id)
        {
            return;
        }

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),

            WindowEvent::Resized(size) => {
                if let Some(renderer) = self.renderer.as_mut() {
                    if let Err(error) = renderer.resize(size) {
                        eprintln!("Renderer resize failed: {error}");
                        event_loop.exit();
                        return;
                    }
                }
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                let (Some(renderer), Some(window)) = (self.renderer.as_ref(), self.window.as_ref()) else {
                    return;
                };
                let camera = *renderer.camera();
                let height = window.inner_size().height;
                match self.pointer.move_to([position.x, position.y], &camera, height) {
                    Ok(outcome) => self.apply_pointer(outcome),
                    Err(error) => eprintln!("Camera navigation failed: {error}"),
                }
            }

            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => PointerButton::Other,
                };
                match state {
                    ElementState::Pressed => self.pointer.press(button),
                    ElementState::Released => {
                        let outcome = self.pointer.release(button);
                        self.apply_pointer(outcome);
                    }
                }
            }

            WindowEvent::MouseWheel { delta, .. } => {
                // Normalize both winit wheel units to notches. A typical
                // line event is one notch; pixel events use 100 px per notch.
                let scroll = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(position) => position.y / 100.0,
                };
                let Some(renderer) = self.renderer.as_ref() else { return };
                match self.pointer.wheel(scroll, renderer.camera()) {
                    Ok(outcome) => self.apply_pointer(outcome),
                    Err(error) => eprintln!("Camera zoom failed: {error}"),
                }
            }

            WindowEvent::Touch(touch) => {
                let at = [touch.location.x, touch.location.y];
                match touch.phase {
                    TouchPhase::Started => self.pointer.touch_start(touch.id, at),
                    TouchPhase::Moved => {
                        let (Some(renderer), Some(window)) = (self.renderer.as_ref(), self.window.as_ref()) else {
                            return;
                        };
                        let camera = *renderer.camera();
                        let height = window.inner_size().height;
                        match self.pointer.touch_move(touch.id, at, &camera, height) {
                            Ok(outcome) => self.apply_pointer(outcome),
                            Err(error) => eprintln!("Camera navigation failed: {error}"),
                        }
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        let outcome = self.pointer.touch_end(touch.id, touch.phase == TouchPhase::Cancelled);
                        self.apply_pointer(outcome);
                    }
                }
            }

            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    match event.physical_key {
                        PhysicalKey::Code(KeyCode::ArrowUp) | PhysicalKey::Code(KeyCode::NumpadAdd) => {
                            if let Err(error) = self.adjust_amplitude(AMPLITUDE_STEP) {
                                eprintln!("Amplitude update failed: {error}");
                            }
                        }
                        PhysicalKey::Code(KeyCode::ArrowDown) | PhysicalKey::Code(KeyCode::NumpadSubtract) => {
                            if let Err(error) = self.adjust_amplitude(-AMPLITUDE_STEP) {
                                eprintln!("Amplitude update failed: {error}");
                            }
                        }
                        PhysicalKey::Code(KeyCode::KeyI) => self.structure_command(StructureCommand::Isolate),
                        PhysicalKey::Code(KeyCode::KeyA) => self.structure_command(StructureCommand::ShowAll),
                        PhysicalKey::Code(KeyCode::KeyS) => self.structure_command(StructureCommand::CycleSection),
                        PhysicalKey::Code(KeyCode::BracketLeft) => {
                            self.structure_command(StructureCommand::MoveSection(-1.0));
                        }
                        PhysicalKey::Code(KeyCode::BracketRight) => {
                            self.structure_command(StructureCommand::MoveSection(1.0));
                        }
                        PhysicalKey::Code(KeyCode::KeyF) => self.structure_command(StructureCommand::FlipSection),
                        PhysicalKey::Code(KeyCode::KeyP) => self.structure_command(StructureCommand::Peel),
                        PhysicalKey::Code(KeyCode::KeyR) => self.structure_command(StructureCommand::Restore),
                        PhysicalKey::Code(KeyCode::KeyV) => self.structure_command(StructureCommand::NextView),
                        PhysicalKey::Code(KeyCode::Space) => self.timeline_command(TimelineCommand::TogglePlay),
                        PhysicalKey::Code(KeyCode::ArrowLeft) => {
                            self.timeline_command(TimelineCommand::Scrub(-SCRUB_STEP_S));
                        }
                        PhysicalKey::Code(KeyCode::ArrowRight) => {
                            self.timeline_command(TimelineCommand::Scrub(SCRUB_STEP_S));
                        }
                        PhysicalKey::Code(KeyCode::Comma) => self.timeline_command(TimelineCommand::Beat(false)),
                        PhysicalKey::Code(KeyCode::Period) => self.timeline_command(TimelineCommand::Beat(true)),
                        PhysicalKey::Code(KeyCode::Home) => self.timeline_command(TimelineCommand::Rewind),
                        PhysicalKey::Code(KeyCode::KeyT) => self.timeline_command(TimelineCommand::NextTimeline),
                        PhysicalKey::Code(KeyCode::KeyL) => {
                            if let Some(renderer) = self.renderer.as_mut() {
                                renderer.set_shaded(!renderer.shaded());
                                if let Some(window) = self.window.as_ref() {
                                    window.request_redraw();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            WindowEvent::RedrawRequested => {
                if let Some(bench) = self.bench.as_mut() {
                    if bench.started.is_none() {
                        bench.started = Some(std::time::Instant::now());
                        if !bench.orbit {
                            self.timeline_command(TimelineCommand::TogglePlay);
                        }
                    } else if bench.orbit {
                        if let Err(error) = self.orbit_by(4.0, 0.0) {
                            eprintln!("Camera navigation failed: {error}");
                        }
                    }
                }
                let t0 = std::time::Instant::now();
                self.advance_clock();
                let t1 = std::time::Instant::now();
                if let Some(size) = self.renderer.as_ref().map(SceneRenderer::surface_size) {
                    self.refresh_overlay(size);
                }
                let t2 = std::time::Instant::now();
                let playing = self.structure_scene.as_ref().is_some_and(|scene| scene.playing);
                let mut scale_used = 1.0;
                if let Some(renderer) = self.renderer.as_mut() {
                    // How much to draw: less while the picture moves on a computer too slow for all of it, all of it
                    // once it stops.
                    if !std::mem::replace(&mut self.tolerance_applied, true) {
                        if let Some(fraction) = std::env::var("SVF_SORT_TOLERANCE").ok().and_then(|v| v.parse().ok()) {
                            renderer.set_sort_tolerance(fraction);
                        }
                    }
                    let camera = *renderer.camera();
                    let moved = self.last_camera.replace(camera).is_some_and(|last| last != camera);
                    let scale = self.fixed_scale.unwrap_or_else(|| self.governor.frame(self.started.elapsed().as_secs_f64() * 1000.0, moved || playing));
                    renderer.set_render_scale(scale);
                    renderer.set_sort_allowed(self.fixed_scale.is_some() || self.governor.sort_allowed());
                    renderer.set_sort_exact(self.fixed_scale.is_none() && self.governor.picture_settled());
                    scale_used = renderer.render_scale();
                    if let Err(error) = renderer.render() {
                        eprintln!("Render failed: {error}");
                        event_loop.exit();
                    }
                }
                let t3 = std::time::Instant::now();
                if std::env::var_os("SVF_PROFILE").is_some() {
                    eprintln!("frame: clock {:.1} ms, overlay {:.1} ms, render {:.1} ms", (t1 - t0).as_secs_f64() * 1e3, (t2 - t1).as_secs_f64() * 1e3, (t3 - t2).as_secs_f64() * 1e3);
                }
                if let Some(bench) = self.bench.as_mut() {
                    let interval = bench.last.map_or(0.0, |last| (t3 - last).as_secs_f64() * 1e3);
                    if bench.last.is_some() {
                        bench.frames.push([(t1 - t0).as_secs_f64() * 1e3, (t2 - t1).as_secs_f64() * 1e3, (t3 - t2).as_secs_f64() * 1e3, interval]);
                        bench.scales.push(scale_used);
                    }
                    bench.last = Some(t3);
                    let done = bench.started.is_some_and(|s| (t3 - s).as_secs_f64() >= bench.seconds);
                    if done {
                        eprintln!("{}", bench.summary());
                        event_loop.exit();
                    } else if let Some(window) = self.window.as_ref() {
                        window.request_redraw();
                    }
                }
            }

            _ => {}
        }
    }
}



fn main() {
    let arguments = std::env::args().collect::<Vec<_>>();
    let structure_config = match structure_view::parse_structure_args(&arguments) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("Invalid Explorer arguments: {error}");
            eprintln!("Usage: svf-explorer --structure <file.ron> [--view <id>] [--section <x|y|z>=<offset>] [--section-flip] [--peel <layers>] [--timeline <id>] [--at <seconds>] [--camera-yaw <deg>] [--camera-pitch <deg>] [--camera-zoom <factor>] [--screenshot <out.png>]");
            eprintln!("  Click picks a part, I isolates it, A shows all parts (and restores peeled layers).");
            eprintln!("  S cycles the section (off, across the axis, along the axis), [ and ] move the plane, F flips the kept side.");
            eprintln!("  P peels the outermost layer, R restores the last one, V cycles the named views, L toggles the light.");
            eprintln!("  Timelines: Space plays and pauses, Left/Right scrub, , and . jump a beat, Home rewinds, T loads the next timeline. --at <s> shows that moment (with --screenshot, writes it).");
            eprintln!("  --view <id> starts in a named view; --camera-*, --section and --peel override that view's own values.");
            std::process::exit(2);
        }
    };
    let structure_scene = match structure_config.as_ref() {
        Some(config) => {
            if let Some(path) = config.screenshot.as_ref() {
                if let Err(error) = screenshot::check_output_path(path) {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
            match structure_view::StructureScene::load(config) {
                Ok(scene) => {
                    eprintln!("{}", scene.summary());
                    eprintln!("Keys: click = pick a part, I = isolate it, A = show all and restore layers, S = section (across, along, off), [ ] = move the plane, F = flip the kept side, P = peel a layer, R = restore a layer, V = next named view, L = light on/off. Timelines: Space = play/pause, Left/Right = scrub, , . = previous/next beat, Home = rewind, T = next timeline.");
                    Some(scene)
                }
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        }
        None => None,
    };

    let vtk_config = match if structure_scene.is_some() {
        Ok(None)
    } else {
        vtk_loading::parse_vtk_args(&arguments)
    } {
        Ok(config) => config,
        Err(error) => {
            eprintln!("Invalid Explorer arguments: {error}");
            eprintln!("Usage: svf-explorer [demo flags] | --vtk <path> [--vtk-scalar <field-name> [--vtk-scalar-exclude <value>]...] [--vtk-vectors <field-name>] | --vtk <path> --vtk-isosurface <field-name> --vtk-isovalue <value> [--vtk-isosurface-color <point-scalar-field>]");
            eprintln!("  Boundary axial glyphs (with --vtk, optionally with --vtk-scalar): --vtk-cell-axial <vector-field> --vtk-cell-tags <field>=<v1,v2,...> [--vtk-axial-bin <mm>] [--vtk-axial-length <mm>]");
            eprintln!("  Fixed view and capture (with --vtk): [--camera-yaw <deg>] [--camera-pitch <deg>] [--camera-zoom <factor>] [--screenshot <out.png>]");
            eprintln!("    The camera orbits the fitted target. Yaw is about world +Y; positive yaw turns the view like dragging right (yaw 90 from +Z ends on -X).");
            eprintln!("    Positive pitch raises the camera above the XZ plane. Zoom divides the camera distance (2 = twice as close); 0.01 to 100 allowed.");
            eprintln!("    --screenshot renders one 1600x1200 frame to the PNG and exits.");
            std::process::exit(2);
        }
    };

    let screenshot_path = vtk_config
        .as_ref()
        .and_then(|config| config.screenshot.clone())
        .or_else(|| structure_config.as_ref().and_then(|config| config.screenshot.clone()));
    if let Some(path) = screenshot_path.as_ref() {
        if let Err(error) = screenshot::check_output_path(path) {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }

    // Import and prepare the complete scientific scene before creating a
    // window, so path/parser/geometry/mapping/camera failures are startup errors.
    let (mode, imported_scene) = if let Some(config) = vtk_config {
        let scene = match vtk_loading::load_vtk_scene(&config) {
            Ok(scene) => scene,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        };
        eprintln!("{}", scene.summary());
        (ExplorerMode::Imported, Some(scene))
    } else if structure_scene.is_some() {
        (ExplorerMode::Structure, None)
    } else {
        (mode_from_args(arguments), None)
    };

    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            eprintln!("Failed to create event loop: {error}");
            return;
        }
    };

    // Wait when idle; the window requests redraws only when needed.
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = Explorer::new(mode);
    app.imported_scene = imported_scene;
    app.structure_scene = structure_scene;
    app.screenshot_path = screenshot_path;
    app.bench = Bench::from_env();
    if let Err(error) = event_loop.run_app(&mut app) {
        eprintln!("SVF Explorer terminated with an event-loop error: {error}");
    }
    if app.exit_code != 0 {
        std::process::exit(app.exit_code);
    }
}

/// Window title for the structure view. What changes (the part under the
/// cursor, the section and peel state) comes first because a long title is cut
/// off at the end; the fixed name is last. The keys are printed at startup.
fn structure_title(hover: &str, state: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !hover.is_empty() {
        parts.push(hover);
    }
    if !state.is_empty() {
        parts.push(state);
    }
    parts.push("SVF structure");
    parts.join(" | ")
}

fn mode_from_args(args: impl IntoIterator<Item = String>) -> ExplorerMode {
    let arguments = args.into_iter().collect::<Vec<_>>();
    if arguments.iter().any(|argument| argument == "--vsepr") {
        ExplorerMode::Vsepr
    } else if arguments.iter().any(|argument| argument == "--cell-vectors") {
        ExplorerMode::CellVectors
    } else if arguments.iter().any(|argument| argument == "--vectors") {
        ExplorerMode::Vectors
    } else if arguments.iter().any(|argument| argument == "--colored-isosurface") {
        ExplorerMode::ColoredIsosurface
    } else if arguments.iter().any(|argument| argument == "--isosurface") {
        ExplorerMode::Isosurface
    } else if arguments.iter().any(|argument| argument == "--unstructured-scalar") {
        ExplorerMode::UnstructuredScalar
    } else if arguments.iter().any(|argument| argument == "--scalar") {
        ExplorerMode::StructuredScalar
    } else if arguments.iter().any(|argument| argument == "--unstructured") {
        ExplorerMode::Unstructured
    } else {
        ExplorerMode::Parametric
    }
}

fn window_title(amplitude: f64) -> String {
    format!("Scientific Visualization Framework — A={amplitude:.2} (↑/↓)")
}

/// Samples f(x, y) = A * sin(x) * cos(y) over a square XZ domain.
/// The first domain coordinate maps to world X, the second to world Z,
/// and the scalar function output maps to world Y.
fn demo_surface(
    amplitude: f64,
) -> Result<SampledSurface3, Box<dyn std::error::Error>> {
    let domain = Domain2D::new(Domain1D::new(-5.0, 5.0)?, Domain1D::new(-5.0, 5.0)?);
    let samples = sample_scalar_2d(domain, SamplingSpec2D::new(41, 41)?, |x, y| {
        amplitude * x.sin() * y.cos()
    })?;
    Ok(StructuredGrid2D::from_samples(samples).to_surface_mesh()?)
}

/// Builds a small point-associated vector field over deterministic world-space anchors.
fn demo_vector_glyphs() -> Result<(Dataset, VectorGlyphSet3), Box<dyn std::error::Error>> {
    let mut points = Vec::new();
    let mut values = Vec::new();
    for z_index in 0..7 {
        for x_index in 0..7 {
            let x = -4.0 + (x_index as f64 * 8.0 / 6.0);
            let z = -4.0 + (z_index as f64 * 8.0 / 6.0);
            let y = x.sin() * z.cos();
            points.push(WorldPoint3::new(x, y, z));
            values.push(VectorValue3::from_f64(-0.25 * z, 0.4, 0.25 * x));
        }
    }

    let mut dataset = Dataset::new(PointSet3::new(points)?);
    dataset.add_vector_field3(VectorField3::new(
        FieldMetadata::new("velocity", Some("world units / time".to_owned()))?,
        FieldAssociation::Point,
        VectorBasis3::World,
        values,
    )?)?;
    let sources = resolve_vector_sources(&dataset, "velocity")?;
    let analyses = analyze_vector_sources(&sources)?;
    let glyphs = build_vector_glyphs(
        &analyses,
        VectorScalePolicy3::UniformLength { length: 0.8 },
    )?;
    Ok((dataset, glyphs))
}

/// Builds a sparse cell-associated vector field on the same structured grid
/// used to generate its visible graph surface.
fn demo_cell_vector_glyphs(
) -> Result<(Dataset, SampledSurface3, VectorGlyphSet3), Box<dyn std::error::Error>> {
    let domain = Domain2D::new(Domain1D::new(-4.0, 4.0)?, Domain1D::new(-4.0, 4.0)?);
    let samples = sample_scalar_2d(domain, SamplingSpec2D::new(9, 9)?, |x, z| {
        x.sin() * z.cos()
    })?;
    let grid = StructuredGrid2D::from_samples(samples);
    let surface = grid.to_surface_mesh()?;

    let cell_count = (grid.x_sample_count() - 1) * (grid.y_sample_count() - 1);
    let mut values = Vec::with_capacity(cell_count);
    for z_index in 0..(grid.y_sample_count() - 1) {
        for x_index in 0..(grid.x_sample_count() - 1) {
            let x0 = grid.sample(x_index, z_index).expect("cell corner exists").x();
            let x1 = grid.sample(x_index + 1, z_index).expect("cell corner exists").x();
            let z0 = grid.sample(x_index, z_index).expect("cell corner exists").y();
            let z1 = grid.sample(x_index, z_index + 1).expect("cell corner exists").y();
            let center_x = (x0 + x1) * 0.5;
            let center_z = (z0 + z1) * 0.5;
            values.push(VectorValue3::from_f64(
                -0.3 * center_z,
                0.75,
                0.3 * center_x,
            ));
        }
    }

    let mut dataset = Dataset::new(grid);
    dataset.add_vector_field3(VectorField3::new(
        FieldMetadata::new("cell velocity", Some("world units / time".to_owned()))?,
        FieldAssociation::Cell,
        VectorBasis3::World,
        values,
    )?)?;
    let sources = resolve_vector_sources(&dataset, "cell velocity")?;
    let analyses = analyze_vector_sources(&sources)?;
    let glyphs = build_vector_glyphs(
        &analyses,
        VectorScalePolicy3::UniformLength { length: 1.0 },
    )?;
    Ok((dataset, surface, glyphs))
}

fn demo_structured_scalar_surface(
) -> Result<(Dataset, SampledSurface3, SurfaceProvenance3, MappedSurface3), Box<dyn std::error::Error>> {
    let domain = Domain2D::new(Domain1D::new(-5.0, 5.0)?, Domain1D::new(-5.0, 5.0)?);
    let samples = sample_scalar_2d(domain, SamplingSpec2D::new(41, 41)?, |x, y| {
        x.sin() * y.cos()
    })?;
    let values = samples
        .as_slice()
        .iter()
        .map(|sample| sample.value())
        .collect();
    let grid = StructuredGrid2D::from_samples(samples);
    let surface = grid.to_surface_mesh()?;

    let mut dataset = Dataset::new(grid.clone());
    dataset.add_scalar_field(ScalarField::new(
        FieldMetadata::new("height", Some("world units".to_owned()))?,
        FieldAssociation::Point,
        values,
    )?)?;
    let provenance = SurfaceProvenance3::from_structured(&surface, &grid)?;
    let mapped = map_scalar_field(
        &provenance,
        dataset.scalar_field("height").expect("field was just attached"),
        dataset.point_count(),
        dataset.cell_count(),
        ScalarRangeMode::Automatic,
        &ColorMap::viridis(),
        invalid_color()?,
    )?;

    Ok((dataset, surface, provenance, mapped))
}

fn demo_unstructured_grid() -> Result<UnstructuredGrid3, Box<dyn std::error::Error>> {
    let points = vec![
        // Hexahedron centered at the origin.
        WorldPoint3::new(-2.0, -1.0, -2.0),
        WorldPoint3::new(2.0, -1.0, -2.0),
        WorldPoint3::new(2.0, 1.0, -2.0),
        WorldPoint3::new(-2.0, 1.0, -2.0),
        WorldPoint3::new(-2.0, -1.0, 2.0),
        WorldPoint3::new(2.0, -1.0, 2.0),
        WorldPoint3::new(2.0, 1.0, 2.0),
        WorldPoint3::new(-2.0, 1.0, 2.0),
        // A disconnected tetrahedron to the right of the hexahedron.
        WorldPoint3::new(4.0, -1.0, -1.0),
        WorldPoint3::new(6.0, -1.0, -1.0),
        WorldPoint3::new(5.0, 1.0, -1.0),
        WorldPoint3::new(5.0, 0.0, 1.0),
    ];

    Ok(UnstructuredGrid3::new(
        points,
        vec![CellType3::Hexahedron8, CellType3::Tetrahedron4],
        vec![0, 8, 12],
        (0..12).collect(),
    )?)
}

fn triangulated_surface_to_mesh(
    surface: &TriangulatedSurface3,
) -> Result<TriangleMesh3, svf_core::geometry::GeometryError> {
    let indices = surface
        .triangles()
        .iter()
        .flat_map(|triangle| triangle.vertices())
        .collect();
    TriangleMesh3::new(surface.points().to_vec(), indices)
}

fn demo_unstructured_surface(
) -> Result<(TriangulatedSurface3, TriangleMesh3), Box<dyn std::error::Error>> {
    let grid = demo_unstructured_grid()?;
    let boundary = grid.boundary_surface()?;
    let surface = boundary.triangulate();
    let mesh = triangulated_surface_to_mesh(&surface)?;
    Ok((surface, mesh))
}

fn demo_unstructured_scalar_surface(
) -> Result<(Dataset, TriangulatedSurface3, SurfaceProvenance3, MappedSurface3), Box<dyn std::error::Error>> {
    let grid = demo_unstructured_grid()?;
    let surface = grid.boundary_surface()?.triangulate();

    let mut dataset = Dataset::new(grid.clone());
    dataset.add_scalar_field(ScalarField::new(
        FieldMetadata::new("cell intensity", Some("relative".to_owned()))?,
        FieldAssociation::Cell,
        vec![SampleValue::Finite(0.18), SampleValue::Finite(0.92)],
    )?)?;
    let provenance = SurfaceProvenance3::from_unstructured(&surface, &grid)?;
    let mapped = map_scalar_field(
        &provenance,
        dataset.scalar_field("cell intensity").expect("field was just attached"),
        dataset.point_count(),
        dataset.cell_count(),
        ScalarRangeMode::Automatic,
        &ColorMap::viridis(),
        invalid_color()?,
    )?;

    Ok((dataset, surface, provenance, mapped))
}

/// Two tetrahedra share a face. The point scalar field crosses that face,
/// producing a connected isosurface patch on both sides of the shared face.
fn demo_tetrahedral_isosurface(
) -> Result<(Dataset, Isosurface3), Box<dyn std::error::Error>> {
    let points = vec![
        WorldPoint3::new(0.0, -2.0, -2.0),
        WorldPoint3::new(0.0, 2.0, -2.0),
        WorldPoint3::new(0.0, 0.0, 2.0),
        WorldPoint3::new(3.0, 0.0, 0.0),
        WorldPoint3::new(-3.0, 0.0, 0.0),
    ];
    let grid = UnstructuredGrid3::new(
        points,
        vec![CellType3::Tetrahedron4, CellType3::Tetrahedron4],
        vec![0, 4, 8],
        vec![0, 1, 2, 3, 0, 2, 1, 4],
    )?;
    let mut dataset = Dataset::new(grid);
    dataset.add_scalar_field(ScalarField::new(
        FieldMetadata::new("signed distance", Some("world units".to_owned()))?,
        FieldAssociation::Point,
        vec![
            SampleValue::Finite(-1.0),
            SampleValue::Finite(1.0),
            SampleValue::Finite(-1.0),
            SampleValue::Finite(1.0),
            SampleValue::Finite(-1.0),
        ],
    )?)?;
    let isosurface = extract_tetrahedral_isosurface(&dataset, "signed distance", 0.0)?;
    Ok((dataset, isosurface))
}

fn demo_colored_tetrahedral_isosurface(
) -> Result<(Dataset, Isosurface3, MappedIsosurface3), Box<dyn std::error::Error>> {
    let (mut dataset, isosurface) = demo_tetrahedral_isosurface()?;
    dataset.add_scalar_field(ScalarField::new(
        FieldMetadata::new("temperature", Some("relative units".to_owned()))?,
        FieldAssociation::Point,
        vec![
            SampleValue::Finite(-2.0),
            SampleValue::Finite(2.0),
            SampleValue::Finite(0.0),
            SampleValue::Finite(4.0),
            SampleValue::Finite(-4.0),
        ],
    )?)?;
    let transferred = transfer_point_scalar_field(&dataset, &isosurface, "temperature")?;
    let mapped = map_transferred_scalar_field(
        transferred,
        ScalarRangeMode::Automatic,
        &ColorMap::viridis(),
        invalid_color()?,
    )?;
    Ok((dataset, isosurface, mapped))
}

fn invalid_color() -> Result<ColorRgba, svf_core::scalar_visualization::ColorMapError> {
    ColorRgba::new(0.35, 0.05, 0.22, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use svf_core::boundary_surface::BoundaryFaceVertices3;

    #[test]
    fn vsepr_mode_is_selected_from_command_line() {
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--vsepr".to_owned()]),
            ExplorerMode::Vsepr
        );
    }

    #[test]
    fn tetrahedral_isosurface_demo_builds_connected_provenance_mapped_geometry() {
        let (dataset, isosurface) = demo_tetrahedral_isosurface().unwrap();
        assert_eq!(dataset.point_count(), 5);
        assert_eq!(dataset.cell_count(), 2);
        assert_eq!(isosurface.isovalue(), 0.0);
        assert_eq!(isosurface.mesh().triangle_count(), 3);
        assert_eq!(isosurface.mesh().vertex_count(), 5);
        assert_eq!(
            isosurface.vertex_provenance().iter().filter(|provenance| matches!(
                provenance,
                svf_core::isosurface::IsosurfaceVertexProvenance3::SourceEdge { point_ids: [0, 1], .. }
            )).count(),
            1,
        );
        assert_eq!(
            isosurface.vertex_provenance().iter().filter(|provenance| matches!(
                provenance,
                svf_core::isosurface::IsosurfaceVertexProvenance3::SourceEdge { point_ids: [1, 2], .. }
            )).count(),
            1,
        );
        assert_eq!(isosurface.triangle_source_cells().len(), isosurface.mesh().triangle_count());
        assert!(isosurface.triangle_source_cells().iter().all(|cell| *cell < 2));
        assert_eq!(isosurface.vertex_provenance().len(), isosurface.mesh().vertex_count());
        assert!(isosurface.metadata().unsupported_cells().is_empty());
        assert!(isosurface.metadata().skipped_cells().is_empty());
    }

    #[test]
    fn colored_isosurface_demo_transfers_and_maps_a_distinct_point_scalar_field() {
        let (dataset, isosurface, mapped) = demo_colored_tetrahedral_isosurface().unwrap();
        assert_eq!(dataset.point_count(), 5);
        assert_eq!(isosurface.mesh().triangle_count(), 3);
        assert_eq!(mapped.isosurface().mesh().indices(), isosurface.mesh().indices());
        assert_eq!(mapped.colors().len(), isosurface.mesh().vertex_count());
        assert_eq!(mapped.transferred().metadata().name(), "temperature");
        assert_eq!(mapped.scalar_range().minimum(), -1.0);
        assert_eq!(mapped.scalar_range().maximum(), 2.0);
    }

    #[test]
    fn colored_isosurface_mode_is_selected_from_command_line() {
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--colored-isosurface".to_owned()]),
            ExplorerMode::ColoredIsosurface
        );
    }

    #[test]
    fn isosurface_mode_is_selected_from_command_line() {
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--isosurface".to_owned()]),
            ExplorerMode::Isosurface
        );
    }

    #[test]
    fn vector_demo_builds_a_point_associated_field_and_glyphs() {
        let (dataset, glyphs) = demo_vector_glyphs().unwrap();
        assert_eq!(dataset.point_count(), 49);
        assert_eq!(glyphs.entries().len(), 49);
        assert!(glyphs.entries().iter().all(|entry| entry.segments().is_some()));
        assert!(glyphs.entries().iter().all(|entry| entry.display_length() == Some(0.8)));
    }

    #[test]
    fn cell_vector_demo_builds_structured_cell_anchors_and_glyphs() {
        use svf_core::vector_visualization::VectorEntity3;

        let (dataset, surface, glyphs) = demo_cell_vector_glyphs().unwrap();
        assert_eq!(dataset.point_count(), 81);
        assert_eq!(dataset.cell_count(), 64);
        assert_eq!(surface.mesh().triangle_count(), 128);
        assert_eq!(glyphs.entries().len(), 64);
        let field = dataset.vector_field3("cell velocity").unwrap();
        assert_eq!(field.association(), FieldAssociation::Cell);
        assert_eq!(field.len(), dataset.cell_count());
        assert!(glyphs.entries().iter().all(|entry| {
            entry.segments().is_some() && entry.display_length() == Some(1.0)
        }));

        let svf_core::dataset::DatasetGeometry::StructuredGrid2D(grid) = dataset.geometry() else {
            panic!("cell vector fixture must use a structured grid");
        };
        for (cell_id, entry) in glyphs.entries().iter().enumerate() {
            let analysis = entry.analysis();
            assert_eq!(analysis.source().entity(), VectorEntity3::Cell(cell_id));
            let x_count = grid.x_sample_count() - 1;
            let x = cell_id % x_count;
            let z = cell_id / x_count;
            let corners = [
                grid.sample(x, z).unwrap(),
                grid.sample(x + 1, z).unwrap(),
                grid.sample(x, z + 1).unwrap(),
                grid.sample(x + 1, z + 1).unwrap(),
            ];
            let expected = WorldPoint3::new(
                corners.iter().map(|sample| sample.x()).sum::<f64>() / 4.0,
                corners.iter().map(|sample| sample.value().as_finite().unwrap()).sum::<f64>() / 4.0,
                corners.iter().map(|sample| sample.y()).sum::<f64>() / 4.0,
            );
            let actual = analysis.source().anchor().to_array();
            let expected = expected.to_array();
            assert!(actual.iter().zip(expected).all(|(actual, expected)| {
                (actual - expected).abs() < 1.0e-12
            }));
        }
    }

    #[test]
    fn cell_vectors_mode_is_selected_from_command_line() {
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--cell-vectors".to_owned()]),
            ExplorerMode::CellVectors
        );
    }

    #[test]
    fn vectors_mode_is_selected_from_command_line() {
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--vectors".to_owned()]),
            ExplorerMode::Vectors
        );
    }

    #[test]
    fn amplitude_scales_surface_height_without_changing_topology() {
        let half_amplitude = demo_surface(0.5).unwrap();
        let full_amplitude = demo_surface(1.0).unwrap();

        assert_eq!(
            half_amplitude.mesh().indices(),
            full_amplitude.mesh().indices()
        );
        assert_eq!(half_amplitude.vertex_count(), full_amplitude.vertex_count());

        for (half, full) in half_amplitude
            .mesh()
            .vertices()
            .iter()
            .zip(full_amplitude.mesh().vertices())
        {
            assert!((full.to_array()[1] - 2.0 * half.to_array()[1]).abs() < 1.0e-12);
        }

        assert!(
            full_amplitude
                .mesh()
                .vertices()
                .iter()
                .any(|point| point.to_array()[1] > 0.5)
        );
        assert!(
            full_amplitude
                .mesh()
                .vertices()
                .iter()
                .any(|point| point.to_array()[1] < -0.5)
        );
    }

    #[test]
    fn structured_scalar_demo_maps_point_values_to_surface_corners() {
        let (dataset, surface, provenance, mapped) =
            demo_structured_scalar_surface().unwrap();

        assert_eq!(dataset.point_count(), 41 * 41);
        assert_eq!(dataset.cell_count(), 40 * 40);
        assert_eq!(surface.mesh().triangle_count(), 40 * 40 * 2);
        assert_eq!(mapped.triangle_count(), surface.mesh().triangle_count());
        assert_eq!(mapped.positions().len(), mapped.colors().len());
        assert_eq!(mapped.source_point_ids().len(), mapped.positions().len());
        assert_eq!(provenance.source_point_ids().len(), surface.mesh().vertex_count());
        assert_eq!(dataset.scalar_field("height").unwrap().association(), FieldAssociation::Point);
        assert!(mapped.colors().iter().any(|color| color != &mapped.colors()[0]));
    }

    #[test]
    fn unstructured_scalar_demo_maps_each_source_cell_to_its_surface_triangles() {
        let (dataset, surface, provenance, mapped) =
            demo_unstructured_scalar_surface().unwrap();

        assert_eq!(dataset.point_count(), 12);
        assert_eq!(dataset.cell_count(), 2);
        assert_eq!(surface.triangle_count(), 16);
        assert_eq!(mapped.triangle_count(), 16);
        assert_eq!(dataset.scalar_field("cell intensity").unwrap().association(), FieldAssociation::Cell);
        assert_eq!(provenance.source_cell_ids(), mapped.source_cell_ids());
        let hexahedron_triangles = mapped.source_cell_ids().iter().filter(|&&id| id == 0).count();
        let tetrahedron_triangles = mapped.source_cell_ids().iter().filter(|&&id| id == 1).count();
        assert_eq!(hexahedron_triangles, 12);
        assert_eq!(tetrahedron_triangles, 4);

        for (triangle, _) in mapped.source_cell_ids().iter().enumerate() {
            let colors = &mapped.colors()[triangle * 3..triangle * 3 + 3];
            assert!(colors.iter().all(|color| color == &colors[0]));
        }
    }

    #[test]
    fn unstructured_fixture_has_one_hexahedron_and_one_tetrahedron() {
        let grid = demo_unstructured_grid().unwrap();
        assert_eq!(grid.point_count(), 12);
        assert_eq!(grid.cell_count(), 2);
        assert_eq!(
            grid.cell_types(),
            &[CellType3::Hexahedron8, CellType3::Tetrahedron4]
        );
        assert_eq!(grid.cell_offsets(), &[0, 8, 12]);
        assert_eq!(grid.connectivity(), &(0..12).collect::<Vec<_>>());
        assert!(grid.points().iter().all(|point| point.to_vector().is_finite()));
    }

    #[test]
    fn unstructured_fixture_extracts_six_quads_and_four_triangles() {
        let grid = demo_unstructured_grid().unwrap();
        let boundary = grid.boundary_surface().unwrap();

        assert_eq!(boundary.point_count(), 12);
        assert_eq!(boundary.face_count(), 10);
        assert_eq!(
            boundary
                .faces()
                .iter()
                .filter(|face| matches!(face.vertices(), BoundaryFaceVertices3::Quad(_)))
                .count(),
            6
        );
        assert_eq!(
            boundary
                .faces()
                .iter()
                .filter(|face| matches!(face.vertices(), BoundaryFaceVertices3::Triangle(_)))
                .count(),
            4
        );
    }

    #[test]
    fn unstructured_fixture_triangulates_to_sixteen_provenance_mapped_triangles() {
        let grid = demo_unstructured_grid().unwrap();
        let boundary = grid.boundary_surface().unwrap();
        let surface = boundary.triangulate();

        assert_eq!(surface.point_count(), 12);
        assert_eq!(surface.triangle_count(), 16);
        assert_eq!(surface.source_point_ids(), &(0..12).collect::<Vec<_>>());

        let from_hexahedron = surface
            .triangles()
            .iter()
            .filter(|triangle| triangle.source_cell_index() == 0)
            .count();
        let from_tetrahedron = surface
            .triangles()
            .iter()
            .filter(|triangle| triangle.source_cell_index() == 1)
            .count();
        assert_eq!(from_hexahedron, 12);
        assert_eq!(from_tetrahedron, 4);

        for triangle in surface.triangles() {
            let source_face = &boundary.faces()[triangle.boundary_face_index()];
            assert_eq!(triangle.source_face_index(), source_face.source_face_index());
            assert_eq!(triangle.source_cell_index(), source_face.source_cell_index());
            assert_eq!(
                triangle.source_local_face_index(),
                source_face.source_local_face_index()
            );
            assert!(triangle.source_triangle_index() < 2);
        }
    }

    #[test]
    fn unstructured_render_mesh_preserves_points_and_triangle_connectivity() {
        let (surface, mesh) = demo_unstructured_surface().unwrap();

        assert_eq!(mesh.vertices(), surface.points());
        assert_eq!(mesh.vertex_count(), 12);
        assert_eq!(mesh.triangle_count(), 16);
        assert_eq!(
            mesh.triangles().collect::<Vec<_>>(),
            surface
                .triangles()
                .iter()
                .map(|triangle| triangle.vertices())
                .collect::<Vec<_>>()
        );
        assert!(mesh
            .indices()
            .iter()
            .all(|&index| (index as usize) < mesh.vertex_count()));
        assert!(mesh.vertices().iter().all(|point| point.to_vector().is_finite()));
    }

    #[test]
    fn command_line_selects_each_optional_mode_only_for_exact_flags() {
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned()]),
            ExplorerMode::Parametric
        );
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--unstructured".to_owned()]),
            ExplorerMode::Unstructured
        );
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--scalar".to_owned()]),
            ExplorerMode::StructuredScalar
        );
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--unstructured-scalar".to_owned()]),
            ExplorerMode::UnstructuredScalar
        );
        assert_eq!(
            mode_from_args(vec!["svf-explorer".to_owned(), "--unstructured-extra".to_owned()]),
            ExplorerMode::Parametric
        );
    }

    #[test]
    fn optional_modes_do_not_change_parametric_default_or_existing_unstructured_mode() {
        assert_eq!(ExplorerMode::default(), ExplorerMode::Parametric);
        assert!(ExplorerMode::Parametric.window_title(1.0).contains("A=1.00"));
        assert!(ExplorerMode::Unstructured
            .window_title(1.0)
            .contains("Unstructured volume"));
        assert!(ExplorerMode::StructuredScalar
            .window_title(1.0)
            .contains("Structured point scalar"));
        assert!(ExplorerMode::UnstructuredScalar
            .window_title(1.0)
            .contains("Unstructured cell scalar"));
    }

    #[test]
    fn structure_title_puts_changing_text_first() {
        assert_eq!(structure_title("", ""), "SVF structure");
        assert_eq!(structure_title("Xylem", ""), "Xylem | SVF structure");
        assert_eq!(
            structure_title("Xylem", "section y=6.00"),
            "Xylem | section y=6.00 | SVF structure"
        );
        assert!(structure_title("Medullary rays", "peeled 1/4 | section x=0.00").len() < 80);
    }
}
