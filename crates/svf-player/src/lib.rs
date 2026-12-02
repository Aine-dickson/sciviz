#![forbid(unsafe_code)]
//! The host-neutral SVF player: what the Explorer does between "an item is loaded" and "a frame is drawn", with no
//! window type in it. A host (the Explorer, a web page, Rux) supplies a surface or texture, a clock and pointer events.
//!
//! - [`structure_view`]: the loaded structure, its timeline clock, camera, sections and peeling, picking, labels.
//! - [`camera_setup`]: yaw, pitch, zoom and target applied to a fitted camera.
//! - [`frame`]: make a renderer for a scene, send it the current picture and overlay.
//! - [`fit`]: fitting a camera to a mesh, and flag parsers.

pub mod camera_setup;
pub mod fit;
pub mod frame;
pub mod pointer;
pub mod structure_view;
