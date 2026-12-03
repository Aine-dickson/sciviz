#![forbid(unsafe_code)]
//! Minimal scientific geometry renderer for the native Explorer.
//!
//! Scientific coordinates and camera mathematics remain in svf-core at f64
//! precision. This crate converts the combined camera matrix to f32 only when
//! preparing the GPU uniform buffer.

use std::{error::Error, fmt, mem::size_of, num::NonZeroU64, sync::Arc};

use bytemuck::{Pod, Zeroable};

pub use wgpu;
pub mod overlay;
pub mod pace;
mod overlay_gpu;
mod parts;
mod upscale;
use svf_core::{
    boundary_axial_glyphs::BoundaryAxialGlyphSet3,
    camera::{Camera3, LookAtCamera, PerspectiveProjection, Projection3},
    geometry::TriangleMesh3,
    spatial::{WorldPoint3, WorldVector3},
    vector_glyphs::VectorGlyphSet3,
};
use wgpu::{CurrentSurfaceTexture, Surface, SurfaceConfiguration, util::DeviceExt};
#[cfg(feature = "winit")]
use winit::{dpi::PhysicalSize, window::Window};

const GRID_EXTENT: i32 = 10;
const GRID_COLOR: [f32; 3] = [0.19, 0.22, 0.28];
const X_AXIS_COLOR: [f32; 3] = [0.95, 0.25, 0.22];
const Y_AXIS_COLOR: [f32; 3] = [0.28, 0.88, 0.38];
const Z_AXIS_COLOR: [f32; 3] = [0.25, 0.52, 0.98];
const VECTOR_GLYPH_COLOR: [f32; 3] = [0.98, 0.72, 0.20];
/// Fixed bright cyan for boundary axial glyphs; independent of any scalar mapping.
const AXIAL_GLYPH_COLOR: [f32; 3] = [0.0, 0.95, 1.0];

/// Errors raised while initializing or using the rendering infrastructure.
#[derive(Debug)]
pub enum RenderError {
    SurfaceCreation(String),
    AdapterRequest(String),
    DeviceRequest(String),
    CameraConfiguration(String),
    UnsupportedSurface,
    SurfaceValidation,
    MeshConversion,
    MeshBufferSizeChanged,
    VectorGlyphConversion,
    IsosurfaceConversion,
    InvalidCameraUniform,
    UnsupportedCaptureFormat(String),
    CaptureFailed(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SurfaceCreation(message) => write!(f, "could not create GPU surface: {message}"),
            Self::AdapterRequest(message) => {
                write!(f, "could not find a compatible GPU adapter: {message}")
            }
            Self::DeviceRequest(message) => write!(f, "could not create GPU device: {message}"),
            Self::CameraConfiguration(message) => {
                write!(f, "could not configure reference camera: {message}")
            }
            Self::UnsupportedSurface => write!(
                f,
                "the selected adapter does not support this window surface"
            ),
            Self::SurfaceValidation => write!(f, "wgpu reported a surface validation failure"),
            Self::MeshConversion => write!(
                f,
                "scientific mesh cannot be represented by the renderer's f32 vertex/index format"
            ),
            Self::MeshBufferSizeChanged => write!(
                f,
                "updated scientific mesh must preserve the existing vertex and index counts"
            ),
            Self::VectorGlyphConversion => write!(
                f,
                "vector glyph geometry cannot be represented by the renderer's f32 line-vertex format"
            ),
            Self::IsosurfaceConversion => write!(
                f,
                "mapped isosurface cannot be represented by the renderer's f32 mesh format"
            ),
            Self::InvalidCameraUniform => write!(
                f,
                "camera view-projection matrix cannot be represented by the renderer's f32 uniform format"
            ),
            Self::UnsupportedCaptureFormat(format) => write!(
                f,
                "cannot capture frames from the surface format {format}; expected an 8-bit RGBA or BGRA format"
            ),
            Self::CaptureFailed(message) => write!(f, "frame capture failed: {message}"),
        }
    }
}

impl Error for RenderError {}

/// One captured frame: tightly packed RGBA8, row 0 at the top, alpha 255.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    position: [f32; 3],
    color: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MeshVertex {
    position: [f32; 3],
    color: [f32; 4],
    /// Unit surface normal, or zero when unknown (the shader then falls back
    /// to the per-triangle normal). See `with_smooth_normals`.
    normal: [f32; 3],
}

/// A vertex of the part path: as [`MeshVertex`], with the index of its part's entry in the part table.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PartVertex {
    position: [f32; 3],
    color: [f32; 4],
    normal: [f32; 3],
    part: u32,
}

/// One part's look for a frame of the part path (see [`SceneRenderer::set_part_frame`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PartDraw {
    /// Which of the ranges given to [`SceneRenderer::set_part_mesh`] this is.
    pub range: usize,
    /// Where the part's authored vertices go: a 3x4 affine map, as rows.
    pub matrix: [[f64; 4]; 3],
    /// A colour (sRGB display values, 0 to 1) that replaces the part's own, or `None` to keep it.
    pub colour: Option<[f64; 3]>,
    /// 0 to 1; below 1 the part is drawn see-through, sorted with the other see-through triangles.
    pub opacity: f64,
}

/// The GPU side of the part path: the authored mesh, uploaded once, and what each frame draws of it.
const DEFAULT_SORT_TOLERANCE: f32 = 0.01;

struct PartMode {
    vertex_buffer: wgpu::Buffer,
    /// Every triangle of the authored mesh in order; opaque parts are drawn as runs of it.
    index_buffer: wgpu::Buffer,
    /// The same indices on the CPU, to build the sorted see-through list.
    indices: Vec<[u32; 3]>,
    /// What the see-through sort reuses each frame, and the sorted triangles it leaves for the upload.
    sort_scratch: parts::SortScratch,
    sorted: Vec<[u32; 3]>,
    /// `(first triangle, triangle count)` of each range.
    ranges: Vec<(u32, u32)>,
    /// Each triangle's centroid in the authored mesh.
    centroids: Vec<[f32; 3]>,
    table: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// This frame's parts: per range its packed state, or `None` when it is not drawn.
    states: Vec<Option<parts::PartGpu>>,
    opaque_runs: Vec<(u32, u32)>,
    /// The see-through ranges in triangle order, with their packed state, as last sorted.
    translucent_ranges: Vec<usize>,
    translucent_buffer: wgpu::Buffer,
    translucent_count: u32,
    particles: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    sort_pending: bool,
    /// The set of see-through parts or an opacity changed: the order must be redone, whatever the tolerance.
    must_sort: bool,
    /// The eye and the see-through parts' placement (rows and opacity) at the last sort, to measure drift against.
    sorted_eye: [f32; 3],
    sorted_states: Vec<Option<([[f32; 4]; 3], f32)>>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    // Four columns, matching WGSL mat4x4 column-major storage.
    view_projection: [[f32; 4]; 4],
    // Camera position (xyz) and the headlight switch (w: 1.0 on, 0.0 off).
    eye_shading: [f32; 4],
}

impl CameraUniform {
    fn from_camera(camera: &Camera3, shaded: bool) -> Self {
        let columns = camera.view_projection_matrix().to_cols_array_2d();
        let eye = camera.look_at().position().to_array();
        Self {
            view_projection: columns.map(|column| column.map(|value| value as f32)),
            eye_shading: [
                eye[0] as f32,
                eye[1] as f32,
                eye[2] as f32,
                if shaded { 1.0 } else { 0.0 },
            ],
        }
    }

    fn is_finite(&self) -> bool {
        self.view_projection.iter().flatten().all(|value| value.is_finite())
            && self.eye_shading.iter().all(|value| value.is_finite())
    }
}

/// Where a renderer draws.
///
/// A window (the Explorer), or a texture the renderer owns on a device and queue the **host** supplies (another program
/// that already has wgpu, such as Rux, which then shows the texture itself). Both give the same picture.
pub enum Host {
    #[cfg(feature = "winit")]
    Window(Arc<Window>),
    Offscreen(OffscreenHost),
}

/// A host's own GPU device, the size to draw at and the colour format of the texture drawn.
///
/// The device and queue must come from the **same wgpu version** as this crate (see the workspace `Cargo.toml`).
pub struct OffscreenHost {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
}

impl OffscreenHost {
    /// A device of our own with no window, for tools, tests and hosts without wgpu of their own.
    ///
    /// # Errors
    /// No usable GPU adapter, or the device could not be made.
    pub async fn headless(width: u32, height: u32, format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: default_backends(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .map_err(|error| RenderError::AdapterRequest(error.to_string()))?;
        let (device, queue) = adapter
            .request_device(&device_descriptor(&adapter))
            .await
            .map_err(|error| RenderError::DeviceRequest(error.to_string()))?;
        tracing_adapter_info(&adapter);
        Ok(Self { device, queue, width, height, format })
    }
}

#[cfg(feature = "winit")]
impl From<Arc<Window>> for Host {
    fn from(window: Arc<Window>) -> Self {
        Self::Window(window)
    }
}

impl From<OffscreenHost> for Host {
    fn from(host: OffscreenHost) -> Self {
        Self::Offscreen(host)
    }
}

/// What to ask the adapter for: its defaults, except on the WebGL2 path, which has no compute stage and lower limits.
fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    if adapter.get_info().backend == wgpu::Backend::Gl {
        wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..wgpu::DeviceDescriptor::default()
        }
    } else {
        wgpu::DeviceDescriptor::default()
    }
}

/// The backends tried: the browser's on the web, the platform's own elsewhere.
fn default_backends() -> wgpu::Backends {
    if cfg!(target_arch = "wasm32") {
        wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL
    } else {
        wgpu::Backends::VULKAN | wgpu::Backends::DX12 | wgpu::Backends::METAL
    }
}

enum Target {
    #[cfg(feature = "winit")]
    Window { instance: wgpu::Instance, window: Arc<Window>, surface: Surface<'static>, srgb_view: bool },
    /// The texture drawn into, which the host reads (`SceneRenderer::offscreen_texture`).
    Offscreen { texture: wgpu::Texture },
}

/// Configure the surface; with `srgb_view` the surface keeps the plain format and allows the sRGB one as a view.
#[cfg(feature = "winit")]
fn configure_surface(surface: &Surface<'_>, device: &wgpu::Device, config: &SurfaceConfiguration, srgb_view: bool) {
    if srgb_view {
        let mut raw = config.clone();
        raw.format = config.format.remove_srgb_suffix();
        raw.view_formats = vec![config.format];
        surface.configure(device, &raw);
    } else {
        surface.configure(device, config);
    }
}

fn offscreen_texture(device: &wgpu::Device, width: u32, height: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("svf-offscreen-colour"),
        size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// What `new_with_mesh_data` needs from the host, whichever it is.
struct Gpu {
    adapter: Option<wgpu::Adapter>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: SurfaceConfiguration,
    target: Target,
}

async fn create_gpu(host: Host) -> Result<Gpu, RenderError> {
    match host {
        #[cfg(feature = "winit")]
        Host::Window(window) => {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: default_backends(),
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let surface = instance
                .create_surface(window.clone())
                .map_err(|error| RenderError::SurfaceCreation(error.to_string()))?;
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                })
                .await
                .map_err(|error| RenderError::AdapterRequest(error.to_string()))?;
            let (device, queue) = adapter
                .request_device(&device_descriptor(&adapter))
                .await
                .map_err(|error| RenderError::DeviceRequest(error.to_string()))?;
            let size = window.inner_size();
            let mut config = surface
                .get_default_config(&adapter, size.width.max(1), size.height.max(1))
                .ok_or(RenderError::UnsupportedSurface)?;
            // The shaders and the clear colour assume an sRGB target, as every desktop surface offers. A browser canvas
            // offers only the plain format, so draw through an sRGB view of it: the picture is then the same everywhere.
            let mut srgb_view = false;
            if !config.format.is_srgb() {
                let caps = surface.get_capabilities(&adapter);
                if let Some(srgb) = caps.formats.iter().copied().find(|f| f.is_srgb()) {
                    config.format = srgb;
                } else if adapter.get_info().backend != wgpu::Backend::Gl {
                    let srgb = config.format.add_srgb_suffix();
                    if srgb != config.format {
                        config.format = srgb;
                        srgb_view = true;
                    }
                }
            }
            configure_surface(&surface, &device, &config, srgb_view);
            Ok(Gpu {
                adapter: Some(adapter),
                device,
                queue,
                config,
                target: Target::Window { instance, window, surface, srgb_view },
            })
        }
        Host::Offscreen(h) => {
            let (width, height) = (h.width.max(1), h.height.max(1));
            let config = SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                format: h.format,
                width,
                height,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: vec![],
            };
            let texture = offscreen_texture(&h.device, width, height, h.format);
            Ok(Gpu { adapter: None, device: h.device, queue: h.queue, config, target: Target::Offscreen { texture } })
        }
    }
}

/// Owns the native surface (or an offscreen texture) and renders indexed scientific meshes with reference axes/grid.
pub struct SceneRenderer {
    target: Target,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: SurfaceConfiguration,
    camera: Camera3,
    /// Camera headlight on the mesh surface; see `docs/surface-headlight.md`.
    shaded: bool,
    camera_uniform_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    vertex_count: u32,
    mesh_vertex_buffer: wgpu::Buffer,
    mesh_index_buffer: wgpu::Buffer,
    vector_vertex_buffer: wgpu::Buffer,
    vector_vertex_count: u32,
    mesh_vertex_count: u32,
    /// Number of indices of the opaque triangles in `mesh_index_buffer`.
    mesh_index_count: u32,
    /// Alpha-blended, depth-tested, no depth write; see `docs/opacity.md`.
    translucent_pipeline: wgpu::RenderPipeline,
    translucent_index_buffer: wgpu::Buffer,
    translucent_index_count: u32,
    /// Kept on the CPU so the translucent triangles can be sorted again when the camera moves.
    cpu_vertices: Vec<MeshVertex>,
    translucent_triangles: Vec<[u32; 3]>,
    /// The translucent order is stale: it is redone once, just before drawing, however many camera or mesh changes came first.
    sort_pending: bool,
    _depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    /// Labels, key and caption drawn over the scene; see `docs/labels.md`.
    overlay: overlay_gpu::OverlayRenderer,
    part_bind_group_layout: wgpu::BindGroupLayout,
    part_pipeline: wgpu::RenderPipeline,
    part_translucent_pipeline: wgpu::RenderPipeline,
    /// When set, the structure is drawn by the part path instead of the whole-mesh buffers.
    part: Option<PartMode>,
    /// How far the eye or a see-through part may drift from the last sort before the order is redone, as a fraction
    /// of the eye's distance from its target. 0 sorts on every change; see [`Self::set_sort_tolerance`].
    sort_tolerance: f32,
    /// The fraction of the frame the scene is drawn at before it is enlarged; 1.0 draws the frame directly.
    render_scale: f32,
    /// Whether the next frame may order its see-through triangles; see [`Self::set_sort_allowed`].
    sort_allowed: bool,
    /// The next frame's sort ignores the drift tolerance; see [`Self::set_sort_exact`].
    sort_exact: bool,
    upscaler: upscale::Upscaler,
    /// The texture the scaled scene is drawn into, made when first needed and again after a resize.
    scale_target: Option<upscale::ScaleTarget>,
}

impl SceneRenderer {
    /// Replace the 2D overlay (labels, key, caption) drawn over the scene. Its
    /// pixel coordinates are for `overlay.size`; build it for the size you draw at.
    pub fn set_overlay(&mut self, overlay: &overlay::Overlay, kit: &overlay::TextKit) {
        self.overlay.set(&self.device, &self.queue, overlay, kit);
    }

    /// The window surface size in physical pixels.
    #[must_use]
    pub const fn surface_size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    /// The f64 camera state used for both rendering and CPU-side picking.
    #[must_use]
    pub const fn camera(&self) -> &Camera3 {
        &self.camera
    }

    /// Replaces the camera used by rendering and CPU-side picking.
    ///
    /// The camera's aspect ratio is replaced by the surface's, so a camera
    /// fitted for another window shape (a named view, a timeline camera) draws
    /// the scene as the overlay projects it. The GPU uniform is validated and
    /// written before the stored camera is replaced, so an unrepresentable
    /// matrix cannot leave the two out of sync.
    pub fn set_camera(&mut self, camera: Camera3) -> Result<(), RenderError> {
        let camera = with_surface_aspect(camera, self.config.width, self.config.height)?;
        let uniform = CameraUniform::from_camera(&camera, self.shaded);
        if !uniform.is_finite() {
            return Err(RenderError::InvalidCameraUniform);
        }
        self.queue.write_buffer(
            &self.camera_uniform_buffer,
            0,
            bytemuck::bytes_of(&uniform),
        );
        self.camera = camera;
        self.sort_pending = true;
        if let Some(part) = self.part.as_mut() {
            part.sort_pending = true;
        }
        Ok(())
    }

    /// Writes the translucent triangles into their index buffer, farthest from
    /// the camera first, so nearer ones blend over farther ones.
    fn sort_translucent(&self) {
        if self.translucent_triangles.is_empty() {
            return;
        }
        let eye = self.camera.look_at().position().to_array();
        let eye = [eye[0] as f32, eye[1] as f32, eye[2] as f32];
        let sorted = sort_translucent_indices(&self.cpu_vertices, &self.translucent_triangles, eye);
        self.queue
            .write_buffer(&self.translucent_index_buffer, 0, bytemuck::cast_slice(&sorted));
    }

    /// Sets how far the eye or a see-through part may drift from the last sort before the part path orders its
    /// see-through triangles again, as a fraction of the eye's distance from its target (default 1 %). Triangles that
    /// swap places inside that drift are nearly as far from the eye as each other, so the picture is unchanged to the
    /// eye; the saving is a 300,000-triangle sort per frame on a slow orbit or a slow animation. `0.0` sorts on every
    /// change. A changed set of see-through parts, or a changed opacity, always sorts.
    pub fn set_sort_tolerance(&mut self, fraction: f32) {
        self.sort_tolerance = if fraction.is_finite() { fraction.max(0.0) } else { DEFAULT_SORT_TOLERANCE };
        self.sort_pending = true;
        if let Some(part) = self.part.as_mut() {
            part.must_sort = true;
            part.sort_pending = true;
        }
    }

    /// Draws the scene at `scale` of the frame's size (0.25 to 1.0) and enlarges it, while the overlay (labels, key,
    /// caption) stays at full size. For a computer too slow to draw every pixel of a moving picture; `pace::Governor`
    /// chooses the scale, and a host sets 1.0 for the frame it draws once the picture stands still. At 1.0 nothing
    /// changes: the scene is drawn straight into the frame. The enlarging texture is kept once made (one frame-sized
    /// colour texture), and made again after a resize.
    pub fn set_render_scale(&mut self, scale: f32) {
        self.render_scale = if scale.is_finite() { scale.clamp(0.25, 1.0) } else { 1.0 };
    }

    /// Whether the next frame may order its see-through triangles (default true). A host short of time says false for
    /// the frames of a moving picture (`pace::Governor::sort_allowed`): the frame is drawn with the order of the last
    /// sort, which is a little stale and errs only among triangles nearly as far from the eye as each other, and the
    /// order stays due, so the first frame that is allowed to sort does. A screenshot always sorts.
    pub fn set_sort_allowed(&mut self, allowed: bool) {
        self.sort_allowed = allowed;
    }

    /// Makes the next frames' sort ignore the drift tolerance (default false): any change since the last sort redoes it.
    /// A host sets this for a picture that stands still, so what a student studies has the exact order, not one up to the
    /// tolerance stale. Nothing is sorted if nothing changed.
    pub fn set_sort_exact(&mut self, exact: bool) {
        self.sort_exact = exact;
    }

    /// The scale set by [`Self::set_render_scale`].
    #[must_use]
    pub const fn render_scale(&self) -> f32 {
        self.render_scale
    }

    /// Whether the camera headlight shades the mesh surface.
    #[must_use]
    pub const fn shaded(&self) -> bool {
        self.shaded
    }

    /// Switches the camera headlight on or off. Lines are never shaded.
    pub fn set_shaded(&mut self, shaded: bool) {
        self.shaded = shaded;
        let uniform = CameraUniform::from_camera(&self.camera, self.shaded);
        self.queue
            .write_buffer(&self.camera_uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    /// Initialize wgpu and create the reference-scene pipeline.
    pub async fn new(host: impl Into<Host>, mesh: &TriangleMesh3) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_mesh(mesh)?;
        // Flat on purpose: `update_mesh` needs the vertex count to stay fixed.
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, Vec::new(), true, false).await
    }

    /// Initialize the renderer with a mesh whose vertices carry authored
    /// display colours (sRGB, 0 to 1), such as a structure's parts. The
    /// headlight starts on: colour is categorical, not a measured value.
    pub async fn new_with_coloured_mesh(
        host: impl Into<Host>,
        mesh: &TriangleMesh3,
        colours: &[[f64; 3]],
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_coloured_mesh(mesh, colours)?;
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, Vec::new(), true, true).await
    }

    /// Like [`Self::new_with_coloured_mesh`], with an opacity per vertex
    /// (0 to 1; below 1 the triangle is drawn translucent after the opaque ones).
    pub async fn new_with_coloured_mesh_rgba(
        host: impl Into<Host>,
        mesh: &TriangleMesh3,
        colours: &[[f64; 4]],
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_coloured_mesh_rgba(mesh, colours)?;
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, Vec::new(), true, true).await
    }

    /// Initialize the renderer with a mesh and prepared vector glyphs from svf-core.
    pub async fn new_with_vector_glyphs(
        host: impl Into<Host>,
        mesh: &TriangleMesh3,
        glyphs: &VectorGlyphSet3,
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_mesh(mesh)?;
        let vector_vertices = convert_vector_glyphs(glyphs)?;
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, vector_vertices, true, true).await
    }

    /// Initialize the renderer with a scalar-mapped surface and prepared vector glyphs.
    pub async fn new_with_mapped_surface_and_vectors(
        host: impl Into<Host>,
        surface: &svf_core::scalar_visualization::MappedSurface3,
        glyphs: &VectorGlyphSet3,
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_mapped_surface(surface)?;
        let vector_vertices = convert_vector_glyphs(glyphs)?;
        // Colour encodes a value here, so the headlight starts off.
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, vector_vertices, false, true).await
    }

    /// Initialize the renderer with a surface (optionally scalar-mapped) and
    /// the thinned boundary axial glyphs from svf-core. The full surface is
    /// always drawn; glyph endpoints are the exact core endpoints cast to f32.
    pub async fn new_with_axial_glyphs(
        host: impl Into<Host>,
        mesh: &TriangleMesh3,
        mapped: Option<&svf_core::scalar_visualization::MappedSurface3>,
        glyphs: &BoundaryAxialGlyphSet3,
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = match mapped {
            Some(surface) => convert_mapped_surface(surface)?,
            None => convert_mesh(mesh)?,
        };
        let vector_vertices = convert_axial_glyphs(glyphs)?;
        // Shade a plain surface; keep a scalar-mapped one unshaded so colour stays true.
        Self::new_with_mesh_data(
            host.into(),
            mesh_vertices,
            mesh_indices,
            vector_vertices,
            mapped.is_none(),
            true,
        )
        .await
    }

    /// Initialize the renderer with a scalar-mapped surface produced by svf-core.
    pub async fn new_with_mapped_surface(
        host: impl Into<Host>,
        surface: &svf_core::scalar_visualization::MappedSurface3,
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_mapped_surface(surface)?;
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, Vec::new(), false, true).await
    }

    /// Initialize the renderer with a provenance-preserving mapped isosurface.
    pub async fn new_with_mapped_isosurface(
        host: impl Into<Host>,
        surface: &svf_core::isosurface_field_transfer::MappedIsosurface3,
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_mapped_isosurface(surface)?;
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, Vec::new(), false, true).await
    }

    /// Initialize a mapped isosurface with a depth-tested overlay of unique mesh edges.
    pub async fn new_with_mapped_isosurface_and_edges(
        host: impl Into<Host>,
        surface: &svf_core::isosurface_field_transfer::MappedIsosurface3,
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = convert_mapped_isosurface(surface)?;
        let edge_vertices = convert_isosurface_edges(surface)?;
        Self::new_with_mesh_data(host.into(), mesh_vertices, mesh_indices, edge_vertices, false, true).await
    }

    async fn new_with_mesh_data(
        host: Host,
        mesh_vertices: Vec<MeshVertex>,
        mesh_indices: Vec<u32>,
        vector_vertices: Vec<LineVertex>,
        shaded: bool,
        smooth: bool,
    ) -> Result<Self, RenderError> {
        let (mesh_vertices, mesh_indices) = if smooth && shaded {
            with_smooth_normals(&mesh_vertices, &mesh_indices)
        } else {
            (mesh_vertices, mesh_indices)
        };
        let Gpu { adapter, device, queue, config, target } = create_gpu(host).await?;
        let (depth_texture, depth_view) = create_depth_target(&device, config.width, config.height);

        let aspect_ratio = config.width as f64 / config.height as f64;
        let camera = reference_camera(aspect_ratio)?;
        let camera_uniform = CameraUniform::from_camera(&camera, shaded);

        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("svf-camera-bind-group-layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(size_of::<CameraUniform>() as u64),
                    },
                    count: None,
                }],
            });

        let camera_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-camera-uniform-buffer"),
            contents: bytemuck::bytes_of(&camera_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("svf-camera-bind-group"),
            layout: &camera_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_uniform_buffer.as_entire_binding(),
            }],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("svf-reference-lines-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("line.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("svf-reference-lines-pipeline-layout"),
            bind_group_layouts: &[Some(&camera_bind_group_layout)],
            immediate_size: 0,
        });

        const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<LineVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        };
        let vertex_buffers = [vertex_layout];
        let color_targets = [Some(wgpu::ColorTargetState {
            format: config.format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("svf-reference-lines-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &vertex_buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(line_depth_state()),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &color_targets,
            }),
            multiview_mask: None,
            cache: None,
        });

        let vertices = reference_geometry();
        let vertex_count = vertices.len() as u32;
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-reference-lines-vertex-buffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("svf-indexed-mesh-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mesh.wgsl").into()),
        });
        const MESH_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x3];
        let mesh_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<MeshVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &MESH_ATTRIBUTES,
        };
        let mesh_buffers = [mesh_layout];
        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("svf-indexed-triangle-mesh-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &mesh_buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(mesh_depth_state()),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &color_targets,
            }),
            multiview_mask: None,
            cache: None,
        });

        let translucent_targets = [Some(wgpu::ColorTargetState {
            format: config.format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let translucent_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("svf-translucent-triangle-mesh-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &mesh_buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            // Tested against the opaque depth but never written, so translucent
            // triangles do not hide each other; their order does the work.
            depth_stencil: Some(line_depth_state()),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &translucent_targets,
            }),
            multiview_mask: None,
            cache: None,
        });

        // The part path: the same fragment shader, a vertex shader that moves each vertex by its part's map.
        let part_bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("svf-part-table-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(size_of::<parts::PartGpu>() as u64),
                },
                count: None,
            }],
        });
        let part_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("svf-part-pipeline-layout"),
            bind_group_layouts: &[Some(&camera_bind_group_layout), Some(&part_bind_group_layout)],
            immediate_size: 0,
        });
        let part_source = format!("{}\n{}", include_str!("mesh.wgsl"), include_str!("mesh_parts.wgsl"));
        let part_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("svf-part-mesh-shader"),
            source: wgpu::ShaderSource::Wgsl(part_source.into()),
        });
        const PART_ATTRIBUTES: [wgpu::VertexAttribute; 4] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x3, 3 => Uint32];
        let part_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<PartVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &PART_ATTRIBUTES,
        };
        let part_buffers = [part_layout];
        let part_pipeline_for = |label: &str, depth: wgpu::DepthStencilState, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&part_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &part_shader,
                    entry_point: Some("vs_parts"),
                    compilation_options: Default::default(),
                    buffers: &part_buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(depth),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &part_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let part_pipeline = part_pipeline_for("svf-part-mesh-pipeline", mesh_depth_state(), &color_targets);
        let part_translucent_pipeline = part_pipeline_for("svf-part-translucent-pipeline", line_depth_state(), &translucent_targets);

        let mesh_vertex_count =
            u32::try_from(mesh_vertices.len()).map_err(|_| RenderError::MeshConversion)?;
        let mesh_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-scientific-mesh-vertex-buffer"),
            contents: bytemuck::cast_slice(&mesh_vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let index_sets = build_index_sets(&device, &mesh_vertices, &mesh_indices)?;
        let vector_vertex_count =
            u32::try_from(vector_vertices.len()).map_err(|_| RenderError::VectorGlyphConversion)?;
        let vector_vertex_buffer = if vector_vertices.is_empty() {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("svf-vector-glyph-vertex-buffer"),
                size: size_of::<LineVertex>() as u64,
                usage: wgpu::BufferUsages::VERTEX,
                mapped_at_creation: false,
            })
        } else {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("svf-vector-glyph-vertex-buffer"),
                contents: bytemuck::cast_slice(&vector_vertices),
                usage: wgpu::BufferUsages::VERTEX,
            })
        };

        if let Some(adapter) = &adapter {
            tracing_adapter_info(adapter);
        }
        let overlay = overlay_gpu::OverlayRenderer::new(&device, config.format, DEPTH_FORMAT);
        let upscaler = upscale::Upscaler::new(&device, config.format);

        let renderer = Self {
            target,
            device,
            queue,
            config,
            camera,
            shaded,
            camera_uniform_buffer,
            camera_bind_group,
            pipeline,
            mesh_pipeline,
            vertex_buffer,
            vertex_count,
            mesh_vertex_buffer,
            mesh_index_buffer: index_sets.opaque_buffer,
            vector_vertex_buffer,
            vector_vertex_count,
            mesh_vertex_count,
            mesh_index_count: index_sets.opaque_count,
            translucent_pipeline,
            translucent_index_buffer: index_sets.translucent_buffer,
            translucent_index_count: index_sets.translucent_count,
            cpu_vertices: mesh_vertices,
            translucent_triangles: index_sets.translucent_triangles,
            sort_pending: true,
            sort_tolerance: DEFAULT_SORT_TOLERANCE,
            render_scale: 1.0,
            sort_allowed: true,
            sort_exact: false,
            upscaler,
            scale_target: None,
            _depth_texture: depth_texture,
            depth_view,
            overlay,
            part_bind_group_layout,
            part_pipeline,
            part_translucent_pipeline,
            part: None,
        };
        Ok(renderer)
    }

    /// Update scientific mesh buffers without recreating the renderer.
    ///
    /// The replacement mesh must preserve the existing vertex and index
    /// counts so the allocated GPU buffers remain large enough. Both vertex
    /// positions and indices are updated; pipelines, camera, reference
    /// geometry, and depth resources remain untouched.
    pub fn update_mesh(&mut self, mesh: &TriangleMesh3) -> Result<(), RenderError> {
        let (vertices, indices) = convert_mesh(mesh)?;
        let vertex_count =
            u32::try_from(vertices.len()).map_err(|_| RenderError::MeshConversion)?;
        let index_count = u32::try_from(indices.len()).map_err(|_| RenderError::MeshConversion)?;

        if vertex_count != self.mesh_vertex_count
            || index_count != self.mesh_index_count
            || self.translucent_index_count != 0
        {
            return Err(RenderError::MeshBufferSizeChanged);
        }
        self.cpu_vertices = vertices.clone();

        self.queue
            .write_buffer(&self.mesh_vertex_buffer, 0, bytemuck::cast_slice(&vertices));
        self.queue
            .write_buffer(&self.mesh_index_buffer, 0, bytemuck::cast_slice(&indices));
        Ok(())
    }

    /// Replace the mesh with a coloured one of any size (for example a
    /// different visible subset of a structure). Unlike [`Self::update_mesh`]
    /// this reallocates the vertex and index buffers. The mesh must not be
    /// empty. On error the previous mesh stays in place.
    pub fn replace_coloured_mesh(
        &mut self,
        mesh: &TriangleMesh3,
        colours: &[[f64; 3]],
    ) -> Result<(), RenderError> {
        let rgba: Vec<[f64; 4]> = colours.iter().map(|c| [c[0], c[1], c[2], 1.0]).collect();
        self.replace_coloured_mesh_rgba(mesh, &rgba)
    }

    /// Like [`Self::replace_coloured_mesh`], with an opacity per vertex. A
    /// triangle is translucent when its first vertex has opacity below 1 (all
    /// vertices of a part share one). On error the previous mesh stays.
    pub fn replace_coloured_mesh_rgba(
        &mut self,
        mesh: &TriangleMesh3,
        colours: &[[f64; 4]],
    ) -> Result<(), RenderError> {
        let (vertices, indices) = convert_coloured_mesh_rgba(mesh, colours)?;
        let (vertices, indices) = with_smooth_normals(&vertices, &indices);
        if vertices.is_empty() || indices.is_empty() {
            return Err(RenderError::MeshConversion);
        }
        let vertex_count =
            u32::try_from(vertices.len()).map_err(|_| RenderError::MeshConversion)?;
        let index_sets = build_index_sets(&self.device, &vertices, &indices)?;
        self.mesh_vertex_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-scientific-mesh-vertex-buffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        self.mesh_index_buffer = index_sets.opaque_buffer;
        self.mesh_index_count = index_sets.opaque_count;
        self.translucent_index_buffer = index_sets.translucent_buffer;
        self.translucent_index_count = index_sets.translucent_count;
        self.translucent_triangles = index_sets.translucent_triangles;
        self.cpu_vertices = vertices;
        self.mesh_vertex_count = vertex_count;
        self.sort_pending = true;
        self.part = None;
        Ok(())
    }

    /// Start the part path with a structure's authored mesh: `colours` are sRGB display values per vertex and
    /// `ranges` the `(first triangle, triangle count)` of each part. Smooth normals are worked out once, here. Nothing
    /// is drawn until [`Self::set_part_frame`] says which parts show and where. A later
    /// [`Self::replace_coloured_mesh_rgba`] leaves the part path. On error nothing changes.
    pub fn set_part_mesh(&mut self, mesh: &TriangleMesh3, colours: &[[f64; 3]], ranges: &[(usize, usize)]) -> Result<(), RenderError> {
        let triangles = mesh.indices().len() / 3;
        if ranges.iter().any(|&(first, count)| first + count > triangles) {
            return Err(RenderError::MeshConversion);
        }
        let opaque: Vec<[f64; 4]> = colours.iter().map(|c| [c[0], c[1], c[2], 1.0]).collect();
        let (vertices, indices) = convert_coloured_mesh_rgba(mesh, &opaque)?;
        // The part of each source vertex, from the ranges (a vertex used by no range keeps the particle slot).
        let mut part_of = vec![u32::try_from(ranges.len()).map_err(|_| RenderError::MeshConversion)?; vertices.len()];
        for (k, &(first, count)) in ranges.iter().enumerate() {
            for &i in &indices[first * 3..(first + count) * 3] {
                part_of[i as usize] = k as u32;
            }
        }
        let (smooth, smooth_indices) = with_smooth_normals_tracked(&vertices, &indices);
        let part_vertices: Vec<PartVertex> = smooth
            .iter()
            .map(|(v, source)| PartVertex { position: v.position, color: v.color, normal: v.normal, part: part_of[*source] })
            .collect();
        if part_vertices.is_empty() || smooth_indices.is_empty() {
            return Err(RenderError::MeshConversion);
        }
        let centroids: Vec<[f32; 3]> = smooth_indices
            .chunks_exact(3)
            .map(|t| {
                let mut c = [0.0f32; 3];
                for &i in t {
                    for axis in 0..3 {
                        c[axis] += part_vertices[i as usize].position[axis] / 3.0;
                    }
                }
                c
            })
            .collect();
        let vertex_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-part-vertex-buffer"),
            contents: bytemuck::cast_slice(&part_vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-part-index-buffer"),
            contents: bytemuck::cast_slice(&smooth_indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let translucent_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("svf-part-translucent-index-buffer"),
            size: (smooth_indices.len() * size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let table_entries = vec![parts::PartGpu::IDENTITY; ranges.len() + 1];
        let table = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("svf-part-table"),
            contents: bytemuck::cast_slice(&table_entries),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("svf-part-table-bind-group"),
            layout: &self.part_bind_group_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: table.as_entire_binding() }],
        });
        let ranges = ranges
            .iter()
            .map(|&(first, count)| Ok((u32::try_from(first).map_err(|_| RenderError::MeshConversion)?, u32::try_from(count).map_err(|_| RenderError::MeshConversion)?)))
            .collect::<Result<Vec<_>, RenderError>>()?;
        self.part = Some(PartMode {
            vertex_buffer,
            index_buffer,
            indices: smooth_indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect(),
            sort_scratch: parts::SortScratch::default(),
            sorted: Vec::new(),
            states: vec![None; ranges.len()],
            ranges,
            centroids,
            table,
            bind_group,
            opaque_runs: Vec::new(),
            translucent_ranges: Vec::new(),
            translucent_buffer,
            translucent_count: 0,
            particles: None,
            sort_pending: true,
            must_sort: true,
            sorted_eye: [0.0; 3],
            sorted_states: Vec::new(),
        });
        Ok(())
    }

    /// Whether the part path is drawing (see [`Self::set_part_mesh`]).
    #[must_use]
    pub const fn part_path(&self) -> bool {
        self.part.is_some()
    }

    /// One frame of the part path: the parts to draw (any range not listed is hidden) and the particles, a mesh with
    /// one sRGB colour per vertex drawn opaque after the parts. Only the small part table is written; the see-through
    /// triangles are sorted again before the next draw only if a see-through part moved, changed or the camera moved.
    pub fn set_part_frame(&mut self, draws: &[PartDraw], particles: Option<(&TriangleMesh3, &[[f64; 3]])>) -> Result<(), RenderError> {
        let Some(part) = self.part.as_mut() else { return Err(RenderError::MeshConversion) };
        let slot = part.ranges.len() as u32;
        let mut states: Vec<Option<parts::PartGpu>> = vec![None; part.ranges.len()];
        for d in draws {
            if d.range >= part.ranges.len() || d.matrix.iter().flatten().any(|v| !v.is_finite()) || !(0.0..=1.0).contains(&d.opacity) {
                return Err(RenderError::MeshConversion);
            }
            let colour = d.colour.map(|c| c.map(srgb_to_linear));
            states[d.range] = Some(parts::PartGpu::new(&d.matrix, colour, d.opacity));
        }
        let see_through = |s: &Option<parts::PartGpu>| s.is_some_and(|g| g.opacity[0] < 1.0);
        let translucent: Vec<usize> = (0..states.len()).filter(|&k| see_through(&states[k])).collect();
        // Sort again only when what the sort reads changed: which ranges are see-through, or how they are placed.
        let moved = translucent != part.translucent_ranges || translucent.iter().any(|&k| states[k].map(|g| (g.rows, g.opacity)) != part.states[k].map(|g| (g.rows, g.opacity)));
        let opaque: Vec<(u32, u32)> = (0..states.len()).filter(|&k| states[k].is_some() && !see_through(&states[k])).map(|k| part.ranges[k]).collect();
        let set_changed = translucent != part.translucent_ranges || translucent.iter().any(|&k| states[k].map(|g| g.opacity) != part.states[k].map(|g| g.opacity));
        part.opaque_runs = parts::index_runs(&opaque);
        part.translucent_ranges = translucent;
        if moved {
            part.sort_pending = true;
            if set_changed {
                part.must_sort = true;
            }
        }
        let mut table: Vec<parts::PartGpu> = states.iter().map(|s| s.unwrap_or(parts::PartGpu::IDENTITY)).collect();
        table.push(parts::PartGpu::IDENTITY);
        self.queue.write_buffer(&part.table, 0, bytemuck::cast_slice(&table));
        part.states = states;
        part.particles = match particles {
            None => None,
            Some((mesh, colours)) => {
                let rgba: Vec<[f64; 4]> = colours.iter().map(|c| [c[0], c[1], c[2], 1.0]).collect();
                let (vertices, indices) = convert_coloured_mesh_rgba(mesh, &rgba)?;
                let (vertices, indices) = with_smooth_normals(&vertices, &indices);
                if indices.is_empty() {
                    None
                } else {
                    let vertices: Vec<PartVertex> = vertices.iter().map(|v| PartVertex { position: v.position, color: v.color, normal: v.normal, part: slot }).collect();
                    let vb = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("svf-particle-vertex-buffer"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                    let ib = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("svf-particle-index-buffer"),
                        contents: bytemuck::cast_slice(&indices),
                        usage: wgpu::BufferUsages::INDEX,
                    });
                    Some((vb, ib, u32::try_from(indices.len()).map_err(|_| RenderError::MeshConversion)?))
                }
            }
        };
        Ok(())
    }

    /// Order the see-through triangles for a frame, unless the host has not allowed it (the order then stays due).
    fn sort_for_draw(&mut self, allowed: bool) {
        if self.part.is_some() {
            self.sort_pending = false;
        } else if allowed && std::mem::take(&mut self.sort_pending) {
            self.sort_translucent();
        }
        self.sort_part_translucent(allowed);
    }

    /// Order the part path's see-through triangles farthest from the eye first, if anything they depend on changed.
    fn sort_part_translucent(&mut self, allowed: bool) {
        let eye = self.camera.look_at().position().to_array();
        let eye = [eye[0] as f32, eye[1] as f32, eye[2] as f32];
        let tolerance = if self.sort_exact { 0.0 } else { self.sort_tolerance };
        let reach = (self.camera.look_at().position() - self.camera.look_at().target()).length() as f32;
        let Some(part) = self.part.as_mut() else { return };
        if !allowed || !std::mem::take(&mut part.sort_pending) {
            return;
        }
        let now: Vec<Option<([[f32; 4]; 3], f32)>> = part.states.iter().map(|s| s.map(|g| (g.rows, g.opacity[0]))).collect();
        if !std::mem::take(&mut part.must_sort) && !sort_drifted(tolerance, reach, eye, part.sorted_eye, &part.translucent_ranges, &now, &part.sorted_states) {
            return;
        }
        part.sorted_eye = eye;
        part.sorted_states = now;
        let mut ranges: Vec<(u32, u32)> = Vec::with_capacity(part.translucent_ranges.len());
        let mut rows: Vec<[[f32; 4]; 3]> = Vec::with_capacity(part.translucent_ranges.len());
        for &k in &part.translucent_ranges {
            let Some(state) = part.states[k] else { continue };
            ranges.push(part.ranges[k]);
            rows.push(state.rows);
        }
        parts::order_translucent(&mut part.sort_scratch, &ranges, &rows, &part.centroids, &part.indices, eye, &mut part.sorted);
        part.translucent_count = (part.sorted.len() * 3) as u32;
        if !part.sorted.is_empty() {
            self.queue.write_buffer(&part.translucent_buffer, 0, bytemuck::cast_slice(&part.sorted));
        }
    }

    /// Reconfigure the surface and camera projection after a non-zero resize.
    ///
    /// Only the camera aspect ratio changes; world-space reference geometry
    /// and scientific coordinates remain untouched.
    #[cfg(feature = "winit")]
    pub fn resize(&mut self, size: PhysicalSize<u32>) -> Result<(), RenderError> {
        self.resize_to(size.width, size.height)
    }

    /// [`Self::resize`] without a window type: the new size in pixels. An offscreen renderer makes a new texture, so
    /// the host must ask for [`Self::offscreen_texture`] again.
    pub fn resize_to(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        if width == 0 || height == 0 {
            return Ok(());
        }

        let aspect_ratio = width as f64 / height as f64;
        let projection = (*self.camera.projection())
            .with_aspect_ratio(aspect_ratio)
            .map_err(|error| RenderError::CameraConfiguration(error.to_string()))?;
        self.camera = Camera3::new(*self.camera.look_at(), projection);

        let camera_uniform = CameraUniform::from_camera(&self.camera, self.shaded);
        self.queue.write_buffer(
            &self.camera_uniform_buffer,
            0,
            bytemuck::bytes_of(&camera_uniform),
        );

        self.config.width = width;
        self.config.height = height;
        match &mut self.target {
            #[cfg(feature = "winit")]
            Target::Window { surface, srgb_view, .. } => configure_surface(surface, &self.device, &self.config, *srgb_view),
            Target::Offscreen { texture } => {
                *texture = offscreen_texture(&self.device, width, height, self.config.format);
            }
        }
        self.scale_target = None;
        let (depth_texture, depth_view) =
            create_depth_target(&self.device, width, height);
        self._depth_texture = depth_texture;
        self.depth_view = depth_view;
        Ok(())
    }

    /// Draw the reference grid and axes, then present the frame.
    pub fn render(&mut self) -> Result<(), RenderError> {
        self.sort_for_draw(self.sort_allowed);
        self.prepare_scale_target();
        match &self.target {
            #[cfg(feature = "winit")]
            Target::Window { surface, window, srgb_view, .. } => {
                let frame = match surface.get_current_texture() {
                    CurrentSurfaceTexture::Success(frame) | CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    CurrentSurfaceTexture::Occluded | CurrentSurfaceTexture::Timeout => return Ok(()),
                    CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => {
                        self.reconfigure_surface();
                        return Ok(());
                    }
                    CurrentSurfaceTexture::Validation => return Err(RenderError::SurfaceValidation),
                };
                let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: srgb_view.then_some(self.config.format),
                    ..wgpu::TextureViewDescriptor::default()
                });
                self.draw_to(&view);
                window.pre_present_notify();
                frame.present();
            }
            Target::Offscreen { texture } => {
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                self.draw_to(&view);
            }
        }
        Ok(())
    }

    /// Draw the scene into a texture view the **host** owns (any size equal to the renderer's, in the renderer's colour
    /// format). For a host that already composes its own frame.
    pub fn render_into(&mut self, view: &wgpu::TextureView) {
        self.sort_for_draw(self.sort_allowed);
        self.prepare_scale_target();
        self.draw_to(view);
    }

    /// The texture an offscreen renderer draws into, or `None` for a window. The host reads or composes it.
    #[must_use]
    pub fn offscreen_texture(&self) -> Option<&wgpu::Texture> {
        match &self.target {
            Target::Offscreen { texture } => Some(texture),
            #[cfg(feature = "winit")]
            Target::Window { .. } => None,
        }
    }

    /// The device and queue, for a host that needs to share them.
    #[must_use]
    pub fn device_and_queue(&self) -> (&wgpu::Device, &wgpu::Queue) {
        (&self.device, &self.queue)
    }

    fn draw_to(&self, view: &wgpu::TextureView) {
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("svf-reference-frame-encoder"),
        });
        self.encode_frame(&mut encoder, view, &self.depth_view, self.scale_target.as_ref());
        self.queue.submit([encoder.finish()]);
    }

    /// Make the enlarging texture if the scale needs it and the frame has a new size.
    fn prepare_scale_target(&mut self) {
        let size = [self.config.width, self.config.height];
        if self.render_scale < 1.0 && self.scale_target.as_ref().is_none_or(|target| target.size != size) {
            self.scale_target = Some(self.upscaler.target(&self.device, self.config.format, size));
        }
    }

    /// One frame into `final_view`: straight, or, at a scale below 1.0 with a `scale_target` of the frame's size, the
    /// scene at that fraction of the size, enlarged, then the overlay at full size on top.
    fn encode_frame(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        final_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        scale_target: Option<&upscale::ScaleTarget>,
    ) {
        let Some(target) = scale_target.filter(|_| self.render_scale < 1.0) else {
            self.encode_scene(encoder, final_view, depth_view, None);
            return;
        };
        let picture = upscale::scaled_size(target.size, self.render_scale);
        self.encode_scene(encoder, &target.view, depth_view, Some(picture));
        self.upscaler.encode(&self.queue, encoder, target, picture, final_view);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("svf-overlay-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: final_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.overlay.draw(&mut pass);
    }

    /// Record the scene pass into `encoder`. Shared by the window frame and the offscreen capture, so both draw exactly
    /// the same thing. With `picture` (a size in pixels) the scene is drawn into that top-left part of the target and
    /// the overlay is left out, for the scaled path, which draws it after enlarging.
    fn encode_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        picture: Option<[u32; 2]>,
    ) {
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("svf-reference-lines-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.025,
                            g: 0.035,
                            b: 0.055,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some([width, height]) = picture {
                pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, width, height);
            }

            // Draw opaque mesh first so it establishes depth. Reference lines
            // follow with depth testing but without writing depth, allowing
            // visible grid/axes to appear over the surface only where nearer.
            // With no opaque triangles (every part see-through and nothing else showing) the index buffer is
            // empty, and wgpu refuses a slice of an empty buffer: skip the draw, and the bindings with it.
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            if let Some(part) = self.part.as_ref() {
                // The part path, in the same order: opaque parts in triangle order, then the particles.
                pass.set_pipeline(&self.part_pipeline);
                pass.set_bind_group(1, &part.bind_group, &[]);
                if !part.opaque_runs.is_empty() {
                    pass.set_vertex_buffer(0, part.vertex_buffer.slice(..));
                    pass.set_index_buffer(part.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    for &(first, count) in &part.opaque_runs {
                        pass.draw_indexed(first..first + count, 0, 0..1);
                    }
                }
                if let Some((vb, ib, count)) = part.particles.as_ref() {
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..*count, 0, 0..1);
                }
            } else if self.mesh_index_count > 0 {
                pass.set_pipeline(&self.mesh_pipeline);
                pass.set_vertex_buffer(0, self.mesh_vertex_buffer.slice(..));
                pass.set_index_buffer(self.mesh_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh_index_count, 0, 0..1);
            }

            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            pass.draw(0..self.vertex_count, 0..1);

            pass.set_vertex_buffer(0, self.vector_vertex_buffer.slice(..));
            pass.draw(0..self.vector_vertex_count, 0..1);

            // Translucent triangles last, farthest first, over everything opaque
            // (including the reference lines, which they should tint).
            if let Some(part) = self.part.as_ref() {
                if part.translucent_count > 0 {
                    pass.set_pipeline(&self.part_translucent_pipeline);
                    pass.set_bind_group(1, &part.bind_group, &[]);
                    pass.set_vertex_buffer(0, part.vertex_buffer.slice(..));
                    pass.set_index_buffer(part.translucent_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..part.translucent_count, 0, 0..1);
                }
            } else if self.translucent_index_count > 0 {
                pass.set_pipeline(&self.translucent_pipeline);
                pass.set_vertex_buffer(0, self.mesh_vertex_buffer.slice(..));
                pass.set_index_buffer(
                    self.translucent_index_buffer.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                pass.draw_indexed(0..self.translucent_index_count, 0, 0..1);
            }

            // The 2D overlay over everything, with no depth test.
            if picture.is_none() {
                self.overlay.draw(&mut pass);
            }
        }
    }

    /// Render one frame offscreen at `width` x `height` and return it as
    /// tightly packed RGBA8 bytes (alpha forced to 255).
    ///
    /// The frame uses the same pipelines, geometry and look-at as the window;
    /// only the aspect ratio follows the requested size. Bytes are kept in the
    /// surface's colour encoding, i.e. as they would appear in the window.
    pub fn capture_rgba8(&mut self, width: u32, height: u32) -> Result<CapturedImage, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::CaptureFailed("capture size must be non-zero".to_owned()));
        }
        let limit = self.device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(RenderError::CaptureFailed(format!(
                "capture size {width}x{height} exceeds the GPU texture limit {limit}"
            )));
        }
        self.sort_for_draw(true);
        let swap_channels = match self.config.format {
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            other => return Err(RenderError::UnsupportedCaptureFormat(format!("{other:?}"))),
        };

        // Same look-at and projection as the window, at the capture aspect.
        let projection = (*self.camera.projection())
            .with_aspect_ratio(width as f64 / height as f64)
            .map_err(|error| RenderError::CameraConfiguration(error.to_string()))?;
        let capture_camera = Camera3::new(*self.camera.look_at(), projection);
        let uniform = CameraUniform::from_camera(&capture_camera, self.shaded);
        self.queue.write_buffer(&self.camera_uniform_buffer, 0, bytemuck::bytes_of(&uniform));

        let color_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("svf-capture-color-target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (_depth_texture, depth_view) = create_depth_target(&self.device, width, height);

        let unpadded_row = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_row = unpadded_row.div_ceil(align) * align;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("svf-capture-readback"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("svf-capture-encoder"),
        });
        let scale_target = (self.render_scale < 1.0).then(|| self.upscaler.target(&self.device, self.config.format, [width, height]));
        self.encode_frame(&mut encoder, &color_view, &depth_view, scale_target.as_ref());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);

        let (sender, receiver) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| RenderError::CaptureFailed(format!("GPU wait failed: {error}")))?;
        receiver
            .recv()
            .map_err(|_| RenderError::CaptureFailed("readback callback never ran".to_owned()))?
            .map_err(|error| RenderError::CaptureFailed(format!("could not map readback buffer: {error}")))?;

        let mut rgba = Vec::with_capacity(unpadded_row as usize * height as usize);
        {
            let mapped = readback.slice(..).get_mapped_range();
            for row in mapped.chunks(padded_row as usize).take(height as usize) {
                for pixel in row[..unpadded_row as usize].chunks_exact(4) {
                    if swap_channels {
                        rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
                    } else {
                        rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
                    }
                }
            }
        }
        readback.unmap();

        // Restore the window's camera uniform.
        let window_uniform = CameraUniform::from_camera(&self.camera, self.shaded);
        self.queue.write_buffer(&self.camera_uniform_buffer, 0, bytemuck::bytes_of(&window_uniform));

        Ok(CapturedImage { width, height, rgba })
    }

    #[cfg(feature = "winit")]
    fn reconfigure_surface(&mut self) {
        if let Target::Window { instance, window, surface, srgb_view } = &mut self.target {
            if let Ok(fresh) = instance.create_surface(window.clone()) {
                *surface = fresh;
                configure_surface(surface, &self.device, &self.config, *srgb_view);
            }
        }
    }
}

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

fn line_depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::LessEqual),
        stencil: Default::default(),
        bias: Default::default(),
    }
}

fn mesh_depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: Default::default(),
        bias: Default::default(),
    }
}

fn create_depth_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("svf-scene-depth-target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn convert_mesh(mesh: &TriangleMesh3) -> Result<(Vec<MeshVertex>, Vec<u32>), RenderError> {
    let vertices = mesh
        .vertices()
        .iter()
        .map(|point| {
            let p = point.to_array();
            let position = [p[0] as f32, p[1] as f32, p[2] as f32];
            if !position.iter().all(|v| v.is_finite()) {
                return Err(RenderError::MeshConversion);
            }
            Ok(MeshVertex {
                position,
                color: [0.18, 0.62, 0.88, 1.0],
                normal: [0.0; 3],
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((vertices, mesh.indices().to_vec()))
}

/// Corners whose faces differ by more than this angle keep a sharp edge.
const CREASE_ANGLE_DEGREES: f32 = 40.0;

/// Gives every vertex a smooth normal and returns the vertex and index lists to
/// draw. A vertex is split into one copy per group of incident faces that lie
/// within the crease angle of the group's first face, so a sphere shades
/// smoothly while a box keeps its edges. Face orientation is ignored (winding
/// may be inconsistent; the shader is two-sided), and zero-area faces are left
/// out of every average. A vertex with no usable face keeps a zero normal.
/// Colour and position are copied, so per-vertex colour and opacity survive.
fn with_smooth_normals(vertices: &[MeshVertex], indices: &[u32]) -> (Vec<MeshVertex>, Vec<u32>) {
    let (out, new_indices) = with_smooth_normals_tracked(vertices, indices);
    (out.into_iter().map(|(v, _)| v).collect(), new_indices)
}

/// As [`with_smooth_normals`], with the source vertex each output vertex is a copy of.
fn with_smooth_normals_tracked(vertices: &[MeshVertex], indices: &[u32]) -> (Vec<(MeshVertex, usize)>, Vec<u32>) {
    let triangle_count = indices.len() / 3;
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // Area-weighted (unnormalised) and unit face normals; None for degenerate faces.
    let mut weighted: Vec<Option<[f32; 3]>> = Vec::with_capacity(triangle_count);
    let mut unit: Vec<[f32; 3]> = Vec::with_capacity(triangle_count);
    for t in indices.chunks_exact(3) {
        let (a, b, c) = (
            vertices[t[0] as usize].position,
            vertices[t[1] as usize].position,
            vertices[t[2] as usize].position,
        );
        let n = cross(sub(b, a), sub(c, a));
        let length = dot(n, n).sqrt();
        if length > 0.0 && length.is_finite() {
            weighted.push(Some(n));
            unit.push([n[0] / length, n[1] / length, n[2] / length]);
        } else {
            weighted.push(None);
            unit.push([0.0; 3]);
        }
    }
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); vertices.len()];
    for (face, t) in indices.chunks_exact(3).enumerate() {
        for &v in t {
            incident[v as usize].push(face);
        }
    }
    let crease_cos = CREASE_ANGLE_DEGREES.to_radians().cos();
    let mut out: Vec<(MeshVertex, usize)> = Vec::with_capacity(vertices.len());
    // First copy of vertex v is its original slot; later copies are appended.
    let mut copy_of: Vec<Vec<(usize, u32)>> = vec![Vec::new(); vertices.len()]; // (cluster, new index)
    let mut new_indices = vec![0u32; indices.len()];
    for (v, vertex) in vertices.iter().enumerate() {
        // Greedy clusters: (reference unit normal, summed normal).
        let mut clusters: Vec<([f32; 3], [f32; 3])> = Vec::new();
        let mut face_cluster: Vec<(usize, usize)> = Vec::new();
        for &face in &incident[v] {
            let Some(w) = weighted[face] else { continue };
            let reference = unit[face];
            let found = clusters.iter().position(|(r, _)| dot(*r, reference).abs() >= crease_cos);
            let k = found.unwrap_or_else(|| {
                clusters.push((reference, [0.0; 3]));
                clusters.len() - 1
            });
            // Flip to agree with the cluster's reference so winding does not matter.
            let sign = if dot(clusters[k].0, reference) < 0.0 { -1.0 } else { 1.0 };
            for axis in 0..3 {
                clusters[k].1[axis] += sign * w[axis];
            }
            face_cluster.push((face, k));
        }
        let make = |sum: [f32; 3]| {
            let length = dot(sum, sum).sqrt();
            let normal = if length > 0.0 && length.is_finite() {
                [sum[0] / length, sum[1] / length, sum[2] / length]
            } else {
                [0.0; 3]
            };
            (MeshVertex { normal, ..*vertex }, v)
        };
        if clusters.is_empty() {
            copy_of[v].push((0, out.len() as u32));
            out.push(make([0.0; 3]));
        } else {
            for (k, (_, sum)) in clusters.iter().enumerate() {
                copy_of[v].push((k, out.len() as u32));
                out.push(make(*sum));
            }
        }
        for (face, k) in face_cluster {
            let slot = copy_of[v].iter().find(|(c, _)| *c == k).map(|(_, i)| *i).unwrap_or(0);
            for corner in 0..3 {
                if indices[face * 3 + corner] as usize == v {
                    new_indices[face * 3 + corner] = slot;
                }
            }
        }
    }
    // Degenerate faces: keep them pointing at the first copy of each vertex.
    for face in 0..triangle_count {
        if weighted[face].is_none() {
            for corner in 0..3 {
                let v = indices[face * 3 + corner] as usize;
                new_indices[face * 3 + corner] = copy_of[v].first().map(|(_, i)| *i).unwrap_or(0);
            }
        }
    }
    (out, new_indices)
}

/// sRGB display value to linear light, as the sRGB surface re-encodes on write.
fn srgb_to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn convert_coloured_mesh(
    mesh: &TriangleMesh3,
    colours: &[[f64; 3]],
) -> Result<(Vec<MeshVertex>, Vec<u32>), RenderError> {
    let rgba: Vec<[f64; 4]> = colours.iter().map(|c| [c[0], c[1], c[2], 1.0]).collect();
    convert_coloured_mesh_rgba(mesh, &rgba)
}

/// Colours are sRGB display values and opacity, all in 0 to 1. Opacity is
/// kept as given (blending happens in the surface's own colour space).
fn convert_coloured_mesh_rgba(
    mesh: &TriangleMesh3,
    colours: &[[f64; 4]],
) -> Result<(Vec<MeshVertex>, Vec<u32>), RenderError> {
    if mesh.vertices().len() != colours.len()
        || colours.iter().flatten().any(|c| !c.is_finite() || !(0.0..=1.0).contains(c))
    {
        return Err(RenderError::MeshConversion);
    }
    let (mut vertices, indices) = convert_mesh(mesh)?;
    for (vertex, colour) in vertices.iter_mut().zip(colours) {
        vertex.color = [
            srgb_to_linear(colour[0]) as f32,
            srgb_to_linear(colour[1]) as f32,
            srgb_to_linear(colour[2]) as f32,
            colour[3] as f32,
        ];
    }
    Ok((vertices, indices))
}

/// Splits triangles into opaque indices (original order kept) and translucent
/// triangles. A triangle is translucent when its first vertex has alpha below 1.
fn partition_triangles(vertices: &[MeshVertex], indices: &[u32]) -> (Vec<u32>, Vec<[u32; 3]>) {
    let mut opaque = Vec::with_capacity(indices.len());
    let mut translucent = Vec::new();
    for t in indices.chunks_exact(3) {
        if vertices[t[0] as usize].color[3] < 1.0 {
            translucent.push([t[0], t[1], t[2]]);
        } else {
            opaque.extend_from_slice(t);
        }
    }
    (opaque, translucent)
}

/// Translucent triangles as an index list, farthest centroid from `eye` first.
/// Equal distances keep their original order, so the result is deterministic.
fn sort_translucent_indices(
    vertices: &[MeshVertex],
    triangles: &[[u32; 3]],
    eye: [f32; 3],
) -> Vec<u32> {
    let distance = |t: &[u32; 3]| -> f32 {
        let mut centre = [0.0f32; 3];
        for &i in t {
            for axis in 0..3 {
                centre[axis] += vertices[i as usize].position[axis] / 3.0;
            }
        }
        (0..3).map(|a| (centre[a] - eye[a]).powi(2)).sum()
    };
    // The position in the list breaks ties, so the unstable sort gives the same order every time.
    let mut keyed: Vec<(f32, u32)> = triangles.iter().enumerate().map(|(i, t)| (distance(t), i as u32)).collect();
    keyed.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().flat_map(|(_, i)| triangles[i as usize]).collect()
}

/// Whether the see-through order has drifted far enough from the last sort to redo it: the eye or a see-through
/// part's placement moved by more than `tolerance` of the eye's distance (`reach`) from its target. Rotation entries are
/// compared against `tolerance` itself, since they scale a position that is of the order of `reach`.
fn sort_drifted(
    tolerance: f32,
    reach: f32,
    eye: [f32; 3],
    sorted_eye: [f32; 3],
    ranges: &[usize],
    now: &[Option<([[f32; 4]; 3], f32)>],
    then: &[Option<([[f32; 4]; 3], f32)>],
) -> bool {
    let drift = tolerance * reach;
    (0..3).any(|a| (eye[a] - sorted_eye[a]).abs() > drift)
        || ranges.iter().any(|&k| match (now[k], then.get(k).copied().flatten()) {
            (Some((rows, _)), Some((before, _))) => {
                (0..3).any(|r| (0..4).any(|c| (rows[r][c] - before[r][c]).abs() > if c == 3 { drift } else { tolerance }))
            }
            _ => true,
        })
}

struct IndexSets {
    opaque_buffer: wgpu::Buffer,
    opaque_count: u32,
    translucent_buffer: wgpu::Buffer,
    translucent_count: u32,
    translucent_triangles: Vec<[u32; 3]>,
}

/// Opaque and translucent index buffers for a mesh. The translucent buffer
/// starts in source order; `sort_translucent` rewrites it for the camera.
fn build_index_sets(
    device: &wgpu::Device,
    vertices: &[MeshVertex],
    indices: &[u32],
) -> Result<IndexSets, RenderError> {
    let (opaque, translucent_triangles) = partition_triangles(vertices, indices);
    let opaque_count = u32::try_from(opaque.len()).map_err(|_| RenderError::MeshConversion)?;
    let translucent: Vec<u32> = translucent_triangles.iter().flatten().copied().collect();
    let translucent_count =
        u32::try_from(translucent.len()).map_err(|_| RenderError::MeshConversion)?;
    let opaque_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("svf-scientific-mesh-index-buffer"),
        contents: bytemuck::cast_slice(&opaque),
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
    });
    let translucent_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("svf-translucent-mesh-index-buffer"),
        contents: bytemuck::cast_slice(&translucent),
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
    });
    Ok(IndexSets { opaque_buffer, opaque_count, translucent_buffer, translucent_count, translucent_triangles })
}

fn convert_mapped_surface(
    surface: &svf_core::scalar_visualization::MappedSurface3,
) -> Result<(Vec<MeshVertex>, Vec<u32>), RenderError> {
    if surface.positions().len() != surface.colors().len()
        || surface.indices().len() % 3 != 0
        || surface.indices().iter().any(|&index| index as usize >= surface.positions().len())
    {
        return Err(RenderError::MeshConversion);
    }

    let vertices = surface.positions().iter().zip(surface.colors()).map(|(point, color)| {
        let p = point.to_array();
        let position = [p[0] as f32, p[1] as f32, p[2] as f32];
        let color = color.channels().map(|channel| channel as f32);
        if !position.iter().all(|value| value.is_finite())
            || !color.iter().all(|value| value.is_finite())
        {
            return Err(RenderError::MeshConversion);
        }
        Ok(MeshVertex { position, color, normal: [0.0; 3] })
    }).collect::<Result<Vec<_>, _>>()?;

    Ok((vertices, surface.indices().to_vec()))
}

fn convert_mapped_isosurface(
    surface: &svf_core::isosurface_field_transfer::MappedIsosurface3,
) -> Result<(Vec<MeshVertex>, Vec<u32>), RenderError> {
    let mesh = surface.isosurface().mesh();
    if mesh.vertex_count() != surface.colors().len()
        || mesh.indices().len() % 3 != 0
        || mesh.indices().iter().any(|&index| index as usize >= mesh.vertex_count())
    {
        return Err(RenderError::IsosurfaceConversion);
    }
    let vertices = mesh.vertices().iter().zip(surface.colors()).map(|(point, color)| {
        let p = point.to_array();
        let position = [p[0] as f32, p[1] as f32, p[2] as f32];
        let color = color.channels().map(|channel| channel as f32);
        if !position.iter().all(|value| value.is_finite())
            || !color.iter().all(|value| value.is_finite())
        {
            return Err(RenderError::IsosurfaceConversion);
        }
        Ok(MeshVertex { position, color, normal: [0.0; 3] })
    }).collect::<Result<Vec<_>, _>>()?;
    Ok((vertices, mesh.indices().to_vec()))
}

fn convert_isosurface_edges(
    surface: &svf_core::isosurface_field_transfer::MappedIsosurface3,
) -> Result<Vec<LineVertex>, RenderError> {
    use std::collections::BTreeSet;
    let mesh = surface.isosurface().mesh();
    let mut edges = BTreeSet::new();
    for triangle in mesh.indices().chunks_exact(3) {
        for (a, b) in [(triangle[0], triangle[1]), (triangle[1], triangle[2]), (triangle[2], triangle[0])] {
            edges.insert((a.min(b), a.max(b)));
        }
    }
    let capacity = edges.len().checked_mul(2).ok_or(RenderError::IsosurfaceConversion)?;
    let mut vertices = Vec::new();
    vertices.try_reserve_exact(capacity).map_err(|_| RenderError::IsosurfaceConversion)?;
    const EDGE_COLOR: [f32; 3] = [0.035, 0.045, 0.065];
    for (a, b) in edges {
        for index in [a, b] {
            let point = mesh.vertices().get(index as usize).ok_or(RenderError::IsosurfaceConversion)?;
            let position = point.to_array().map(|value| value as f32);
            if !position.iter().all(|value| value.is_finite()) {
                return Err(RenderError::IsosurfaceConversion);
            }
            vertices.push(LineVertex { position, color: EDGE_COLOR });
        }
    }
    Ok(vertices)
}

fn convert_vector_glyphs(
    glyphs: &VectorGlyphSet3,
) -> Result<Vec<LineVertex>, RenderError> {
    let capacity = glyphs
        .entries()
        .len()
        .checked_mul(6)
        .ok_or(RenderError::VectorGlyphConversion)?;
    let mut vertices = Vec::new();
    vertices
        .try_reserve_exact(capacity)
        .map_err(|_| RenderError::VectorGlyphConversion)?;

    for entry in glyphs.entries() {
        let Some(segments) = entry.segments() else {
            continue;
        };

        for segment in segments {
            for point in [segment.start(), segment.end()] {
                let coordinates = point.to_array();
                let position = coordinates.map(|value| value as f32);
                if !position.iter().all(|value| value.is_finite()) {
                    return Err(RenderError::VectorGlyphConversion);
                }
                vertices.push(LineVertex {
                    position,
                    color: VECTOR_GLYPH_COLOR,
                });
            }
        }
    }

    Ok(vertices)
}

/// One line segment per glyph: the core `start()` and `end()` cast to f32,
/// with nothing normalised, offset or shortened.
fn convert_axial_glyphs(glyphs: &BoundaryAxialGlyphSet3) -> Result<Vec<LineVertex>, RenderError> {
    let capacity = glyphs
        .glyphs()
        .len()
        .checked_mul(2)
        .ok_or(RenderError::VectorGlyphConversion)?;
    let mut vertices = Vec::new();
    vertices
        .try_reserve_exact(capacity)
        .map_err(|_| RenderError::VectorGlyphConversion)?;
    for glyph in glyphs.glyphs() {
        for point in [glyph.start(), glyph.end()] {
            let position = point.to_array().map(|value| value as f32);
            if !position.iter().all(|value| value.is_finite()) {
                return Err(RenderError::VectorGlyphConversion);
            }
            vertices.push(LineVertex { position, color: AXIAL_GLYPH_COLOR });
        }
    }
    Ok(vertices)
}

/// `camera` with the aspect ratio of a `width` x `height` surface (unchanged for a zero-sized one).
fn with_surface_aspect(camera: Camera3, width: u32, height: u32) -> Result<Camera3, RenderError> {
    if width == 0 || height == 0 {
        return Ok(camera);
    }
    let projection = (*camera.projection())
        .with_aspect_ratio(f64::from(width) / f64::from(height))
        .map_err(|error| RenderError::CameraConfiguration(error.to_string()))?;
    Ok(Camera3::new(*camera.look_at(), projection))
}

fn reference_camera(aspect_ratio: f64) -> Result<Camera3, RenderError> {
    let pose = LookAtCamera::new(
        WorldPoint3::new(14.0, 12.0, 18.0),
        WorldPoint3::new(0.0, 0.0, 0.0),
        WorldVector3::new(0.0, 1.0, 0.0),
    )
    .map_err(|error| RenderError::CameraConfiguration(error.to_string()))?;

    let projection = PerspectiveProjection::new(45.0_f64.to_radians(), aspect_ratio, 0.1, 100.0)
        .map_err(|error| RenderError::CameraConfiguration(error.to_string()))?;

    Ok(Camera3::new(pose, Projection3::Perspective(projection)))
}

fn reference_geometry() -> Vec<LineVertex> {
    let extent = GRID_EXTENT as f32;
    let mut vertices = Vec::with_capacity((GRID_EXTENT as usize * 4 * 2) + 6);

    // The grid lies in the XZ plane (Y = 0), matching the +Y world-up axis.
    // Skip the two zero-offset grid lines because the colored axes replace them.
    for coordinate in -GRID_EXTENT..=GRID_EXTENT {
        if coordinate == 0 {
            continue;
        }

        let offset = coordinate as f32;
        push_line(
            &mut vertices,
            [-extent, 0.0, offset],
            [extent, 0.0, offset],
            GRID_COLOR,
        );
        push_line(
            &mut vertices,
            [offset, 0.0, -extent],
            [offset, 0.0, extent],
            GRID_COLOR,
        );
    }

    // Draw the three world axes last so they remain visually distinct.
    push_line(
        &mut vertices,
        [-extent, 0.0, 0.0],
        [extent, 0.0, 0.0],
        X_AXIS_COLOR,
    );
    push_line(
        &mut vertices,
        [0.0, -extent, 0.0],
        [0.0, extent, 0.0],
        Y_AXIS_COLOR,
    );
    push_line(
        &mut vertices,
        [0.0, 0.0, -extent],
        [0.0, 0.0, extent],
        Z_AXIS_COLOR,
    );

    vertices
}

fn push_line(vertices: &mut Vec<LineVertex>, start: [f32; 3], end: [f32; 3], color: [f32; 3]) {
    vertices.push(LineVertex {
        position: start,
        color,
    });
    vertices.push(LineVertex {
        position: end,
        color,
    });
}

fn tracing_adapter_info(adapter: &wgpu::Adapter) {
    let info = adapter.get_info();
    eprintln!(
        "SVF graphics adapter: {} ({:?}, {:?})",
        info.name, info.backend, info.device_type
    );
}

#[cfg(test)]
mod tests {
    use super::{convert_coloured_mesh_rgba, partition_triangles, sort_translucent_indices, MeshVertex};
    use super::*;
    use svf_core::{
        dataset::Dataset,
        fields::{FieldAssociation, FieldMetadata, VectorBasis3, VectorField3, VectorValue3},
        geometry::PointSet3,
        vector_glyphs::{build_vector_glyphs, VectorScalePolicy3},
        vector_visualization::{analyze_vector_sources, resolve_vector_sources},
    };

    #[test]
    fn a_set_camera_takes_the_surface_aspect_so_scene_and_labels_agree() {
        // A camera fitted at 1280:800, shown in a square window. The overlay
        // projects label anchors with the window's aspect; the scene must too.
        let fitted = reference_camera(1280.0 / 800.0).unwrap();
        let shown = with_surface_aspect(fitted, 900, 900).unwrap();
        let overlay = Camera3::new(*fitted.look_at(), fitted.projection().with_aspect_ratio(1.0).unwrap());
        let anchor = [3.0, 2.0, -1.0];
        assert_eq!(shown.project_to_viewport(anchor, 900, 900), overlay.project_to_viewport(anchor, 900, 900));
        let stretched = fitted.project_to_viewport(anchor, 900, 900).unwrap();
        let right = shown.project_to_viewport(anchor, 900, 900).unwrap();
        assert!((stretched[0] - right[0]).abs() > 5.0, "the bug this guards against moves the anchor: {stretched:?} vs {right:?}");
        assert_eq!(with_surface_aspect(fitted, 0, 0).unwrap().project_to_viewport([1.0, 1.0, 1.0], 10, 10), fitted.project_to_viewport([1.0, 1.0, 1.0], 10, 10));
    }

    #[test]
    fn coloured_mesh_conversion_applies_linear_colour_and_validates() {
        let mesh = TriangleMesh3::new(
            vec![
                WorldPoint3::new(0.0, 0.0, 0.0),
                WorldPoint3::new(1.0, 0.0, 0.0),
                WorldPoint3::new(0.0, 1.0, 0.0),
            ],
            vec![0, 1, 2],
        )
        .unwrap();
        let ok = [[1.0, 0.0, 0.5]; 3];
        let (vertices, indices) = convert_coloured_mesh(&mesh, &ok).unwrap();
        assert_eq!(indices, vec![0, 1, 2]);
        assert_eq!(vertices[0].color[0], 1.0);
        assert_eq!(vertices[0].color[1], 0.0);
        assert!((vertices[0].color[2] - 0.2140).abs() < 1e-3);
        assert_eq!(vertices[0].color[3], 1.0);
        assert!(convert_coloured_mesh(&mesh, &ok[..2]).is_err());
        assert!(convert_coloured_mesh(&mesh, &[[1.5, 0.0, 0.0]; 3]).is_err());
        assert!(convert_coloured_mesh(&mesh, &[[f64::NAN, 0.0, 0.0]; 3]).is_err());
    }

    fn vector_glyphs(points: Vec<WorldPoint3>, values: Vec<VectorValue3>) -> VectorGlyphSet3 {
        vector_glyphs_with_length(points, values, 2.0)
    }

    fn vector_glyphs_with_length(
        points: Vec<WorldPoint3>,
        values: Vec<VectorValue3>,
        length: f64,
    ) -> VectorGlyphSet3 {
        let mut dataset = Dataset::new(PointSet3::new(points).unwrap());
        let field = VectorField3::new(
            FieldMetadata::new("velocity", None).unwrap(),
            FieldAssociation::Point,
            VectorBasis3::World,
            values,
        )
        .unwrap();
        dataset.add_vector_field3(field).unwrap();
        let sources = resolve_vector_sources(&dataset, "velocity").unwrap();
        let analyses = analyze_vector_sources(&sources).unwrap();
        build_vector_glyphs(
            &analyses,
            VectorScalePolicy3::UniformLength { length },
        )
        .unwrap()
    }

    #[test]
    fn vector_glyph_conversion_flattens_segments_and_skips_entries_without_geometry() {
        let glyphs = vector_glyphs(
            vec![
                WorldPoint3::new(1.0, 2.0, 3.0),
                WorldPoint3::new(4.0, 5.0, 6.0),
                WorldPoint3::new(7.0, 8.0, 9.0),
            ],
            vec![
                VectorValue3::from_f64(1.0, 0.0, 0.0),
                VectorValue3::from_f64(0.0, 0.0, 0.0),
                VectorValue3::from_f64(f64::NAN, 1.0, 0.0),
            ],
        );

        let vertices = convert_vector_glyphs(&glyphs).unwrap();
        assert_eq!(vertices.len(), 6);
        assert_eq!(vertices[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(vertices[1].position, [3.0, 2.0, 3.0]);
        assert!(vertices.iter().all(|vertex| vertex.color == VECTOR_GLYPH_COLOR));
    }

    fn axial_glyph_set(tags: &[f64], request: &[i64], length: f64) -> BoundaryAxialGlyphSet3 {
        use svf_core::{
            boundary_axial_glyphs::{build_boundary_axial_glyphs, BoundaryAxialGlyphOptions3},
            fields::ScalarField,
            sampling::SampleValue,
            unstructured::CellType3,
        };
        // Two tetrahedra sharing face (1, 2, 3).
        let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 1.0]];
        let cells = [[0u32, 1, 2, 3], [1, 2, 3, 4]];
        let grid = svf_core::unstructured::UnstructuredGrid3::new(
            points.iter().map(|p| WorldPoint3::new(p[0], p[1], p[2])).collect(),
            vec![CellType3::Tetrahedron4; 2],
            vec![0, 4, 8],
            cells.iter().flatten().copied().collect(),
        )
        .unwrap();
        let mut dataset = Dataset::new(grid);
        dataset
            .add_scalar_field(
                ScalarField::new(
                    FieldMetadata::new("ID", None).unwrap(),
                    FieldAssociation::Cell,
                    tags.iter().map(|&t| SampleValue::from_f64(t)).collect(),
                )
                .unwrap(),
            )
            .unwrap();
        dataset
            .add_vector_field3(
                VectorField3::new(
                    FieldMetadata::new("fibres", None).unwrap(),
                    FieldAssociation::Cell,
                    VectorBasis3::World,
                    vec![VectorValue3::from_f64(1.0, 0.0, 0.0), VectorValue3::from_f64(0.0, 1.0, 0.0)],
                )
                .unwrap(),
            )
            .unwrap();
        let svf_core::dataset::DatasetGeometry::UnstructuredGrid3(grid) = dataset.geometry() else { unreachable!() };
        let surface = grid.boundary_surface().unwrap().triangulate();
        build_boundary_axial_glyphs(
            &dataset,
            &surface,
            "fibres",
            "ID",
            request,
            BoundaryAxialGlyphOptions3 { bin_edge: 0.25, length },
        )
        .unwrap()
    }

    #[test]
    fn axial_conversion_emits_one_segment_per_glyph_with_exact_f32_endpoints() {
        let set = axial_glyph_set(&[1.0, 5.0], &[1], 0.5);
        assert!(!set.glyphs().is_empty());
        let vertices = convert_axial_glyphs(&set).unwrap();
        assert_eq!(vertices.len(), 2 * set.glyphs().len());
        for (glyph, pair) in set.glyphs().iter().zip(vertices.chunks_exact(2)) {
            assert_eq!(pair[0].position, glyph.start().to_array().map(|v| v as f32));
            assert_eq!(pair[1].position, glyph.end().to_array().map(|v| v as f32));
        }
        assert!(vertices.iter().all(|v| v.color == AXIAL_GLYPH_COLOR));
    }

    #[test]
    fn axial_conversion_only_draws_requested_tags() {
        let both = convert_axial_glyphs(&axial_glyph_set(&[1.0, 5.0], &[1, 5], 0.5)).unwrap();
        let one = convert_axial_glyphs(&axial_glyph_set(&[1.0, 5.0], &[1], 0.5)).unwrap();
        assert!(!one.is_empty());
        assert!(one.len() < both.len());
    }

    #[test]
    fn axial_conversion_rejects_positions_outside_f32_range() {
        let set = axial_glyph_set(&[1.0, 1.0], &[1], 1.0e39);
        assert!(matches!(convert_axial_glyphs(&set), Err(RenderError::VectorGlyphConversion)));
    }

    #[test]
    fn vector_glyph_conversion_rejects_positions_outside_f32_range() {
        // The arrow must be representable in f64 before the renderer
        // rejects its world coordinates at the f32 GPU boundary.
        let glyphs = vector_glyphs_with_length(
            vec![WorldPoint3::new(1.0e100, 0.0, 0.0)],
            vec![VectorValue3::from_f64(1.0, 0.0, 0.0)],
            1.0e90,
        );
        assert!(matches!(
            convert_vector_glyphs(&glyphs),
            Err(RenderError::VectorGlyphConversion)
        ));
    }

    #[test]
    fn mesh_conversion_preserves_indices_and_converts_positions() {
        let mesh = TriangleMesh3::new(
            vec![
                WorldPoint3::new(0.0, 1.0, 2.0),
                WorldPoint3::new(1.0, 1.0, 2.0),
                WorldPoint3::new(0.0, 1.0, 3.0),
            ],
            vec![0, 1, 2],
        )
        .unwrap();
        let (vertices, indices) = convert_mesh(&mesh).unwrap();
        assert_eq!(vertices[1].position, [1.0, 1.0, 2.0]);
        assert_eq!(indices, vec![0, 1, 2]);
    }

    #[test]
    fn mapped_surface_conversion_preserves_positions_indices_and_rgba() {
        use svf_core::{
            fields::{FieldAssociation, FieldMetadata, ScalarField},
            sampling::SampleValue,
            scalar_visualization::{ColorMap, ColorRgba, ScalarRangeMode, SurfaceProvenance3, map_scalar_field},
        };

        let mesh = TriangleMesh3::new(
            vec![
                WorldPoint3::new(0.0, 0.0, 0.0),
                WorldPoint3::new(1.0, 0.0, 0.0),
                WorldPoint3::new(0.0, 1.0, 0.0),
            ],
            vec![0, 1, 2],
        ).unwrap();
        let surface = SurfaceProvenance3::from_triangle_mesh(&mesh).unwrap();
        let field = ScalarField::new(
            FieldMetadata::new("temperature", Some("K".to_owned())).unwrap(),
            FieldAssociation::Point,
            vec![SampleValue::Finite(0.0), SampleValue::Finite(0.5), SampleValue::Finite(1.0)],
        ).unwrap();
        let mapped = map_scalar_field(
            &surface, &field, 3, 1, ScalarRangeMode::Automatic,
            &ColorMap::viridis(), ColorRgba::new(1.0, 0.0, 1.0, 1.0).unwrap(),
        ).unwrap();

        let (vertices, indices) = convert_mapped_surface(&mapped).unwrap();
        assert_eq!(vertices.len(), 3);
        assert_eq!(vertices[2].position, [0.0, 1.0, 0.0]);
        assert_eq!(vertices[1].color, mapped.colors()[1].channels().map(|channel| channel as f32));
        assert_eq!(indices, vec![0, 1, 2]);
    }

    #[test]
    fn mesh_conversion_rejects_f64_values_outside_f32_range() {
        let mesh = TriangleMesh3::new(
            vec![
                WorldPoint3::new(0.0, 0.0, 0.0),
                WorldPoint3::new(1.0e100, 0.0, 0.0),
                WorldPoint3::new(0.0, 1.0, 0.0),
            ],
            vec![0, 1, 2],
        )
        .unwrap();
        assert!(matches!(
            convert_mesh(&mesh),
            Err(RenderError::MeshConversion)
        ));
    }

    #[test]
    fn reference_geometry_contains_grid_and_three_axes() {
        let vertices = reference_geometry();

        // Forty grid lines plus three axes, with two vertices per line.
        assert_eq!(vertices.len(), 86);
        assert_eq!(vertices[80].position, [-10.0, 0.0, 0.0]);
        assert_eq!(vertices[82].position, [0.0, -10.0, 0.0]);
        assert_eq!(vertices[84].position, [0.0, 0.0, -10.0]);
        assert_eq!(vertices[80].color, X_AXIS_COLOR);
        assert_eq!(vertices[82].color, Y_AXIS_COLOR);
        assert_eq!(vertices[84].color, Z_AXIS_COLOR);
    }

    #[test]
    fn camera_uniform_conversion_produces_finite_f32_values() {
        let camera = reference_camera(16.0 / 9.0).expect("valid reference camera");
        let uniform = CameraUniform::from_camera(&camera, true);

        assert!(uniform.is_finite());
    }

    #[test]
    fn camera_uniform_carries_eye_and_headlight_switch() {
        let camera = reference_camera(16.0 / 9.0).expect("valid reference camera");
        let eye = camera.look_at().position().to_array();

        let on = CameraUniform::from_camera(&camera, true);
        let off = CameraUniform::from_camera(&camera, false);

        assert_eq!(on.eye_shading[..3], [eye[0] as f32, eye[1] as f32, eye[2] as f32]);
        assert_eq!(on.eye_shading[3], 1.0);
        assert_eq!(off.eye_shading[3], 0.0);
        assert_eq!(on.view_projection, off.view_projection);
        assert_eq!(size_of::<CameraUniform>(), 80);
    }

    fn vertex(x: f32, y: f32, z: f32, alpha: f32) -> MeshVertex {
        MeshVertex { position: [x, y, z], color: [0.5, 0.5, 0.5, alpha], normal: [0.0; 3] }
    }

    /// Three triangles along +Z at depths 1, 2 and 3 (vertices 0-8); the middle one is opaque.
    fn three_layers() -> (Vec<MeshVertex>, Vec<u32>) {
        let mut v = Vec::new();
        for (depth, alpha) in [(1.0, 0.5), (2.0, 1.0), (3.0, 0.5)] {
            v.push(vertex(0.0, 0.0, depth, alpha));
            v.push(vertex(1.0, 0.0, depth, alpha));
            v.push(vertex(0.0, 1.0, depth, alpha));
        }
        (v, (0..9).collect())
    }

    #[test]
    fn the_see_through_order_is_redone_only_past_the_drift_tolerance() {
        let id = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let placed = |dx: f32, scale: f32| Some(([[scale, 0.0, 0.0, dx], [0.0, scale, 0.0, 0.0], [0.0, 0.0, scale, 0.0]], 0.5));
        let then = vec![Some((id, 0.5))];
        let drifted = |tol: f32, eye: [f32; 3], now: Option<([[f32; 4]; 3], f32)>| sort_drifted(tol, 10.0, eye, [0.0, 0.0, 10.0], &[0], &[now], &then);
        let same = placed(0.0, 1.0);
        assert!(!drifted(0.01, [0.0, 0.0, 10.0], same), "nothing moved");
        assert!(!drifted(0.01, [0.05, 0.0, 10.0], same), "eye moved 0.5 % of the distance");
        assert!(drifted(0.01, [0.2, 0.0, 10.0], same), "eye moved 2 % of the distance");
        assert!(!drifted(0.01, [0.0, 0.0, 10.0], placed(0.05, 1.0)), "part moved 0.5 %");
        assert!(drifted(0.01, [0.0, 0.0, 10.0], placed(0.2, 1.0)), "part moved 2 %");
        assert!(drifted(0.01, [0.0, 0.0, 10.0], placed(0.0, 1.05)), "part scaled by 5 %");
        assert!(drifted(0.01, [0.0, 0.0, 10.0], None), "a part that was see-through is gone");
        assert!(drifted(0.0, [0.0, 0.0, 10.001], same), "tolerance 0 sorts on any move");
        assert!(!drifted(0.0, [0.0, 0.0, 10.0], same), "tolerance 0 still skips when nothing moved");
    }

    #[test]
    fn triangles_split_into_opaque_in_order_and_translucent() {
        let (v, i) = three_layers();
        let (opaque, translucent) = partition_triangles(&v, &i);
        assert_eq!(opaque, [3, 4, 5]);
        assert_eq!(translucent, [[0, 1, 2], [6, 7, 8]]);
    }

    #[test]
    fn translucent_triangles_are_sorted_farthest_first_for_the_eye() {
        let (v, i) = three_layers();
        let (_, translucent) = partition_triangles(&v, &i);
        // Eye on the -Z side: the triangle at depth 3 is farthest and goes first.
        assert_eq!(sort_translucent_indices(&v, &translucent, [0.0, 0.0, -10.0]), [6, 7, 8, 0, 1, 2]);
        // Eye on the +Z side: the order reverses.
        assert_eq!(sort_translucent_indices(&v, &translucent, [0.0, 0.0, 10.0]), [0, 1, 2, 6, 7, 8]);
        // Equal distances keep the source order (deterministic).
        assert_eq!(sort_translucent_indices(&v, &translucent, [0.0, 0.0, 2.0]), [0, 1, 2, 6, 7, 8]);
        assert!(sort_translucent_indices(&v, &[], [0.0; 3]).is_empty());
    }

    #[test]
    fn opacity_is_carried_to_the_vertices_and_validated() {
        use svf_core::{geometry::TriangleMesh3, spatial::WorldPoint3};
        let mesh = TriangleMesh3::new(
            vec![WorldPoint3::new(0.0, 0.0, 0.0), WorldPoint3::new(1.0, 0.0, 0.0), WorldPoint3::new(0.0, 1.0, 0.0)],
            vec![0, 1, 2],
        )
        .unwrap();
        let (vertices, _) = convert_coloured_mesh_rgba(&mesh, &[[1.0, 0.0, 0.0, 0.25]; 3]).unwrap();
        assert!(vertices.iter().all(|v| (v.color[3] - 0.25).abs() < 1e-6));
        assert!(convert_coloured_mesh_rgba(&mesh, &[[1.0, 0.0, 0.0, 1.5]; 3]).is_err());
        assert!(convert_coloured_mesh_rgba(&mesh, &[[1.0, 0.0, 0.0, f64::NAN]; 3]).is_err());
        assert!(convert_coloured_mesh_rgba(&mesh, &[[1.0, 0.0, 0.0, 1.0]; 2]).is_err());
    }

    fn mv(p: [f32; 3]) -> MeshVertex {
        MeshVertex { position: p, color: [0.2, 0.4, 0.6, 1.0], normal: [0.0; 3] }
    }

    /// Unit cube, outward triangles, 8 shared vertices.
    fn cube() -> (Vec<MeshVertex>, Vec<u32>) {
        let v = [
            [0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.],
            [0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.],
        ];
        let f: [u32; 36] = [
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4,
            2, 3, 7, 2, 7, 6, 1, 2, 6, 1, 6, 5, 3, 0, 4, 3, 4, 7,
        ];
        (v.iter().map(|p| mv(*p)).collect(), f.to_vec())
    }

    /// Latitude-longitude sphere of radius 2 with shared vertices.
    fn sphere() -> (Vec<MeshVertex>, Vec<u32>) {
        let (rows, cols) = (12u32, 16u32);
        let mut v = Vec::new();
        for r in 0..=rows {
            let phi = std::f32::consts::PI * r as f32 / rows as f32;
            for c in 0..cols {
                let theta = 2.0 * std::f32::consts::PI * c as f32 / cols as f32;
                v.push(mv([2.0 * phi.sin() * theta.cos(), 2.0 * phi.sin() * theta.sin(), 2.0 * phi.cos()]));
            }
        }
        let mut f = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let (a, b) = (r * cols + c, r * cols + (c + 1) % cols);
                let (d, e) = ((r + 1) * cols + c, (r + 1) * cols + (c + 1) % cols);
                f.extend_from_slice(&[a, b, d, b, e, d]);
            }
        }
        (v, f)
    }

    #[test]
    fn smooth_normals_keep_a_cube_sharp() {
        let (v, i) = cube();
        let (out, idx) = with_smooth_normals(&v, &i);
        assert_eq!(idx.len(), i.len());
        // Each corner touches three mutually perpendicular faces: three copies.
        assert_eq!(out.len(), 8 * 3);
        for t in idx.chunks_exact(3) {
            let (a, b, c) = (out[t[0] as usize], out[t[1] as usize], out[t[2] as usize]);
            // All three corners of a face share the face normal exactly.
            for n in [a.normal, b.normal, c.normal] {
                assert!((n.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-5);
                assert_eq!(n.map(|x| x.abs().round()), a.normal.map(|x| x.abs().round()));
                assert!(n.iter().filter(|x| x.abs() > 0.99).count() == 1);
            }
        }
    }

    #[test]
    fn smooth_normals_point_outward_on_a_sphere_without_splitting() {
        let (v, i) = sphere();
        let (out, idx) = with_smooth_normals(&v, &i);
        // Smooth surface: every original vertex is one copy at most (poles share many faces).
        assert_eq!(out.len(), v.len());
        for t in idx.chunks_exact(3) {
            for &k in t {
                let vertex = out[k as usize];
                let p = vertex.position;
                let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                let radial = [p[0] / r, p[1] / r, p[2] / r];
                let d: f32 = (0..3).map(|a| radial[a] * vertex.normal[a]).sum();
                // Normals agree with the radial direction, within the facet error of a coarse sphere.
                assert!(d.abs() > 0.97, "vertex normal off the radial by dot {d}");
            }
        }
    }

    #[test]
    fn smooth_normals_ignore_winding_and_degenerate_faces_and_keep_colour() {
        let (mut v, mut i) = sphere();
        // Flip every other triangle.
        for (n, t) in i.chunks_exact_mut(3).enumerate() {
            if n % 2 == 1 {
                t.swap(1, 2);
            }
        }
        // Add a zero-area face and a vertex that no face uses.
        v.push(mv([9.0, 9.0, 9.0]));
        v[20].color = [1.0, 0.0, 0.0, 0.5];
        let unused = (v.len() - 1) as u32;
        i.extend_from_slice(&[20, 20, 21]);
        let (out, idx) = with_smooth_normals(&v, &i);
        assert_eq!(idx.len(), i.len());
        assert!(idx.iter().all(|&k| (k as usize) < out.len()));
        for t in idx.chunks_exact(3).take(idx.len() / 3 - 1) {
            for &k in t {
                let vertex = out[k as usize];
                let p = vertex.position;
                let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                let d: f32 = (0..3).map(|a| p[a] / r * vertex.normal[a]).sum();
                assert!(d.abs() > 0.97, "mixed winding gave dot {d}");
            }
        }
        // Colour and opacity are copied to every copy of a vertex.
        assert!(out.iter().filter(|o| o.position == v[20].position).all(|o| o.color == v[20].color));
        // The unused vertex has no normal and is still present.
        let lone = out.iter().find(|o| o.position == v[unused as usize].position).unwrap();
        assert_eq!(lone.normal, [0.0; 3]);
    }
}
