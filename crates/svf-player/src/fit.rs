//! Fitting a camera to a mesh, and the numeric flag parsers the command lines share.

use svf_core::{
    camera::{Camera3, LookAtCamera, PerspectiveProjection, Projection3},
    geometry::TriangleMesh3,
    spatial::{WorldPoint3, WorldVector3},
};

/// The vertical field of view of a fitted camera.
pub const FIT_VERTICAL_FOV: f64 = 45.0_f64.to_radians();

/// Fit a perspective camera to the actual render-mesh bounds using a
/// conservative bounding sphere, including horizontal and vertical FOV.
pub fn fit_camera(mesh: &TriangleMesh3, aspect_ratio: f64) -> Result<Camera3, String> {
    if mesh.vertices().is_empty() {
        return Err("cannot fit camera to an empty render mesh".to_owned());
    }
    if !aspect_ratio.is_finite() || aspect_ratio <= 0.0 {
        return Err("camera aspect ratio must be finite and positive".to_owned());
    }

    let first = mesh.vertices()[0].to_array();
    let mut minimum = first;
    let mut maximum = first;
    for point in &mesh.vertices()[1..] {
        let p = point.to_array();
        for axis in 0..3 {
            minimum[axis] = minimum[axis].min(p[axis]);
            maximum[axis] = maximum[axis].max(p[axis]);
        }
    }

    let center = WorldPoint3::new(
        minimum[0] * 0.5 + maximum[0] * 0.5,
        minimum[1] * 0.5 + maximum[1] * 0.5,
        minimum[2] * 0.5 + maximum[2] * 0.5,
    );
    let diagonal = (maximum[0] - minimum[0])
        .hypot(maximum[1] - minimum[1])
        .hypot(maximum[2] - minimum[2]);
    let radius = (diagonal * 0.5).max(1.0e-6);

    let vertical_half_angle = FIT_VERTICAL_FOV * 0.5;
    let horizontal_half_angle = (vertical_half_angle.tan() * aspect_ratio).atan();
    let limiting_half_angle = vertical_half_angle.min(horizontal_half_angle);
    let distance = radius / limiting_half_angle.sin() * 1.15;
    let near = (distance - radius * 1.5).max(distance * 0.01).max(1.0e-6);
    let far = distance + radius * 1.5;

    if !center.to_vector().is_finite()
        || !distance.is_finite()
        || !near.is_finite()
        || !far.is_finite()
        || far <= near
    {
        return Err("render-mesh bounds cannot produce a finite camera configuration".to_owned());
    }

    let direction_length = 1.0_f64.hypot(0.8).hypot(1.0);
    let direction = [
        1.0 / direction_length,
        0.8 / direction_length,
        1.0 / direction_length,
    ];
    let center_coordinates = center.to_array();
    let position = WorldPoint3::new(
        center_coordinates[0] + direction[0] * distance,
        center_coordinates[1] + direction[1] * distance,
        center_coordinates[2] + direction[2] * distance,
    );
    let pose = LookAtCamera::new(
        position,
        center,
        WorldVector3::new(0.0, 1.0, 0.0),
    ).map_err(|error| format!("camera fit failed: {error}"))?;
    let projection = PerspectiveProjection::new(FIT_VERTICAL_FOV, aspect_ratio, near, far)
        .map_err(|error| format!("camera projection fit failed: {error}"))?;
    let camera = Camera3::new(pose, Projection3::Perspective(projection));
    if camera.view_projection_matrix().to_cols_array().iter()
        .any(|value| !(*value as f32).is_finite())
    {
        return Err("fitted camera matrix exceeds the renderer's finite f32 uniform range".to_owned());
    }
    Ok(camera)
}

pub fn parse_finite_f64(flag: &str, value: Option<&String>) -> Result<f64, String> {
    let value = value.ok_or_else(|| format!("{flag} requires a finite f64 value"))?;
    let parsed = value.parse::<f64>()
        .map_err(|_| format!("invalid {flag} '{value}': expected a finite f64"))?;
    if !parsed.is_finite() {
        return Err(format!("{flag} must be finite"));
    }
    Ok(parsed)
}

pub fn parse_positive_f64(flag: &str, value: Option<&String>) -> Result<f64, String> {
    let value = value.ok_or_else(|| format!("{flag} requires a finite positive f64 value"))?;
    let parsed = value.parse::<f64>()
        .map_err(|_| format!("invalid {flag} '{value}': expected a finite positive f64"))?;
    if !(parsed.is_finite() && parsed > 0.0) {
        return Err(format!("{flag} must be finite and greater than zero"));
    }
    Ok(parsed)
}
