//! Host-neutral pointer input: drag to orbit, middle-drag to pan, wheel to zoom, click to pick.
//!
//! A host (the Explorer's winit loop, a web page, a Rux element) translates its own events into the four calls
//! below. The controller holds only the gesture state; it never owns the camera. Each call takes the current camera
//! and returns what happened, so the host decides how to apply it (`renderer.set_camera`, a redraw, a pick).
//!
//! Positions are physical pixels from the top-left of the viewport. A touch screen maps one finger to
//! [`PointerButton::Primary`] (orbit and tap-to-pick). Touch has its own calls (`touch_start`, `touch_move`,
//! `touch_end`): one finger is the same as the primary button; two fingers pinch to zoom and drag together to pan.

use svf_core::camera::Camera3;
use svf_core::camera_navigation::{self, CameraNavigationConfig, CameraNavigationError};

/// A pointer button, named for what it does rather than for a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    /// Left mouse button, or one finger. Drag orbits; a press and release without movement is a click.
    Primary,
    /// Middle mouse button. Drag pans.
    Middle,
    /// Any other button. Ignored.
    Other,
}

/// What a pointer call produced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerOutcome {
    /// Nothing for the host to do.
    None,
    /// The camera moved; apply it and redraw.
    Camera(Camera3),
    /// The pointer moved with no button down; the host may show what is under it.
    Hover([f64; 2]),
    /// A click (press and release without a drag); the host may pick at this position.
    Click([f64; 2]),
}

/// A drag longer than this many pixels is a drag, not a click.
const CLICK_SLOP_PIXELS: f64 = 3.0;

/// Gesture state for one viewport.
#[derive(Clone, Copy, Debug, Default)]
pub struct PointerController {
    config: CameraNavigationConfig,
    cursor: Option<[f64; 2]>,
    active: Option<PointerButton>,
    origin: Option<[f64; 2]>,
    last: Option<[f64; 2]>,
    moved: bool,
    touches: [Option<(u64, [f64; 2])>; 2],
}

/// The wheel-notch scale the navigation config uses (`CameraNavigationConfig` default and `for_camera`).
const ZOOM_EXPONENT_PER_NOTCH: f64 = 0.12;

impl PointerController {
    /// A controller with the default navigation limits (use [`Self::fit_limits_to`] once a camera exists).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the zoom and orbit limits relative to this camera's distance, so repeated wheel events cannot walk
    /// the limits along with the camera. Call after the scene is loaded and fitted. A degenerate camera keeps
    /// the previous limits.
    pub fn fit_limits_to(&mut self, camera: &Camera3) {
        if let Ok(config) = CameraNavigationConfig::for_camera(camera) {
            self.config = config;
        }
    }

    /// The last known pointer position, for a host that picks at the cursor.
    #[must_use]
    pub fn cursor(&self) -> Option<[f64; 2]> {
        self.cursor
    }

    /// A button went down at the last known position.
    pub fn press(&mut self, button: PointerButton) {
        self.active = Some(button);
        self.origin = self.cursor;
        self.last = self.cursor;
        self.moved = false;
    }

    /// The pointer moved to `position`. With a button down this navigates; otherwise it is a hover.
    pub fn move_to(
        &mut self,
        position: [f64; 2],
        camera: &Camera3,
        viewport_height: u32,
    ) -> Result<PointerOutcome, CameraNavigationError> {
        self.cursor = Some(position);
        let Some(button) = self.active else {
            return Ok(PointerOutcome::Hover(position));
        };
        if let Some(origin) = self.origin {
            if (position[0] - origin[0]).hypot(position[1] - origin[1]) > CLICK_SLOP_PIXELS {
                self.moved = true;
            }
        }
        let previous = self.last.replace(position).unwrap_or(position);
        let (dx, dy) = (position[0] - previous[0], position[1] - previous[1]);
        match button {
            PointerButton::Primary => {
                camera_navigation::orbit(camera, dx, dy, self.config).map(PointerOutcome::Camera)
            }
            PointerButton::Middle => {
                camera_navigation::pan(camera, dx, dy, viewport_height).map(PointerOutcome::Camera)
            }
            PointerButton::Other => Ok(PointerOutcome::None),
        }
    }

    /// The button came up. A primary press that never became a drag is a click at the pointer position.
    pub fn release(&mut self, button: PointerButton) -> PointerOutcome {
        let was_click = self.active == Some(PointerButton::Primary) && button == PointerButton::Primary && !self.moved;
        self.active = None;
        self.origin = None;
        self.last = None;
        self.moved = false;
        match (was_click, self.cursor) {
            (true, Some(position)) => PointerOutcome::Click(position),
            _ => PointerOutcome::None,
        }
    }

    /// A finger touched down. The first finger acts as the primary button; a second starts a pinch.
    pub fn touch_start(&mut self, id: u64, position: [f64; 2]) {
        if self.touches.iter().flatten().any(|(t, _)| *t == id) {
            return;
        }
        let Some(slot) = self.touches.iter_mut().find(|t| t.is_none()) else { return };
        *slot = Some((id, position));
        if self.touches.iter().flatten().count() == 1 {
            self.cursor = Some(position);
            self.press(PointerButton::Primary);
        } else {
            // A second finger ends the single-finger gesture; it must not end as a tap.
            self.moved = true;
        }
    }

    /// A finger moved. One finger orbits; two fingers zoom by the change in their spacing and pan by the change in
    /// their midpoint.
    pub fn touch_move(
        &mut self,
        id: u64,
        position: [f64; 2],
        camera: &Camera3,
        viewport_height: u32,
    ) -> Result<PointerOutcome, CameraNavigationError> {
        let pair = |t: &[Option<(u64, [f64; 2])>; 2]| match (t[0], t[1]) {
            (Some((_, a)), Some((_, b))) => Some((a, b)),
            _ => None,
        };
        let before = pair(&self.touches);
        let Some(slot) = self.touches.iter_mut().flatten().find(|(t, _)| *t == id) else {
            return Ok(PointerOutcome::None);
        };
        slot.1 = position;
        let (Some((a0, b0)), Some((a1, b1))) = (before, pair(&self.touches)) else {
            return if self.touches.iter().flatten().count() == 1 {
                self.move_to(position, camera, viewport_height)
            } else {
                Ok(PointerOutcome::None)
            };
        };
        let spacing = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let mid = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let (d0, d1) = (spacing(a0, b0), spacing(a1, b1));
        let mut next = *camera;
        if d0 > 1.0 && d1 > 1.0 {
            // Spreading the fingers brings the camera closer.
            let notches = (d1 / d0).ln() / ZOOM_EXPONENT_PER_NOTCH;
            next = camera_navigation::zoom(&next, notches, self.config)?;
        }
        let (m0, m1) = (mid(a0, b0), mid(a1, b1));
        next = camera_navigation::pan(&next, m1[0] - m0[0], m1[1] - m0[1], viewport_height)?;
        Ok(PointerOutcome::Camera(next))
    }

    /// A finger lifted (or the system cancelled it, with `cancelled`). A lone finger that never moved is a tap.
    pub fn touch_end(&mut self, id: u64, cancelled: bool) -> PointerOutcome {
        let Some(slot) = self.touches.iter_mut().find(|t| matches!(t, Some((t, _)) if *t == id)) else {
            return PointerOutcome::None;
        };
        let lifted = slot.take().map(|(_, p)| p);
        match self.touches.iter().flatten().count() {
            0 => {
                if cancelled {
                    self.moved = true;
                }
                if let Some(p) = lifted {
                    self.cursor = Some(p);
                }
                self.release(PointerButton::Primary)
            }
            _ => {
                // One finger remains: it carries on as an orbit from where it is.
                if let Some((_, p)) = self.touches.iter().flatten().next().copied() {
                    self.active = Some(PointerButton::Primary);
                    self.last = Some(p);
                    self.moved = true;
                }
                PointerOutcome::None
            }
        }
    }

    /// The wheel turned. `notches` is positive to zoom in; a typical wheel click is one notch, and a host that
    /// gets pixel deltas divides by 100.
    pub fn wheel(&self, notches: f64, camera: &Camera3) -> Result<PointerOutcome, CameraNavigationError> {
        camera_navigation::zoom(camera, notches, self.config).map(PointerOutcome::Camera)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::fit_camera;
    use svf_core::{geometry::TriangleMesh3, spatial::WorldPoint3};

    fn camera() -> Camera3 {
        let mesh = TriangleMesh3::new(
            vec![
                WorldPoint3::new(0.0, 0.0, 0.0),
                WorldPoint3::new(1.0, 0.0, 0.0),
                WorldPoint3::new(0.0, 1.0, 0.0),
            ],
            vec![0, 1, 2],
        )
        .expect("triangle");
        fit_camera(&mesh, 1.5).expect("fit")
    }

    fn eye(camera: &Camera3) -> [f64; 3] {
        let v = camera.look_at().position().to_vector();
        [v.x, v.y, v.z]
    }

    #[test]
    fn hover_without_a_button_reports_the_position() {
        let mut p = PointerController::new();
        assert_eq!(p.move_to([10.0, 20.0], &camera(), 800).unwrap(), PointerOutcome::Hover([10.0, 20.0]));
    }

    #[test]
    fn primary_drag_orbits_and_is_not_a_click() {
        let cam = camera();
        let mut p = PointerController::new();
        p.move_to([100.0, 100.0], &cam, 800).unwrap();
        p.press(PointerButton::Primary);
        let PointerOutcome::Camera(moved) = p.move_to([160.0, 100.0], &cam, 800).unwrap() else {
            panic!("a drag must move the camera");
        };
        assert_ne!(eye(&moved), eye(&cam));
        assert_eq!(p.release(PointerButton::Primary), PointerOutcome::None);
    }

    #[test]
    fn press_and_release_in_place_is_a_click_at_the_cursor() {
        let cam = camera();
        let mut p = PointerController::new();
        p.move_to([50.0, 60.0], &cam, 800).unwrap();
        p.press(PointerButton::Primary);
        p.move_to([51.0, 61.0], &cam, 800).unwrap(); // inside the slop
        assert_eq!(p.release(PointerButton::Primary), PointerOutcome::Click([51.0, 61.0]));
    }

    #[test]
    fn middle_drag_pans_without_changing_the_distance_to_target() {
        let cam = camera();
        let mut p = PointerController::new();
        p.move_to([0.0, 0.0], &cam, 800).unwrap();
        p.press(PointerButton::Middle);
        let PointerOutcome::Camera(panned) = p.move_to([40.0, 0.0], &cam, 800).unwrap() else {
            panic!("pan must move the camera");
        };
        let d = |c: &Camera3| c.look_at().position().to_vector().distance(c.look_at().target().to_vector());
        assert!((d(&panned) - d(&cam)).abs() < 1e-9);
        assert_ne!(eye(&panned), eye(&cam));
        assert_eq!(p.release(PointerButton::Middle), PointerOutcome::None);
    }

    #[test]
    fn wheel_zooms_in_for_positive_notches_and_respects_fitted_limits() {
        let cam = camera();
        let mut p = PointerController::new();
        p.fit_limits_to(&cam);
        let d = |c: &Camera3| c.look_at().position().to_vector().distance(c.look_at().target().to_vector());
        let PointerOutcome::Camera(closer) = p.wheel(1.0, &cam).unwrap() else { panic!() };
        assert!(d(&closer) < d(&cam));
        let PointerOutcome::Camera(floor) = p.wheel(1.0e6, &cam).unwrap() else { panic!() };
        assert!((d(&floor) - d(&cam) * 0.01).abs() < 1e-9 * d(&cam));
    }

    #[test]
    fn other_buttons_do_nothing() {
        let cam = camera();
        let mut p = PointerController::new();
        p.move_to([0.0, 0.0], &cam, 800).unwrap();
        p.press(PointerButton::Other);
        assert_eq!(p.move_to([30.0, 30.0], &cam, 800).unwrap(), PointerOutcome::None);
    }

    fn dist(c: &Camera3) -> f64 {
        c.look_at().position().to_vector().distance(c.look_at().target().to_vector())
    }

    #[test]
    fn one_finger_orbits_and_a_still_tap_clicks() {
        let cam = camera();
        let mut p = PointerController::new();
        p.touch_start(1, [100.0, 100.0]);
        let PointerOutcome::Camera(moved) = p.touch_move(1, [150.0, 100.0], &cam, 800).unwrap() else { panic!() };
        assert_ne!(eye(&moved), eye(&cam));
        assert_eq!(p.touch_end(1, false), PointerOutcome::None);
        p.touch_start(2, [40.0, 50.0]);
        assert_eq!(p.touch_end(2, false), PointerOutcome::Click([40.0, 50.0]));
    }

    #[test]
    fn pinching_out_zooms_in_and_pinching_in_zooms_out() {
        let cam = camera();
        let mut p = PointerController::new();
        p.fit_limits_to(&cam);
        p.touch_start(1, [400.0, 400.0]);
        p.touch_start(2, [500.0, 400.0]);
        let PointerOutcome::Camera(closer) = p.touch_move(2, [600.0, 400.0], &cam, 800).unwrap() else { panic!() };
        assert!(dist(&closer) < dist(&cam));
        // Spacing 200 -> 100: back out.
        let PointerOutcome::Camera(out) = p.touch_move(2, [500.0, 400.0], &closer, 800).unwrap() else { panic!() };
        assert!(dist(&out) > dist(&closer));
    }

    #[test]
    fn two_fingers_moving_together_pan_and_never_tap() {
        let cam = camera();
        let mut p = PointerController::new();
        p.touch_start(1, [400.0, 400.0]);
        p.touch_start(2, [500.0, 400.0]);
        p.touch_move(1, [440.0, 400.0], &cam, 800).unwrap();
        let PointerOutcome::Camera(panned) = p.touch_move(2, [540.0, 400.0], &cam, 800).unwrap() else { panic!() };
        assert_ne!(eye(&panned), eye(&cam));
        assert_eq!(p.touch_end(1, false), PointerOutcome::None);
        assert_eq!(p.touch_end(2, false), PointerOutcome::None);
    }

    #[test]
    fn a_cancelled_touch_is_not_a_tap() {
        let mut p = PointerController::new();
        p.touch_start(1, [10.0, 10.0]);
        assert_eq!(p.touch_end(1, true), PointerOutcome::None);
    }
}
