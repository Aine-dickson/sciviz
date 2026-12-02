//! The glue between a loaded scene and a renderer, the same for every host: make a renderer for a structure, send it the
//! scene's current picture, and compose the labels, key and caption over it.

use svf_core::camera::Camera3;
use svf_render::{
    overlay::{compose_overlay_with, OverlayInput, ScreenLabel, TextKit},
    Host, RenderError, SceneRenderer,
};

use crate::structure_view::StructureScene;

/// A renderer for `scene` on `host` (a window or an offscreen device), showing the scene's current picture and camera.
///
/// # Errors
/// The GPU could not be set up, or the scene's mesh is not representable.
pub async fn structure_renderer(host: impl Into<Host>, scene: &StructureScene) -> Result<SceneRenderer, RenderError> {
    let mut renderer = SceneRenderer::new_with_coloured_mesh_rgba(host, scene.mesh(), scene.rgba()).await?;
    renderer.set_camera(scene.camera)?;
    // From here on the structure is drawn by the part path (unless a section cuts it).
    upload_structure(scene, &mut renderer)?;
    Ok(renderer)
}

/// Send the scene's current picture to the renderer: by the part path (the authored mesh stays on the GPU and only each
/// part's map, colour and opacity are sent), or, with a section, as one posed and cut mesh.
///
/// # Errors
/// The renderer refused the mesh.
pub fn upload_structure(scene: &StructureScene, renderer: &mut SceneRenderer) -> Result<(), RenderError> {
    match scene.part_frame() {
        Some(frame) => {
            if !renderer.part_path() {
                let full = scene.full_geometry();
                let ranges: Vec<(usize, usize)> = full.ranges().iter().map(|r| (r.first_triangle, r.triangle_count)).collect();
                renderer.set_part_mesh(full.mesh(), full.colours(), &ranges)?;
            }
            renderer.set_part_frame(&frame.draws, frame.particles.as_ref().map(|(mesh, colours)| (mesh, colours.as_slice())))
        }
        None => renderer.replace_coloured_mesh_rgba(scene.mesh(), scene.rgba()),
    }
}

/// Compose the scene's labels, key and caption for a `size` target and give them to the renderer. The camera keeps the
/// renderer's look-at with the target's aspect.
pub fn refresh_overlay(scene: &StructureScene, renderer: &mut SceneRenderer, text_kit: &mut TextKit, size: [u32; 2]) {
    let current = *renderer.camera();
    let camera = match current.projection().with_aspect_ratio(f64::from(size[0]) / f64::from(size[1].max(1))) {
        Ok(projection) => Camera3::new(*current.look_at(), projection),
        Err(_) => current,
    };
    let (caption, key, labels) = scene.overlay_items(&camera, size);
    let input = OverlayInput {
        size: [f64::from(size[0]), f64::from(size[1])],
        caption: caption.as_deref(),
        key: &key,
        labels: &labels,
    };
    let in_front = |label: &ScreenLabel, at: [f64; 2]| {
        label.cover.as_ref().is_some_and(|c| scene.leader_runs_in_front(&camera, size, c, at))
    };
    let (overlay, _) = compose_overlay_with(text_kit, &input, &in_front);
    renderer.set_overlay(&overlay, text_kit);
}
