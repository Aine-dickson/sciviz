//! `--structure <file.ron>`: load a recipe structure (B2 step 2b), show it,
//! pick parts, isolate one part and show all again. Geometry and part
//! provenance come from `svf_core::structure`; this module only holds the
//! view state and the command line.

use std::{fs, path::PathBuf};

use svf_core::{
    camera::Camera3,
    geometry::TriangleMesh3,
    ray::{intersect_mesh, Ray3, RayHit3},
    spatial::{WorldPoint3, WorldVector3},
    structure::{Structure, StructureGeometry},
    structure_animation::{PartMatrix, Pose, IDENTITY_MATRIX},
    structure_labels::{KeyEntry, PartLabel},
    structure_particles::particle_mesh,
    structure_section::{section_geometry, SectionPlane},
};
use svf_render::overlay::{LabelCover, ScreenLabel};
use svf_render::PartDraw;

use crate::{
    camera_setup::{apply_camera_setup, CameraSetup},
    fit::{fit_camera, parse_finite_f64, parse_positive_f64},
};

#[derive(Clone, Debug, PartialEq)]
pub struct StructureConfig {
    pub path: PathBuf,
    pub camera: CameraSetup,
    pub screenshot: Option<PathBuf>,
    pub view: ViewOptions,
    /// `--view <id>`: start in a named view of the structure file.
    pub view_id: Option<String>,
    /// `--timeline <id>`: start with this timeline loaded, paused at 0 (or `--at`).
    pub timeline_id: Option<String>,
    /// `--at <seconds>`: show the picture at this time (first timeline if none named).
    pub at_s: Option<f64>,
}

/// Initial section and peel state from the command line. A flag that is given
/// overrides the same setting of a `--view`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewOptions {
    /// World axis index (0 = x, 1 = y, 2 = z) and the plane offset along it.
    pub section: Option<(usize, f64)>,
    pub flip: bool,
    pub peel: Option<usize>,
}

const AXIS_NAMES: [&str; 3] = ["x", "y", "z"];
/// A part this faint (a finished fade-out) is left out altogether: not drawn, not pickable.
const MIN_VISIBLE_OPACITY: f64 = 0.005;
/// A label is not drawn on a part fainter than this (`docs/labels.md` section 4).
const LABEL_MIN_OPACITY: f64 = 0.2;
/// A hit this much nearer than the anchor (as a fraction of its distance) hides the label.
const LABEL_OCCLUSION_TOLERANCE: f64 = 0.01;
/// The section plane moves by this fraction of the extent per key press.
const SECTION_STEPS: f64 = 50.0;

/// `Ok(None)` when `--structure` is absent. The camera and screenshot flags
/// are the ones `--vtk` accepts, with the same meaning.
pub fn parse_structure_args(args: &[String]) -> Result<Option<StructureConfig>, String> {
    if !args.iter().any(|arg| arg == "--structure") {
        return Ok(None);
    }
    if args.iter().any(|arg| arg == "--vtk") {
        return Err("--structure cannot be combined with --vtk".to_owned());
    }
    let mut path = None;
    let mut camera = CameraSetup::default();
    let mut screenshot: Option<PathBuf> = None;
    let mut view = ViewOptions::default();
    let mut view_id: Option<String> = None;
    let mut timeline_id: Option<String> = None;
    let mut at_s: Option<f64> = None;
    let mut index = 1;
    while index < args.len() {
        let value = args.get(index + 1);
        match args[index].as_str() {
            "--structure" => {
                if path.is_some() {
                    return Err("--structure may only be supplied once".to_owned());
                }
                let value = value
                    .filter(|v| !v.starts_with("--") && !v.is_empty())
                    .ok_or_else(|| "--structure requires a file path".to_owned())?;
                path = Some(PathBuf::from(value));
            }
            "--camera-yaw" => {
                if camera.yaw_degrees.is_some() {
                    return Err("--camera-yaw may only be supplied once".to_owned());
                }
                camera.yaw_degrees = Some(parse_finite_f64("--camera-yaw", value)?);
            }
            "--camera-pitch" => {
                if camera.pitch_degrees.is_some() {
                    return Err("--camera-pitch may only be supplied once".to_owned());
                }
                camera.pitch_degrees = Some(parse_finite_f64("--camera-pitch", value)?);
            }
            "--camera-zoom" => {
                if camera.zoom_factor.is_some() {
                    return Err("--camera-zoom may only be supplied once".to_owned());
                }
                camera.zoom_factor = Some(parse_positive_f64("--camera-zoom", value)?);
            }
            "--screenshot" => {
                if screenshot.is_some() {
                    return Err("--screenshot may only be supplied once".to_owned());
                }
                let value = value
                    .filter(|v| !v.starts_with("--") && !v.is_empty())
                    .ok_or_else(|| "--screenshot requires an output PNG path".to_owned())?;
                screenshot = Some(PathBuf::from(value));
            }
            "--section" => {
                if view.section.is_some() {
                    return Err("--section may only be supplied once".to_owned());
                }
                let value = value.ok_or_else(|| "--section requires <x|y|z>=<offset>".to_owned())?;
                let (axis, offset) = value
                    .split_once('=')
                    .ok_or_else(|| format!("invalid --section '{value}': expected <x|y|z>=<offset>"))?;
                let axis = AXIS_NAMES
                    .iter()
                    .position(|name| *name == axis)
                    .ok_or_else(|| format!("invalid --section axis '{axis}': use x, y or z"))?;
                let offset = offset
                    .parse::<f64>()
                    .ok()
                    .filter(|o| o.is_finite())
                    .ok_or_else(|| format!("invalid --section offset '{offset}': expected a finite number"))?;
                view.section = Some((axis, offset));
            }
            "--section-flip" => {
                view.flip = true;
                index += 1;
                continue;
            }
            "--peel" => {
                if view.peel.is_some() {
                    return Err("--peel may only be supplied once".to_owned());
                }
                let value = value.ok_or_else(|| "--peel requires a layer count".to_owned())?;
                view.peel = Some(
                    value
                        .parse::<usize>()
                        .map_err(|_| format!("invalid --peel '{value}': expected a whole number"))?,
                );
            }
            "--view" => {
                if view_id.is_some() {
                    return Err("--view may only be supplied once".to_owned());
                }
                let value = value
                    .filter(|v| !v.starts_with("--") && !v.is_empty())
                    .ok_or_else(|| "--view requires a view id".to_owned())?;
                view_id = Some(value.clone());
            }
            "--timeline" => {
                if timeline_id.is_some() {
                    return Err("--timeline may only be supplied once".to_owned());
                }
                let value = value
                    .filter(|v| !v.starts_with("--") && !v.is_empty())
                    .ok_or_else(|| "--timeline requires a timeline id".to_owned())?;
                timeline_id = Some(value.clone());
            }
            "--at" => {
                if at_s.is_some() {
                    return Err("--at may only be supplied once".to_owned());
                }
                let seconds = parse_finite_f64("--at", value)?;
                if seconds < 0.0 {
                    return Err("--at must not be negative".to_owned());
                }
                at_s = Some(seconds);
            }
            argument if argument.starts_with("--") => {
                return Err(format!("unknown option '{argument}' in structure mode"));
            }
            argument => {
                return Err(format!("unexpected argument '{argument}' in structure mode"));
            }
        }
        index += 2;
    }
    if view.flip && view.section.is_none() {
        return Err("--section-flip requires --section".to_owned());
    }
    Ok(Some(StructureConfig {
        path: path.ok_or_else(|| "--structure requires a file path".to_owned())?,
        camera,
        screenshot,
        view,
        view_id,
        timeline_id,
        at_s,
    }))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SectionState {
    axis: usize,
    offset: f64,
    flipped: bool,
}

impl SectionState {
    fn plane(&self) -> Result<SectionPlane, String> {
        let mut point = [0.0; 3];
        point[self.axis] = self.offset;
        let mut normal = [0.0; 3];
        normal[self.axis] = if self.flipped { -1.0 } else { 1.0 };
        SectionPlane::new(
            WorldPoint3::new(point[0], point[1], point[2]),
            WorldVector3::new(normal[0], normal[1], normal[2]),
        )
        .map_err(|e| e.to_string())
    }
}

/// The state a named view asks for. The view is already validated.
fn view_state(structure: &Structure, index: usize) -> ViewState {
    let view = &structure.views()[index];
    ViewState {
        setup: view.camera().map_or_else(CameraSetup::default, |c| CameraSetup {
            yaw_degrees: Some(c.yaw_deg),
            pitch_degrees: Some(c.pitch_deg),
            zoom_factor: Some(c.zoom),
            target: c.target,
        }),
        shown: view.show().to_vec(),
        peeled: view.peel(),
        section: view.section().map(|s| SectionState {
            axis: s.axis.index(),
            offset: s.offset,
            flipped: s.flip,
        }),
    }
}

/// A loaded structure plus what is currently visible: an optional isolated
/// part, the number of peeled layers and an optional section plane.
pub struct StructureScene {
    pub structure: Structure,
    pub camera: Camera3,
    /// Every part's authored geometry, built once: what the renderer's part path keeps on the GPU.
    full: StructureGeometry,
    /// For each part with geometry, its range in `full`.
    full_range: std::collections::HashMap<usize, usize>,
    /// The camera fitted to the whole structure; views are relative to it.
    fitted: Camera3,
    isolated: Option<usize>,
    peeled: usize,
    section: Option<SectionState>,
    /// Parts a view restricts the display to (empty = no restriction).
    shown: Vec<usize>,
    /// Index of the current named view, if one is applied.
    view: Option<usize>,
    bounds: ([f64; 3], [f64; 3]),
    /// The loaded timeline (index into the structure's timelines) and its time.
    timeline: Option<usize>,
    time: f64,
    /// True while the Explorer clock is running.
    pub playing: bool,
    /// The visible parts' geometry before any pose or section, and the part
    /// list it was built for; rebuilt only when that list changes.
    unposed: StructureGeometry,
    unposed_key: Vec<usize>,
    /// The pose at the current time (with a timeline loaded), and each range of `unposed` moved by it.
    pose: Option<Pose>,
    matrices: Vec<PartMatrix>,
    /// With a section: the posed and cut geometry and the colour and opacity of each of its vertices. Without one,
    /// nothing is cut and the picture is `unposed` moved by `matrices` (see [`Self::part_frame`]).
    cut: Option<(StructureGeometry, Vec<[f64; 4]>)>,
    /// The posed geometry with its particles and colours, built only when asked for (`mesh`, `rgba`).
    posed: std::cell::OnceCell<(StructureGeometry, Vec<[f64; 4]>)>,
}

/// One frame of the structure for the renderer's part path: where each visible part is and how it looks, and the
/// particles as a mesh with a colour per vertex.
pub struct PartFrame {
    pub draws: Vec<PartDraw>,
    pub particles: Option<(TriangleMesh3, Vec<[f64; 3]>)>,
}

/// Colour and opacity of every vertex of `geometry`: the opacity is the pose's for each part, or the authored one.
fn rgba_of(geometry: &StructureGeometry, structure: &Structure, pose: Option<&Pose>) -> Vec<[f64; 4]> {
    let parts = structure.parts();
    geometry.rgba_with(|part| match pose {
        Some(pose) => pose.parts.get(part).map_or(parts[part].opacity(), |p| p.opacity),
        None => parts[part].opacity(),
    })
}

/// Everything a named view sets besides the camera.
struct ViewState {
    setup: CameraSetup,
    shown: Vec<usize>,
    peeled: usize,
    section: Option<SectionState>,
}

impl StructureScene {
    pub fn load(config: &StructureConfig) -> Result<Self, String> {
        let text = fs::read_to_string(&config.path)
            .map_err(|e| format!("cannot read structure '{}': {e}", config.path.display()))?;
        // Mesh files are looked up next to the structure file; a name may not
        // leave that folder.
        let folder = config.path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let resolver = |name: &str| -> Result<Vec<u8>, String> {
            let relative = std::path::Path::new(name);
            let plain = relative.components().all(|c| matches!(c, std::path::Component::Normal(_)));
            if !plain {
                return Err("the file name must be a plain relative path".to_owned());
            }
            fs::read(folder.join(relative)).map_err(|e| e.to_string())
        };
        // An item document (`*.item.ron`) is compiled by its kits first (docs/item-document.md).
        let is_item = config.path.to_string_lossy().ends_with(".item.ron");
        let structure = if is_item {
            svf_core::item::compile_str_with(&text, &resolver)
                .map_err(|e| format!("invalid item '{}': {e}", config.path.display()))?
                .structure
        } else {
            Structure::from_ron_with(&text, &resolver)
                .map_err(|e| format!("invalid structure '{}': {e}", config.path.display()))?
        };
        if let Some(provenance) = structure.provenance() {
            for line in provenance.summary() {
                eprintln!("{line}");
            }
        }
        let mut scene =
            Self::from_structure(structure, &config.camera, &config.view, config.view_id.as_deref())?;
        if config.timeline_id.is_some() || config.at_s.is_some() {
            let index = match config.timeline_id.as_deref() {
                Some(id) => scene.timeline_position(id)?,
                None => 0,
            };
            scene.load_timeline(index, config.at_s.unwrap_or(0.0))?;
            if !config.camera.is_requested() && config.view_id.is_none() {
                scene.follow_timeline_camera()?;
            }
        }
        Ok(scene)
    }

    pub fn from_structure(
        structure: Structure,
        setup: &CameraSetup,
        view: &ViewOptions,
        view_id: Option<&str>,
    ) -> Result<Self, String> {
        let full = structure
            .build_geometry()
            .map_err(|e| format!("cannot build structure geometry: {e}"))?;
        if full.mesh().indices().is_empty() {
            return Err("the structure has no part with geometry".to_owned());
        }
        // The camera is fitted to the whole structure, so cuts and peels do
        // not move it.
        let fitted = fit_camera(full.mesh(), 1280.0 / 800.0)?;
        let named = match view_id {
            None => None,
            Some(id) => Some(structure.views().iter().position(|v| v.id() == id).ok_or_else(|| {
                let ids: Vec<&str> = structure.views().iter().map(|v| v.id()).collect();
                format!("unknown view '{id}'; this structure has: {}", ids.join(", "))
            })?),
        };
        let from_view = named.map(|i| view_state(&structure, i));
        // Command-line flags override the view, field by field.
        let wanted = match &from_view {
            None => *setup,
            Some(state) => CameraSetup {
                yaw_degrees: setup.yaw_degrees.or(state.setup.yaw_degrees),
                pitch_degrees: setup.pitch_degrees.or(state.setup.pitch_degrees),
                zoom_factor: setup.zoom_factor.or(state.setup.zoom_factor),
                target: setup.target.or(state.setup.target),
            },
        };
        let camera = apply_camera_setup(&fitted, &wanted)?;
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for point in full.mesh().vertices() {
            let p = point.to_array();
            for axis in 0..3 {
                low[axis] = low[axis].min(p[axis]);
                high[axis] = high[axis].max(p[axis]);
            }
        }
        if let Some(peel) = view.peel {
            if peel > structure.layers().len() {
                return Err(format!(
                    "--peel {peel} but the structure has {} layers",
                    structure.layers().len()
                ));
            }
        }
        let (view_shown, view_peel, view_section) = match from_view {
            None => (Vec::new(), 0, None),
            Some(state) => (state.shown, state.peeled, state.section),
        };
        let full_range = full.ranges().iter().enumerate().map(|(k, r)| (r.part_index, k)).collect();
        let mut scene = Self {
            structure,
            camera,
            full_range,
            fitted,
            isolated: None,
            peeled: 0,
            section: None,
            shown: Vec::new(),
            view: None,
            bounds: (low, high),
            timeline: None,
            time: 0.0,
            playing: false,
            unposed: full.clone(),
            unposed_key: Vec::new(),
            pose: None,
            matrices: Vec::new(),
            cut: None,
            posed: std::cell::OnceCell::new(),
            full,
        };
        let section = match view.section {
            Some((axis, offset)) => Some(SectionState { axis, offset, flipped: view.flip }),
            None => view_section,
        };
        scene.set_full(None, view.peel.unwrap_or(view_peel), section, view_shown, named)?;
        Ok(scene)
    }

    /// Rebuild the visible geometry for a new state, keeping the current view
    /// restriction; the scene is unchanged on error.
    fn set(
        &mut self,
        isolated: Option<usize>,
        peeled: usize,
        section: Option<SectionState>,
    ) -> Result<(), String> {
        self.set_full(isolated, peeled, section, self.shown.clone(), self.view)
    }

    fn set_full(
        &mut self,
        isolated: Option<usize>,
        peeled: usize,
        section: Option<SectionState>,
        shown: Vec<usize>,
        view: Option<usize>,
    ) -> Result<(), String> {
        self.refresh(isolated, peeled, section, shown, view, self.time)
    }

    /// Rebuild what is displayed for a state and a time. Nothing changes on error.
    /// With a timeline loaded, parts the pose hides are left out and the rest are
    /// posed; part geometry is rebuilt only when the set of visible parts changes.
    fn refresh(
        &mut self,
        isolated: Option<usize>,
        peeled: usize,
        section: Option<SectionState>,
        shown: Vec<usize>,
        view: Option<usize>,
        time: f64,
    ) -> Result<(), String> {
        let pose = self.timeline.map(|i| self.structure.timelines()[i].pose_at(time));
        let mut visible = self.structure.visible_parts(isolated, peeled);
        if !shown.is_empty() {
            visible.retain(|part| shown.contains(part));
        }
        if let Some(pose) = &pose {
            visible.retain(|&part| {
                pose.parts.get(part).is_none_or(|p| p.shown && p.opacity >= MIN_VISIBLE_OPACITY)
            });
        }
        let rebuilt = if visible == self.unposed_key {
            None
        } else {
            let built = self
                .structure
                .build_geometry_for(&visible)
                .map_err(|e| format!("cannot build structure geometry: {e}"))?;
            if built.mesh().indices().is_empty() {
                return Err("no part with geometry would be visible".to_owned());
            }
            Some(built)
        };
        let base = rebuilt.as_ref().unwrap_or(&self.unposed);
        // Without a section nothing is posed vertex by vertex: each part is moved by its map (the renderer's part path).
        let cut = match section {
            None => None,
            Some(state) => {
                let posed = match &pose {
                    Some(pose) => base.apply_pose(pose),
                    None => base.clone(),
                };
                let mut geometry = section_geometry(&posed, &state.plane()?)
                    .map_err(|e| format!("cannot cut the structure: {e}"))?;
                if geometry.mesh().indices().is_empty() {
                    return Err("the section would remove everything; move or flip the plane".to_owned());
                }
                // Particles are drawn after any cut, so a section does not slice them.
                if let Some(pose) = &pose {
                    geometry = geometry.with_particles(&pose.particles);
                }
                let rgba = rgba_of(&geometry, &self.structure, pose.as_ref());
                Some((geometry, rgba))
            }
        };
        let matrices = match &pose {
            Some(pose) => base.part_matrices(pose),
            None => vec![IDENTITY_MATRIX; base.ranges().len()],
        };
        if let Some(built) = rebuilt {
            self.unposed = built;
            self.unposed_key = visible;
        }
        self.pose = pose;
        self.matrices = matrices;
        self.cut = cut;
        self.posed = std::cell::OnceCell::new();
        self.isolated = isolated;
        self.peeled = peeled;
        self.section = section;
        self.shown = shown;
        self.view = view;
        self.time = time;
        Ok(())
    }

    // ---- timelines ----

    fn timeline_position(&self, id: &str) -> Result<usize, String> {
        let timelines = self.structure.timelines();
        timelines.iter().position(|t| t.id() == id).ok_or_else(|| {
            let ids: Vec<&str> = timelines.iter().map(|t| t.id()).collect();
            if ids.is_empty() {
                "this structure has no timelines".to_owned()
            } else {
                format!("unknown timeline '{id}'; this structure has: {}", ids.join(", "))
            }
        })
    }

    /// Load timeline `index` paused at `time` (clamped). Unchanged on error.
    pub fn load_timeline(&mut self, index: usize, time: f64) -> Result<(), String> {
        let timeline = self.structure.timelines().get(index).ok_or("this structure has no timelines")?;
        let time = if time.is_nan() { 0.0 } else { time.clamp(0.0, timeline.duration()) };
        let previous = self.timeline;
        self.timeline = Some(index);
        let result = self.refresh(
            self.isolated, self.peeled, self.section, self.shown.clone(), self.view, time,
        );
        match result {
            Ok(()) => self.playing = false,
            Err(_) => self.timeline = previous,
        }
        result
    }

    pub fn has_timelines(&self) -> bool {
        !self.structure.timelines().is_empty()
    }

    pub fn has_timeline_loaded(&self) -> bool {
        self.timeline.is_some()
    }

    pub fn duration(&self) -> Option<f64> {
        self.timeline.map(|i| self.structure.timelines()[i].duration())
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    /// True when the loaded timeline is a cycle that a host plays again and again (`TimelineDocument::repeats`).
    pub fn repeats(&self) -> bool {
        self.timeline.is_some_and(|i| self.structure.timelines()[i].repeats())
    }

    /// Show the picture for host time `t` of a repeating timeline: `t` is taken modulo the cycle, so a host can pass
    /// any time (for example the beats a model has counted, times the cycle's length). On a timeline that does not
    /// repeat it clamps to the timeline, as `set_time` does. Needs a loaded timeline.
    pub fn set_cycle_time(&mut self, t: f64) -> Result<(), String> {
        let index = self.timeline.ok_or("no timeline is loaded; press Space")?;
        let wrapped = self.structure.timelines()[index].wrap_cycle_time(t);
        self.refresh(self.isolated, self.peeled, self.section, self.shown.clone(), self.view, wrapped)
    }

    /// Move to time `t` (clamped to the timeline); needs a loaded timeline.
    pub fn set_time(&mut self, t: f64) -> Result<(), String> {
        let duration = self.duration().ok_or("no timeline is loaded; press Space")?;
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, duration) };
        self.refresh(self.isolated, self.peeled, self.section, self.shown.clone(), self.view, t)
    }

    /// `T`: load the next timeline (the first when none is loaded), paused at 0.
    pub fn next_timeline(&mut self) -> Result<String, String> {
        let count = self.structure.timelines().len();
        if count == 0 {
            return Err("this structure has no timelines".to_owned());
        }
        let next = self.timeline.map_or(0, |i| (i + 1) % count);
        self.load_timeline(next, 0.0)?;
        Ok(format!("Timeline {}/{}: {}", next + 1, count, self.structure.timelines()[next].name()))
    }

    /// The start of the next (`forward`) or previous beat, or an end of the timeline.
    pub fn beat_time(&self, forward: bool) -> Option<f64> {
        let timeline = &self.structure.timelines()[self.timeline?];
        let epsilon = 1e-9;
        let mut starts = timeline.beats().iter().map(|b| b.start);
        Some(if forward {
            starts.find(|&s| s > self.time + epsilon).unwrap_or_else(|| timeline.duration())
        } else {
            starts.rfind(|&s| s < self.time - epsilon).unwrap_or(0.0)
        })
    }

    /// The timeline's camera at the current time, as a camera relative to the
    /// fitted one. `None` when no timeline is loaded or it has no camera.
    pub fn timeline_camera(&self) -> Result<Option<Camera3>, String> {
        let Some(c) = self.pose().and_then(|p| p.camera) else { return Ok(None) };
        let setup = CameraSetup {
            yaw_degrees: Some(c.yaw_deg),
            pitch_degrees: Some(c.pitch_deg),
            zoom_factor: Some(c.zoom),
            target: c.target,
        };
        apply_camera_setup(&self.fitted, &setup).map(Some)
    }

    fn follow_timeline_camera(&mut self) -> Result<(), String> {
        if let Some(camera) = self.timeline_camera()? {
            self.camera = camera;
        }
        Ok(())
    }

    /// What the overlay shows now, for a `size` target seen through `camera`
    /// (whose aspect should match `size`): the caption, the colour key and the
    /// labels with their anchors projected to pixels (`docs/labels.md`). With a
    /// timeline the pose decides; otherwise the current named view does.
    /// A label is left out when its part is hidden or nearly faded, has nothing
    /// drawn, projects behind the camera, or its anchor is hidden behind another
    /// part that is drawn (one ray test; a see-through part in front hides it too, so the tip never looks as if it sits on the foreground).
    pub fn overlay_items(&self, camera: &Camera3, size: [u32; 2]) -> (Option<String>, Vec<KeyEntry>, Vec<ScreenLabel>) {
        let pose = self.pose();
        let (labels, key): (Vec<PartLabel>, Vec<KeyEntry>) = match (&pose, self.view) {
            (Some(p), _) => (p.labels.clone(), p.key.clone()),
            (None, Some(v)) => {
                let view = &self.structure.views()[v];
                (view.labels().to_vec(), view.key().to_vec())
            }
            (None, None) => (Vec::new(), Vec::new()),
        };
        let identity = Pose {
            time: 0.0,
            parts: Vec::new(),
            camera: None,
            caption: None,
            bodies: Vec::new(),
            particles: Vec::new(),
            labels: Vec::new(),
            key: Vec::new(),
        };
        let pose_ref = pose.as_ref().unwrap_or(&identity);
        let parts = self.structure.parts();
        let opacity = |part: usize| pose_ref.parts.get(part).map_or(parts[part].opacity(), |p| p.opacity);
        let within = |part: usize, root: usize| {
            let mut current = Some(part);
            while let Some(c) = current {
                if c == root {
                    return true;
                }
                current = parts[c].parent();
            }
            false
        };
        let mut screen = Vec::new();
        for label in labels {
            if pose_ref.parts.get(label.part).is_some_and(|p| !p.shown || p.opacity < LABEL_MIN_OPACITY) {
                continue;
            }
            let Some(anchor) = self.structure.label_anchor(&self.unposed, &label, pose_ref) else { continue };
            let Some(pixel) = camera.project_to_viewport(anchor, size[0], size[1]) else { continue };
            let mut cover = None;
            if let Ok(ray) = camera.ray_from_viewport(pixel[0], pixel[1], size[0], size[1]) {
                let to_anchor = WorldPoint3::new(anchor[0], anchor[1], anchor[2]).to_vector() - ray.origin().to_vector();
                let anchor_distance = to_anchor.dot(ray.direction().to_vector());
                if let Some((hit, blocker)) = self.hit(&ray) {
                    let covered = hit.distance() < anchor_distance * (1.0 - LABEL_OCCLUSION_TOLERANCE)
                        && blocker.is_some_and(|b| !within(b, label.part));
                    if covered && blocker.is_some_and(|b| opacity(b) >= 0.99) {
                        continue;
                    }
                    // A see-through part in front: the label stays, and its leader is dotted where it
                    // runs in front of the labelled part (`leader_runs_in_front`).
                    if covered && blocker.is_some_and(|b| opacity(b) >= LABEL_MIN_OPACITY) {
                        cover = Some(LabelCover { tag: label.part, depth: to_anchor.dot(to_anchor).sqrt() });
                    }
                }
            }
            screen.push(ScreenLabel { text: label.text, anchor: pixel, side: label.side, cover });
        }
        (pose.and_then(|p| p.caption), key, screen)
    }

    /// Whether a leader passing pixel `at` runs in front of the labelled part: the camera's first hit there
    /// is another part, nearer the eye than the label's anchor.
    pub fn leader_runs_in_front(&self, camera: &Camera3, size: [u32; 2], cover: &LabelCover, at: [f64; 2]) -> bool {
        let Ok(ray) = camera.ray_from_viewport(at[0], at[1], size[0], size[1]) else { return false };
        let Some((hit, first)) = self.hit(&ray) else { return false };
        let parts = self.structure.parts();
        let Some(first) = first else { return false };
        let mut current = Some(first);
        while let Some(c) = current {
            if c == cover.tag {
                return false;
            }
            current = parts[c].parent();
        }
        hit.distance() < cover.depth * (1.0 - LABEL_OCCLUSION_TOLERANCE)
    }

    fn pose(&self) -> Option<svf_core::structure_animation::Pose> {
        self.pose.clone()
    }

    /// The nearest part surface along `ray` in the picture as shown, and the part it belongs to (`None` for a
    /// particle): the cut geometry with a section, otherwise each part's authored mesh seen through its map.
    fn hit(&self, ray: &Ray3) -> Option<(RayHit3, Option<usize>)> {
        match &self.cut {
            Some((geometry, _)) => geometry.first_hit(ray).map(|h| (h, geometry.part_of_triangle(h.triangle_index()))),
            None => self.unposed.first_hit_posed(ray, &self.matrices).map(|h| (h, self.unposed.part_of_triangle(h.triangle_index()))),
        }
    }

    /// The posed geometry (cut, with a section) with its particles, and each vertex's colour and opacity.
    fn posed(&self) -> &(StructureGeometry, Vec<[f64; 4]>) {
        if let Some(cut) = &self.cut {
            return cut;
        }
        self.posed.get_or_init(|| {
            let mut geometry = match &self.pose {
                Some(pose) => self.unposed.apply_pose(pose),
                None => self.unposed.clone(),
            };
            if let Some(pose) = &self.pose {
                geometry = geometry.with_particles(&pose.particles);
            }
            let rgba = rgba_of(&geometry, &self.structure, self.pose.as_ref());
            (geometry, rgba)
        })
    }

    /// Every part's authored geometry, for the renderer's part path ([`svf_render::SceneRenderer::set_part_mesh`]).
    pub fn full_geometry(&self) -> &StructureGeometry {
        &self.full
    }

    /// This moment for the renderer's part path, or `None` with a section (the cut is drawn as one posed mesh then).
    /// Each visible part is listed with its range in [`Self::full_geometry`], its map, the colour the pose shows (if it
    /// changes the authored one) and its opacity, as the posed mesh would draw it.
    pub fn part_frame(&self) -> Option<PartFrame> {
        if self.cut.is_some() {
            return None;
        }
        let parts = self.structure.parts();
        let draws = self
            .unposed
            .ranges()
            .iter()
            .zip(&self.matrices)
            .filter_map(|(r, m)| {
                let range = *self.full_range.get(&r.part_index)?;
                let part = &parts[r.part_index];
                let posed = self.pose.as_ref().and_then(|p| p.parts.get(r.part_index));
                Some(PartDraw {
                    range,
                    matrix: *m,
                    colour: posed.and_then(|p| p.shown_colour(part.colour())),
                    opacity: posed.map_or(part.opacity(), |p| p.opacity).clamp(0.0, 1.0),
                })
            })
            .collect();
        let particles = self.pose.as_ref().and_then(|p| particle_mesh(&p.particles));
        Some(PartFrame { draws, particles })
    }

    /// `V`: apply the next named view (camera, parts shown, peel, section).
    /// Unchanged on error.
    pub fn next_view(&mut self) -> Result<String, String> {
        let count = self.structure.views().len();
        if count == 0 {
            return Err("this structure has no named views".to_owned());
        }
        let next = self.view.map_or(0, |i| (i + 1) % count);
        self.apply_view(next)
    }

    fn apply_view(&mut self, index: usize) -> Result<String, String> {
        let state = view_state(&self.structure, index);
        let camera = apply_camera_setup(&self.fitted, &state.setup)?;
        self.set_full(None, state.peeled, state.section, state.shown, Some(index))?;
        self.camera = camera;
        Ok(format!(
            "View {}/{}: {}",
            index + 1,
            self.structure.views().len(),
            self.structure.views()[index].name()
        ))
    }

    /// Relations of `part`, as sentences ("Crop opens into Gizzard").
    pub fn relation_lines(&self, part: usize) -> Vec<String> {
        let name = |i: usize| self.part_title(i);
        self.structure
            .relations_of(part)
            .map(|r| format!("{} {} {}", name(r.from()), r.kind().phrase(), name(r.to())))
            .collect()
    }

    /// The picture as one posed mesh (built on first use after a change; the part path does not need it).
    pub fn mesh(&self) -> &TriangleMesh3 {
        self.posed().0.mesh()
    }

    pub fn colours(&self) -> &[[f64; 3]] {
        self.posed().0.colours()
    }

    /// Colour and opacity per vertex of [`Self::mesh`], for the renderer.
    pub fn rgba(&self) -> &[[f64; 4]] {
        &self.posed().1
    }

    pub fn isolated(&self) -> Option<usize> {
        self.isolated
    }

    pub fn peeled(&self) -> usize {
        self.peeled
    }

    pub fn section_axis(&self) -> Option<usize> {
        self.section.map(|s| s.axis)
    }

    /// Short state text for the window title; empty when nothing is applied.
    pub fn state_text(&self) -> String {
        let mut parts = Vec::new();
        if let (Some(i), Some(duration)) = (self.timeline, self.duration()) {
            parts.push(format!(
                "{} {:.1}/{:.1}s{}",
                if self.playing { "playing" } else { "paused" },
                self.time,
                duration,
                if self.structure.timelines().len() > 1 {
                    format!(" ({})", self.structure.timelines()[i].name())
                } else {
                    String::new()
                }
            ));
        }
        if let Some(i) = self.view {
            parts.push(format!("view: {}", self.structure.views()[i].name()));
        }
        if let Some(i) = self.isolated {
            parts.push(format!("isolated: {}", self.part_title(i)));
        }
        if self.peeled > 0 {
            parts.push(format!("peeled {}/{}", self.peeled, self.structure.layers().len()));
        }
        if let Some(s) = self.section {
            parts.push(format!(
                "section {}={:.2}{}",
                AXIS_NAMES[s.axis],
                s.offset,
                if s.flipped { " (flipped)" } else { "" }
            ));
        }
        parts.join(" | ")
    }

    pub fn summary(&self) -> String {
        let with_geometry = self.structure.parts().iter().filter(|p| p.geometry().is_some()).count();
        format!(
            "Structure '{}' ({}): {} parts ({} with geometry), {} layers, {} triangles. Reference: {}",
            self.structure.name(),
            self.structure.units(),
            self.structure.parts().len(),
            with_geometry,
            self.structure.layers().len(),
            self.mesh().indices().len() / 3,
            self.structure.reference(),
        )
    }

    /// The part under the ray in the visible mesh, as a part index.
    pub fn pick(&self, ray: &Ray3) -> Option<usize> {
        self.hit(ray)?.1
    }

    /// Show only `part`. Errors if it has no geometry or is hidden by a peel;
    /// the current view is unchanged on error.
    pub fn isolate(&mut self, part: usize) -> Result<String, String> {
        let name = self.structure.parts().get(part).ok_or("unknown part")?.name().to_owned();
        if self.structure.parts()[part].geometry().is_none() {
            return Err(format!("'{name}' has no geometry of its own to isolate"));
        }
        if !self.structure.visible_parts(None, self.peeled).contains(&part) {
            return Err(format!("'{name}' is in a peeled layer; restore it first (R)"));
        }
        self.set(Some(part), self.peeled, self.section)?;
        Ok(format!("Isolated: {}", self.part_path(part)))
    }

    /// `A`: clear isolation and peeling. The section plane stays (it has its own key).
    pub fn show_all(&mut self) -> Result<String, String> {
        self.set_full(None, 0, self.section, Vec::new(), None)?;
        Ok("Showing all parts".to_owned())
    }

    /// `S`: off, transverse (plane normal along the structure axis, world y),
    /// longitudinal (world x), off. A plane set from the command line on
    /// another axis goes to off.
    pub fn cycle_section(&mut self) -> Result<String, String> {
        let next = match self.section {
            None => Some(1),
            Some(s) if s.axis == 1 => Some(0),
            Some(_) => None,
        };
        let section = next.map(|axis| SectionState {
            axis,
            offset: 0.5 * (self.bounds.0[axis] + self.bounds.1[axis]),
            flipped: false,
        });
        self.set(self.isolated, self.peeled, section)?;
        Ok(match section {
            None => "Section off".to_owned(),
            Some(s) => format!(
                "Section {} at {}={:.2}",
                if s.axis == 1 { "across the axis" } else { "along the axis" },
                AXIS_NAMES[s.axis],
                s.offset
            ),
        })
    }

    /// `[` and `]`: move the plane by `steps` of 1/50 of the extent, kept inside the bounds.
    pub fn move_section(&mut self, steps: f64) -> Result<String, String> {
        let state = self.section.ok_or("no section plane; press S first")?;
        let (low, high) = (self.bounds.0[state.axis], self.bounds.1[state.axis]);
        let offset = (state.offset + steps * (high - low) / SECTION_STEPS).clamp(low, high);
        let moved = SectionState { offset, ..state };
        self.set(self.isolated, self.peeled, Some(moved))?;
        Ok(format!("Section {}={:.2}", AXIS_NAMES[state.axis], offset))
    }

    /// `F`: keep the other side of the cut.
    pub fn flip_section(&mut self) -> Result<String, String> {
        let state = self.section.ok_or("no section plane; press S first")?;
        let flipped = SectionState { flipped: !state.flipped, ..state };
        self.set(self.isolated, self.peeled, Some(flipped))?;
        Ok(if flipped.flipped { "Section flipped" } else { "Section restored" }.to_owned())
    }

    /// `P`: remove the outermost layer still shown.
    pub fn peel(&mut self) -> Result<String, String> {
        let total = self.structure.layers().len();
        if total == 0 {
            return Err("this structure has no layers to peel".to_owned());
        }
        if self.peeled >= total {
            return Err("every layer is already peeled".to_owned());
        }
        let layer = self.structure.layers()[self.peeled].name().to_owned();
        self.set(self.isolated, self.peeled + 1, self.section)?;
        Ok(format!("Peeled layer '{layer}' ({} of {total})", self.peeled))
    }

    /// `R`: put back the layer peeled last.
    pub fn restore(&mut self) -> Result<String, String> {
        if self.peeled == 0 {
            return Err("no layer is peeled".to_owned());
        }
        let layer = self.structure.layers()[self.peeled - 1].name().to_owned();
        self.set(self.isolated, self.peeled - 1, self.section)?;
        Ok(format!("Restored layer '{layer}' ({} peeled)", self.peeled))
    }

    /// "Dicot stem > Vascular bundles > Phloem".
    pub fn part_path(&self, part: usize) -> String {
        let mut names = Vec::new();
        let mut next = Some(part);
        while let Some(i) = next {
            let Some(p) = self.structure.parts().get(i) else { break };
            names.push(p.name());
            next = p.parent();
        }
        names.reverse();
        names.join(" > ")
    }

    pub fn part_title(&self, part: usize) -> String {
        self.structure.parts().get(part).map_or_else(String::new, |p| p.name().to_owned())
    }

    pub fn part_description(&self, part: usize) -> &str {
        self.structure.parts().get(part).map_or("", |p| p.description())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use svf_core::spatial::{WorldPoint3, WorldVector3};

    const STEM: &str = include_str!("../../../fixtures/structures/dicot-stem.ron");

    /// The stem fixture without its own timelines, for tests that add their own.
    pub(super) fn plain_stem() -> String {
        let cut = STEM.find("
    // Timelines.").expect("the stem fixture marks where its timelines start");
        format!("{})", &STEM[..cut])
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn scene() -> StructureScene {
        let structure = Structure::from_ron_str(STEM).unwrap();
        StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap()
    }

    #[test]
    fn a_repeating_timeline_wraps_any_host_time_and_a_plain_one_clamps() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/items/heartbeat.item.ron");
        let config = parse_structure_args(&args(&["x", "--structure", path, "--timeline", "story"])).unwrap().unwrap();
        let mut beating = StructureScene::load(&config).expect("the heartbeat item loads");
        assert!(beating.repeats());
        let cycle = beating.duration().unwrap();
        // The beats a model has counted, times the cycle: 7.5 s into a 3 s cycle is 1.5 s.
        beating.set_cycle_time(7.5).unwrap();
        assert!((beating.time() - (7.5 - 2.0 * cycle)).abs() < 1e-9, "time {}", beating.time());
        let once = beating.pose().unwrap();
        beating.set_cycle_time(7.5 + 5.0 * cycle).unwrap();
        assert_eq!(beating.pose().unwrap(), Pose { time: beating.time(), ..once }, "the same phase shows the same picture");
        beating.set_cycle_time(4.0 * cycle).unwrap();
        assert!(beating.time() > 0.0 && beating.time() < cycle, "a whole number of cycles stays inside the cycle: {}", beating.time());
        // The stem's timeline does not repeat: the same call behaves as set_time does.
        let mut plain = scene();
        plain.load_timeline(0, 0.0).unwrap();
        assert!(!plain.repeats());
        let end = plain.duration().unwrap();
        plain.set_cycle_time(end + 50.0).unwrap();
        assert!((plain.time() - end).abs() < 1e-12);
    }

    #[test]
    fn parses_structure_flags_and_rejects_bad_ones() {
        assert_eq!(parse_structure_args(&args(&["x"])).unwrap(), None);
        let c = parse_structure_args(&args(&[
            "x", "--structure", "a.ron", "--camera-yaw", "90", "--screenshot", "o.png",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(c.path, PathBuf::from("a.ron"));
        assert_eq!(c.camera.yaw_degrees, Some(90.0));
        assert_eq!(c.screenshot, Some(PathBuf::from("o.png")));
        assert!(parse_structure_args(&args(&["x", "--structure"])).is_err());
        assert!(parse_structure_args(&args(&["x", "--structure", "a", "--structure", "b"])).is_err());
        assert!(parse_structure_args(&args(&["x", "--structure", "a", "--vtk", "b"])).is_err());
        assert!(parse_structure_args(&args(&["x", "--structure", "a", "--camera-zoom", "0"])).is_err());
        assert!(parse_structure_args(&args(&["x", "--structure", "a", "--bogus", "1"])).is_err());
    }

    #[test]
    fn pick_looking_down_the_axis_finds_the_part_at_each_radius() {
        let scene = scene();
        // Ray straight down -Y from above the top cap at a given x (z = 0).
        let pick = |x: f64| {
            let ray = Ray3::new(WorldPoint3::new(x, 50.0, 0.0), WorldVector3::new(0.0, -1.0, 0.0)).unwrap();
            scene.pick(&ray).map(|p| scene.structure.parts()[p].id().to_owned())
        };
        assert_eq!(pick(4.85).as_deref(), Some("epidermis"));
        assert_eq!(pick(4.0).as_deref(), Some("cortex"));
        // Bundle 0 is centred on angle 0: phloem 2.95..3.6 on the axis the angle is measured from.
        let ids: Vec<_> = [3.3, 2.9, 2.5].iter().map(|&x| pick(x)).collect();
        assert!(ids.iter().all(Option::is_some), "{ids:?}");
        assert_eq!(pick(0.5).as_deref(), Some("pith"));
        assert_eq!(pick(9.0), None);
    }

    #[test]
    fn isolate_then_show_all_restores_the_full_mesh() {
        let mut scene = scene();
        let full = scene.mesh().indices().len();
        let xylem = scene.structure.part_index("xylem").unwrap();
        scene.isolate(xylem).unwrap();
        assert_eq!(scene.isolated(), Some(xylem));
        assert!(scene.mesh().indices().len() < full);
        assert_eq!(scene.colours().len(), scene.mesh().vertices().len());
        // Only xylem is pickable now.
        let ray = Ray3::new(WorldPoint3::new(4.85, 50.0, 0.0), WorldVector3::new(0.0, -1.0, 0.0)).unwrap();
        assert_eq!(scene.pick(&ray), None);
        scene.show_all().unwrap();
        assert_eq!(scene.isolated(), None);
        assert_eq!(scene.mesh().indices().len(), full);
    }

    #[test]
    fn isolating_a_grouping_node_fails_and_keeps_the_view() {
        let mut scene = scene();
        let full = scene.mesh().indices().len();
        let group = scene.structure.part_index("vascular-bundles").unwrap();
        assert!(scene.isolate(group).is_err());
        assert!(scene.isolate(999).is_err());
        assert_eq!(scene.isolated(), None);
        assert_eq!(scene.mesh().indices().len(), full);
    }

    #[test]
    fn part_path_runs_from_the_root() {
        let scene = scene();
        let phloem = scene.structure.part_index("phloem").unwrap();
        assert_eq!(scene.part_path(phloem), "Dicot stem > Vascular bundles > Phloem");
    }

    fn above(scene: &StructureScene, x: f64, y: f64) -> Option<String> {
        let ray = Ray3::new(WorldPoint3::new(x, y, 0.0), WorldVector3::new(0.0, -1.0, 0.0)).unwrap();
        scene.pick(&ray).map(|p| scene.structure.parts()[p].id().to_owned())
    }

    #[test]
    fn parses_section_and_peel_flags() {
        let c = parse_structure_args(&args(&[
            "x", "--structure", "a.ron", "--section", "y=6.5", "--section-flip", "--peel", "2",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(c.view, ViewOptions { section: Some((1, 6.5)), flip: true, peel: Some(2) });
        let bad = |extra: &[&str]| {
            let mut a = vec!["x", "--structure", "a.ron"];
            a.extend_from_slice(extra);
            parse_structure_args(&args(&a)).is_err()
        };
        assert!(bad(&["--section", "w=1"]));
        assert!(bad(&["--section", "y"]));
        assert!(bad(&["--section", "y=nan"]));
        assert!(bad(&["--section-flip"]));
        assert!(bad(&["--peel", "-1"]));
        assert!(bad(&["--peel", "1", "--peel", "2"]));
    }

    #[test]
    fn section_across_the_stem_makes_the_cap_pickable_by_tissue() {
        let mut scene = scene();
        scene.cycle_section().unwrap();
        assert_eq!(scene.section_axis(), Some(1));
        // Plane at mid-length, cap faces up: a ray from above hits the cap.
        assert_eq!(above(&scene, 4.85, 50.0).as_deref(), Some("epidermis"));
        assert_eq!(above(&scene, 4.0, 50.0).as_deref(), Some("cortex"));
        assert_eq!(above(&scene, 0.5, 50.0).as_deref(), Some("pith"));
        // The cap is at y = 6, not at the top end y = 12.
        let ray = Ray3::new(WorldPoint3::new(0.5, 50.0, 0.0), WorldVector3::new(0.0, -1.0, 0.0)).unwrap();
        let hit = intersect_mesh(&ray, scene.mesh()).unwrap();
        assert!((hit.position().to_array()[1] - 6.0).abs() < 1e-6);
    }

    #[test]
    fn section_keys_cycle_move_flip_and_clamp() {
        let mut scene = scene();
        assert!(scene.move_section(1.0).is_err());
        assert!(scene.flip_section().is_err());
        scene.cycle_section().unwrap();
        scene.move_section(5.0).unwrap();
        assert!(scene.state_text().contains("section y=7.20"), "{}", scene.state_text());
        scene.flip_section().unwrap();
        assert!(scene.state_text().contains("flipped"));
        // Far beyond the end the plane clamps to the structure's bounds.
        scene.move_section(-1000.0).unwrap();
        assert!(scene.state_text().contains("section y=0.00"), "{}", scene.state_text());
        scene.cycle_section().unwrap(); // flipped y -> longitudinal x
        assert_eq!(scene.section_axis(), Some(0));
        scene.cycle_section().unwrap();
        assert_eq!(scene.section_axis(), None);
    }

    #[test]
    fn peeling_removes_layers_from_the_outside_and_restores_them() {
        let mut scene = scene();
        scene.peel().unwrap();
        assert_eq!(above(&scene, 4.85, 50.0), None, "epidermis is gone");
        assert_eq!(above(&scene, 4.0, 50.0).as_deref(), Some("cortex"));
        scene.peel().unwrap();
        scene.peel().unwrap();
        assert_eq!(above(&scene, 0.5, 50.0).as_deref(), Some("pith"));
        assert_eq!(above(&scene, 4.0, 50.0), None);
        // Peeling the last layer would leave nothing, so it is refused.
        assert!(scene.peel().unwrap_err().contains("no part"));
        assert_eq!(scene.peeled(), 3);
        scene.restore().unwrap();
        assert_eq!(scene.peeled(), 2);
        scene.show_all().unwrap();
        assert_eq!(scene.peeled(), 0);
        assert!(scene.restore().is_err());
    }

    #[test]
    fn peel_and_section_compose_and_a_failed_command_changes_nothing() {
        let mut scene = scene();
        scene.peel().unwrap();
        scene.cycle_section().unwrap();
        let triangles = scene.mesh().indices().len();
        assert_eq!(scene.state_text(), "peeled 1/4 | section y=6.00");
        // Isolating a peeled part is refused and the view stays.
        let skin = scene.structure.part_index("epidermis").unwrap();
        assert!(scene.isolate(skin).is_err());
        assert_eq!(scene.mesh().indices().len(), triangles);
        // A plane that removes everything is refused and the view stays.
        let cut = SectionState { axis: 1, offset: -5.0, flipped: false };
        assert!(scene.set(None, 0, Some(cut)).is_err());
        assert_eq!(scene.mesh().indices().len(), triangles);
        assert_eq!(scene.peeled(), 1);
    }

    #[test]
    fn initial_view_options_apply_and_bad_peel_is_rejected() {
        let structure = Structure::from_ron_str(STEM).unwrap();
        let view = ViewOptions { section: Some((0, 0.0)), flip: false, peel: Some(2) };
        let scene = StructureScene::from_structure(structure.clone(), &CameraSetup::default(), &view, None).unwrap();
        assert_eq!(scene.peeled(), 2);
        assert_eq!(scene.section_axis(), Some(0));
        let bad = ViewOptions { peel: Some(9), ..ViewOptions::default() };
        assert!(StructureScene::from_structure(structure, &CameraSetup::default(), &bad, None).is_err());
    }

    const COCKROACH: &str = include_str!("../../../fixtures/structures/cockroach.ron");

    fn cockroach(view: Option<&str>, setup: &CameraSetup, options: &ViewOptions) -> Result<StructureScene, String> {
        let structure = Structure::from_ron_str(COCKROACH).unwrap();
        StructureScene::from_structure(structure, setup, options, view)
    }

    #[test]
    fn parses_the_view_flag() {
        let c = parse_structure_args(&args(&["x", "--structure", "a.ron", "--view", "gut"])).unwrap().unwrap();
        assert_eq!(c.view_id.as_deref(), Some("gut"));
        assert_eq!(parse_structure_args(&args(&["x", "--structure", "a.ron"])).unwrap().unwrap().view_id, None);
        assert!(parse_structure_args(&args(&["x", "--structure", "a.ron", "--view"])).is_err());
        assert!(parse_structure_args(&args(&["x", "--structure", "a.ron", "--view", "a", "--view", "b"])).is_err());
    }

    #[test]
    fn a_named_view_sets_peel_camera_and_parts_and_unknown_ids_list_the_choices() {
        let none = ViewOptions::default();
        let plain = cockroach(None, &CameraSetup::default(), &none).unwrap();
        let gut = cockroach(Some("gut"), &CameraSetup::default(), &none).unwrap();
        assert_eq!(gut.peeled(), 3);
        assert!(gut.state_text().contains("view: Heart and fat body removed: the gut"), "{}", gut.state_text());
        assert_ne!(gut.camera.look_at().position(), plain.camera.look_at().position());
        assert!(gut.mesh().indices().len() < plain.mesh().indices().len());

        let only = cockroach(Some("gut-only"), &CameraSetup::default(), &none).unwrap();
        let triangles = only.mesh().indices().len() / 3;
        let ids: std::collections::HashSet<_> = (0..triangles)
            .filter_map(|t| only.posed().0.part_of_triangle(t))
            .map(|p| only.structure.parts()[p].id().to_owned())
            .collect();
        assert!(ids.contains("crop") && ids.contains("abdominal-sternites"), "{ids:?}");
        assert!(!ids.contains("heart") && !ids.contains("head-capsule") && !ids.contains("fore-femur"), "{ids:?}");

        let error = cockroach(Some("nope"), &CameraSetup::default(), &none).err().unwrap();
        assert!(error.contains("unknown view 'nope'") && error.contains("sagittal"), "{error}");
    }

    #[test]
    fn flags_override_the_views_own_values() {
        let by_view = cockroach(Some("gut"), &CameraSetup::default(), &ViewOptions::default()).unwrap();
        let peel = ViewOptions { peel: Some(1), ..ViewOptions::default() };
        assert_eq!(cockroach(Some("gut"), &CameraSetup::default(), &peel).unwrap().peeled(), 1);
        let zoom = CameraSetup { zoom_factor: Some(2.0), ..CameraSetup::default() };
        let zoomed = cockroach(Some("gut"), &zoom, &ViewOptions::default()).unwrap();
        let distance = |s: &StructureScene| {
            (s.camera.look_at().position().to_vector() - s.camera.look_at().target().to_vector()).length()
        };
        assert!((distance(&zoomed) * 2.0 - distance(&by_view)).abs() < 1e-6 * distance(&by_view));
        assert_eq!(zoomed.camera.look_at().target(), by_view.camera.look_at().target());
    }

    #[test]
    fn v_cycles_every_view_and_wraps() {
        let mut scene = cockroach(None, &CameraSetup::default(), &ViewOptions::default()).unwrap();
        let count = scene.structure.views().len();
        assert!(count >= 9);
        let mut seen = Vec::new();
        for _ in 0..count {
            scene.next_view().unwrap_or_else(|e| panic!("{e}"));
            seen.push(scene.state_text());
        }
        assert!(seen[0].contains("Whole animal from above"), "{}", seen[0]);
        assert_eq!(scene.view, Some(count - 1));
        scene.next_view().unwrap();
        assert_eq!(scene.view, Some(0), "wraps to the first view");
        // `A` leaves the view: everything shown, nothing peeled, no view named.
        scene.next_view().unwrap();
        scene.show_all().unwrap();
        assert_eq!((scene.view, scene.peeled()), (None, 0));
        assert!(!scene.state_text().contains("view:"));
    }

    #[test]
    fn peeling_works_inside_a_view_with_a_section() {
        let mut scene = cockroach(Some("sagittal"), &CameraSetup::default(), &ViewOptions::default()).unwrap();
        assert_eq!(scene.section_axis(), Some(2));
        scene.peel().unwrap();
        assert_eq!(scene.peeled(), 1);
        assert!(scene.state_text().contains("view:") && scene.state_text().contains("peeled 1/7"));
    }

    #[test]
    fn a_view_that_cannot_be_applied_changes_nothing() {
        let text = plain_stem().trim_end().trim_end_matches(')').trim_end().trim_end_matches(',').to_owned()
            + ", views: [View(id: \"up\", name: \"Straight up\", camera: Some((yaw_deg: 0.0, pitch_deg: 89.9, zoom: 1.0)))])";
        let structure = Structure::from_ron_str(&text).unwrap();
        let mut scene =
            StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap();
        let before = scene.camera;
        let error = scene.next_view().unwrap_err();
        assert!(error.contains("elevation"), "{error}");
        assert_eq!(scene.view, None);
        assert_eq!(scene.camera, before);
    }

    fn stem_with_timeline() -> StructureScene {
        let text = plain_stem().trim_end().trim_end_matches(')').trim_end().trim_end_matches(',').to_owned()
            + ", timelines: [Timeline(id: \"peel\", name: \"Skin off\", camera: Some((yaw_deg: 10.0, pitch_deg: 20.0, zoom: 1.0)), \
               scenes: [Scene(id: \"s\", beats: [\
               Beat(id: \"a\", actions: [Narrate(text: \"The whole stem\", for_s: 2.0)]), \
               Beat(id: \"b\", actions: [Hide(part: \"epidermis\"), Narrate(text: \"No skin\", for_s: 2.0)]), \
               Beat(id: \"c\", actions: [Move(part: \"pith\", by: (0.0, 3.0, 0.0), for_s: 2.0)])])])])";
        let structure = Structure::from_ron_str(&text).unwrap();
        StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap()
    }

    #[test]
    fn the_overlay_shows_the_circuit_caption_key_and_labels_on_screen() {
        let text = include_str!("../../../fixtures/structures/simple-circuit.ron");
        let structure = Structure::from_ron_str(text).unwrap();
        let mut scene =
            StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap();
        scene.next_timeline().unwrap();
        scene.set_time(30.0).unwrap();
        scene.follow_timeline_camera().unwrap();
        let size = [1600, 1200];
        let (caption, key, labels) = scene.overlay_items(&scene.camera, size);
        assert!(caption.unwrap().starts_with("Now there is a current"));
        assert_eq!(key.iter().map(|k| k.text.as_str()).collect::<Vec<_>>(), ["Electron"]);
        assert_eq!(labels.len(), 7, "{labels:?}");
        for l in &labels {
            assert!(l.anchor[0] > 0.0 && l.anchor[0] < 1600.0 && l.anchor[1] > 0.0 && l.anchor[1] < 1200.0, "{l:?}");
        }
        // The filament's anchor is inside the translucent glass: a translucent part does not hide it.
        assert!(labels.iter().any(|l| l.text == "Filament"));
    }

    /// Two balls on the z axis, seen from +z: the back one's label is anchored on its
    /// front surface, straight behind the front ball.
    fn labels_in_view(front_opacity: f64) -> Vec<ScreenLabel> {
        let ball = |id: &str, z: f64, opacity: f64| {
            format!(
                "Part(id: \"{id}\", name: \"{id}\", parent: None, description: \"d\", colour: (0.5, 0.5, 0.5), opacity: {opacity},                  geometry: Some(Ellipsoid(centre: (0.0, 0.0, {z}), radii: (1.0, 1.0, 1.0))))"
            )
        };
        let text = format!(
            "Structure(version: 1, name: \"S\", units: \"cm\", reference: \"r\", circle_segments: 24, parts: [{}, {}], layers: [],              views: [], timelines: [Timeline(id: \"t\", name: \"T\", scenes: [Scene(id: \"s\", beats: [Beat(id: \"b\", actions: [             Label(part: \"front\", at: Some((0.0, 0.0, 3.0))), Label(part: \"back\", at: Some((0.0, 0.0, -1.0))), Wait(for_s: 1.0)])])])])",
            ball("front", 2.0, front_opacity),
            ball("back", -2.0, 1.0)
        );
        let mut scene = StructureScene::from_structure(
            Structure::from_ron_str(&text).unwrap(),
            &CameraSetup::default(),
            &ViewOptions::default(),
            None,
        )
        .unwrap();
        scene.next_timeline().unwrap();
        let look = svf_core::camera::LookAtCamera::new(
            WorldPoint3::new(0.0, 0.0, 20.0),
            WorldPoint3::new(0.0, 0.0, 0.0),
            WorldVector3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
        let projection = svf_core::camera::PerspectiveProjection::new(0.8, 1.0, 0.1, 100.0).unwrap();
        let camera = Camera3::new(look, svf_core::camera::Projection3::Perspective(projection));
        let mut labels = scene.overlay_items(&camera, [400, 400]).2;
        labels.sort_by(|a, b| a.text.cmp(&b.text));
        labels
    }

    fn labels_seen_past(front_opacity: f64) -> Vec<String> {
        labels_in_view(front_opacity).into_iter().map(|l| l.text).collect()
    }

    #[test]
    fn a_label_behind_an_opaque_part_is_dropped_but_behind_a_translucent_one_it_stays_marked_covered() {
        assert_eq!(labels_seen_past(1.0), ["front"], "the opaque front ball hides the back ball's anchor");
        let seen = labels_in_view(0.4);
        assert_eq!(seen.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["back", "front"]);
        assert!(seen[0].cover.is_some(), "the back label is covered, so its leader is dotted over the front ball");
        assert!(seen[1].cover.is_none(), "the front label is visible, so its leader stays solid");
    }

    #[test]
    fn parses_timeline_flags() {
        let c = parse_structure_args(&args(&["x", "--structure", "a.ron", "--timeline", "t", "--at", "2.5"]))
            .unwrap()
            .unwrap();
        assert_eq!((c.timeline_id.as_deref(), c.at_s), (Some("t"), Some(2.5)));
        let bad = |extra: &[&str]| {
            let mut a = vec!["x", "--structure", "a.ron"];
            a.extend_from_slice(extra);
            parse_structure_args(&args(&a)).is_err()
        };
        assert!(bad(&["--at", "-1"]));
        assert!(bad(&["--at", "nan"]));
        assert!(bad(&["--at", "1", "--at", "2"]));
        assert!(bad(&["--timeline"]));
    }

    #[test]
    fn scrubbing_a_timeline_hides_poses_and_restores_the_picture() {
        let mut scene = stem_with_timeline();
        assert!(!scene.has_timeline_loaded());
        assert!(scene.set_time(1.0).is_err());
        scene.next_timeline().unwrap();
        assert_eq!(scene.duration(), Some(6.0));
        let whole = scene.mesh().clone();
        assert_eq!(above(&scene, 4.85, 50.0).as_deref(), Some("epidermis"));
        // The caption is drawn in the picture (overlay), not in the title.
        let caption = |scene: &StructureScene| scene.overlay_items(&scene.camera, [800, 600]).0.unwrap_or_default();
        assert!(scene.state_text().contains("paused 0.0/6.0s") && !scene.state_text().contains("The whole stem"));
        assert!(caption(&scene).contains("The whole stem"));

        scene.set_time(3.0).unwrap();
        assert_eq!(above(&scene, 4.85, 50.0), None, "the skin is hidden at 3 s");
        assert!(caption(&scene).contains("No skin"), "{}", caption(&scene));

        // Moving the pith lifts it by half its travel at 5 s.
        scene.set_time(5.0).unwrap();
        let ray = Ray3::new(WorldPoint3::new(0.5, 50.0, 0.0), WorldVector3::new(0.0, -1.0, 0.0)).unwrap();
        let lifted = intersect_mesh(&ray, scene.mesh()).unwrap().position().to_array()[1];
        scene.set_time(4.0).unwrap();
        let before = intersect_mesh(&ray, scene.mesh()).unwrap().position().to_array()[1];
        assert!((lifted - before - 1.5).abs() < 1e-6, "{before} {lifted}");

        // Back at 0 the picture is the original one again.
        scene.set_time(0.0).unwrap();
        assert_eq!(scene.mesh(), &whole);
    }

    #[test]
    fn beats_are_stepped_and_a_timeline_camera_is_reported() {
        let mut scene = stem_with_timeline();
        scene.next_timeline().unwrap();
        assert_eq!(scene.beat_time(true), Some(2.0));
        scene.set_time(2.0).unwrap();
        assert_eq!(scene.beat_time(true), Some(4.0));
        assert_eq!(scene.beat_time(false), Some(0.0));
        scene.set_time(6.0).unwrap();
        assert_eq!(scene.beat_time(true), Some(6.0));
        assert_eq!(scene.beat_time(false), Some(4.0));
        assert!(scene.timeline_camera().unwrap().is_some());
        // Unknown timelines are refused with the choices.
        assert!(scene.timeline_position("nope").unwrap_err().contains("peel"));
    }

    #[test]
    fn a_scene_without_timelines_refuses_them() {
        let structure = Structure::from_ron_str(&plain_stem()).unwrap();
        let mut plain =
            StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap();
        assert!(!plain.has_timelines());
        assert!(plain.next_timeline().is_err());
        assert_eq!(plain.timeline_camera().unwrap(), None);
    }

    #[test]
    fn a_faded_part_becomes_translucent_and_then_leaves_the_scene() {
        let text = plain_stem().trim_end().trim_end_matches(')').trim_end().trim_end_matches(',').to_owned()
            + ", timelines: [Timeline(id: \"f\", name: \"Fade\", scenes: [Scene(id: \"s\", beats: [\
               Beat(id: \"b\", actions: [Fade(part: \"epidermis\", to: 0.0, for_s: 4.0)])])])])";
        let structure = Structure::from_ron_str(&text).unwrap();
        let mut scene =
            StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap();
        let skin = scene.structure.part_index("epidermis").unwrap();
        let alpha_of_skin = |scene: &StructureScene| {
            let triangle = (0..scene.mesh().indices().len() / 3)
                .find(|&t| scene.posed().0.part_of_triangle(t) == Some(skin))?;
            Some(scene.rgba()[scene.mesh().indices()[triangle * 3] as usize][3])
        };
        assert_eq!(scene.rgba().len(), scene.mesh().vertices().len());
        assert_eq!(alpha_of_skin(&scene), Some(1.0));
        scene.next_timeline().unwrap();
        scene.set_time(2.0).unwrap();
        assert_eq!(alpha_of_skin(&scene), Some(0.5));
        assert_eq!(above(&scene, 4.85, 50.0).as_deref(), Some("epidermis"), "still pickable while translucent");
        // Fully faded: the part is not built, so it is neither drawn nor pickable.
        scene.set_time(4.0).unwrap();
        assert_eq!(alpha_of_skin(&scene), None);
        assert_eq!(above(&scene, 4.85, 50.0), None);
        scene.set_time(0.0).unwrap();
        assert_eq!(alpha_of_skin(&scene), Some(1.0));
    }

    #[test]
    fn relations_are_listed_as_sentences() {
        let scene = cockroach(None, &CameraSetup::default(), &ViewOptions::default()).unwrap();
        let crop = scene.structure.part_index("crop").unwrap();
        assert_eq!(scene.relation_lines(crop), ["Oesophagus opens into Crop", "Crop opens into Gizzard"]);
        let root = scene.structure.part_index("cockroach").unwrap();
        assert!(scene.relation_lines(root).is_empty());
    }
}

#[cfg(test)]
mod particle_scene_tests {
    use super::*;

    const BEAKER: &str = include_str!("../../../fixtures/structures/diffusion-beaker.ron");

    fn scene() -> StructureScene {
        let structure = Structure::from_ron_str(BEAKER).unwrap();
        StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap()
    }

    #[test]
    fn particles_are_drawn_while_a_timeline_runs_and_are_not_parts() {
        let mut scene = scene();
        let beaker_triangles = scene.mesh().indices().len() / 3;
        scene.next_timeline().unwrap();
        scene.set_time(1.0).unwrap();
        assert_eq!(scene.mesh().indices().len() / 3, beaker_triangles, "no dye yet");
        scene.set_time(10.0).unwrap();
        assert_eq!(scene.mesh().indices().len() / 3, beaker_triangles + 150 * 20);
        assert_eq!(scene.colours().len(), scene.mesh().vertices().len());
        // A particle triangle belongs to no part, so a pick on it reports nothing.
        let last = scene.mesh().indices().len() / 3 - 1;
        assert_eq!(scene.posed().0.part_of_triangle(last), None);
        // Scrubbing back removes them again.
        scene.set_time(0.0).unwrap();
        assert_eq!(scene.mesh().indices().len() / 3, beaker_triangles);
    }

    /// The part path draws what the posed mesh draws: each visible part's authored vertices moved by its map land on
    /// the posed vertices, with the posed colour and opacity; hidden parts are left out; particles come separately.
    #[test]
    fn the_part_frame_draws_what_the_posed_mesh_draws() {
        let text = super::tests::plain_stem().trim_end().trim_end_matches(')').trim_end().trim_end_matches(',').to_owned()
            + ", timelines: [Timeline(id: \"t\", name: \"T\", scenes: [Scene(id: \"s\", beats: [               Beat(id: \"a\", actions: [Move(part: \"pith\", by: (0.0, 3.0, 1.0), for_s: 2.0), Turn(part: \"cortex\", axis: (0.0, 0.0, 1.0), deg: 30.0, about: Some((1.0, 0.0, 0.0)), for_s: 2.0),                  Grow(part: \"cortex\", to: 1.3, for_s: 2.0), Fade(part: \"epidermis\", to: 0.4, for_s: 2.0), Highlight(part: \"pith\"),                  Flow(id: \"dots\", count: 4, path: [(0.0, 0.0, 0.0), (0.0, 40.0, 0.0)], speed: 10.0, lateral: 0.1, seed: 1, particle_radius: 0.5, colour: (0.2, 0.4, 1.0), for_s: 2.0)]),                Beat(id: \"b\", actions: [Hide(part: \"pith\"), Narrate(text: \"Gone\", for_s: 1.0)])])])])";
        let structure = Structure::from_ron_str(&text).unwrap();
        let mut scene = StructureScene::from_structure(structure, &CameraSetup::default(), &ViewOptions::default(), None).unwrap();
        scene.next_timeline().unwrap();
        for time in [0.0, 1.0, 2.0, 2.5] {
            scene.set_time(time).unwrap();
            let frame = scene.part_frame().expect("no section, so the part path draws");
            let full = scene.full_geometry();
            let (posed, rgba) = scene.posed();
            let idx = full.mesh().indices();
            for draw in &frame.draws {
                let fr = full.ranges()[draw.range];
                let pr = posed.ranges().iter().find(|r| r.part_index == fr.part_index).expect("a drawn part is in the posed mesh");
                assert_eq!(fr.triangle_count, pr.triangle_count);
                for k in 0..fr.triangle_count * 3 {
                    let authored = full.mesh().vertices()[idx[fr.first_triangle * 3 + k] as usize].to_array();
                    let target = posed.mesh().indices()[pr.first_triangle * 3 + k] as usize;
                    let want = posed.mesh().vertices()[target].to_array();
                    let got = svf_core::structure_animation::apply_matrix(&draw.matrix, authored);
                    assert!((0..3).all(|a| (want[a] - got[a]).abs() < 1e-9), "at {time}: {want:?} vs {got:?}");
                    let colour = draw.colour.unwrap_or(full.colours()[idx[fr.first_triangle * 3 + k] as usize]);
                    assert_eq!(colour, posed.colours()[target], "at {time}");
                    assert_eq!(draw.opacity, rgba[target][3], "at {time}");
                }
            }
            // Every posed part is drawn, and nothing else.
            assert_eq!(frame.draws.len(), posed.ranges().len(), "at {time}");
            let part_triangles: usize = posed.ranges().iter().map(|r| r.triangle_count).sum();
            let particle_triangles = frame.particles.as_ref().map_or(0, |(m, _)| m.indices().len() / 3);
            assert_eq!(part_triangles + particle_triangles, posed.mesh().indices().len() / 3, "at {time}");
        }
        // Mid-way: the highlight is a colour, the fade an opacity below 1, and the dots are particles.
        scene.set_time(1.0).unwrap();
        let frame = scene.part_frame().unwrap();
        let pith = scene.structure.part_index("pith").unwrap();
        let skin = scene.structure.part_index("epidermis").unwrap();
        let of = |part: usize| frame.draws.iter().find(|d| scene.full_geometry().ranges()[d.range].part_index == part).unwrap();
        assert!(of(pith).colour.is_some());
        assert!((of(skin).opacity - 0.7).abs() < 1e-9);
        assert!(frame.particles.is_some());
        // After the hide, the pith is not drawn.
        scene.set_time(2.5).unwrap();
        assert!(scene.part_frame().unwrap().draws.iter().all(|d| scene.full_geometry().ranges()[d.range].part_index != pith));
        // A section is drawn as one cut mesh instead.
        scene.cycle_section().unwrap();
        assert!(scene.part_frame().is_none());
    }
}
