//! Renderer of the car scene (spec section 3.12): the car body and wheels (from the loaded
//! model, or generated in code) and the boxes, each mesh with its own vertex buffer,
//! transform, colour and material, lit by the sun and the sky, shadowed by the sun (one
//! shadow map tight around the driven car, one wide), with a sky behind, seen from a chase
//! camera, or from a free camera in edit mode. The body's buffers are rewritten only when
//! its shape has changed.
//!
//! `CarRenderer` holds the scene: the device, the pipelines, the uniforms, the shadow
//! maps, the ground and obstacle meshes (`SceneMeshes`), the debris, the cameras, the sun
//! and the highlight. Each car of `CarSim::cars` has a `CarGpu` with its own meshes and
//! buffers, built from its model and updated from its `CarView`. When several bodies have
//! changed, one is rebuilt a frame (`next_rebuild`).

use std::cmp::Reverse;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Mat3A, Mat4, Quat, Vec3, camera};
use winit::window::Window;

use crate::breakage::{Breakage, PaneKind, PaneState};
use crate::car::{
    CAR_REST_HEIGHT, CarSim, CarView, GROUND, Layout, MAX_CARS, MAX_OBSTACLES, ObstacleKind, Pose,
};
use crate::car_body::{
    CABIN_COLOUR_COUNT, DARK, Faces, GLASS, HEADLIGHT, LOOK_COUNT, PAINT, PART_COUNT, PartKind,
    Surface, TAILLIGHT, TRIM,
};
use crate::car_type::CarType;
use crate::debris::{MAX_PIECES, MAX_SPARKS, Material, Particle};
use crate::editor::gizmo::Camera;
use crate::editor::{self, Object, Ray};
use crate::engine_bay::{self, BAY_COLOUR_COUNT, BayMesh, EngineBay};
use crate::fly_camera::{FlyCamera, FlyInput};
use crate::gpu::{self, CLEAR_COLOR, DEPTH_FORMAT, Gpu};
use crate::lattice::{Lattice, Moved, NormalTurns};
use crate::orbit_camera::OrbitCamera;
use crate::parts::PartState;
use crate::profile::{DrawCount, Phase, RenderStats};
use crate::renderer::RenderOptions;
use crate::shading::{self, FaceStarts, Shading};
use crate::shadow;
use crate::side_crease::MAX_RIDGES;
use crate::sun::Sun;
use crate::ui_layer::UiLayer;
use crate::vehicle::{WHEEL_COUNT, WHEEL_RADIUS, WHEEL_WIDTH};

/// File name of the car scene's shader in `assets/shaders/`.
pub const SHADER_FILE: &str = "car.wgsl";

/// Half width of the wide shadow map around the car, across the light (ground beyond it
/// is lit).
const SHADOW_RADIUS: f32 = 40.0;
/// Half width of the sharp shadow map: the car with its open doors. Its shadow lies along
/// the light, so it falls inside at any sun elevation.
const NEAR_SHADOW_RADIUS: f32 = 4.5;
/// Depth of both maps to each side of their centre, long enough for a low sun.
const SHADOW_DEPTH: f32 = 100.0;
/// Normal offset of the shadow lookup, in texels of the map.
const SHADOW_OFFSET_TEXELS: f32 = 2.5;
/// Depth bias of the lookups, in metres along the light.
const NEAR_BIAS: f32 = 0.006;
const FAR_BIAS: f32 = 0.03;
/// Slope-scaled depth bias of the shadow passes.
const SHADOW_SLOPE_BIAS: f32 = 1.5;
/// Share of the sky light that the car takes from the ground right below it.
const CONTACT_SHADE: f32 = 0.6;

/// By colour of the engine bay, as `engine_bay` orders them.
const BAY_MATERIALS: [f32; BAY_COLOUR_COUNT] = [
    GLOSSY_PAINT,
    METAL,
    MATTE,
    MATTE,
    MATTE,
    MATTE,
    MATTE,
    MATTE,
];

/// Material codes, as in `car.wgsl`.
const MATTE: f32 = 0.0;
const GLOW: f32 = -1.0;
const GLOSSY_PAINT: f32 = -2.0;
const MIRROR_CHROME: f32 = -3.0;
const LENS: f32 = -4.0;
const METAL: f32 = -5.0;
const DARK_METAL: f32 = -6.0;
/// By look of the body surface: paint, glass (lenses), trim, chrome, lamps, dark.
const LOOK_MATERIALS: [f32; LOOK_COUNT] =
    [GLOSSY_PAINT, LENS, MATTE, MIRROR_CHROME, LENS, LENS, MATTE];

const FOV_Y_DEGREES: f32 = 60.0;
const NEAR_PLANE: f32 = 0.1;
const FAR_PLANE: f32 = 500.0;

/// The camera sits this far to the side of straight behind, so the impact stays visible.
const CHASE_SIDE_DEGREES: f32 = -25.0;
/// How fast the camera swings after the car's heading, per second.
const CHASE_TURN_RATE: f32 = 3.0;

/// Floats per vertex: position (3) + normal (3).
const FLOATS_PER_VERTEX: usize = 6;
/// Floats per window vertex: position (3) + place in the pane and code (3) + normal (3).
const FLOATS_PER_WINDOW_VERTEX: usize = 9;
/// Floats per box: model matrix (16) + colour (3) + checker cell size (1).
const FLOATS_PER_INSTANCE: usize = 20;
/// Floats of one ridge in the block of side creases, and of that whole block (the count
/// first); mirrors `Creases` in `car.wgsl`.
const RIDGE_FLOATS: usize = 12;
const CREASE_FLOATS: usize = 4 + MAX_RIDGES * RIDGE_FLOATS;

/// The meshes of paint: the body's and each part's. Only they show side creases.
const PAINT_MESHES: usize = 1 + PART_COUNT;

/// Which of the paint meshes the mesh `index` is, if it is one.
fn paint_slot(index: usize) -> Option<usize> {
    if index == PAINT {
        return Some(0);
    }
    let part = index.checked_sub(WINDOW_MESH + 1)?;
    (part % PART_MESHES == PAINT).then_some(1 + part / PART_MESHES)
}

/// The mesh of the paint mesh `slot`.
fn paint_mesh(slot: usize) -> usize {
    slot.checked_sub(1)
        .map_or(PAINT, |part| WINDOW_MESH + 1 + part * PART_MESHES + PAINT)
}

/// Floats per vertex of the paint's second buffer: the undamaged position (3) and the
/// index of the body point (1), which finds its paint damage.
const REST_FLOATS: usize = 4;
/// Words per body point of the paint damage (`PaintDamage::pack`).
const PAINT_WORDS: usize = 2;

/// Appends the undamaged positions and point indices of the corners of the triangles
/// passing `keep`, in the order of `shaded_vertices`.
fn rest_vertices(
    faces: &Faces,
    rest: &[Vec3],
    keep: impl Fn(usize, Option<PartKind>) -> bool,
    out: &mut Vec<f32>,
) {
    for (index, (triangle, &part)) in faces.triangles.iter().zip(&faces.parts).enumerate() {
        if keep(index, part) {
            for &i in triangle {
                out.extend_from_slice(&rest[i as usize].to_array());
                // Exact: there are far fewer points than 2^24.
                out.push(i as f32);
            }
        }
    }
}

/// Floats of the shade under one car in the uniform block: its centre (x, z) and heading
/// (x, z), then its strength and three unused; mirrors `ContactShade` in `car.wgsl`.
const CONTACT_FLOATS: usize = 8;
/// Where the number of shades under cars begins in the uniform block; their entries follow.
const CONTACT_START: usize = 84;
/// Floats in the uniform block; mirrors `Uniforms` in `car.wgsl`.
const UNIFORM_FLOATS: usize = CONTACT_START + 4 + MAX_CARS * CONTACT_FLOATS;
/// Meshes of one detachable part: one per look, one per cabin colour (a door's card), its
/// broken lamps, and last its windows.
const PART_MESHES: usize = LOOK_COUNT + CABIN_COLOUR_COUNT + 2;
/// The meshes of one car: the body (one per look), the tyre, the hub and the brake disc of
/// each wheel, hub bar, the dark surface under removable parts, the generated body's seats,
/// the door jambs and the model's interior (one per cabin colour), the engine bay and the
/// engine (one per bay colour), the underbody, the running gear and each wheel's caliper
/// (again one per bay colour), the broken lamps and the windows of the body, and the
/// meshes of each part. The ground and the obstacles are the scene's (`SceneMeshes`).
const CAR_MESH_COUNT: usize = WINDOW_MESH + 1 + PART_MESHES * PartKind::ALL.len();
/// Index of the first tyre; the hubs and the brake discs follow, one per wheel each.
const TYRE_MESH: usize = LOOK_COUNT;
/// Index of the hub bar, after the wheels' own meshes.
const BAR_MESH: usize = TYRE_MESH + 3 * WHEEL_COUNT;
/// Index of the dark body mesh.
const INNER_MESH: usize = BAR_MESH + 1;
/// Index of the generated body's seats and dashboard.
const CABIN_MESH: usize = INNER_MESH + 1;
/// Indices of the body's lining and of the model's interior, one mesh per cabin colour.
const LINING_MESH: usize = CABIN_MESH + 1;
const INTERIOR_MESH: usize = LINING_MESH + CABIN_COLOUR_COUNT;
/// Index of the engine bay's meshes, one per colour, followed by the engine's.
const BAY_MESH: usize = INTERIOR_MESH + CABIN_COLOUR_COUNT;
/// Indices of the underbody's meshes, one per colour, followed by the running gear's and
/// by each caliper's.
const UNDERBODY_MESH: usize = BAY_MESH + 2 * BAY_COLOUR_COUNT;
const GEAR_MESH: usize = UNDERBODY_MESH + BAY_COLOUR_COUNT;
const CALIPER_MESH: usize = GEAR_MESH + BAY_COLOUR_COUNT;
/// Indices of the body's broken lamps and of its windows; the part meshes follow them.
const CRACK_MESH: usize = CALIPER_MESH + WHEEL_COUNT * BAY_COLOUR_COUNT;
const WINDOW_MESH: usize = CRACK_MESH + 1;
/// The obstacle meshes: one per kind, in the order of `ObstacleKind::ALL`, drawn once per
/// obstacle of its kind.
const KIND_COUNT: usize = ObstacleKind::ALL.len();
/// How often each of a car's meshes is drawn, in mesh order: once, except the hub bar.
const MESH_INSTANCES: [u32; CAR_MESH_COUNT] = {
    let mut instances = [1; CAR_MESH_COUNT];
    instances[BAR_MESH] = WHEEL_COUNT as u32;
    instances
};
/// The instances of one car, in mesh order.
const CAR_INSTANCES: usize = CAR_MESH_COUNT + WHEEL_COUNT - 1;
/// The instances of the scene: the ground, then the obstacles, which share
/// `MAX_OBSTACLES`.
const SCENE_INSTANCES: usize = 1 + MAX_OBSTACLES;
/// The colour of the ground.
const GROUND_COLOUR: [f32; 3] = [0.35, 0.36, 0.34];
/// The checker cell size of the ground (m).
const GROUND_CHECKER: f32 = 2.0;
/// The selected object's colours are mixed this far towards the highlight colour.
const HIGHLIGHT_COLOUR: [f32; 3] = [1.0, 0.9, 0.15];
const HIGHLIGHT_SHARE: f32 = 0.45;
/// Colours of the generated car; a loaded model brings its own.
const PAINT_COLOUR: [f32; 3] = [0.75, 0.08, 0.05];
const GLASS_COLOUR: [f32; 3] = [0.08, 0.12, 0.16];
const INNER_COLOUR: [f32; 3] = [0.025, 0.022, 0.02];
const TYRE_COLOUR: [f32; 3] = [0.03, 0.03, 0.035];
const HUB_COLOUR: [f32; 3] = [0.6, 0.6, 0.62];
/// The colour of each kind of obstacle.
fn obstacle_colour(kind: ObstacleKind) -> [f32; 3] {
    match kind {
        ObstacleKind::Wall => [0.55, 0.5, 0.42],
        ObstacleKind::Pillar => [0.85, 0.6, 0.1],
        ObstacleKind::Ramp => [0.45, 0.32, 0.2],
        ObstacleKind::ThinPillar => [0.1, 0.45, 0.75],
        ObstacleKind::NarrowBarrier => [0.8, 0.8, 0.76],
        ObstacleKind::LowBlock => [0.2, 0.55, 0.3],
    }
}
/// Sides of the wheel cylinder.
const WHEEL_SEGMENTS: u32 = 24;
/// The hub bar across a wheel shows that it turns; it sticks out of both faces.
const HUB_HALF: Vec3 = Vec3::new(0.19, 0.035, WHEEL_WIDTH * 0.5 + 0.01);

/// Seats and dashboard of the generated body, as centre and half extents in the car frame. All inside the
/// rigid core's footprint, which is never dented.
const CABIN_BOXES: [(Vec3, Vec3); 4] = [
    (Vec3::new(0.0, 0.14, -0.36), Vec3::new(0.07, 0.26, 0.21)),
    (Vec3::new(0.0, 0.14, 0.36), Vec3::new(0.07, 0.26, 0.21)),
    (Vec3::new(-0.72, 0.1, 0.0), Vec3::new(0.09, 0.22, 0.54)),
    (Vec3::new(0.55, 0.06, 0.0), Vec3::new(0.1, 0.05, 0.55)),
];
/// Triangles of `CABIN_BOXES`.
const CABIN_TRIANGLES: usize = 12 * CABIN_BOXES.len();
/// Vertices of the shard drawn for every piece and spark.
const SHARD_VERTICES: u32 = 6;
/// Colours of the debris that does not take the car's own.
const SHARD_COLOUR: [f32; 3] = [0.45, 0.66, 0.7];
const SPARK_COLOUR: [f32; 3] = [1.0, 0.72, 0.22];

/// Whether the mesh at `index` holds broken lamps.
fn is_crack_mesh(index: usize) -> bool {
    index >= CRACK_MESH && (index - CRACK_MESH).is_multiple_of(PART_MESHES)
}

/// Whether the mesh at `index` holds windows, intact or cracked: blended over everything
/// opaque, and left out of the shadow pass.
fn is_window_mesh(index: usize) -> bool {
    index >= WINDOW_MESH && (index - WINDOW_MESH).is_multiple_of(PART_MESHES)
}

/// The shard: an irregular triangle in the xz plane, one metre across, seen from both
/// sides.
fn shard_mesh() -> [f32; SHARD_VERTICES as usize * FLOATS_PER_VERTEX] {
    let [a, b, c] = [[-0.5, -0.35], [0.5, -0.1], [-0.1, 0.5]];
    let mut out = [0.0; SHARD_VERTICES as usize * FLOATS_PER_VERTEX];
    let corners = [
        (a, 1.0),
        (c, 1.0),
        (b, 1.0),
        (a, -1.0),
        (b, -1.0),
        (c, -1.0),
    ];
    for (chunk, ([x, z], up)) in out
        .as_chunks_mut::<FLOATS_PER_VERTEX>()
        .0
        .iter_mut()
        .zip(corners)
    {
        *chunk = [x, 0.0, z, 0.0, up, 0.0];
    }
    out
}

/// Which of the pane meshes is being filled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Panes {
    /// Intact and cracked windows.
    Windows,
    /// Broken lamps.
    BrokenLamps,
}

/// The code by which `car.wgsl` tells what to draw on a pane, if it belongs to `panes`.
fn pane_code(panes: Panes, kind: PaneKind, state: PaneState) -> Option<f32> {
    match (panes, kind, state) {
        (Panes::Windows, PaneKind::Window, PaneState::Cracked) => Some(0.0),
        (Panes::BrokenLamps, PaneKind::Headlight, PaneState::Broken) => Some(1.0),
        (Panes::BrokenLamps, PaneKind::TailLamp, PaneState::Broken) => Some(2.0),
        (Panes::Windows, PaneKind::Window, PaneState::Intact) => Some(3.0),
        _ => None,
    }
}

/// Appends the windows or the broken lamps among the triangles of the parts passing
/// `keep`, at `points`. Instead of a normal each vertex gets its place in its pane
/// (metres) and a code: what to draw plus a fraction that varies the crack pattern.
/// The vertices of windows are followed by their smooth normal, from `shading`.
fn pane_vertices(
    panes: Panes,
    surface: &Surface,
    (shading, starts, turns): (&Shading, &FaceStarts, &[Mat3A]),
    (points, rest): (&[Vec3], &[Vec3]),
    breakage: &Breakage,
    keep: impl Fn(Option<PartKind>) -> bool,
    out: &mut Vec<f32>,
) {
    for look in [GLASS, HEADLIGHT, TAILLIGHT] {
        let faces = &surface.looks[look];
        for (index, (triangle, &part)) in faces.triangles.iter().zip(&faces.parts).enumerate() {
            let Some(pane) = breakage.pane_of(look, index) else {
                continue;
            };
            let Some(code) = pane_code(panes, pane.kind, pane.state) else {
                continue;
            };
            if !keep(part) {
                continue;
            }
            let seed = (pane.area * 137.0).fract();
            let normals = (panes == Panes::Windows)
                .then(|| shading.turned_normals(starts.looks[look] + index, turns));
            for (corner, &i) in triangle.iter().enumerate() {
                let [u, v] = pane.plane_position(rest[i as usize]);
                out.extend_from_slice(&points[i as usize].to_array());
                out.extend_from_slice(&[u, v, code + seed * 0.9]);
                if let Some(normals) = normals {
                    out.extend_from_slice(&normals[corner].to_array());
                }
            }
        }
    }
}

/// Follows the car from behind, seen from where the player's orbit puts it. The position follows the car exactly; only the
/// heading is smoothed, over simulation time, so it does not depend on the frame rate.
#[derive(Default)]
struct ChaseCamera {
    /// Smoothed car heading (angle from +x towards +z) and the time it belongs to.
    state: Option<(f32, f32)>,
}

impl ChaseCamera {
    /// Returns the eye and the look-at point for the car at `pose` at time `time`.
    fn update(&mut self, pose: Pose, time: f32, orbit: &OrbitCamera) -> (Vec3, Vec3) {
        let forward = pose.rotation * Vec3::X;
        // A car standing on its nose or tail has no usable heading.
        let heading = (forward.x.hypot(forward.z) > 0.3).then(|| f32::atan2(forward.z, forward.x));
        let yaw = match self.state {
            // Time going backwards means the scene was reset: snap instead.
            Some((yaw, last)) if time >= last => heading.map_or(yaw, |target| {
                let difference = (target - yaw + PI).rem_euclid(TAU) - PI;
                yaw + difference * (1.0 - (-CHASE_TURN_RATE * (time - last)).exp())
            }),
            _ => heading.unwrap_or(0.0),
        };
        self.state = Some((yaw, time));
        let angle = yaw + CHASE_SIDE_DEGREES.to_radians();
        (pose.position + orbit.eye_offset(angle), pose.position)
    }
}

/// Vertex data (position, normal) and indices of a box centred at its local origin,
/// with four vertices per face and counter-clockwise front faces.
fn box_mesh(half: Vec3) -> (Vec<f32>, Vec<u32>) {
    let mut vertices = Vec::with_capacity(24 * FLOATS_PER_VERTEX);
    let mut indices = Vec::with_capacity(36);
    let mut first = 0;
    for axis in 0..3 {
        for sign in [-1.0_f32, 1.0] {
            let mut normal = Vec3::ZERO;
            normal[axis] = sign;
            // Two tangents with u x v = normal.
            let mut u = Vec3::ZERO;
            u[(axis + 1) % 3] = sign;
            let v = normal.cross(u);
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let position = (normal + u * a + v * b) * half;
                vertices.extend_from_slice(&position.to_array());
                vertices.extend_from_slice(&normal.to_array());
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            first += 4;
        }
    }
    (vertices, indices)
}

/// Vertex data and indices of a closed cylinder centred at its local origin, with its
/// axis along z and counter-clockwise front faces.
fn cylinder_mesh(radius: f32, half_width: f32, segments: u32) -> (Vec<f32>, Vec<u32>) {
    let vertex_count = (4 * segments + 2) as usize;
    let mut vertices = Vec::with_capacity(vertex_count * FLOATS_PER_VERTEX);
    let mut indices = Vec::with_capacity(12 * segments as usize);
    let mut push = |position: Vec3, normal: Vec3| {
        vertices.extend_from_slice(&position.to_array());
        vertices.extend_from_slice(&normal.to_array());
    };
    let rim = |i: u32| {
        let angle = TAU * i as f32 / segments as f32;
        Vec3::new(angle.cos(), angle.sin(), 0.0)
    };
    let side = Vec3::Z * half_width;
    // Side: a pair of vertices per rim point, with a radial normal.
    for i in 0..segments {
        push(rim(i) * radius - side, rim(i));
        push(rim(i) * radius + side, rim(i));
        let (a, b) = (2 * i, 2 * ((i + 1) % segments));
        indices.extend([a, b, b + 1, a, b + 1, a + 1]);
    }
    // Two caps: a centre and its own rim, with the axis as normal.
    for (cap, sign) in [(0, -1.0_f32), (1, 1.0)] {
        let centre = 2 * segments + cap * (segments + 1);
        let normal = Vec3::Z * sign;
        push(side * sign, normal);
        for i in 0..segments {
            push(rim(i) * radius + side * sign, normal);
            let (a, b) = (centre + 1 + i, centre + 1 + (i + 1) % segments);
            if sign > 0.0 {
                indices.extend([centre, a, b]);
            } else {
                indices.extend([centre, b, a]);
            }
        }
    }
    (vertices, indices)
}

/// The points and normals of one of the engine bay's meshes, kept so that a crash does not
/// allocate. The normals are those without the body's bending, which `turns` adds.
struct BayBuffers {
    points: Vec<Vec3>,
    shading: Shading,
    turns: NormalTurns,
}

impl BayBuffers {
    fn new(mesh: &BayMesh) -> Self {
        let faces = mesh.faces.iter().flatten().map(|&face| (face, 0));
        let mut shading = Shading::new(mesh.points.len(), faces);
        shading.update(&mesh.points, |_| true);
        Self {
            points: mesh.points.clone(),
            shading,
            turns: NormalTurns::new(mesh.points.len()),
        }
    }

    /// Writes `source` at the current points into `meshes`, one per colour.
    fn upload(&self, gpu: &Gpu, source: &BayMesh, meshes: &mut [Mesh], out: &mut Vec<f32>) {
        let mut first = 0;
        for (mesh, faces) in meshes.iter_mut().zip(&source.faces) {
            out.clear();
            for face in first..first + faces.len() {
                self.shading.push(face, &self.points, self.turns.get(), out);
            }
            first += faces.len();
            mesh.write(gpu, out);
        }
    }
}

/// The welded points of rigid triangles that the body's bending moves and their unbent
/// normals, kept so that a crash does not allocate.
struct RigidBuffers {
    rest: Vec<Vec3>,
    points: Vec<Vec3>,
    faces: usize,
    shading: Shading,
    turns: NormalTurns,
}

impl RigidBuffers {
    fn new(triangles: &[[Vec3; 3]]) -> Self {
        let (points, faces) = shading::weld(triangles);
        let mut shading = Shading::new(points.len(), faces.into_iter().map(|face| (face, 0)));
        shading.update(&points, |_| true);
        Self {
            rest: points.clone(),
            turns: NormalTurns::new(points.len()),
            points,
            faces: triangles.len(),
            shading,
        }
    }

    /// Writes the triangles as bent by `lattice` into `mesh`. Returns the time the normal
    /// turns took.
    fn upload(
        &mut self,
        gpu: &Gpu,
        lattice: &Lattice,
        mesh: &mut Mesh,
        out: &mut Vec<f32>,
    ) -> Duration {
        for (point, &at) in self.points.iter_mut().zip(&self.rest) {
            *point = at + lattice.offset(at);
        }
        let start = Instant::now();
        self.turns.update(lattice, &self.rest, Moved::WithBody);
        let turned = start.elapsed();
        out.clear();
        for face in 0..self.faces {
            self.shading.push(face, &self.points, self.turns.get(), out);
        }
        mesh.write(gpu, out);
        turned
    }
}

/// The meshes of an engine bay or underside mesh that never changes, one per colour;
/// empty ones where there is nothing.
fn static_bay_meshes(gpu: &Gpu, source: Option<&BayMesh>) -> [Mesh; BAY_COLOUR_COUNT] {
    let source = source.filter(|mesh| !mesh.points.is_empty());
    let mut meshes = std::array::from_fn(|colour| {
        empty_mesh(
            gpu,
            source.map_or(0, |mesh| mesh.faces[colour].len()).max(1),
        )
    });
    if let Some(source) = source {
        BayBuffers::new(source).upload(gpu, source, &mut meshes, &mut Vec::new());
    }
    meshes
}

/// Appends triangles to `out`, unshared and with their face normals, so that creases show.
fn flat_vertices(triangles: impl Iterator<Item = [Vec3; 3]>, out: &mut Vec<f32>) {
    for [a, b, c] in triangles {
        let normal = (b - a).cross(c - a).normalize_or_zero();
        for position in [a, b, c] {
            out.extend_from_slice(&position.to_array());
            out.extend_from_slice(&normal.to_array());
        }
    }
}

/// Appends the triangles of `parts` passing `keep`, at `points` and smoothly shaded. The
/// first of them is face `first` of `shading`.
fn shaded_vertices(
    shading: &Shading,
    first: usize,
    (points, turns): (&[Vec3], &[Mat3A]),
    parts: &[Option<PartKind>],
    keep: impl Fn(usize, Option<PartKind>) -> bool,
    out: &mut Vec<f32>,
) {
    for (index, &part) in parts.iter().enumerate() {
        if keep(index, part) {
            shading.push(first + index, points, turns, out);
        }
    }
}

/// A mesh with room for `triangles` unshared triangles, so far not drawn.
fn empty_mesh(gpu: &Gpu, triangles: usize) -> Mesh {
    empty_mesh_of(gpu, triangles, FLOATS_PER_VERTEX)
}

/// The same for vertices of `stride` floats.
fn empty_mesh_of(gpu: &Gpu, triangles: usize, stride: usize) -> Mesh {
    let data = (
        vec![0.0; 3 * stride * triangles],
        (0..3 * triangles as u32).collect(),
    );
    let mut mesh = Mesh::new(gpu, data);
    mesh.index_count = 0;
    mesh.stride = stride;
    mesh
}

/// A mesh of fixed triangles, unshared and smoothly shaded.
fn static_mesh(gpu: &Gpu, triangles: &[[Vec3; 3]]) -> Mesh {
    let mut vertices = Vec::with_capacity(triangles.len() * 3 * FLOATS_PER_VERTEX);
    shading::smooth_vertices(triangles, &mut vertices);
    let mut mesh = empty_mesh(gpu, triangles.len());
    mesh.write(gpu, &vertices);
    mesh
}

/// GPU buffers of one mesh. The vertex buffer is in metres in the mesh's own frame and is
/// writable, so the car's can be rewritten when it is dented.
#[derive(Clone)]
struct Mesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    /// Floats per vertex.
    stride: usize,
    /// Time spent in `write` since `CarGpu::update_body` last read it.
    write_time: Duration,
}

impl Mesh {
    /// Replaces the mesh's triangles by unshared ones; no more than it was created with.
    fn write(&mut self, gpu: &Gpu, vertices: &[f32]) {
        self.index_count = (vertices.len() / self.stride) as u32;
        if !vertices.is_empty() {
            let start = Instant::now();
            gpu.queue
                .write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(vertices));
            self.write_time += start.elapsed();
        }
    }

    fn new(gpu: &Gpu, (vertices, indices): (Vec<f32>, Vec<u32>)) -> Self {
        let buffer = |label, data: &[u8], usage| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: data.len() as wgpu::BufferAddress,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, data);
            buffer
        };
        Self {
            vertex_buffer: buffer(
                "car scene vertices",
                bytemuck::cast_slice(&vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            index_buffer: buffer(
                "car scene indices",
                bytemuck::cast_slice(&indices),
                wgpu::BufferUsages::INDEX,
            ),
            index_count: indices.len() as u32,
            stride: FLOATS_PER_VERTEX,
            write_time: Duration::ZERO,
        }
    }
}

/// Where the time of one mesh rebuild went.
#[derive(Default)]
struct RebuildTimes {
    normals: Duration,
    turns: Duration,
    writes: Duration,
}

/// Runs `work` and adds the time it took to `total`.
fn timed<T>(total: &mut Duration, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = work();
    *total += start.elapsed();
    result
}

struct Pipelines {
    /// Ground, obstacles and debris.
    main: wgpu::RenderPipeline,
    /// The car's meshes, from both sides.
    car: wgpu::RenderPipeline,
    paint: wgpu::RenderPipeline,
    /// Broken lamps.
    crack: wgpu::RenderPipeline,
    /// Windows, blended: first the panes seen from inside, which are the far ones, then
    /// those seen from outside.
    far_glass: wgpu::RenderPipeline,
    near_glass: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    car_shadow: wgpu::RenderPipeline,
    far_shadow: wgpu::RenderPipeline,
    far_car_shadow: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
}

struct Layouts {
    /// Group 0: the uniform block (both passes).
    uniforms: wgpu::BindGroupLayout,
    /// Group 1 (main pass only): the two shadow maps and the comparison sampler.
    shadow_map: wgpu::BindGroupLayout,
    /// Group 2 (paint only): the ridges of the side creases and the paint damage.
    creases: wgpu::BindGroupLayout,
}

/// What the meshes of a car's body were last made from, to redo only what has changed.
#[derive(Clone, Copy, PartialEq)]
struct BodyInputs {
    /// `CarSim::restarts`: after a rebuilt scene everything is made again.
    restarts: u64,
    /// `CarView::damage_version`, `Breakage::version` and `CarView::parts_version`.
    version: (u64, u64, u64),
    /// `Lattice::version`.
    lattice: u64,
    parts: [PartInputs; PART_COUNT],
}

/// What the meshes of one part were made from, beside the bend of the car.
#[derive(Clone, Copy, PartialEq)]
struct PartInputs {
    state: PartState,
    /// `Part::drawn_for`: which drawn points it has.
    drawn_for: (u64, PartState),
    /// The sum of the states of its panes while it is not attached; they only go up.
    glass: u32,
}

/// Which meshes of the body have to be made again.
#[derive(Debug, PartialEq)]
struct Redo {
    /// The body was dented or bent.
    dent: bool,
    /// The bend alone, which is all that moves the running gear and the seats.
    lattice: bool,
    /// A window or lamp cracked or broke.
    glass: bool,
    /// A part came loose or off the body.
    missing: bool,
    /// By part: its own meshes.
    parts: [bool; PART_COUNT],
}

impl BodyInputs {
    fn of(car: CarView, restarts: u64) -> Self {
        let parts = car.detachable_parts();
        let breakage = car.breakage();
        Self {
            restarts,
            version: CarGpu::version_of(car),
            lattice: car.lattice().version(),
            parts: std::array::from_fn(|i| {
                let part = &parts[i];
                let detached = part.state() != PartState::Attached;
                let own = breakage
                    .panes()
                    .iter()
                    .filter(|pane| detached && pane.part == Some(part.kind()));
                PartInputs {
                    state: part.state(),
                    drawn_for: part.drawn_for(),
                    glass: own.map(|pane| pane.state as u32).sum(),
                }
            }),
        }
    }

    /// What differs from `built`, which is `None` before the first upload.
    fn redo(&self, built: Option<&Self>) -> Redo {
        let Some(built) = built.filter(|built| built.restarts == self.restarts) else {
            return Redo {
                dent: true,
                lattice: true,
                glass: true,
                missing: true,
                parts: [true; PART_COUNT],
            };
        };
        let lattice = built.lattice != self.lattice;
        let attached = |part: &PartInputs| part.state == PartState::Attached;
        Redo {
            dent: lattice || built.version.0 != self.version.0,
            lattice,
            glass: built.version.1 != self.version.1,
            missing: built
                .parts
                .iter()
                .map(attached)
                .ne(self.parts.iter().map(attached)),
            // A hanging part is shaded with the car's bend; one that is off keeps its own.
            parts: std::array::from_fn(|i| {
                let now = &self.parts[i];
                built.parts[i] != *now || (lattice && now.state == PartState::Loose)
            }),
        }
    }
}

/// What the GPU holds of one car: the meshes of its body, wheels and interior made from
/// its type's model, its instances, the buffers of its paint and side creases, and what
/// rebuilding the body needs. Built again when the car's type changes
/// (`CarRenderer::sync_cars`).
struct CarGpu {
    /// The type of the car whose model these were made from.
    car_type: CarType,
    /// In instance order, as listed at `CAR_MESH_COUNT`.
    meshes: [Mesh; CAR_MESH_COUNT],
    /// The car's instances (`CAR_INSTANCES`), in mesh order.
    instance_buffer: wgpu::Buffer,
    /// The undamaged positions of the vertices of each paint mesh, which place the side
    /// creases on it.
    rest_buffers: [wgpu::Buffer; PAINT_MESHES],
    /// The folded ridges of the car's sides (`write_creases`).
    crease_buffer: wgpu::Buffer,
    /// The crease and paint damage buffers, for the paint pipeline.
    crease_bind_group: wgpu::BindGroup,
    /// The paint damage of every body point (`PaintDamage::pack`), the words last packed,
    /// and `CarSim::restarts` and `PaintDamage::version` of the uploaded damage.
    paint_buffer: wgpu::Buffer,
    paint_words: Vec<u32>,
    paint_version: Option<(u64, u64)>,
    /// What the uploaded body was made from; `None` before the first upload.
    body_inputs: Option<BodyInputs>,
    /// `CarSim::restarts` when the body was last brought up to date or found so.
    body_restarts: u64,
    /// Frames the body's rebuild has been put off (`next_rebuild`).
    body_waited: u32,
    /// Whether the meshes were made from a model, not from the generated body.
    modelled: bool,
    /// By look of the body surface.
    colours: [[f32; 3]; LOOK_COUNT],
    tyre_colour: [f32; 3],
    hub_colour: [f32; 3],
    disc_colour: [f32; 3],
    cabin_colours: [[f32; 3]; CABIN_COLOUR_COUNT],
    bay_colours: [[f32; 3]; BAY_COLOUR_COUNT],
    /// Of the engine bay and of the engine; `None` if the model has no bay.
    bay: Option<[BayBuffers; 2]>,
    /// Of the underbody, which bends; `None` if the model has none. The calipers are
    /// uploaded once.
    underbody: Option<BayBuffers>,
    /// Of the running gear, which goes with the wheels as the body bends.
    gear: Option<BayBuffers>,
    /// Of the model's seats and dashboard, by colour; empty without them.
    cabin: [RigidBuffers; CABIN_COLOUR_COUNT],
    /// Normals of the body without its bending, which `turns` adds, and where its lists
    /// of faces begin.
    shading: Shading,
    turns: NormalTurns,
    face_starts: FaceStarts,
    /// For each body point, the part it lies inside of (see `Surface::interior_points`).
    interior: Vec<Option<PartKind>>,
}

pub struct CarRenderer {
    gpu: Gpu,
    layouts: Layouts,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    /// The sharp shadow map around the driven car and the wide one.
    near_shadow_view: wgpu::TextureView,
    far_shadow_view: wgpu::TextureView,
    shadow_bind_group: wgpu::BindGroup,
    shadows_enabled: bool,
    shadow_size: u32,
    /// `None` when the shader is missing or invalid; nothing is drawn then.
    pipelines: Option<Pipelines>,
    /// The ground and the obstacles.
    scene: SceneMeshes,
    /// One per car of the scene, in the order of `CarSim::cars`.
    cars: Vec<CarGpu>,
    /// Scratch space for rebuilding a car's vertices, shared by the cars.
    scratch: Vec<f32>,
    shard_buffer: wgpu::Buffer,
    debris_buffer: wgpu::Buffer,
    /// Scratch space for the instances of the debris.
    debris_instances: Vec<f32>,
    camera: ChaseCamera,
    /// The driven car of the last frame: the chase camera snaps when it changes.
    driven: usize,
    /// `CarSim::roster` of the last frame: the cars are built anew when it changes.
    roster: u64,
    orbit: OrbitCamera,
    /// Eye and target of the last frame, for picking; `None` before the first one.
    view: Option<(Vec3, Vec3)>,
    /// Whether the editor is in edit mode.
    editing: bool,
    /// The free camera of edit mode, from its first frame on.
    fly: Option<FlyCamera>,
    highlight: Option<Object>,
    sun: Sun,
    assets_dir: Option<PathBuf>,
    /// What is measured, if `enable_stats` was called.
    stats: Option<Box<RenderStats>>,
}

impl CarGpu {
    /// The GPU data for `car`: its body, wheels, interior and underside from its model.
    /// The body is filled by the first `update_body`; `scratch` gets room for it. The
    /// meshes that are never rewritten (tyres, hubs, discs, calipers) are taken from
    /// `donor`, a car of the same type and source, if there is one.
    fn new(
        gpu: &Gpu,
        layouts: &Layouts,
        car: CarView,
        donor: Option<&CarGpu>,
        scratch: &mut Vec<f32>,
    ) -> Result<Self, String> {
        let device = &gpu.device;
        let points = car.body().points.len();
        let crease_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car side creases"),
            size: (CREASE_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let paint_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car paint damage"),
            size: (points.max(1) * PAINT_WORDS * size_of::<u32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let crease_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("car side crease bind group"),
            layout: &layouts.creases,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: crease_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: paint_buffer.as_entire_binding(),
                },
            ],
        });
        let surface = car.body();
        let interior = surface.interior_points();
        let model = car.model();
        // The car's own meshes are filled by the first `update_body`.
        let mut meshes: Vec<Mesh> = surface
            .looks
            .iter()
            .map(|faces| empty_mesh(gpu, faces.triangles.len()))
            .collect();
        match model {
            // The buffers are shared, not copied.
            _ if donor.is_some() => {
                let shared = donor.map_or(&[][..], |d| &d.meshes[TYRE_MESH..BAR_MESH]);
                meshes.extend_from_slice(shared);
            }
            Some(model) => {
                meshes.extend(model.wheels.iter().map(|w| static_mesh(gpu, &w.tyre)));
                meshes.extend(model.wheels.iter().map(|w| static_mesh(gpu, &w.hub)));
                meshes.extend(model.wheels.iter().map(|w| static_mesh(gpu, &w.disc)));
            }
            None => {
                meshes.extend((0..WHEEL_COUNT).map(|_| {
                    let data = cylinder_mesh(WHEEL_RADIUS, WHEEL_WIDTH * 0.5, WHEEL_SEGMENTS);
                    Mesh::new(gpu, data)
                }));
                meshes.extend((0..2 * WHEEL_COUNT).map(|_| empty_mesh(gpu, 1)));
            }
        }
        let mut bar = Mesh::new(gpu, box_mesh(HUB_HALF));
        if model.is_some() {
            // The spokes of a model's wheels show that they turn.
            bar.index_count = 0;
        }
        meshes.push(bar);
        let under_parts = match model {
            Some(_) => surface.inner.len(),
            None => surface.triangles().filter(|(_, p)| p.is_some()).count(),
        };
        meshes.push(empty_mesh(gpu, under_parts));
        meshes.push(empty_mesh(gpu, CABIN_TRIANGLES));
        meshes.extend(
            surface
                .lining
                .each_ref()
                .map(|faces| empty_mesh(gpu, faces.triangles.len())),
        );
        // Filled by `update_body`, like the body.
        let cabin: [RigidBuffers; CABIN_COLOUR_COUNT] = std::array::from_fn(|i| {
            RigidBuffers::new(model.map_or(&[], |m| m.interior[i].as_slice()))
        });
        meshes.extend(cabin.iter().map(|c| empty_mesh(gpu, c.faces.max(1))));
        let bay = model.map(|m| &m.bay).filter(|bay| !bay.is_empty());
        for part in [bay.map(|b| &b.soft), bay.map(|b| &b.block)] {
            meshes.extend((0..BAY_COLOUR_COUNT).map(|colour| {
                empty_mesh(gpu, part.map_or(0, |mesh| mesh.faces[colour].len()).max(1))
            }));
        }
        let underside = model.map(|m| &m.underside);
        let underbody = underside
            .map(|u| &u.soft)
            .filter(|soft| !soft.points.is_empty());
        meshes.extend((0..BAY_COLOUR_COUNT).map(|colour| {
            empty_mesh(
                gpu,
                underbody.map_or(0, |mesh| mesh.faces[colour].len()).max(1),
            )
        }));
        let gear = underside
            .map(|u| &u.gear)
            .filter(|gear| !gear.points.is_empty());
        meshes.extend(static_bay_meshes(gpu, gear));
        match donor {
            Some(donor) => meshes.extend_from_slice(&donor.meshes[CALIPER_MESH..CRACK_MESH]),
            None => {
                for wheel in 0..WHEEL_COUNT {
                    let caliper = underside.map(|u| &u.calipers[wheel]);
                    meshes.extend(static_bay_meshes(gpu, caliper));
                }
            }
        }
        let breakable = [GLASS, HEADLIGHT, TAILLIGHT];
        let most_cracked = breakable.map(|look| surface.looks[look].triangles.len());
        meshes.push(empty_mesh(gpu, most_cracked.iter().sum()));
        let windows = surface.looks[GLASS].triangles.len();
        meshes.push(empty_mesh_of(gpu, windows, FLOATS_PER_WINDOW_VERTEX));
        for kind in PartKind::ALL {
            let counts = surface
                .looks
                .each_ref()
                .map(|faces| faces.parts.iter().filter(|&&p| p == Some(kind)).count());
            meshes.extend(counts.map(|count| empty_mesh(gpu, count)));
            meshes.extend(surface.lining.each_ref().map(|faces| {
                let count = faces.parts.iter().filter(|&&p| p == Some(kind)).count();
                empty_mesh(gpu, count)
            }));
            meshes.push(empty_mesh(
                gpu,
                breakable.iter().map(|&look| counts[look]).sum(),
            ));
            meshes.push(empty_mesh_of(gpu, counts[GLASS], FLOATS_PER_WINDOW_VERTEX));
        }
        let meshes: [Mesh; CAR_MESH_COUNT] = meshes
            .try_into()
            .map_err(|_| "wrong number of car meshes")?;
        let largest = surface
            .looks
            .iter()
            .chain(&surface.lining)
            .map(|f| f.triangles.len())
            .max();
        let largest_in_bay = bay
            .into_iter()
            .flat_map(|bay| bay.soft.faces.iter().chain(&bay.block.faces))
            .map(Vec::len)
            .max();
        let largest_below = underbody.and_then(|mesh| mesh.faces.iter().map(Vec::len).max());
        let largest_of_gear = gear.and_then(|mesh| mesh.faces.iter().map(Vec::len).max());
        let most = largest
            .unwrap_or(0)
            .max(largest_of_gear.unwrap_or(0))
            .max(largest_in_bay.unwrap_or(0))
            .max(largest_below.unwrap_or(0))
            .max(most_cracked.iter().sum())
            .max(CABIN_TRIANGLES)
            .max(cabin.iter().map(|c| c.faces).max().unwrap_or(0));
        scratch.clear();
        scratch.reserve(
            (most * 3 * FLOATS_PER_VERTEX)
                .max(surface.looks[GLASS].triangles.len() * 3 * FLOATS_PER_WINDOW_VERTEX),
        );
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car instances"),
            size: (CAR_INSTANCES * FLOATS_PER_INSTANCE * size_of::<f32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // The generated body has only paint, windows and the dark side of its parts.
        let mut colours = [PAINT_COLOUR; LOOK_COUNT];
        colours[GLASS] = GLASS_COLOUR;
        colours[DARK] = INNER_COLOUR;
        let (colours, tyre_colour, hub_colour) = model
            .map_or((colours, TYRE_COLOUR, HUB_COLOUR), |m| {
                (m.colours.looks, m.colours.tyre, m.colours.hub)
            });
        let disc_colour = model.map_or(HUB_COLOUR, |m| m.colours.disc);
        let cabin_colours = model.map_or([INNER_COLOUR; CABIN_COLOUR_COUNT], |m| m.colours.cabin);
        let bay_colours = model.map_or([INNER_COLOUR; BAY_COLOUR_COUNT], |m| m.colours.bay);
        let bay = bay.map(|b| [BayBuffers::new(&b.soft), BayBuffers::new(&b.block)]);
        let underbody = underbody.map(BayBuffers::new);
        let gear = gear.map(BayBuffers::new);
        // `REST_FLOATS` a vertex beside the six of the mesh.
        let rest_buffers = std::array::from_fn(|slot| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("car rest positions"),
                size: meshes[paint_mesh(slot)].vertex_buffer.size() / FLOATS_PER_VERTEX as u64
                    * REST_FLOATS as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let (shading, face_starts) = Shading::of_surface(surface);
        Ok(Self {
            car_type: car.car_type(),
            meshes,
            instance_buffer,
            rest_buffers,
            crease_buffer,
            crease_bind_group,
            paint_buffer,
            paint_words: Vec::with_capacity(points * PAINT_WORDS),
            paint_version: None,
            body_inputs: None,
            body_restarts: 0,
            body_waited: 0,
            modelled: model.is_some(),
            colours,
            tyre_colour,
            hub_colour,
            disc_colour,
            cabin_colours,
            bay_colours,
            bay,
            underbody,
            gear,
            cabin,
            shading,
            turns: NormalTurns::new(surface.points.len()),
            face_starts,
            interior,
        })
    }

    /// The version of the body as the car now has it; a rebuild is due when it changes.
    fn version_of(car: CarView) -> (u64, u64, u64) {
        (
            car.damage_version(),
            car.breakage().version(),
            car.parts_version(),
        )
    }

    /// Whether the body must be rebuilt and may be drawn as it is for a while: it has
    /// been built, the scene has not been rebuilt since and the car has changed. The old
    /// meshes are complete and the paint damage keeps its points, so nothing is out of
    /// range.
    fn rebuild_can_wait(&self, car: CarView, restarts: u64) -> bool {
        self.body_restarts == restarts
            && self
                .body_inputs
                .is_some_and(|built| built.version != Self::version_of(car))
    }

    /// Uploads the body and the parts if the shape differs from the uploaded one, leaving
    /// the meshes whose inputs are as they were. Returns where the time went if it did.
    fn update_body(
        &mut self,
        gpu: &Gpu,
        car: CarView,
        restarts: u64,
        out: &mut Vec<f32>,
    ) -> Option<RebuildTimes> {
        let breakage = car.breakage();
        self.body_restarts = restarts;
        self.body_waited = 0;
        let version = Self::version_of(car);
        if self
            .body_inputs
            .is_some_and(|built| built.version == version)
        {
            return None;
        }
        let inputs = BodyInputs::of(car, restarts);
        let redo = inputs.redo(self.body_inputs.as_ref());
        self.body_inputs = Some(inputs);
        // Most sections follow the shape and which parts are still on the body.
        let reshaped = redo.dent || redo.missing;
        let mut times = RebuildTimes::default();
        let body = car.body();
        let rest = car.body_rest();
        let shown = car.body_shown();
        let lattice = car.lattice();
        let state = |look: usize, index: usize| {
            breakage
                .pane_of(look, index)
                .map_or(PaneState::Intact, |pane| pane.state)
        };
        // The windows have meshes of their own; of the glass only the lamps' lenses stay
        // with the opaque looks.
        let opaque = |look: usize, index: usize| {
            state(look, index) == PaneState::Intact
                && breakage
                    .pane_of(look, index)
                    .is_none_or(|pane| pane.kind != PaneKind::Window)
        };
        let parts = car.detachable_parts();
        let missing = |part: Option<PartKind>| {
            part.is_some_and(|kind| {
                parts
                    .iter()
                    .any(|p| p.kind() == kind && p.state() != PartState::Attached)
            })
        };
        let shading = &mut self.shading;
        let starts = &self.face_starts;
        // Normals are made without the bending, so that only dented faces are computed
        // again, and are turned by it when written. The faces of parts that came off
        // follow from the part's own points, below.
        timed(&mut times.turns, || {
            self.turns.update(lattice, rest, Moved::WithBody)
        });
        let turns = self.turns.get();
        timed(&mut times.normals, || {
            shading.update(&body.points, |group| {
                !parts
                    .iter()
                    .any(|p| !p.points().is_empty() && shading::group_of(Some(p.kind())) == group)
            })
        });
        for (look, (mesh, faces)) in self.meshes.iter_mut().zip(&body.looks).enumerate() {
            // Only the glass and the lamps have panes.
            let paned = [GLASS, HEADLIGHT, TAILLIGHT].contains(&look);
            if !(reshaped || redo.glass && paned) {
                continue;
            }
            out.clear();
            let keep = |index, part| !missing(part) && opaque(look, index);
            let first = starts.looks[look];
            shaded_vertices(shading, first, (shown, turns), &faces.parts, keep, out);
            mesh.write(gpu, out);
            // The undamaged positions change only with the triangles that are drawn.
            if look == PAINT && redo.missing {
                out.clear();
                let keep = |index, part| !missing(part) && opaque(look, index);
                rest_vertices(faces, rest, keep, out);
                timed(&mut times.writes, || {
                    write_floats(gpu, &self.rest_buffers[0], out)
                });
            }
        }
        if redo.dent {
            timed(&mut times.writes, || {
                write_creases(gpu, &self.crease_buffer, car)
            });
        }

        let model_bay: Option<&EngineBay> = car.model().map(|m| &m.bay);
        let generated = car.model().is_none();
        if reshaped {
            // A model brings the dark faces under its parts. For the generated body they are
            // made where parts are missing: the same triangles, dark and sunk in. Their
            // borders stay, so there is no gap.
            out.clear();
            let interior = &self.interior;
            for face in 0..body.inner.len() {
                // The dark copy of the hood would cover the engine.
                if model_bay.is_none_or(|bay| bay.under_hood.get(face) != Some(&true)) {
                    shading.push(starts.inner + face, shown, turns, out);
                }
            }
            let sunk = body
                .triangles()
                .filter(|&(_, part)| generated && missing(part))
                .map(|(triangle, part)| {
                    triangle.map(|i| {
                        let point = shown[i as usize];
                        match part {
                            Some(kind) if interior[i as usize] == part => point + kind.inward(),
                            _ => point,
                        }
                    })
                });
            flat_vertices(sunk, out);
            self.meshes[INNER_MESH].write(gpu, out);

            // The cabin is seen through the windows: the jambs and door cards.
            let lining_meshes = &mut self.meshes[LINING_MESH..INTERIOR_MESH];
            let lining = body.lining.iter().zip(&starts.lining);
            for (mesh, (faces, &first)) in lining_meshes.iter_mut().zip(lining) {
                out.clear();
                let keep = |_, part| !missing(part);
                shaded_vertices(shading, first, (shown, turns), &faces.parts, keep, out);
                mesh.write(gpu, out);
            }
        }

        // The engine bay is seen only once the hood is buckled, loose or off. It lies
        // under the hood, so it follows the body without the buckling.
        let under_hood = car.body_dented();
        if let (Some(buffers), Some(bay)) = (&mut self.bay, model_bay)
            && reshaped
        {
            let [soft, block] = buffers;
            let meshes = &mut self.meshes[BAY_MESH..UNDERBODY_MESH];
            if missing(Some(PartKind::Hood)) || car.hood_height() > 0.0 {
                let (soft_meshes, block_meshes) = meshes.split_at_mut(BAY_COLOUR_COUNT);
                soft.points.copy_from_slice(&bay.soft.points);
                bay.bend(under_hood, rest, &mut soft.points);
                timed(&mut times.normals, || {
                    soft.shading.update(&soft.points, |_| true)
                });
                for (point, &at) in soft.points.iter_mut().zip(&bay.soft.points) {
                    *point += lattice.offset(at);
                }
                timed(&mut times.turns, || {
                    soft.turns
                        .update(lattice, &bay.soft.points, Moved::WithBody)
                });
                soft.upload(gpu, &bay.soft, soft_meshes, out);
                let push = bay.push(under_hood, rest);
                for (point, &at) in block.points.iter_mut().zip(&bay.block.points) {
                    *point = at + push + lattice.offset(at);
                }
                // The push moves it whole, so its unbent normals stay.
                timed(&mut times.turns, || {
                    block
                        .turns
                        .update(lattice, &bay.block.points, Moved::WithBody)
                });
                block.upload(gpu, &bay.block, block_meshes, out);
            } else {
                meshes.iter_mut().for_each(|mesh| mesh.index_count = 0);
            }
        }

        // The underbody bends like the bay, but is always seen.
        if let (Some(soft), Some(model)) = (&mut self.underbody, car.model())
            && redo.dent
        {
            let under = &model.underside;
            let meshes = &mut self.meshes[UNDERBODY_MESH..GEAR_MESH];
            let body = (under_hood, rest);
            soft.points.copy_from_slice(&under.soft.points);
            engine_bay::bend(&under.soft, &under.followers, body, 1.0, &mut soft.points);
            timed(&mut times.normals, || {
                soft.shading.update(&soft.points, |_| true)
            });
            for (point, &at) in soft.points.iter_mut().zip(&under.soft.points) {
                *point += lattice.offset(at);
            }
            timed(&mut times.turns, || {
                soft.turns
                    .update(lattice, &under.soft.points, Moved::WithBody)
            });
            soft.upload(gpu, &under.soft, meshes, out);
        }

        if let (Some(buffers), Some(model)) = (&mut self.gear, car.model())
            && redo.lattice
        {
            let gear = &model.underside.gear;
            let meshes = &mut self.meshes[GEAR_MESH..CALIPER_MESH];
            for (point, &at) in buffers.points.iter_mut().zip(&gear.points) {
                *point = at + lattice.gear_offset(at);
            }
            timed(&mut times.turns, || {
                buffers
                    .turns
                    .update(lattice, &gear.points, Moved::AsRunningGear)
            });
            buffers.upload(gpu, gear, meshes, out);
        }

        if redo.lattice {
            // The generated body's seats and dashboard. The inside of the shell needs no
            // mesh: the car's triangles are drawn from both sides.
            out.clear();
            if generated {
                for (centre, half) in CABIN_BOXES {
                    let (vertices, indices) = box_mesh(half);
                    for &index in &indices {
                        let at = index as usize * FLOATS_PER_VERTEX;
                        let position = centre + Vec3::from_slice(&vertices[at..]);
                        let position = position + lattice.offset(position);
                        out.extend_from_slice(&position.to_array());
                        out.extend_from_slice(&vertices[at + 3..at + 6]);
                    }
                }
            }
            self.meshes[CABIN_MESH].write(gpu, out);

            // The model's seats and dashboard are rigid but for the bending of the body.
            let interior_meshes = &mut self.meshes[INTERIOR_MESH..BAY_MESH];
            for (mesh, cabin) in interior_meshes.iter_mut().zip(&mut self.cabin) {
                times.turns += cabin.upload(gpu, lattice, mesh, out);
            }
        }

        if reshaped || redo.glass {
            let attached = |part| !missing(part);
            for (panes, mesh) in [
                (Panes::BrokenLamps, CRACK_MESH),
                (Panes::Windows, WINDOW_MESH),
            ] {
                out.clear();
                let normals = (&*shading, starts, turns);
                pane_vertices(panes, body, normals, (shown, rest), breakage, attached, out);
                self.meshes[mesh].write(gpu, out);
            }
        }

        let part_meshes = self.meshes[WINDOW_MESH + 1..]
            .as_chunks_mut::<PART_MESHES>()
            .0;
        for ((part, meshes), again) in parts.iter().zip(part_meshes).zip(redo.parts) {
            if !again {
                continue;
            }
            let kind = Some(part.kind());
            // Empty while the part is attached; then it has no triangles of its own.
            let points = part.drawn();
            // A hanging part bends on with the car. One that came off keeps the shape
            // it then had, so its normals are made from the drawn points.
            let (unbent, turns) = match part.state() {
                PartState::Off => (points, &[][..]),
                _ => (part.points(), turns),
            };
            if !points.is_empty() {
                timed(&mut times.normals, || {
                    shading.update(unbent, |group| group == shading::group_of(kind))
                });
            }
            let own = |p: Option<PartKind>| p == kind && !points.is_empty();
            let (look_meshes, rest_meshes) = meshes.split_at_mut(LOOK_COUNT);
            let (lining_meshes, pane_meshes) = rest_meshes.split_at_mut(CABIN_COLOUR_COUNT);
            for (look, mesh) in look_meshes.iter_mut().enumerate() {
                out.clear();
                // Those of one look in no window and in no broken lamp.
                let keep = |index, p| own(p) && opaque(look, index);
                let first = starts.looks[look];
                let drawn = (points, turns);
                shaded_vertices(shading, first, drawn, &body.looks[look].parts, keep, out);
                mesh.write(gpu, out);
                if look == PAINT {
                    out.clear();
                    let keep = |index, p| own(p) && opaque(look, index);
                    rest_vertices(&body.looks[look], rest, keep, out);
                    let slot = 1 + part.kind() as usize;
                    timed(&mut times.writes, || {
                        write_floats(gpu, &self.rest_buffers[slot], out)
                    });
                }
            }
            let lining = body.lining.iter().zip(&starts.lining);
            for (mesh, (faces, &first)) in lining_meshes.iter_mut().zip(lining) {
                out.clear();
                shaded_vertices(
                    shading,
                    first,
                    (points, turns),
                    &faces.parts,
                    |_, p| own(p),
                    out,
                );
                mesh.write(gpu, out);
            }
            // Broken lamps, then windows.
            for (panes, mesh) in [Panes::BrokenLamps, Panes::Windows]
                .into_iter()
                .zip(pane_meshes)
            {
                out.clear();
                if !points.is_empty() {
                    let normals = (&*shading, starts, turns);
                    let keep = |p| p == kind;
                    pane_vertices(panes, body, normals, (points, rest), breakage, keep, out);
                }
                mesh.write(gpu, out);
            }
        }
        for mesh in &mut self.meshes {
            times.writes += std::mem::take(&mut mesh.write_time);
        }
        Some(times)
    }

    /// Uploads the paint damage if it differs from the uploaded one.
    /// `restarts` is `CarSim::restarts`, which tells a rebuilt scene.
    fn update_paint(&mut self, gpu: &Gpu, car: CarView, restarts: u64) {
        let paint = car.paint();
        let version = (restarts, paint.version());
        if self.paint_version == Some(version) {
            return;
        }
        self.paint_version = Some(version);
        self.paint_words.clear();
        paint.pack(&mut self.paint_words);
        // Never more than the buffer holds; the same car always fits.
        let room = self.paint_buffer.size() as usize / size_of::<u32>();
        let words = &self.paint_words[..self.paint_words.len().min(room)];
        if !words.is_empty() {
            gpu.queue
                .write_buffer(&self.paint_buffer, 0, bytemuck::cast_slice(words));
        }
    }

    /// Uploads the instances of the car's meshes, in mesh order. `highlighted`: the editor
    /// has the car selected.
    fn update_instances(&self, gpu: &Gpu, car: CarView, highlighted: bool) {
        let pose = car.pose();
        let wheels = car.wheel_poses();
        let hubs = car.hub_poses();
        let tint = |colour: [f32; 3]| match highlighted {
            true => tinted(colour),
            false => colour,
        };
        let colours = self.colours.map(tint);
        let inner = colours[DARK];
        let tyre = tint(self.tyre_colour);
        let hub = tint(self.hub_colour);
        let disc = tint(self.disc_colour);
        let cabin = self.cabin_colours.map(|c| (pose, tint(c), 0.0));
        let bay: [_; BAY_COLOUR_COUNT] = std::array::from_fn(|i| {
            let colour = tint(self.bay_colours[i]);
            (pose, colour, BAY_MATERIALS[i])
        });
        // Pose, colour and material (above 0 the checker cell size), in mesh order.
        let body: [_; LOOK_COUNT] =
            std::array::from_fn(|look| (pose, colours[look], LOOK_MATERIALS[look]));
        let tyres = wheels.map(|pose| (pose, tyre, MATTE));
        let hub_discs = wheels.map(|pose| (pose, hub, METAL));
        let brake_discs = wheels.map(|pose| (pose, disc, METAL));
        let calipers = hubs
            .into_iter()
            .flat_map(|pose| bay.map(|(_, colour, material)| (pose, colour, material)));
        let bars = wheels.map(|pose| (pose, tint(HUB_COLOUR), METAL));
        let parts = car.detachable_parts().iter().flat_map(|part| {
            // An attached part has no triangles of its own to draw.
            let pose = car.part_pose(part).unwrap_or(pose);
            let looks: [_; LOOK_COUNT] =
                std::array::from_fn(|look| (pose, colours[look], LOOK_MATERIALS[look]));
            let lining = cabin.map(|(_, colour, checker)| (pose, colour, checker));
            looks
                .into_iter()
                .chain(lining)
                .chain([(pose, colours[GLASS], 0.0); 2])
        });
        let instances = body
            .into_iter()
            .chain(tyres)
            .chain(hub_discs)
            .chain(brake_discs)
            .chain(bars)
            .chain([(pose, inner, DARK_METAL), (pose, inner, MATTE)])
            // The body's lining, then the interior.
            .chain(cabin)
            .chain(cabin)
            // The engine bay and engine, the underbody and running gear, the calipers.
            .chain(bay)
            .chain(bay)
            .chain(bay)
            .chain(bay)
            .chain(calipers)
            .chain([(pose, colours[GLASS], 0.0); 2])
            .chain(parts);
        let mut data = [0.0_f32; CAR_INSTANCES * FLOATS_PER_INSTANCE];
        write_instances(&mut data, instances);
        gpu.queue
            .write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&data));
    }

    /// One draw per mesh passing `drawn`: each has its own vertex buffer.
    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        counted: &mut DrawCount,
        drawn: impl Fn(usize) -> bool,
    ) {
        pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
        let mut first = 0;
        for (index, (mesh, count)) in self.meshes.iter().zip(MESH_INSTANCES).enumerate() {
            // Nothing to draw (and an empty buffer cannot be bound).
            if mesh.index_count == 0 || !drawn(index) {
                first += count;
                continue;
            }
            pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            // Read by the paint pipeline only.
            if let Some(slot) = paint_slot(index) {
                pass.set_vertex_buffer(2, self.rest_buffers[slot].slice(..));
            }
            pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, first..first + count);
            counted.draw(mesh.index_count / 3, count);
            first += count;
        }
    }
}

/// The ground and one box per obstacle kind, with the instances of the scene: the
/// ground, then the obstacles by kind.
struct SceneMeshes {
    ground: Mesh,
    /// In the order of `ObstacleKind::ALL`.
    obstacles: [Mesh; KIND_COUNT],
    instance_buffer: wgpu::Buffer,
    /// How many obstacles of each kind the last frame had.
    obstacle_counts: [u32; KIND_COUNT],
}

impl SceneMeshes {
    fn new(gpu: &Gpu) -> Self {
        Self {
            ground: Mesh::new(gpu, box_mesh(GROUND.half_extents)),
            obstacles: ObstacleKind::ALL
                .map(|kind| Mesh::new(gpu, box_mesh(kind.shape().half_extents))),
            instance_buffer: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("car scene instances"),
                size: (SCENE_INSTANCES * FLOATS_PER_INSTANCE * size_of::<f32>())
                    as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            obstacle_counts: [0; KIND_COUNT],
        }
    }

    /// Uploads the ground and the obstacles of `layout`; `highlight` is tinted.
    fn update_instances(&mut self, gpu: &Gpu, layout: &Layout, highlight: Option<Object>) {
        let ground = Pose {
            position: GROUND.centre,
            rotation: Quat::IDENTITY,
        };
        let of_kind = |kind| layout.obstacles.iter().filter(move |o| o.kind == kind);
        for (count, kind) in self.obstacle_counts.iter_mut().zip(ObstacleKind::ALL) {
            *count = of_kind(kind).count() as u32;
        }
        let obstacles = ObstacleKind::ALL.into_iter().flat_map(|kind| {
            let colour = obstacle_colour(kind);
            of_kind(kind).map(move |o| {
                let colour = match highlight == Some(Object::Obstacle(o.id)) {
                    true => tinted(colour),
                    false => colour,
                };
                (o.pose, colour, MATTE)
            })
        });
        let instances = [(ground, GROUND_COLOUR, GROUND_CHECKER)]
            .into_iter()
            .chain(obstacles);
        let mut data = [0.0_f32; SCENE_INSTANCES * FLOATS_PER_INSTANCE];
        write_instances(&mut data, instances);
        gpu.queue
            .write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&data));
    }

    /// Draws the obstacles, and the ground if `with_ground`: closed boxes, whose back
    /// faces are culled. The ground is left out of the shadow passes: nothing is below
    /// it, and at a low sun it would shade itself in stripes.
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, counted: &mut DrawCount, with_ground: bool) {
        pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
        if with_ground {
            draw_mesh(pass, counted, &self.ground, 0..1);
        }
        let mut first = 1;
        for (mesh, &count) in self.obstacles.iter().zip(&self.obstacle_counts) {
            if count > 0 {
                draw_mesh(pass, counted, mesh, first..first + count);
            }
            first += count;
        }
    }
}

/// Draws the instances `instances` of `mesh`.
fn draw_mesh(
    pass: &mut wgpu::RenderPass<'_>,
    counted: &mut DrawCount,
    mesh: &Mesh,
    instances: std::ops::Range<u32>,
) {
    counted.draw(mesh.index_count / 3, instances.end - instances.start);
    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
    pass.draw_indexed(0..mesh.index_count, 0, instances);
}

/// `colour` mixed towards the colour of the editor's selection.
fn tinted(colour: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| colour[i] + (HIGHLIGHT_COLOUR[i] - colour[i]) * HIGHLIGHT_SHARE)
}

/// Writes instances (pose, colour, material) into `data`, one block of
/// `FLOATS_PER_INSTANCE` each; the rest of `data` stays as it is.
fn write_instances(data: &mut [f32], instances: impl Iterator<Item = (Pose, [f32; 3], f32)>) {
    for (chunk, (pose, colour, checker)) in data
        .as_chunks_mut::<FLOATS_PER_INSTANCE>()
        .0
        .iter_mut()
        .zip(instances)
    {
        let model = Mat4::from_rotation_translation(pose.rotation, pose.position);
        chunk[0..16].copy_from_slice(&model.to_cols_array());
        chunk[16..19].copy_from_slice(&colour);
        chunk[19] = checker;
    }
}

impl CarRenderer {
    /// Creates the GPU device and the meshes and loads the shader. A missing or
    /// broken shader is logged and never fails construction.
    pub fn new(
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        sim: &CarSim,
    ) -> Result<Self, String> {
        let gpu = Gpu::new(window, options.no_vsync)?;
        let device = &gpu.device;
        let shadows_enabled = !options.no_shadows;
        let (near_shadow_view, shadow_size) =
            gpu.create_shadow_map(shadows_enabled, options.shadow_size)?;
        let (far_shadow_view, _) = gpu.create_shadow_map(shadows_enabled, options.shadow_size)?;
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car uniforms"),
            size: (UNIFORM_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layouts = Layouts {
            creases: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("car side crease layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            }),
            uniforms: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("car uniform layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            }),
            shadow_map: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("car shadow map layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            }),
        };
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("car uniform bind group"),
            layout: &layouts.uniforms,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        // Linear filtering: each tap blends the comparisons of four texels, which keeps
        // shadow edges free of stair steps.
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("car shadow sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("car shadow map bind group"),
            layout: &layouts.shadow_map,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&near_shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&far_shadow_view),
                },
            ],
        });
        let mut scratch = Vec::new();
        let mut cars: Vec<CarGpu> = Vec::with_capacity(MAX_CARS);
        for car in sim.cars() {
            let donor = donor_for(&cars, car);
            let built = CarGpu::new(&gpu, &layouts, car, donor, &mut scratch)?;
            cars.push(built);
        }
        let scene = SceneMeshes::new(&gpu);
        let shard = shard_mesh();
        let shard_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car shard"),
            size: size_of_val(&shard) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&shard_buffer, 0, bytemuck::cast_slice(&shard));
        let most_debris = MAX_PIECES as usize + MAX_SPARKS;
        let debris_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car debris instances"),
            size: (most_debris * FLOATS_PER_INSTANCE * size_of::<f32>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipelines = assets_dir.as_deref().and_then(|dir| {
            build_pipelines(&gpu, &layouts, &shader_path(dir), shadows_enabled)
                .map_err(|err| eprintln!("error: {err}"))
                .ok()
        });
        Ok(Self {
            gpu,
            layouts,
            uniform_buffer,
            uniform_bind_group,
            near_shadow_view,
            far_shadow_view,
            shadow_bind_group,
            shadows_enabled,
            shadow_size,
            pipelines,
            scene,
            cars,
            scratch,
            shard_buffer,
            debris_buffer,
            debris_instances: Vec::with_capacity(most_debris * FLOATS_PER_INSTANCE),
            camera: ChaseCamera::default(),
            driven: 0,
            roster: 0,
            orbit: OrbitCamera::default(),
            view: None,
            editing: false,
            fly: None,
            highlight: None,
            sun: Sun::default(),
            assets_dir,
            stats: None,
        })
    }

    /// Starts measuring frames (`--frames`, `--profile`); `created` is the time `new`
    /// took.
    pub fn enable_stats(&mut self, created: Duration) {
        let stats = self.stats.get_or_insert_default();
        stats.profile.record(Phase::RendererCreation, created);
    }

    /// What was measured since `enable_stats`; measuring stops.
    pub fn take_stats(&mut self) -> Option<Box<RenderStats>> {
        self.stats.take()
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// The sun that lights and shadows the scene.
    pub fn sun_mut(&mut self) -> &mut Sun {
        &mut self.sun
    }

    /// A mouse drag in pixels: looks around with the free camera, else orbits the car.
    pub fn look(&mut self, dx: f32, dy: f32) {
        match &mut self.fly {
            Some(fly) => fly.look(dx, dy),
            None => self.orbit.drag(dx, dy),
        }
    }

    /// Wheel notches: moves the free camera, else zooms the orbit.
    pub fn scroll(&mut self, lines: f32) {
        match &mut self.fly {
            Some(fly) => fly.scroll(lines),
            None => self.orbit.zoom(lines),
        }
    }

    /// Flies the free camera for a frame of `seconds`; does nothing outside edit mode.
    pub fn fly(&mut self, input: FlyInput, seconds: f32) {
        if let Some(fly) = &mut self.fly {
            fly.advance(input, seconds);
        }
    }

    /// C: the free camera centres on `point`; outside edit mode, back to the chase view.
    pub fn centre_view(&mut self, point: Vec3) {
        match &mut self.fly {
            Some(fly) => fly.centre_on(point),
            None => self.orbit.reset(),
        }
    }

    /// What the editor wants to see: the free camera (`editing`) instead of the chase
    /// camera, and the object to highlight.
    pub fn set_edit_view(&mut self, editing: bool, highlight: Option<Object>) {
        self.editing = editing;
        self.highlight = highlight;
    }

    /// The eye and the look-at point of this frame. The free camera starts from the view
    /// of the frame before, so entering edit mode does not jump.
    fn view(&mut self, sim: &CarSim) -> (Vec3, Vec3) {
        // Another car is driven now: the chase camera starts from its heading (the orbit
        // offset stays).
        if sim.driven_index() != self.driven {
            self.driven = sim.driven_index();
            self.camera = ChaseCamera::default();
        }
        if self.editing
            && let Some((eye, target)) = self.view
        {
            let fly = self
                .fly
                .get_or_insert_with(|| FlyCamera::from_view(eye, target));
            return fly.view();
        }
        self.fly = None;
        self.camera.update(sim.car_pose(), sim.time(), &self.orbit)
    }

    /// The eye and the look-at point of the last drawn frame; `None` before the first.
    pub fn last_view(&self) -> Option<(Vec3, Vec3)> {
        self.view
    }

    /// The camera of the picture being drawn: in edit mode the free camera as it is now,
    /// which this frame shows, else that of the last frame.
    pub fn camera(&self) -> Camera {
        let free = self.fly.as_ref().filter(|_| self.editing);
        let (eye, target) = free
            .map(FlyCamera::view)
            .or(self.view)
            .unwrap_or((Vec3::ZERO, Vec3::X));
        Camera {
            eye,
            target,
            fov_y: FOV_Y_DEGREES.to_radians(),
            size: (self.gpu.config.width as f32, self.gpu.config.height as f32),
        }
    }

    /// The ray from that camera through the window pixel `cursor`.
    pub fn cursor_ray(&self, cursor: (f64, f64)) -> Ray {
        self.camera().ray(cursor)
    }

    /// The point on the ground the camera of the last frame looks at.
    pub fn look_point(&self) -> Vec3 {
        let (eye, target) = self.view.unwrap_or((Vec3::ZERO, Vec3::X));
        editor::look_point(eye, target)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.gpu.resize(width, height);
    }

    /// Rebuilds all pipelines from `car.wgsl` (hot reload). On any error the previous
    /// pipelines stay in use and the error is returned.
    pub fn reload_shader(&mut self) -> Result<(), String> {
        let dir = self
            .assets_dir
            .as_deref()
            .ok_or("no `assets` directory; cannot reload the shader")?;
        let pipelines = build_pipelines(
            &self.gpu,
            &self.layouts,
            &shader_path(dir),
            self.shadows_enabled,
        )?;
        self.pipelines = Some(pipelines);
        Ok(())
    }

    /// `lamps`: the colours of the headlights and the tail lamps of the driven car.
    fn update_uniforms(&mut self, sim: &CarSim, lamps: [[f32; 3]; 2], width: u32, height: u32) {
        let (eye, target) = self.view(sim);
        self.view = Some((eye, target));
        let view = camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let aspect = width as f32 / height.max(1) as f32;
        let projection = camera::rh::proj::directx::perspective(
            FOV_Y_DEGREES.to_radians(),
            aspect,
            NEAR_PLANE,
            FAR_PLANE,
        );
        // The shadow maps follow the driven car.
        let pose = sim.car_pose();
        let light = self.sun.direction();
        let car = pose.position;
        let near = car_light_view_proj(light, car, NEAR_SHADOW_RADIUS, self.shadow_size);
        let ground = Vec3::new(car.x, 0.0, car.z);
        let far = car_light_view_proj(light, ground, SHADOW_RADIUS, self.shadow_size);
        let offset = |radius: f32| SHADOW_OFFSET_TEXELS * 2.0 * radius / self.shadow_size as f32;
        let bias = |metres: f32| metres / (2.0 * SHADOW_DEPTH);

        let mut data = [0.0_f32; UNIFORM_FLOATS];
        let view_proj = projection * view;
        data[0..16].copy_from_slice(&view_proj.to_cols_array());
        data[16..32].copy_from_slice(&view_proj.inverse().to_cols_array());
        data[32..48].copy_from_slice(&near.to_cols_array());
        data[48..64].copy_from_slice(&far.to_cols_array());
        data[64..67].copy_from_slice(&light.to_array());
        data[68..72].copy_from_slice(&[
            offset(NEAR_SHADOW_RADIUS),
            bias(NEAR_BIAS),
            offset(SHADOW_RADIUS),
            bias(FAR_BIAS),
        ]);
        data[72..75].copy_from_slice(&eye.to_array());
        data[76..79].copy_from_slice(&lamps[0]);
        data[80..83].copy_from_slice(&lamps[1]);
        // The shade on the ground under each car, as many as there is room for.
        let (count, shades) = data[CONTACT_START..].split_at_mut(4);
        let entries = shades.as_chunks_mut::<CONTACT_FLOATS>().0;
        for (entry, car) in entries.iter_mut().zip(sim.cars()) {
            *entry = contact_shade(car.pose());
            count[0] += 1.0;
        }
        self.gpu
            .queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&data));
    }

    /// Fills and uploads the instances of the debris; returns how many there are.
    /// `colours`: by look, of the driven car, whose colours all pieces take for now.
    fn update_debris(&mut self, sim: &CarSim, colours: &[[f32; 3]; LOOK_COUNT]) -> u32 {
        let out = &mut self.debris_instances;
        out.clear();
        let mut push = |piece: &Particle| {
            let (colour, material) = match piece.material {
                Material::Paint => (colours[PAINT], GLOSSY_PAINT),
                Material::Plastic => (colours[TRIM], MATTE),
                Material::Glass => (SHARD_COLOUR, LENS),
                Material::Headlight => (colours[HEADLIGHT], LENS),
                Material::TailLamp => (colours[TAILLIGHT], LENS),
                Material::Spark => (SPARK_COLOUR, GLOW),
            };
            let model =
                Mat4::from_scale_rotation_translation(piece.size, piece.rotation, piece.position);
            out.extend_from_slice(&model.to_cols_array());
            out.extend_from_slice(&colour);
            out.push(material);
        };
        let debris = sim.debris();
        debris.pieces().iter().for_each(&mut push);
        debris
            .sparks()
            .iter()
            .filter(|s| s.life > 0.0)
            .for_each(&mut push);
        if !out.is_empty() {
            self.gpu
                .queue
                .write_buffer(&self.debris_buffer, 0, bytemuck::cast_slice(out));
        }
        (out.len() / FLOATS_PER_INSTANCE) as u32
    }

    /// Builds the GPU data of each car again if that car was rebuilt for another type (the
    /// editor changed it), and keeps one per car of the scene. Returns whether the cars
    /// can be drawn.
    fn sync_cars(&mut self, sim: &CarSim) -> bool {
        // Cars were added or taken out: what is kept per index may belong to another car.
        // The old ones still lend their shared meshes to the new.
        let mut old = Vec::new();
        if sim.roster() != self.roster {
            self.roster = sim.roster();
            old = std::mem::take(&mut self.cars);
        }
        // The scene never holds more than `MAX_CARS`; the uniform block has room for no more.
        self.cars.truncate(sim.cars().len().min(MAX_CARS));
        for (index, car) in sim.cars().enumerate().take(MAX_CARS) {
            if self
                .cars
                .get(index)
                .is_some_and(|built| built.car_type == car.car_type())
            {
                continue;
            }
            let donor = donor_for(self.cars.iter().chain(&old), car);
            match CarGpu::new(&self.gpu, &self.layouts, car, donor, &mut self.scratch) {
                Ok(built) if index < self.cars.len() => self.cars[index] = built,
                Ok(built) => self.cars.push(built),
                Err(err) => {
                    eprintln!("error: cannot build the meshes of the car: {err}");
                    return false;
                }
            }
        }
        true
    }

    /// Renders one frame. Skips it when the surface is temporarily unavailable.
    /// The UI, if any, is drawn on top.
    pub fn render(&mut self, sim: &CarSim, ui: Option<&mut UiLayer>) {
        if !self.sync_cars(sim) {
            return;
        }
        let driven = sim.driven_index();
        // `sync_cars` keeps one per car, and the driven one is among them.
        let Some(driven_gpu) = self.cars.get(driven) else {
            return;
        };
        let colours = driven_gpu.colours;
        let start = Instant::now();
        let Some(frame) = self.gpu.acquire() else {
            return;
        };
        let acquire_time = start.elapsed();
        let start = Instant::now();
        let surface_texture = &frame.texture.texture;
        let lamps = [colours[HEADLIGHT], colours[TAILLIGHT]];
        self.update_uniforms(
            sim,
            lamps,
            surface_texture.width(),
            surface_texture.height(),
        );
        self.scene
            .update_instances(&self.gpu, sim.layout(), self.highlight);
        let restarts = sim.restarts();
        // Of the bodies whose rebuild can wait, one a frame: rebuilding one takes most of
        // a frame's time.
        let waiting = self.cars.iter().zip(sim.cars()).map(|(built, car)| {
            built
                .rebuild_can_wait(car, restarts)
                .then_some(built.body_waited)
        });
        let chosen = next_rebuild(waiting, driven);
        let cars = self.cars.iter_mut().zip(sim.cars()).zip(&sim.layout().cars);
        let mut upload_time = start.elapsed();
        let mut rebuild_time = Duration::ZERO;
        let mut rebuild_parts = RebuildTimes::default();
        for (index, ((built, car), spawn)) in cars.enumerate() {
            let highlighted = self.highlight == Some(Object::Car(spawn.id));
            timed(&mut upload_time, || {
                built.update_instances(&self.gpu, car, highlighted)
            });
            if chosen != Some(index) && built.rebuild_can_wait(car, restarts) {
                built.body_waited = built.body_waited.saturating_add(1);
            } else {
                let start = Instant::now();
                if let Some(times) = built.update_body(&self.gpu, car, restarts, &mut self.scratch)
                {
                    let total = start.elapsed();
                    rebuild_time += total;
                    rebuild_parts.normals += times.normals;
                    rebuild_parts.turns += times.turns;
                    rebuild_parts.writes += times.writes;
                    if let Some(stats) = &mut self.stats {
                        stats.rebuild(index, total);
                    }
                }
            }
            timed(&mut upload_time, || {
                built.update_paint(&self.gpu, car, restarts)
            });
        }
        let start = Instant::now();
        let debris = self.update_debris(sim, &colours);
        upload_time += start.elapsed();
        let start = Instant::now();
        let mut counted = DrawCount::default();
        let view = surface_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        // The meshes of a car in the near shadow map, and those of the driven car in the far
        // one: its own shadow is all in the near map, but parts that came off may lie
        // anywhere. Light goes through the windows into the cabin.
        let near_cast = |i| !is_window_mesh(i);
        let parts_cast = |i| i > WINDOW_MESH && !is_window_mesh(i);
        if self.shadows_enabled
            && let Some(pipelines) = &self.pipelines
        {
            // The near map follows the driven car. Other cars shade through the far map,
            // except those that reach into the near map's area: there the shader reads the
            // near map only, so they are drawn into it too (same pass).
            let mut pass = shadow_pass(&mut encoder, &self.near_shadow_view);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_pipeline(&pipelines.shadow);
            self.scene.draw(&mut pass, &mut counted, false);
            pass.set_pipeline(&pipelines.car_shadow);
            let centre = sim.car_pose().position;
            for (index, (car, view)) in self.cars.iter().zip(sim.cars()).enumerate() {
                if index == driven || in_near_shadow_map(view.pose().position, centre) {
                    car.draw(&mut pass, &mut counted, near_cast);
                }
            }
            drop(pass);
            let mut pass = shadow_pass(&mut encoder, &self.far_shadow_view);
            pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            pass.set_pipeline(&pipelines.far_shadow);
            self.scene.draw(&mut pass, &mut counted, false);
            pass.set_pipeline(&pipelines.far_car_shadow);
            for (index, (car, view)) in self.cars.iter().zip(sim.cars()).enumerate() {
                // Beyond the far map there is nothing to shade; leave those cars out.
                if !in_far_shadow_map(view.pose().position, centre) {
                    continue;
                }
                let cast: fn(usize) -> bool = match index == driven {
                    true => parts_cast,
                    false => near_cast,
                };
                car.draw(&mut pass, &mut counted, cast);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("car main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.gpu.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(pipelines) = &self.pipelines {
                pass.set_pipeline(&pipelines.main);
                pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                pass.set_bind_group(1, &self.shadow_bind_group, &[]);
                self.scene.draw(&mut pass, &mut counted, true);
                pass.set_pipeline(&pipelines.car);
                for car in &self.cars {
                    car.draw(&mut pass, &mut counted, |i| {
                        !is_crack_mesh(i) && !is_window_mesh(i) && paint_slot(i).is_none()
                    });
                }
                pass.set_pipeline(&pipelines.paint);
                for car in &self.cars {
                    pass.set_bind_group(2, &car.crease_bind_group, &[]);
                    car.draw(&mut pass, &mut counted, |i| paint_slot(i).is_some());
                }
                pass.set_pipeline(&pipelines.crack);
                for car in &self.cars {
                    car.draw(&mut pass, &mut counted, is_crack_mesh);
                }
                if debris > 0 {
                    pass.set_pipeline(&pipelines.main);
                    pass.set_vertex_buffer(0, self.shard_buffer.slice(..));
                    pass.set_vertex_buffer(1, self.debris_buffer.slice(..));
                    pass.draw(0..SHARD_VERTICES, 0..debris);
                    counted.draw(SHARD_VERTICES / 3, debris);
                }
                // Where nothing opaque was drawn.
                pass.set_pipeline(&pipelines.sky);
                pass.draw(0..3, 0..1);
                counted.draw(1, 1);
                // Last, over everything opaque.
                for glass in [&pipelines.far_glass, &pipelines.near_glass] {
                    pass.set_pipeline(glass);
                    for car in &self.cars {
                        car.draw(&mut pass, &mut counted, is_window_mesh);
                    }
                }
            }
        }
        let size = (surface_texture.width(), surface_texture.height());
        let buffers = ui.map_or_else(Vec::new, |ui| {
            ui.paint(&self.gpu, &mut encoder, &view, size)
        });
        let commands = encoder.finish();
        let encode_time = start.elapsed();
        let start = Instant::now();
        self.gpu.queue.submit(buffers.into_iter().chain([commands]));
        let submit_time = start.elapsed();
        let start = Instant::now();
        self.gpu.present(frame);
        let present_time = start.elapsed();
        let Some(stats) = &mut self.stats else {
            return;
        };
        stats.frame(counted);
        let profile = &mut stats.profile;
        profile.record(Phase::Acquire, acquire_time);
        // Only the frames that rebuilt a body.
        profile.record_nonzero(Phase::Rebuild, rebuild_time);
        profile.record_nonzero(Phase::Normals, rebuild_parts.normals);
        profile.record_nonzero(Phase::NormalTurns, rebuild_parts.turns);
        profile.record_nonzero(Phase::VertexWrites, rebuild_parts.writes);
        profile.record(Phase::Uploads, upload_time);
        profile.record(Phase::Encode, encode_time);
        profile.record(Phase::Submit, submit_time);
        profile.record(Phase::Present, present_time);
    }
}

/// One of `built` whose never rewritten meshes `car` can share.
fn donor_for<'a>(built: impl IntoIterator<Item = &'a CarGpu>, car: CarView) -> Option<&'a CarGpu> {
    built
        .into_iter()
        .find(|donor| donor.car_type == car.car_type() && donor.modelled == car.model().is_some())
}

/// Which car's body to rebuild this frame among those whose rebuild can wait. `waiting`
/// has one entry per car in index order: the frames it has waited, or `None` if it needs
/// no rebuild. The longest waiting goes first, of equals the driven one, then the lowest
/// index; so under lasting damage every car gets its turn.
fn next_rebuild(waiting: impl IntoIterator<Item = Option<u32>>, driven: usize) -> Option<usize> {
    waiting
        .into_iter()
        .enumerate()
        .filter_map(|(index, waited)| Some((index, waited?)))
        .max_by_key(|&(index, waited)| (waited, index == driven, Reverse(index)))
        .map(|(index, _)| index)
}

/// Whether a car at `position` can reach into the near shadow map, which is centred on the
/// driven car at `centre`: its box (corners at the radius times the square root of 2) plus
/// the car's own half length (the longest, the crossover's nose, 2.31 m) with some margin.
fn in_near_shadow_map(position: Vec3, centre: Vec3) -> bool {
    position.distance(centre) <= NEAR_SHADOW_RADIUS * std::f32::consts::SQRT_2 + 2.5
}

/// Whether a car at `position` casts into the far shadow map, which is centred on the
/// driven car at `centre`: only the cars within its radius do.
fn in_far_shadow_map(position: Vec3, centre: Vec3) -> bool {
    position.distance(centre) <= SHADOW_RADIUS
}

/// The shade on the ground under a car at `pose`, as `ContactShade` in `car.wgsl` reads
/// it: the centre (x, z), the heading (x, z), and the strength, which is less the higher
/// the car is above its resting place.
fn contact_shade(pose: Pose) -> [f32; CONTACT_FLOATS] {
    let car = pose.position;
    let forward = pose.rotation * Vec3::X;
    let heading = Vec3::new(forward.x, 0.0, forward.z).normalize_or(Vec3::X);
    let strength = CONTACT_SHADE * (1.0 - (car.y - CAR_REST_HEIGHT) / 1.5).clamp(0.0, 1.0);
    [car.x, car.z, heading.x, heading.z, strength, 0.0, 0.0, 0.0]
}

/// A shadow map's projection for a sun towards `light`, `radius` across around `centre`.
fn car_light_view_proj(light: Vec3, centre: Vec3, radius: f32, shadow_size: u32) -> Mat4 {
    texel_snapped(
        shadow::light_view_proj_box(light, centre, radius, SHADOW_DEPTH),
        shadow_size,
    )
}

fn write_floats(gpu: &Gpu, buffer: &wgpu::Buffer, data: &[f32]) {
    if !data.is_empty() {
        gpu.queue
            .write_buffer(buffer, 0, bytemuck::cast_slice(data));
    }
}

/// Uploads the folded ridges of the sides of `car`.
fn write_creases(gpu: &Gpu, buffer: &wgpu::Buffer, car: CarView) {
    let mut data = [0.0_f32; CREASE_FLOATS];
    let (count, ridges) = data.split_at_mut(4);
    let chunks = ridges.as_chunks_mut::<RIDGE_FLOATS>().0;
    for (chunk, ridge) in chunks.iter_mut().zip(car.side_ridges()) {
        let [start, bend, end] = ridge.path;
        let [first, second] = ridge.widths;
        *chunk = [
            start.x,
            start.y,
            bend.x,
            bend.y,
            end.x,
            end.y,
            ridge.height,
            ridge.side,
            first,
            second,
            ridge.strength,
            0.0,
        ];
        count[0] += 1.0;
    }
    write_floats(gpu, buffer, &data);
}

/// A depth-only pass into a shadow map, cleared first.
fn shadow_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("car shadow"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Shifts a light projection by less than a texel so that the world origin lands on a
/// whole texel; shadow edges then do not crawl while the covered area moves.
fn texel_snapped(light_view_proj: Mat4, size: u32) -> Mat4 {
    let texel = 2.0 / size.max(1) as f32;
    let origin = light_view_proj.w_axis.truncate().truncate();
    let shift = (origin / texel).round() * texel - origin;
    Mat4::from_translation(shift.extend(0.0)) * light_view_proj
}

fn shader_path(assets_dir: &Path) -> PathBuf {
    assets_dir.join("shaders").join(SHADER_FILE)
}

/// Builds the pipelines; either all are returned or an error (never a panic).
fn build_pipelines(
    gpu: &Gpu,
    layouts: &Layouts,
    shader_file: &Path,
    shadows_enabled: bool,
) -> Result<Pipelines, String> {
    let source = std::fs::read_to_string(shader_file)
        .map_err(|e| format!("cannot read shader {}: {e}", shader_file.display()))?;
    let device = &gpu.device;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("car shader"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("car pipeline layout"),
        bind_group_layouts: &[Some(&layouts.uniforms), Some(&layouts.shadow_map)],
        immediate_size: 0,
    });
    let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("car shadow pipeline layout"),
        bind_group_layouts: &[Some(&layouts.uniforms)],
        immediate_size: 0,
    });
    let buffers = [
        Some(wgpu::VertexBufferLayout {
            array_stride: (FLOATS_PER_VERTEX * size_of::<f32>()) as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: (FLOATS_PER_INSTANCE * size_of::<f32>()) as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                2 => Float32x4,
                3 => Float32x4,
                4 => Float32x4,
                5 => Float32x4,
                6 => Float32x4
            ],
        }),
    ];
    // Windows: the same, and the normal after the six floats.
    let window_buffers = [
        Some(wgpu::VertexBufferLayout {
            array_stride: (FLOATS_PER_WINDOW_VERTEX * size_of::<f32>()) as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 7 => Float32x3],
        }),
        buffers[1].clone(),
    ];
    let primitive = wgpu::PrimitiveState {
        cull_mode: Some(wgpu::Face::Back),
        ..Default::default()
    };
    // The body is a thin shell: seen from inside, and lit through its window openings,
    // its far side must still be there.
    let two_sided = wgpu::PrimitiveState::default();
    let depth_stencil = wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    };
    let fragment_constants: &[(&str, f64)] = if shadows_enabled {
        &[]
    } else {
        &[("SHADOWS", 0.0)]
    };
    let paint_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("car paint pipeline layout"),
        bind_group_layouts: &[
            Some(&layouts.uniforms),
            Some(&layouts.shadow_map),
            Some(&layouts.creases),
        ],
        immediate_size: 0,
    });
    // The paint: the same, and the undamaged position and point index from a buffer of
    // its own.
    let paint_buffers = [
        buffers[0].clone(),
        buffers[1].clone(),
        Some(wgpu::VertexBufferLayout {
            array_stride: (REST_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![7 => Float32x4],
        }),
    ];
    let lit_with = |label, layout, buffers, (vertex, fragment), primitive| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vertex),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers,
            },
            primitive,
            depth_stencil: Some(depth_stencil.clone()),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: fragment_constants,
                    ..Default::default()
                },
                targets: &[Some(gpu.config.format.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let plain = ("vs_main", "fs_main");
    let main = lit_with(
        "car scene pipeline",
        &main_layout,
        &buffers[..],
        plain,
        primitive,
    );
    let car = lit_with("car pipeline", &main_layout, &buffers[..], plain, two_sided);
    let paint = lit_with(
        "car paint pipeline",
        &paint_layout,
        &paint_buffers[..],
        ("vs_paint", "fs_paint"),
        two_sided,
    );
    // Pipelines of the panes, whose vertices carry pane positions instead of normals.
    // Blended ones do not write depth, so that one pane does not hide another.
    let paned = |label, entry_point, primitive, blend: Option<wgpu::BlendState>| {
        // Only windows are blended.
        let (vertex_entry, vertex_buffers) = match blend {
            Some(_) => ("vs_glass", &window_buffers),
            None => ("vs_pane", &buffers),
        };
        let depth_stencil = wgpu::DepthStencilState {
            depth_write_enabled: Some(blend.is_none()),
            ..depth_stencil.clone()
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&main_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vertex_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: vertex_buffers,
            },
            primitive,
            depth_stencil: Some(depth_stencil),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: fragment_constants,
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format: gpu.config.format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let crack = paned("car crack pipeline", "fs_lamp", two_sided, None);
    let culled = |face| wgpu::PrimitiveState {
        cull_mode: Some(face),
        ..Default::default()
    };
    let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let far_glass = paned(
        "car far glass pipeline",
        "fs_glass",
        culled(wgpu::Face::Front),
        blend,
    );
    let near_glass = paned(
        "car near glass pipeline",
        "fs_glass",
        culled(wgpu::Face::Back),
        blend,
    );
    let cast = |label, entry_point, primitive| {
        let mut depth_stencil = depth_stencil.clone();
        depth_stencil.bias.slope_scale = SHADOW_SLOPE_BIAS;
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &buffers,
            },
            primitive,
            depth_stencil: Some(depth_stencil),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        })
    };
    let shadow = cast("car scene shadow pipeline", "vs_shadow", primitive);
    let car_shadow = cast("car shadow pipeline", "vs_shadow", two_sided);
    let far_shadow = cast("car scene far shadow pipeline", "vs_shadow_far", primitive);
    let far_car_shadow = cast("car far shadow pipeline", "vs_shadow_far", two_sided);
    let sky = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("car sky pipeline"),
        layout: Some(&main_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_sky"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        // At the far plane, so only where the depth is still clear.
        depth_stencil: Some(wgpu::DepthStencilState {
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            ..depth_stencil.clone()
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_sky"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(gpu.config.format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    gpu::check_shader(scope, &module, shader_file)?;
    Ok(Pipelines {
        main,
        car,
        paint,
        crack,
        far_glass,
        near_glass,
        shadow,
        car_shadow,
        far_shadow,
        far_car_shadow,
        sky,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_triangles_face_outwards() {
        let half = Vec3::new(2.0, 1.0, 0.5);
        let (vertices, indices) = box_mesh(half);
        assert_eq!(
            (vertices.len(), indices.len()),
            (24 * FLOATS_PER_VERTEX, 36)
        );
        let read = |index: u32, offset: usize| {
            Vec3::from_slice(&vertices[index as usize * FLOATS_PER_VERTEX + offset..])
        };
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| read(triangle[i], 0));
            let normal = read(triangle[0], 3);
            assert!((b - a).cross(c - a).dot(normal) > 0.0);
            assert_eq!(a.abs(), half);
        }
    }

    #[test]
    fn cylinder_triangles_face_outwards() {
        let (vertices, indices) = cylinder_mesh(0.5, 0.2, 8);
        assert_eq!(
            (vertices.len(), indices.len()),
            (34 * FLOATS_PER_VERTEX, 96)
        );
        let read = |index: u32, offset: usize| {
            Vec3::from_slice(&vertices[index as usize * FLOATS_PER_VERTEX + offset..])
        };
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| read(triangle[i], 0));
            let face = (b - a).cross(c - a);
            for i in triangle {
                assert!(face.dot(read(*i, 3)) > 0.0);
            }
        }
    }

    #[test]
    fn the_shadow_maps_cover_the_car_and_its_shadow_for_every_sun() {
        let car = Vec3::new(37.3, CAR_REST_HEIGHT, -12.7);
        let ground = Vec3::new(car.x, 0.0, car.z);
        let inside = |p: Vec3| p.x.abs() <= 0.99 && p.y.abs() <= 0.99 && (0.0..=1.0).contains(&p.z);
        let mut sun = Sun::default();
        for step in 0..=85 {
            let elevation = 5.0 + step as f32;
            for azimuth in [0.0, 38.7, 90.0, 215.0, 360.0] {
                sun.set_angles(azimuth, elevation);
                let light = sun.direction();
                let near = car_light_view_proj(light, car, NEAR_SHADOW_RADIUS, 2048);
                let far = car_light_view_proj(light, ground, SHADOW_RADIUS, 2048);
                assert!(near.is_finite() && far.is_finite(), "{azimuth} {elevation}");
                for i in 0..8 {
                    let sign = |bit: i32| if i & bit == 0 { -1.0 } else { 1.0 };
                    let corner = car + Vec3::new(2.3 * sign(1), 0.7 * sign(2), 1.1 * sign(4));
                    let shadow = corner - light * (corner.y / light.y);
                    for point in [corner, shadow] {
                        let ndc = near.project_point3(point);
                        assert!(inside(ndc), "{azimuth} {elevation} {point}: {ndc}");
                    }
                }
                for offset in [Vec3::new(3.0, 2.0, 3.0), Vec3::new(-20.0, 0.0, 20.0)] {
                    let ndc = far.project_point3(ground + offset);
                    assert!(inside(ndc), "{azimuth} {elevation} {offset}: {ndc}");
                }
                // The world's origin lands on a whole texel, so edges do not crawl.
                for matrix in [near, far] {
                    let origin = matrix.project_point3(Vec3::ZERO) * 1024.0;
                    let off = (origin - origin.round()).truncate().abs();
                    assert!(off.max_element() < 2e-2, "{origin}");
                }
            }
        }
    }

    #[test]
    fn every_part_block_ends_with_its_lamps_and_windows() {
        let of = |drawn: fn(usize) -> bool| (0..CAR_MESH_COUNT).filter(move |&i| drawn(i));
        let blocks = 1 + PartKind::ALL.len();
        assert_eq!(of(is_crack_mesh).count(), blocks);
        assert_eq!(of(is_window_mesh).count(), blocks);
        assert!(
            of(is_crack_mesh)
                .zip(of(is_window_mesh))
                .all(|(c, w)| w == c + 1)
        );
        assert_eq!(of(is_window_mesh).next_back(), Some(CAR_MESH_COUNT - 1));
    }

    #[test]
    fn instances_have_room_for_a_car_and_the_scene() {
        let per_car: u32 = MESH_INSTANCES.iter().sum();
        assert_eq!(per_car as usize, CAR_INSTANCES);
        assert_eq!(MESH_INSTANCES[BAR_MESH], WHEEL_COUNT as u32);
        assert_eq!(SCENE_INSTANCES, 1 + MAX_OBSTACLES);
        // The paint meshes are the body's and each part's, and none of them is a pane.
        let paint: Vec<usize> = (0..CAR_MESH_COUNT)
            .filter(|&i| paint_slot(i).is_some())
            .collect();
        assert_eq!(paint.len(), PAINT_MESHES);
        assert!(
            paint
                .iter()
                .all(|&i| !is_crack_mesh(i) && !is_window_mesh(i))
        );
        assert!((0..PAINT_MESHES).all(|slot| paint_slot(paint_mesh(slot)) == Some(slot)));
    }

    #[test]
    fn the_uniform_block_has_a_shade_per_car_as_the_shader_reads_it() {
        // vec4 aligned, as WGSL lays out a uniform struct of vec4s and mat4s.
        assert_eq!(CONTACT_START % 4, 0);
        assert_eq!(CONTACT_FLOATS % 4, 0);
        assert_eq!(
            UNIFORM_FLOATS,
            CONTACT_START + 4 + MAX_CARS * CONTACT_FLOATS
        );
        let shader = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/shaders")
            .join(SHADER_FILE);
        let source = std::fs::read_to_string(&shader).expect("the car shader is in the assets");
        assert!(
            source.contains(&format!("const MAX_CARS: u32 = {MAX_CARS}u;")),
            "car.wgsl must have room for MAX_CARS shades"
        );
        assert!(source.contains("contact: array<ContactShade, MAX_CARS>,"));
    }

    #[test]
    fn the_shade_under_a_car_fades_as_it_rises() {
        let start = CarSim::new().car_pose();
        let [x, z, heading_x, heading_z, strength, ..] = contact_shade(start);
        assert_eq!([x, z], [start.position.x, start.position.z]);
        // The car starts facing -x.
        assert!((heading_x + 1.0).abs() < 1e-6 && heading_z.abs() < 1e-6);
        assert_eq!(strength, CONTACT_SHADE);
        let mut lifted = start;
        lifted.position.y += 0.75;
        assert!((contact_shade(lifted)[4] - CONTACT_SHADE * 0.5).abs() < 1e-6);
        lifted.position.y += 1.0;
        assert_eq!(contact_shade(lifted)[4], 0.0);
    }

    #[test]
    fn cars_reaching_into_the_near_shadow_map_are_drawn_into_it() {
        let driven = CarSim::new().car_pose().position;
        // Side by side, bumper to bumper and touching: all in.
        for gap in [0.0, 2.0, 4.5, 8.0] {
            assert!(in_near_shadow_map(driven + Vec3::Z * gap, driven), "{gap}");
        }
        // A car 10 m away is far map only, as is one in the middle of the far map.
        assert!(!in_near_shadow_map(driven + Vec3::Z * 10.0, driven));
        assert!(!in_near_shadow_map(driven + Vec3::X * 30.0, driven));
        // Everything the near map can see lies inside the far map's reach.
        assert!(in_far_shadow_map(driven + Vec3::Z * 8.9, driven));
    }

    #[test]
    fn one_body_is_rebuilt_a_frame_the_driven_cars_first() {
        assert_eq!(next_rebuild([None, None], 0), None);
        // One car: rebuilt whenever it needs it.
        assert_eq!(next_rebuild([Some(0)], 0), Some(0));
        assert_eq!(next_rebuild([Some(0), Some(0)], 0), Some(0));
        assert_eq!(next_rebuild([Some(0), Some(0)], 1), Some(1));
        // Without the driven car, in index order.
        assert_eq!(next_rebuild([None, Some(0), Some(0)], 0), Some(1));
        // A car that has waited goes before the driven one.
        assert_eq!(next_rebuild([Some(0), Some(1)], 0), Some(1));
    }

    #[test]
    fn only_the_meshes_whose_inputs_changed_are_made_again() {
        let attached = PartInputs {
            state: PartState::Attached,
            drawn_for: (0, PartState::Attached),
            glass: 0,
        };
        let of = |state, lattice| PartInputs {
            state,
            drawn_for: (lattice, state),
            glass: 0,
        };
        let mut built = BodyInputs {
            restarts: 2,
            version: (4, 1, 3),
            lattice: 4,
            parts: [attached; PART_COUNT],
        };
        built.parts[0] = of(PartState::Loose, 4);
        built.parts[1] = of(PartState::Off, 2);
        let nothing = Redo {
            dent: false,
            lattice: false,
            glass: false,
            missing: false,
            parts: [false; PART_COUNT],
        };
        assert_eq!(built.redo(Some(&built)), nothing);
        // The first build (also of a car of another type), and after a reset: everything.
        let reset = BodyInputs {
            restarts: 3,
            ..built
        };
        for all in [built.redo(None), reset.redo(Some(&built))] {
            assert!(all.dent && all.lattice && all.glass && all.missing);
            assert_eq!(all.parts, [true; PART_COUNT]);
        }
        let glass = BodyInputs {
            version: (4, 2, 3),
            ..built
        };
        let expected = Redo {
            glass: true,
            ..nothing
        };
        assert_eq!(glass.redo(Some(&built)), expected);
        // A dent without a bend leaves the running gear, the seats and the parts.
        let dent = BodyInputs {
            version: (5, 1, 3),
            ..built
        };
        let redo = dent.redo(Some(&built));
        assert!(redo.dent && !redo.lattice && !redo.glass && !redo.missing);
        assert_eq!(redo.parts, [false; PART_COUNT]);
        // With a bend the hanging part is made again, the one that is off is not.
        let mut bent = BodyInputs { lattice: 5, ..dent };
        bent.parts[0] = of(PartState::Loose, 5);
        let redo = bent.redo(Some(&built));
        assert!(redo.dent && redo.lattice && !redo.missing);
        assert!(redo.parts[0] && !redo.parts[1] && !redo.parts[2]);
        // A hanging part torn off changes its own meshes only.
        let mut torn = built;
        torn.parts[0] = of(PartState::Off, 4);
        let redo = torn.redo(Some(&built));
        assert!(!redo.dent && !redo.missing && redo.parts[0] && !redo.parts[1]);
        // A part that comes off the body changes the body too.
        let mut off = built;
        off.parts[2] = of(PartState::Off, 4);
        let redo = off.redo(Some(&built));
        assert!(redo.missing && !redo.dent && redo.parts[2] && !redo.parts[0]);
    }

    #[test]
    fn under_lasting_damage_no_body_waits_longer_than_the_other_cars() {
        for driven in 0..MAX_CARS {
            // Every car needs a rebuild in every frame, as `render` counts the waits.
            let mut waited = [0_u32; MAX_CARS];
            let mut builds = [0_u32; MAX_CARS];
            for frame in 0..40 {
                let chosen = next_rebuild(waited.map(Some), driven).expect("all need one");
                assert!(frame > 0 || chosen == driven);
                for (index, waited) in waited.iter_mut().enumerate() {
                    *waited = if index == chosen { 0 } else { *waited + 1 };
                    assert!(*waited < MAX_CARS as u32);
                }
                builds[chosen] += 1;
            }
            assert_eq!(builds, [40 / MAX_CARS as u32; MAX_CARS]);
        }
    }

    #[test]
    fn only_cars_near_the_driven_one_cast_into_the_far_shadow_map() {
        let driven = CarSim::new().car_pose().position;
        assert!(in_far_shadow_map(driven, driven));
        assert!(in_far_shadow_map(driven + Vec3::Z * 10.0, driven));
        assert!(in_far_shadow_map(driven + Vec3::Z * SHADOW_RADIUS, driven));
        assert!(!in_far_shadow_map(
            driven + Vec3::Z * (SHADOW_RADIUS + 0.5),
            driven
        ));
    }

    #[test]
    fn camera_is_behind_and_above_and_snaps_on_reset() {
        let mut camera = ChaseCamera::default();
        let orbit = OrbitCamera::default();
        let start = CarSim::new().car_pose();
        let (eye, target) = camera.update(start, 0.0, &orbit);
        assert_eq!(target, start.position);
        // The car faces -x, so "behind" is towards +x.
        assert!(eye.x > target.x + 5.0 && eye.y > target.y + 2.0 && eye.z < target.z);
        let turned = Pose {
            rotation: Quat::IDENTITY,
            ..start
        };
        let (partial, _) = camera.update(turned, 0.1, &orbit);
        assert!(partial.distance(eye) > 0.1 && partial.x > start.position.x);
        let (reset, _) = camera.update(start, 0.0, &orbit);
        assert!(reset.distance(eye) < 1e-4);
    }
}
