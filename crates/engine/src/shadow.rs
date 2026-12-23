//! Directional-light shadow mapping (milestone 2 spec: shadows): the light's
//! view-projection matrix and the shadow-map constants. Pure functions, no GPU.

use glam::{Mat4, Vec3, camera};

/// Default side length of the square shadow map, in texels.
pub const DEFAULT_SHADOW_MAP_SIZE: u32 = 2048;

/// Radius of the bounding sphere the light projection covers, centred at the origin:
/// the half diagonal of the 100-unit simulation cube (50 * sqrt(3)) plus 2 units of
/// margin, which is more than the largest sphere radius (1.5).
pub(crate) const SCENE_RADIUS: f32 = 50.0 * 1.732_050_8 + 2.0;

/// Extra depth range in front of and behind the bounding sphere, in world units, so
/// geometry on the sphere's surface never touches the near or far plane.
pub(crate) const DEPTH_MARGIN: f32 = 2.0;

/// Constant depth bias subtracted from the fragment's light-space depth (0..1 range).
pub const DEPTH_BIAS: f32 = 0.0005;

/// Normal offset applied before the shadow lookup, in shadow-map texels.
pub const NORMAL_OFFSET_TEXELS: f32 = 1.0;

/// Orthographic view-projection matrix of a directional light.
///
/// `light_dir` points from the surface towards the light (it need not be unit
/// length, but must not be zero). The light looks at the origin from
/// `SCENE_RADIUS + DEPTH_MARGIN` along `light_dir`; x and y cover
/// `[-SCENE_RADIUS, SCENE_RADIUS]` and depth covers the whole bounding sphere plus
/// `DEPTH_MARGIN` on each side. Output NDC: x and y in [-1, 1] with y up, depth in
/// [0, 1] (0 nearest to the light), matching wgpu.
pub fn light_view_proj(light_dir: Vec3) -> Mat4 {
    light_view_proj_sphere(light_dir, Vec3::ZERO, SCENE_RADIUS)
}

/// The same projection for any bounding sphere (`centre`, `radius`).
pub(crate) fn light_view_proj_sphere(light_dir: Vec3, centre: Vec3, radius: f32) -> Mat4 {
    light_view_proj_box(light_dir, centre, radius, radius + DEPTH_MARGIN)
}

/// Orthographic view-projection of a light that covers `radius` to each side of `centre`
/// across the light and `distance` in front of and behind it along the light.
pub(crate) fn light_view_proj_box(
    light_dir: Vec3,
    centre: Vec3,
    radius: f32,
    distance: f32,
) -> Mat4 {
    let dir = light_dir.normalize_or(Vec3::Y);
    let eye = centre + dir * distance;
    // Any up vector works for a directional light as long as it is not parallel to
    // the view direction.
    let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let view = camera::rh::view::look_at_mat4(eye, centre, up);
    let projection = camera::rh::proj::directx::orthographic(
        -radius,
        radius,
        -radius,
        radius,
        0.0,
        2.0 * distance,
    );
    projection * view
}

/// Size of one shadow-map texel in world units for a map of `size` texels.
pub fn texel_world_size(size: u32) -> f32 {
    2.0 * SCENE_RADIUS / size.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIRECTIONS: [[f32; 3]; 6] = [
        [0.5, 0.8, 0.4],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [1.0, 0.0, 0.0],
        [-0.3, 0.2, -0.9],
        [1.0, 1.0, 1.0],
    ];

    fn project(m: Mat4, p: Vec3) -> Vec3 {
        let clip = m * p.extend(1.0);
        clip.truncate() / clip.w
    }

    fn assert_inside(ndc: Vec3, what: &str) {
        assert!(
            ndc.x >= -1.0 && ndc.x <= 1.0 && ndc.y >= -1.0 && ndc.y <= 1.0,
            "{what}: xy outside [-1, 1]: {ndc}"
        );
        assert!(
            ndc.z >= 0.0 && ndc.z <= 1.0,
            "{what}: z outside [0, 1]: {ndc}"
        );
    }

    #[test]
    fn cube_corners_are_inside_for_known_directions() {
        for dir in DIRECTIONS {
            let m = light_view_proj(Vec3::from(dir));
            for i in 0..8 {
                let corner = Vec3::new(
                    if i & 1 == 0 { -50.0 } else { 50.0 },
                    if i & 2 == 0 { -50.0 } else { 50.0 },
                    if i & 4 == 0 { -50.0 } else { 50.0 },
                );
                assert_inside(project(m, corner), &format!("dir {dir:?}, corner {corner}"));
                // A sphere of the largest radius centred on the corner still fits.
                let outer = corner + corner.normalize() * 1.5;
                assert_inside(project(m, outer), &format!("dir {dir:?}, outer {outer}"));
            }
        }
    }

    #[test]
    fn origin_maps_to_the_centre() {
        for dir in DIRECTIONS {
            let ndc = project(light_view_proj(Vec3::from(dir)), Vec3::ZERO);
            assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5, "{dir:?}: {ndc}");
            assert!((ndc.z - 0.5).abs() < 1e-5, "{dir:?}: {ndc}");
        }
    }

    #[test]
    fn closer_to_the_light_means_smaller_depth() {
        for dir in DIRECTIONS {
            let d = Vec3::from(dir).normalize();
            let m = light_view_proj(d);
            let near = project(m, d * 40.0);
            let far = project(m, -d * 40.0);
            assert!(near.z < far.z, "{dir:?}: {near} vs {far}");
            // Moving along the light direction does not move the point in x/y.
            assert!((near.x - far.x).abs() < 1e-4 && (near.y - far.y).abs() < 1e-4);
        }
    }

    #[test]
    fn bounding_sphere_fills_the_map() {
        let m = light_view_proj(Vec3::Y);
        // Straight down: world x and z span the full map edges.
        let edge = project(m, Vec3::new(SCENE_RADIUS, 0.0, 0.0));
        assert!(
            (edge.x.abs().max(edge.y.abs()) - 1.0).abs() < 1e-4,
            "{edge}"
        );
        assert!((texel_world_size(2048) - 2.0 * SCENE_RADIUS / 2048.0).abs() < 1e-7);
    }
}
