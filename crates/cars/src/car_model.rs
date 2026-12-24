//! The car model loaded from `assets/models/<type>.glb` (spec section 3.12), in the car
//! frame (+x forward, +y up, +z right, origin at the body centre). The body and the
//! detachable parts become one welded `Surface`, so that dents leave no cracks; parts are
//! identified by node name. The largest connected piece of it is the body itself; the
//! other pieces (lamps, grilles, handles, mirrors, the dark faces underneath) follow it
//! when it is dented, and so do the door jambs and cards (`Surface::lining`). The rigid
//! cabin is the node `Interior`, which may be absent, and the engine bay the nodes `EngineBay`
//! and `Engine` (`engine_bay`), and the underside the nodes `Underbody`, `RunningGear` and
//! `Caliper_*` (`underside`), which may be absent too. No window or GPU dependency; `car` is
//! handed the result.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use glam::{Mat4, Vec3};

use crate::car::{CarSet, CarSim, CarsMut, CarsView};
use crate::car_body::{
    CABIN_COLOUR_COUNT, DARK, Follower, LOOK_COUNT, PAINT, PART_COUNT, PartKind, Surface,
};
use crate::car_params::CarFiles;
use crate::car_type::{CarType, Shape};
use crate::crease;
use crate::engine_bay::{BAY_COLOUR_COUNT, BayMesh, EngineBay};
use crate::paint_damage::PaintTopology;
use crate::panels::{Bands, Panel};
use crate::underside::Underside;
use crate::vehicle::WHEEL_COUNT;

use engine::module::log;

/// The nodes of the body and the part that each belongs to. The front fenders are not
/// detachable: they are dented with the body.
const BODY_NODES: [(&str, Option<PartKind>, NodePanel); 13] = [
    ("Body", None, NodePanel::Bands),
    // The front fenders are part of the deforming body, but panels of their own.
    ("Fender_FL", None, NodePanel::Fixed(Panel::FenderFL)),
    ("Fender_FR", None, NodePanel::Fixed(Panel::FenderFR)),
    (
        "Bumper_F",
        Some(PartKind::FrontBumper),
        NodePanel::Fixed(Panel::BumperF),
    ),
    (
        "Bumper_R",
        Some(PartKind::RearBumper),
        NodePanel::Fixed(Panel::BumperR),
    ),
    ("Hood", Some(PartKind::Hood), NodePanel::Fixed(Panel::Hood)),
    (
        "Door_L",
        Some(PartKind::LeftDoor),
        NodePanel::Fixed(Panel::DoorL),
    ),
    (
        "Door_R",
        Some(PartKind::RightDoor),
        NodePanel::Fixed(Panel::DoorR),
    ),
    (
        "Door_RL",
        Some(PartKind::LeftRearDoor),
        NodePanel::Fixed(Panel::DoorRL),
    ),
    (
        "Door_RR",
        Some(PartKind::RightRearDoor),
        NodePanel::Fixed(Panel::DoorRR),
    ),
    (
        "Trunk",
        Some(PartKind::Trunk),
        NodePanel::Fixed(Panel::Trunk),
    ),
    // Children of the front doors in the file.
    (
        "Mirror_L",
        Some(PartKind::LeftDoor),
        NodePanel::Fixed(Panel::DoorL),
    ),
    (
        "Mirror_R",
        Some(PartKind::RightDoor),
        NodePanel::Fixed(Panel::DoorR),
    ),
];
/// How the faces of a node get their panel: all the same, or by the car type's bands
/// (`CarType::panels`).
#[derive(Clone, Copy)]
enum NodePanel {
    Fixed(Panel),
    Bands,
}
/// The node origins that are the hinges of their parts.
const HINGE_NODES: [(&str, PartKind); 6] = [
    ("Hood", PartKind::Hood),
    ("Door_L", PartKind::LeftDoor),
    ("Door_R", PartKind::RightDoor),
    ("Door_RL", PartKind::LeftRearDoor),
    ("Door_RR", PartKind::RightRearDoor),
    ("Trunk", PartKind::Trunk),
];
/// Node names of the wheels, in the wheel order of `vehicle`.
const WHEEL_NODES: [&str; WHEEL_COUNT] = ["Wheel_FL", "Wheel_FR", "Wheel_RL", "Wheel_RR"];
/// The first `LOOK_COUNT` are the looks of the surface, in the order of `car_body`, then
/// come the wheel's tyre and hub, the cabin's, the engine bay's (which also uses the
/// paint, and whose colours the underside shares) and the brake discs.
const MATERIALS: [&str; DISC + 1] = [
    "Paint",
    "Glass",
    "Trim",
    "Chrome",
    "Headlight",
    "Taillight",
    "Inner",
    "Tyre",
    "Hub",
    "Jamb",
    "Lining",
    "Seat",
    "Dash",
    "Floor",
    "Aluminium",
    "Iron",
    "Plastic",
    "Rubber",
    "Battery",
    "Reservoir",
    "Accent",
    "Disc",
];
const TYRE: usize = LOOK_COUNT;
const HUB: usize = LOOK_COUNT + 1;
const CABIN: usize = LOOK_COUNT + 2;
const BAY: usize = CABIN + CABIN_COLOUR_COUNT;
const DISC: usize = BAY + BAY_COLOUR_COUNT - 1;
/// Node of the rigid cabin.
const INTERIOR_NODE: &str = "Interior";
/// Nodes of the engine bay: what bends with the body, and the engine.
const BAY_NODE: &str = "EngineBay";
const ENGINE_NODE: &str = "Engine";
/// Nodes of the underside: what bends with the body, what does not, and by wheel what
/// stands still on it.
const UNDERBODY_NODE: &str = "Underbody";
const GEAR_NODE: &str = "RunningGear";
const CALIPER_NODES: [&str; WHEEL_COUNT] = ["Caliper_FL", "Caliper_FR", "Caliper_RL", "Caliper_RR"];
/// Size of the cells that the body's triangles are sorted into to find the nearest one.
const SEARCH_CELL: f32 = 0.06;

/// Vertices closer together than this (m) become one point.
const WELD_DISTANCE: f32 = 1.0e-4;
/// Coordinates beyond this (m) are taken for bad data.
const LIMIT: f32 = 10.0;

/// The triangles of one wheel around its own centre, the axle along z.
pub struct WheelMesh {
    pub tyre: Vec<[Vec3; 3]>,
    pub hub: Vec<[Vec3; 3]>,
    /// The brake disc; empty if the model has none.
    pub disc: Vec<[Vec3; 3]>,
}

/// Linear base colours of the model's materials.
#[derive(Clone, Copy, Debug)]
pub struct Colours {
    /// By look, as `Surface::looks`; `DARK` is also the colour under the parts.
    pub looks: [[f32; 3]; LOOK_COUNT],
    pub tyre: [f32; 3],
    pub hub: [f32; 3],
    pub disc: [f32; 3],
    pub cabin: [[f32; 3]; CABIN_COLOUR_COUNT],
    /// The engine bay's; the first is the paint.
    pub bay: [[f32; 3]; BAY_COLOUR_COUNT],
}

pub struct CarModel {
    pub surface: Surface,
    pub wheels: [WheelMesh; WHEEL_COUNT],
    /// The rigid cabin in the car frame, by cabin colour; empty if the model has none.
    pub interior: [Vec<[Vec3; 3]>; CABIN_COLOUR_COUNT],
    /// Empty if the model has none.
    pub bay: EngineBay,
    /// Empty if the model has none.
    pub underside: Underside,
    pub colours: Colours,
    /// What the cars of each shape set build from `surface`, made by the first of them.
    creased: [OnceLock<CreasedBody>; Shape::COUNT],
}

/// The surface of a car of one type on a model, undamaged, and its paint's topology.
pub(crate) struct CreasedBody {
    /// The model's surface cut along the type's folds, the hood unwelded; a car dents
    /// its own copy.
    pub(crate) surface: Surface,
    pub(crate) paint: Arc<PaintTopology>,
}

impl CarModel {
    /// The body of a car of `car_type` on this model, made at the first call and kept:
    /// cutting it takes about 0.1 s.
    pub(crate) fn creased(&self, car_type: CarType) -> &CreasedBody {
        self.creased[car_type.shape_index()].get_or_init(|| {
            let mut surface = self.surface.clone();
            crease::cut(&mut surface, car_type.folds());
            surface.unweld(PartKind::Hood);
            let paint = Arc::new(PaintTopology::new(&surface));
            CreasedBody { surface, paint }
        })
    }
}

/// A car scene with a car of `car_type` and the model at `path` (that type's
/// `model_file`), or with the generated body and the reason when the model cannot be used.
pub fn sim_with_model_or_fallback(
    car_type: CarType,
    path: Option<&Path>,
) -> (CarSim, Option<String>) {
    let (sim, error, _) = sim_with_model_or_fallback_timed(car_type, path);
    (sim, error)
}

/// Like `sim_with_model_or_fallback`, with the time taken to load the model and then to
/// build the simulation (`--profile`).
pub fn sim_with_model_or_fallback_timed(
    car_type: CarType,
    path: Option<&Path>,
) -> (CarSim, Option<String>, [Duration; 2]) {
    let start = Instant::now();
    let (model, error) = match load_one_line(path, car_type) {
        Ok(model) => (Some(model), None),
        Err(line) => (None, Some(line)),
    };
    let loaded = start.elapsed();
    let sim = CarSim::for_type(car_type, model);
    (sim, error, [loaded, start.elapsed() - loaded])
}

/// The model at `path`, or why it cannot be used, in one line.
fn load_one_line(path: Option<&Path>, car_type: CarType) -> Result<Arc<CarModel>, String> {
    path.ok_or_else(|| "cannot find the `assets` directory".to_string())
        .and_then(|path| load(path, car_type))
        .map(Arc::new)
        .map_err(|err| err.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The models of the car types, each read when its type is first needed, for a scene that
/// can change the type of its car (the editor). A model that cannot be read is not kept:
/// the next change to its type tries again, so that a fixed file works.
pub struct CarLibrary {
    assets: Option<PathBuf>,
    models: Vec<Option<Arc<CarModel>>>,
}

impl CarLibrary {
    /// The library of a scene that began with `sim`, whose own models count as read.
    /// `assets` is the assets directory.
    pub fn new<'a>(assets: Option<PathBuf>, sim: impl Into<CarsView<'a>>) -> Self {
        let mut models = vec![None; CarType::count()];
        for (car_type, model) in sim.into().models() {
            models[car_type.index()] = Some(model);
        }
        Self { assets, models }
    }

    /// A library that has read nothing yet.
    pub(crate) fn empty(assets: Option<PathBuf>) -> Self {
        Self {
            assets,
            models: vec![None; CarType::count()],
        }
    }

    /// The model of `car_type`; `None` (the generated body, one error line logged) if it
    /// cannot be read.
    fn model(&mut self, car_type: CarType) -> Option<Arc<CarModel>> {
        let slot = &mut self.models[car_type.index()];
        if slot.is_none() {
            let path = self
                .assets
                .as_ref()
                .map(|dir| dir.join(car_type.model_file()));
            match load_one_line(path.as_deref(), car_type) {
                Ok(model) => *slot = Some(model),
                Err(error) => {
                    log::error("car", format_args!("{error}; using the generated car body"))
                }
            }
        }
        slot.clone()
    }

    /// Gives `sim` the model and car data of each of `types` that it has none for, so that
    /// cars of them can be added, loaded or brought back (the generated body, with one
    /// error line logged, where the model cannot be read).
    pub fn provide(
        &mut self,
        sim: &mut impl AsMut<CarSet>,
        types: impl IntoIterator<Item = CarType>,
        files: &CarFiles,
    ) {
        let sim = sim.as_mut();
        for car_type in types {
            if sim.has_kit(car_type) {
                continue;
            }
            let model = self.model(car_type);
            sim.set_kit(car_type, model, files.params(car_type));
        }
    }

    /// Follows `sim`: builds it anew if a car's layout asks for another type than the car
    /// is built for, with that type's model and car data. Returns that type if so.
    pub fn sync<'a>(&mut self, sim: impl Into<CarsMut<'a>>, files: &CarFiles) -> Option<CarType> {
        let sim = sim.into();
        let car_type = sim.set.wanted_type()?;
        let model = self.model(car_type);
        sim.set
            .switch_type(sim.world, model, files.params(car_type));
        Some(car_type)
    }
}

/// Loads the model of a car of `car_type` (whose panel bands split its body). Never
/// panics: every problem is returned as a message.
pub fn load(path: &Path, car_type: CarType) -> Result<CarModel, String> {
    let fail = |what: String| format!("cannot load car model {}: {what}", path.display());
    read(path)
        .and_then(|(document, buffers)| build(&document, &buffers, car_type.panels()))
        .map_err(fail)
}

fn read(path: &Path) -> Result<(gltf::Document, Vec<gltf::buffer::Data>), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    // The library subtracts the header size from the stated length without a check.
    if bytes.starts_with(b"glTF") {
        let length = bytes
            .get(8..12)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes);
        if length.is_none_or(|length| length < 12) {
            return Err("broken GLB header".to_string());
        }
    }
    let gltf::Gltf { document, blob } =
        gltf::Gltf::from_slice(&bytes).map_err(|e| e.to_string())?;
    let buffers =
        gltf::import_buffers(&document, path.parent(), blob).map_err(|e| e.to_string())?;
    Ok((document, buffers))
}

/// Checks that an accessor lies within its buffer and has the expected shape; the
/// library's readers panic on some that do not.
fn check_accessor(
    accessor: &gltf::Accessor<'_>,
    buffers: &[gltf::buffer::Data],
    dimensions: gltf::accessor::Dimensions,
    types: &[gltf::accessor::DataType],
) -> Result<(), String> {
    let bad = || format!("unsupported or broken accessor {}", accessor.index());
    if accessor.sparse().is_some()
        || accessor.dimensions() != dimensions
        || !types.contains(&accessor.data_type())
    {
        return Err(bad());
    }
    let view = accessor.view().ok_or_else(bad)?;
    let size = accessor.size();
    let stride = view.stride().unwrap_or(size);
    let end = accessor
        .count()
        .checked_sub(1)
        .and_then(|n| n.checked_mul(stride))
        .and_then(|n| n.checked_add(accessor.offset()))
        .and_then(|n| n.checked_add(size));
    let view_end = view.offset().checked_add(view.length());
    let buffer_length = buffers.get(view.buffer().index()).map(|data| data.0.len());
    match (end, view_end, buffer_length) {
        (Some(end), Some(view_end), Some(length))
            if stride >= size && end <= view.length() && view_end <= length =>
        {
            Ok(())
        }
        _ => Err(bad()),
    }
}

/// One corner of each triangle, in the car frame, with the index of its material.
type Triangles = Vec<(usize, [Vec3; 3])>;

/// The triangles of the node called `name` and the node's origin.
fn node_triangles(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    name: &str,
    colours: &mut [[f32; 3]; MATERIALS.len()],
) -> Result<(Triangles, Vec3), String> {
    let node = document
        .nodes()
        .find(|node| node.name() == Some(name))
        .ok_or_else(|| format!("no node `{name}`"))?;
    let local = |node: &gltf::Node<'_>| Mat4::from_cols_array_2d(&node.transform().matrix());
    let mut transform = local(&node);
    let mut child = node.index();
    // Bounded, so that a cycle of nodes cannot hang the loader.
    for _ in 0..document.nodes().len() {
        let Some(parent) = document
            .nodes()
            .find(|n| n.children().any(|c| c.index() == child))
        else {
            break;
        };
        transform = local(&parent) * transform;
        child = parent.index();
    }
    let mesh = node
        .mesh()
        .ok_or_else(|| format!("node `{name}` has no mesh"))?;
    let mut triangles = Vec::new();
    for primitive in mesh.primitives() {
        if primitive.mode() != gltf::mesh::Mode::Triangles {
            return Err(format!("node `{name}` is not a triangle list"));
        }
        let material = primitive.material();
        let slot = MATERIALS
            .iter()
            .position(|&m| material.name() == Some(m))
            .ok_or_else(|| format!("node `{name}` has an unknown material"))?;
        let [r, g, b, _] = material.pbr_metallic_roughness().base_color_factor();
        colours[slot] = [r, g, b];
        let positions = primitive
            .get(&gltf::Semantic::Positions)
            .ok_or_else(|| format!("node `{name}` has no positions"))?;
        let indices = primitive
            .indices()
            .ok_or_else(|| format!("node `{name}` has no indices"))?;
        use gltf::accessor::{DataType, Dimensions};
        check_accessor(&positions, buffers, Dimensions::Vec3, &[DataType::F32])?;
        let index_types = [DataType::U8, DataType::U16, DataType::U32];
        check_accessor(&indices, buffers, Dimensions::Scalar, &index_types)?;
        let reader = primitive.reader(|b| buffers.get(b.index()).map(|data| &data.0[..]));
        let positions: Vec<Vec3> = reader
            .read_positions()
            .ok_or_else(|| format!("node `{name}`: unreadable positions"))?
            .map(|p| transform.transform_point3(Vec3::from_array(p)))
            .collect();
        if !positions
            .iter()
            .all(|p| p.is_finite() && p.abs().max_element() <= LIMIT)
        {
            return Err(format!("node `{name}` has a position out of range"));
        }
        let indices: Vec<u32> = reader
            .read_indices()
            .ok_or_else(|| format!("node `{name}`: unreadable indices"))?
            .into_u32()
            .collect();
        if indices.is_empty() || !indices.len().is_multiple_of(3) {
            return Err(format!("node `{name}` has a wrong index count"));
        }
        for corners in indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|i| positions.get(i as usize).copied());
            let (Some(a), Some(b), Some(c)) = (a, b, c) else {
                return Err(format!("node `{name}` has an index out of range"));
            };
            triangles.push((slot, [a, b, c]));
        }
    }
    Ok((triangles, transform.w_axis.truncate()))
}

/// Points merged by position.
#[derive(Default)]
struct Weld {
    points: Vec<Vec3>,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Weld {
    fn index(&mut self, p: Vec3) -> u32 {
        let cell = (p / WELD_DISTANCE).floor().as_ivec3().to_array();
        for offset in 0..27 {
            let near = [
                cell[0] + offset % 3 - 1,
                cell[1] + offset / 3 % 3 - 1,
                cell[2] + offset / 9 - 1,
            ];
            let found = self.cells.get(&near).and_then(|list| {
                list.iter()
                    .find(|&&i| self.points[i as usize].distance(p) <= WELD_DISTANCE)
            });
            if let Some(&index) = found {
                return index;
            }
        }
        let index = self.points.len() as u32;
        self.points.push(p);
        self.cells.entry(cell).or_default().push(index);
        index
    }
}

fn build(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    bands: &Bands,
) -> Result<CarModel, String> {
    let mut colours = [[0.0; 3]; MATERIALS.len()];
    let mut weld = Weld::default();
    let mut surface = Surface {
        points: Vec::new(),
        looks: Default::default(),
        inner: Vec::new(),
        lining: Default::default(),
        followers: Vec::new(),
        hinges: [None; PART_COUNT],
        splits: Vec::new(),
    };
    let mut origins = [None; PART_COUNT];
    for (name, part, node_panel) in BODY_NODES {
        let (triangles, origin) = node_triangles(document, buffers, name, &mut colours)?;
        if let Some(&(_, kind)) = HINGE_NODES.iter().find(|&&(node, _)| node == name) {
            origins[kind as usize] = Some(origin);
        }
        let mut outer = 0;
        for (material, corners) in triangles {
            let triangle = corners.map(|p| weld.index(p));
            let [a, b, c] = triangle;
            if a == b || b == c || c == a {
                continue;
            }
            let panel = match node_panel {
                NodePanel::Fixed(panel) => panel,
                NodePanel::Bands => bands.body(corners),
            };
            // The body carries the dark faces that show where a part is missing.
            if material == DARK && name == "Body" {
                surface.inner.push(triangle);
                continue;
            }
            if let Some(colour) = material.checked_sub(CABIN) {
                let faces = surface
                    .lining
                    .get_mut(colour)
                    .ok_or_else(|| format!("node `{name}` has an unexpected material"))?;
                faces.triangles.push(triangle);
                faces.parts.push(part);
                faces.panels.push(panel);
                continue;
            }
            let Some(faces) = surface.looks.get_mut(material) else {
                return Err(format!("node `{name}` has an unexpected material"));
            };
            faces.triangles.push(triangle);
            faces.parts.push(part);
            faces.panels.push(panel);
            outer += 1;
        }
        if outer == 0 {
            return Err(format!("node `{name}` has no surface"));
        }
    }
    surface.points = weld.points;
    let skin = Skin::new(&surface);
    surface.followers = skin.followers(&surface);
    surface.hinges = std::array::from_fn(|i| {
        origins[i].and_then(|origin| skin.nearest_point_of(&surface, PartKind::ALL[i], origin))
    });

    let mut wheels = Vec::with_capacity(WHEEL_COUNT);
    for name in WHEEL_NODES {
        let (triangles, origin) = node_triangles(document, buffers, name, &mut colours)?;
        let mut wheel = WheelMesh {
            tyre: Vec::new(),
            hub: Vec::new(),
            disc: Vec::new(),
        };
        for (material, corners) in triangles {
            let corners = corners.map(|p| p - origin);
            match material {
                TYRE => wheel.tyre.push(corners),
                HUB => wheel.hub.push(corners),
                DISC => wheel.disc.push(corners),
                _ => return Err(format!("node `{name}` has an unexpected material")),
            }
        }
        wheels.push(wheel);
    }
    let mut interior: [Vec<[Vec3; 3]>; CABIN_COLOUR_COUNT] = Default::default();
    if document
        .nodes()
        .any(|node| node.name() == Some(INTERIOR_NODE))
    {
        let (triangles, _) = node_triangles(document, buffers, INTERIOR_NODE, &mut colours)?;
        for (material, corners) in triangles {
            let faces = material
                .checked_sub(CABIN)
                .and_then(|colour| interior.get_mut(colour))
                .ok_or_else(|| format!("node `{INTERIOR_NODE}` has an unexpected material"))?;
            faces.push(corners);
        }
    }
    let mut bay = EngineBay {
        soft: bay_mesh(document, buffers, BAY_NODE, &mut colours)?.0,
        block: bay_mesh(document, buffers, ENGINE_NODE, &mut colours)?.0,
        ..EngineBay::default()
    };
    if !bay.is_empty() {
        tie_bay(&mut bay, &surface, &skin);
    }
    let mut underside = Underside {
        soft: bay_mesh(document, buffers, UNDERBODY_NODE, &mut colours)?.0,
        gear: bay_mesh(document, buffers, GEAR_NODE, &mut colours)?.0,
        ..Underside::default()
    };
    underside.followers = skin.tie(&surface.points, &underside.soft.points);
    for (name, caliper) in CALIPER_NODES.into_iter().zip(&mut underside.calipers) {
        let (mut mesh, origin) = bay_mesh(document, buffers, name, &mut colours)?;
        mesh.points.iter_mut().for_each(|p| *p -= origin);
        *caliper = mesh;
    }
    Ok(CarModel {
        surface,
        interior,
        bay,
        underside,
        wheels: wheels.try_into().map_err(|_| "wrong number of wheels")?,
        colours: Colours {
            looks: std::array::from_fn(|i| colours[i]),
            tyre: colours[TYRE],
            hub: colours[HUB],
            disc: colours[DISC],
            cabin: std::array::from_fn(|i| colours[CABIN + i]),
            bay: std::array::from_fn(|i| colours[if i == 0 { PAINT } else { BAY + i - 1 }]),
        },
        creased: Default::default(),
    })
}

/// The welded triangles of a node in the colours of the engine bay, and the node's origin;
/// empty if the model has no such node.
fn bay_mesh(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    name: &str,
    colours: &mut [[f32; 3]; MATERIALS.len()],
) -> Result<(BayMesh, Vec3), String> {
    let mut mesh = BayMesh::default();
    if !document.nodes().any(|node| node.name() == Some(name)) {
        return Ok((mesh, Vec3::ZERO));
    }
    let (triangles, origin) = node_triangles(document, buffers, name, colours)?;
    let mut weld = Weld::default();
    for (material, corners) in triangles {
        let colour = match material {
            PAINT => Some(0),
            _ => material.checked_sub(BAY).map(|extra| extra + 1),
        };
        let faces = colour
            .and_then(|colour| mesh.faces.get_mut(colour))
            .ok_or_else(|| format!("node `{name}` has an unexpected material"))?;
        faces.push(corners.map(|p| weld.index(p)));
    }
    mesh.points = weld.points;
    Ok((mesh, origin))
}

/// Ties the bay to the skin of the body and marks the dark faces under the hood.
fn tie_bay(bay: &mut EngineBay, surface: &Surface, skin: &Skin) {
    let tie = |point: u32, p: Vec3| {
        skin.nearest(&surface.points, p)
            .map(|(anchors, weights)| Follower {
                point,
                anchors,
                weights,
            })
    };
    bay.followers = skin.tie(&surface.points, &bay.soft.points);
    // The corners of the box round the engine.
    let points = &bay.block.points;
    let low = points.iter().copied().reduce(Vec3::min);
    let high = points.iter().copied().reduce(Vec3::max);
    if let (Some(low), Some(high)) = (low, high) {
        bay.mounts = (0..8_u32)
            .filter_map(|i| {
                let pick = glam::BVec3::new(i & 1 != 0, i & 2 != 0, i & 4 != 0);
                tie(i, Vec3::select(pick, high, low))
            })
            .collect();
    }
    let owners: HashMap<[u32; 3], Option<PartKind>> = surface.triangles().collect();
    bay.under_hood = parallel_map(&surface.inner, |triangle| {
        let corners = triangle.map(|i| surface.points[i as usize]);
        let centre = corners.into_iter().sum::<Vec3>() / 3.0;
        skin.nearest(&surface.points, centre)
            .is_some_and(|(under, _)| owners.get(&under) == Some(&Some(PartKind::Hood)))
    });
}

/// `f` of each of `items`, in the order of the items, on all cores. For work done at load
/// time only: starting the threads costs more than a small loop.
fn parallel_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    map_on(threads, items, f)
}

/// `parallel_map` on at most `threads` (at least 1) threads. A panic in `f` is passed on.
fn map_on<T: Sync, R: Send>(threads: usize, items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    // Several chunks a thread: a point far from the skin takes much longer than one on it.
    let size = items.len().div_ceil(threads * 8).max(1);
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(chunk) = items.chunks(size).nth(at) else {
                return done;
            };
            done.push((at, chunk.iter().map(&f).collect::<Vec<R>>()));
        }
    };
    let mut done = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(items.len().div_ceil(size)))
            .map(|_| scope.spawn(work))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect::<Vec<_>>()
    });
    done.sort_unstable_by_key(|&(at, _)| at);
    done.into_iter().flat_map(|(_, results)| results).collect()
}

/// The body itself: the triangles of the largest connected piece of the surface.
pub(crate) struct Skin {
    triangles: Vec<[u32; 3]>,
    /// The triangles whose bounds reach into each cell.
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl Skin {
    pub(crate) fn new(surface: &Surface) -> Self {
        fn root(parents: &mut [u32], mut i: u32) -> u32 {
            while parents[i as usize] != i {
                parents[i as usize] = parents[parents[i as usize] as usize];
                i = parents[i as usize];
            }
            i
        }
        let mut parents: Vec<u32> = (0..surface.points.len() as u32).collect();
        for ([a, b, c], _) in surface.triangles() {
            for other in [b, c] {
                let (x, y) = (root(&mut parents, a), root(&mut parents, other));
                parents[x as usize] = y;
            }
        }
        let mut sizes = vec![0_u32; surface.points.len()];
        for ([a, ..], _) in surface.triangles() {
            sizes[root(&mut parents, a) as usize] += 1;
        }
        let largest = (0..sizes.len()).max_by_key(|&i| sizes[i]);
        let triangles: Vec<[u32; 3]> = surface
            .triangles()
            .map(|(triangle, _)| triangle)
            .filter(|&[a, ..]| Some(root(&mut parents, a) as usize) == largest)
            .collect();
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (index, triangle) in triangles.iter().enumerate() {
            let [a, b, c] = triangle.map(|i| surface.points[i as usize]);
            let [low, high] = [a.min(b).min(c), a.max(b).max(c)].map(cell_of);
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        cells.entry([x, y, z]).or_default().push(index as u32);
                    }
                }
            }
        }
        Self { triangles, cells }
    }

    /// The point of the skin nearest to `p`: the corners of its triangle and its weights.
    pub(crate) fn nearest(&self, points: &[Vec3], p: Vec3) -> Option<([u32; 3], [f32; 3])> {
        let centre = cell_of(p);
        let mut best = None;
        let mut best_distance = f32::MAX;
        // Cells further than `ring` hold nothing nearer than `ring * SEARCH_CELL`.
        // Positions are limited to `LIMIT`, which bounds the rings.
        for ring in 0..=(2.0 * LIMIT / SEARCH_CELL) as i32 {
            for x in -ring..=ring {
                for y in -ring..=ring {
                    let shell = x.abs() == ring || y.abs() == ring;
                    let step = if shell { 1 } else { (2 * ring).max(1) };
                    for z in (-ring..=ring).step_by(step as usize) {
                        let cell = [centre[0] + x, centre[1] + y, centre[2] + z];
                        for &index in self.cells.get(&cell).into_iter().flatten() {
                            let triangle = self.triangles[index as usize];
                            let corners = triangle.map(|i| points[i as usize]);
                            let weights = closest_weights(p, corners);
                            let on: Vec3 = (0..3).map(|i| corners[i] * weights[i]).sum();
                            let distance = on.distance_squared(p);
                            if distance < best_distance {
                                best_distance = distance;
                                best = Some((triangle, weights));
                            }
                        }
                    }
                }
            }
            if best_distance <= (ring as f32 * SEARCH_CELL).powi(2) {
                break;
            }
        }
        best
    }

    /// Ties each of `loose` to the skin next to it; `point` indexes `loose`.
    fn tie(&self, points: &[Vec3], loose: &[Vec3]) -> Vec<Follower> {
        (0..)
            .zip(parallel_map(loose, |&p| self.nearest(points, p)))
            .filter_map(|(point, found)| {
                found.map(|(anchors, weights)| Follower {
                    point,
                    anchors,
                    weights,
                })
            })
            .collect()
    }

    /// Ties every point that is not part of the skin to the skin next to it.
    fn followers(&self, surface: &Surface) -> Vec<Follower> {
        let mut done = vec![false; surface.points.len()];
        for &index in self.triangles.iter().flatten() {
            done[index as usize] = true;
        }
        let others = surface.triangles().map(|(triangle, _)| triangle);
        let lining = surface.lining.iter().flat_map(|faces| &faces.triangles);
        let dark = surface.inner.iter().chain(lining).copied();
        let loose: Vec<u32> = others
            .chain(dark)
            .flatten()
            .filter(|&index| !std::mem::replace(&mut done[index as usize], true))
            .collect();
        let at: Vec<Vec3> = loose.iter().map(|&i| surface.points[i as usize]).collect();
        let mut followers = self.tie(&surface.points, &at);
        for follower in &mut followers {
            follower.point = loose[follower.point as usize];
        }
        followers
    }

    /// The skin point of `part` nearest to `p`.
    fn nearest_point_of(&self, surface: &Surface, part: PartKind, p: Vec3) -> Option<u32> {
        let mut in_skin = vec![false; surface.points.len()];
        for &index in self.triangles.iter().flatten() {
            in_skin[index as usize] = true;
        }
        let distance = |i: u32| surface.points[i as usize].distance_squared(p);
        surface
            .triangles()
            .filter(|&(_, owner)| owner == Some(part))
            .flat_map(|(triangle, _)| triangle)
            .filter(|&i| in_skin[i as usize])
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
    }
}

fn cell_of(p: Vec3) -> [i32; 3] {
    (p / SEARCH_CELL).floor().as_ivec3().to_array()
}

/// The weights of the corners for the point of the triangle nearest to `p` (Ericson,
/// Real-Time Collision Detection, 5.1.5).
fn closest_weights(p: Vec3, [a, b, c]: [Vec3; 3]) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let sum = va + vb + vc;
    // A triangle without area has no inside.
    if sum <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let (v, w) = (vb / sum, vc / sum);
    [1.0 - v - w, v, w]
}

/// The shipped model of the sedan, for tests.
#[cfg(test)]
pub(crate) fn shipped() -> std::path::PathBuf {
    shipped_for(CarType::SEDAN)
}

/// The shipped model of `car_type`, for tests.
#[cfg(test)]
pub(crate) fn shipped_for(car_type: CarType) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .join(car_type.model_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car::CAR_REST_HEIGHT;
    use crate::car_body::GLASS;
    use crate::car_body::HEADLIGHT;
    use crate::vehicle::{FRONT_AXLE_X, REAR_AXLE_X, WHEEL_RADIUS, WHEEL_WIDTH, WHEEL_Z};
    use std::collections::HashSet;

    #[test]
    fn loads_with_all_nodes() {
        let model = load(&shipped(), CarType::SEDAN).expect("shipped model loads");
        let surface = &model.surface;
        for kind in PartKind::ALL {
            assert!(
                surface.triangles().any(|(_, part)| part == Some(kind)),
                "{kind:?}"
            );
        }
        for (look, faces) in surface.looks.iter().enumerate() {
            assert!(!faces.triangles.is_empty(), "look {look}");
        }
        assert!(!surface.looks[GLASS].triangles.is_empty() && !surface.inner.is_empty());
        // The car frame: the parts lie where their names say.
        let centre = |kind| {
            let (mut sum, mut count) = (Vec3::ZERO, 0.0);
            for (triangle, part) in surface.triangles() {
                if part == Some(kind) {
                    for i in triangle {
                        sum += surface.points[i as usize];
                        count += 1.0;
                    }
                }
            }
            sum / count
        };
        assert!(centre(PartKind::FrontBumper).x > 2.0);
        assert!(centre(PartKind::RearBumper).x < -2.0);
        assert!(centre(PartKind::Hood).y > 0.0 && centre(PartKind::Hood).x > 0.75);
        assert!(centre(PartKind::LeftDoor).z < -0.7);
        assert!(centre(PartKind::RightDoor).z > 0.7);
        for (rear, front, side) in [
            (PartKind::LeftRearDoor, PartKind::LeftDoor, -1.0),
            (PartKind::RightRearDoor, PartKind::RightDoor, 1.0),
        ] {
            assert!(centre(rear).z * side > 0.7 && centre(rear).x < centre(front).x);
        }
        assert!(centre(PartKind::Trunk).x < -1.6);
        // The hinges are at the rear edge of the hood and at the front edge of the doors
        // and the boot lid.
        for (kind, x) in [
            (PartKind::Hood, 1.225),
            (PartKind::LeftDoor, 0.93),
            (PartKind::RightDoor, 0.93),
            (PartKind::LeftRearDoor, -0.19),
            (PartKind::RightRearDoor, -0.19),
            (PartKind::Trunk, -1.72),
        ] {
            let hinge = surface.hinges[kind as usize].expect("a hinge point");
            let at = surface.points[hinge as usize];
            assert!((at.x - x).abs() < 0.08, "{kind:?}: {at}");
        }
        // Nothing of the file is left out.
        let (document, _) = read(&shipped()).expect("reads");
        let in_file: usize = document
            .meshes()
            .flat_map(|mesh| mesh.primitives())
            .map(|p| p.indices().expect("indices").count() / 3)
            .sum();
        let in_wheels: usize = model
            .wheels
            .iter()
            .map(|w| w.tyre.len() + w.hub.len() + w.disc.len())
            .sum();
        let under = &model.underside;
        let underside: usize = [&under.soft, &under.gear]
            .into_iter()
            .chain(&under.calipers)
            .flat_map(|mesh| &mesh.faces)
            .map(Vec::len)
            .sum();
        let lining: usize = surface.lining.iter().map(|f| f.triangles.len()).sum();
        let cabin: usize = model.interior.iter().map(Vec::len).sum();
        let bay: usize = [&model.bay.soft, &model.bay.block]
            .iter()
            .flat_map(|mesh| &mesh.faces)
            .map(Vec::len)
            .sum();
        assert_eq!(
            surface.triangles().count()
                + surface.inner.len()
                + lining
                + cabin
                + bay
                + underside
                + in_wheels,
            in_file
        );
        assert!(model.interior.iter().skip(1).all(|faces| !faces.is_empty()));
        for (i, wheel) in model.wheels.iter().enumerate() {
            assert!(!wheel.tyre.is_empty() && !wheel.hub.is_empty(), "wheel {i}");
            assert!(!wheel.disc.is_empty(), "wheel {i} has no brake disc");
            let mut volume = 0.0;
            for &[a, b, c] in wheel.tyre.iter().chain(&wheel.hub).chain(&wheel.disc) {
                for p in [a, b, c] {
                    assert!(p.x.hypot(p.y) <= WHEEL_RADIUS + 0.001, "{p}");
                    assert!(p.z.abs() <= WHEEL_WIDTH * 0.5 + 0.001, "{p}");
                }
                volume += a.dot(b.cross(c)) / 6.0;
                // The tread faces away from the axle. (The sides of the spokes do not
                // all face away from the wheel's centre.)
                if [a, b, c]
                    .iter()
                    .all(|p| p.x.hypot(p.y) > WHEEL_RADIUS - 0.009)
                {
                    let normal = (b - a).cross(c - a);
                    assert!(normal.truncate().dot((a + b + c).truncate()) >= 0.0);
                }
            }
            assert!(volume > 0.0, "wheel {i}: {volume}");
        }
    }

    #[test]
    fn the_wheels_stand_where_the_vehicle_has_them() {
        let (document, buffers) = read(&shipped()).expect("reads");
        let mut colours = [[0.0; 3]; MATERIALS.len()];
        let expected = [
            (FRONT_AXLE_X, -WHEEL_Z),
            (FRONT_AXLE_X, WHEEL_Z),
            (REAR_AXLE_X, -WHEEL_Z),
            (REAR_AXLE_X, WHEEL_Z),
        ];
        for (name, (x, z)) in WHEEL_NODES.into_iter().zip(expected) {
            let (triangles, origin) =
                node_triangles(&document, &buffers, name, &mut colours).expect(name);
            // At rest the wheel stands on the ground.
            let at = Vec3::new(x, WHEEL_RADIUS - CAR_REST_HEIGHT, z);
            assert!(origin.distance(at) < 1e-4, "{name}: {origin}");
            let radius = triangles
                .iter()
                .flat_map(|(_, corners)| corners)
                .map(|&p| (p - origin).truncate().length())
                .fold(0.0, f32::max);
            assert!((radius - WHEEL_RADIUS).abs() < 1e-3, "{name}: {radius}");
        }
    }

    #[test]
    fn welded_body_surface_is_closed() {
        let surface = load(&shipped(), CarType::SEDAN).expect("loads").surface;
        for (i, p) in surface.points.iter().enumerate() {
            let twin = surface.points[i + 1..]
                .iter()
                .find(|q| q.distance(*p) <= WELD_DISTANCE);
            assert_eq!(twin, None, "unwelded {p}");
        }
        let mut edges = HashSet::new();
        let mut volume = 0.0;
        for (triangle, _) in surface.triangles() {
            let [a, b, c] = triangle.map(|i| surface.points[i as usize]);
            volume += a.dot(b.cross(c)) / 6.0;
            for i in 0..3 {
                assert!(edges.insert((triangle[i], triangle[(i + 1) % 3])));
            }
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
        assert!((4.0..9.0).contains(&volume), "volume {volume}");
    }

    #[test]
    fn everything_but_the_skin_follows_it() {
        let surface = load(&shipped(), CarType::SEDAN).expect("loads").surface;
        let skin = Skin::new(&surface);
        // The skin is closed by itself and is most of the outer surface.
        let edges: HashSet<(u32, u32)> = skin
            .triangles
            .iter()
            .flat_map(|t| (0..3).map(move |i| (t[i], t[(i + 1) % 3])))
            .collect();
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
        assert!(skin.triangles.len() > 8_000, "{}", skin.triangles.len());

        let in_skin: HashSet<u32> = skin.triangles.iter().copied().flatten().collect();
        let followers: HashMap<u32, Follower> =
            surface.followers.iter().map(|f| (f.point, *f)).collect();
        let lining: HashSet<u32> = surface
            .lining
            .iter()
            .flat_map(|faces| &faces.triangles)
            .copied()
            .flatten()
            .collect();
        let outer = surface.triangles().flat_map(|(t, _)| t);
        let dark = surface.inner.iter().copied().flatten();
        for index in outer.chain(dark).chain(lining.iter().copied()) {
            assert!(in_skin.contains(&index) != followers.contains_key(&index));
        }
        let inner: HashSet<u32> = surface.inner.iter().copied().flatten().collect();
        for follower in &surface.followers {
            // Found on several threads, equal to the search on this one.
            assert_eq!(
                skin.nearest(&surface.points, surface.points[follower.point as usize]),
                Some((follower.anchors, follower.weights))
            );
            assert!(follower.anchors.iter().all(|a| in_skin.contains(a)));
            assert!((follower.weights.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            let on: Vec3 = (0..3)
                .map(|i| surface.points[follower.anchors[i] as usize] * follower.weights[i])
                .sum();
            let gap = surface.points[follower.point as usize].distance(on);
            // The sunk faces lie 0.05 m under the body, the jambs and door cards up to
            // 0.13 m; only a mirror stands far out.
            let limit = if inner.contains(&follower.point) {
                0.0705
            } else if lining.contains(&follower.point) {
                0.16
            } else {
                0.23
            };
            assert!(gap < limit, "gap {gap}");
        }
    }

    #[test]
    fn the_parallel_map_keeps_the_order_of_its_items() {
        let items: Vec<u32> = (0..1000).collect();
        let doubled: Vec<u32> = items.iter().map(|i| i * 2).collect();
        for threads in [1, 3, 8] {
            assert_eq!(map_on(threads, &items, |i| i * 2), doubled);
            assert_eq!(map_on(threads, &items[..2], |i| i * 2), doubled[..2]);
            assert!(map_on(threads, &items[..0], |i| i * 2).is_empty());
        }
    }

    #[test]
    #[should_panic(expected = "in a worker")]
    fn the_parallel_map_passes_a_panic_on() {
        map_on(4, &[0, 1, 2, 3], |&i| assert!(i != 2, "in a worker"));
    }

    #[test]
    fn a_missing_door_leaves_nothing_of_it_behind() {
        const DOORS: [PartKind; 4] = [
            PartKind::LeftDoor,
            PartKind::RightDoor,
            PartKind::LeftRearDoor,
            PartKind::RightRearDoor,
        ];
        let surface = load(&shipped(), CarType::SEDAN).expect("loads").surface;
        let skin = Skin::new(&surface);
        // No dark copy of a door stays in the body: none lies under a door's skin.
        let owner: HashMap<[u32; 3], Option<PartKind>> = surface.triangles().collect();
        for triangle in &surface.inner {
            let centre = triangle
                .map(|i| surface.points[i as usize])
                .into_iter()
                .sum::<Vec3>()
                / 3.0;
            let (under, _) = skin.nearest(&surface.points, centre).expect("a skin");
            if !owner[&under].is_some_and(|kind| DOORS.contains(&kind)) {
                continue;
            }
            // Only the backing of a neighbouring part may reach a door, right at the gap.
            let beside_other = surface
                .triangles()
                .filter(|&(_, part)| !part.is_some_and(|kind| DOORS.contains(&kind)))
                .any(|(other, _)| {
                    let corners = other.map(|i| surface.points[i as usize]);
                    let weights = closest_weights(centre, corners);
                    let on: Vec3 = (0..3).map(|i| corners[i] * weights[i]).sum();
                    on.distance(centre) < 0.06
                });
            assert!(beside_other, "{centre}");
        }
        // Each door has a card, and the body has the frames of the openings.
        for part in DOORS.map(Some).into_iter().chain([None]) {
            assert!(surface.lining.iter().any(|f| f.parts.contains(&part)));
        }
    }

    #[test]
    fn the_engine_bay_lies_inside_the_body_and_under_the_hood() {
        let model = load(&shipped(), CarType::SEDAN).expect("loads");
        let (surface, bay) = (&model.surface, &model.bay);
        assert!(!bay.soft.points.is_empty() && !bay.block.points.is_empty());
        assert_eq!(bay.followers.len(), bay.soft.points.len());
        assert_eq!(bay.mounts.len(), 8);
        let skin = Skin::new(surface);
        for &p in bay.soft.points.iter().chain(&bay.block.points) {
            // Inside: a ray upwards leaves the closed skin an odd number of times.
            let above = skin
                .triangles
                .iter()
                .filter(|t| {
                    let [a, b, c] = t.map(|i| surface.points[i as usize]);
                    // Off the symmetry plane, where rays would run along edges.
                    crosses_above(p + Vec3::new(1.3e-4, 0.0, 1.7e-4), a, b, c)
                })
                .count();
            assert!(above % 2 == 1, "{p} is outside");
            let (triangle, weights) = skin.nearest(&surface.points, p).expect("a skin");
            let on: Vec3 = (0..3)
                .map(|i| surface.points[triangle[i] as usize] * weights[i])
                .sum();
            assert!(on.distance(p) > 0.02, "{p} is {} under", on.distance(p));
        }
        // The dark copy of the hood is left out, and little else.
        let hidden = bay.under_hood.iter().filter(|&&h| h).count();
        let hood = surface
            .looks
            .iter()
            .enumerate()
            .filter(|&(look, _)| look != HEADLIGHT)
            .flat_map(|(_, faces)| &faces.parts)
            .filter(|&&p| p == Some(PartKind::Hood))
            .count();
        assert!(hidden > hood / 3 && hidden < hood, "{hidden} of {hood}");
    }

    /// Whether the triangle lies above `p`.
    fn crosses_above(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
        let area = |u: Vec3, v: Vec3| (v.x - u.x) * (p.z - u.z) - (v.z - u.z) * (p.x - u.x);
        let (ab, bc, ca) = (area(a, b), area(b, c), area(c, a));
        let inside = (ab > 0.0 && bc > 0.0 && ca > 0.0) || (ab < 0.0 && bc < 0.0 && ca < 0.0);
        inside && (a.y * bc + b.y * ca + c.y * ab) / (ab + bc + ca) > p.y
    }

    #[test]
    fn a_model_without_an_engine_bay_loads() {
        let mut bytes = std::fs::read(shipped()).expect("read");
        for name in [&b"\"EngineBay\""[..], b"\"Engine\""] {
            while let Some(at) = bytes.windows(name.len()).position(|w| w == name) {
                bytes[at + 1] = b'X';
            }
        }
        let path = std::env::temp_dir().join(format!("arngine-nobay-{}.glb", std::process::id()));
        std::fs::write(&path, bytes).expect("write");
        let model = load(&path, CarType::SEDAN);
        let _ = std::fs::remove_file(&path);
        let model = model.expect("loads without a bay");
        assert!(model.bay.is_empty() && model.bay.under_hood.is_empty());
    }

    #[test]
    fn the_underside_is_under_the_floor_or_in_the_wheel_wells() {
        let model = load(&shipped(), CarType::SEDAN).expect("loads");
        let under = &model.underside;
        assert!(!under.soft.points.is_empty() && !under.gear.points.is_empty());
        assert_eq!(under.followers.len(), under.soft.points.len());
        // Nothing hangs lower than 12 cm over the ground the car rests on.
        let lowest = under.soft.points.iter().chain(&under.gear.points);
        assert!(lowest.clone().all(|p| p.y + CAR_REST_HEIGHT > 0.115));
        for (i, caliper) in under.calipers.iter().enumerate() {
            assert!(!caliper.points.is_empty(), "caliper {i}");
            // Inside the wheel, around its centre.
            assert!(
                caliper.points.iter().all(|p| p.length() < WHEEL_RADIUS),
                "caliper {i}"
            );
        }
    }

    #[test]
    fn a_model_without_an_underside_loads() {
        let mut bytes = std::fs::read(shipped()).expect("read");
        for name in [UNDERBODY_NODE, GEAR_NODE].into_iter().chain(CALIPER_NODES) {
            let name = format!("\"{name}\"").into_bytes();
            while let Some(at) = bytes.windows(name.len()).position(|w| w == name) {
                bytes[at + 1] = b'X';
            }
        }
        let path = std::env::temp_dir().join(format!("arngine-nounder-{}.glb", std::process::id()));
        std::fs::write(&path, bytes).expect("write");
        let model = load(&path, CarType::SEDAN);
        let _ = std::fs::remove_file(&path);
        let under = model.expect("loads without an underside").underside;
        assert!(under.soft.points.is_empty() && under.gear.points.is_empty());
        assert!(under.followers.is_empty());
        assert!(under.calipers.iter().all(|c| c.points.is_empty()));
    }

    #[test]
    fn a_model_without_an_interior_loads() {
        let mut bytes = std::fs::read(shipped()).expect("read");
        let name = b"\"Interior\"";
        while let Some(at) = bytes.windows(name.len()).position(|w| w == name) {
            bytes[at + 1] = b'X';
        }
        let path = std::env::temp_dir().join(format!("arngine-bare-{}.glb", std::process::id()));
        std::fs::write(&path, bytes).expect("write");
        let model = load(&path, CarType::SEDAN);
        let _ = std::fs::remove_file(&path);
        let model = model.expect("loads without a cabin");
        assert!(model.interior.iter().all(Vec::is_empty));
    }

    /// The crossover model (`assets/models/make_crossover.py`): not used by the game yet,
    /// but it must load through the same code and keep the sedan's wheels.
    #[test]
    fn the_crossover_loads_with_a_closed_body_and_the_sedan_wheels() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/crossover.glb");
        let model = load(&path, CarType::CROSSOVER).expect("crossover loads");
        let (document, buffers) = read(&path).expect("reads");
        // Every node the loader knows, including the optional ones.
        let optional = [
            INTERIOR_NODE,
            BAY_NODE,
            ENGINE_NODE,
            UNDERBODY_NODE,
            GEAR_NODE,
        ];
        let names = BODY_NODES.iter().map(|&(name, _, _)| name);
        for name in names
            .chain(WHEEL_NODES)
            .chain(CALIPER_NODES)
            .chain(optional)
        {
            assert!(document.nodes().any(|n| n.name() == Some(name)), "{name}");
        }
        let surface = &model.surface;
        for kind in PartKind::ALL {
            assert!(
                surface.triangles().any(|(_, part)| part == Some(kind)),
                "{kind:?}"
            );
        }
        for (_, kind) in HINGE_NODES {
            assert!(surface.hinges[kind as usize].is_some(), "{kind:?}");
        }
        assert!(
            surface
                .looks
                .iter()
                .all(|faces| !faces.triangles.is_empty())
        );
        assert!(model.interior.iter().skip(1).all(|faces| !faces.is_empty()));
        assert!(!model.bay.is_empty() && !model.underside.gear.points.is_empty());
        // The welded surface is closed and the largest piece of it, the body, is too.
        let mut edges = HashSet::new();
        let mut volume = 0.0;
        for (triangle, _) in surface.triangles() {
            let [a, b, c] = triangle.map(|i| surface.points[i as usize]);
            volume += a.dot(b.cross(c)) / 6.0;
            for i in 0..3 {
                assert!(edges.insert((triangle[i], triangle[(i + 1) % 3])));
            }
        }
        assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))));
        assert!((5.0..11.0).contains(&volume), "volume {volume}");
        let skin = Skin::new(surface);
        let skin_edges: HashSet<(u32, u32)> = skin
            .triangles
            .iter()
            .flat_map(|t| (0..3).map(move |i| (t[i], t[(i + 1) % 3])))
            .collect();
        assert!(
            skin_edges
                .iter()
                .all(|&(a, b)| skin_edges.contains(&(b, a)))
        );
        assert!(skin.triangles.len() > 30_000, "{}", skin.triangles.len());
        // Size: 4.4 to 4.6 m long, 1.65 to 1.75 m tall standing on its wheels.
        let low = surface
            .points
            .iter()
            .copied()
            .reduce(Vec3::min)
            .expect("points");
        let high = surface
            .points
            .iter()
            .copied()
            .reduce(Vec3::max)
            .expect("points");
        let length = high.x - low.x;
        assert!((4.4..=4.6).contains(&length), "length {length}");
        let height = high.y + CAR_REST_HEIGHT;
        assert!((1.65..=1.75).contains(&height), "height {height}");
        // The tailgate hangs from its top edge.
        let hinge = surface.hinges[PartKind::Trunk as usize].expect("a tailgate hinge");
        let at = surface.points[hinge as usize];
        assert!(
            at.x < -1.9 && at.y + CAR_REST_HEIGHT > 1.55,
            "tailgate hinge {at}"
        );
        // Triangles in the whole file.
        let triangles: usize = document
            .meshes()
            .flat_map(|mesh| mesh.primitives())
            .map(|p| p.indices().expect("indices").count() / 3)
            .sum();
        assert!(
            (100_000..=125_000).contains(&triangles),
            "{triangles} triangles"
        );
        // The wheels of the vehicle constants, standing on the ground at rest.
        let expected = [
            (FRONT_AXLE_X, -WHEEL_Z),
            (FRONT_AXLE_X, WHEEL_Z),
            (REAR_AXLE_X, -WHEEL_Z),
            (REAR_AXLE_X, WHEEL_Z),
        ];
        let mut colours = [[0.0; 3]; MATERIALS.len()];
        for (name, (x, z)) in WHEEL_NODES.into_iter().zip(expected) {
            let (triangles, origin) =
                node_triangles(&document, &buffers, name, &mut colours).expect(name);
            let at = Vec3::new(x, WHEEL_RADIUS - CAR_REST_HEIGHT, z);
            assert!(origin.distance(at) < 1e-4, "{name}: {origin}");
            for &p in triangles.iter().flat_map(|(_, corners)| corners) {
                let local = p - origin;
                assert!(
                    local.truncate().length() <= WHEEL_RADIUS + 1e-3,
                    "{name}: {p}"
                );
                assert!(local.z.abs() <= WHEEL_WIDTH * 0.5 + 1e-3, "{name}: {p}");
            }
        }
    }

    /// The distance from `p` to the triangle `a`, `b`, `c`.
    fn distance_to_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
        let (ab, ac, ap) = (b - a, c - a, p - a);
        let normal = ab.cross(ac);
        let length_squared = normal.length_squared();
        if length_squared > 0.0 {
            // Inside the prism over the triangle: the distance to its plane.
            let (u, v) = (
                ap.cross(ac).dot(normal) / length_squared,
                ab.cross(ap).dot(normal) / length_squared,
            );
            if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                return (ap.dot(normal) / length_squared.sqrt()).abs();
            }
        }
        let segment = |s: Vec3, e: Vec3| {
            let along = e - s;
            let t = ((p - s).dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
            p.distance(s + along * t)
        };
        segment(a, b).min(segment(b, c)).min(segment(c, a))
    }

    /// How far a hull point lies outside the model's closed surface (0 if inside).
    fn outside_by(surface: &Surface, p: Vec3) -> f32 {
        let mut above = 0;
        let mut nearest = f32::MAX;
        // The ray is moved off the grid lines of the model, where it would miss both
        // triangles that share an edge.
        let ray = p + Vec3::new(0.000_71, 0.0, 0.001_13);
        for (triangle, _) in surface.triangles() {
            let [a, b, c] = triangle.map(|i| surface.points[i as usize]);
            above += usize::from(crosses_above(ray, a, b, c));
            nearest = nearest.min(distance_to_triangle(p, a, b, c));
        }
        if above % 2 == 1 { 0.0 } else { nearest }
    }

    /// The collision hulls of each type are cut from its profile by hand; they may lie
    /// inside the drawn body (up to 10 cm) but must not stick out of it by much, or the
    /// car would stand or slide on air. Where they do, at the rounded corners of the two
    /// ends, the sedan's reach 11 cm and the crossover's 7.5 cm.
    #[test]
    fn the_hulls_do_not_stick_out_of_the_model() {
        for (car_type, limit) in [(CarType::SEDAN, 0.11), (CarType::CROSSOVER, 0.08)] {
            let surface = load(&shipped_for(car_type), car_type)
                .expect("loads")
                .surface;
            let mut worst = (0.0_f32, Vec3::ZERO);
            for part in crate::car_body::collision_parts(car_type.profile()) {
                for p in part.points {
                    // The hulls cover the wheel arches on purpose.
                    let at_a_wheel = [FRONT_AXLE_X, REAR_AXLE_X]
                        .iter()
                        .any(|axle| (p.x - axle).abs() < 0.45);
                    if at_a_wheel && p.y < 0.0 && p.z.abs() > 0.6 {
                        continue;
                    }
                    let out = outside_by(&surface, p);
                    if out > worst.0 {
                        worst = (out, p);
                    }
                }
            }
            assert!(worst.0 <= limit, "{}: {worst:?}", car_type.name());
            // Nor may they fall far short of the roof, or a roll onto it would sink in.
            let hull_top = crate::car_body::collision_parts(car_type.profile())
                .iter()
                .flat_map(|part| &part.points)
                .map(|p| p.y)
                .fold(f32::MIN, f32::max);
            let roof = surface.points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
            assert!(
                hull_top > roof - 0.05,
                "{}: {hull_top} {roof}",
                car_type.name()
            );
        }
    }

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    /// A sim of `car_type` made the way `main` makes it.
    fn started(car_type: CarType) -> (CarSim, CarFiles) {
        let path = assets().join(car_type.model_file());
        let (mut sim, error) = sim_with_model_or_fallback(car_type, Some(&path));
        assert_eq!(error, None);
        let files = CarFiles::start(Some(assets()), &mut sim);
        let status = files.status(car_type);
        assert!(!status.error, "{}", status.text);
        (sim, files)
    }

    #[test]
    fn the_library_builds_the_car_anew_for_the_type_the_layout_asks_for() {
        let (mut sim, files) = started(CarType::SEDAN);
        let mut library = CarLibrary::new(Some(assets()), &sim);
        assert_eq!(sim.wanted_type(), None);
        assert_eq!(library.sync(&mut sim, &files), None);
        let sedan_points = sim.body().points.len();
        for tick in 0..50 {
            sim.step(crate::car::scripted_input(tick));
        }
        sim.set_car_type(crate::car::DEFAULT_CAR, CarType::CROSSOVER);
        assert_eq!(sim.wanted_type(), Some(CarType::CROSSOVER));
        assert_eq!(sim.car_type(), CarType::SEDAN);
        assert_eq!(library.sync(&mut sim, &files), Some(CarType::CROSSOVER));
        assert_eq!(sim.car_type(), CarType::CROSSOVER);
        assert_eq!(sim.wanted_type(), None);
        assert_eq!(library.sync(&mut sim, &files), None);
        assert_ne!(sim.body().points.len(), sedan_points);
        assert_eq!(sim.params().mass.mass_kg, 1600.0);
        // It is the same car as one started as a crossover, and the other way round.
        let (mut direct, _) = started(CarType::CROSSOVER);
        assert_eq!(sim.state_hash(), direct.state_hash());
        for tick in 0..200 {
            sim.step(crate::car::scripted_input(tick));
            direct.step(crate::car::scripted_input(tick));
        }
        assert_eq!(sim.state_hash(), direct.state_hash());
        sim.set_car_type(crate::car::DEFAULT_CAR, CarType::SEDAN);
        assert_eq!(library.sync(&mut sim, &files), Some(CarType::SEDAN));
        let (fresh, _) = started(CarType::SEDAN);
        assert_eq!(sim.state_hash(), fresh.state_hash());
        assert_eq!(sim.body().points.len(), sedan_points);
    }

    #[test]
    fn a_type_without_a_model_falls_back_to_the_generated_body() {
        let (mut sim, _) = started(CarType::SEDAN);
        let lost = Some(PathBuf::from("no/such/assets"));
        let files = CarFiles::start(lost.clone(), &mut sim);
        let mut library = CarLibrary::new(lost, &sim);
        sim.set_car_type(crate::car::DEFAULT_CAR, CarType::CROSSOVER);
        assert_eq!(library.sync(&mut sim, &files), Some(CarType::CROSSOVER));
        assert!(sim.model_handle().is_none());
        assert_eq!(sim.car_type(), CarType::CROSSOVER);
        assert!(files.status(CarType::CROSSOVER).error);
        assert_eq!(*sim.params(), crate::car_params::CarParams::default());
    }

    #[test]
    fn values_survive_a_switch_of_the_driven_car_and_of_the_type() {
        let dir = std::env::temp_dir().join(format!("arngine-car-survive-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cars")).expect("temp dir");
        for car_type in CarType::all() {
            let name = car_type.data_file();
            std::fs::copy(assets().join(name), dir.join(name)).expect("copy");
        }
        let (mut sim, _) = started(CarType::SEDAN);
        let mut files = CarFiles::start(Some(dir.clone()), &mut sim);
        let mut library = CarLibrary::new(Some(assets()), &sim);
        library.provide(&mut sim, CarType::all(), &files);
        let mut pose = sim.layout().cars[0].pose;
        pose.position.z += 4.0;
        assert_eq!(sim.add_car(CarType::CROSSOVER, pose), Ok(1));
        let path = dir.join(CarType::CROSSOVER.data_file());
        let text = std::fs::read_to_string(&path).expect("read");
        let edited = text.replacen("\"mass_kg\": 1600.0", "\"mass_kg\": 1750.0", 1);
        std::fs::write(&path, edited).expect("write");
        files.reload(CarType::CROSSOVER, &mut sim);
        // Without the files, nothing can be read again.
        let _ = std::fs::remove_dir_all(&dir);
        for driven in [1, 0] {
            assert!(sim.set_driven(driven));
            assert_eq!(library.sync(&mut sim, &files), None);
        }
        assert!(sim.set_driven(1));
        assert_eq!(sim.params().mass.mass_kg, 1750.0);
        let id = sim.layout().cars[1].id;
        for (car_type, mass) in [(CarType::SEDAN, 1500.0), (CarType::CROSSOVER, 1750.0)] {
            sim.set_car_type(id, car_type);
            assert_eq!(library.sync(&mut sim, &files), Some(car_type));
            assert_eq!(sim.params().mass.mass_kg, mass);
        }
    }

    #[test]
    fn a_missing_or_broken_model_falls_back_to_the_generated_body() {
        let dir = std::env::temp_dir().join(format!("arngine-car-model-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let good = std::fs::read(shipped()).expect("read");
        let replace = |from: &[u8], to: &[u8]| {
            let mut bytes = good.clone();
            let at = bytes
                .windows(from.len())
                .position(|w| w == from)
                .expect("found");
            bytes[at..at + to.len()].copy_from_slice(to);
            bytes
        };
        let mut short_header = good.clone();
        short_header[8..12].copy_from_slice(&4_u32.to_le_bytes());
        let cases = [
            ("garbage", b"not a model".to_vec()),
            ("truncated", good[..good.len() / 2].to_vec()),
            ("header", short_header),
            ("node", replace(b"\"Door_L\"", b"\"Door_X\"")),
            ("material", replace(b"\"Glass\"", b"\"Grass\"")),
            ("buffer", replace(b"\"byteOffset\":", b"\"byteOffset\":9")),
        ];
        let generated = CarSim::new().state_hash();
        for (name, bytes) in cases {
            let path = dir.join(format!("{name}.glb"));
            std::fs::write(&path, bytes).expect("write");
            let (sim, error) = sim_with_model_or_fallback(CarType::SEDAN, Some(&path));
            let error = error.expect(name);
            assert!(!error.contains('\n'), "{name}: {error}");
            assert_eq!(sim.state_hash(), generated, "{name}");
        }
        for path in [Some(dir.join("absent.glb")), None] {
            let (sim, error) = sim_with_model_or_fallback(CarType::SEDAN, path.as_deref());
            assert!(error.is_some());
            assert_eq!(sim.state_hash(), generated);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_face_has_a_panel_and_the_front_fenders_are_their_own() {
        for car_type in CarType::all() {
            let model = load(&shipped_for(car_type), car_type).expect("shipped model loads");
            let surface = &model.surface;
            let name = car_type.name();
            let mut faces_of = [0_usize; crate::panels::PANEL_COUNT];
            for faces in surface.looks.iter().chain(&surface.lining) {
                assert_eq!(faces.panels.len(), faces.triangles.len());
                for (&part, &panel) in faces.parts.iter().zip(&faces.panels) {
                    faces_of[panel as usize] += 1;
                    match part {
                        Some(kind) => assert_eq!(panel, Panel::of_part(kind)),
                        None => assert!(panel.rank() > 1, "{name}: {panel:?} without a part"),
                    }
                }
            }
            for panel in Panel::ALL {
                println!("{name} {panel:?}: {} faces", faces_of[panel as usize]);
                assert!(faces_of[panel as usize] > 0, "{name}: {panel:?}");
            }
            // The fenders are on the sides ahead of the doors, the front end ahead of the
            // cowl, the rear end behind the rear arches and the roof above the windows.
            let paint = &surface.looks[PAINT];
            for (triangle, &panel) in paint.triangles.iter().zip(&paint.panels) {
                let centre = triangle
                    .iter()
                    .map(|&i| surface.points[i as usize])
                    .sum::<Vec3>()
                    / 3.0;
                match panel {
                    Panel::FenderFL => {
                        assert!(centre.z < 0.0 && centre.x > 0.8, "{name}: {centre}")
                    }
                    Panel::FenderFR => {
                        assert!(centre.z > 0.0 && centre.x > 0.8, "{name}: {centre}")
                    }
                    Panel::FrontEnd => assert!(centre.x > 0.9, "{name}: {centre}"),
                    Panel::RearEnd => assert!(centre.x < -1.8, "{name}: {centre}"),
                    Panel::Roof => assert!(centre.y > 0.3, "{name}: {centre}"),
                    _ => {}
                }
            }
        }
    }
}
