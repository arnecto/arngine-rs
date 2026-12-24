//! Renderer of the car scene (spec section 3.12). `CarRenderer` is its front: the engine's
//! scene renderer (`render`), the layer that draws the cars, the camera (the engine's
//! `ViewCamera`) and the highlight.
//!
//! `CarLayer` draws the cars and their debris in the scene and measures the frames: the body and wheels (from the
//! loaded model, or generated in code), each mesh with its own vertex buffer, transform,
//! colour and material (`car.wgsl`). Each car of `CarsView::cars` has a `CarGpu` with its own
//! meshes and buffers, built from its model and updated from its `CarView`. The body's
//! buffers are rewritten only when its shape has changed; when several bodies have, one is
//! rebuilt a frame (`next_rebuild`).

use std::cmp::Reverse;
use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Mat3A, Mat4, Vec2, Vec3};
use winit::window::Window;

use crate::breakage::{Breakage, PaneKind, PaneState};
use crate::car::{CAR_REST_HEIGHT, CarView, CarsView, MAX_CARS};
use crate::car_body::{
    CABIN_COLOUR_COUNT, DARK, Faces, GLASS, HEADLIGHT, LOOK_COUNT, PAINT, PART_COUNT, PartKind,
    Surface, TAILLIGHT, TRIM,
};
use crate::car_profile::{Phase, RenderStats};
use crate::car_type::CarType;
use crate::debris::{MAX_PIECES, MAX_SPARKS, Material, Particle};
use crate::engine_bay::{self, BAY_COLOUR_COUNT, BayMesh, EngineBay};
use crate::lattice::{Lattice, Moved, NormalTurns};
use crate::parts::PartState;
use crate::shading::{self, FaceStarts, Shading};
use crate::side_crease::MAX_RIDGES;
use crate::vehicle::{WHEEL_COUNT, WHEEL_RADIUS, WHEEL_WIDTH};
use engine::module::base::Pose;
#[cfg(feature = "editor")]
use engine::module::editor::Ray;
#[cfg(feature = "editor")]
use engine::module::editor::gizmo::Camera;
use engine::module::fly_camera::FlyInput;
use engine::module::gpu::{Gpu, RenderOptions};
use engine::module::log;
use engine::module::obstacle::ObstacleKind;
use engine::module::render::mesh::{
    FLOATS_PER_INSTANCE, FLOATS_PER_VERTEX, INSTANCE_LAYOUT, Mesh, VERTEX_LAYOUT, box_mesh,
    highlighted, instance, instance_buffer,
};
use engine::module::render::{
    FrameCost, GroundShade, GroundShades, LitPipeline, MESH_BUFFERS, RenderLayer, SceneRenderer,
    SceneShader, SceneView, ShadowMap, Stage, in_far_shadow_map, in_near_shadow_map,
};
use engine::module::stats::DrawCount;
use engine::module::sun::Sun;
use engine::module::ui_layer::UiLayer;
use engine::module::view_camera::ViewCamera;
use engine::module::world::ObjectId;

/// File name of the cars' shader in `assets/shaders/`, joined after the engine's.
pub const SHADER_FILE: &str = "car.wgsl";

/// How far a car reaches from its centre: its own half length (the longest, the
/// crossover's nose, 2.31 m) with some margin.
const CAR_REACH: f32 = 2.5;
/// Share of the sky light that the car takes from the ground right below it.
const CONTACT_SHADE: f32 = 0.6;
/// Half the length and half the width of that shade, without its soft edge.
const CONTACT_HALF_SIZE: Vec2 = Vec2::new(1.75, 0.4);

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

/// Floats per window vertex: position (3) + place in the pane and code (3) + normal (3).
const FLOATS_PER_WINDOW_VERTEX: usize = 9;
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

/// Meshes of one detachable part: one per look, one per cabin colour (a door's card), its
/// broken lamps, and last its windows.
const PART_MESHES: usize = LOOK_COUNT + CABIN_COLOUR_COUNT + 2;
/// The meshes of one car: the body (one per look), the tyre, the hub and the brake disc of
/// each wheel, hub bar, the dark surface under removable parts, the generated body's seats,
/// the door jambs and the model's interior (one per cabin colour), the engine bay and the
/// engine (one per bay colour), the underbody, the running gear and each wheel's caliper
/// (again one per bay colour), the broken lamps and the windows of the body, and the
/// meshes of each part.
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
/// How often each of a car's meshes is drawn, in mesh order: once, except the hub bar.
const MESH_INSTANCES: [u32; CAR_MESH_COUNT] = {
    let mut instances = [1; CAR_MESH_COUNT];
    instances[BAR_MESH] = WHEEL_COUNT as u32;
    instances
};
/// The instances of one car, in mesh order.
const CAR_INSTANCES: usize = CAR_MESH_COUNT + WHEEL_COUNT - 1;
/// Colours of the generated car; a loaded model brings its own.
const PAINT_COLOUR: [f32; 3] = [0.75, 0.08, 0.05];
const GLASS_COLOUR: [f32; 3] = [0.08, 0.12, 0.16];
const INNER_COLOUR: [f32; 3] = [0.025, 0.022, 0.02];
const TYRE_COLOUR: [f32; 3] = [0.03, 0.03, 0.035];
const HUB_COLOUR: [f32; 3] = [0.6, 0.6, 0.62];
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

/// The pipelines of the cars, made of the engine's shader with `car.wgsl` after it.
struct CarPipelines {
    /// The car's meshes, from both sides: the body is a thin shell. Seen from inside, and
    /// lit through its window openings, its far side must still be there.
    body: wgpu::RenderPipeline,
    paint: wgpu::RenderPipeline,
    /// Broken lamps.
    crack: wgpu::RenderPipeline,
    debris: wgpu::RenderPipeline,
    /// Windows, blended: first the panes seen from inside, which are the far ones, then
    /// those seen from outside.
    far_glass: wgpu::RenderPipeline,
    near_glass: wgpu::RenderPipeline,
    near_shadow: wgpu::RenderPipeline,
    far_shadow: wgpu::RenderPipeline,
}

impl CarPipelines {
    /// `group` is the layout of bind group 2 (`SharedGpu::group`).
    fn new(shader: &SceneShader<'_>, group: &wgpu::BindGroupLayout) -> Self {
        let plain = shader.layout("car pipeline layout", &[]);
        let with_group = shader.layout("car paint pipeline layout", &[group]);
        let back = Some(wgpu::Face::Back);
        // Windows: the same as a mesh, and the normal after the six floats.
        let window_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: (FLOATS_PER_WINDOW_VERTEX * size_of::<f32>()) as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 7 => Float32x3],
            }),
            Some(INSTANCE_LAYOUT),
        ];
        // The paint: the same as a mesh, and the undamaged position and point index from a
        // buffer of its own.
        let paint_buffers = [
            Some(VERTEX_LAYOUT),
            Some(INSTANCE_LAYOUT),
            Some(wgpu::VertexBufferLayout {
                array_stride: (REST_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![7 => Float32x4],
            }),
        ];
        let body = LitPipeline {
            label: "car pipeline",
            layout: &plain,
            entry_points: ("vs_main", "fs_car"),
            buffers: &MESH_BUFFERS,
            cull: None,
            blended: false,
        };
        let far_glass = LitPipeline {
            label: "car far glass pipeline",
            entry_points: ("vs_glass", "fs_glass"),
            buffers: &window_buffers,
            cull: Some(wgpu::Face::Front),
            blended: true,
            ..body
        };
        Self {
            body: shader.lit(&body),
            paint: shader.lit(&LitPipeline {
                label: "car paint pipeline",
                layout: &with_group,
                entry_points: ("vs_paint", "fs_paint"),
                buffers: &paint_buffers,
                ..body
            }),
            crack: shader.lit(&LitPipeline {
                label: "car crack pipeline",
                layout: &with_group,
                entry_points: ("vs_pane", "fs_lamp"),
                ..body
            }),
            debris: shader.lit(&LitPipeline {
                label: "car debris pipeline",
                cull: back,
                ..body
            }),
            near_glass: shader.lit(&LitPipeline {
                label: "car near glass pipeline",
                cull: back,
                ..far_glass
            }),
            far_glass: shader.lit(&far_glass),
            near_shadow: shader.shadow("car shadow pipeline", ShadowMap::Near, None),
            far_shadow: shader.shadow("car far shadow pipeline", ShadowMap::Far, None),
        }
    }
}

/// What all cars share on the GPU.
struct SharedGpu {
    /// The layout of bind group 2 (paint and broken lamps): the ridges of the side creases
    /// and the paint damage of the car, and the colours of the lamps.
    group: wgpu::BindGroupLayout,
    /// The colours of the headlights and the tail lamps of the driven car, which the
    /// remains of all broken lamps take; mirrors `Lamps` in `car.wgsl`.
    lamps: wgpu::Buffer,
}

/// Floats of `SharedGpu::lamps`: two colours with one unused float each.
const LAMP_FLOATS: usize = 8;

impl SharedGpu {
    fn new(gpu: &Gpu) -> Self {
        let buffer = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let (vertex, fragment) = (wgpu::ShaderStages::VERTEX, wgpu::ShaderStages::FRAGMENT);
        Self {
            group: gpu
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("car layout"),
                    entries: &[
                        buffer(0, fragment, wgpu::BufferBindingType::Uniform),
                        buffer(1, vertex, storage),
                        buffer(2, fragment, wgpu::BufferBindingType::Uniform),
                    ],
                }),
            lamps: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("car lamp colours"),
                size: (LAMP_FLOATS * size_of::<f32>()) as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }
}

/// What the GPU holds of one car: the meshes of its body, wheels and interior made from
/// its type's model, its instances, the buffers of its paint and side creases, and what
/// rebuilding the body needs. Built again when the car's type changes
/// (`CarLayer::sync_cars`).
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
    /// The crease and paint damage buffers and the shared colours of the lamps.
    bind_group: wgpu::BindGroup,
    /// The paint damage of every body point (`PaintDamage::pack`), the words last packed,
    /// and `CarsView::restarts` and `PaintDamage::version` of the uploaded damage.
    paint_buffer: wgpu::Buffer,
    paint_words: Vec<u32>,
    paint_version: Option<(u64, u64)>,
    /// `CarView::damage_version`, `Breakage::version` and `CarView::parts_version` of the
    /// uploaded body; `None` before the first upload.
    body_version: Option<(u64, u64, u64)>,
    /// `CarsView::restarts` when the body was last brought up to date or found so.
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

/// Everything the cars need to be drawn in the scene, and the `RenderLayer` that draws
/// them. `prepare` brings it up to date with the cars; it keeps what drawing reads.
pub(crate) struct CarLayer {
    shared: SharedGpu,
    /// `None` when a shader is missing or invalid; no car is drawn then.
    pipelines: Option<CarPipelines>,
    /// Built by `load_shader`, for `use_shader`.
    loaded: Option<CarPipelines>,
    /// One per car of the scene, in the order of `CarsView::cars`.
    cars: Vec<CarGpu>,
    /// `CarsView::roster` of the last frame: the cars are built anew when it changes.
    roster: u64,
    /// Scratch space for rebuilding a car's vertices, shared by the cars.
    scratch: Vec<f32>,
    shard_buffer: wgpu::Buffer,
    debris_buffer: wgpu::Buffer,
    /// Scratch space for the instances of the debris.
    debris_instances: Vec<f32>,
    /// The lamp colours last uploaded.
    lamps: Option<[[f32; 3]; 2]>,
    /// Of each car of the last `prepare`, in the order of `cars`.
    poses: Vec<Pose>,
    /// The car that the camera and the near shadow map follow, and the middle of that map.
    near: Option<usize>,
    focus: Vec3,
    /// How many pieces of debris there are.
    debris: u32,
    /// What the last `prepare` took, for `drawn`.
    uploads: Duration,
    rebuilding: Duration,
    rebuild_parts: RebuildTimes,
    /// What is measured, if `enable_stats` was called.
    stats: Option<Box<RenderStats>>,
}

pub struct CarRenderer {
    scene: SceneRenderer,
    layer: CarLayer,
    /// The chase camera, the free one of edit mode, and what they follow (which the near
    /// shadows follow too).
    camera: ViewCamera,
    highlight: Option<ObjectId>,
}

impl CarGpu {
    /// The GPU data for `car`: its body, wheels, interior and underside from its model.
    /// The body is filled by the first `update_body`; `scratch` gets room for it. The
    /// meshes that are never rewritten (tyres, hubs, discs, calipers) are taken from
    /// `donor`, a car of the same type and source, if there is one.
    fn new(
        gpu: &Gpu,
        shared: &SharedGpu,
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
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("car bind group"),
            layout: &shared.group,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: crease_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: paint_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: shared.lamps.as_entire_binding(),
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
        let instance_buffer = instance_buffer(gpu, "car instances", CAR_INSTANCES);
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
            bind_group,
            paint_buffer,
            paint_words: Vec::with_capacity(points * PAINT_WORDS),
            paint_version: None,
            body_version: None,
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

    /// The version of the body as the car now has it, as `body_version` keeps it.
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
                .body_version
                .is_some_and(|built| built != Self::version_of(car))
    }

    /// Uploads the body and the parts if the shape differs from the uploaded one. Returns
    /// where the time went if it did.
    fn update_body(
        &mut self,
        gpu: &Gpu,
        car: CarView,
        restarts: u64,
        out: &mut Vec<f32>,
    ) -> Option<RebuildTimes> {
        let breakage = car.breakage();
        let version = Self::version_of(car);
        self.body_restarts = restarts;
        self.body_waited = 0;
        if self.body_version == Some(version) {
            return None;
        }
        self.body_version = Some(version);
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
            out.clear();
            let keep = |index, part| !missing(part) && opaque(look, index);
            let first = starts.looks[look];
            shaded_vertices(shading, first, (shown, turns), &faces.parts, keep, out);
            mesh.write(gpu, out);
            if look == PAINT {
                out.clear();
                let keep = |index, part| !missing(part) && opaque(look, index);
                rest_vertices(faces, rest, keep, out);
                timed(&mut times.writes, || {
                    write_floats(gpu, &self.rest_buffers[0], out)
                });
            }
        }
        timed(&mut times.writes, || {
            write_creases(gpu, &self.crease_buffer, car)
        });
        // A model brings the dark faces under its parts. For the generated body they are
        // made where parts are missing: the same triangles, dark and sunk in. Their
        // borders stay, so there is no gap.
        out.clear();
        let interior = &self.interior;
        let model_bay: Option<&EngineBay> = car.model().map(|m| &m.bay);
        for face in 0..body.inner.len() {
            // The dark copy of the hood would cover the engine.
            if model_bay.is_none_or(|bay| bay.under_hood.get(face) != Some(&true)) {
                shading.push(starts.inner + face, shown, turns, out);
            }
        }
        let generated = car.model().is_none();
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

        // The engine bay is seen only once the hood is buckled, loose or off. It lies
        // under the hood, so it follows the body without the buckling.
        let under_hood = car.body_dented();
        if let (Some(buffers), Some(bay)) = (&mut self.bay, model_bay) {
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
        if let (Some(soft), Some(model)) = (&mut self.underbody, car.model()) {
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

        if let (Some(buffers), Some(model)) = (&mut self.gear, car.model()) {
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

        let part_meshes = self.meshes[WINDOW_MESH + 1..]
            .as_chunks_mut::<PART_MESHES>()
            .0;
        for (part, meshes) in parts.iter().zip(part_meshes) {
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
    /// `restarts` is `CarsView::restarts`, which tells a rebuilt scene.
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

    /// Uploads the instances of the car's meshes, in mesh order. `selected`: in the editor.
    fn update_instances(&self, gpu: &Gpu, car: CarView, selected: bool) {
        let pose = car.pose();
        let wheels = car.wheel_poses();
        let hubs = car.hub_poses();
        let tint = |colour: [f32; 3]| match selected {
            true => highlighted(colour),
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
        // Pose, colour and material, in mesh order.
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
            let lining = cabin.map(|(_, colour, material)| (pose, colour, material));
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

/// Writes instances (pose, colour, material) into `data`, one block of
/// `FLOATS_PER_INSTANCE` each; the rest of `data` stays as it is.
fn write_instances(data: &mut [f32], instances: impl Iterator<Item = (Pose, [f32; 3], f32)>) {
    for (chunk, (pose, colour, material)) in data
        .as_chunks_mut::<FLOATS_PER_INSTANCE>()
        .0
        .iter_mut()
        .zip(instances)
    {
        *chunk = instance(pose, colour, material);
    }
}

impl CarRenderer {
    /// Creates the scene renderer and the cars' meshes and loads the shaders. A missing or
    /// broken shader is logged and never fails construction.
    pub fn new(
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        sim: CarsView,
    ) -> Result<Self, String> {
        let has_assets = assets_dir.is_some();
        let mut scene = SceneRenderer::new(window, options, assets_dir)?;
        scene.prepare_props(ObstacleKind::ALL.map(ObstacleKind::half_extents));
        let layer = CarLayer::new(scene.gpu(), sim)?;
        let mut renderer = Self {
            scene,
            layer,
            camera: ViewCamera::new(),
            highlight: None,
        };
        // Without the folder the window has reported it.
        if has_assets && let Err(err) = renderer.reload_shader() {
            log::error("renderer", format_args!("{err}"));
        }
        Ok(renderer)
    }

    /// Starts measuring frames (`--frames`, `--profile`); `created` is the time `new`
    /// took.
    pub fn enable_stats(&mut self, created: Duration) {
        self.layer.enable_stats(created);
    }

    /// What was measured since `enable_stats`; measuring stops.
    pub fn take_stats(&mut self) -> Option<Box<RenderStats>> {
        self.layer.take_stats()
    }

    pub fn gpu(&self) -> &Gpu {
        self.scene.gpu()
    }

    /// The sun that lights and shadows the scene.
    pub fn sun_mut(&mut self) -> &mut Sun {
        &mut self.scene.sun
    }

    /// A mouse drag in pixels: looks around with the free camera, else orbits the car.
    pub fn look(&mut self, dx: f32, dy: f32) {
        self.camera.look(dx, dy);
    }

    /// Wheel notches: moves the free camera, else zooms the orbit.
    pub fn scroll(&mut self, lines: f32) {
        self.camera.scroll(lines);
    }

    /// Flies the free camera for a frame of `seconds`; does nothing outside edit mode.
    pub fn fly(&mut self, input: FlyInput, seconds: f32) {
        self.camera.fly(input, seconds);
    }

    /// C: the free camera centres on `point`; outside edit mode, back to the chase view.
    pub fn centre_view(&mut self, point: Vec3) {
        self.camera.centre_view(point);
    }

    /// What the editor wants to see: the free camera (`editing`) instead of the chase
    /// camera, and the object to highlight.
    pub fn set_edit_view(&mut self, editing: bool, highlight: Option<ObjectId>) {
        self.camera.set_editing(editing);
        self.highlight = highlight;
    }

    /// What the camera follows from the next frame on: a car or an obstacle, or with `None`
    /// (or something that is not there) the driven car.
    pub fn set_follow(&mut self, id: Option<ObjectId>) {
        self.camera.set_follow(id);
    }

    /// The followed thing: its id, the index of the car if it is one, and where it is.
    fn subject(&self, sim: CarsView) -> (Option<ObjectId>, Pose) {
        let followed = self.camera.follow().and_then(|id| {
            let pose = sim.pose_of_object(id)?;
            Some((Some(id), pose))
        });
        followed.unwrap_or_else(|| {
            let driven = sim.driven_index();
            let id = sim.layout().cars.get(driven).map(|car| car.id.object());
            (id, sim.car_pose())
        })
    }

    /// The eye and the look-at point of the last drawn frame; `None` before the first.
    pub fn last_view(&self) -> Option<(Vec3, Vec3)> {
        self.camera.last_view()
    }

    /// The camera of the picture being drawn: in edit mode the free camera as it is now,
    /// which this frame shows, else that of the last frame.
    #[cfg(feature = "editor")]
    pub fn camera(&self) -> Camera {
        self.camera.camera(self.size())
    }

    /// The ray from that camera through the window pixel `cursor`.
    #[cfg(feature = "editor")]
    pub fn cursor_ray(&self, cursor: (f64, f64)) -> Ray {
        self.camera.cursor_ray(cursor, self.size())
    }

    /// The point on the ground the camera of the last frame looks at.
    #[cfg(feature = "editor")]
    pub fn look_point(&self) -> Vec3 {
        self.camera.look_point()
    }

    /// The size of the window surface in pixels.
    #[cfg(feature = "editor")]
    fn size(&self) -> (f32, f32) {
        let config = &self.scene.gpu().config;
        (config.width as f32, config.height as f32)
    }

    pub fn gpu_mut(&mut self) -> &mut Gpu {
        self.scene.gpu_mut()
    }

    /// Whether there is what it takes to draw the scene.
    pub fn ready(&self) -> bool {
        self.scene.ready() && self.layer.ready()
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.scene.gpu_mut().resize(width, height);
    }

    /// Rebuilds all pipelines from the scene's and the cars' shader files (hot reload). On
    /// any error all previous pipelines stay in use, so that those of the engine and of the
    /// cars always fit together, and the error is returned.
    pub fn reload_shader(&mut self) -> Result<(), String> {
        let scene = self.scene.build_pipelines()?;
        self.layer.load_shader(&self.scene)?;
        self.scene.use_pipelines(scene);
        self.layer.use_shader();
        Ok(())
    }

    /// Renders one frame. Skips it when the surface is temporarily unavailable.
    /// The UI, if any, is drawn on top.
    pub fn render(&mut self, sim: CarsView, ui: Option<&mut UiLayer>) {
        let Some(frame) = self.scene.gpu_mut().acquire() else {
            return;
        };
        let (subject, pose) = self.subject(sim);
        let (eye, target) = self.camera.update(subject, pose, sim.time());
        let gpu = self.scene.gpu();
        if !self
            .layer
            .prepare(gpu, sim, subject, pose.position, self.highlight)
        {
            return;
        }
        let view = SceneView {
            eye,
            target,
            // The shadow maps follow the same car as the camera.
            focus: pose.position,
            props: sim.world().props(),
            // A car is no prop; its own instances show it.
            highlight: self.highlight,
        };
        let cost = self.scene.render(frame, &view, &[&self.layer], ui);
        self.layer.drawn(&cost);
    }
}

impl CarLayer {
    /// The meshes of the cars of `sim`; no pipelines yet (`load_shader`, `use_shader`).
    pub(crate) fn new(gpu: &Gpu, sim: CarsView) -> Result<Self, String> {
        let shared = SharedGpu::new(gpu);
        let mut scratch = Vec::new();
        let mut cars: Vec<CarGpu> = Vec::with_capacity(MAX_CARS);
        for car in sim.cars() {
            let donor = donor_for(&cars, car);
            let built = CarGpu::new(gpu, &shared, car, donor, &mut scratch)?;
            cars.push(built);
        }
        let shard = shard_mesh();
        let shard_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car shard"),
            size: size_of_val(&shard) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&shard_buffer, 0, bytemuck::cast_slice(&shard));
        let most_debris = MAX_PIECES as usize + MAX_SPARKS;
        Ok(Self {
            shared,
            pipelines: None,
            loaded: None,
            cars,
            roster: 0,
            scratch,
            shard_buffer,
            debris_buffer: instance_buffer(gpu, "car debris instances", most_debris),
            debris_instances: Vec::with_capacity(most_debris * FLOATS_PER_INSTANCE),
            lamps: None,
            poses: Vec::with_capacity(MAX_CARS),
            near: None,
            focus: Vec3::ZERO,
            debris: 0,
            uploads: Duration::ZERO,
            rebuilding: Duration::ZERO,
            rebuild_parts: RebuildTimes::default(),
            stats: None,
        })
    }

    /// Builds the cars' pipelines from the scene's shader file and `car.wgsl`, and keeps
    /// them aside for `use_shader`.
    pub(crate) fn load_shader(&mut self, scene: &SceneRenderer) -> Result<(), String> {
        let group = &self.shared.group;
        let built = scene.load_shader(Some(SHADER_FILE), |shader| CarPipelines::new(shader, group));
        self.loaded = Some(built?);
        Ok(())
    }

    /// Puts the pipelines of the last `load_shader` to use.
    pub(crate) fn use_shader(&mut self) {
        if let Some(pipelines) = self.loaded.take() {
            self.pipelines = Some(pipelines);
        }
    }

    pub(crate) fn ready(&self) -> bool {
        self.pipelines.is_some()
    }

    /// Starts measuring frames (`--frames`, `--profile`); `created` is the time making the
    /// renderer took.
    pub(crate) fn enable_stats(&mut self, created: Duration) {
        let stats = self.stats.get_or_insert_default();
        stats.profile.record(Phase::RendererCreation, created);
    }

    /// What was measured since `enable_stats`; measuring stops.
    pub(crate) fn take_stats(&mut self) -> Option<Box<RenderStats>> {
        self.stats.take()
    }

    /// Brings everything up to date with the cars before a frame: `followed` is what the
    /// camera follows, `focus` the middle of the near shadow map and `highlight` the object
    /// to show as selected. Returns whether the cars can be drawn.
    pub(crate) fn prepare(
        &mut self,
        gpu: &Gpu,
        sim: CarsView,
        followed: Option<ObjectId>,
        focus: Vec3,
        highlight: Option<ObjectId>,
    ) -> bool {
        if !self.sync_cars(gpu, sim) {
            return false;
        }
        let driven = sim.driven_index();
        // `sync_cars` keeps one per car, and the driven one is among them.
        let Some(driven_gpu) = self.cars.get(driven) else {
            return false;
        };
        let colours = driven_gpu.colours;
        let start = Instant::now();
        self.update_lamps(gpu, [colours[HEADLIGHT], colours[TAILLIGHT]]);
        let restarts = sim.restarts();
        // Of the bodies whose rebuild can wait, one a frame: rebuilding one takes most of
        // a frame's time.
        let waiting = self.cars.iter().zip(sim.cars()).map(|(built, car)| {
            built
                .rebuild_can_wait(car, restarts)
                .then_some(built.body_waited)
        });
        let chosen = next_rebuild(waiting, driven);
        let cars = self.cars.iter_mut().zip(sim.cars());
        let mut upload_time = start.elapsed();
        let mut rebuild_time = Duration::ZERO;
        let mut rebuild_parts = RebuildTimes::default();
        for (index, ((built, car), spawn)) in cars.zip(&sim.layout().cars).enumerate() {
            let selected = highlight == Some(spawn.id.object());
            timed(&mut upload_time, || {
                built.update_instances(gpu, car, selected)
            });
            if chosen != Some(index) && built.rebuild_can_wait(car, restarts) {
                built.body_waited = built.body_waited.saturating_add(1);
            } else {
                let start = Instant::now();
                if let Some(times) = built.update_body(gpu, car, restarts, &mut self.scratch) {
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
            timed(&mut upload_time, || built.update_paint(gpu, car, restarts));
        }
        let start = Instant::now();
        self.debris = self.update_debris(gpu, sim, &colours);
        upload_time += start.elapsed();
        self.poses.clear();
        self.poses.extend(sim.cars().map(|car| car.pose()));
        self.near = followed.and_then(|id| sim.index_of_object(id));
        self.focus = focus;
        self.uploads = upload_time;
        self.rebuilding = rebuild_time;
        self.rebuild_parts = rebuild_parts;
        true
    }

    /// Notes what the frame that was just drawn took.
    pub(crate) fn drawn(&mut self, cost: &FrameCost) {
        let Some(stats) = &mut self.stats else {
            return;
        };
        stats.frame(cost.drawn);
        let parts = &self.rebuild_parts;
        let profile = &mut stats.profile;
        profile.record(Phase::Acquire, cost.acquire);
        // Only the frames that rebuilt a body.
        profile.record_nonzero(Phase::Rebuild, self.rebuilding);
        profile.record_nonzero(Phase::Normals, parts.normals);
        profile.record_nonzero(Phase::NormalTurns, parts.turns);
        profile.record_nonzero(Phase::VertexWrites, parts.writes);
        profile.record(Phase::Uploads, self.uploads + cost.uploads);
        profile.record(Phase::Encode, cost.encode);
        profile.record(Phase::Submit, cost.submit);
        profile.record(Phase::Present, cost.present);
    }

    /// Uploads the colours of the lamps if they are others than before.
    fn update_lamps(&mut self, gpu: &Gpu, lamps: [[f32; 3]; 2]) {
        if self.lamps == Some(lamps) {
            return;
        }
        self.lamps = Some(lamps);
        let mut data = [0.0_f32; LAMP_FLOATS];
        data[0..3].copy_from_slice(&lamps[0]);
        data[4..7].copy_from_slice(&lamps[1]);
        write_floats(gpu, &self.shared.lamps, &data);
    }

    /// Fills and uploads the instances of the debris; returns how many there are.
    /// `colours`: by look, of the driven car, whose colours all pieces take for now.
    fn update_debris(&mut self, gpu: &Gpu, sim: CarsView, colours: &[[f32; 3]; LOOK_COUNT]) -> u32 {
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
            gpu.queue
                .write_buffer(&self.debris_buffer, 0, bytemuck::cast_slice(out));
        }
        (out.len() / FLOATS_PER_INSTANCE) as u32
    }

    /// Builds the GPU data of each car again if that car was rebuilt for another type (the
    /// editor changed it), and keeps one per car of the scene. Returns whether the cars
    /// can be drawn.
    fn sync_cars(&mut self, gpu: &Gpu, sim: CarsView) -> bool {
        // Cars were added or taken out: what is kept per index may belong to another car.
        // The old ones still lend their shared meshes to the new.
        let mut old = Vec::new();
        if sim.roster() != self.roster {
            self.roster = sim.roster();
            old = std::mem::take(&mut self.cars);
        }
        // The scene never holds more than `MAX_CARS`.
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
            match CarGpu::new(gpu, &self.shared, car, donor, &mut self.scratch) {
                Ok(built) if index < self.cars.len() => self.cars[index] = built,
                Ok(built) => self.cars.push(built),
                Err(err) => {
                    log::error(
                        "renderer",
                        format_args!("cannot build the meshes of the car: {err}"),
                    );
                    return false;
                }
            }
        }
        true
    }
}

impl CarLayer {
    /// Draws the meshes passing `drawn` of every car, in the order of the cars.
    fn draw_cars(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        counted: &mut DrawCount,
        drawn: impl Fn(usize) -> bool,
    ) {
        for car in &self.cars {
            car.draw(pass, counted, &drawn);
        }
    }

    /// Light goes through the windows into the cabin, so they cast no shadow.
    fn draw_shadows(
        &self,
        map: ShadowMap,
        pass: &mut wgpu::RenderPass<'_>,
        counted: &mut DrawCount,
    ) {
        let centre = self.focus;
        let whole = |i| !is_window_mesh(i);
        let parts = |i| i > WINDOW_MESH && !is_window_mesh(i);
        for (index, (car, pose)) in self.cars.iter().zip(&self.poses).enumerate() {
            let position = pose.position;
            match map {
                // The near map follows one car. Other cars shade through the far map,
                // except those that reach into the near map's area: there the shader reads
                // the near map only.
                ShadowMap::Near => {
                    if self.near == Some(index) || in_near_shadow_map(position, centre, CAR_REACH) {
                        car.draw(pass, counted, whole);
                    }
                }
                // The shadow of that car itself is all in the near map, but parts that came
                // off may lie anywhere.
                ShadowMap::Far if !in_far_shadow_map(position, centre) => {}
                ShadowMap::Far if self.near == Some(index) => car.draw(pass, counted, parts),
                ShadowMap::Far => car.draw(pass, counted, whole),
            }
        }
    }
}

impl RenderLayer for CarLayer {
    fn ground_shades(&self, shades: &mut GroundShades) {
        for &pose in &self.poses {
            shades.push(contact_shade(pose));
        }
    }

    /// Per pipeline every car; the debris after the cars, the windows last.
    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, counted: &mut DrawCount) {
        let Some(pipelines) = &self.pipelines else {
            return;
        };
        match stage {
            Stage::Shadow(map) => {
                pass.set_pipeline(match map {
                    ShadowMap::Near => &pipelines.near_shadow,
                    ShadowMap::Far => &pipelines.far_shadow,
                });
                self.draw_shadows(map, pass, counted);
            }
            Stage::Opaque => {
                pass.set_pipeline(&pipelines.body);
                self.draw_cars(pass, counted, |i| {
                    !is_crack_mesh(i) && !is_window_mesh(i) && paint_slot(i).is_none()
                });
                pass.set_pipeline(&pipelines.paint);
                for car in &self.cars {
                    pass.set_bind_group(2, &car.bind_group, &[]);
                    car.draw(pass, counted, |i| paint_slot(i).is_some());
                }
                pass.set_pipeline(&pipelines.crack);
                for car in &self.cars {
                    pass.set_bind_group(2, &car.bind_group, &[]);
                    car.draw(pass, counted, is_crack_mesh);
                }
                if self.debris > 0 {
                    pass.set_pipeline(&pipelines.debris);
                    pass.set_vertex_buffer(0, self.shard_buffer.slice(..));
                    pass.set_vertex_buffer(1, self.debris_buffer.slice(..));
                    pass.draw(0..SHARD_VERTICES, 0..self.debris);
                    counted.draw(SHARD_VERTICES / 3, self.debris);
                }
            }
            Stage::Transparent => {
                for glass in [&pipelines.far_glass, &pipelines.near_glass] {
                    pass.set_pipeline(glass);
                    self.draw_cars(pass, counted, is_window_mesh);
                }
            }
        }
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

/// The shade on the ground under a car at `pose`: less the higher the car is above its
/// resting place.
fn contact_shade(pose: Pose) -> GroundShade {
    let car = pose.position;
    let forward = pose.rotation * Vec3::X;
    let heading = Vec3::new(forward.x, 0.0, forward.z).normalize_or(Vec3::X);
    GroundShade {
        centre: Vec2::new(car.x, car.z),
        heading: Vec2::new(heading.x, heading.z),
        half_size: CONTACT_HALF_SIZE,
        strength: CONTACT_SHADE * (1.0 - (car.y - CAR_REST_HEIGHT) / 1.5).clamp(0.0, 1.0),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car::CarSim;
    use std::path::Path;

    use engine::module::render::{MAX_GROUND_SHADES, shader_files};
    use engine::module::shader::ShaderSource;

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
    fn instances_have_room_for_a_car() {
        let per_car: u32 = MESH_INSTANCES.iter().sum();
        assert_eq!(per_car as usize, CAR_INSTANCES);
        assert_eq!(MESH_INSTANCES[BAR_MESH], WHEEL_COUNT as u32);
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

    /// The two shader files together, as the window joins them.
    #[test]
    fn the_shader_fits_the_scene_shader_and_the_blocks_as_they_are_written() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let files = shader_files(&assets, Some(SHADER_FILE));
        let source = ShaderSource::read(&files).expect("the shaders are in the assets");
        let shader = source.check().unwrap_or_else(|err| panic!("{err}"));
        for (name, floats) in [("Creases", CREASE_FLOATS), ("Lamps", LAMP_FLOATS)] {
            assert_eq!(shader.struct_size(name), Some(floats * size_of::<f32>()));
        }
        for entry_point in [
            "vs_main", "fs_car", "vs_paint", "fs_paint", "vs_pane", "fs_lamp", "vs_glass",
            "fs_glass",
        ] {
            assert!(shader.has_entry_point(entry_point), "{entry_point}");
        }
        // Every car of a scene has room for its shade.
        const { assert!(MAX_CARS <= MAX_GROUND_SHADES) };
    }

    #[test]
    fn the_shade_under_a_car_fades_as_it_rises() {
        let start = CarSim::new().car_pose();
        let shade = contact_shade(start);
        assert_eq!(shade.centre, Vec2::new(start.position.x, start.position.z));
        // The car starts facing -x.
        assert!((shade.heading - Vec2::NEG_X).abs().max_element() < 1e-6);
        assert_eq!(shade.strength, CONTACT_SHADE);
        let mut lifted = start;
        lifted.position.y += 0.75;
        assert!((contact_shade(lifted).strength - CONTACT_SHADE * 0.5).abs() < 1e-6);
        lifted.position.y += 1.0;
        assert_eq!(contact_shade(lifted).strength, 0.0);
    }

    #[test]
    fn cars_reaching_into_the_near_shadow_map_are_drawn_into_it() {
        let driven = CarSim::new().car_pose().position;
        let near = |offset: Vec3| in_near_shadow_map(driven + offset, driven, CAR_REACH);
        // Side by side, bumper to bumper and touching: all in.
        for gap in [0.0, 2.0, 4.5, 8.0] {
            assert!(near(Vec3::Z * gap), "{gap}");
        }
        // A car 10 m away is far map only, as is one in the middle of the far map.
        assert!(!near(Vec3::Z * 10.0) && !near(Vec3::X * 30.0));
        assert!(in_far_shadow_map(driven + Vec3::X * 30.0, driven));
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
}
