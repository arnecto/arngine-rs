//! A map: one model file, as made in Blender, that is a whole place to play in. What its
//! nodes are called says what they are for:
//!
//! - `spawn_1`, `spawn_2` and so on, without a mesh: start points. The turn of the node is
//!   the way one faces there, along its +x axis; only the turn about the vertical counts.
//! - `zone_<name>`, without a mesh: the zone `<name>`, a box 2 m wide along each axis of the
//!   node at scale 1. It may be turned in any way.
//! - `col_...`, with a mesh: only to collide with (`Node::only_collides`), and if there is one
//!   nothing else of the map collides.
//! - Everything else is seen.
//!
//! The prefixes may be in capitals. `Editor::import_map` puts such a file into a level: the
//! model as a still object with a mesh collider, and under it (`hierarchy`) the zones. A
//! start point is a zone too, a flat one called `spawn_<number>` whose pose is where one
//! begins. So a level file needs nothing new, a game asks for start points as for zones, and
//! they can be moved in the editor.

#[cfg(test)]
mod tests;

use glam::{Mat3, Mat4, Quat, Vec3};

use crate::base::Pose;
use crate::editor::{EditScene, Editor};
use crate::model::Node;
use crate::model_collider::{self, MAX_MESH_TRIANGLES};
use crate::model_library::{self, Geometry};
use crate::model_object;
use crate::placement::{AREA, MAX_HEIGHT, clamped, facing, floor_height, heading};
use crate::scene::Scene;
use crate::world::ObjectId;
use crate::zone::{HALF_EXTENTS, MAX_NAME_CHARS, MAX_ZONES, Zone, ZoneShape, valid_name};

const START_PREFIX: &str = "spawn_";
const ZONE_PREFIX: &str = "zone_";
/// The half sizes of the zone of a start point: longer the way one faces, and so flat that
/// its middle is the point itself.
const START_HALF: Vec3 = Vec3::new(0.5, 0.01, 0.25);
/// How far a map whose lowest part is a floor is raised above the ground (m), as two
/// surfaces at one height flicker.
const LIFT: f32 = 0.03;
/// How far from the lowest point of the map a floor still is at the bottom of it (m).
const AT_BOTTOM: f32 = 0.01;
/// More triangles that are seen than this are worth a warning.
const MANY_TRIANGLES: usize = 100_000;
/// The most warnings of one import.
const MAX_NOTES: usize = 20;
/// An axis of a node shorter than this has no direction.
const LEAST_AXIS: f32 = 1e-6;
/// How far from a right angle the axes of a zone may be, as a cosine, without a warning.
const SKEW: f32 = 1e-3;

/// A node without a mesh that marks a place, by its transform in the frame of the model.
#[derive(Clone, Debug, PartialEq)]
struct Marker {
    /// As the node is called in the file.
    called: String,
    at: Mat4,
}

/// The start points and zones of a model file.
#[derive(Debug, Default)]
pub(crate) struct Markers {
    /// By their numbers, each number once.
    starts: Vec<(u32, Marker)>,
    /// By the names of the zones, in the order of the file.
    zones: Vec<(String, Marker)>,
    /// What is called like a marker and is none, and why.
    notes: Vec<String>,
}

impl Markers {
    /// Those of `nodes`, whose transforms in the frame of the model are `placed`.
    pub(crate) fn of(nodes: &[Node], placed: &[Mat4]) -> Self {
        let mut markers = Self::default();
        for (node, &at) in nodes.iter().zip(placed) {
            let Some(called) = &node.name else { continue };
            let start = node.name_after(START_PREFIX);
            let Some(rest) = start.or_else(|| node.name_after(ZONE_PREFIX)) else {
                continue;
            };
            if node.mesh.is_some() {
                markers.note(format!(
                    "`{called}` is a mesh, so it is only shown: a start point or zone must be \
                     an empty (in Blender, Add > Empty)"
                ));
                continue;
            }
            let marker = Marker {
                called: called.clone(),
                at,
            };
            if start.is_some() {
                markers.add_start(rest, marker);
            } else {
                markers.add_zone(rest, marker);
            }
        }
        markers.starts.sort_by_key(|&(number, _)| number);
        let mut numbers = markers.starts.iter().map(|&(number, _)| number);
        let gap = (1..).find(|&number| numbers.next() != Some(number));
        if let Some(gap) = gap.filter(|&gap| gap as usize <= markers.starts.len()) {
            markers.note(format!(
                "there is no `{START_PREFIX}{gap}`: number the start points 1, 2, 3 without a gap"
            ));
        }
        markers
    }

    /// Whether the file is a map by what is marked in it.
    pub(crate) fn is_empty(&self) -> bool {
        self.starts.is_empty() && self.zones.is_empty()
    }

    fn note(&mut self, note: String) {
        if self.notes.len() < MAX_NOTES {
            self.notes.push(note);
        }
    }

    fn add_start(&mut self, rest: &str, marker: Marker) {
        let called = &marker.called;
        // Digits only: `parse` takes a sign too.
        let digits = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
        let number = rest.parse().ok().filter(|&number| digits && number > 0);
        let Some(number) = number else {
            return self.note(format!(
                "`{called}` is left out: a start point is called `{START_PREFIX}` and a number \
                 from 1, like `{START_PREFIX}1`"
            ));
        };
        if self.starts.iter().any(|&(other, _)| other == number) {
            return self.note(format!(
                "`{called}` is left out: there already is a start point {number}"
            ));
        }
        self.starts.push((number, marker));
    }

    fn add_zone(&mut self, name: &str, marker: Marker) {
        let called = &marker.called;
        if !valid_name(name) {
            return self.note(format!(
                "`{called}` is left out: the name of a zone has 1 to {MAX_NAME_CHARS} characters \
                 after `{ZONE_PREFIX}`"
            ));
        }
        if self.zones.iter().any(|(other, _)| other == name) {
            return self.note(format!(
                "`{called}` is left out: there already is a zone \"{name}\""
            ));
        }
        self.zones.push((name.to_string(), marker));
    }
}

/// How many start points and how many zones a file with these nodes has.
pub(crate) fn count(nodes: &[Node]) -> [usize; 2] {
    let markers = Markers::of(nodes, &vec![Mat4::IDENTITY; nodes.len()]);
    [markers.starts.len(), markers.zones.len()]
}

/// What an import put into the level, for whoever made the map.
#[derive(Debug, PartialEq)]
pub(crate) struct Imported {
    starts: usize,
    zones: usize,
    /// Triangles that things collide with.
    collision: usize,
    /// Zones of the map as it was before that it no longer has.
    gone: Vec<String>,
    pub(crate) warnings: Vec<String>,
}

impl Imported {
    /// What there is now, in one line.
    pub(crate) fn summary(&self) -> String {
        let count = |number: usize, one: &str| match number {
            1 => format!("1 {one}"),
            _ => format!("{number} {one}s"),
        };
        let mut line = format!(
            "{}, {}, {} to collide with",
            count(self.starts, "start point"),
            count(self.zones, "zone"),
            count(self.collision, "triangle"),
        );
        if !self.gone.is_empty() {
            line += &format!("; no longer there: {}", self.gone.join(", "));
        }
        if !self.warnings.is_empty() {
            line += &format!(
                "; {}, see the console",
                count(self.warnings.len(), "warning")
            );
        }
        line
    }
}

/// Why the model file cannot be a map; `Ok` if it can. For a file that is not in the assets
/// yet.
pub fn check_map_file(file: &std::path::Path) -> Result<(), String> {
    check(&model_library::read(Some(file))?)
}

fn check(geometry: &Geometry) -> Result<(), String> {
    let reach = |[low, high]: [Vec3; 2]| low.abs().max(high.abs()).max_element();
    let most = model_object::MAX_EXTENT;
    let collision = geometry.collision.as_ref().map(|c| c.bounds);
    for (what, bounds) in [
        ("what is seen", Some(geometry.bounds)),
        ("a `col_...` mesh", collision),
    ] {
        let reach = bounds.map_or(0.0, reach);
        if reach > most {
            return Err(format!(
                "{what} reaches {reach:.0} m from the origin, and {most:.0} m is the most: move \
                 the map to the middle of the world in Blender, or make it smaller"
            ));
        }
    }
    let triangles = model_collider::mesh_triangles(geometry);
    if triangles > MAX_MESH_TRIANGLES {
        return Err(match geometry.collision {
            Some(_) => format!(
                "the `col_...` meshes have {triangles} triangles together, and \
                 {MAX_MESH_TRIANGLES} is the most: make them simpler"
            ),
            None => format!(
                "it has {triangles} triangles and no `col_...` meshes, so things would collide \
                 with all of them, and {MAX_MESH_TRIANGLES} is the most: add simple meshes \
                 called `col_...` for the floor and the walls"
            ),
        });
    }
    Ok(())
}

/// How far to raise the map so that no floor of it lies in the ground.
fn lift(geometry: &Geometry) -> f32 {
    let bottom = geometry.bounds[0].y + AT_BOTTOM;
    let is_floor = |part: &model_library::Part| {
        let corner = |index: u32| {
            let at = index as usize * 6;
            let corner = part.vertices.get(at..at + 3)?;
            Some(Vec3::from_slice(corner))
        };
        let mut triangles = part.indices.as_chunks::<3>().0.iter();
        triangles.any(|&[a, b, c]| {
            let (Some(a), Some(b), Some(c)) = (corner(a), corner(b), corner(c)) else {
                return false;
            };
            a.y.max(b.y).max(c.y) <= bottom && (b - a).cross(c - a).y > 0.0
        })
    };
    if geometry.parts.iter().any(is_floor) {
        LIFT
    } else {
        0.0
    }
}

/// The frame of a node as a turn and the lengths of its axes, and whether the axes were at
/// right angles; `None` if one has no length.
fn frame(at: Mat4) -> Option<(Quat, Vec3, bool)> {
    let axes = Mat3::from_mat4(at);
    let lengths = Vec3::new(
        axes.x_axis.length(),
        axes.y_axis.length(),
        axes.z_axis.length(),
    );
    if !(lengths.is_finite() && lengths.min_element() > LEAST_AXIS) {
        return None;
    }
    let [x, y, z] = [
        axes.x_axis / lengths.x,
        axes.y_axis / lengths.y,
        axes.z_axis / lengths.z,
    ];
    let square = [x.dot(y), y.dot(z), z.dot(x)];
    let square = square.iter().all(|cosine| cosine.abs() < SKEW);
    let up = (y - x * x.dot(y)).try_normalize()?;
    // A mirrored node has a box all the same.
    let turn = Quat::from_mat3(&Mat3::from_cols(x, up, x.cross(up)));
    turn.is_finite()
        .then(|| (turn.normalize(), lengths, square))
}

/// Why something at `position` is outside of what a level holds.
fn outside(position: Vec3) -> Option<String> {
    if position.x.abs() > AREA || position.z.abs() > AREA {
        return Some(format!(
            "it is farther than {AREA} m from the middle of the level"
        ));
    }
    (position.y > MAX_HEIGHT).then(|| format!("it is higher than {MAX_HEIGHT} m above the ground"))
}

/// The zone of the start point `number` whose node is at `at` in the world.
fn start(number: u32, at: Mat4) -> Result<Zone, String> {
    let position = at.transform_point3(Vec3::ZERO);
    if let Some(why) = outside(position) {
        return Err(why);
    }
    let (turn, ..) = frame(at).ok_or("its scale is zero, so it faces no way")?;
    let rotation = facing(heading(turn));
    Ok(Zone {
        name: format!("{START_PREFIX}{number}"),
        pose: clamped(Pose { position, rotation }, [-START_HALF, START_HALF]),
        shape: ZoneShape::Box {
            half_extents: START_HALF,
        },
    })
}

/// The zone `name` whose node is at `at` in the world, and what is to be said about it.
fn zone(name: &str, at: Mat4) -> Result<(Zone, Option<String>), String> {
    let mut position = at.transform_point3(Vec3::ZERO);
    if let Some(why) = outside(position) {
        return Err(why);
    }
    // 2 m wide at scale 1.
    let (rotation, mut half, square) =
        frame(at).ok_or("its scale along one axis is zero, so it is no box")?;
    let (least, most) = (*HALF_EXTENTS.start(), *HALF_EXTENTS.end());
    if half.min_element() < least || half.max_element() > most {
        return Err(format!(
            "it is {:.2} x {:.2} x {:.2} m; each side must be from {} to {} m",
            half.x * 2.0,
            half.z * 2.0,
            half.y * 2.0,
            least * 2.0,
            most * 2.0
        ));
    }
    let mut note = (!square).then(|| {
        "its parent in Blender skews it, so the zone is only near to what Blender shows".to_string()
    });
    let bottom = position.y - half.y;
    if (rotation * Vec3::Y).y.abs() > 1.0 - 1e-6 {
        // Upright: what is below the ground is cut off, as nothing gets there.
        if bottom < 0.0 {
            let top = position.y + half.y;
            if top < least * 2.0 {
                return Err("it is below the ground".to_string());
            }
            (position.y, half.y) = (top * 0.5, top * 0.5);
        }
    } else {
        let lifted = floor_height(rotation, [-half, half]) - position.y;
        if lifted > 0.0 {
            note = Some(format!(
                "it is tilted and reached below the ground, so it was raised by {lifted:.2} m"
            ));
        }
    }
    let zone = Zone {
        name: name.to_string(),
        pose: clamped(Pose { position, rotation }, [-half, half]),
        shape: ZoneShape::Box { half_extents: half },
    };
    Ok((zone, note))
}

impl Editor<Scene> {
    /// Makes the model file at `path` below `assets` the map of the level: the model, its
    /// start points and its zones. If the level has the file already, that object becomes
    /// what the file is now, and the zones under it are replaced; it keeps its place, turn
    /// and size. Everything else stays. One undo step; on an error nothing changes. Only in
    /// edit mode.
    pub(crate) fn import_map(&mut self, scene: &mut Scene, path: &str) -> Result<Imported, String> {
        if !self.active() {
            return Err("stop the game first (E)".to_string());
        }
        model_object::check_path(path)?;
        // Its file may be newer than what is known of it.
        scene.library.forget_changed();
        let geometry = scene.library.geometry(path)?;
        check(geometry)?;
        let lift = lift(geometry);
        let model = scene.library.model_ref(path)?;
        let there = scene.map_of(path);
        let (pose, scale) = scene.map_place(there, &model, lift);
        // A map that makes no mesh must not end as a box around the level.
        model_collider::prepare_mesh(&mut scene.library, &model.path, scale)
            .map_err(|why| format!("nothing can collide with it: {why}"))?;
        let geometry = scene.library.geometry(path)?;
        let mut warnings = geometry.markers.notes.clone();
        let (mut zones, starts) = placed(&geometry.markers, pose, scale, &mut warnings);
        if starts == 0 {
            warnings.push(format!(
                "it has no start point: add an empty called `{START_PREFIX}1` where one begins"
            ));
        }
        let seen: usize = geometry.parts.iter().map(|p| p.indices.len() / 3).sum();
        if seen > MANY_TRIANGLES {
            warnings.push(format!(
                "{seen} triangles are seen; above {MANY_TRIANGLES} it may run slowly"
            ));
        }
        let collision = model_collider::mesh_triangles(geometry);

        let passive = &scene.world().passive;
        let under = |id: ObjectId| there.is_some() && passive.parents.get(id) == there;
        let (old, others): (Vec<_>, Vec<_>) = passive.zones.iter().partition(|&(id, _)| under(id));
        if let Some(zone) = zones
            .iter()
            .find(|zone| others.iter().any(|(_, other)| other.name == zone.name))
        {
            return Err(format!(
                "the level already has a zone \"{}\" that is not of this map: rename or delete \
                 it, or begin with an empty level (Backspace)",
                zone.name
            ));
        }
        if zones.len() + others.len() > MAX_ZONES {
            return Err(format!(
                "{} start points and zones are too many: a level holds {MAX_ZONES}{}",
                zones.len(),
                match others.len() {
                    0 => String::new(),
                    others => format!(", and it has {others} of its own"),
                }
            ));
        }
        let old: Vec<(ObjectId, String)> = old
            .into_iter()
            .map(|(id, zone)| (id, zone.name.clone()))
            .collect();
        let gone = old.iter().map(|(_, name)| name);
        let gone = gone.filter(|name| zones.iter().all(|zone| zone.name != **name));
        let gone: Vec<String> = gone.cloned().collect();
        let imported = Imported {
            starts,
            zones: zones.len() - starts,
            collision,
            gone,
            warnings,
        };

        self.select(None);
        let mut added = true;
        self.step(scene, |scene| {
            let Some(map) = scene.put_map(there, model, pose) else {
                added = false;
                return;
            };
            let world = scene.world_mut();
            let mut removed = Vec::new();
            for (id, name) in old {
                // One of the same name stays, with what is under it.
                match zones.iter().position(|zone| zone.name == name) {
                    Some(at) => {
                        if let Some(zone) = world.passive.zones.get_mut(id) {
                            *zone = zones.remove(at);
                        }
                    }
                    None => {
                        world.passive.zones.remove(id);
                        removed.push(id);
                    }
                }
            }
            world.passive.parents.forget(&removed);
            for zone in zones {
                if let Some(id) = world.passive.zones.add(zone, &mut world.ids) {
                    world.passive.parents.set(id, Some(map));
                }
            }
        });
        if !added {
            return Err("the level has no room for one more model".to_string());
        }
        Ok(imported)
    }
}

/// The start points, then the zones of a map that stands at `pose` with `scale`, and how
/// many of them are start points. What cannot be one is a line of `warnings`.
fn placed(
    markers: &Markers,
    pose: Pose,
    scale: f32,
    warnings: &mut Vec<String>,
) -> (Vec<Zone>, usize) {
    let map =
        Mat4::from_scale_rotation_translation(Vec3::splat(scale), pose.rotation, pose.position);
    let mut zones: Vec<Zone> = Vec::new();
    let starts = markers.starts.iter();
    let starts = starts.map(|(number, marker)| (marker, start(*number, map * marker.at)));
    let mut note = |line: String| {
        if warnings.len() < MAX_NOTES {
            warnings.push(line);
        }
    };
    for (marker, start) in starts {
        match start {
            Ok(start) => zones.push(start),
            Err(why) => note(format!("`{}` is left out: {why}", marker.called)),
        }
    }
    let starts = zones.len();
    for (name, marker) in &markers.zones {
        let called = &marker.called;
        match zone(name, map * marker.at) {
            Ok((zone, _)) if zones.iter().any(|other| other.name == zone.name) => {
                note(format!(
                    "`{called}` is left out: a start point has that name"
                ));
            }
            Ok((zone, said)) => {
                zones.push(zone);
                if let Some(said) = said {
                    note(format!("`{called}`: {said}"));
                }
            }
            Err(why) => note(format!("`{called}` is left out: {why}")),
        }
    }
    (zones, starts)
}
