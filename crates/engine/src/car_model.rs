//! The car model loaded from `assets/models/car.glb` (spec section 3.12), in the car
//! frame (+x forward, +y up, +z right, origin at the body centre). The body and the
//! detachable parts become one welded `Surface`, so that dents leave no cracks; parts are
//! identified by node name. No window or GPU dependency; `car` is handed the result.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use glam::{Mat4, Vec3};

use crate::car::CarSim;
use crate::car_body::{PartKind, Surface};
use crate::vehicle::WHEEL_COUNT;

/// Path of the model below the assets directory.
pub const FILE: &str = "models/car.glb";

/// Node names of the detachable parts, in `PartKind::ALL` order.
const PART_NODES: [&str; 5] = ["Bumper_F", "Bumper_R", "Hood", "Door_L", "Door_R"];
/// Node names of the wheels, in the wheel order of `vehicle`.
const WHEEL_NODES: [&str; WHEEL_COUNT] = ["Wheel_FL", "Wheel_FR", "Wheel_RL", "Wheel_RR"];
const MATERIALS: [&str; 5] = ["Paint", "Glass", "Inner", "Tyre", "Hub"];
const PAINT: usize = 0;
const GLASS: usize = 1;
const INNER: usize = 2;
const TYRE: usize = 3;
const HUB: usize = 4;

/// Vertices closer together than this (m) become one point.
const WELD_DISTANCE: f32 = 1.0e-4;
/// A vertex of the inner surface follows the nearest point of a removable part if that is
/// no further away than this (m); the model sinks the surface by 0.07 m at most.
const FOLLOW_DISTANCE: f32 = 0.1;
/// Coordinates beyond this (m) are taken for bad data.
const LIMIT: f32 = 10.0;

/// The triangles of one wheel around its own centre, the axle along z.
pub struct WheelMesh {
    pub tyre: Vec<[Vec3; 3]>,
    pub hub: Vec<[Vec3; 3]>,
}

/// Linear base colours of the model's materials.
#[derive(Clone, Copy, Debug)]
pub struct Colours {
    pub paint: [f32; 3],
    pub glass: [f32; 3],
    pub inner: [f32; 3],
    pub tyre: [f32; 3],
    pub hub: [f32; 3],
}

pub struct CarModel {
    pub surface: Surface,
    pub wheels: [WheelMesh; WHEEL_COUNT],
    pub colours: Colours,
}

/// A car scene with the model at `path`, or with the generated body and the reason when
/// the model cannot be used.
pub fn sim_with_model_or_fallback(path: Option<&Path>) -> (CarSim, Option<String>) {
    let loaded = path
        .ok_or_else(|| "cannot find the `assets` directory".to_string())
        .and_then(load);
    match loaded {
        Ok(model) => (CarSim::with_model(Arc::new(model)), None),
        Err(err) => {
            let line = err.split_whitespace().collect::<Vec<_>>().join(" ");
            (CarSim::new(), Some(line))
        }
    }
}

/// Loads the car model. Never panics: every problem is returned as a message.
pub fn load(path: &Path) -> Result<CarModel, String> {
    let fail = |what: String| format!("cannot load car model {}: {what}", path.display());
    read(path)
        .and_then(|(document, buffers)| build(&document, &buffers))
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
    colours: &mut [[f32; 3]; 5],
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

fn build(document: &gltf::Document, buffers: &[gltf::buffer::Data]) -> Result<CarModel, String> {
    let mut colours = [[0.0; 3]; 5];
    let mut weld = Weld::default();
    let mut surface = Surface {
        points: Vec::new(),
        paint: Vec::new(),
        glass: Vec::new(),
        paint_part: Vec::new(),
        glass_part: Vec::new(),
        inner: Vec::new(),
        followers: Vec::new(),
    };
    let parts = PartKind::ALL.into_iter().zip(PART_NODES);
    for (part, name) in [(None, "Body")]
        .into_iter()
        .chain(parts.map(|(kind, name)| (Some(kind), name)))
    {
        let (triangles, _) = node_triangles(document, buffers, name, &mut colours)?;
        let mut outer = 0;
        for (material, corners) in triangles {
            let triangle = corners.map(|p| weld.index(p));
            let [a, b, c] = triangle;
            if a == b || b == c || c == a {
                continue;
            }
            match material {
                PAINT => {
                    surface.paint.push(triangle);
                    surface.paint_part.push(part);
                }
                GLASS => {
                    surface.glass.push(triangle);
                    surface.glass_part.push(part);
                }
                INNER if part.is_none() => {
                    surface.inner.push(triangle);
                    continue;
                }
                _ => return Err(format!("node `{name}` has an unexpected material")),
            }
            outer += 1;
        }
        if outer == 0 {
            return Err(format!("node `{name}` has no surface"));
        }
    }
    surface.points = weld.points;
    surface.followers = followers(&surface);

    let mut wheels = Vec::with_capacity(WHEEL_COUNT);
    for name in WHEEL_NODES {
        let (triangles, origin) = node_triangles(document, buffers, name, &mut colours)?;
        let mut wheel = WheelMesh {
            tyre: Vec::new(),
            hub: Vec::new(),
        };
        for (material, corners) in triangles {
            let corners = corners.map(|p| p - origin);
            match material {
                TYRE => wheel.tyre.push(corners),
                HUB => wheel.hub.push(corners),
                _ => return Err(format!("node `{name}` has an unexpected material")),
            }
        }
        wheels.push(wheel);
    }
    Ok(CarModel {
        surface,
        wheels: wheels.try_into().map_err(|_| "wrong number of wheels")?,
        colours: Colours {
            paint: colours[PAINT],
            glass: colours[GLASS],
            inner: colours[INNER],
            tyre: colours[TYRE],
            hub: colours[HUB],
        },
    })
}

/// For each point used by the inner surface alone, the nearest point of a removable part:
/// the surface that it lies behind.
fn followers(surface: &Surface) -> Vec<(u32, u32)> {
    let mut outer = vec![false; surface.points.len()];
    let mut removable = vec![false; surface.points.len()];
    for (triangle, part) in surface.triangles() {
        for index in triangle {
            outer[index as usize] = true;
            removable[index as usize] |= part.is_some();
        }
    }
    let anchors: Vec<u32> = (0..surface.points.len() as u32)
        .filter(|&i| removable[i as usize])
        .collect();
    let mut done = outer;
    let mut followers = Vec::new();
    for &index in surface.inner.iter().flatten() {
        if std::mem::replace(&mut done[index as usize], true) {
            continue;
        }
        let p = surface.points[index as usize];
        let distance = |i: u32| surface.points[i as usize].distance_squared(p);
        let nearest = anchors
            .iter()
            .copied()
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
        if let Some(anchor) = nearest.filter(|&a| distance(a) <= FOLLOW_DISTANCE.powi(2)) {
            followers.push((index, anchor));
        }
    }
    followers
}

/// The shipped model, for tests.
#[cfg(test)]
pub(crate) fn shipped() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .join(FILE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn loads_with_all_nodes() {
        let model = load(&shipped()).expect("shipped model loads");
        let surface = &model.surface;
        for kind in PartKind::ALL {
            assert!(
                surface.triangles().any(|(_, part)| part == Some(kind)),
                "{kind:?}"
            );
        }
        assert!(!surface.glass.is_empty() && !surface.inner.is_empty());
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
        for (i, wheel) in model.wheels.iter().enumerate() {
            assert!(!wheel.tyre.is_empty() && !wheel.hub.is_empty(), "wheel {i}");
            for &[a, b, c] in wheel.tyre.iter().chain(&wheel.hub) {
                for p in [a, b, c] {
                    assert!(p.x.hypot(p.y) <= 0.351 && p.z.abs() <= 0.131, "{p}");
                }
                // Faces point away from the wheel's centre.
                let normal = (b - a).cross(c - a);
                assert!(normal.dot(a + b + c) > 0.0, "{a} {b} {c}");
            }
        }
    }

    #[test]
    fn welded_body_surface_is_closed() {
        let surface = load(&shipped()).expect("loads").surface;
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
    fn the_whole_inner_surface_follows_the_parts() {
        let surface = load(&shipped()).expect("loads").surface;
        let outer: HashSet<u32> = surface.triangles().flat_map(|(t, _)| t).collect();
        let followers: HashMap<u32, u32> = surface.followers.iter().copied().collect();
        for &index in surface.inner.iter().flatten() {
            assert!(!outer.contains(&index));
            let anchor = followers[&index];
            let gap = surface.points[index as usize].distance(surface.points[anchor as usize]);
            assert!(gap < 0.0705, "gap {gap}");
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
            let (sim, error) = sim_with_model_or_fallback(Some(&path));
            let error = error.expect(name);
            assert!(!error.contains('\n'), "{name}: {error}");
            assert_eq!(sim.state_hash(), generated, "{name}");
        }
        for path in [Some(dir.join("absent.glb")), None] {
            let (sim, error) = sim_with_model_or_fallback(path.as_deref());
            assert!(error.is_some());
            assert_eq!(sim.state_hash(), generated);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
