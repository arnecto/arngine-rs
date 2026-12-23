//! Car crash prototype, physics side (spec section 3.12): flat ground, walls and pillars
//! (one of each by default), gravity and one deformable car on the wheels of `vehicle`.
//!
//! Crashes: after each physics step the contact impulses between the car and each
//! obstacle are compared with the threshold of the zone that was hit (`damage`). What
//! lies above it is handed back to the car, which therefore keeps moving into the
//! obstacle; the collision parts and the visible body are pushed in by the same distance.
//! A crumple zone so stops the car over several steps with a limited force and no bounce.
//!
//! Dents also loosen and break off body parts (`parts`), bend wheels and weaken the engine
//! (`damage::DriveDamage`).
//!
//! `CarSim` is the scene: the engine's world (`world::World`: the physics world, the ground
//! and the obstacles), the layout and the debris. Each car in it is a `Car` (one to
//! `MAX_CARS`, in one shared world), whose methods take the physics world and whatever else
//! of the scene they need; `CarSim::step` runs the cars in
//! phases around the one physics step. One car is driven; the others coast. Cars that crash
//! into each other are crushed together (`pair`). Accessors of `CarSim` that name no car
//! read the driven one.
//!
//! This module has no window, GPU or wall-clock dependency, so
//! it runs headless. Units are metres, kilograms and seconds. Values cross to rapier's
//! own `glam` version as arrays (`base`).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    CoefficientCombineRule, ColliderBuilder, ColliderHandle, Group, InteractionGroups,
    InteractionTestMode, MassProperties, PhysicsWorld, Pose as RapierPose, RigidBodyBuilder,
    RigidBodyHandle, SharedShape, Vector as RapierVec3,
};

use crate::base::{Pose, from_rapier, to_rapier, to_rapier_rotation};
use crate::breakage::{Breakage, Impact, Pane, PaneKind, PaneState};
use crate::car_body::{self, PART_COUNT, PartKind, Section, Surface};
use crate::car_model::CarModel;
use crate::car_params::{BreakageParams, CarParams, MassParams};
use crate::car_type::CarType;
use crate::crease::Creases;
use crate::damage::{CORE_MAX, Dent, DriveDamage, HoodFold, ObstacleShape, zone_for};
use crate::debris::{Debris, Material};
use crate::editor::{Launch, launch_velocity, spin_rad};
use crate::hash::Fnv1a64;
use crate::lattice::Lattice;
use crate::paint_damage::{PaintDamage, PaintTopology, Rub};
use crate::parts::{PART_GROUP, Part, PartState, Parts, WHEEL_GROUP};
use crate::profile::{Phase, Profile};
use crate::side_crease::Ridge;
use crate::time::DT;
use crate::vehicle::{CarInput, Vehicle, WHEEL_COUNT, WHEEL_RADIUS, WHEEL_WIDTH};
use crate::world::{ObjectId, Prop, PropSpec, World, solved_on_ground};

mod friction;
#[cfg(test)]
mod ground;
mod jam;
mod pair;

/// Height of the body centre above flat ground when the car rests on its wheels.
pub const CAR_REST_HEIGHT: f32 = 0.845;
/// The car starts here at rest, facing -x, towards the wall.
pub const CAR_START: Vec3 = Vec3::new(50.0, CAR_REST_HEIGHT, 0.0);
/// Half a turn about +y, so the car's front (+x) points along world -x.
const CAR_START_ROTATION: Quat = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);
/// The most cars a scene holds (`docs/PLAN_MULTI_CAR.md`, section 8); the renderer has room
/// for this many shades under cars. `CarSim::add_car` refuses more.
pub const MAX_CARS: usize = 4;
/// A car that nobody drives is held by its handbrake once it is slower than this (m/s), so
/// that a light push leaves it parked; faster it coasts.
const PARKED_SPEED: f32 = 0.5;

const FRICTION: f32 = 0.6;
/// Of the static boxes; the car's parts have none, so crushed metal does not bounce.
const RESTITUTION: f32 = 0.1;

/// Shallower crushing than this (m) in one step is ignored.
const MIN_DENT: f32 = 0.002;
/// Steps without crushing after which a hit counts as over.
const HIT_END_STEPS: u32 = 10;

/// An immovable, axis-aligned box of the scene.
#[derive(Clone, Copy, Debug)]
pub struct StaticBox {
    pub centre: Vec3,
    pub half_extents: Vec3,
}

impl StaticBox {
    /// What the world needs to know of it.
    fn prop(self) -> PropSpec {
        PropSpec {
            half_extents: self.half_extents,
            friction: FRICTION,
            restitution: RESTITUTION,
        }
    }
}

/// Ground slab; its top face is the plane y = 0.
pub const GROUND: StaticBox = StaticBox {
    centre: Vec3::new(0.0, -0.5, 0.0),
    half_extents: Vec3::new(100.0, 0.5, 100.0),
};
/// Wall across the car's path; the face towards the car is the plane x = 0.
pub const WALL: StaticBox = StaticBox {
    centre: Vec3::new(-0.5, 1.5, 0.0),
    half_extents: Vec3::new(0.5, 1.5, 8.0),
};
/// Square pillar beside the car's path.
pub const PILLAR: StaticBox = StaticBox {
    centre: Vec3::new(3.0, 2.0, -4.5),
    half_extents: Vec3::new(0.4, 2.0, 0.4),
};

/// Thin post, to crease the body along a narrow line. Like the other props added with it,
/// its centre is not used: none stands in the default scene.
pub const THIN_PILLAR: StaticBox = StaticBox {
    centre: Vec3::ZERO,
    half_extents: Vec3::new(0.125, 2.0, 0.125),
};
/// Narrow solid block, for hits on a part of the car's width; 0.6 m wide along z.
pub const NARROW_BARRIER: StaticBox = StaticBox {
    centre: Vec3::ZERO,
    half_extents: Vec3::new(0.25, 0.5, 0.3),
};
/// Long low block, to hit the sill and the lower body; 2 m long along z.
pub const LOW_BLOCK: StaticBox = StaticBox {
    centre: Vec3::ZERO,
    half_extents: Vec3::new(0.2, 0.175, 1.0),
};

/// A launch ramp: a thin plank, which the editor puts down tilted by `RAMP_ANGLE_DEG`.
/// Its centre is not used: no ramp stands in the default scene.
pub const RAMP: StaticBox = StaticBox {
    centre: Vec3::ZERO,
    half_extents: Vec3::new(2.5, 0.03, 1.5),
};
/// How steeply a new ramp rises, in degrees.
pub const RAMP_ANGLE_DEG: f32 = 15.0;

/// The most obstacles a layout can hold.
pub const MAX_OBSTACLES: usize = 32;

/// The kinds of static obstacle that can stand in the scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObstacleKind {
    Wall,
    Pillar,
    Ramp,
    ThinPillar,
    NarrowBarrier,
    LowBlock,
}

impl ObstacleKind {
    /// Every kind, in declaration order (the renderer keeps its meshes in this order).
    pub const ALL: [Self; 6] = [
        Self::Wall,
        Self::Pillar,
        Self::Ramp,
        Self::ThinPillar,
        Self::NarrowBarrier,
        Self::LowBlock,
    ];

    /// The box of this kind; its centre is where the default scene has it.
    pub fn shape(self) -> StaticBox {
        match self {
            Self::Wall => WALL,
            Self::Pillar => PILLAR,
            Self::Ramp => RAMP,
            Self::ThinPillar => THIN_PILLAR,
            Self::NarrowBarrier => NARROW_BARRIER,
            Self::LowBlock => LOW_BLOCK,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Pillar => "pillar",
            Self::Ramp => "ramp",
            Self::ThinPillar => "thin pillar",
            Self::NarrowBarrier => "narrow barrier",
            Self::LowBlock => "low block",
        }
    }
}

/// Identifies one obstacle for as long as it exists, including through undo and redo: the
/// id of its prop in the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObstacleId(ObjectId);

/// The wall and the pillar of the default scene.
pub const DEFAULT_WALL: ObstacleId = ObstacleId(ObjectId::from_raw(1));
pub const DEFAULT_PILLAR: ObstacleId = ObstacleId(ObjectId::from_raw(2));

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub id: ObstacleId,
    pub kind: ObstacleKind,
    /// Tells obstacles of one kind apart in the object list, from 1.
    pub number: u32,
    pub pose: Pose,
}

/// Identifies one car for as long as it exists, including through undo and redo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CarId(ObjectId);

/// The car of the default scene.
pub const DEFAULT_CAR: CarId = CarId(ObjectId::from_raw(3));

/// One car of the layout: what it is, where it stands when the scene starts or is reset,
/// and how Enter launches it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarSpawn {
    pub id: CarId,
    /// A change shows in the running car only when `CarSim` is rebuilt for it
    /// (`CarSim::wanted_type`, `CarSim::switch_type`).
    pub car_type: CarType,
    /// Tells cars of one type apart ("sedan 2"), from 1.
    pub number: u32,
    pub pose: Pose,
    pub launch: Launch,
}

/// Where everything stands when the scene starts or is reset (the editor changes it).
/// Plain data: no physics handles.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The cars, one to `MAX_CARS`, in the order they are added to the world.
    pub cars: Vec<CarSpawn>,
    /// The car the driver controls.
    pub driven: CarId,
    pub obstacles: Vec<Obstacle>,
}

impl Layout {
    pub fn obstacle(&self, id: ObstacleId) -> Option<&Obstacle> {
        self.obstacles.iter().find(|o| o.id == id)
    }

    pub fn car(&self, id: CarId) -> Option<&CarSpawn> {
        self.cars.iter().find(|c| c.id == id)
    }

    /// The place of car `id` in `cars`.
    pub fn index_of(&self, id: CarId) -> Option<usize> {
        self.cars.iter().position(|c| c.id == id)
    }

    /// The place of the driven car in `cars`.
    pub fn driven_index(&self) -> usize {
        self.index_of(self.driven).unwrap_or(0)
    }

    /// The number of the next car of `car_type`, not counting car `except`.
    fn next_number(&self, car_type: CarType, except: Option<CarId>) -> u32 {
        let same = self
            .cars
            .iter()
            .filter(|c| c.car_type == car_type && Some(c.id) != except);
        same.map(|c| c.number).max().unwrap_or(0) + 1
    }
}

impl Default for Layout {
    fn default() -> Self {
        let first = |id, kind: ObstacleKind| Obstacle {
            id,
            kind,
            number: 1,
            pose: Pose {
                position: kind.shape().centre,
                rotation: Quat::IDENTITY,
            },
        };
        Self {
            cars: vec![CarSpawn {
                id: DEFAULT_CAR,
                car_type: CarType::Sedan,
                number: 1,
                pose: Pose {
                    position: CAR_START,
                    rotation: CAR_START_ROTATION,
                },
                launch: Launch::default(),
            }],
            driven: DEFAULT_CAR,
            obstacles: vec![
                first(DEFAULT_WALL, ObstacleKind::Wall),
                first(DEFAULT_PILLAR, ObstacleKind::Pillar),
            ],
        }
    }
}

/// Summary of one finished hit, for tuning.
#[derive(Clone, Copy, Debug)]
pub struct HitReport {
    /// The car that was hit: an index into `CarSim::cars`.
    pub car: usize,
    /// The other car if the hit began against one, not against an obstacle.
    pub other_car: Option<usize>,
    /// Speed towards the obstacle (or of the two cars towards each other) when crushing
    /// began, in m/s.
    pub speed: f32,
    pub zone: &'static str,
    /// Total crush depth in metres.
    pub depth: f32,
    /// Number of steps that crushed something.
    pub steps: u32,
}

/// Something that happened to the car, to be logged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CarEvent {
    /// A part came loose (hanging) or broke off.
    Part(PartKind, PartState),
    /// A wheel's alignment changed; `toe` in radians, positive to the left.
    WheelBent { wheel: usize, toe: f32 },
    /// The engine lost power; the share that is left.
    EnginePower(f32),
}

/// A touch slower than this (m/s, closing speed) is no impact.
const IMPACT_MIN_SPEED: f32 = 0.5;
/// Steps without contact with a box after which touching it again is a new impact.
const IMPACT_GAP_STEPS: u8 = 12;

/// What happened during one step, as plain data for whatever listens (the game layer's
/// sounds or effects). The simulation does not know who listens; nothing here is part of
/// the hash. Each event names the car it happened to (`car`, an index into `CarSim::cars`);
/// a hit between two cars gives one event for each of them, in the same step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SimEvent {
    /// The body began to touch the ground, an obstacle or another car, after at least
    /// `IMPACT_GAP_STEPS` steps without touching it.
    Impact {
        car: usize,
        /// The car it hit; `None` for the ground and obstacles.
        other_car: Option<usize>,
        /// In the world: the mean of the contact points, weighted by impulse.
        position: Vec3,
        /// World direction from the car into what it hit.
        normal: Vec3,
        /// Closing speed of the fastest contact point just before the step, in m/s.
        speed: f32,
        /// Normal impulse of the step against it, in N s.
        impulse: f32,
        /// It was the ground, not a wall, a pillar or a car.
        ground: bool,
    },
    /// A window cracked or broke, or a lamp broke; `position` is a point of it in the world.
    Pane {
        car: usize,
        kind: PaneKind,
        state: PaneState,
        position: Vec3,
    },
    /// A detachable part came loose or broke off; `position` is the car's.
    Part {
        car: usize,
        kind: PartKind,
        state: PartState,
        position: Vec3,
    },
}

impl SimEvent {
    /// The car the event happened to: an index into `CarSim::cars`.
    pub fn car(&self) -> usize {
        match *self {
            Self::Impact { car, .. } | Self::Pane { car, .. } | Self::Part { car, .. } => car,
        }
    }
}

/// The car's driving state after the last step, as plain data for the game layer (engine and
/// tyre sounds, say). Not part of the hash.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DriveStatus {
    /// What the driver held in the last step.
    pub input: CarInput,
    /// Speed along the car's heading in m/s; negative when rolling backwards.
    pub forward_speed: f32,
    /// Share of the engine force that crash damage has left.
    pub engine_power: f32,
    pub wheels_on_ground: u8,
    /// The fastest slide of a tyre on the ground in m/s: sideways, or at the full ground
    /// speed for a rear wheel that the handbrake holds. Where that tyre touches the ground.
    pub tyre_slide_speed: f32,
    pub tyre_slide_position: Vec3,
    /// The fastest slide of the body along the ground or an obstacle in the last step, in
    /// m/s (0 without contact), and where.
    pub scrape_speed: f32,
    pub scrape_position: Vec3,
}

/// How fast the collision hulls take on a new bend (m/s at a node), and the least change
/// of a hull point (m) worth a new shape.
const HULL_BEND_SPEED: f32 = 0.6;
const HULL_BEND_STEP_M: f32 = 0.001;

/// What a car part touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Other {
    /// The static box with this index in `World::props`.
    Box(usize),
    /// A collision part of another car of the scene.
    Car { car: usize, part: usize },
}

/// One whole thing a car is pressed against: what the impulses of a step are summed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Against {
    /// The static box with this index in `World::props`.
    Box(usize),
    /// The car with this index in `CarSim::cars`.
    Car(usize),
}

/// A box pressed against a car, in the car's frame.
#[derive(Clone, Copy)]
struct Block {
    centre: Vec3,
    rotation: Quat,
    half_extents: Vec3,
}

impl Block {
    /// The box as it stands against the unbent body, whose bend has carried the place of
    /// the contacts by `carried`.
    fn shape(self, carried: Vec3) -> ObstacleShape {
        ObstacleShape::new(self.centre - carried, self.rotation, self.half_extents)
    }
}

/// How the structure of a car stands up to being pressed against one thing.
#[derive(Clone, Copy)]
struct Resistance {
    /// From the car into the other thing, in the car frame, and its `face_of`.
    direction: Vec3,
    face: usize,
    zone: &'static str,
    radius: f32,
    softness: f32,
    /// The impulse of one step (N s) that it bears, for the width of this contact.
    threshold: f32,
    /// The depth it can still give (m).
    capacity: f32,
}

/// One step's crushing of a car against one thing.
#[derive(Clone, Copy)]
struct Crush {
    against: Against,
    resistance: Resistance,
    /// World direction from the car into the other thing.
    normal: Vec3,
    depth: f32,
    /// How fast the two approached before the step (m/s).
    closing: f32,
    /// The share of `closing` that this car's own structure takes up: all of it against an
    /// obstacle, a part of it when another car gives way too.
    felt: f32,
    /// The car's velocity before the step.
    velocity: Vec3,
    /// What leaves its shape in the body (the ground leaves none).
    block: Option<Block>,
}

/// One point of a contact between a car part and a static box or another car.
#[derive(Clone, Copy)]
struct Contact {
    other: Other,
    /// The car's own part.
    part: usize,
    /// On the car, in the car frame.
    car_point: Vec3,
    /// On the other body, in the world.
    world_point: Vec3,
    /// On the other body, in its own frame.
    other_point: Vec3,
    /// World direction from the car into what it touches.
    normal: Vec3,
    /// Normal impulse of the last step in N s.
    impulse: f32,
    /// Coefficient of friction of the two.
    grip: f32,
    /// What friction did to the car here in the last step, in N s (`friction::share_out`).
    friction: Vec3,
}

struct CollisionPart {
    collider: ColliderHandle,
    section: Section,
    /// Current hull points in the car frame, dented but not bent.
    points: Vec<Vec3>,
    /// The same points of the undamaged car, where the bend is taken.
    rest: Vec<Vec3>,
    /// The bend of each point in the collider's present shape.
    bend: Vec<Vec3>,
    /// The points of the collider's present shape; kept to reuse the allocation.
    shape_points: Vec<Vec3>,
    /// Dented since the collider was last shaped.
    dented: bool,
    /// Depth already given, per direction: +x, -x, +y, -y, +z, -z.
    used: [f32; 6],
}

/// The index into `CollisionPart::used` for a push along `direction`.
fn face_of(direction: Vec3) -> usize {
    let size = direction.abs();
    let axis = if size.x >= size.y.max(size.z) {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    2 * axis + usize::from(direction[axis] < 0.0)
}

/// What phase A of a car's step keeps for the later phases (see `CarSim::step`).
#[derive(Clone, Copy, Default)]
struct StepCarry {
    /// The car's velocities and centre of mass before the physics step.
    linear: Vec3,
    angular: Vec3,
    centre: Vec3,
    /// `Car::damage_version` before the physics step.
    damage_version: u64,
    /// The car was crushed in this step: against a static box or another car.
    crushed: bool,
}

/// One car of the scene: its body in the physics world and everything that belongs to it
/// alone (handling, damage, looks, what happened to it). The physics world, the static
/// boxes (props) and the debris belong to the scene (`CarSim`); methods that need them take
/// them.
struct Car {
    /// The car of the layout this is.
    id: CarId,
    /// The place of this car in `CarSim::cars`; it names the car in events.
    index: usize,
    /// The car's data; `reset` builds with it.
    params: CarParams,
    /// The car's rigid body.
    car: RigidBodyHandle,
    vehicle: Vehicle,
    parts: Vec<CollisionPart>,
    /// A kinematic cylinder per wheel that follows the wheel; only free parts collide with
    /// it (the wheels themselves are ray casts). Kinematic, so a part pressed between a
    /// wheel and a wall cannot push the car.
    wheel_shapes: [RigidBodyHandle; WHEEL_COUNT],
    surface: Surface,
    /// The loaded model the surface came from; `None` for the generated body.
    model: Option<Arc<CarModel>>,
    /// The type the model, the car data, the hulls and the folds are those of; that of
    /// the scene's layout once the car has been rebuilt for it.
    model_type: CarType,
    /// Undamaged positions of `surface.points`.
    rest: Vec<Vec3>,
    /// The positions as dented, before the hood buckles: what later dents act on, and
    /// what lies under the hood follows.
    dented: Vec<Vec3>,
    hood: HoodFold,
    creases: Creases,
    /// Height of the hood's crease; 0 while it is flat.
    hood_height: f32,
    /// The bending of the whole body, and the drawn body points with it.
    lattice: Lattice,
    shown: Vec<Vec3>,
    /// The bend the collision hulls have: it follows `lattice` at `HULL_BEND_SPEED`.
    hull_bend: Lattice,
    /// Counts the changes of the body shape; 0 is undamaged.
    damage_version: u64,
    /// Contacts of the last step; kept to reuse the allocation.
    contacts: Vec<Contact>,
    car_points: Vec<Vec3>,
    /// The hit in progress and the steps since it last crushed something.
    hit: Option<(HitReport, u32)>,
    /// The speed that the car's own structure took up when the hit in progress began
    /// (`Crush::felt`): how violent the hit is for its glass and paint.
    felt: f32,
    report: Option<HitReport>,
    detachable: Parts,
    drive: DriveDamage,
    /// Toe and engine power as last reported in an event.
    reported: ([f32; WHEEL_COUNT], f32),
    events: VecDeque<CarEvent>,
    /// What happened in the last step; cleared at the start of each step.
    step_events: Vec<SimEvent>,
    /// Per static box (as `World::props`), steps since the body last pushed against it.
    quiet: [u8; 1 + MAX_OBSTACLES],
    /// The same per car (as `CarSim::cars`).
    quiet_cars: [u8; MAX_CARS],
    /// What the driver held in the last step.
    input: CarInput,
    /// Windows and lamps. Looks only: not part of the hash.
    breakage: Breakage,
    /// Scuffs, scratches and chips of the paint. Looks only: not part of the hash.
    paint: PaintDamage,
    /// Hits that have begun, to tell them apart.
    hits: u32,
    /// Share of a chip of paint that the crushing so far has not yet thrown off.
    chips: f32,
    /// The velocity the car was built with; `reset` gives it again.
    start_velocity: Vec3,
    /// Handed from one phase of the step to the next.
    carry: StepCarry,
    /// Time spent since `CarSim::step` last read it. Measured only, never read by the
    /// simulation.
    times: CarTimes,
}

/// Wall-clock time of the parts of crushing and of reshaping the hulls.
#[derive(Clone, Copy, Default)]
struct CarTimes {
    crumple: Duration,
    bend: Duration,
    hulls: Duration,
}

/// The car scene's simulation state: the world with the ground and the obstacles, and the
/// cars in it.
pub struct CarSim {
    /// Its props are `GROUND`, then those of `layout.obstacles` in its order. Its ids name
    /// the obstacles and the cars.
    world: World,
    /// The cars, in the order their bodies were added to the world; never empty. The
    /// accessors that name no car (`car_pose`, `body`, ...) read the driven one.
    cars: Vec<Car>,
    /// How often `reset` has rebuilt the scene; kept through it.
    restarts: u64,
    /// The loose pieces of all cars. Looks only: not part of the hash.
    debris: Debris,
    layout: Layout,
    /// The collision parts of all cars (collider, car, part), to tell whose a contact's
    /// other collider is. Rebuilt whenever the cars change.
    hulls: Vec<(ColliderHandle, usize, usize)>,
    /// The cars that are jammed on an obstacle, found anew in every step; kept to reuse
    /// the allocation.
    jams: Vec<jam::Jam>,
    /// What happened to all cars in the last step, car by car.
    step_events: Vec<SimEvent>,
    /// Counts the cars added and removed (not resets), for whoever keeps data per car.
    roster: u64,
    /// Phase times, if `enable_profile` was called; kept through resets.
    profile: Option<Box<Profile>>,
    /// The model and car data last used for each type: what a car of that type is built
    /// from when none of its type is in the scene.
    kits: [Option<Kit>; CarType::ALL.len()],
}

/// The assets a car of one type is built from.
#[derive(Clone)]
struct Kit {
    model: Option<Arc<CarModel>>,
    params: CarParams,
}

/// What `Car::new` needs besides the world and the place.
struct CarBuild {
    id: CarId,
    model: Option<Arc<CarModel>>,
    /// The type the model, the car data, the hulls and the folds are those of.
    model_type: CarType,
    params: CarParams,
    /// The paint's topology of an earlier build of the same car, if any.
    paint: Option<Arc<PaintTopology>>,
    start_velocity: Vec3,
}

/// `CarSim::add_car` was asked for more than `MAX_CARS` cars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooManyCars;

impl std::fmt::Display for TooManyCars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a scene holds at most {MAX_CARS} cars")
    }
}

impl std::error::Error for TooManyCars {}

impl Default for CarSim {
    fn default() -> Self {
        Self::new()
    }
}

impl CarSim {
    pub fn new() -> Self {
        Self::with_start(CAR_START, Vec3::ZERO)
    }

    /// Same scene with the car's surface taken from a loaded model of the sedan.
    pub fn with_model(model: Arc<CarModel>) -> Self {
        Self::for_type(CarType::Sedan, Some(model))
    }

    /// Same scene with a car of `car_type`, whose surface is taken from `model` if there
    /// is one (else the generated body). The car data are the built-in defaults until
    /// `set_params`.
    pub fn for_type(car_type: CarType, model: Option<Arc<CarModel>>) -> Self {
        let mut layout = Layout::default();
        layout.cars[0].car_type = car_type;
        Self::build(layout, Vec3::ZERO, model, CarParams::default())
    }

    /// Same scene with a different initial car velocity (used to test fast impacts).
    pub fn with_start_velocity(start_velocity: Vec3) -> Self {
        Self::with_start(CAR_START, start_velocity)
    }

    /// Same scene with a different initial car position and velocity.
    pub fn with_start(start_position: Vec3, start_velocity: Vec3) -> Self {
        let mut layout = Layout::default();
        layout.cars[0].pose.position = start_position;
        Self::build(layout, start_velocity, None, CarParams::default())
    }

    fn build(
        layout: Layout,
        start_velocity: Vec3,
        model: Option<Arc<CarModel>>,
        params: CarParams,
    ) -> Self {
        let (id, car_type) = (layout.cars[0].id, layout.cars[0].car_type);
        let build = CarBuild {
            id,
            model,
            model_type: car_type,
            params,
            paint: None,
            start_velocity,
        };
        Self::build_reusing(layout, vec![build], Default::default())
    }

    /// Builds the scene with one car for each of `builds` (each of the model, type, car
    /// data, topology of paint and start velocity it holds; a build that may differ in
    /// type from the layout's until the car is rebuilt for it). `kits` are the assets
    /// remembered by an earlier build.
    ///
    /// The world is filled in a fixed order, which is part of the run: the ground, the
    /// obstacles in the order of the layout, then the cars in order, each with its body,
    /// its collision parts and its wheel cylinders.
    fn build_reusing(
        mut layout: Layout,
        builds: Vec<CarBuild>,
        mut kits: [Option<Kit>; CarType::ALL.len()],
    ) -> Self {
        layout.cars.truncate(builds.len().min(MAX_CARS));
        let mut world = World::new(GROUND.prop(), GROUND.centre);
        // The default scene can come back at any time (`restore_default`).
        for id in [DEFAULT_WALL.0, DEFAULT_PILLAR.0, DEFAULT_CAR.0] {
            world.ids.use_up(id);
        }
        for obstacle in &layout.obstacles {
            world.add_prop(obstacle.id.0, obstacle.kind.shape().prop(), obstacle.pose);
        }
        for car in &layout.cars {
            world.ids.use_up(car.id.0);
        }
        let max_pieces = builds.first().map_or_else(
            || CarParams::default().breakage.max_pieces,
            |build| build.params.breakage.max_pieces,
        );
        let mut cars = Vec::with_capacity(MAX_CARS);
        for ((index, build), spawn) in builds.into_iter().enumerate().zip(&layout.cars) {
            let pose = spawn.pose;
            kits[build.model_type.index()] = Some(Kit {
                model: build.model.clone(),
                params: build.params,
            });
            cars.push(Car::new(&mut world.physics, index, pose, build));
        }
        let mut built = Self {
            world,
            cars,
            restarts: 0,
            debris: Debris::new(max_pieces),
            layout,
            hulls: Vec::new(),
            jams: Vec::new(),
            step_events: Vec::with_capacity(32),
            roster: 0,
            profile: None,
            kits,
        };
        built.rebuild_hulls();
        built
    }

    /// Builds the scene anew from `builds` and the layout, keeping what survives a reset:
    /// the count of restarts, the ids that are used up, the roster of cars and the
    /// remembered assets.
    fn rebuild(&mut self, builds: Vec<CarBuild>) {
        let (ids, restarts, roster) = (self.world.ids, self.restarts, self.roster);
        let kits = std::mem::take(&mut self.kits);
        let mut profile = self.profile.take();
        let start = Instant::now();
        *self = Self::build_reusing(self.layout.clone(), builds, kits);
        if let Some(profile) = &mut profile {
            profile.record(Phase::SimBuild, start.elapsed());
        }
        self.profile = profile;
        self.world.ids.follow(ids);
        self.restarts = restarts + 1;
        self.roster = roster;
    }

    /// What each car of the layout is built from when the scene is rebuilt: a car that is
    /// there and of the layout's type gives its own model, car data, topology of paint and
    /// start velocity; any other is built from the assets last used for its type. A car
    /// whose type has no such assets yet stays as built (`wanted_type` tells).
    fn builds_for_layout(&mut self) -> Vec<CarBuild> {
        let mut builds = Vec::with_capacity(MAX_CARS);
        for index in 0..self.layout.cars.len().min(MAX_CARS) {
            let CarSpawn { id, car_type, .. } = self.layout.cars[index];
            let known = self.kits[car_type.index()].is_some();
            let kit = self.kit(car_type);
            let from_kit = |start_velocity| CarBuild {
                id,
                model: kit.model,
                model_type: car_type,
                params: kit.params,
                paint: None,
                start_velocity,
            };
            builds.push(match self.cars.iter_mut().find(|car| car.id == id) {
                Some(car) if car.model_type == car_type || !known => CarBuild {
                    id,
                    model: car.model.take(),
                    model_type: car.model_type,
                    params: car.params,
                    paint: Some(car.paint.topology()),
                    start_velocity: car.start_velocity,
                },
                Some(car) => from_kit(car.start_velocity),
                None => from_kit(Vec3::ZERO),
            });
        }
        builds
    }

    /// The assets a car of `car_type` is built from: those last used for the type, else
    /// the generated body and the built-in car data.
    fn kit(&self, car_type: CarType) -> Kit {
        self.kits[car_type.index()].clone().unwrap_or(Kit {
            model: None,
            params: CarParams::default(),
        })
    }

    /// Fills `hulls` from the cars.
    fn rebuild_hulls(&mut self) {
        self.hulls.clear();
        for (index, car) in self.cars.iter().enumerate() {
            for (part, hull) in car.parts.iter().enumerate() {
                self.hulls.push((hull.collider, index, part));
            }
        }
    }

    /// Whether there are assets to build a car of `car_type` from.
    pub(crate) fn has_kit(&self, car_type: CarType) -> bool {
        self.kits[car_type.index()].is_some()
    }

    /// Sets the model (`None`: the generated body) and car data that cars of `car_type`
    /// are built from from now on. The cars in the scene stay as they are.
    pub fn set_kit(&mut self, car_type: CarType, model: Option<Arc<CarModel>>, params: CarParams) {
        self.kits[car_type.index()] = Some(Kit { model, params });
    }

    /// The car the driver controls.
    fn car(&self) -> &Car {
        &self.cars[self.driven_index()]
    }

    /// What can be read of each car (for drawing), in the order of the cars; never empty.
    pub fn cars(&self) -> impl ExactSizeIterator<Item = CarView<'_>> + '_ {
        self.cars.iter().map(|car| CarView {
            car,
            world: &self.world.physics,
        })
    }

    /// How many cars the scene has: one to `MAX_CARS`.
    pub fn car_count(&self) -> usize {
        self.cars.len()
    }

    /// The index in `cars` of the car the driver controls.
    pub fn driven_index(&self) -> usize {
        self.layout.driven_index()
    }

    /// What can be read of the car the driver controls.
    pub fn driven_car(&self) -> CarView<'_> {
        CarView {
            car: self.car(),
            world: &self.world.physics,
        }
    }

    /// Makes car `index` the one the driver controls; false (nothing changes) if there is
    /// no such car. The layout keeps it, so a saved scene does too.
    pub fn set_driven(&mut self, index: usize) -> bool {
        let found = self.layout.cars.get(index).map(|spawn| spawn.id);
        if let Some(id) = found {
            self.layout.driven = id;
        }
        found.is_some()
    }

    /// Hands the driving to the next car, after the last to the first (Tab).
    pub fn cycle_driven(&mut self) {
        self.set_driven((self.driven_index() + 1) % self.cars.len());
    }

    /// The name of car `index` for the user: its type and its number among the cars of
    /// that type (`sedan 1`, `crossover 1`, `sedan 2`).
    pub fn car_name(&self, index: usize) -> String {
        self.layout.cars.get(index).map_or_else(
            || "nothing".to_string(),
            |spawn| format!("{} {}", spawn.car_type.name(), spawn.number),
        )
    }

    /// Counts the cars added, removed and reordered (not resets), for whoever keeps data
    /// per car.
    pub fn roster(&self) -> u64 {
        self.roster
    }

    /// Adds a car of `car_type` at `pose`, at rest and with no launch, to the end of the
    /// cars, from the model and car data last used for the type (the generated body and
    /// the built-in data if there were none). Returns its index. The layout gets it too,
    /// so that a reset brings it back.
    pub fn add_car(&mut self, car_type: CarType, pose: Pose) -> Result<usize, TooManyCars> {
        let kit = self.kit(car_type);
        self.add_car_built(car_type, pose, kit.model, kit.params)
    }

    /// `add_car` with the model (`None`: the generated body) and car data to build it from.
    pub fn add_car_built(
        &mut self,
        car_type: CarType,
        pose: Pose,
        model: Option<Arc<CarModel>>,
        params: CarParams,
    ) -> Result<usize, TooManyCars> {
        if self.cars.len() >= MAX_CARS {
            return Err(TooManyCars);
        }
        let spawn = CarSpawn {
            id: CarId(self.world.ids.issue()),
            car_type,
            number: self.layout.next_number(car_type, None),
            pose,
            launch: Launch::default(),
        };
        self.set_kit(car_type, model, params);
        let index = self.cars.len();
        self.insert_car(index, spawn);
        self.cars_changed();
        Ok(index)
    }

    /// Takes car `index` out of the scene and the layout; false (nothing changes) if there
    /// is no such car or it is the only one. The cars after it move up one place. If it
    /// was the driven one, the car now at its place (or the last) is driven.
    pub fn remove_car(&mut self, index: usize) -> bool {
        if self.cars.len() <= 1 || index >= self.cars.len() {
            return false;
        }
        let driven = self.layout.cars[index].id == self.layout.driven;
        self.take_out(index);
        if driven {
            self.set_driven(index.min(self.cars.len() - 1));
        }
        self.cars_changed();
        true
    }

    /// Puts a new car into the world and at `index` of the cars and the layout, from the
    /// assets of its type. `cars_changed` must follow.
    fn insert_car(&mut self, index: usize, spawn: CarSpawn) {
        let kit = self.kit(spawn.car_type);
        // The same body of the same type has the same topology of paint.
        let paint = self
            .cars
            .iter()
            .find(|car| {
                car.model_type == spawn.car_type
                    && match (&car.model, &kit.model) {
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        (None, None) => true,
                        _ => false,
                    }
            })
            .map(|car| car.paint.topology());
        let build = CarBuild {
            id: spawn.id,
            model: kit.model,
            model_type: spawn.car_type,
            params: kit.params,
            paint,
            start_velocity: Vec3::ZERO,
        };
        let car = Car::new(&mut self.world.physics, index, spawn.pose, build);
        self.cars.insert(index, car);
        self.layout.cars.insert(index, spawn);
        self.world.ids.use_up(spawn.id.0);
    }

    /// Takes car `index` out of the world, the cars and the layout. `cars_changed` must
    /// follow.
    fn take_out(&mut self, index: usize) {
        let gone = self.cars.remove(index);
        gone.remove_from(&mut self.world.physics);
        self.layout.cars.remove(index);
    }

    /// Brings what depends on the list of cars up to date.
    fn cars_changed(&mut self) {
        for (index, car) in self.cars.iter_mut().enumerate() {
            car.index = index;
            // What they touched may be a car that is gone, or has moved.
            car.contacts.retain(|c| matches!(c.other, Other::Box(_)));
            car.quiet_cars = [u8::MAX; MAX_CARS];
        }
        self.rebuild_hulls();
        self.roster += 1;
    }

    /// Puts the scene back to its layout, with undamaged cars.
    pub fn reset(&mut self) {
        let builds = self.builds_for_layout();
        self.rebuild(builds);
    }

    /// The type of the driven car as built: that of the model, the car data, the hulls and
    /// the folds in use.
    pub fn car_type(&self) -> CarType {
        self.driven_car().car_type()
    }

    /// A type that the layout asks of a car that is not built for it yet (the editor
    /// changed it, or an undo step did). The owner of the car's assets then calls
    /// `switch_type` with those of that type.
    pub fn wanted_type(&self) -> Option<CarType> {
        self.layout
            .cars
            .iter()
            .zip(&self.cars)
            .find(|(spawn, car)| spawn.car_type != car.model_type)
            .map(|(spawn, _)| spawn.car_type)
    }

    /// Asks for car `id` to be of `car_type`: only the layout changes (see
    /// `wanted_type`), and the car gets the next number of that type.
    pub fn set_car_type(&mut self, id: CarId, car_type: CarType) {
        let number = self.layout.next_number(car_type, Some(id));
        if let Some(spawn) = self.layout.cars.iter_mut().find(|c| c.id == id)
            && spawn.car_type != car_type
        {
            spawn.car_type = car_type;
            spawn.number = number;
        }
    }

    /// Sets how Enter launches car `id`, within the editor's limits.
    pub fn set_launch(&mut self, id: CarId, launch: Launch) {
        if let Some(spawn) = self.layout.cars.iter_mut().find(|c| c.id == id) {
            spawn.launch = launch.limited();
        }
    }

    /// The loaded model in use by the driven car; `None` for the generated body.
    pub fn model_handle(&self) -> Option<Arc<CarModel>> {
        self.car().model.clone()
    }

    /// The loaded model of each car that has one, with its type.
    pub(crate) fn models(&self) -> impl Iterator<Item = (CarType, Arc<CarModel>)> + '_ {
        self.cars
            .iter()
            .filter_map(|car| Some((car.model_type, car.model.clone()?)))
    }

    /// Builds anew each car that the layout wants of the `wanted_type`, with that type's
    /// `model` (`None`: the generated body) and car data. Such a car is undamaged and at
    /// rest at its place in the layout; every other car keeps its damage and motion.
    pub fn switch_type(&mut self, model: Option<Arc<CarModel>>, params: CarParams) {
        let Some(car_type) = self.wanted_type() else {
            return;
        };
        self.set_kit(car_type, model, params);
        for index in 0..self.cars.len() {
            let spawn = self.layout.cars[index];
            if spawn.car_type == car_type && self.cars[index].model_type != car_type {
                self.take_out(index);
                self.insert_car(index, spawn);
            }
        }
        self.cars_changed();
    }

    /// How often the scene has been rebuilt by `reset` (also through R, Enter, loading a
    /// scene or the default scene), so that a listener can tell a restart.
    pub fn restarts(&self) -> u64 {
        self.restarts
    }

    /// The car data in use by the driven car.
    pub fn params(&self) -> &CarParams {
        &self.car().params
    }

    /// Changes the car data of the driven car while it runs, without repairing it.
    /// `params` must be values that `CarParams::from_json` accepts.
    ///
    /// At once: mass, engine, brakes, steering, suspension, tyres, hinge stretch and the
    /// bend of already damaged wheels. From the next crushing: damage zones, the loosen
    /// and break-off depths and the engine damage (power already lost stays lost). Parts
    /// that are already loose or off keep their mass until `reset`.
    pub fn set_params(&mut self, params: CarParams) {
        self.apply_params(self.driven_index(), params);
    }

    /// `set_params` for every car of `car_type`: the file of a type changed.
    pub fn set_type_params(&mut self, car_type: CarType, params: CarParams) {
        // Also for the cars of the type that are added later.
        if let Some(kit) = &mut self.kits[car_type.index()] {
            kit.params = params;
        }
        for index in 0..self.cars.len() {
            if self.cars[index].model_type == car_type {
                self.apply_params(index, params);
            }
        }
    }

    fn apply_params(&mut self, index: usize, params: CarParams) {
        let car = &mut self.cars[index];
        if let Some(kit) = &mut self.kits[car.model_type.index()] {
            kit.params = params;
        }
        if params == car.params {
            return;
        }
        if params.mass != car.params.mass {
            self.world.physics.bodies[car.car]
                .set_additional_mass_properties(mass_properties(&params.mass), true);
        }
        car.params = params;
        self.debris.set_capacity(params.breakage.max_pieces);
        car.vehicle.set_params(&params);
        car.apply_drive_damage();
        car.reported.0 = car.wheel_toe();
    }

    /// Forgets all editing: the default layout with one undamaged car, which is driven.
    pub fn restore_default(&mut self) {
        self.layout = Layout::default();
        for car in &mut self.cars {
            car.start_velocity = Vec3::ZERO;
        }
        self.reset();
        self.roster += 1;
    }

    /// Replaces the whole scene (loading a scene file): undamaged cars at rest, given as
    /// type, number, pose and launch in this order, of which `driven` (an index) is
    /// driven, and the obstacles given as kind, number and pose. All get new ids (never
    /// ones used before, so undo and redo can tell them apart). At most `MAX_CARS` cars
    /// and `MAX_OBSTACLES` obstacles are taken; without a car there is the default one. The
    /// world is built as `reset` builds it.
    pub fn load(
        &mut self,
        cars: impl IntoIterator<Item = (CarType, u32, Pose, Launch)>,
        driven: usize,
        obstacles: impl IntoIterator<Item = (ObstacleKind, u32, Pose)>,
    ) {
        let ids = &mut self.world.ids;
        let mut cars: Vec<CarSpawn> = cars
            .into_iter()
            .take(MAX_CARS)
            .map(|(car_type, number, pose, launch)| CarSpawn {
                id: CarId(ids.issue()),
                car_type,
                number,
                pose,
                launch: launch.limited(),
            })
            .collect();
        if cars.is_empty() {
            cars = Layout::default().cars;
        }
        let obstacles = obstacles
            .into_iter()
            .take(MAX_OBSTACLES)
            .map(|(kind, number, pose)| Obstacle {
                id: ObstacleId(ids.issue()),
                kind,
                number,
                pose,
            })
            .collect();
        self.layout = Layout {
            driven: cars.get(driven).unwrap_or(&cars[0]).id,
            cars,
            obstacles,
        };
        self.reset();
        self.roster += 1;
    }

    /// Where `reset` puts everything; the obstacles always stand there.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Moves car `id` to `pose` at rest, keeping its damage; hanging parts go with it.
    /// `reset` then puts it there too. Does nothing if there is no such car.
    pub fn place_car(&mut self, id: CarId, pose: Pose) {
        if let Some(index) = self.layout.index_of(id) {
            self.cars[index].place(&mut self.world.physics, pose);
            self.layout.cars[index].pose = pose;
        }
    }

    /// World pose of car `id`, if there is one.
    pub fn pose_of_car(&self, id: CarId) -> Option<Pose> {
        let car = self.cars.iter().find(|car| car.id == id)?;
        Some(car.pose(&self.world.physics))
    }

    /// Moves an obstacle; does nothing if there is none with this id.
    pub fn place_obstacle(&mut self, id: ObstacleId, pose: Pose) {
        if let Some(obstacle) = self.layout.obstacles.iter_mut().find(|o| o.id == id) {
            obstacle.pose = pose;
            self.world.place_prop(id.0, pose);
        }
    }

    /// Adds an obstacle at `pose`, keeping the car as it is; `None` if the layout already
    /// holds `MAX_OBSTACLES`.
    pub fn add_obstacle(&mut self, kind: ObstacleKind, pose: Pose) -> Option<ObstacleId> {
        if self.layout.obstacles.len() >= MAX_OBSTACLES {
            return None;
        }
        let id = ObstacleId(self.world.ids.issue());
        let same_kind = self.layout.obstacles.iter().filter(|o| o.kind == kind);
        let number = same_kind.map(|o| o.number).max().unwrap_or(0) + 1;
        self.layout.obstacles.push(Obstacle {
            id,
            kind,
            number,
            pose,
        });
        self.world.add_prop(id.0, kind.shape().prop(), pose);
        Some(id)
    }

    /// Removes an obstacle, keeping the car as it is. Returns whether there was one.
    pub fn remove_obstacle(&mut self, id: ObstacleId) -> bool {
        let Some(index) = self.layout.obstacles.iter().position(|o| o.id == id) else {
            return false;
        };
        self.layout.obstacles.remove(index);
        self.world.remove_prop(id.0);
        // The boxes after it moved up one place.
        self.forget_box_contacts();
        true
    }

    /// Changes the scene to `layout` (undo and redo) without touching the damage of the
    /// cars that stay. A car is moved only if the layout has it somewhere else than the
    /// current one; a car the layout lacks is taken out, and one it has in addition is
    /// built undamaged. A change of type is left to `wanted_type`.
    pub fn set_layout(&mut self, layout: &Layout) {
        self.set_cars(layout);
        // The boxes may change places.
        self.forget_box_contacts();
        let mut index = 0;
        while index < self.layout.obstacles.len() {
            let id = self.layout.obstacles[index].id;
            if layout.obstacle(id).is_some() {
                index += 1;
            } else {
                self.remove_obstacle(id);
            }
        }
        // Bring the rest into the order of `layout`, which `reset` creates them in.
        for (index, &target) in layout.obstacles.iter().enumerate() {
            let found = self.layout.obstacles.iter().position(|o| o.id == target.id);
            if let Some(found) = found {
                let current = self.layout.obstacles.remove(found);
                self.layout.obstacles.insert(index, current);
                self.world.reorder_prop(target.id.0, index + 1);
                if current.pose != target.pose {
                    self.place_obstacle(target.id, target.pose);
                }
            } else {
                self.layout.obstacles.insert(index, target);
                let spec = target.kind.shape().prop();
                self.world
                    .insert_prop(index + 1, target.id.0, spec, target.pose);
            }
        }
    }

    /// The part of `set_layout` for the cars.
    fn set_cars(&mut self, layout: &Layout) {
        let wanted = &layout.cars[..layout.cars.len().min(MAX_CARS)];
        let mut changed = false;
        // Put in the new ones before taking out, so that there is always a car.
        for (index, &target) in wanted.iter().enumerate() {
            match self.layout.index_of(target.id) {
                Some(found) => {
                    if found != index {
                        let car = self.cars.remove(found);
                        let spawn = self.layout.cars.remove(found);
                        self.cars.insert(index, car);
                        self.layout.cars.insert(index, spawn);
                        changed = true;
                    }
                    if self.layout.cars[index].pose != target.pose {
                        self.cars[index].place(&mut self.world.physics, target.pose);
                    }
                    self.layout.cars[index] = target;
                }
                None => {
                    self.insert_car(index, target);
                    changed = true;
                }
            }
        }
        while self.cars.len() > wanted.len().max(1) {
            self.take_out(self.cars.len() - 1);
            changed = true;
        }
        self.layout.driven = layout.driven;
        if changed {
            self.cars_changed();
        }
    }

    /// Every car counts every static box as untouched for long (their order changed).
    fn forget_box_contacts(&mut self) {
        for car in &mut self.cars {
            car.quiet = [u8::MAX; 1 + MAX_OBSTACLES];
        }
    }

    /// Gives every car the velocity and spin of its launch in the layout, relative to its
    /// heading; a car without a launch is left as it is.
    pub fn launch_all(&mut self) {
        for (car, spawn) in self.cars.iter_mut().zip(&self.layout.cars) {
            let launch = spawn.launch;
            if launch.is_still() {
                continue;
            }
            let rotation = car.pose(&self.world.physics).rotation;
            let velocity = launch_velocity(launch.speed_kmh, launch.direction, rotation);
            car.launch_spinning(&mut self.world.physics, velocity, spin_rad(launch.spin_dps));
        }
    }

    /// Gives the driven car the velocity `velocity` without any spin.
    pub fn launch(&mut self, velocity: Vec3) {
        self.launch_spinning(velocity, Vec3::ZERO);
    }

    /// Gives the driven car the velocity `velocity` and the spin `spin` (rad/s about the
    /// car's own x, y and z axes: roll to the right, yaw to the left, pitch nose up).
    pub fn launch_spinning(&mut self, velocity: Vec3, spin: Vec3) {
        let driven = self.driven_index();
        self.cars[driven].launch_spinning(&mut self.world.physics, velocity, spin);
    }

    /// Runs one fixed step of `DT` with the driver holding `input`, which the driven car
    /// gets; every other car gets no input (it coasts, and is held by its handbrake once it
    /// is slower than `PARKED_SPEED`).
    ///
    /// The step runs in phases, each over the cars in their order: A, per car, the input,
    /// the wheels, the air and the velocities before the step; then the one physics step
    /// of the world; B, per car, the hinges of its parts and its contacts, with the static
    /// boxes and the other cars, and its crushing against the boxes; C, per pair of cars in
    /// the order of their indices, what they do to each other (`pair::crash`); D, per car,
    /// the end of a hit, the collision shapes, the damage systems, the bend of the parts,
    /// the paint, the impacts and the sparks; last the debris. With one car this is exactly
    /// the order of the single-car step, which the hash depends on.
    pub fn step(&mut self, input: CarInput) {
        let step_start = Instant::now();
        let driven = self.driven_index();
        let physics = &mut self.world.physics;
        for (index, car) in self.cars.iter_mut().enumerate() {
            let input = if index == driven {
                input
            } else {
                car.coast_input(physics)
            };
            car.begin_step(physics, input);
        }
        pair::look_ahead(&self.cars, physics);
        jam::find(&mut self.jams, &mut self.world, &self.cars);
        self.world.step(&jam::Hooks {
            jams: &self.jams,
            hulls: &self.hulls,
        });
        let crush_start = Instant::now();
        let (physics, props) = self.world.lend();
        for car in &mut self.cars {
            car.crush_on_boxes(physics, props, &self.hulls, &mut self.debris);
        }
        for second in 1..self.cars.len() {
            let (before, rest) = self.cars.split_at_mut(second);
            for first in before {
                pair::crash(first, &mut rest[0], physics, &mut self.debris);
            }
        }
        let crush_time = crush_start.elapsed();
        for car in &mut self.cars {
            car.finish_step(physics, props, &mut self.debris);
        }
        self.step_events.clear();
        for car in &self.cars {
            self.step_events.extend_from_slice(&car.step_events);
        }
        for car in &mut self.cars {
            let pose = car.pose(physics);
            car.vehicle.measure_shown(pose, physics);
        }
        self.move_debris();
        self.record_step(step_start.elapsed(), self.world.physics_time(), crush_time);
    }

    /// Adds the times of the step just run to the profile, if there is one, and clears
    /// those the cars gathered.
    fn record_step(&mut self, total: Duration, rapier: Duration, crushing: Duration) {
        let mut sum = CarTimes::default();
        let mut dented = false;
        for car in &mut self.cars {
            let times = std::mem::take(&mut car.times);
            sum.crumple += times.crumple;
            sum.bend += times.bend;
            sum.hulls += times.hulls;
            dented |= car.damage_version != car.carry.damage_version;
        }
        let Some(profile) = &mut self.profile else {
            return;
        };
        profile.record(Phase::Step, total);
        profile.record(Phase::Rapier, rapier);
        if dented {
            profile.record(Phase::Crushing, crushing);
        }
        profile.record_nonzero(Phase::Crumple, sum.crumple);
        profile.record_nonzero(Phase::LatticeBend, sum.bend);
        profile.record_nonzero(Phase::Hulls, sum.hulls);
    }

    /// Starts gathering phase times of the steps and resets (`--profile`).
    pub fn enable_profile(&mut self) {
        self.profile.get_or_insert_default();
    }

    /// The times gathered since `enable_profile`; gathering stops.
    pub fn take_profile(&mut self) -> Option<Box<Profile>> {
        self.profile.take()
    }

    fn move_debris(&mut self) {
        let nowhere = Pose {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        };
        let mut boxes = [(nowhere, Vec3::ZERO); MAX_OBSTACLES];
        // The ground is not among them: the debris has its own.
        let obstacles = &self.world.props()[1..];
        let count = obstacles.len().min(MAX_OBSTACLES);
        for (slot, prop) in boxes.iter_mut().zip(obstacles) {
            *slot = (prop.pose(), prop.half_extents());
        }
        self.debris.step(DT, &boxes[..count]);
    }

    /// The paint damage (looks only).
    pub fn paint(&self) -> &PaintDamage {
        self.driven_car().paint()
    }

    /// The windows and lamps.
    pub fn breakage(&self) -> &Breakage {
        self.driven_car().breakage()
    }

    /// The loose shards, chips and sparks.
    pub fn debris(&self) -> &Debris {
        &self.debris
    }

    /// Undamaged positions of the points of `body`.
    pub fn body_rest(&self) -> &[Vec3] {
        self.driven_car().body_rest()
    }

    /// The summary of a hit that has ended since the last call, of any car (the first
    /// car's first).
    pub fn take_hit_report(&mut self) -> Option<HitReport> {
        self.cars.iter_mut().find_map(|car| car.report.take())
    }

    /// The oldest event that has not been taken yet, of any car (the first car's first).
    pub fn take_event(&mut self) -> Option<CarEvent> {
        self.cars.iter_mut().find_map(|car| car.events.pop_front())
    }

    /// What happened to all cars in the last step (nothing before the first one), car by
    /// car; each event names its car.
    pub fn step_events(&self) -> &[SimEvent] {
        &self.step_events
    }

    /// The driving state after the last step.
    pub fn drive_status(&self) -> DriveStatus {
        self.car().drive_status(&self.world.physics)
    }

    /// The detachable parts, in `PartKind::ALL` order.
    pub fn detachable_parts(&self) -> &[Part; PART_COUNT] {
        self.driven_car().detachable_parts()
    }

    /// World pose of a part that is loose or off.
    pub fn part_pose(&self, part: &Part) -> Option<Pose> {
        self.driven_car().part_pose(part)
    }

    /// Share of the engine force that is left after crash damage.
    pub fn engine_power(&self) -> f32 {
        self.car().drive.power
    }

    /// Bent toe of each wheel as it steers, in radians, positive to the left.
    pub fn wheel_toe(&self) -> [f32; WHEEL_COUNT] {
        self.car().wheel_toe()
    }

    /// The loaded model, if the car uses one.
    pub fn model(&self) -> Option<&CarModel> {
        self.driven_car().model()
    }

    /// The body surface in the car frame, as currently dented.
    pub fn body(&self) -> &Surface {
        self.driven_car().body()
    }

    /// The points of `body` as they are drawn: with the whole-body bending.
    pub fn body_shown(&self) -> &[Vec3] {
        self.driven_car().body_shown()
    }

    /// The body as dented, without the buckling of the hood (see `body`).
    pub fn body_dented(&self) -> &[Vec3] {
        self.driven_car().body_dented()
    }

    /// Height of the crease of the buckled hood (m); 0 while it is flat.
    pub fn hood_height(&self) -> f32 {
        self.driven_car().hood_height()
    }

    /// Counts the changes of the body shape; 0 means undamaged.
    pub fn damage_version(&self) -> u64 {
        self.driven_car().damage_version()
    }

    /// Simulation time in seconds since the start or the last reset.
    pub fn time(&self) -> f32 {
        self.world.time()
    }

    pub fn car_pose(&self) -> Pose {
        self.driven_car().pose()
    }

    /// Linear and angular velocity of the car.
    pub fn car_velocity(&self) -> (Vec3, Vec3) {
        self.car().velocity(&self.world.physics)
    }

    /// World poses of the four wheels (local z is the axle).
    pub fn wheel_poses(&self) -> [Pose; WHEEL_COUNT] {
        self.driven_car().wheel_poses()
    }

    /// World poses of what stands still on each wheel: `wheel_poses` without the rolling.
    pub fn hub_poses(&self) -> [Pose; WHEEL_COUNT] {
        self.driven_car().hub_poses()
    }

    /// FNV-1a 64-bit hash of the state of the cars, one after the other in their order
    /// (see `Car::hash_state`). The static boxes do not move by themselves and are left
    /// out.
    pub fn state_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        for car in &self.cars {
            car.hash_state(&self.world.physics, &mut hasher);
        }
        hasher.finish()
    }
}

/// Read access to one car of the scene, with the physics world it is in, for drawing it.
/// `CarSim::cars` gives one per car; the accessors of `CarSim` that name no car are these
/// of the driven car.
#[derive(Clone, Copy)]
pub struct CarView<'a> {
    car: &'a Car,
    world: &'a PhysicsWorld,
}

impl<'a> CarView<'a> {
    /// The place of the car in `CarSim::cars`.
    pub fn index(self) -> usize {
        self.car.index
    }

    /// The driving state after the last step.
    pub fn drive_status(self) -> DriveStatus {
        self.car.drive_status(self.world)
    }

    /// Linear and angular velocity of the car.
    pub fn velocity(self) -> (Vec3, Vec3) {
        self.car.velocity(self.world)
    }

    /// The car's data in use.
    pub fn params(self) -> &'a CarParams {
        &self.car.params
    }

    /// The type of the car as built: that of the model, the car data, the hulls and the
    /// folds in use.
    pub fn car_type(self) -> CarType {
        self.car.model_type
    }

    /// The loaded model, if the car uses one.
    pub fn model(self) -> Option<&'a CarModel> {
        self.car.model.as_deref()
    }

    /// The body surface in the car frame, as currently dented.
    pub fn body(self) -> &'a Surface {
        &self.car.surface
    }

    /// Undamaged positions of the points of `body`.
    pub fn body_rest(self) -> &'a [Vec3] {
        &self.car.rest
    }

    /// The points of `body` as they are drawn: with the whole-body bending.
    pub fn body_shown(self) -> &'a [Vec3] {
        &self.car.shown
    }

    /// The body as dented, without the buckling of the hood (see `body`).
    pub fn body_dented(self) -> &'a [Vec3] {
        &self.car.dented
    }

    /// Height of the crease of the buckled hood (m); 0 while it is flat.
    pub fn hood_height(self) -> f32 {
        self.car.hood_height
    }

    /// Counts the changes of the body shape; 0 means undamaged.
    pub fn damage_version(self) -> u64 {
        self.car.damage_version
    }

    /// The bending of the whole body.
    pub(crate) fn lattice(self) -> &'a Lattice {
        &self.car.lattice
    }

    /// Counts the changes of the drawn points of parts that came loose or off.
    pub(crate) fn parts_version(self) -> u64 {
        self.car.detachable.version()
    }

    /// The folded ridges of the sides, for drawing their sharp edges.
    pub(crate) fn side_ridges(self) -> impl Iterator<Item = Ridge> + 'a {
        self.car.creases.side_ridges()
    }

    /// The windows and lamps.
    pub fn breakage(self) -> &'a Breakage {
        &self.car.breakage
    }

    /// The paint damage (looks only).
    pub fn paint(self) -> &'a PaintDamage {
        &self.car.paint
    }

    /// The detachable parts, in `PartKind::ALL` order.
    pub fn detachable_parts(self) -> &'a [Part; PART_COUNT] {
        self.car.detachable.all()
    }

    /// World pose of a part that is loose or off.
    pub fn part_pose(self, part: &Part) -> Option<Pose> {
        part.pose(self.world)
    }

    /// World pose of the car's body.
    pub fn pose(self) -> Pose {
        self.car.pose(self.world)
    }

    /// World poses of the four wheels (local z is the axle).
    pub fn wheel_poses(self) -> [Pose; WHEEL_COUNT] {
        self.car.vehicle.wheel_poses(self.pose())
    }

    /// World poses of what stands still on each wheel: `wheel_poses` without the rolling.
    pub fn hub_poses(self) -> [Pose; WHEEL_COUNT] {
        self.car.vehicle.hub_poses(self.pose())
    }

    /// Push of each wheel's bump stop in the last step (N s), 0 without one.
    pub fn bump_stop_impulses(self) -> [f32; WHEEL_COUNT] {
        self.car.vehicle.bump_stop_impulses()
    }
}

impl Car {
    /// A car at `pose` moving at `start_velocity`, added to `world` in a fixed order (part
    /// of the run): its body, its collision parts, then its four wheel cylinders.
    fn new(world: &mut PhysicsWorld, index: usize, pose: Pose, build: CarBuild) -> Self {
        let CarBuild {
            id,
            model,
            model_type,
            params,
            paint,
            start_velocity,
        } = build;
        // All mass belongs to the body, so reshaping a part changes no handling.
        let mut body = RigidBodyBuilder::dynamic()
            .translation(to_rapier(pose.position))
            .linvel(to_rapier(start_velocity))
            .additional_mass_properties(mass_properties(&params.mass))
            .ccd_enabled(true)
            .can_sleep(false)
            .build();
        body.set_rotation(to_rapier_rotation(pose.rotation), false);
        let car = world.insert_body(body);
        let profile = match model {
            Some(_) => model_type.profile(),
            None => &car_body::GENERATED,
        };
        let parts = car_body::collision_parts(profile)
            .into_iter()
            .map(|part| {
                let shape = hull(&part.points).expect("an undamaged part has a volume");
                let collider = ColliderBuilder::new(shape)
                    .density(0.0)
                    .friction(FRICTION)
                    .restitution(0.0)
                    .restitution_combine_rule(CoefficientCombineRule::Min)
                    // Not the default of every group: free parts must not meet the car.
                    .collision_groups(InteractionGroups::new(
                        Group::GROUP_1,
                        Group::ALL,
                        InteractionTestMode::And,
                    ));
                CollisionPart {
                    collider: world.insert_collider(collider, Some(car)),
                    section: part.section,
                    rest: part.points.clone(),
                    bend: vec![Vec3::ZERO; part.points.len()],
                    shape_points: part.points.clone(),
                    dented: false,
                    points: part.points,
                    used: [0.0; 6],
                }
            })
            .collect();
        let wheel_shapes = std::array::from_fn(|_| {
            let collider = ColliderBuilder::cylinder(WHEEL_WIDTH * 0.5, WHEEL_RADIUS)
                .friction(0.7)
                .restitution(0.0)
                .collision_groups(InteractionGroups::new(
                    WHEEL_GROUP,
                    PART_GROUP,
                    InteractionTestMode::And,
                ));
            world
                .insert(RigidBodyBuilder::kinematic_position_based(), collider)
                .0
        });
        let (surface, paint) = match &model {
            Some(model) => {
                let body = model.creased(model_type);
                (body.surface.clone(), Some(Arc::clone(&body.paint)))
            }
            None => (car_body::surface(), paint),
        };
        let hood_points: Vec<usize> = (0..)
            .zip(surface.interior_points())
            .filter(|&(_, part)| part == Some(PartKind::Hood))
            .map(|(i, _)| i)
            .collect();
        let hood = HoodFold::new(&hood_points, &surface.points);
        let creases = match model {
            Some(_) => Creases::new(&surface, model_type.folds(), model_type.side_bands()),
            None => Creases::default(),
        };
        let detachable = Parts::new(&surface);
        let breakage = Breakage::new(&surface);
        let paint = PaintDamage::new(&surface, paint);
        let built = Self {
            id,
            index,
            breakage,
            paint,
            hits: 0,
            chips: 0.0,
            times: CarTimes::default(),
            params,
            car,
            vehicle: Vehicle::new(car, &params),
            parts,
            wheel_shapes,
            rest: surface.points.clone(),
            dented: surface.points.clone(),
            hood,
            creases,
            hood_height: 0.0,
            lattice: Lattice::new(&surface.points),
            hull_bend: Lattice::new(&surface.points),
            shown: surface.points.clone(),
            surface,
            model,
            model_type,
            damage_version: 0,
            contacts: Vec::with_capacity(128),
            car_points: Vec::with_capacity(128),
            hit: None,
            felt: 0.0,
            report: None,
            detachable,
            drive: DriveDamage::default(),
            reported: ([0.0; WHEEL_COUNT], 1.0),
            events: VecDeque::new(),
            step_events: Vec::with_capacity(16),
            quiet: [u8::MAX; 1 + MAX_OBSTACLES],
            quiet_cars: [u8::MAX; MAX_CARS],
            input: CarInput::default(),
            start_velocity,
            carry: StepCarry::default(),
        };
        built.move_wheel_shapes(world, true);
        built
    }

    /// Takes the car's bodies out of `world`: its body (with its collision parts and
    /// hinges), its wheel cylinders and the bodies of its parts that came loose.
    fn remove_from(&self, world: &mut PhysicsWorld) {
        for part in self.detachable.all() {
            if let Some(body) = part.body() {
                world.remove_body(body);
            }
        }
        for &wheel in &self.wheel_shapes {
            world.remove_body(wheel);
        }
        world.remove_body(self.car);
    }

    /// The input of a car that nobody drives: none, but the handbrake once the car is slow,
    /// so that a light push leaves it parked.
    fn coast_input(&self, world: &PhysicsWorld) -> CarInput {
        CarInput {
            handbrake: self.velocity(world).0.length() < PARKED_SPEED,
            ..CarInput::default()
        }
    }

    /// Passes the engine and wheel damage on to the vehicle.
    fn apply_drive_damage(&mut self) {
        let damage = &self.params.driving_damage;
        self.vehicle
            .set_damage(self.drive.drive_share(damage), self.drive.wheels(damage));
    }

    /// Moves the car to `pose` at rest, keeping its damage; hanging parts go with it.
    fn place(&mut self, world: &mut PhysicsWorld, pose: Pose) {
        let old = self.pose(world);
        self.detachable.move_hanging(world, old, pose);
        let body = &mut world.bodies[self.car];
        body.set_translation(to_rapier(pose.position), true);
        body.set_rotation(to_rapier_rotation(pose.rotation), true);
        body.set_linvel(RapierVec3::ZERO, true);
        body.set_angvel(RapierVec3::ZERO, true);
        self.start_velocity = Vec3::ZERO;
        self.vehicle.roll_along();
        self.move_wheel_shapes(world, true);
        // A hit cannot go on from somewhere else.
        if let Some((report, _)) = self.hit.take() {
            self.report = Some(report);
            self.report_drive_damage();
        }
    }

    /// Gives the car the velocity `velocity` and the spin `spin` (rad/s about the car's
    /// own x, y and z axes).
    fn launch_spinning(&mut self, world: &mut PhysicsWorld, velocity: Vec3, spin: Vec3) {
        let rotation = self.pose(world).rotation;
        let body = &mut world.bodies[self.car];
        body.set_linvel(to_rapier(velocity), true);
        body.set_angvel(to_rapier(rotation * spin), true);
        self.vehicle.roll_along();
    }

    /// Phase A of the step (`CarSim::step`): takes the driver's `input`, drives the wheels,
    /// moves their cylinders, applies the air and keeps the velocities before the physics
    /// step.
    fn begin_step(&mut self, world: &mut PhysicsWorld, input: CarInput) {
        self.step_events.clear();
        self.input = input;
        self.vehicle.update(input, world, &self.params);
        self.move_wheel_shapes(world, false);
        self.apply_air(world);
        let body = &world.bodies[self.car];
        self.carry = StepCarry {
            linear: from_rapier(body.linvel()),
            // Read only, for the impact events.
            angular: from_rapier(body.angvel()),
            centre: from_rapier(body.center_of_mass()),
            damage_version: self.damage_version,
            crushed: false,
        };
    }

    /// Phase B of the step, after the physics step: the hinges of the detachable parts,
    /// then the contacts with the static boxes and the other cars (`hulls` are the
    /// collision parts of all cars) and the crushing against the boxes.
    fn crush_on_boxes(
        &mut self,
        world: &mut PhysicsWorld,
        props: &[Prop],
        hulls: &[(ColliderHandle, usize, usize)],
        debris: &mut Debris,
    ) {
        let (events, step_events) = (&mut self.events, &mut self.step_events);
        let (car, position) = (
            self.index,
            from_rapier(world.bodies[self.car].translation()),
        );
        self.detachable
            .check_hinges(world, self.car, &self.params.parts, |kind, state| {
                events.push_back(CarEvent::Part(kind, state));
                step_events.push(SimEvent::Part {
                    car,
                    kind,
                    state,
                    position,
                });
            });
        let velocity_before = self.carry.linear;
        self.carry.crushed = self.crush(world, props, hulls, debris, velocity_before);
    }

    /// Phase D of the step, after the contacts between cars: ends a hit, reshapes the
    /// collision parts, passes new damage on, and updates the paint, the impact events and
    /// the sparks.
    fn finish_step(&mut self, world: &mut PhysicsWorld, props: &[Prop], debris: &mut Debris) {
        let StepCarry {
            linear: velocity_before,
            angular: spin_before,
            centre: centre_before,
            damage_version: version,
            crushed,
        } = self.carry;
        self.end_hit(crushed);
        // Before the parts get bodies of their own: the order in which colliders change
        // is part of the run.
        self.shape_hulls(world);
        if self.damage_version != version {
            self.damage_systems(world);
        }
        self.detachable.bend(world, &self.lattice, &self.rest);
        self.paint.parts_changed(self.detachable.all());
        self.wear_paint(world, props, velocity_before, spin_before);
        self.detect_impacts(props.len(), velocity_before, spin_before, centre_before);
        self.scrape_sparks(world, debris);
    }

    /// Gives the collision parts their dented and bent shapes, where either has changed.
    /// The bend comes in over several steps: a shape that grew into an obstacle at once
    /// would be thrown out of it.
    fn shape_hulls(&mut self, world: &mut PhysicsWorld) {
        let start = Instant::now();
        let mut reshaped = false;
        let bent = self.hull_bend.follow(&self.lattice, HULL_BEND_SPEED * DT);
        for part in &mut self.parts {
            let moved = bent
                && part.rest.iter().zip(&part.bend).any(|(&rest, &given)| {
                    self.hull_bend.offset(rest).distance(given) > HULL_BEND_STEP_M
                });
            if !(moved || part.dented) {
                continue;
            }
            part.dented = false;
            reshaped = true;
            for (((out, given), &point), &rest) in part
                .shape_points
                .iter_mut()
                .zip(&mut part.bend)
                .zip(&part.points)
                .zip(&part.rest)
            {
                *given = self.hull_bend.offset(rest);
                *out = point + *given;
            }
            // A hull that cannot be built keeps its previous shape.
            if let (Some(shape), Some(collider)) = (
                hull(&part.shape_points),
                world.colliders.get_mut(part.collider),
            ) {
                collider.set_shape(shape);
            }
        }
        if reshaped {
            self.times.hulls += start.elapsed();
        }
    }

    /// Air drag for one step and, in flight, the moment that turns the car's leading end
    /// towards its direction of travel (`AirParams`). Flight: no wheel on the ground and no
    /// body part touching anything in the last step.
    fn apply_air(&self, world: &mut PhysicsWorld) {
        let air = self.params.air;
        let flying = self.vehicle.wheels_on_ground() == 0 && self.contacts.is_empty();
        let body = &mut world.bodies[self.car];
        let rotation = Quat::from_array(body.rotation().to_array());
        let velocity = from_rapier(body.linvel());
        let local = rotation.inverse() * velocity;
        let areas = Vec3::new(
            air.drag_area_front_m2,
            air.drag_area_top_m2,
            air.drag_area_side_m2,
        );
        // Never more than stops the motion along an axis in one step, so any air stays stable.
        let stop = local.abs() * body.mass();
        let drag = (0.5 * air.density_kgpm3 * areas * local * local * DT).min(stop);
        let impulse = -drag * local.signum();
        body.apply_impulse(to_rapier(rotation * impulse), true);
        let speed = velocity.length();
        if !flying || speed < 1.0 {
            return;
        }
        let travel = velocity / speed;
        let nose = rotation * Vec3::X;
        // The end that leads: a car flying backwards turns its tail down.
        let leading = if nose.dot(travel) >= 0.0 { nose } else { -nose };
        let turn = leading.cross(travel) * (air.flight_turn_nms2pm2 * speed * speed);
        // Damp pitch and yaw only; roll is left to the drag-free air.
        let spin = from_rapier(body.angvel());
        let along = nose * spin.dot(nose);
        let damping = -(spin - along) * (air.flight_damping_nmspm * speed);
        body.apply_torque_impulse(to_rapier((turn + damping) * DT), true);
    }

    /// Moves each wheel's cylinder to where the wheel will be at the end of the coming step
    /// (the car moving on at its present velocity): its height on the suspension, steering
    /// and camber. With `teleport` it is put there now, without a sweep that would hit what
    /// lies between. A cylinder's axis is its y, a wheel's z.
    fn move_wheel_shapes(&self, world: &mut PhysicsWorld, teleport: bool) {
        let body = &world.bodies[self.car];
        let mut car = self.pose(world);
        if !teleport {
            let spin = from_rapier(body.angvel()) * DT;
            let centre = from_rapier(body.center_of_mass());
            let turn = Quat::from_scaled_axis(spin);
            car.position =
                centre + from_rapier(body.linvel()) * DT + turn * (car.position - centre);
            car.rotation = (turn * car.rotation).normalize();
        }
        let hubs = self.vehicle.simulated_hub_poses(car);
        let upright = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        for (hub, &handle) in hubs.iter().zip(&self.wheel_shapes) {
            let Some(wheel) = world.bodies.get_mut(handle) else {
                continue;
            };
            let pose = RapierPose::from_parts(
                to_rapier(hub.position),
                to_rapier_rotation((hub.rotation * upright).normalize()),
            );
            if teleport {
                wheel.set_position(pose, true);
            } else {
                wheel.set_next_kinematic_position(pose);
            }
        }
    }

    /// Queues an impact for each of the first `box_count` static boxes that the body
    /// pushes against again after `IMPACT_GAP_STEPS` steps without; `linear`, `angular` and
    /// `centre` are the car's velocities and centre of mass before the step.
    fn detect_impacts(&mut self, box_count: usize, linear: Vec3, angular: Vec3, centre: Vec3) {
        let count = box_count.min(self.quiet.len());
        for (index, quiet) in self.quiet.iter_mut().enumerate().take(count) {
            let (mut total, mut point, mut normal, mut speed) = (0.0, Vec3::ZERO, Vec3::ZERO, 0.0);
            for c in contacts_of(&self.contacts, index).filter(|c| c.impulse > 0.0) {
                total += c.impulse;
                point += c.world_point * c.impulse;
                normal += c.normal * c.impulse;
                let velocity = linear + angular.cross(c.world_point - centre);
                speed = f32::max(speed, velocity.dot(c.normal));
            }
            if total <= 0.0 {
                *quiet = quiet.saturating_add(1);
                continue;
            }
            if *quiet >= IMPACT_GAP_STEPS && speed >= IMPACT_MIN_SPEED {
                self.step_events.push(SimEvent::Impact {
                    car: self.index,
                    other_car: None,
                    position: point / total,
                    normal: normal.normalize_or_zero(),
                    speed,
                    impulse: total,
                    ground: index == 0,
                });
            }
            *quiet = 0;
        }
    }

    /// Sparks where the body slides along the ground or an obstacle.
    fn scrape_sparks(&self, world: &PhysicsWorld, debris: &mut Debris) {
        let settings = self.params.breakage;
        let body = &world.bodies[self.car];
        let linear = from_rapier(body.linvel());
        let angular = from_rapier(body.angvel());
        let centre = from_rapier(body.center_of_mass());
        let mut left = settings.sparks_per_step;
        for c in &self.contacts {
            if left == 0 {
                break;
            }
            if c.impulse <= 0.0 {
                continue;
            }
            let velocity = linear + angular.cross(c.world_point - centre);
            let along = velocity - c.normal * velocity.dot(c.normal);
            if along.length() < settings.spark_scrape_speed_mps {
                continue;
            }
            let scatter = debris.rng.cube() * 1.5 - c.normal * debris.rng.range(0.5, 2.0);
            let share = debris.rng.range(0.3, 0.8);
            debris.spark(c.world_point, along * share + scatter);
            left -= 1;
        }
    }

    /// Wears the paint where the body, or a part that came off, presses or slides against
    /// the ground or an obstacle (`PaintDamage`). `linear` and `angular` are the car's
    /// velocities before the step. Looks only: nothing here changes the physics.
    fn wear_paint(&mut self, world: &PhysicsWorld, props: &[Prop], linear: Vec3, angular: Vec3) {
        let pose = self.pose(world);
        let into_car = pose.rotation.inverse();
        let body = &world.bodies[self.car];
        let centre = into_car * (from_rapier(body.center_of_mass()) - pose.position);
        let (linear, angular) = (into_car * linear, into_car * angular);
        let detached = PaintDamage::detached(self.detachable.all());
        for (obstacle, prop) in props.iter().enumerate() {
            let (mut normal, mut carried, mut count) = (Vec3::ZERO, Vec3::ZERO, 0_u32);
            for c in contacts_of(&self.contacts, obstacle).filter(|c| c.impulse > 0.0) {
                normal += c.normal * c.impulse;
                // The damage works on the unbent body, as in `crush_against`.
                carried += c.car_point - self.hull_bend.unbend(c.car_point);
                count += 1;
            }
            let normal = into_car * normal.normalize_or_zero();
            if count == 0 || normal == Vec3::ZERO {
                continue;
            }
            let carried = carried / count as f32;
            let block = prop.pose();
            let rub = Rub {
                shape: ObstacleShape::new(
                    into_car * (block.position - pose.position) - carried,
                    into_car * block.rotation,
                    prop.half_extents(),
                ),
                normal,
                linear,
                angular,
                centre,
            };
            let at = contacts_of(&self.contacts, obstacle).map(|c| c.car_point);
            if rub.wears(rub.speeds(at)) {
                self.paint.rub_body(&rub, &self.surface.points, detached);
            }
        }
        for part in self.detachable.all() {
            if part.state() != PartState::Off {
                continue;
            }
            let Some(body) = part.body().and_then(|h| world.bodies.get(h)) else {
                continue;
            };
            let Some(&collider) = body.colliders().first() else {
                continue;
            };
            let position = from_rapier(body.translation());
            let into_part = Quat::from_array(body.rotation().to_array()).inverse();
            let centre = into_part * (from_rapier(body.center_of_mass()) - position);
            let linear = into_part * from_rapier(body.linvel());
            let angular = into_part * from_rapier(body.angvel());
            for pair in world.contact_pairs_with(collider) {
                let part_first = pair.collider1 == collider;
                let other = if part_first {
                    pair.collider2
                } else {
                    pair.collider1
                };
                let Some(prop) = props.iter().find(|prop| prop.collider() == other) else {
                    continue;
                };
                let mut normal = Vec3::ZERO;
                for manifold in pair.solver_manifolds() {
                    let pushed: f32 = manifold
                        .points
                        .iter()
                        .map(|p| p.data.impulse.max(0.0))
                        .sum();
                    let towards = from_rapier(manifold.data.normal) * pushed;
                    normal += if part_first { towards } else { -towards };
                }
                let normal = into_part * normal.normalize_or_zero();
                if normal == Vec3::ZERO {
                    continue;
                }
                let block = prop.pose();
                let rub = Rub {
                    shape: ObstacleShape::new(
                        into_part * (block.position - position),
                        into_part * block.rotation,
                        prop.half_extents(),
                    ),
                    normal,
                    linear,
                    angular,
                    centre,
                };
                let at = pair
                    .solver_manifolds()
                    .iter()
                    .flat_map(|m| &m.points)
                    .map(|p| from_rapier(if part_first { p.local_p1 } else { p.local_p2 }));
                if rub.wears(rub.speeds(at)) {
                    self.paint.rub_part(part.kind(), &rub, part.drawn());
                }
            }
        }
    }

    /// Passes new dents on to the engine, the wheels and the detachable parts.
    fn damage_systems(&mut self, world: &mut PhysicsWorld) {
        let front = self
            .surface
            .points
            .iter()
            .zip(&self.rest)
            .filter(|(_, rest)| rest.x > CORE_MAX.x)
            .map(|(point, rest)| rest.x - point.x)
            .fold(0.0, f32::max);
        self.drive.front_crushed(front, &self.params.driving_damage);
        self.drive.frame_bent(&self.lattice);
        self.apply_drive_damage();
        let (events, step_events) = (&mut self.events, &mut self.step_events);
        let (car, position) = (
            self.index,
            from_rapier(world.bodies[self.car].translation()),
        );
        self.detachable.damage(
            world,
            self.car,
            &self.surface,
            (&self.dented, &self.rest),
            &self.params.parts,
            |kind, state| {
                events.push_back(CarEvent::Part(kind, state));
                step_events.push(SimEvent::Part {
                    car,
                    kind,
                    state,
                    position,
                });
            },
        );
    }

    /// Queues what a finished hit did to the driving.
    fn report_drive_damage(&mut self) {
        let toe = self.wheel_toe();
        for (wheel, (&now, before)) in toe.iter().zip(self.reported.0).enumerate() {
            if now != before {
                self.events
                    .push_back(CarEvent::WheelBent { wheel, toe: now });
            }
        }
        if self.drive.power < self.reported.1 {
            self.events
                .push_back(CarEvent::EnginePower(self.drive.power));
        }
        self.reported = (toe, self.drive.power);
    }

    /// Collects the contacts of the last step between the car and the static boxes and
    /// the collision parts of other cars (`hulls`: collider, car, part, of all cars).
    fn collect_contacts(
        &mut self,
        world: &PhysicsWorld,
        props: &[Prop],
        hulls: &[(ColliderHandle, usize, usize)],
    ) {
        self.contacts.clear();
        let pose = self.pose(world);
        let centre = from_rapier(world.bodies[self.car].local_center_of_mass());
        for (part, collision) in self.parts.iter().enumerate() {
            for pair in world.contact_pairs_with(collision.collider) {
                let car_first = pair.collider1 == collision.collider;
                let other = if car_first {
                    pair.collider2
                } else {
                    pair.collider1
                };
                let found = props.iter().position(|prop| prop.collider() == other);
                let (target, box_pose) = match found {
                    Some(at) => (Other::Box(at), Some(props[at].pose())),
                    // Another car's collision part; anything else is not recorded.
                    None => match hulls
                        .iter()
                        .find(|&&(h, car, _)| h == other && car != self.index)
                    {
                        Some(&(_, car, part)) => (Other::Car { car, part }, None),
                        None => continue,
                    },
                };
                for manifold in pair.solver_manifolds() {
                    if manifold.points.iter().all(|p| p.data.impulse <= 0.0) {
                        continue;
                    }
                    let normal = from_rapier(manifold.data.normal);
                    for (index, point) in manifold.points.iter().enumerate() {
                        // A point that the solver did not take up in this step still
                        // carries the impulse of an earlier one.
                        let solved = manifold
                            .data
                            .solver_contacts
                            .iter()
                            .find(|c| c.contact_indices()[0] as usize == index);
                        let impulse = solved.map_or(0.0, |_| point.data.impulse);
                        let (mine, theirs) = if car_first {
                            (point.local_p1, point.local_p2)
                        } else {
                            (point.local_p2, point.local_p1)
                        };
                        let (mut mine, mut theirs) = (from_rapier(mine), from_rapier(theirs));
                        if let (Other::Box(0), Some(c)) = (target, solved) {
                            // The ground's contacts are put right before they are solved.
                            let (on_car, on_ground) = solved_on_ground(c, car_first, centre);
                            (mine, theirs) = (on_car, on_ground - props[0].pose().position);
                        }
                        let world_point = match box_pose {
                            Some(at) => at.position + at.rotation * theirs,
                            // On the other car the same place as on this one.
                            None => pose.position + pose.rotation * mine,
                        };
                        self.contacts.push(Contact {
                            other: target,
                            part,
                            car_point: mine,
                            world_point,
                            other_point: theirs,
                            normal: if car_first { normal } else { -normal },
                            impulse: impulse.max(0.0),
                            grip: manifold.data.friction,
                            friction: Vec3::ZERO,
                        });
                    }
                }
            }
        }
        let body = &world.bodies[self.car];
        let fallen = from_rapier(world.gravity) * DT;
        let change = from_rapier(body.linvel()) - self.carry.linear - fallen;
        friction::share_out(&mut self.contacts, change * body.mass());
    }

    /// Lets the structure give way where the last step's impulses against the static boxes
    /// exceeded it. Returns whether anything was crushed. Contacts with other cars are
    /// collected too, for `pair::crash`.
    fn crush(
        &mut self,
        world: &mut PhysicsWorld,
        props: &[Prop],
        hulls: &[(ColliderHandle, usize, usize)],
        debris: &mut Debris,
        velocity_before: Vec3,
    ) -> bool {
        self.collect_contacts(world, props, hulls);
        let mut crushed = false;
        for obstacle in 0..props.len() {
            crushed |= self.crush_against(world, props, debris, obstacle, velocity_before);
        }
        crushed
    }

    /// Counts a step without crushing (`crushed` false) towards the end of the hit in
    /// progress, and ends it after `HIT_END_STEPS` of them.
    fn end_hit(&mut self, crushed: bool) {
        if !crushed && let Some((report, idle)) = &mut self.hit {
            *idle += 1;
            if *idle >= HIT_END_STEPS {
                self.report = Some(*report);
                self.hit = None;
                self.report_drive_damage();
            }
        }
    }

    /// Returns whether the contacts with one static box crushed anything.
    fn crush_against(
        &mut self,
        world: &mut PhysicsWorld,
        props: &[Prop],
        debris: &mut Debris,
        obstacle: usize,
        velocity_before: Vec3,
    ) -> bool {
        let contacts = || contacts_of(&self.contacts, obstacle);
        let total: f32 = contacts().map(|c| c.impulse).sum();
        let normal = contacts()
            .map(|c| c.normal * c.impulse)
            .sum::<Vec3>()
            .normalize_or_zero();
        if total <= 0.0 || normal == Vec3::ZERO {
            return false;
        }
        let rotation = self.pose(world).rotation;
        let Some(resistance) = self.resistance(rotation, Against::Box(obstacle), normal) else {
            return false;
        };
        let capacity = resistance.capacity;
        if capacity < MIN_DENT {
            return false;
        }
        let excess = resistance.softness * (total - resistance.threshold);
        if excess <= 0.0 {
            return false;
        }

        // Hand the excess back to the car, but never more than would carry it further
        // than the structure can still give (a very fast car would tunnel).
        let body = &mut world.bodies[self.car];
        let closing = from_rapier(body.linvel()).dot(normal);
        let excess = excess.min(self.params.mass.mass_kg * (capacity / DT - closing).max(0.0));
        let share = excess / total;
        let linear_before = body.linvel();
        for c in contacts_of(&self.contacts, obstacle) {
            // What stays of the push bears less friction. What brakes the car along the push
            // is left to it, so how deep it goes in does not depend on that.
            let friction = friction::excess(c, 1.0 - share).reject_from_normalized(normal)
                + normal * (friction::against_push(c, normal) * share);
            body.apply_impulse_at_point(
                to_rapier(c.normal * (c.impulse * share) - friction),
                to_rapier(c.world_point),
                true,
            );
        }
        // The step moved the car as if the whole impulse had acted; make up for that.
        let position = body.translation() + (body.linvel() - linear_before) * DT;
        body.set_translation(position, true);

        // Crush by as much as the car now reaches into the obstacle.
        let position = from_rapier(position);
        let depth = contacts_of(&self.contacts, obstacle)
            .map(|c| (position + rotation * c.car_point - c.world_point).dot(normal))
            .fold(0.0, f32::max)
            .min(capacity);
        if depth < MIN_DENT {
            return false;
        }
        // The first box is the ground, which leaves no imprint of its own.
        let block = (obstacle > 0).then(|| {
            let prop = &props[obstacle];
            let into_car = rotation.inverse();
            Block {
                centre: into_car * (prop.pose().position - position),
                rotation: into_car * prop.pose().rotation,
                half_extents: prop.half_extents(),
            }
        });
        let closing = velocity_before.dot(normal);
        let crush = Crush {
            against: Against::Box(obstacle),
            resistance,
            normal,
            depth,
            closing,
            felt: closing,
            velocity: velocity_before,
            block,
        };
        self.give_way(world, debris, &crush);
        true
    }

    /// How the car, turned by `rotation`, stands up to its contacts with `against`, which
    /// it is pressed into along `normal` (in the world). `None` without contacts.
    fn resistance(&self, rotation: Quat, against: Against, normal: Vec3) -> Option<Resistance> {
        let contacts = || contacts_with(&self.contacts, against);
        let strongest = contacts().max_by(|a, b| a.impulse.total_cmp(&b.impulse))?;
        let direction = (rotation.inverse() * normal).normalize();
        let face = face_of(direction);
        let used = contacts()
            .map(|c| self.parts[c.part].used[face])
            .fold(0.0, f32::max);
        let zones = &self.params.damage_zones;
        let section = self.parts[strongest.part].section;
        let (name, zone, capacity) = zone_for(zones, section, direction, used);
        let (low, high) = contacts().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(low, high), c| (low.min(c.car_point), high.max(c.car_point)),
        );
        let width = (high - low).max_element();
        let narrow = zones.narrow_contact_strength;
        let strength = narrow + (1.0 - narrow) * (width / zones.full_strength_width_m).min(1.0);
        Some(Resistance {
            direction,
            face,
            zone: name,
            radius: zone.radius_m,
            softness: zone.softness,
            threshold: zone.threshold_ns_per_step * strength,
            capacity,
        })
    }

    /// Dents the car by `crush`, with all that follows from it at once: the bend of the
    /// body, the wheel mountings, the folds, the paint, the glass, the chips and the report
    /// of the hit.
    fn give_way(&mut self, world: &PhysicsWorld, debris: &mut Debris, crush: &Crush) {
        let &Crush {
            against,
            resistance,
            normal,
            depth,
            closing,
            ..
        } = crush;
        let direction = resistance.direction;
        // The damage works on the unbent body: where the contacts are on it, and how far
        // the bend has carried that place (nothing while the car is straight).
        self.car_points.clear();
        let mut carried = Vec3::ZERO;
        for c in contacts_with(&self.contacts, against) {
            let unbent = self.hull_bend.unbend(c.car_point);
            carried += c.car_point - unbent;
            self.car_points.push(unbent);
        }
        carried /= self.car_points.len().max(1) as f32;
        let mut dent = Dent::new(direction, &self.car_points, depth, resistance.radius);
        if let Some(block) = crush.block {
            let shape = block.shape(carried);
            let start = Instant::now();
            self.lattice.hit(direction, depth, crush.felt, &shape);
            self.times.bend += start.elapsed();
            dent = dent.against(shape);
        }
        self.drive.hit(&dent);
        self.creases.hit(&self.car_points, direction, &self.rest);
        self.apply(dent, resistance.face);
        if self.hit.is_none() {
            self.hits += 1;
            self.felt = crush.felt;
        }
        let speed = self.felt;
        let detached = PaintDamage::detached(self.detachable.all());
        let shapes = (&self.surface.points[..], &self.dented[..], &self.rest[..]);
        self.paint.crushed(shapes, speed, detached);
        self.break_glass(world, debris, speed);
        self.throw_chips(world, debris, depth, speed, normal, crush.velocity);

        match &mut self.hit {
            Some((report, idle)) => {
                report.depth += depth;
                report.steps += 1;
                *idle = 0;
            }
            None => {
                let report = HitReport {
                    car: self.index,
                    other_car: match against {
                        Against::Box(_) => None,
                        Against::Car(car) => Some(car),
                    },
                    speed: closing,
                    zone: resistance.zone,
                    depth,
                    steps: 1,
                };
                self.hit = Some((report, 0));
            }
        }
    }

    /// Cracks and breaks the windows and lamps that the dent in progress reaches.
    fn break_glass(&mut self, world: &PhysicsWorld, debris: &mut Debris, speed: f32) {
        let pose = self.pose(world);
        let (velocity, _) = self.velocity(world);
        let parts = self.detachable.all();
        let surface = &self.surface;
        let shown = &self.shown;
        let step_events = &mut self.step_events;
        let car = self.index;
        let settings = self.params.breakage;
        let impact = Impact {
            contacts: &self.car_points,
            speed,
            hit: self.hits,
        };
        let gone = |kind: PartKind| parts[kind as usize].state() == PartState::Off;
        self.breakage.update(
            surface,
            &self.rest,
            &impact,
            &settings,
            gone,
            |pane: &Pane| {
                // Where the pane is: on the car, or on its hanging part.
                let hanging = pane.part.and_then(|kind| {
                    let part = &parts[kind as usize];
                    Some((part.pose(world)?, part.drawn()))
                });
                let (at, points) = hanging.unwrap_or((pose, shown));
                let corner = pane
                    .triangles
                    .first()
                    .and_then(|t| points.get(t[0] as usize));
                step_events.push(SimEvent::Pane {
                    car,
                    kind: pane.kind,
                    state: pane.state,
                    position: at.position + at.rotation * corner.copied().unwrap_or(Vec3::ZERO),
                });
                shed(debris, pane, at, points, velocity, &settings);
            },
        );
    }

    /// Throws chips of paint and plastic and sparks off the place of a dent.
    fn throw_chips(
        &mut self,
        world: &PhysicsWorld,
        debris: &mut Debris,
        depth: f32,
        speed: f32,
        normal: Vec3,
        velocity: Vec3,
    ) {
        let pose = self.pose(world);
        let settings = self.params.breakage;
        self.chips += depth * settings.body_pieces_per_m;
        let count = self.chips as u32;
        self.chips -= count as f32;
        let speed = speed.max(0.0);
        let sparks = if speed > settings.spark_scrape_speed_mps {
            settings.sparks_per_step
        } else {
            0
        };
        for i in 0..count + sparks {
            let rng = &mut debris.rng;
            let pick = (rng.unit() * self.car_points.len() as f32) as usize;
            let Some(&point) = self.car_points.get(pick) else {
                return;
            };
            let bent = point + self.hull_bend.offset(point);
            let position = pose.position + pose.rotation * bent + rng.cube() * 0.15;
            // Back off the obstacle and to all sides, with some of the car's speed.
            let thrown = velocity * rng.range(0.1, 0.6) - normal * speed * rng.range(0.0, 0.25)
                + rng.cube() * (1.0 + speed * 0.2)
                + Vec3::Y * rng.range(0.5, 3.0);
            if i >= count {
                debris.spark(position, thrown);
                continue;
            }
            let material = if rng.unit() < 0.55 {
                Material::Paint
            } else {
                Material::Plastic
            };
            // Mostly crumbs and a few larger pieces.
            let size = 0.03 + 0.14 * rng.unit().powi(3);
            debris.throw(material, position, thrown, size);
        }
    }

    /// Deforms the visible body and the collision parts.
    fn apply(&mut self, dent: Dent, face: usize) {
        let start = Instant::now();
        for (point, &rest) in self.dented.iter_mut().zip(&self.rest) {
            *point = dent.crumple(*point, rest);
        }
        dent.imprint(&mut self.dented);
        // Not dented by themselves: their own wrinkles could carry them through the
        // surface a few millimetres in front of them.
        for follower in &self.surface.followers {
            let mut moved = Vec3::ZERO;
            for (&anchor, &weight) in follower.anchors.iter().zip(&follower.weights) {
                let anchor = anchor as usize;
                moved += (self.dented[anchor] - self.rest[anchor]) * weight;
            }
            let point = follower.point as usize;
            self.dented[point] = self.rest[point] + moved;
        }
        self.times.crumple += start.elapsed();
        self.surface.points.copy_from_slice(&self.dented);
        self.creases
            .fold(&self.dented, &self.rest, &mut self.surface.points);
        self.hood_height = self.hood.height(&self.dented, &self.rest);
        self.hood.raise(self.hood_height, &mut self.surface.points);
        for part in &mut self.parts {
            let mut moved = 0.0_f32;
            for point in &mut part.points {
                let new = dent.push(*point);
                moved = moved.max(new.distance(*point));
                *point = new;
            }
            if moved < MIN_DENT {
                continue;
            }
            part.used[face] += moved;
            part.dented = true;
        }
        let start = Instant::now();
        self.lattice
            .bend(&self.surface.points, &self.rest, &mut self.shown);
        self.times.bend += start.elapsed();
        self.damage_version += 1;
    }

    /// The driving state after the last step.
    fn drive_status(&self, world: &PhysicsWorld) -> DriveStatus {
        let body = &world.bodies[self.car];
        let linear = from_rapier(body.linvel());
        let angular = from_rapier(body.angvel());
        let centre = from_rapier(body.center_of_mass());
        let heading = Quat::from_array(body.rotation().to_array()) * Vec3::X;
        let (mut scrape_speed, mut scrape_position) = (0.0, Vec3::ZERO);
        for c in self.contacts.iter().filter(|c| c.impulse > 0.0) {
            let velocity = linear + angular.cross(c.world_point - centre);
            let along = (velocity - c.normal * velocity.dot(c.normal)).length();
            if along > scrape_speed {
                (scrape_speed, scrape_position) = (along, c.world_point);
            }
        }
        let slide = self.vehicle.tyre_slide(world);
        DriveStatus {
            input: self.input,
            forward_speed: linear.dot(heading),
            engine_power: self.drive.power,
            wheels_on_ground: slide.on_ground,
            tyre_slide_speed: slide.speed,
            tyre_slide_position: slide.position,
            scrape_speed,
            scrape_position,
        }
    }

    /// Bent toe of each wheel as it steers, in radians, positive to the left.
    fn wheel_toe(&self) -> [f32; WHEEL_COUNT] {
        self.drive
            .wheels(&self.params.driving_damage)
            .map(|wheel| wheel.toe)
    }

    fn pose(&self, world: &PhysicsWorld) -> Pose {
        let body = &world.bodies[self.car];
        Pose {
            position: from_rapier(body.translation()),
            rotation: Quat::from_array(body.rotation().to_array()),
        }
    }

    /// Linear and angular velocity of the car.
    fn velocity(&self, world: &PhysicsWorld) -> (Vec3, Vec3) {
        let body = &world.bodies[self.car];
        (from_rapier(body.linvel()), from_rapier(body.angvel()))
    }

    /// Writes the car's state to `hasher` (FNV-1a 64-bit, `CarSim::state_hash`): the
    /// little-endian bytes of the f32 bits of position x, y, z, rotation x, y, z, w, linear
    /// and angular velocity x, y, z, then per wheel the suspension length, rolling angle and
    /// steering angle, then x, y, z of every body point in the car frame, then the wheel
    /// mountings and engine power, then per detachable part its state, position, rotation
    /// and velocities (zeros while attached), then the displacements of the lattice that
    /// bends the drawn body.
    fn hash_state(&self, world: &PhysicsWorld, hasher: &mut Fnv1a64) {
        let pose = self.pose(world);
        let (linear, angular) = self.velocity(world);
        for value in pose
            .position
            .to_array()
            .into_iter()
            .chain(pose.rotation.to_array())
            .chain(linear.to_array())
            .chain(angular.to_array())
            .chain(self.vehicle.wheel_state())
            .chain(self.surface.points.iter().flat_map(|p| p.to_array()))
            .chain(self.drive.state())
            .chain(self.detachable.state(world))
            .chain(self.lattice.state())
        {
            hasher.write(&value.to_bits().to_le_bytes());
        }
    }
}

/// The pieces of a pane that has just cracked or broken; the pane is at `pose`, its
/// points are `points` and the car moves at `velocity`.
fn shed(
    debris: &mut Debris,
    pane: &Pane,
    pose: Pose,
    points: &[Vec3],
    velocity: Vec3,
    settings: &BreakageParams,
) {
    let (material, count, size) = match (pane.kind, pane.state) {
        (_, PaneState::Intact) => return,
        (PaneKind::Window, state) => {
            let all = pane.area * settings.shards_per_m2;
            // A cracked pane loses a few crumbs only.
            let share = if state == PaneState::Broken {
                1.0
            } else {
                0.04
            };
            (Material::Glass, (all * share) as u32, 0.055)
        }
        (PaneKind::Headlight, _) => (Material::Headlight, settings.lamp_shards, 0.045),
        (PaneKind::TailLamp, _) => (Material::TailLamp, settings.lamp_shards, 0.045),
    };
    let corners = |triangle: [u32; 3]| triangle.map(|i| points[i as usize]);
    let area = |[a, b, c]: [Vec3; 3]| (b - a).cross(c - a).length() * 0.5;
    let total: f32 = pane.triangles.iter().map(|&t| area(corners(t))).sum();
    if total <= 0.0 || count == 0 {
        return;
    }
    // Evenly over the area: one piece each time the running area passes a step.
    let step = total / count as f32;
    let mut next = step * 0.5;
    let mut covered = 0.0;
    for &triangle in &pane.triangles {
        let [a, b, c] = corners(triangle);
        covered += area([a, b, c]);
        let out = pose.rotation * (b - a).cross(c - a).normalize_or_zero();
        while next < covered {
            next += step;
            let rng = &mut debris.rng;
            let (mut u, mut v) = (rng.unit(), rng.unit());
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let local = a + (b - a) * u + (c - a) * v;
            let position = pose.position + pose.rotation * local;
            let thrown =
                velocity * rng.range(0.3, 0.9) + out * rng.range(0.2, 2.5) + rng.cube() * 1.2;
            let size = size * rng.range(0.5, 1.5);
            debris.throw(material, position, thrown, size);
        }
    }
}

/// The fixed input of `--ticks <n> --headless-hash --car`, by tick: 1 s nothing, 6 s
/// throttle (the car crashes into the wall at about 60 km/h), 3 s brake / reverse, 2 s
/// throttle and left, 1 s throttle and right, 1 s handbrake with throttle and left, then
/// nothing.
pub fn scripted_input(tick: u64) -> CarInput {
    let none = CarInput::default();
    let throttle = CarInput {
        throttle: true,
        ..none
    };
    match tick {
        60..420 => throttle,
        420..600 => CarInput {
            reverse: true,
            ..none
        },
        600..720 => CarInput {
            left: true,
            ..throttle
        },
        720..780 => CarInput {
            right: true,
            ..throttle
        },
        780..840 => CarInput {
            left: true,
            handbrake: true,
            ..throttle
        },
        _ => none,
    }
}

/// The mass of the car body; the collision parts have none of their own.
fn mass_properties(mass: &MassParams) -> MassProperties {
    let centre_of_mass = RapierVec3::new(0.0, mass.centre_of_mass_height_m - CAR_REST_HEIGHT, 0.0);
    let inertia = Vec3::new(
        mass.inertia_roll_kgm2,
        mass.inertia_yaw_kgm2,
        mass.inertia_pitch_kgm2,
    );
    MassProperties::new(centre_of_mass, mass.mass_kg, to_rapier(inertia))
}

fn contacts_of(contacts: &[Contact], obstacle: usize) -> impl Iterator<Item = &Contact> {
    contacts_with(contacts, Against::Box(obstacle))
}

fn contacts_with(contacts: &[Contact], against: Against) -> impl Iterator<Item = &Contact> {
    contacts.iter().filter(move |c| match (c.other, against) {
        (Other::Box(a), Against::Box(b)) => a == b,
        (Other::Car { car, .. }, Against::Car(other)) => car == other,
        _ => false,
    })
}

/// The convex hull of points in the car frame.
fn hull(points: &[Vec3]) -> Option<SharedShape> {
    let mut converted = [RapierVec3::ZERO; 32];
    let converted = converted.get_mut(..points.len())?;
    for (out, &p) in converted.iter_mut().zip(points) {
        *out = to_rapier(p);
    }
    SharedShape::convex_hull(converted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::prelude::Rotation as RapierRotation;

    use crate::car_params::AirParams;
    use crate::panels::Panel;
    use crate::sheet::SheetTopology;

    /// The default scene with its car of `car_type` at `pose`.
    fn layout_with(car_type: CarType, pose: Pose) -> Layout {
        let mut layout = Layout::default();
        layout.cars[0].car_type = car_type;
        layout.cars[0].pose = pose;
        layout
    }

    const NONE: CarInput = CarInput {
        throttle: false,
        reverse: false,
        left: false,
        right: false,
        handbrake: false,
    };
    const THROTTLE: CarInput = CarInput {
        throttle: true,
        ..NONE
    };
    const REVERSE: CarInput = CarInput {
        reverse: true,
        ..NONE
    };

    fn run(sim: &mut CarSim, input: CarInput, ticks: u32) {
        for _ in 0..ticks {
            sim.step(input);
            let pose = sim.car_pose();
            assert!(pose.position.is_finite() && pose.rotation.is_finite());
            let (linear, angular) = sim.car_velocity();
            assert!(linear.is_finite() && angular.is_finite());
        }
    }

    /// Speed along the car's own front direction.
    fn forward_speed(sim: &CarSim) -> f32 {
        sim.car_velocity().0.dot(sim.car_pose().rotation * Vec3::X)
    }

    fn up(sim: &CarSim) -> Vec3 {
        sim.car_pose().rotation * Vec3::Y
    }

    /// A car that has settled on its suspension.
    fn settled() -> CarSim {
        let mut sim = CarSim::new();
        run(&mut sim, NONE, 180);
        sim
    }

    /// Checks that the car neither moves nor turns over one second. Positions are compared
    /// because the velocity read after a step is not zero for a car resting on its
    /// suspension: the wheel impulses come before the solver adds gravity.
    fn assert_still(sim: &mut CarSim) {
        let before = sim.car_pose();
        run(sim, CarInput::default(), 60);
        let after = sim.car_pose();
        let moved = after.position.distance(before.position);
        assert!(moved < 0.01, "moved {moved} m");
        assert!(after.rotation.angle_between(before.rotation) < 0.005);
    }

    /// Smallest world x among the body's points.
    fn min_body_x(sim: &CarSim) -> f32 {
        let pose = sim.car_pose();
        sim.body()
            .points
            .iter()
            .map(|&p| (pose.position + pose.rotation * p).x)
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn a_type_change_leaves_the_other_cars_as_they_are() {
        let mut sim = CarSim::new();
        let beside = Pose {
            position: Vec3::new(20.0, CAR_REST_HEIGHT, 20.0),
            rotation: Quat::IDENTITY,
        };
        sim.add_car(CarType::Sedan, beside).expect("room");
        sim.launch(Vec3::NEG_X * 10.0);
        for _ in 0..30 {
            sim.step(CarInput::default());
        }
        let driven = sim.car_pose();
        assert_ne!(driven.position, sim.layout().cars[0].pose.position);
        let restarts = sim.restarts();
        let id = sim.layout().cars[1].id;
        sim.set_car_type(id, CarType::Crossover);
        sim.switch_type(None, CarParams::default());
        assert_eq!(sim.wanted_type(), None);
        assert_eq!(
            sim.cars().nth(1).expect("car").car_type(),
            CarType::Crossover
        );
        assert_eq!(sim.car_pose(), driven);
        assert_eq!(sim.restarts(), restarts);
    }

    #[test]
    fn starts_at_rest_facing_the_wall() {
        let sim = CarSim::new();
        let pose = sim.car_pose();
        assert_eq!(pose.position, CAR_START);
        assert!((pose.rotation * Vec3::X - Vec3::NEG_X).length() < 1e-6);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
    }

    #[test]
    fn hubs_travel_and_steer_with_the_wheels_but_do_not_roll() {
        let mut sim = CarSim::new();
        run(&mut sim, NONE, 120);
        let input = CarInput {
            throttle: true,
            left: true,
            ..CarInput::default()
        };
        run(&mut sim, input, 90);
        let forward = sim.car_pose().rotation * Vec3::X;
        let up = sim.car_pose().rotation * Vec3::Y;
        let mut rolled = false;
        for (i, (hub, wheel)) in sim.hub_poses().iter().zip(sim.wheel_poses()).enumerate() {
            assert_eq!(hub.position, wheel.position);
            let turned = hub.rotation * Vec3::X;
            assert!((hub.rotation * Vec3::Y).dot(up) > 0.999, "wheel {i} rolled");
            // Only the front hubs steer.
            assert_eq!(turned.dot(forward) < 0.999, i < 2, "wheel {i}: {turned}");
            assert!((hub.rotation * Vec3::Z).distance(wheel.rotation * Vec3::Z) < 1e-5);
            rolled |= (wheel.rotation * Vec3::Y).dot(up) < 0.9;
        }
        assert!(rolled, "no wheel had turned");
    }

    #[test]
    fn settles_on_its_suspension_without_drifting() {
        let mut sim = CarSim::new();
        run(&mut sim, NONE, 900);
        assert_still(&mut sim);
        let pose = sim.car_pose();
        assert!(
            (pose.position.y - CAR_REST_HEIGHT).abs() < 0.03,
            "height {}",
            pose.position.y
        );
        let drift = (pose.position - CAR_START) * Vec3::new(1.0, 0.0, 1.0);
        assert!(drift.length() < 0.1, "drift {drift}");
        assert!(up(&sim).y > 0.9999);
        for wheel in sim.wheel_poses() {
            assert!(
                (wheel.position.y - crate::vehicle::WHEEL_RADIUS).abs() < 0.03,
                "wheel centre {}",
                wheel.position.y
            );
        }
    }

    #[test]
    fn throttle_passes_50_km_h_within_5_seconds() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 300);
        assert!(forward_speed(&sim) > 50.0 / 3.6, "{}", forward_speed(&sim));
        let pose = sim.car_pose();
        assert!(pose.position.x < CAR_START.x - 30.0, "{}", pose.position);
        assert!(pose.position.z.abs() < 0.5, "{}", pose.position);
    }

    #[test]
    fn steering_turns_the_expected_way() {
        // Facing -x, the driver's left is +z.
        for (left, sign) in [(true, 1.0), (false, -1.0)] {
            let mut sim = settled();
            run(&mut sim, THROTTLE, 90);
            let turn = CarInput {
                left,
                right: !left,
                ..THROTTLE
            };
            run(&mut sim, turn, 90);
            let pose = sim.car_pose();
            assert!(pose.position.z * sign > 0.5, "{}", pose.position);
            assert!((pose.rotation * Vec3::X).z * sign > 0.2);
            // The body leans to the outside of the turn and stays on its wheels.
            assert!(up(&sim).z * sign < -0.03, "up {}", up(&sim));
            assert!(up(&sim).y > 0.9);
        }
    }

    #[test]
    fn hard_turns_at_speed_do_not_roll_the_car_over() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        for i in 0..6 {
            let turn = CarInput {
                left: i % 2 == 0,
                right: i % 2 != 0,
                ..THROTTLE
            };
            for _ in 0..60 {
                run(&mut sim, turn, 1);
                assert!(up(&sim).y > 0.9, "up {}", up(&sim));
            }
        }
    }

    #[test]
    fn brakes_stop_the_car() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 180);
        let start = sim.car_pose().position;
        let fast = forward_speed(&sim);
        assert!(fast > 8.0, "{fast}");
        // Braking ends when the speed is low enough for reverse to take over.
        let mut ticks = 0;
        while forward_speed(&sim) > 0.5 {
            run(&mut sim, REVERSE, 1);
            ticks += 1;
            assert!(ticks < 180, "still {} m/s", forward_speed(&sim));
        }
        let distance = sim.car_pose().position.distance(start);
        assert!(distance < fast * fast / 8.0, "{distance} m from {fast} m/s");
        run(&mut sim, NONE, 300);
        assert_still(&mut sim);
    }

    #[test]
    fn handbrake_stops_the_car() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        let handbrake = CarInput {
            handbrake: true,
            ..NONE
        };
        run(&mut sim, handbrake, 300);
        assert!(forward_speed(&sim).abs() < 0.1, "{}", forward_speed(&sim));
    }

    #[test]
    fn reverse_drives_backwards_and_throttle_brakes_it() {
        let mut sim = settled();
        run(&mut sim, REVERSE, 180);
        let speed = forward_speed(&sim);
        assert!((-9.0..-3.0).contains(&speed), "{speed}");
        assert!(sim.car_pose().position.x > CAR_START.x + 4.0);
        run(&mut sim, THROTTLE, 120);
        assert!(forward_speed(&sim) > 0.0);
    }

    /// Runs `input` for 600 ticks; returns the smallest x any corner of the body reached
    /// (the wall face is at x = 0).
    fn deepest_x(sim: &mut CarSim, input: CarInput) -> f32 {
        let mut deepest = f32::MAX;
        for _ in 0..600 {
            run(sim, input, 1);
            deepest = deepest.min(min_body_x(sim));
        }
        deepest
    }

    #[test]
    fn driving_into_the_wall_does_not_pass_through() {
        let mut sim = CarSim::new();
        let deepest = deepest_x(&mut sim, THROTTLE);
        assert!(deepest < 0.1, "never reached the wall: {deepest}");
        assert!(deepest > -0.25, "sank into the wall: {deepest}");
        assert!(sim.car_pose().position.x > 0.0);
    }

    #[test]
    fn fast_car_does_not_tunnel_through_the_wall() {
        for speed in [30.0, 80.0, 150.0] {
            let mut sim = CarSim::with_start_velocity(Vec3::new(-speed, 0.0, 0.0));
            // No throttle: after the bounce a driven car would circle round the wall.
            let deepest = deepest_x(&mut sim, NONE);
            assert!(deepest < 0.1, "speed {speed}: never reached the wall");
            let x = sim.car_pose().position.x;
            assert!(x > 0.0, "speed {speed}: ended at x {x}");
        }
    }

    #[test]
    fn same_hash_twice_and_after_reset() {
        let drive = |sim: &mut CarSim| {
            for tick in 0..1000 {
                sim.step(scripted_input(tick));
            }
        };
        let mut a = CarSim::new();
        let mut b = CarSim::new();
        drive(&mut a);
        drive(&mut b);
        assert_eq!(a.state_hash(), b.state_hash());
        b.reset();
        assert_eq!(b.state_hash(), CarSim::new().state_hash());
        drive(&mut b);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    fn model() -> Arc<CarModel> {
        let model =
            crate::car_model::load(&crate::car_model::shipped(), CarType::Sedan).expect("loads");
        Arc::new(model)
    }

    #[test]
    fn cars_of_one_type_share_the_cut_body_and_the_paint_topology() {
        let shared = model();
        let mut sim = CarSim::with_model(Arc::clone(&shared));
        let pose = sim.layout().cars[0].pose;
        let beside = Pose {
            position: pose.position + Vec3::Z * 5.0,
            ..pose
        };
        sim.add_car_built(
            CarType::Sedan,
            beside,
            Some(Arc::clone(&shared)),
            CarParams::default(),
        )
        .expect("room");
        let body = shared.creased(CarType::Sedan);
        for car in &sim.cars {
            assert!(Arc::ptr_eq(&car.paint.topology(), &body.paint));
            assert_eq!(car.surface.points, body.surface.points);
        }
        // The kept body is what cutting the model's surface gives, and a reset uses it.
        let mut fresh = shared.surface.clone();
        crate::crease::cut(&mut fresh, CarType::Sedan.folds());
        fresh.unweld(PartKind::Hood);
        assert_eq!(body.surface.points, fresh.points);
        sim.reset();
        assert!(Arc::ptr_eq(&sim.cars[1].paint.topology(), &body.paint));
        assert!(sim.remove_car(1));
        assert!(Arc::ptr_eq(&sim.cars[0].paint.topology(), &body.paint));
    }

    /// The loaded model, driving into the wall nose first at `speed` km/h.
    fn crash_model(speed: f32) -> CarSim {
        let start = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let mut layout = Layout::default();
        layout.cars[0].pose.position = start;
        let mut sim = CarSim::build(
            layout,
            Vec3::NEG_X * (speed / 3.6),
            Some(model()),
            CarParams::default(),
        );
        run(&mut sim, NONE, 120);
        sim
    }

    #[test]
    fn the_loaded_model_dents_and_its_inner_faces_follow() {
        let sim = crash_model(50.0);
        let (tail, nose) = extent(&sim);
        let front = sim.cars[0]
            .rest
            .iter()
            .map(|p| p.x)
            .fold(f32::MIN, f32::max);
        let back = sim.cars[0]
            .rest
            .iter()
            .map(|p| p.x)
            .fold(f32::MAX, f32::min);
        assert!((0.3..0.85).contains(&(front - nose)), "{nose}");
        assert_eq!(tail, back);
        for (p, rest) in sim.body().points.iter().zip(&sim.cars[0].rest) {
            assert!(p.is_finite());
            if rest.x.abs() <= 0.9 && rest.z.abs() <= 0.55 && rest.y <= 0.25 {
                assert_eq!(p, rest, "the passenger cell moved");
            }
        }
        let mut moved = 0;
        for follower in &sim.body().followers {
            let gap = |points: &[Vec3]| {
                let on: Vec3 = (0..3)
                    .map(|i| points[follower.anchors[i] as usize] * follower.weights[i])
                    .sum();
                points[follower.point as usize] - on
            };
            assert!(gap(sim.body_dented()).distance(gap(&sim.cars[0].rest)) < 1e-5);
            let point = follower.point as usize;
            moved += usize::from(sim.body().points[point] != sim.cars[0].rest[point]);
        }
        assert!(moved > 50, "{moved}");
    }

    /// The pieces laid on the ends of the body (lamps, grilles, bars) after a hit on that
    /// end: none is left behind the paint under it, and none comes away from it.
    #[test]
    fn lamps_and_grilles_stay_on_the_paint_when_dented() {
        for (rotation, end) in [(CAR_START_ROTATION, 1.0), (Quat::IDENTITY, -1.0)] {
            let car = Pose {
                position: Vec3::new(2.6, CAR_REST_HEIGHT, 0.0),
                rotation,
            };
            let layout = layout_with(CarType::Sedan, car);
            let velocity = Vec3::NEG_X * (50.0 / 3.6);
            let mut sim = CarSim::build(layout, velocity, Some(model()), CarParams::default());
            run(&mut sim, NONE, 120);
            let surface = sim.body();
            let skin = crate::car_model::Skin::new(surface);
            // Height of a point above the triangle of anchors, along its normal.
            let height = |points: &[Vec3], p: Vec3, anchors: [u32; 3], weights: [f32; 3]| {
                let [a, b, c] = anchors.map(|i| points[i as usize]);
                let on = a * weights[0] + b * weights[1] + c * weights[2];
                (p - on).dot((b - a).cross(c - a).normalize_or_zero())
            };
            let (mut pieces, mut dented, mut sunk, mut buried) = (0, 0, 0, 0);
            for follower in &surface.followers {
                let point = follower.point as usize;
                let rest = sim.cars[0].rest[point];
                let (anchors, weights) = (follower.anchors, follower.weights);
                // The visible side of a piece on this end: proud of the paint.
                if rest.x * end < 1.7 || height(&sim.cars[0].rest, rest, anchors, weights) < 0.004 {
                    continue;
                }
                pieces += 1;
                let now = surface.points[point];
                dented += usize::from(now.distance(rest) > 0.05);
                sunk += usize::from(height(&surface.points, now, anchors, weights) <= 0.0);
                // Also against whatever part of the body is nearest now.
                let (nearest, on) = skin.nearest(&surface.points, now).expect("a skin");
                buried += usize::from(height(&surface.points, now, nearest, on) < -0.002);
            }
            println!("end {end}: {pieces} points, {dented} dented, {sunk} sunk, {buried} buried");
            assert!(pieces > 300 && dented > pieces / 3, "{pieces} {dented}");
            assert!(
                sunk * 100 <= pieces,
                "{sunk} of {pieces} behind their paint"
            );
            assert!(
                buried * 25 <= pieces,
                "{buried} of {pieces} behind the body"
            );
        }
    }

    #[test]
    fn hits_on_the_loaded_model_grow_with_speed_and_stop_at_the_limit() {
        let mut last = 0.0;
        for speed in [15.0, 30.0, 50.0, 80.0] {
            let depth = deepest_dent(&crash_model(speed));
            assert!(depth > last && depth < 1.0, "{speed} km/h: {depth}");
            last = depth;
        }
    }

    #[test]
    fn the_loaded_model_loses_parts_and_reset_repairs_it() {
        let mut light = crash_model(30.0);
        assert_eq!(state_of(&light, PartKind::FrontBumper), PartState::Loose);
        assert_eq!(state_of(&light, PartKind::RearBumper), PartState::Attached);
        // A rear hit reaches the boot lid and leaves the front alone.
        let mut layout = Layout::default();
        layout.cars[0].pose.position = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        layout.cars[0].pose.rotation = Quat::IDENTITY;
        let velocity = Vec3::NEG_X * (60.0 / 3.6);
        let mut rear = CarSim::build(layout, velocity, Some(model()), CarParams::default());
        run(&mut rear, NONE, 240);
        assert_ne!(state_of(&rear, PartKind::Trunk), PartState::Attached);
        assert_eq!(state_of(&rear, PartKind::RearBumper), PartState::Off);
        for kind in [PartKind::Hood, PartKind::LeftDoor, PartKind::RightDoor] {
            assert_eq!(state_of(&rear, kind), PartState::Attached, "{kind:?}");
        }
        assert!(!events(&mut light).is_empty());
        let mut sim = crash_model(70.0);
        assert_eq!(state_of(&sim, PartKind::FrontBumper), PartState::Off);
        assert_eq!(state_of(&sim, PartKind::Hood), PartState::Attached);
        run(&mut sim, NONE, 240);
        sim.reset();
        assert!(sim.model().is_some() && all_attached(&sim));
        assert_eq!(sim.damage_version(), 0);
        assert_eq!(deepest_dent(&sim), 0.0);
    }

    /// A car started level 30 m up at 20 m/s, nose first, after `ticks` steps of flight:
    /// the pitch of its nose and of its path, in degrees (negative is down).
    fn flight(air: AirParams, ticks: u32) -> (f32, f32) {
        let mut layout = Layout::default();
        layout.cars[0].pose.position = Vec3::new(60.0, 30.0, 20.0);
        let params = CarParams {
            air,
            ..CarParams::default()
        };
        let velocity = layout.cars[0].pose.rotation * Vec3::X * 20.0;
        let mut sim = CarSim::build(layout, velocity, None, params);
        run(&mut sim, NONE, ticks);
        let nose = sim.car_pose().rotation * Vec3::X;
        let (velocity, _) = sim.car_velocity();
        let pitch = |v: Vec3| v.normalize().y.asin().to_degrees();
        (pitch(nose), pitch(velocity))
    }

    #[test]
    fn a_car_in_flight_lowers_its_nose_as_it_falls() {
        let air = CarParams::default().air;
        // After 1.5 s the path points about 36 degrees down.
        let (nose, path) = flight(air, 90);
        assert!(path < -30.0, "{path}");
        assert!(
            nose < -12.0 && nose > path - 5.0,
            "nose {nose}, path {path}"
        );
        // It lowers gradually: half way, less.
        let (early, _) = flight(air, 45);
        assert!(early > nose && early < -1.0, "{early}");
        // Without the moment it stays level.
        let still = AirParams {
            flight_turn_nms2pm2: 0.0,
            flight_damping_nmspm: 0.0,
            ..air
        };
        assert!(flight(still, 90).0.abs() < 0.5);
    }

    #[test]
    fn air_drag_slows_a_coasting_car() {
        let coast = |air: AirParams| {
            let params = CarParams {
                air,
                ..CarParams::default()
            };
            let mut sim = CarSim::build(Layout::default(), Vec3::ZERO, None, params);
            run(&mut sim, NONE, 30);
            sim.launch(sim.car_pose().rotation * Vec3::X * 30.0);
            run(&mut sim, NONE, 60);
            forward_speed(&sim)
        };
        let air = CarParams::default().air;
        let still = AirParams {
            density_kgpm3: 0.0,
            ..air
        };
        let (with, without) = (coast(air), coast(still));
        // About 0.5 * 1.2 * 0.66 * 900 / 1500 = 0.24 m/s^2 at 30 m/s.
        assert!((0.15..0.35).contains(&(without - with)), "{with} {without}");
    }

    /// The car's nose direction after it was let go standing still on its nose (`nose`
    /// true) or its tail, leaning by `lean` degrees about its z axis, and four seconds.
    fn let_go_on_end(nose: bool, lean: f32) -> Vec3 {
        let mut layout = Layout::default();
        let lean = lean.to_radians();
        let turn = if nose { -1.0 } else { 1.0 } * (std::f32::consts::FRAC_PI_2 - lean);
        layout.cars[0].pose.position = Vec3::new(20.0, car_body::HALF_LENGTH + 0.1, 0.0);
        layout.cars[0].pose.rotation = Quat::from_rotation_z(turn);
        let mut sim = CarSim::build(layout, Vec3::ZERO, Some(model()), CarParams::default());
        run(&mut sim, NONE, 240);
        sim.car_pose().rotation * Vec3::X
    }

    #[test]
    fn a_car_does_not_stay_standing_on_a_bumper() {
        // The flat ends of before held the car up to about 5 degrees either way.
        for nose in [true, false] {
            for lean in [-1.0, 1.0] {
                let forward = let_go_on_end(nose, lean);
                assert!(forward.y.abs() < 0.7, "nose down {nose}, {lean}: {forward}");
            }
        }
    }

    /// Points of the front bumper deeper than 5 cm inside a front wheel, after a nose-first
    /// crash at `speed` km/h and two seconds for the bumper to come to rest. A fine part's
    /// collision shape is built from its outermost points only, so some of its points stick
    /// out of the shape by a few centimetres.
    fn bumper_points_in_front_wheels(speed: f32) -> (PartState, usize) {
        const DEPTH: f32 = 0.05;
        let mut sim = crash_model(speed);
        run(&mut sim, NONE, 120);
        let part = &sim.detachable_parts()[PartKind::FrontBumper as usize];
        let Some(pose) = sim.part_pose(part) else {
            return (part.state(), 0);
        };
        let members = sim.cars[0].detachable.members(PartKind::FrontBumper);
        let wheels = sim.wheel_poses();
        let inside = members
            .iter()
            .map(|&i| pose.position + pose.rotation * part.points()[i])
            .filter(|&p| {
                wheels[..2].iter().any(|wheel| {
                    let local = wheel.rotation.inverse() * (p - wheel.position);
                    local.truncate().length() < WHEEL_RADIUS - DEPTH
                        && local.z.abs() < WHEEL_WIDTH * 0.5 - DEPTH
                })
            })
            .count();
        (part.state(), inside)
    }

    #[test]
    fn a_fallen_front_bumper_does_not_lie_in_the_front_wheels() {
        for speed in [50.0, 70.0, 88.0] {
            let (state, inside) = bumper_points_in_front_wheels(speed);
            if state == PartState::Off {
                assert_eq!(inside, 0, "{speed} km/h");
            }
        }
    }

    #[test]
    fn the_scripted_run_with_the_model_has_a_stable_hash() {
        let drive = || {
            let mut sim = CarSim::with_model(model());
            for tick in 0..1000 {
                sim.step(scripted_input(tick));
            }
            sim
        };
        let (a, b) = (drive(), drive());
        assert!(deepest_dent(&a) > 0.2);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    /// The scripted 1,000 ticks of `--car --headless-hash` (sedan and `--car-type
    /// crossover`), built the way the binary builds them, keep the values recorded when the
    /// contacts with the ground were put right in every step (`ground`, 2026-12-22; until
    /// then those of before the split of `Car` from the scene), the crossover's again when
    /// friction was fitted to the push that stays (`friction`, the same day), and both when
    /// the suspension got its bump stops (`vehicle::bump_stop`, 2026-12-23): the rear drops
    /// onto them after the crash. Both again when the engine's own wheels became the default
    /// (step 3 of `docs/PLAN_PHYSICS.md`, 2026-12-23). Recorded on Windows; before, the values were the same on Linux (x86-64), as
    /// the engine's math comes from `libm`.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_scripted_runs_keep_their_recorded_hashes() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let recorded = [
            (CarType::Sedan, 0x6916_208d_230b_9d39_u64),
            (CarType::Crossover, 0x55d5_8826_0d45_1570),
        ];
        for (car_type, hash) in recorded {
            let model = assets.join(car_type.model_file());
            let (mut sim, error) =
                crate::car_model::sim_with_model_or_fallback(car_type, Some(&model));
            assert_eq!(error, None);
            let files = crate::car_params::CarFiles::start(Some(assets.clone()), &mut sim);
            let status = files.status(car_type);
            assert!(!status.error, "{}", status.text);
            for tick in 0..1000 {
                sim.step(scripted_input(tick));
            }
            assert_eq!(sim.state_hash(), hash, "{}", car_type.name());
        }
    }

    /// The world is filled in the order the hash depends on: the ground, the obstacles in
    /// the order of the layout, then the car's body, its collision parts and its wheel
    /// cylinders. Also after a reset and after a scene is loaded.
    #[test]
    fn the_world_holds_the_scene_first_and_then_the_one_car() {
        let check = |sim: &CarSim| {
            assert_eq!((sim.cars.len(), sim.driven_index()), (1, 0));
            let index = |h: RigidBodyHandle| h.into_raw_parts().0;
            let collider = |h: ColliderHandle| h.into_raw_parts().0;
            let boxes = sim.world.props().len() as u32;
            assert_eq!(boxes as usize, 1 + sim.layout().obstacles.len());
            for (i, prop) in (0..).zip(sim.world.props()) {
                assert_eq!((index(prop.body()), collider(prop.collider())), (i, i));
            }
            let car = &sim.cars[0];
            assert_eq!(index(car.car), boxes);
            for (i, part) in (0..).zip(&car.parts) {
                assert_eq!(collider(part.collider), boxes + i);
            }
            let hulls = car.parts.len() as u32;
            assert_eq!(hulls, 14);
            for (i, &wheel) in (0..).zip(&car.wheel_shapes) {
                assert_eq!(index(wheel), boxes + 1 + i);
                let shape = sim.world.physics.bodies[wheel].colliders()[0];
                assert_eq!(collider(shape), boxes + hulls + i);
            }
        };
        let mut sim = CarSim::with_model(model());
        check(&sim);
        sim.reset();
        check(&sim);
        let pose = |x: f32| Pose {
            position: Vec3::new(x, 2.0, 10.0),
            rotation: Quat::IDENTITY,
        };
        let obstacles = [
            (ObstacleKind::LowBlock, 1, pose(5.0)),
            (ObstacleKind::Pillar, 1, pose(-5.0)),
            (ObstacleKind::Ramp, 1, pose(15.0)),
        ];
        let first = sim.layout().cars[0];
        let car = (CarType::Sedan, first.number, first.pose, first.launch);
        sim.load([car], 0, obstacles);
        check(&sim);
        assert_eq!(sim.world.props().len(), 4);
    }

    /// The order in which the physics world is changed is part of a run, also when the scene
    /// is edited in the middle of one: obstacles and a car added, removed, brought back by
    /// undo and redo, moved, then a reset and a loaded scene. The values are those of the
    /// build before the engine got its own `World` (Windows, 2026-12-23).
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn a_run_with_edits_and_undo_keeps_its_recorded_hashes() {
        let pose = |x: f32, y: f32, z: f32| Pose {
            position: Vec3::new(x, y, z),
            rotation: Quat::from_rotation_y(0.2),
        };
        let mut sim = CarSim::new();
        let mut hashes = Vec::new();
        let mut note = |sim: &CarSim| hashes.push(sim.state_hash());
        sim.launch(Vec3::NEG_X * 20.0);
        run(&mut sim, NONE, 60);
        let before = sim.layout().clone();
        let pole = sim.add_obstacle(ObstacleKind::ThinPillar, pose(15.0, 2.0, 0.3));
        let pole = pole.expect("there is room");
        assert!(sim.remove_obstacle(DEFAULT_PILLAR));
        let block = sim.add_obstacle(ObstacleKind::LowBlock, pose(10.0, 0.175, 5.0));
        assert!(block.is_some());
        let beside = pose(16.0, CAR_REST_HEIGHT, -2.0);
        assert_eq!(sim.add_car(CarType::Crossover, beside), Ok(1));
        run(&mut sim, NONE, 90);
        assert!(sim.damage_version() > 0, "it missed the pole");
        note(&sim);
        let edited = sim.layout().clone();
        sim.set_layout(&before);
        run(&mut sim, THROTTLE, 60);
        note(&sim);
        sim.set_layout(&edited);
        sim.place_obstacle(pole, pose(6.0, 2.0, 0.0));
        sim.launch(Vec3::NEG_X * 15.0);
        run(&mut sim, NONE, 120);
        note(&sim);
        sim.reset();
        sim.launch(Vec3::NEG_X * 30.0);
        run(&mut sim, NONE, 120);
        note(&sim);
        let first = sim.layout().cars[0];
        let car = (first.car_type, first.number, first.pose, first.launch);
        sim.load(
            [car],
            0,
            [
                (ObstacleKind::NarrowBarrier, 1, pose(20.0, 0.5, 0.5)),
                (ObstacleKind::Wall, 1, pose(0.0, 1.5, 0.0)),
            ],
        );
        sim.launch(Vec3::NEG_X * 25.0);
        run(&mut sim, NONE, 120);
        assert!(sim.damage_version() > 0, "it missed the barrier");
        note(&sim);
        let recorded = [
            0xf796_8508_ac09_a2bf_u64,
            0x0ffb_4f1e_767b_ad48,
            0x4f40_1273_9a7d_22ad,
            0x0509_888f_c0af_9fe6,
            0x26ab_9d83_0630_8c21,
        ];
        assert_eq!(hashes, recorded, "{hashes:#018x?}");
    }

    /// The world's props are the ground and the obstacles of the layout, in its order, with
    /// their ids and places, whatever was edited.
    #[test]
    fn the_props_of_the_world_follow_the_layout() {
        let check = |sim: &CarSim, what: &str| {
            let props = sim.world.props();
            assert_eq!(props[0].id(), ObjectId::GROUND);
            assert_eq!(props[0].half_extents(), GROUND.half_extents);
            assert_eq!(props.len(), 1 + sim.layout().obstacles.len(), "{what}");
            for (prop, obstacle) in props[1..].iter().zip(&sim.layout().obstacles) {
                let half = obstacle.kind.shape().half_extents;
                assert_eq!((prop.id(), prop.pose()), (obstacle.id.0, obstacle.pose));
                assert_eq!(prop.half_extents(), half, "{what}");
                let body = &sim.world.physics.bodies[prop.body()];
                assert_eq!(
                    from_rapier(body.translation()),
                    obstacle.pose.position,
                    "{what}"
                );
            }
        };
        let pose = |x: f32| Pose {
            position: Vec3::new(x, 2.0, 10.0),
            rotation: Quat::from_rotation_y(0.3),
        };
        let mut sim = CarSim::new();
        check(&sim, "new");
        let start = sim.layout().clone();
        let ramp = sim.add_obstacle(ObstacleKind::Ramp, pose(5.0));
        let ramp = ramp.expect("there is room");
        assert!(sim.remove_obstacle(DEFAULT_WALL));
        sim.place_obstacle(DEFAULT_PILLAR, pose(-5.0));
        check(&sim, "edited");
        let edited = sim.layout().clone();
        sim.set_layout(&start);
        check(&sim, "undone");
        sim.set_layout(&edited);
        check(&sim, "redone");
        sim.reset();
        check(&sim, "reset");
        sim.load([], 0, [(ObstacleKind::LowBlock, 1, pose(1.0))]);
        check(&sim, "loaded");
        // New ids, and none that an undone state could still name.
        let loaded = sim.layout().obstacles[0].id;
        assert!(start.obstacle(loaded).is_none() && loaded != ramp);
        sim.restore_default();
        check(&sim, "default");
    }

    /// Largest movement of any body point from its undamaged position.
    fn deepest_dent(sim: &CarSim) -> f32 {
        sim.body()
            .points
            .iter()
            .zip(&sim.cars[0].rest)
            .map(|(p, rest)| p.distance(*rest))
            .fold(0.0, f32::max)
    }

    /// Tail and nose of the body in the car frame.
    fn extent(sim: &CarSim) -> (f32, f32) {
        let x = sim.body().points.iter().map(|p| p.x);
        (
            x.clone().fold(f32::MAX, f32::min),
            x.fold(f32::MIN, f32::max),
        )
    }

    /// Drives into the wall nose first at `speed` km/h, starting just before it. Returns
    /// the scene and the largest speed away from the wall.
    fn crash(speed: f32) -> (CarSim, f32) {
        let start = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let mut sim = CarSim::with_start(start, Vec3::NEG_X * (speed / 3.6));
        let mut bounce = 0.0_f32;
        for _ in 0..120 {
            run(&mut sim, NONE, 1);
            bounce = bounce.max(sim.car_velocity().0.x);
            assert!(min_body_x(&sim) > -0.25, "{}", min_body_x(&sim));
        }
        (sim, bounce)
    }

    #[test]
    fn a_front_hit_at_50_km_h_shortens_the_nose_and_keeps_the_cell() {
        let (mut sim, bounce) = crash(50.0);
        let (tail, nose) = extent(&sim);
        let shortened = car_body::HALF_LENGTH - nose;
        let report = sim.take_hit_report().expect("a report");
        println!("nose -{shortened:.3} m, bounce {bounce:.2} m/s, {report:?}");
        assert!((0.3..0.85).contains(&shortened), "{shortened}");
        assert!(report.steps >= 4, "{report:?}");
        assert!(bounce < 1.5, "{bounce}");
        assert_eq!(tail, -car_body::HALF_LENGTH);
        for (p, rest) in sim.body().points.iter().zip(&sim.cars[0].rest) {
            if rest.x.abs() <= 0.9 {
                assert_eq!(p, rest, "the passenger cell moved");
            }
        }
        assert!(up(&sim).y > 0.9);
    }

    #[test]
    fn a_rear_hit_shortens_the_tail() {
        let start = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let mut sim = CarSim::with_start(start, Vec3::NEG_X * 12.0);
        sim.world.physics.bodies[sim.cars[0].car].set_rotation(RapierRotation::IDENTITY, true);
        run(&mut sim, NONE, 90);
        let (tail, nose) = extent(&sim);
        assert!(tail > -car_body::HALF_LENGTH + 0.2, "{tail}");
        assert_eq!(nose, car_body::HALF_LENGTH);
    }

    #[test]
    fn light_taps_leave_no_dent_and_hits_grow_with_speed() {
        let mut last = 0.0;
        for speed in [3.0, 5.0, 15.0, 30.0, 50.0, 80.0] {
            let (sim, bounce) = crash(speed);
            let depth = deepest_dent(&sim);
            println!("{speed} km/h: dent {depth:.3} m, bounce {bounce:.2} m/s");
            if speed <= 5.0 {
                assert_eq!(sim.damage_version(), 0, "{speed} km/h: {depth}");
            } else {
                assert!(depth > last, "{speed} km/h: {depth}");
            }
            assert!(bounce < 3.0, "{speed} km/h: {bounce}");
            last = depth;
        }
    }

    #[test]
    fn driving_braking_resting_and_small_drops_leave_no_dent() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        run(&mut sim, REVERSE, 150);
        for i in 0..6 {
            let turn = CarInput {
                left: i % 2 == 0,
                right: i % 2 != 0,
                ..THROTTLE
            };
            run(&mut sim, turn, 45);
        }
        assert_eq!(sim.damage_version(), 0);
        for height in [0.3, 0.6] {
            let mut sim = CarSim::with_start(CAR_START + Vec3::Y * height, Vec3::ZERO);
            run(&mut sim, NONE, 240);
            assert_eq!(sim.damage_version(), 0, "drop of {height} m");
        }
    }

    #[test]
    fn a_side_hit_dents_the_panels_only() {
        // Sideways into the pillar, whose near face is at z = -4.1.
        let start = Vec3::new(PILLAR.centre.x, CAR_REST_HEIGHT, -2.8);
        let mut sim = CarSim::with_start(start, Vec3::NEG_Z * 9.0);
        run(&mut sim, NONE, 90);
        let depth = deepest_dent(&sim);
        println!("side hit: dent {depth:.3} m");
        assert!((0.08..0.45).contains(&depth), "{depth}");
        assert_eq!(
            extent(&sim),
            (-car_body::HALF_LENGTH, car_body::HALF_LENGTH)
        );
        for (p, rest) in sim.body().points.iter().zip(&sim.cars[0].rest) {
            if rest.z.abs() <= 0.55 {
                assert_eq!(p, rest, "the core moved");
            }
        }
    }

    #[test]
    fn repeated_hits_accumulate_and_stay_clamped() {
        let zones = CarParams::default().damage_zones;
        let limit = zones.crumple.max_depth_m + zones.core.max_depth_m;
        let mut sim = CarSim::with_start(Vec3::new(2.6, CAR_REST_HEIGHT, 0.0), Vec3::ZERO);
        let mut noses = vec![car_body::HALF_LENGTH];
        for _ in 0..8 {
            // Back to the same spot and hit again, keeping the damage.
            let body = &mut sim.world.physics.bodies[sim.cars[0].car];
            body.set_translation(RapierVec3::new(2.6, CAR_REST_HEIGHT, 0.0), true);
            body.set_rotation(
                RapierRotation::from_array(CAR_START_ROTATION.to_array()),
                true,
            );
            body.set_angvel(RapierVec3::ZERO, true);
            body.set_linvel(RapierVec3::new(-9.0, 0.0, 0.0), true);
            run(&mut sim, NONE, 60);
            noses.push(extent(&sim).1);
        }
        println!("noses: {noses:?}, deepest {}", deepest_dent(&sim));
        assert!(noses.windows(2).all(|n| n[1] <= n[0] + 0.02), "{noses:?}");
        assert!(noses[2] < noses[1] - 0.05, "{noses:?}");
        assert!(noses[8] > car_body::HALF_LENGTH - limit - 0.05, "{noses:?}");
        assert!(deepest_dent(&sim) < limit + 0.1);
    }

    #[test]
    fn a_crashed_car_still_drives_and_reset_repairs_it() {
        let (mut sim, _) = crash(50.0);
        let start = sim.car_pose().position;
        run(&mut sim, REVERSE, 120);
        run(&mut sim, NONE, 60);
        assert!(sim.car_pose().position.x > start.x + 2.0);
        assert!(up(&sim).y > 0.99);
        sim.reset();
        assert_eq!(sim.damage_version(), 0);
        assert_eq!(deepest_dent(&sim), 0.0);
    }

    fn state_of(sim: &CarSim, kind: PartKind) -> PartState {
        sim.detachable_parts()[kind as usize].state()
    }

    fn all_attached(sim: &CarSim) -> bool {
        sim.detachable_parts()
            .iter()
            .all(|p| p.state() == PartState::Attached)
    }

    fn events(sim: &mut CarSim) -> Vec<CarEvent> {
        std::iter::from_fn(|| sim.take_event()).collect()
    }

    /// Puts the car back on open ground at rest, facing -x, keeping its damage.
    fn move_to_open_ground(sim: &mut CarSim) {
        // Hanging parts move with it, or their hinges would tear it apart.
        let old = sim.car_pose();
        let new = Vec3::new(60.0, CAR_REST_HEIGHT, 20.0);
        let turn = CAR_START_ROTATION * old.rotation.inverse();
        for handle in sim.cars[0].detachable.hanging_bodies() {
            let part = &mut sim.world.physics.bodies[handle];
            let position = from_rapier(part.translation());
            let rotation = turn * Quat::from_array(part.rotation().to_array());
            part.set_translation(to_rapier(new + turn * (position - old.position)), true);
            part.set_rotation(RapierRotation::from_array(rotation.to_array()), true);
            part.set_linvel(RapierVec3::ZERO, true);
            part.set_angvel(RapierVec3::ZERO, true);
        }
        let body = &mut sim.world.physics.bodies[sim.cars[0].car];
        body.set_translation(to_rapier(new), true);
        body.set_rotation(
            RapierRotation::from_array(CAR_START_ROTATION.to_array()),
            true,
        );
        body.set_linvel(RapierVec3::ZERO, true);
        body.set_angvel(RapierVec3::ZERO, true);
        run(sim, NONE, 180);
    }

    /// Distance to the side and forwards after `ticks` of throttle without steering.
    fn drive_straight(sim: &mut CarSim, ticks: u32) -> (f32, f32) {
        let start = sim.car_pose();
        run(sim, THROTTLE, ticks);
        let moved = start.rotation.inverse() * (sim.car_pose().position - start.position);
        (moved.z, moved.x)
    }

    /// Slides the car sideways into the pillar so that it hits `x` metres along the car.
    fn side_hit(x: f32, speed: f32) -> CarSim {
        // The car faces -x, so its point at x is at world x = centre - x.
        let start = Vec3::new(PILLAR.centre.x + x, CAR_REST_HEIGHT, -2.8);
        let mut sim = CarSim::with_start(start, Vec3::NEG_Z * speed);
        run(&mut sim, NONE, 90);
        sim
    }

    #[test]
    fn undamaged_driving_loosens_nothing() {
        let mut sim = settled();
        run(&mut sim, THROTTLE, 120);
        run(&mut sim, REVERSE, 150);
        for i in 0..6 {
            let turn = CarInput {
                left: i % 2 == 0,
                right: i % 2 != 0,
                ..THROTTLE
            };
            run(&mut sim, turn, 30);
        }
        let handbrake = CarInput {
            handbrake: true,
            ..NONE
        };
        run(&mut sim, handbrake, 120);
        let mut dropped = CarSim::with_start(CAR_START + Vec3::Y * 0.6, Vec3::ZERO);
        run(&mut dropped, NONE, 240);
        for sim in [&mut sim, &mut dropped] {
            assert_eq!(sim.damage_version(), 0);
            assert!(all_attached(sim));
            assert_eq!(sim.engine_power(), 1.0);
            assert_eq!(sim.wheel_toe(), [0.0; WHEEL_COUNT]);
            assert_eq!(events(sim), []);
        }
    }

    #[test]
    fn a_moderate_front_hit_hangs_the_front_bumper() {
        let (mut sim, _) = crash(30.0);
        assert_eq!(state_of(&sim, PartKind::FrontBumper), PartState::Loose);
        for kind in [
            PartKind::RearBumper,
            PartKind::LeftDoor,
            PartKind::RightDoor,
        ] {
            assert_eq!(state_of(&sim, kind), PartState::Attached, "{kind:?}");
        }
        let logged = events(&mut sim);
        assert!(logged.contains(&CarEvent::Part(PartKind::FrontBumper, PartState::Loose)));
        // Away from the wall it stays on its hinge, near the nose, and above the ground.
        run(&mut sim, REVERSE, 90);
        run(&mut sim, NONE, 180);
        assert_eq!(state_of(&sim, PartKind::FrontBumper), PartState::Loose);
        let part = &sim.detachable_parts()[PartKind::FrontBumper as usize];
        let pose = sim.part_pose(part).expect("a body");
        let car = sim.car_pose();
        let local = car.rotation.inverse() * (pose.position - car.position);
        assert!((1.4..2.4).contains(&local.x), "{local}");
        assert!(pose.position.y > 0.1, "{}", pose.position);
    }

    #[test]
    fn a_hard_front_hit_breaks_parts_off_and_they_come_to_rest() {
        let (mut sim, _) = crash(70.0);
        assert_eq!(state_of(&sim, PartKind::FrontBumper), PartState::Off);
        assert_eq!(state_of(&sim, PartKind::Hood), PartState::Attached);
        run(&mut sim, REVERSE, 120);
        run(&mut sim, NONE, 480);
        for part in sim.detachable_parts() {
            if part.state() != PartState::Off {
                continue;
            }
            let pose = sim.part_pose(part).expect("a body");
            assert!(pose.position.is_finite() && pose.rotation.is_finite());
            assert!(
                (0.0..1.0).contains(&pose.position.y),
                "{:?} at {}",
                part.kind(),
                pose.position
            );
            assert_above_ground(&sim, part.kind());
        }
        let before: Vec<Vec3> = poses(&sim);
        run(&mut sim, NONE, 60);
        for (a, b) in before.iter().zip(poses(&sim)) {
            assert!(a.distance(b) < 0.02, "still moving: {a} to {b}");
        }
    }

    fn poses(sim: &CarSim) -> Vec<Vec3> {
        sim.detachable_parts()
            .iter()
            .filter(|p| p.state() == PartState::Off)
            .filter_map(|p| sim.part_pose(p))
            .map(|pose| pose.position)
            .collect()
    }

    /// Nothing of a part that is off may be below the ground.
    fn assert_above_ground(sim: &CarSim, kind: PartKind) {
        let part = &sim.detachable_parts()[kind as usize];
        let pose = sim.part_pose(part).expect("a body");
        for (triangle, owner) in sim.body().triangles() {
            if owner == Some(kind) {
                for i in triangle {
                    let y = (pose.position + pose.rotation * part.points()[i as usize]).y;
                    assert!(y > -0.1, "{kind:?} sinks to {y}");
                }
            }
        }
    }

    /// Number of windows in each state: intact, cracked, broken.
    fn windows(sim: &CarSim) -> [usize; 3] {
        let mut counts = [0; 3];
        for pane in sim.breakage().panes() {
            if pane.kind == PaneKind::Window {
                counts[pane.state as usize] += 1;
            }
        }
        counts
    }

    fn broken(sim: &CarSim, kind: PaneKind) -> usize {
        let panes = sim.breakage().panes().iter();
        panes
            .filter(|p| p.kind == kind && p.state == PaneState::Broken)
            .count()
    }

    #[test]
    fn glass_and_lamps_break_more_the_faster_the_hit() {
        let slow = crash_model(8.0);
        assert_eq!(slow.breakage().version(), 0, "{:?}", windows(&slow));
        assert!(slow.debris().pieces().is_empty());
        let medium = crash_model(45.0);
        let fast = crash_model(100.0);
        println!("45: {:?}, 100: {:?}", windows(&medium), windows(&fast));
        assert!(windows(&medium)[1] > 0 && windows(&medium)[2] == 0);
        assert!(windows(&fast)[2] > 0);
        // A front hit breaks the headlights and spares the tail lamps.
        assert_eq!(broken(&medium, PaneKind::Headlight), 2);
        assert_eq!(broken(&fast, PaneKind::TailLamp), 0);
        assert!(fast.debris().pieces().len() > medium.debris().pieces().len());
        assert!(medium.debris().pieces().len() > 100);
    }

    #[test]
    fn a_side_hit_shatters_the_windows_on_that_side() {
        let start = Vec3::new(PILLAR.centre.x + 0.2, CAR_REST_HEIGHT, -2.8);
        let mut layout = Layout::default();
        layout.cars[0].pose.position = start;
        let velocity = Vec3::NEG_Z * 14.0;
        let mut sim = CarSim::build(layout, velocity, Some(model()), CarParams::default());
        run(&mut sim, NONE, 90);
        assert!(windows(&sim)[2] > 0, "{:?}", windows(&sim));
    }

    #[test]
    fn reset_repairs_the_glass_and_removes_the_debris() {
        let mut sim = crash_model(100.0);
        assert!(sim.breakage().version() > 0 && !sim.debris().pieces().is_empty());
        sim.reset();
        assert_eq!(sim.breakage().version(), 0);
        assert_eq!(windows(&sim), [8, 0, 0]);
        assert!(sim.debris().pieces().is_empty() && sim.debris().sparks().is_empty());
    }

    #[test]
    fn debris_is_the_same_on_every_run() {
        let (mut a, b) = (crash_model(90.0), crash_model(90.0));
        assert!(!a.debris().pieces().is_empty() && !a.debris().sparks().is_empty());
        assert_eq!(a.debris().pieces(), b.debris().pieces());
        assert_eq!(a.debris().sparks(), b.debris().sparks());
        // After a reset the generator starts again: a used scene and a new one agree.
        a.reset();
        let mut fresh = crash_model(90.0);
        fresh.reset();
        for sim in [&mut a, &mut fresh] {
            sim.launch(Vec3::NEG_X * 25.0);
            run(sim, NONE, 120);
        }
        assert!(!a.debris().pieces().is_empty());
        assert_eq!(a.debris().pieces(), fresh.debris().pieces());
    }

    #[test]
    fn the_particle_limit_holds_in_a_crash() {
        let mut sim = CarSim::with_model(model());
        let mut params = CarParams::default();
        params.breakage.max_pieces = 50;
        sim.set_params(params);
        sim.launch(Vec3::NEG_X * 30.0);
        for tick in 0..600 {
            sim.step(scripted_input(tick));
        }
        assert_eq!(sim.debris().pieces().len(), 50);
    }

    #[test]
    fn breaking_does_not_change_the_car() {
        let drive = |params: CarParams| {
            let mut sim = CarSim::with_model(model());
            sim.set_params(params);
            for tick in 0..1000 {
                sim.step(scripted_input(tick));
            }
            sim
        };
        let mut none = CarParams::default();
        none.breakage.max_pieces = 0;
        none.breakage.sparks_per_step = 0;
        none.breakage.glass_reach_m = 0.1;
        none.breakage.glass_crack_strain_m = 3.0;
        none.breakage.glass_shatter_strain_m = 3.0;
        let (all, nothing) = (drive(CarParams::default()), drive(none));
        assert!(all.breakage().version() > nothing.breakage().version());
        assert_eq!(all.state_hash(), nothing.state_hash());
    }

    #[test]
    fn a_side_hit_affects_a_door() {
        let mut sim = side_hit(0.2, 9.0);
        // The car moves towards its right side.
        assert_ne!(state_of(&sim, PartKind::RightDoor), PartState::Attached);
        assert_eq!(state_of(&sim, PartKind::LeftDoor), PartState::Attached);
        assert!(
            events(&mut sim)
                .iter()
                .any(|e| matches!(e, CarEvent::Part(PartKind::RightDoor, _)))
        );
    }

    #[test]
    fn a_wheel_hit_makes_the_car_pull() {
        // The sedan: its narrower track puts the mountings further from the pillar than
        // the generated body's test hit reaches.
        let start = Vec3::new(PILLAR.centre.x + 1.4, CAR_REST_HEIGHT, -2.8);
        let mut layout = Layout::default();
        layout.cars[0].pose.position = start;
        let velocity = Vec3::NEG_Z * 11.0;
        let mut sim = CarSim::build(layout, velocity, Some(model()), CarParams::default());
        run(&mut sim, NONE, 90);
        let toe = sim.wheel_toe();
        assert!(toe[1] < -0.02, "front right wheel: {toe:?}");
        assert_eq!(toe[0], 0.0);
        run(&mut sim, NONE, 30);
        assert!(
            events(&mut sim)
                .iter()
                .any(|e| matches!(e, CarEvent::WheelBent { wheel: 1, .. }))
        );
        move_to_open_ground(&mut sim);
        let (side, forward) = drive_straight(&mut sim, 240);
        let mut undamaged = CarSim::with_model(model());
        move_to_open_ground(&mut undamaged);
        let (straight_side, _) = drive_straight(&mut undamaged, 240);
        println!("toe {toe:?}: pulls {side:.2} m over {forward:.1} m ({straight_side:.3} m)");
        assert!(straight_side.abs() < 0.1, "{straight_side}");
        // Right side damaged: it pulls to the right (+z in the car frame).
        assert!(side > 1.0, "{side}");
    }

    #[test]
    fn front_damage_lowers_acceleration() {
        let speed_after = |sim: &mut CarSim| {
            move_to_open_ground(sim);
            run(sim, THROTTLE, 180);
            forward_speed(sim)
        };
        let whole = speed_after(&mut CarSim::new());
        let (mut light, _) = crash(30.0);
        let (mut heavy, _) = crash(70.0);
        let powers = (light.engine_power(), heavy.engine_power());
        let speeds = (speed_after(&mut light), speed_after(&mut heavy));
        println!("power {powers:?}, speed after 3 s: {whole:.1}, {speeds:?} m/s");
        assert!(powers.0 < 1.0 && powers.1 < powers.0, "{powers:?}");
        assert!(speeds.0 < whole && speeds.1 < speeds.0 - 1.0, "{speeds:?}");
    }

    #[test]
    fn reset_restores_parts_and_driving_and_hashes_repeat() {
        let wreck = |sim: &mut CarSim| {
            run(sim, THROTTLE, 420);
            run(sim, REVERSE, 180);
            run(sim, THROTTLE, 200);
        };
        let mut a = CarSim::new();
        let mut b = CarSim::new();
        wreck(&mut a);
        wreck(&mut b);
        assert!(!all_attached(&a) && a.engine_power() < 1.0);
        assert_eq!(a.state_hash(), b.state_hash());
        b.reset();
        assert!(all_attached(&b));
        assert_eq!(b.engine_power(), 1.0);
        assert_eq!(b.wheel_toe(), [0.0; WHEEL_COUNT]);
        assert_eq!(events(&mut b), []);
        assert_eq!(b.state_hash(), CarSim::new().state_hash());
        wreck(&mut b);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn the_scripted_run_includes_a_crash() {
        let mut sim = CarSim::new();
        for tick in 0..1000 {
            sim.step(scripted_input(tick));
        }
        assert!(deepest_dent(&sim) > 0.2, "{}", deepest_dent(&sim));
        assert!(up(&sim).y > 0.9);
    }

    /// Drops the car from `height` with its body rolled by `roll` degrees, `floor` being
    /// the height of its centre when it just touches the ground.
    fn dropped(roll: f32, floor: f32, height: f32, model: Option<Arc<CarModel>>) -> CarSim {
        let layout = layout_with(
            CarType::Sedan,
            Pose {
                position: Vec3::new(30.0, floor + height, 0.0),
                rotation: CAR_START_ROTATION * Quat::from_rotation_x(roll.to_radians()),
            },
        );
        let mut sim = CarSim::build(layout, Vec3::ZERO, model, CarParams::default());
        run(&mut sim, NONE, 240);
        sim
    }

    /// Largest movement of the body against `axis` of the car frame, among the points on
    /// that side of the middle.
    fn pushed_in(sim: &CarSim, axis: Vec3) -> f32 {
        sim.body()
            .points
            .iter()
            .zip(&sim.cars[0].rest)
            .filter(|(_, rest)| rest.dot(axis) > 0.0)
            .map(|(p, rest)| (*rest - *p).dot(axis))
            .fold(0.0, f32::max)
    }

    #[test]
    fn drops_dent_the_roof_and_either_side() {
        for (name, roll, floor, axis) in [
            ("roof", 180.0, 0.56, Vec3::Y),
            ("right side", 90.0, 0.93, Vec3::Z),
            ("left side", -90.0, 0.93, Vec3::NEG_Z),
        ] {
            for model in [None, Some(model())] {
                // The roof of the sedan is higher than the generated one.
                let floor = match &model {
                    Some(_) if axis == Vec3::Y => 0.64,
                    _ => floor,
                };
                let [low, high] = [1.0, 3.0]
                    .map(|height| pushed_in(&dropped(roll, floor, height, model.clone()), axis));
                println!("{name}: dent {low:.3} m from 1 m, {high:.3} m from 3 m");
                assert!((0.02..0.12).contains(&low), "{name}: {low}");
                assert!((0.1..0.3).contains(&high), "{name}: {high}");
            }
        }
    }

    fn crossover_model() -> Arc<CarModel> {
        let path = crate::car_model::shipped_for(CarType::Crossover);
        Arc::new(crate::car_model::load(&path, CarType::Crossover).expect("loads"))
    }

    /// A crossover with its own hulls, dropped from `height` above where it just touches
    /// the ground with its body rolled by `roll` degrees, and let to settle.
    fn dropped_crossover(roll: f32, floor: f32, height: f32) -> CarSim {
        let layout = layout_with(
            CarType::Crossover,
            Pose {
                position: Vec3::new(30.0, floor + height, 0.0),
                rotation: CAR_START_ROTATION * Quat::from_rotation_x(roll.to_radians()),
            },
        );
        let params = CarParams::default();
        let mut sim = CarSim::build(layout, Vec3::ZERO, Some(crossover_model()), params);
        run(&mut sim, NONE, 240);
        sim
    }

    #[test]
    fn a_crossover_rolled_onto_its_roof_or_dropped_stays_on_its_hulls() {
        let hull_top = car_body::collision_parts(&car_body::CROSSOVER)
            .iter()
            .flat_map(|part| part.points.iter().map(|p| p.y))
            .fold(f32::MIN, f32::max);
        assert!((0.8..0.85).contains(&hull_top), "{hull_top}");
        // The same drop with the sedan's hulls on the crossover's body would sink its roof
        // 0.18 m into the ground: the centre would settle near 0.64 instead.
        for height in [0.0, 0.5, 2.0] {
            let sim = dropped_crossover(180.0, hull_top, height);
            let up = sim.car_pose().rotation * Vec3::Y;
            assert!(up.y < -0.9, "{height} m: rolled back, up is {up}");
            let y = sim.car_pose().position.y;
            // The hulls' roof rests on the ground (the body above it is only the thin skin
            // and the dent it takes), and nothing of it is under the ground.
            // A drop from 2 m dents the roof (see `drops_dent_the_roof_and_either_side`) and
            // the hulls follow it down.
            let least = if height < 1.0 {
                hull_top - 0.08
            } else {
                hull_top - 0.2
            };
            assert!((least..hull_top + 0.06).contains(&y), "{height} m: y {y}");
            let lowest = sim
                .body()
                .points
                .iter()
                .map(|p| sim.car_pose().position.y + (sim.car_pose().rotation * *p).y)
                .fold(f32::MAX, f32::min);
            println!("drop {height} m: centre {y:.3} m, lowest point of the body {lowest:.3} m");
            // The roof rails stand 3 cm higher than the hull of the roof, so they reach
            // that far into the ground; a harder drop also dents the roof towards it.
            let allowed = if height < 1.0 { -0.06 } else { -0.2 };
            assert!(
                lowest > allowed,
                "{height} m: a point of the body is at {lowest}"
            );
        }
        // On its side, and upright after a drop onto its wheels.
        let side = dropped_crossover(90.0, 0.93, 1.0);
        println!("on its side: centre {:.3} m", side.car_pose().position.y);
        assert!(
            (0.8..1.0).contains(&side.car_pose().position.y),
            "{}",
            side.car_pose().position.y
        );
        let upright = dropped_crossover(0.0, CAR_REST_HEIGHT, 0.5);
        let y = upright.car_pose().position.y;
        assert!((y - CAR_REST_HEIGHT).abs() < 0.04, "{y}");
        assert!(
            upright.damage_version() == 0,
            "an upright drop of 0.5 m dents the crossover"
        );
    }

    #[test]
    fn a_crossover_has_its_own_folds_and_keeps_the_hood_buckle() {
        let sedan = CarSim::with_model(model());
        let crossover = CarSim::for_type(CarType::Crossover, Some(crossover_model()));
        assert_eq!(crossover.car_type(), CarType::Crossover);
        assert_eq!(crossover.layout().cars[0].car_type, CarType::Crossover);
        assert_eq!(sedan.cars[0].creases.folds_count(), 9);
        assert_eq!(crossover.cars[0].creases.folds_count(), 6);
        // The cut along the buckle's crease adds points to both bodies.
        let plain = crossover_model().surface.points.len();
        assert!(crossover.body().points.len() > plain);
        assert_eq!(sedan.cars[0].model_type, CarType::Sedan);
    }

    /// A crossover driving at `speed` (m/s) from `start`, along `velocity`'s direction, let
    /// run for 1.5 s.
    fn crossover_run(start: Vec3, velocity: Vec3) -> CarSim {
        let mut layout = Layout::default();
        layout.cars[0].car_type = CarType::Crossover;
        layout.cars[0].pose.position = start;
        let mut sim = CarSim::build(
            layout,
            velocity,
            Some(crossover_model()),
            CarParams::default(),
        );
        run(&mut sim, NONE, 90);
        sim
    }

    /// The points the authored folds and the sides' ridges move in `sim`, as rest position
    /// and movement, with the buckle of the hood left out, and the pieces laid on the
    /// body (mirrors, handles), which move with the folded metal under them.
    fn folded_points(sim: &mut CarSim) -> Vec<(Vec3, Vec3)> {
        let dented = sim.body_dented().to_vec();
        let mut points = dented.clone();
        let car = &mut sim.cars[0];
        car.creases.fold(&dented, &car.rest, &mut points);
        let laid: Vec<usize> = sim
            .body()
            .followers
            .iter()
            .map(|f| f.point as usize)
            .collect();
        (0..points.len())
            .filter(|&i| points[i] != dented[i] && !laid.contains(&i))
            .map(|i| (sim.cars[0].rest[i], points[i] - dented[i]))
            .collect()
    }

    #[test]
    fn a_crossover_wall_hit_dents_the_nose_and_leaves_the_core_box() {
        for speed in [30.0, 50.0] {
            let start = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
            let sim = crossover_run(start, Vec3::NEG_X * (speed / 3.6));
            let front = sim.cars[0]
                .rest
                .iter()
                .map(|p| p.x)
                .fold(f32::MIN, f32::max);
            let nose = sim
                .body()
                .points
                .iter()
                .map(|p| p.x)
                .fold(f32::MIN, f32::max);
            println!(
                "crossover wall hit at {speed} km/h: nose pushed in {:.3} m",
                front - nose
            );
            assert!(
                (0.1..0.85).contains(&(front - nose)),
                "{speed} km/h: {}",
                front - nose
            );
            assert_eq!(state_of(&sim, PartKind::Hood), PartState::Attached);
            for (p, rest) in sim.body().points.iter().zip(&sim.cars[0].rest) {
                if rest.x.abs() <= 0.9 && rest.z.abs() <= 0.55 && rest.y <= 0.25 {
                    assert_eq!(p, rest, "{speed} km/h: the passenger cell moved");
                }
            }
        }
    }

    #[test]
    fn a_crossover_pillar_hit_folds_its_hood_and_no_roof() {
        let start = Vec3::new(6.2, CAR_REST_HEIGHT, PILLAR.centre.z);
        let mut sim = crossover_run(start, Vec3::NEG_X * (50.0 / 3.6));
        let bands = CarType::Crossover.side_bands();
        // The car turns a little as it hits, and the pillar may then dent a corner of the
        // nose just enough for a trace of a ridge on that side: 1.0 mm with the engine's own
        // wheels, and the same with the library's once the pillar stood 1 cm off the middle.
        let (sides, folded): (Vec<_>, Vec<_>) = folded_points(&mut sim)
            .into_iter()
            .partition(|(_, by)| by.x == 0.0 && by.y == 0.0);
        let trace = sides.iter().map(|(_, by)| by.z.abs()).fold(0.0, f32::max);
        println!(
            "crossover pillar hit at 50 km/h: {} points folded, {trace} m at the sides",
            folded.len()
        );
        for (rest, _) in &sides {
            assert!((bands.sill..bands.belt).contains(&rest.y), "{rest}");
        }
        assert!(trace < 0.002, "{trace}");
        assert!(folded.len() > 30, "{}", folded.len());
        for (rest, by) in &folded {
            // Otherwise only the hood folds, upwards and by a few centimetres.
            assert!(
                (1.0..2.1).contains(&rest.x) && (0.15..0.4).contains(&rest.y),
                "{rest}"
            );
            assert!(
                by.x == 0.0 && by.z == 0.0 && by.y > 0.0 && by.y < 0.06,
                "{by}"
            );
        }
        assert!(sim.hood_height() > 0.0);
    }

    #[test]
    fn a_crossover_side_hit_folds_its_side_between_the_bands() {
        let bands = CarType::Crossover.side_bands();
        let start = Vec3::new(PILLAR.centre.x, CAR_REST_HEIGHT, -2.8);
        let mut sim = crossover_run(start, Vec3::NEG_Z * (50.0 / 3.6));
        let ridges: Vec<_> = sim.driven_car().side_ridges().collect();
        println!("crossover side hit at 50 km/h: {} ridges", ridges.len());
        assert!(!ridges.is_empty());
        for ridge in &ridges {
            assert_eq!(ridge.side, 1.0, "the hit side");
            let [start, ..] = ridge.path;
            // Each starts near the place of the hit, which is held between the bands.
            assert!(
                (bands.hit_heights[0] - 0.3..bands.hit_heights[1] + 0.3).contains(&start.y),
                "{start}"
            );
        }
        let folded = folded_points(&mut sim);
        assert!(folded.len() > 30, "{}", folded.len());
        for (rest, by) in &folded {
            assert!(
                rest.z > 0.7 && by.x == 0.0 && by.y == 0.0 && by.z > 0.0,
                "{rest} {by}"
            );
            assert!((bands.sill..bands.belt).contains(&rest.y), "{rest}");
        }
    }

    #[test]
    fn a_side_hit_on_the_pillar_grows_with_speed() {
        let mut last = 0.0;
        for speed in [15.0, 30.0, 50.0] {
            let sim = side_hit(0.0, speed / 3.6);
            let depth = pushed_in(&sim, Vec3::Z);
            println!("pillar side hit at {speed} km/h: dent {depth:.3} m");
            assert!(depth > last && depth < 0.3, "{speed} km/h: {depth}");
            last = depth;
        }
    }

    #[test]
    fn the_nose_wraps_round_a_pillar() {
        for speed in [30.0, 50.0, 80.0] {
            let mut layout = Layout::default();
            layout.cars[0].pose.position = Vec3::new(6.2, CAR_REST_HEIGHT, PILLAR.centre.z);
            let velocity = Vec3::NEG_X * (speed / 3.6);
            let mut sim = CarSim::build(layout, velocity, Some(model()), CarParams::default());
            let (mut version, mut deepest) = (0, 0.0_f32);
            for _ in 0..90 {
                run(&mut sim, NONE, 1);
                if sim.cars[0].damage_version == version {
                    continue;
                }
                version = sim.cars[0].damage_version;
                let pose = sim.car_pose();
                for &p in &sim.body().points {
                    let at = pose.position + pose.rotation * p - PILLAR.centre;
                    let depth = (PILLAR.half_extents - at.abs()).min_element();
                    // 5 mm held at exactly 30, 50 and 80 km/h before air drag and the
                    // rounded collision ends, but not at 78, 79.5, 80.5 or 81 km/h (up to
                    // 10.8 mm on 1595433); the rounded ends let the top and bottom edges of
                    // the nose reach up to 4 cm past the collision body (15.6 mm at 80).
                    // The engine's own wheels go on turning while the body is stopped and
                    // push it on, so it is up to 28.3 mm (80 km/h) in the step of the first
                    // contact.
                    assert!(depth < 0.03, "{speed} km/h: {depth} inside");
                    deepest = depth.max(deepest);
                }
            }
            println!("pillar at {speed} km/h: at most {deepest:.4} m inside");
            // What stays to be seen is not inside at all.
            let pose = sim.car_pose();
            for &p in &sim.body().points {
                let at = pose.position + pose.rotation * p - PILLAR.centre;
                let depth = (PILLAR.half_extents - at.abs()).min_element();
                assert!(depth < 0.001, "{speed} km/h: {depth} inside at the end");
            }
            // The front of the hood and bumper, in the middle and at the corners.
            let front = |z: f32| {
                sim.body()
                    .points
                    .iter()
                    .zip(&sim.cars[0].rest)
                    .filter(|(_, rest)| (rest.z - z).abs() < 0.04 && rest.x > 1.5)
                    .map(|(p, _)| p.x)
                    .fold(f32::MIN, f32::max)
            };
            let wrap = front(0.55).min(front(-0.55)) - front(0.0);
            println!("pillar at {speed} km/h: corners {wrap:.3} m ahead of the middle");
            assert_eq!(state_of(&sim, PartKind::Hood), PartState::Attached);
            assert!(sim.hood_height() > 0.0, "{speed} km/h: flat hood");
            println!(
                "pillar at {speed} km/h: crease {:.3} m high",
                sim.hood_height()
            );
            assert!(wrap > 0.05, "{speed} km/h: {wrap}");
        }
    }

    #[test]
    fn the_hood_stays_on_and_buckles_higher_the_faster_the_wall_hit() {
        let mut last = 0.0;
        for speed in [30.0, 50.0, 80.0] {
            let sim = crash_model(speed);
            assert_eq!(state_of(&sim, PartKind::Hood), PartState::Attached);
            let height = sim.hood_height();
            println!("hood at {speed} km/h: crease {height:.3} m high");
            assert!(height > last && height <= 0.3, "{speed} km/h: {height}");
            last = height;
            // Besides the creases' few centimetres only the hood leaves the dented body,
            // upwards.
            for (p, dented) in sim.body().points.iter().zip(sim.body_dented()) {
                let by = *p - *dented;
                assert!(by.x == 0.0 && by.z.abs() < 0.1 && by.y > -0.1, "{by}");
            }
        }
    }

    /// Runs `ticks` steps with `input` and collects what happened in each.
    fn run_collecting(sim: &mut CarSim, input: CarInput, ticks: u32) -> Vec<SimEvent> {
        let mut all = Vec::new();
        for _ in 0..ticks {
            run(sim, input, 1);
            all.extend_from_slice(sim.step_events());
        }
        all
    }

    /// Position, closing speed and whether it was the ground, of each impact.
    fn impacts(events: &[SimEvent]) -> Vec<(Vec3, f32, bool)> {
        events
            .iter()
            .filter_map(|e| match *e {
                SimEvent::Impact {
                    car,
                    position,
                    speed,
                    ground,
                    normal,
                    impulse,
                    other_car,
                } => {
                    assert!(normal.is_normalized() && impulse > 0.0 && car == 0, "{e:?}");
                    assert_eq!(other_car, None);
                    Some((position, speed, ground))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_crash_reports_one_impact_and_what_broke() {
        let speed = 50.0 / 3.6;
        let mut layout = Layout::default();
        layout.cars[0].pose.position = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let mut sim = CarSim::build(
            layout,
            Vec3::NEG_X * speed,
            Some(model()),
            CarParams::default(),
        );
        let happened = run_collecting(&mut sim, NONE, 120);
        let hits = impacts(&happened);
        assert_eq!(hits.len(), 1, "{hits:?}");
        let (position, closing, ground) = hits[0];
        assert!(!ground);
        assert!((closing - speed).abs() < 1.0, "{closing}");
        // On the wall's face, at bumper height.
        assert!(
            position.x.abs() < 0.05 && (0.1..1.2).contains(&position.y),
            "{position}"
        );
        // The same parts as the log, with the car's position.
        let parts: Vec<CarEvent> = happened
            .iter()
            .filter_map(|e| match *e {
                SimEvent::Part {
                    car,
                    kind,
                    state,
                    position,
                } => {
                    assert!(car == 0 && position.distance(sim.car_pose().position) < 1.0);
                    Some(CarEvent::Part(kind, state))
                }
                _ => None,
            })
            .collect();
        let logged: Vec<CarEvent> = events(&mut sim)
            .into_iter()
            .filter(|e| matches!(e, CarEvent::Part(..)))
            .collect();
        assert!(!parts.is_empty());
        assert_eq!(parts, logged);
        // Panes break at the front; each pane reports each new state once.
        let panes: Vec<(PaneKind, PaneState, Vec3)> = happened
            .iter()
            .filter_map(|e| match *e {
                SimEvent::Pane {
                    car,
                    kind,
                    state,
                    position,
                } => {
                    assert_eq!(car, 0);
                    Some((kind, state, position))
                }
                _ => None,
            })
            .collect();
        assert!(
            panes
                .iter()
                .any(|p| p.0 == PaneKind::Headlight && p.1 == PaneState::Broken)
        );
        for &(_, state, position) in &panes {
            assert_ne!(state, PaneState::Intact);
            assert!(
                position.x > -0.3 && position.x < 5.0 && position.y > 0.0,
                "{position}"
            );
            assert!(position.y < 2.0 && position.z.abs() < 1.2, "{position}");
        }
        // One event per change: a pane goes intact - cracked - broken, or skips a state.
        let changed = sim
            .breakage()
            .panes()
            .iter()
            .filter(|p| p.state != PaneState::Intact)
            .count();
        assert!((changed..=2 * changed).contains(&panes.len()), "{panes:?}");
        // Once still, nothing more happens, and the last step's list is empty.
        assert!(impacts(&run_collecting(&mut sim, NONE, 120)).is_empty());
        assert!(sim.step_events().is_empty());
    }

    #[test]
    fn pushing_on_against_the_wall_is_still_one_impact() {
        let start = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let mut sim = CarSim::with_start(start, Vec3::NEG_X * (15.0 / 3.6));
        let mut happened = run_collecting(&mut sim, NONE, 60);
        happened.extend(run_collecting(&mut sim, THROTTLE, 180));
        let walls: Vec<_> = impacts(&happened).into_iter().filter(|h| !h.2).collect();
        assert_eq!(walls.len(), 1, "{walls:?}");
    }

    #[test]
    fn driving_without_hitting_anything_makes_no_events() {
        let mut sim = settled();
        let mut happened = run_collecting(&mut sim, THROTTLE, 120);
        happened.extend(run_collecting(&mut sim, REVERSE, 150));
        let turn = CarInput {
            left: true,
            handbrake: true,
            ..THROTTLE
        };
        happened.extend(run_collecting(&mut sim, turn, 90));
        assert_eq!(happened, []);
    }

    #[test]
    fn the_drive_status_follows_the_car() {
        let mut sim = settled();
        let rest = sim.drive_status();
        assert_eq!(rest.wheels_on_ground, 4);
        assert!(
            rest.forward_speed.abs() < 0.1 && rest.tyre_slide_speed < 0.3,
            "{rest:?}"
        );
        assert_eq!((rest.scrape_speed, rest.engine_power), (0.0, 1.0));
        run(&mut sim, THROTTLE, 180);
        let driving = sim.drive_status();
        assert!(
            driving.input.throttle && driving.forward_speed > 5.0,
            "{driving:?}"
        );
        assert!(driving.tyre_slide_speed < 1.0, "{driving:?}");
        // A handbrake turn slides the rear tyres.
        let turn = CarInput {
            left: true,
            handbrake: true,
            ..THROTTLE
        };
        let mut slide = 0.0_f32;
        for _ in 0..60 {
            run(&mut sim, turn, 1);
            slide = slide.max(sim.drive_status().tyre_slide_speed);
        }
        assert!(slide > 3.0, "{slide}");
        run(&mut sim, REVERSE, 1);
        assert!(sim.drive_status().input.reverse);
    }

    #[test]
    fn a_car_sliding_on_its_roof_scrapes_and_lands_with_an_impact() {
        let layout = layout_with(
            CarType::Sedan,
            Pose {
                position: Vec3::new(30.0, 0.64 + 0.3, 0.0),
                rotation: CAR_START_ROTATION * Quat::from_rotation_x(std::f32::consts::PI),
            },
        );
        let mut sim = CarSim::build(layout, Vec3::NEG_X * 8.0, None, CarParams::default());
        let mut happened = Vec::new();
        let mut scrape = (0.0_f32, Vec3::ZERO);
        for _ in 0..60 {
            run(&mut sim, NONE, 1);
            happened.extend_from_slice(sim.step_events());
            let status = sim.drive_status();
            if status.scrape_speed > scrape.0 {
                scrape = (status.scrape_speed, status.scrape_position);
            }
            assert_eq!(status.wheels_on_ground, 0);
        }
        assert!(scrape.0 > 4.0 && scrape.1.y.abs() < 0.05, "{scrape:?}");
        let hits = impacts(&happened);
        assert!(!hits.is_empty() && hits.iter().all(|h| h.2), "{hits:?}");
    }

    #[test]
    fn restarts_are_counted_through_resets() {
        let mut sim = CarSim::new();
        assert_eq!(sim.restarts(), 0);
        run(&mut sim, THROTTLE, 10);
        sim.reset();
        assert_eq!(sim.restarts(), 1);
        sim.restore_default();
        sim.place_car(DEFAULT_CAR, Layout::default().cars[0].pose);
        assert_eq!(sim.restarts(), 2);
        assert!(sim.step_events().is_empty());
        assert_eq!(sim.drive_status().input, CarInput::default());
    }

    /// The loaded model sliding sideways into the pillar at `speed` km/h, the pillar on
    /// the side `side` (+1 right, -1 left), with or without the whole-body bending.
    fn side_pole(speed: f32, side: f32, bending: bool) -> CarSim {
        let mut layout = layout_with(
            CarType::Sedan,
            Pose {
                position: Vec3::new(10.0, CAR_REST_HEIGHT, 0.0),
                rotation: Quat::IDENTITY,
            },
        );
        layout.obstacles[0].pose.position = Vec3::new(-50.0, 1.5, 0.0);
        layout.obstacles[1].pose.position = Vec3::new(10.0, 2.0, 2.5 * side);
        let velocity = Vec3::Z * (side * speed / 3.6);
        let mut sim = CarSim::build(layout, velocity, Some(model()), CarParams::default());
        sim.cars[0].lattice.off = !bending;
        run(&mut sim, NONE, 180);
        sim
    }

    /// Stands the car at the near end of the ground facing +x, away from the obstacles.
    fn move_to_a_long_run(sim: &mut CarSim) {
        sim.place_car(
            DEFAULT_CAR,
            Pose {
                position: Vec3::new(-40.0, CAR_REST_HEIGHT, 30.0),
                rotation: Quat::IDENTITY,
            },
        );
        run(sim, NONE, 180);
    }

    /// What `fifty_metres` saw.
    struct Fifty {
        /// How far to the right of the start heading, after 15 m and after 50 m.
        early: f32,
        drift: f32,
        /// Seconds to 50 km/h.
        to_speed: f32,
        /// Mean steering angle of the front left wheel without its bend, to the left.
        counter: f32,
        /// Largest angle between where the car points and where it goes, once moving.
        slide: f32,
    }

    /// Full throttle for 50 m from the car's present heading, or on to 50 km/h if that
    /// takes longer. With `hold` the driver steers back towards the start line.
    fn fifty_metres(sim: &mut CarSim, hold: bool) -> Fifty {
        let start = sim.car_pose();
        let into_start = start.rotation.inverse();
        let toe = sim.wheel_toe()[0];
        let mut to_speed = None;
        let (mut early, mut steered, mut slide) = (None, 0.0, 0.0_f32);
        let mut seen: Option<Fifty> = None;
        for tick in 0..900 {
            let moved = into_start * (sim.car_pose().position - start.position);
            let heading = into_start * (sim.car_pose().rotation * Vec3::X);
            // Where it will be shortly, to the right.
            let error = moved.z + 12.0 * heading.z;
            let input = CarInput {
                left: hold && error > 0.3,
                right: hold && error < -0.3,
                ..THROTTLE
            };
            run(sim, input, 1);
            steered += sim.cars[0].vehicle.wheel_state().nth(2).unwrap_or(0.0) - toe;
            let velocity = sim.car_velocity().0;
            if velocity.length() > 3.0 {
                slide = slide.max(velocity.angle_between(sim.car_pose().rotation * Vec3::X));
            }
            if to_speed.is_none() && forward_speed(sim) > 50.0 / 3.6 {
                to_speed = Some(tick as f32 * DT);
            }
            if let (Some(seen), Some(to_speed)) = (&mut seen, to_speed) {
                seen.to_speed = to_speed;
                break;
            }
            if seen.is_some() {
                continue;
            }
            let moved = into_start * (sim.car_pose().position - start.position);
            if early.is_none() && moved.length() >= 15.0 {
                early = Some(moved.z);
            }
            if moved.length() >= 50.0 {
                seen = Some(Fifty {
                    early: early.unwrap_or(0.0),
                    drift: moved.z,
                    to_speed: to_speed.unwrap_or(f32::INFINITY),
                    counter: steered / (tick + 1) as f32,
                    slide,
                });
                if to_speed.is_some() {
                    break;
                }
            }
        }
        seen.unwrap_or_else(|| panic!("50 m not reached: {}", sim.car_pose().position))
    }

    #[test]
    fn a_bent_frame_pulls_and_slows_the_car_the_more_the_harder_the_hit() {
        let run_of = |speed: f32, side: f32, bending: bool, hold: bool| {
            let mut sim = side_pole(speed, side, bending);
            let toe = sim.wheel_toe();
            move_to_a_long_run(&mut sim);
            // What the drawn front wheels show, to the right of the car's nose.
            let car = sim.car_pose().rotation.inverse();
            let shown = sim
                .hub_poses()
                .map(|hub| -(car * (hub.rotation * Vec3::Z)).x);
            let run = fifty_metres(&mut sim, hold);
            println!(
                "{speed} km/h side {side} bending {bending} hold {hold}: toe {toe:?}, front \
                 drawn {:.1} {:.1} deg right, drift {:.2} m at 15 m and {:.2} m at 50 m, \
                 0-50 in {:.2} s, counter-steer {:.3} rad, slide {:.3} rad",
                shown[0].asin().to_degrees(),
                shown[1].asin().to_degrees(),
                run.early,
                run.drift,
                run.to_speed,
                run.counter,
                run.slide
            );
            (toe, shown, run)
        };
        // Drift and seconds to 50 km/h of the hit before.
        let mut before = (0.0, 0.0);
        // Not 30 km/h: there the frame only just begins to bend (the pull goes from 2 to 12 m
        // within 3 km/h), so a tyre that slows the slide into the pillar by 0.3 km/h more
        // decides. 33 km/h is past that.
        for speed in [20.0, 33.0, 50.0, 88.0] {
            let (_, _, straight) = run_of(speed, 1.0, false, false);
            // Acceleration is measured while the driver holds the car straight.
            let (_, _, held) = run_of(speed, 1.0, true, true);
            let (toe, shown, free) = run_of(speed, 1.0, true, false);
            // Too slight a bend for any pull.
            if speed == 20.0 {
                assert!((free.drift - straight.drift).abs() < 0.3, "{}", free.drift);
                before = (free.drift, held.to_speed);
                continue;
            }
            // Bent towards the right: the front wheels steer right and the rear left, and
            // the car goes where the drawn front wheels point.
            assert!(toe[0] < 0.0 && toe[1] < 0.0, "{toe:?}");
            assert!(toe[2] > 0.0 && toe[3] > 0.0, "{toe:?}");
            assert!(shown[0] > 0.0 && shown[1] > 0.0 && free.drift > 0.0);
            assert!(free.drift > before.0 + 3.0, "{speed}: {}", free.drift);
            assert!(held.to_speed.is_finite() && held.to_speed > before.1 + 0.2);
            before = (free.drift, held.to_speed);
            // It curves, but does not spin.
            assert!(free.slide < 0.25, "{}", free.slide);
            // Counter-steering at a moderate angle holds it.
            assert!(held.drift.abs() < 2.5, "{}", held.drift);
            assert!(held.counter > 0.0 && held.counter < 0.1, "{}", held.counter);
            // The other side pulls the other way, about as far.
            let (_, _, mirrored) = run_of(speed, -1.0, true, false);
            assert!(
                (free.drift + mirrored.drift).abs() < 0.3 * free.drift,
                "{} {}",
                free.drift,
                mirrored.drift
            );
        }
        assert!(before.0 > 20.0, "{}", before.0);
    }

    #[test]
    fn a_bent_frame_turns_leans_and_moves_the_wheels() {
        let (bent, straight) = (side_pole(50.0, 1.0, true), side_pole(50.0, 1.0, false));
        let in_car = |sim: &CarSim| {
            let car = sim.car_pose();
            let into = car.rotation.inverse();
            sim.hub_poses().map(|hub| {
                (
                    into * (hub.position - car.position),
                    into * (hub.rotation * Vec3::Z),
                )
            })
        };
        for (i, ((at, axle), (was, _))) in in_car(&bent).iter().zip(in_car(&straight)).enumerate() {
            let turn = axle.x.asin().to_degrees();
            let lean = (-axle.y).asin().to_degrees();
            println!(
                "wheel {i}: moved {}, turned {turn:.1}, leant {lean:.1}",
                *at - was
            );
            assert!(at.z - was.z > 0.05, "wheel {i}: {}", *at - was);
            // The axle of a wheel turned to the right points back.
            let front = if i < 2 { 1.0 } else { -1.0 };
            assert!(turn * front < -2.0, "wheel {i}: {turn}");
            assert!(lean > 1.5, "wheel {i}: {lean}");
        }
        // The cylinders that fallen parts meet stand as the drawn wheels do.
        for (hub, &handle) in bent.hub_poses().iter().zip(&bent.cars[0].wheel_shapes) {
            let shape = &bent.world.physics.bodies[handle];
            assert!(hub.position.distance(from_rapier(shape.translation())) < 0.01);
            let axis = Quat::from_array(shape.rotation().to_array()) * Vec3::Y;
            assert!(axis.dot(hub.rotation * Vec3::Z) > 0.999);
        }
    }

    #[test]
    fn a_wall_or_a_tap_bends_no_wheel_through_the_frame() {
        let mut wall = crash_model(50.0);
        let mut tap = side_pole(8.0, 1.0, true);
        for sim in [&mut wall, &mut tap] {
            assert_eq!(sim.cars[0].lattice.version(), 0);
            let params = sim.cars[0].params.driving_damage;
            for wheel in sim.cars[0].drive.wheels(&params) {
                assert_eq!(
                    (wheel.shift, wheel.shown_toe, wheel.scrub),
                    (Vec3::ZERO, 0.0, 0.0)
                );
            }
            assert_eq!(
                sim.cars[0].drive.drive_share(&params),
                sim.cars[0].drive.power
            );
        }
    }

    #[test]
    fn the_bend_is_drawn_and_repaired_by_reset() {
        let (bent, mut straight) = (side_pole(50.0, 1.0, true), side_pole(50.0, 1.0, false));
        assert_eq!(straight.body_shown(), &straight.body().points[..]);
        assert_ne!(bent.state_hash(), straight.state_hash());
        // The same hit gives the same state.
        assert_eq!(bent.state_hash(), side_pole(50.0, 1.0, true).state_hash());
        // What is drawn is bent: the ends towards the pillar.
        let moved = |i: usize| bent.body_shown()[i] - bent.body().points[i];
        for (i, rest) in bent.body_rest().iter().enumerate() {
            if rest.x.abs() > 2.0 {
                assert!(moved(i).z > 0.08, "{rest} {}", moved(i));
            }
            assert!(
                moved(i).z > -1e-3,
                "away from the pillar: {rest} {}",
                moved(i)
            );
        }
        // A part that came off is drawn bent, but where its collision shape is.
        let mut bending_parts = 0;
        for part in bent.detachable_parts() {
            if part.state() == PartState::Attached {
                continue;
            }
            bending_parts += 1;
            assert_eq!(part.drawn().len(), part.points().len());
            assert_ne!(part.drawn(), part.points());
        }
        assert!(bending_parts > 0);
        // Reset makes the car straight again.
        straight.reset();
        let mut bent = bent;
        bent.reset();
        assert_eq!(bent.body_shown(), bent.body_rest());
        assert_eq!(bent.wheel_toe(), [0.0; WHEEL_COUNT]);
        let params = bent.cars[0].params.driving_damage;
        assert_eq!(
            bent.cars[0].drive.wheels(&params),
            [Default::default(); WHEEL_COUNT]
        );
        assert_eq!(bent.state_hash(), straight.state_hash());
    }
    /// The shipped scene `scenes/<name>.json`, started and run for 300 ticks.
    fn prop_scene(name: &str, kind: Option<ObstacleKind>) -> CarSim {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../scenes/{name}.json"));
        let mut scene = crate::scene_file::load_file(&path).expect("the scene loads");
        if let Some(kind) = kind {
            scene.obstacles[0].kind = kind;
        }
        let mut sim = CarSim::with_model(model());
        scene.start(&mut sim);
        run(&mut sim, NONE, 300);
        sim
    }

    /// The deepest movement of the dented body among the points whose rest place `at` takes.
    fn deepest(sim: &CarSim, at: impl Fn(Vec3) -> bool) -> f32 {
        let points = sim.body().points.iter().zip(sim.body_rest());
        points
            .filter(|&(_, &rest)| at(rest))
            .map(|(point, &rest)| point.distance(rest))
            .fold(0.0, f32::max)
    }

    #[test]
    fn each_prop_scene_dents_the_car_and_stops_it() {
        for name in [
            "test-thin-side",
            "test-thin-front",
            "test-offset-front",
            "test-low-side",
        ] {
            let sim = prop_scene(name, None);
            let block = sim.layout().obstacles[0].pose.position;
            let car = sim.car_pose().position;
            let dent = deepest(&sim, |_| true);
            println!(
                "{name}: dent {dent:.3} m, car at {car}, {:?}",
                sim.cars[0].report
            );
            assert!(sim.cars[0].hits >= 1 && dent > 0.2, "{name}: {dent}");
            if name.ends_with("front") {
                assert!(car.x < block.x - 1.0, "{name}: {car}");
            } else {
                // The low block tips the car onto itself but does not let it across.
                assert!(car.z < block.z + 0.5, "{name}: {car}");
            }
        }
    }

    #[test]
    fn the_thin_pillar_leaves_a_narrower_dent_than_the_pillar() {
        let thin = prop_scene("test-thin-side", None);
        let thick = prop_scene("test-thin-side", Some(ObstacleKind::Pillar));
        // Beside the thin post, where the thick one still presses.
        let beside = |rest: Vec3| rest.z > 0.75 && (0.35..0.5).contains(&rest.x.abs());
        let (thin, thick) = (deepest(&thin, beside), deepest(&thick, beside));
        println!("beside the post: thin {thin:.3} m, pillar {thick:.3} m");
        assert!(thin < 0.8 * thick, "{thin} {thick}");
    }

    #[test]
    fn the_narrow_barrier_crushes_its_side_of_the_nose_more() {
        let sim = prop_scene("test-offset-front", None);
        let struck = deepest(&sim, |rest| rest.x > 1.8 && rest.z > 0.4);
        let other = deepest(&sim, |rest| rest.x > 1.8 && rest.z < -0.4);
        println!("offset hit: struck side {struck:.3} m, other {other:.3} m");
        assert!(struck > 1.5 * other, "{struck} {other}");
    }

    /// The loaded model driven at `speed` km/h into the pillar standing ahead of it.
    fn front_pole(speed: f32) -> CarSim {
        let mut layout = layout_with(
            CarType::Sedan,
            Pose {
                position: Vec3::new(10.0, CAR_REST_HEIGHT, 0.0),
                rotation: Quat::IDENTITY,
            },
        );
        layout.obstacles[0].pose.position = Vec3::new(-50.0, 1.5, 0.0);
        layout.obstacles[1].pose.position = Vec3::new(13.5, 2.0, 0.0);
        let velocity = Vec3::X * (speed / 3.6);
        CarSim::build(layout, velocity, Some(model()), CarParams::default())
    }

    /// Whether the point `at` of the car frame is inside a collision hull of the body.
    fn in_hulls(sim: &CarSim, at: Vec3) -> bool {
        sim.cars[0].parts.iter().any(|part| {
            let shape = sim.world.physics.colliders[part.collider].shape();
            shape.contains_local_point(to_rapier(at))
        })
    }

    /// The drawn point of an end of the car that reaches furthest to the right.
    fn bent_tail(sim: &CarSim) -> Vec3 {
        let points = sim.body_shown().iter().zip(sim.body_rest());
        points
            .filter(|&(_, rest)| rest.x < -1.5)
            .map(|(&shown, _)| shown)
            .max_by(|a, b| a.z.total_cmp(&b.z))
            .expect("the body has a tail")
    }

    #[test]
    fn the_collision_hulls_take_the_bend_of_the_drawn_body() {
        let mut sim = side_pole(50.0, 1.0, true);
        run(&mut sim, NONE, 120);
        assert!(
            sim.cars[0]
                .hull_bend
                .state()
                .eq(sim.cars[0].lattice.state())
        );
        for part in &sim.cars[0].parts {
            for (&point, &rest) in part.points.iter().zip(&part.rest) {
                let given = part
                    .rest
                    .iter()
                    .position(|&r| r == rest)
                    .map(|i| part.shape_points[i])
                    .expect("its own point");
                let wanted = point + sim.cars[0].lattice.offset(rest);
                assert!(given.distance(wanted) < 0.005, "{given} {wanted}");
            }
        }
        // How far right the hulls reach beside the drawn tail: as much further as the
        // drawn tail itself does (the hulls are coarser than the body, bent or not).
        let straight = side_pole(50.0, 1.0, false);
        let reach = |sim: &CarSim| {
            let tail = bent_tail(sim);
            let mut z = 2.0;
            while z > 0.0 && !in_hulls(sim, tail.with_z(z)) {
                z -= 0.005;
            }
            (tail.z, z)
        };
        let ((drawn, hulls), (was_drawn, was_hulls)) = (reach(&sim), reach(&straight));
        println!("tail: drawn {was_drawn} to {drawn}, hulls {was_hulls} to {hulls}");
        assert!(drawn - was_drawn > 0.2, "{drawn} {was_drawn}");
        assert!(
            ((drawn - was_drawn) - (hulls - was_hulls)).abs() < 0.08,
            "{hulls} {was_hulls}"
        );
        assert!((0.0..0.12).contains(&(drawn - hulls)), "{drawn} {hulls}");
        // Reset gives the original hulls back.
        sim.reset();
        let fresh = CarSim::with_model(model());
        for (part, new) in sim.cars[0].parts.iter().zip(&fresh.cars[0].parts) {
            let aabb = |sim: &CarSim, p: &CollisionPart| {
                sim.world.physics.colliders[p.collider]
                    .shape()
                    .compute_local_aabb()
            };
            assert_eq!(aabb(&sim, part), aabb(&fresh, new));
            assert_eq!(part.shape_points, new.rest);
        }
        assert!(sim.cars[0].hull_bend.state().all(|v| v == 0.0));
    }

    #[test]
    fn a_second_obstacle_touches_the_bent_end_where_it_is_drawn() {
        for (gap, touches) in [(-0.12, true), (0.06, false)] {
            let mut sim = side_pole(50.0, 1.0, true);
            move_to_a_long_run(&mut sim);
            let pose = sim.car_pose();
            let tail = bent_tail(&sim);
            let at = pose.position + pose.rotation * tail;
            // A wall along x, its near face `gap` beyond the drawn tail.
            let wall = Pose {
                position: Vec3::new(at.x, 1.5, at.z + gap + 0.5),
                rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            };
            let bend: Vec<f32> = sim.cars[0].lattice.state().collect();
            sim.add_obstacle(ObstacleKind::Wall, wall)
                .expect("there is room for a wall");
            let index = sim.world.props().len() - 1;
            let mut touched = false;
            for _ in 0..3 {
                run(&mut sim, NONE, 1);
                touched |= contacts_of(&sim.cars[0].contacts, index).any(|c| c.impulse > 0.0);
            }
            assert_eq!(touched, touches, "gap {gap}");
            assert!(sim.cars[0].lattice.state().eq(bend.iter().copied()));
        }
    }

    #[test]
    fn pushing_on_against_a_prop_bends_the_car_no_further() {
        for mut sim in [front_pole(50.0), front_pole(30.0)] {
            run(&mut sim, NONE, 300);
            run(&mut sim, THROTTLE, 120);
            let (hits, bend): (u32, Vec<f32>) =
                (sim.cars[0].hits, sim.cars[0].lattice.state().collect());
            run(&mut sim, THROTTLE, 600);
            assert_eq!(sim.cars[0].hits, hits);
            assert!(sim.cars[0].lattice.state().eq(bend.iter().copied()));
            let (linear, _) = sim.car_velocity();
            assert!(linear.with_y(0.0).length() < 0.1, "{linear}");
        }
    }

    #[test]
    fn a_part_that_came_off_collides_as_it_is_drawn() {
        let mut off = 0;
        for mut sim in [front_pole(88.0), side_pole(88.0, 1.0, true)] {
            run(&mut sim, NONE, 120);
            for part in sim.detachable_parts() {
                if part.state() != PartState::Off {
                    continue;
                }
                off += 1;
                let members = sim.cars[0].detachable.members(part.kind());
                let (low, high) = members.iter().map(|&i| part.drawn()[i]).fold(
                    (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
                    |(low, high), p| (low.min(p), high.max(p)),
                );
                let body = &sim.world.physics.bodies[part.body().expect("a part that is off")];
                let aabb = sim.world.physics.colliders[body.colliders()[0]]
                    .shape()
                    .compute_local_aabb();
                // The shape also reaches as far inwards as the part is thick.
                let thick = part.kind().inward().abs() + Vec3::splat(0.001);
                let (min, max) = (from_rapier(aabb.mins), from_rapier(aabb.maxs));
                assert!((min - low).abs().cmple(thick).all(), "{min} {low}");
                assert!((max - high).abs().cmple(thick).all(), "{max} {high}");
            }
        }
        assert!(off > 0);
    }

    /// Runs `sim` for 10 s: the speed stays bounded, the state finite, and at the end the
    /// car rests and its bend no longer grows.
    /// The largest scuff, scratch and chip of the paint among the points whose rest place
    /// `at` takes.
    fn wear(sim: &CarSim, at: impl Fn(Vec3) -> bool) -> [f32; 3] {
        let paint = &sim.cars[0].paint;
        let mut most = [0.0_f32; 3];
        for (i, &rest) in sim.cars[0].rest.iter().enumerate() {
            if at(rest) {
                most[0] = most[0].max(paint.scuff()[i]);
                most[1] = most[1].max(paint.scratch()[i]);
                most[2] = most[2].max(paint.chip()[i]);
            }
        }
        most
    }

    /// Prints how many points carry how much of each kind of paint damage.
    fn print_wear(name: &str, sim: &CarSim) {
        let paint = &sim.cars[0].paint;
        let count = |values: &[f32], low: f32| values.iter().filter(|&&v| v > low).count();
        for (kind, values) in [
            ("scuff", paint.scuff()),
            ("scratch", paint.scratch()),
            ("chip", paint.chip()),
        ] {
            let most = values.iter().copied().fold(0.0, f32::max);
            println!(
                "{name} {kind}: max {most:.3}, >0.05 {}, >0.3 {}, >1 {}",
                count(values, 0.05),
                count(values, 0.3),
                count(values, 1.0)
            );
        }
    }

    #[test]
    fn paint_wears_little_in_a_tap_and_much_at_the_dent_of_a_hard_hit() {
        let tap = crash_model(10.0);
        print_wear("tap", &tap);
        let [scuff, scratch, chip] = wear(&tap, |_| true);
        assert!(scuff > 0.0 && scuff < 0.15, "tap: {scuff}");
        assert!(scratch < 0.05 && chip < 0.01, "tap: {scratch} {chip}");

        let side = side_pole(50.0, 1.0, true);
        print_wear("side pole 50", &side);
        let [scuff, _, chip] = wear(&side, |_| true);
        assert!(scuff > 0.8 && chip > 0.6, "side: {scuff} {chip}");
        // At the pillar (the middle of the right side), not on the far side or the ends.
        let [far_scuff, _, far_chip] = wear(&side, |rest| rest.z < 0.0 || rest.x.abs() > 1.6);
        assert!(far_scuff < 0.2 && far_chip < 0.1, "{far_scuff} {far_chip}");

        let wall = crash_model(50.0);
        print_wear("wall 50", &wall);
        let [scuff, _, chip] = wear(&wall, |rest| rest.x > 1.2);
        assert!(scuff > 0.5 && chip > 0.3, "wall: {scuff} {chip}");
        let [behind_scuff, _, behind_chip] = wear(&wall, |rest| rest.x < 0.6);
        assert!(
            behind_scuff < 0.1 && behind_chip < 0.05,
            "{behind_scuff} {behind_chip}"
        );
    }

    #[test]
    fn parts_that_come_off_keep_their_paint_and_reset_clears_it() {
        let mut sim = crash_model(70.0);
        assert_eq!(state_of(&sim, PartKind::FrontBumper), PartState::Off);
        let bumper: Vec<usize> = sim.cars[0]
            .paint
            .part_points(PartKind::FrontBumper)
            .iter()
            .map(|&i| i as usize)
            .collect();
        let chipped = |sim: &CarSim| {
            bumper
                .iter()
                .map(|&i| sim.cars[0].paint.chip()[i])
                .collect::<Vec<_>>()
        };
        let before = chipped(&sim);
        assert!(
            before.iter().any(|&c| c > 0.5),
            "the bumper's edge is chipped"
        );
        // Driving back into the wall dents the body further, not the bumper lying there.
        run(&mut sim, REVERSE, 60);
        run(&mut sim, THROTTLE, 120);
        let after = chipped(&sim);
        assert!(before.iter().zip(&after).all(|(b, a)| a >= b));
        sim.reset();
        assert_eq!(sim.cars[0].paint.version(), 0);
        assert_eq!(wear(&sim, |_| true), [0.0; 3]);
    }

    #[test]
    fn a_car_sliding_on_its_roof_scratches_the_roof_along_the_slide() {
        let layout = layout_with(
            CarType::Sedan,
            Pose {
                position: Vec3::new(30.0, 0.64 + 0.3, 0.0),
                rotation: CAR_START_ROTATION * Quat::from_rotation_x(std::f32::consts::PI),
            },
        );
        let mut sim = CarSim::build(layout, Vec3::NEG_X * 8.0, None, CarParams::default());
        run(&mut sim, NONE, 60);
        print_wear("roof slide", &sim);
        let roof = |rest: Vec3| rest.y > 0.3;
        let [_, scratch, _] = wear(&sim, roof);
        assert!(scratch > 0.5, "{scratch}");
        // The underside and the sills are up in the air (the nose, lower than the roof,
        // touches too).
        let [_, below, _] = wear(&sim, |rest| rest.y < -0.2);
        assert!(below < 0.05, "{below}");
        // Across the lines is across the car: it slid along its length.
        for (i, &rest) in sim.cars[0].rest.iter().enumerate() {
            if roof(rest) && sim.cars[0].paint.scratch()[i] > 0.3 {
                assert!(
                    sim.cars[0].paint.across()[i].z.abs() > 0.8,
                    "{}",
                    sim.cars[0].paint.across()[i]
                );
            }
        }
    }

    fn assert_calm(name: &str, mut sim: CarSim) {
        let start = sim.car_velocity().0.length();
        let (mut fastest, mut spin, mut rise) = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut after = 0.0_f32;
        for _ in 0..600 {
            run(&mut sim, NONE, 1);
            let (linear, angular) = sim.car_velocity();
            assert!(linear.is_finite() && angular.is_finite(), "{name}");
            assert!(sim.car_pose().position.is_finite(), "{name}");
            fastest = fastest.max(linear.length());
            spin = spin.max(angular.length());
            rise = rise.max(linear.y);
            if sim.cars[0].hit.is_none() && sim.cars[0].hits > 0 {
                after = after.max(linear.length());
            }
        }
        let bend: Vec<f32> = sim.cars[0].lattice.state().collect();
        let rested = sim.car_pose().position;
        run(&mut sim, NONE, 300);
        let (linear, angular) = sim.car_velocity();
        println!(
            "{name}: fastest {fastest:.2} of {start:.2}, spin {spin:.2}, rise {rise:.2}, after              the hit {after:.2}, end {:.3} and {:.3}, hits {}, bend {}, at {}",
            linear.length(),
            angular.length(),
            sim.cars[0].hits,
            sim.cars[0].lattice.version(),
            sim.car_pose().position,
        );
        assert!(fastest < start + 1.0, "{name}: {fastest}");
        // The suspension leaves a small vertical velocity on a car at rest, so height is
        // judged by the position.
        assert!(
            linear.with_y(0.0).length() < 0.05 && angular.length() < 0.05,
            "{name}: {linear} {angular}"
        );
        let drift = sim.car_pose().position.distance(rested);
        assert!(drift < 0.05, "{name}: {drift}");
        assert!(
            sim.cars[0].lattice.state().eq(bend.iter().copied()),
            "{name}"
        );
        assert!(
            sim.cars[0]
                .hull_bend
                .state()
                .eq(sim.cars[0].lattice.state()),
            "{name}"
        );
    }

    #[test]
    fn bent_hulls_stay_calm_after_hits() {
        for name in [
            "test-thin-side",
            "test-thin-front",
            "test-offset-front",
            "test-low-side",
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../scenes/{name}.json"));
            let scene = crate::scene_file::load_file(&path).expect("the scene loads");
            let mut sim = CarSim::with_model(model());
            scene.start(&mut sim);
            assert_calm(name, sim);
        }
        for speed in [30.0, 50.0, 88.0] {
            let mut side = side_pole(speed, 1.0, true);
            side.reset();
            assert_calm(&format!("side pillar {speed}"), side);
            assert_calm(&format!("front pillar {speed}"), front_pole(speed));
        }
    }

    #[test]
    fn the_car_views_read_the_cars_of_the_scene() {
        let mut sim = CarSim::new();
        sim.launch(Vec3::new(-14.0, 0.0, 0.0));
        for tick in 0..120 {
            sim.step(scripted_input(tick));
        }
        assert_eq!(sim.cars().len(), 1);
        assert_eq!(sim.driven_index(), 0);
        let view = sim.cars().next().expect("the scene has a car");
        let driven = sim.driven_car();
        assert_eq!(view.pose(), sim.car_pose());
        assert_eq!(driven.wheel_poses(), sim.wheel_poses());
        assert_eq!(driven.hub_poses(), sim.hub_poses());
        assert_eq!(view.car_type(), sim.car_type());
        assert!(std::ptr::eq(view.body(), sim.body()));
        assert!(std::ptr::eq(view.body_shown(), sim.body_shown()));
        assert!(std::ptr::eq(view.body_rest(), sim.body_rest()));
        assert!(std::ptr::eq(view.lattice(), &sim.cars[0].lattice));
        assert_eq!(view.damage_version(), sim.damage_version());
        assert_eq!(view.parts_version(), sim.cars[0].detachable.version());
        assert_eq!(view.breakage().version(), sim.breakage().version());
        assert_eq!(view.paint().version(), sim.paint().version());
        for part in view.detachable_parts() {
            assert_eq!(view.part_pose(part), sim.part_pose(part));
        }
    }

    // ---- Several cars in one world (step 5 of the multi-car plan) ----

    /// A pose at rest height at (x, z) facing the wall like the first car.
    fn spot(x: f32, z: f32) -> Pose {
        Pose {
            position: Vec3::new(x, CAR_REST_HEIGHT, z),
            rotation: CAR_START_ROTATION,
        }
    }

    /// The sedan of the default scene and a crossover 10 m to its side, both from their
    /// models.
    fn two_cars() -> CarSim {
        let mut sim = CarSim::with_model(model());
        let added = sim.add_car_built(
            CarType::Crossover,
            spot(CAR_START.x, 10.0),
            Some(crossover_model()),
            CarParams::default(),
        );
        assert_eq!(added, Ok(1));
        sim
    }

    fn pose_of(sim: &CarSim, index: usize) -> Pose {
        sim.cars().nth(index).expect("there is such a car").pose()
    }

    fn speed_of(sim: &CarSim, index: usize) -> f32 {
        sim.cars()
            .nth(index)
            .expect("there is such a car")
            .velocity()
            .0
            .length()
    }

    /// Gives car `index` the velocity `velocity`, whichever car is driven.
    fn launch_car(sim: &mut CarSim, index: usize, velocity: Vec3) {
        let driven = sim.driven_index();
        assert!(sim.set_driven(index));
        sim.launch(velocity);
        assert!(sim.set_driven(driven));
    }

    #[test]
    fn two_cars_share_one_world_in_spawn_order() {
        let sim = two_cars();
        assert_eq!((sim.car_count(), sim.driven_index()), (2, 0));
        let index = |h: RigidBodyHandle| h.into_raw_parts().0;
        let boxes = sim.world.props().len() as u32;
        // The first car's body, 14 hulls and 4 wheel cylinders, then the second's.
        assert_eq!(index(sim.cars[0].car), boxes);
        assert_eq!(index(sim.cars[1].car), boxes + 1 + 4);
        assert_eq!(sim.hulls.len(), 28);
        assert_eq!(sim.layout().cars.len(), 2);
        assert_eq!(sim.layout().cars[1].car_type, CarType::Crossover);
        assert_eq!(sim.layout().cars[1].number, 1);
        assert_eq!(sim.car_name(0), "sedan 1");
        assert_eq!(sim.car_name(1), "crossover 1");
        assert_eq!(sim.cars().map(|c| c.index()).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(
            sim.cars().nth(1).map(|c| c.car_type()),
            Some(CarType::Crossover)
        );
    }

    #[test]
    fn two_cars_stay_on_the_ground_and_the_undriven_one_coasts_to_rest() {
        let mut sim = two_cars();
        // The second car rolls on at 3 m/s while the first is driven slowly.
        launch_car(&mut sim, 1, Vec3::NEG_X * 3.0);
        let mut slowest = f32::MAX;
        for tick in 0..2400 {
            sim.step(if tick < 60 { THROTTLE } else { NONE });
            for index in 0..2 {
                let pose = pose_of(&sim, index);
                assert!(pose.position.is_finite() && pose.rotation.is_finite());
                assert!(
                    (pose.position.y - CAR_REST_HEIGHT).abs() < 0.25,
                    "car {index} at {}",
                    pose.position
                );
            }
            if tick == 60 {
                slowest = speed_of(&sim, 1);
            }
        }
        // It slowed down by itself, was held by the handbrake below `PARKED_SPEED`, and stays
        // (the velocity of a car at rest on its suspension is not exactly zero).
        assert!(slowest > 1.0, "{slowest}");
        assert!(speed_of(&sim, 1) < 0.1, "{}", speed_of(&sim, 1));
        let there = pose_of(&sim, 1);
        for _ in 0..120 {
            sim.step(NONE);
        }
        assert!(pose_of(&sim, 1).position.distance(there.position) < 0.02);
        // The driven one answered the input.
        assert!(pose_of(&sim, 0).position.x < CAR_START.x - 0.5);
        // The cars did not touch: nothing is dented.
        assert!(sim.cars().all(|c| c.damage_version() == 0));
    }

    #[test]
    fn a_car_pushed_by_another_moves_without_damage_to_either() {
        let mut sim = CarSim::with_model(model());
        // A second sedan right ahead of the first, parked.
        let ahead = spot(CAR_START.x - 7.0, 0.0);
        assert_eq!(
            sim.add_car_built(CarType::Sedan, ahead, Some(model()), CarParams::default()),
            Ok(1)
        );
        let mut touched = false;
        // Far enough from the wall (43 m) that the pushed car does not reach it.
        for _ in 0..360 {
            sim.step(THROTTLE);
            touched |= sim.cars[0]
                .contacts
                .iter()
                .any(|c| matches!(c.other, Other::Car { car: 1, .. }));
            touched |= sim.cars[1]
                .contacts
                .iter()
                .any(|c| matches!(c.other, Other::Car { car: 0, .. }));
        }
        assert!(touched, "no contact between the cars was recorded");
        let moved = ahead.position.x - pose_of(&sim, 1).position.x;
        assert!(moved > 2.0, "the car ahead moved {moved} m");
        assert!(
            pose_of(&sim, 1).position.x > 10.0,
            "{}",
            pose_of(&sim, 1).position
        );
        // No damage between cars, and the driven car did not stop at the other.
        assert!(sim.cars().all(|c| c.damage_version() == 0));
        assert!(sim.cars().all(|c| c.breakage().version() == 0));
        assert!(sim.step_events().iter().all(|e| e.car() < 2));
    }

    #[test]
    fn a_car_lying_on_another_counts_as_touching_for_the_air() {
        let mut sim = CarSim::with_model(model());
        // A second car dropped onto the roof of the first, over the hulls: the contact
        // with the other car must keep the flight moment off it. From low enough that it
        // dents nothing (from 1.9 m it lands at 3.9 m/s and leaves a few millimetres).
        let roof = pose_of(&sim, 0).position + Vec3::Y * 1.7;
        let pose = Pose {
            position: roof,
            rotation: CAR_START_ROTATION,
        };
        assert_eq!(
            sim.add_car_built(CarType::Sedan, pose, Some(model()), CarParams::default()),
            Ok(1)
        );
        let mut recorded = false;
        for _ in 0..180 {
            sim.step(NONE);
            recorded |= sim.cars[1]
                .contacts
                .iter()
                .any(|c| matches!(c.other, Other::Car { car: 0, .. }) && c.impulse > 0.0);
        }
        assert!(
            recorded,
            "the upper car recorded no contact with the lower one"
        );
        assert!(sim.cars().all(|c| c.damage_version() == 0));
    }

    #[test]
    fn the_driven_car_gets_the_input_and_tab_cycles_through_the_cars() {
        let mut sim = two_cars();
        assert!(sim.add_car(CarType::Sedan, spot(CAR_START.x, 20.0)).is_ok());
        assert_eq!(sim.car_name(2), "sedan 2");
        sim.cycle_driven();
        assert_eq!(sim.driven_index(), 1);
        assert_eq!(sim.car_type(), CarType::Crossover);
        let before: Vec<Vec3> = (0..3).map(|i| pose_of(&sim, i).position).collect();
        for _ in 0..120 {
            sim.step(THROTTLE);
        }
        let moved: Vec<f32> = (0..3)
            .map(|i| pose_of(&sim, i).position.distance(before[i]))
            .collect();
        assert!(
            moved[1] > 1.0 && moved[0] < 0.05 && moved[2] < 0.05,
            "{moved:?}"
        );
        // The driven one reports its own drive status; the accessors follow it.
        assert!(sim.drive_status().input.throttle);
        assert!(
            !sim.cars()
                .next()
                .expect("a car")
                .drive_status()
                .input
                .throttle
        );
        assert_eq!(sim.car_pose(), pose_of(&sim, 1));
        // The layout keeps the driven car.
        assert_eq!(sim.layout().driven, sim.layout().cars[1].id);
        sim.cycle_driven();
        sim.cycle_driven();
        assert_eq!(sim.driven_index(), 0);
        assert!(!sim.set_driven(3));
        assert_eq!(sim.driven_index(), 0);
        assert!(sim.set_driven(2));
        assert_eq!(sim.driven_index(), 2);
    }

    #[test]
    fn a_scene_holds_at_most_max_cars() {
        let mut sim = CarSim::new();
        for i in 1..MAX_CARS {
            assert_eq!(
                sim.add_car(CarType::Sedan, spot(CAR_START.x, 10.0 * i as f32)),
                Ok(i)
            );
        }
        assert_eq!(sim.car_count(), MAX_CARS);
        assert_eq!(
            sim.add_car(CarType::Crossover, spot(CAR_START.x, 50.0)),
            Err(TooManyCars)
        );
        assert_eq!(sim.car_count(), MAX_CARS);
        assert_eq!(sim.layout().cars.len(), MAX_CARS);
        assert!(TooManyCars.to_string().contains(&MAX_CARS.to_string()));
        for _ in 0..30 {
            sim.step(NONE);
        }
    }

    #[test]
    fn a_car_can_be_removed_but_not_the_last() {
        let mut sim = CarSim::new();
        assert!(!sim.remove_car(0));
        assert!(
            sim.add_car(CarType::Crossover, spot(CAR_START.x, 10.0))
                .is_ok()
        );
        assert!(sim.add_car(CarType::Sedan, spot(CAR_START.x, 20.0)).is_ok());
        let bodies = sim.world.physics.bodies.len();
        assert!(sim.set_driven(2));
        let (roster, last) = (sim.roster(), pose_of(&sim, 2));
        assert!(!sim.remove_car(3));
        // Out the middle one: the driven car keeps its place among the others.
        assert!(sim.remove_car(1));
        assert!(sim.roster() > roster);
        assert_eq!((sim.car_count(), sim.driven_index()), (2, 1));
        assert_eq!(sim.world.physics.bodies.len(), bodies - 5);
        assert_eq!(sim.car_pose(), last);
        assert_eq!(sim.layout().cars.len(), 2);
        assert_eq!(sim.layout().cars[1].car_type, CarType::Sedan);
        assert_eq!(sim.car_name(1), "sedan 2");
        assert_eq!(sim.cars().map(|c| c.index()).collect::<Vec<_>>(), [0, 1]);
        for _ in 0..60 {
            sim.step(THROTTLE);
        }
        // Out the first: the next moves up and the driven index stays valid.
        assert!(sim.remove_car(0));
        assert_eq!((sim.car_count(), sim.driven_index()), (1, 0));
        assert_eq!(sim.layout().cars.len(), 1);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Sedan);
        assert_eq!(sim.car_name(0), "sedan 2");
        assert!(!sim.remove_car(0));
        sim.step(NONE);
        sim.reset();
        assert_eq!(sim.car_count(), 1);
    }

    #[test]
    fn a_reset_rebuilds_all_cars_from_the_layout_and_keeps_the_driven_one() {
        let mut sim = two_cars();
        assert!(sim.set_driven(1));
        // Wreck the first car against the wall, and move the second.
        launch_car(&mut sim, 0, Vec3::NEG_X * 20.0);
        for _ in 0..300 {
            sim.step(THROTTLE);
        }
        assert!(sim.cars().next().expect("a car").damage_version() > 0);
        assert!(
            pose_of(&sim, 1)
                .position
                .distance(sim.layout().cars[1].pose.position)
                > 1.0
        );
        let restarts = sim.restarts();
        sim.reset();
        assert_eq!(sim.restarts(), restarts + 1);
        assert_eq!((sim.car_count(), sim.driven_index()), (2, 1));
        assert_eq!(pose_of(&sim, 0), sim.layout().cars[0].pose);
        assert_eq!(pose_of(&sim, 1), sim.layout().cars[1].pose);
        assert!(sim.cars().all(|c| c.damage_version() == 0));
        assert_eq!(
            sim.cars().nth(1).map(|c| c.car_type()),
            Some(CarType::Crossover)
        );
        assert!(sim.cars().all(|c| c.model().is_some()));
        // The scene is as a freshly built one: the same hash after the same steps.
        let fresh = |sim: &mut CarSim| {
            for tick in 0..300 {
                sim.step(scripted_input(tick));
            }
            sim.state_hash()
        };
        let mut again = two_cars();
        assert!(again.set_driven(1));
        assert_eq!(fresh(&mut sim), fresh(&mut again));
        // Backspace: the default scene, one sedan, driven.
        sim.restore_default();
        assert_eq!((sim.car_count(), sim.driven_index()), (1, 0));
        assert_eq!(sim.layout().cars.len(), 1);
        assert_eq!(sim.layout(), &Layout::default());
        // Undo brings the second car back (a layout set from outside).
        let mut with_extra = Layout::default();
        with_extra.cars.push(CarSpawn {
            id: CarId(ObjectId::from_raw(9)),
            car_type: CarType::Crossover,
            number: 1,
            pose: spot(CAR_START.x, 10.0),
            launch: Launch::default(),
        });
        sim.set_layout(&with_extra);
        assert_eq!(sim.car_count(), 2);
        assert_eq!(
            sim.cars().nth(1).map(|c| c.car_type()),
            Some(CarType::Crossover)
        );
        assert!(sim.cars().nth(1).is_some_and(|c| c.model().is_some()));
        assert_eq!(sim.layout(), &with_extra);
        sim.set_layout(&Layout::default());
        assert_eq!(sim.car_count(), 1);
    }

    #[test]
    fn the_events_of_every_car_name_their_car() {
        let mut sim = CarSim::with_model(model());
        // A second sedan sent into the wall at the side of the first, which stays parked.
        let pose = spot(2.6, 3.0);
        assert!(
            sim.add_car_built(CarType::Sedan, pose, Some(model()), CarParams::default())
                .is_ok()
        );
        launch_car(&mut sim, 1, Vec3::NEG_X * (50.0 / 3.6));
        let happened = run_collecting(&mut sim, NONE, 120);
        let impacts: Vec<&SimEvent> = happened
            .iter()
            .filter(|e| matches!(e, SimEvent::Impact { ground: false, .. }))
            .collect();
        assert_eq!(impacts.len(), 1, "{impacts:?}");
        assert_eq!(impacts[0].car(), 1);
        assert!(
            happened
                .iter()
                .any(|e| matches!(e, SimEvent::Part { car: 1, .. }))
        );
        assert!(
            happened.iter().all(|e| e.car() == 1),
            "the parked car reported something"
        );
        assert!(sim.cars().next().expect("a car").damage_version() == 0);
        assert!(sim.cars().nth(1).expect("a car").damage_version() > 0);
    }

    #[test]
    fn the_hash_with_a_second_car_differs_and_repeats() {
        let run = |extra: Option<CarType>| {
            let mut sim = CarSim::with_model(model());
            if let Some(car_type) = extra {
                let kit = match car_type {
                    CarType::Sedan => model(),
                    CarType::Crossover => crossover_model(),
                };
                let pose = spot(CAR_START.x, 10.0);
                assert!(
                    sim.add_car_built(car_type, pose, Some(kit), CarParams::default())
                        .is_ok()
                );
            }
            for tick in 0..400 {
                sim.step(scripted_input(tick));
            }
            sim.state_hash()
        };
        let one = run(None);
        assert_eq!(one, run(None));
        for extra in [CarType::Sedan, CarType::Crossover] {
            let two = run(Some(extra));
            assert_ne!(one, two);
            assert_eq!(two, run(Some(extra)));
        }
        assert_ne!(run(Some(CarType::Sedan)), run(Some(CarType::Crossover)));
    }

    /// The scripted 1,000 ticks of `--car --scene scenes/<name>.json --headless-hash`,
    /// for every file in `scenes/` (a file without a recorded value fails), built the way the binary builds them, keep their recorded values: those of Windows
    /// since the engine's own wheels are the default (2026-12-23), before that the same on
    /// Windows and Linux (x86-64). With `test-offset-front` they guard that: before the
    /// engine's math came from `libm`, its parts ended elsewhere on Linux.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_scripted_runs_of_every_scene_keep_their_recorded_hashes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let assets = root.join("assets");
        let recorded = [
            // The same run as `--car` alone.
            ("default", 0x6916_208d_230b_9d39_u64),
            ("test-far-car", 0x181f_9488_df9a_31f5),
            ("test-four-idle", 0xa5ee_cfe1_1235_f8ed),
            ("test-thin-front", 0x5a02_57f4_b172_c800),
            ("test-thin-side", 0xe6d4_1dcc_451c_93d6),
            ("test-offset-front", 0x01ec_fe8b_d1f2_a32b),
            ("test-low-side", 0x4687_5b89_f7d0_f648),
            ("test-two-idle", 0x7ed1_b0ad_db0f_ddd2),
            ("test-two-sedans", 0x10e9_ddc2_afe2_2c58),
            // These two crash into each other.
            ("test-two-tbone", 0x72f0_fc7b_bc09_97e5),
            ("test-two-head-on", 0x3ea9_0701_de98_0cfe),
        ];
        let scenes = root.join(crate::scene_file::DIR_NAME);
        for entry in std::fs::read_dir(&scenes).expect("scenes/ is readable") {
            let path = entry.expect("scenes/ lists").path();
            if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                let name = path.file_stem().and_then(|n| n.to_str());
                assert!(
                    recorded.iter().any(|&(known, _)| Some(known) == name),
                    "{} has no recorded hash: add it to this test",
                    path.display()
                );
            }
        }
        for (name, hash) in recorded {
            let path = root.join(format!("scenes/{name}.json"));
            let scene = crate::scene_file::load_file(&path).expect("the scene loads");
            let driven = scene.driven_type();
            let model = assets.join(driven.model_file());
            let (mut sim, error) =
                crate::car_model::sim_with_model_or_fallback(driven, Some(&model));
            assert_eq!(error, None);
            let files = crate::car_params::CarFiles::start(Some(assets.clone()), &mut sim);
            for car_type in CarType::ALL {
                let status = files.status(car_type);
                assert!(!status.error, "{}", status.text);
            }
            let types = scene.cars.iter().map(|car| car.car_type);
            crate::car_model::CarLibrary::new(Some(assets.clone()), &sim)
                .provide(&mut sim, types, &files);
            scene.start(&mut sim);
            for tick in 0..1000 {
                sim.step(scripted_input(tick));
            }
            assert_eq!(sim.state_hash(), hash, "{name}");
        }
    }

    #[test]
    fn layouts_keep_each_car_apart_and_launch_them_all() {
        let mut sim = two_cars();
        let (first, second) = (sim.layout().cars[0].id, sim.layout().cars[1].id);
        let speed = |kmh| Launch {
            speed_kmh: kmh,
            ..Launch::default()
        };
        sim.set_launch(first, speed(36));
        sim.set_launch(second, speed(900));
        assert_eq!(sim.layout().cars[1].launch, speed(150));
        sim.launch_all();
        assert!((speed_of(&sim, 0) - 10.0).abs() < 1e-4);
        assert!((speed_of(&sim, 1) - 150.0 / 3.6).abs() < 1e-3);
        // Numbers count per type and deleting does not rename; ids are never used again.
        assert!(sim.add_car(CarType::Sedan, spot(CAR_START.x, 20.0)).is_ok());
        let third = sim.layout().cars[2].id;
        assert!(sim.remove_car(0));
        assert_eq!(sim.car_name(1), "sedan 2");
        assert!(sim.add_car(CarType::Sedan, spot(CAR_START.x, 30.0)).is_ok());
        assert_eq!(sim.car_name(2), "sedan 3");
        assert!(![first, second, third].contains(&sim.layout().cars[2].id));
    }

    #[test]
    fn undoing_a_delete_brings_the_car_back_whole_and_keeps_the_others_damaged() {
        let mut sim = two_cars();
        launch_car(&mut sim, 0, Vec3::NEG_X * 20.0);
        for _ in 0..300 {
            sim.step(THROTTLE);
        }
        let damage = sim.damage_version();
        assert!(damage > 0);
        let before = sim.layout().clone();
        assert!(sim.remove_car(1));
        sim.set_layout(&before);
        assert_eq!(sim.layout(), &before);
        assert_eq!(sim.cars().nth(1).map(|c| c.damage_version()), Some(0));
        assert_eq!(sim.damage_version(), damage);
        assert_eq!(sim.cars().map(|c| c.index()).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(sim.hulls.len(), 28);
    }

    // ---- Panels, edge lists and the physics digest (step D1 of the panel cage plan) ----

    /// The scene `scenes/<name>.json` with the loaded model, started.
    fn scene_sim(name: &str) -> CarSim {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../scenes/{name}.json"));
        let scene = crate::scene_file::load_file(&path).expect("the scene loads");
        let mut sim = CarSim::with_model(model());
        scene.start(&mut sim);
        sim
    }

    /// The largest stretch, the 99th percentile of the stretch and the strongest
    /// shortening among `strains` (length over undamaged length, less 1).
    fn strain_summary(strains: impl Iterator<Item = f32>) -> (f32, f32, f32) {
        let mut sorted: Vec<f32> = strains.collect();
        sorted.sort_unstable_by(f32::total_cmp);
        let last = sorted.len() - 1;
        let p99 = sorted[(last as f32 * 0.99).round() as usize];
        (sorted[last], p99, sorted[0])
    }

    /// Edges inside the front panels (both ends kept by the panel, no glass or lamps) after
    /// a 50 km/h hit with the loaded model, as drawn. The dents and the imprint stretch the
    /// sheet at the edge of the wrap far beyond what sheet metal does; this guards against
    /// it getting worse. Measured before step D1 (Linux, equal to Windows for the car hash):
    /// thin pillar max 483.18 %, 99th percentile 281.93 %; offset barrier 262.36 % and
    /// 177.64 %, and 320.04 % and 169.62 % since a crushing car slides along what it hits
    /// (`friction`, 2026-12-22). With the engine's own wheels (2026-12-23) 628.32 % and
    /// 303.99 %, and 874.63 % and 305.69 %. That is the luck of these two hits: moving the
    /// obstacle by 1 mm changes the maximum by up to half. Over 41 places within 10 cm the
    /// means are, thin pillar, 340 % and 219 % (439 % and 223 % with the library's wheels)
    /// and, offset barrier, 573 % and 207 % (487 % and 182 %). The target is at most 5 % and
    /// a 99th percentile of at most 2 %, for D2 (panel cages); a relaxation of the drawn
    /// sheet alone could not reach it (journal, 2026-12-21). Shortening is reported, not
    /// limited, until D3.
    #[test]
    fn front_sheet_keeps_its_edge_lengths() {
        for (name, most_before, p99_before) in [
            ("test-thin-front", 6.28317, 3.0399),
            ("test-offset-front", 8.7463, 3.0569),
        ] {
            let mut sim = scene_sim(name);
            run(&mut sim, NONE, 300);
            let mut undamaged = sim.body().clone();
            undamaged.points.clone_from(&sim.cars[0].rest);
            let sheet = SheetTopology::new(&undamaged);
            let (most, p99, shortest) = strain_summary(sheet.strains(&sim.body().points));
            println!(
                "{name}: stretch max {:.4} %, p99 {:.4} %, shortening max {:.2} %",
                100.0 * most,
                100.0 * p99,
                -100.0 * shortest
            );
            assert!(
                most <= most_before && p99 <= p99_before,
                "{name}: {most} {p99}"
            );
        }
    }

    /// The edge lists are made per car, whatever its type: every front panel of either
    /// model has edges, at their undamaged length on an undamaged car, and a hit on one car
    /// strains only its own.
    #[test]
    fn every_car_has_its_own_front_sheet() {
        let mut sim = two_cars();
        let sheets: Vec<SheetTopology> = sim.cars().map(|c| SheetTopology::new(c.body())).collect();
        let most = |sim: &CarSim, i: usize| {
            let strains = sheets[i].strains(&sim.cars[i].surface.points);
            strain_summary(strains).0
        };
        for (i, sheet) in sheets.iter().enumerate() {
            let paint = &sim.cars[i].surface.looks[crate::car_body::PAINT];
            for panel in Panel::ALL.into_iter().filter(|p| p.is_front()) {
                let mut inside = vec![false; sim.cars[i].surface.points.len()];
                for (triangle, _) in
                    (paint.triangles.iter().zip(&paint.panels)).filter(|t| *t.1 == panel)
                {
                    triangle.iter().for_each(|&p| inside[p as usize] = true);
                }
                let edges = sheet
                    .inner_edges()
                    .filter(|&(a, b, _)| inside[a] && inside[b]);
                assert!(edges.count() > 100, "car {i}: {panel:?}");
            }
            assert_eq!(most(&sim, i), 0.0, "car {i}");
        }
        launch_car(&mut sim, 0, Vec3::NEG_X * 20.0);
        for _ in 0..240 {
            sim.step(NONE);
        }
        assert!(sim.cars[0].damage_version > 0, "the wall was not reached");
        assert!(most(&sim, 0) > 0.05 && most(&sim, 1) == 0.0);
    }

    /// FNV-1a 64-bit hash of what the physics sees, without the drawn shape: per car the
    /// pose, velocities, wheels, collision hull points and the depth they have given, wheel
    /// mountings and engine power, parts, and the bend (the drawn one and the hulls').
    fn physics_digest(sim: &CarSim) -> u64 {
        let mut hasher = Fnv1a64::new();
        for car in &sim.cars {
            let pose = car.pose(&sim.world.physics);
            let (linear, angular) = car.velocity(&sim.world.physics);
            for value in pose
                .position
                .to_array()
                .into_iter()
                .chain(pose.rotation.to_array())
                .chain(linear.to_array())
                .chain(angular.to_array())
                .chain(car.vehicle.wheel_state())
                .chain(
                    car.parts
                        .iter()
                        .flat_map(|part| part.points.iter().chain(&part.shape_points))
                        .flat_map(|p| p.to_array()),
                )
                .chain(car.parts.iter().flat_map(|part| part.used))
                .chain(car.drive.state())
                .chain(car.detachable.state(&sim.world.physics))
                .chain(car.lattice.state())
                .chain(car.hull_bend.state())
            {
                hasher.write(&value.to_bits().to_le_bytes());
            }
        }
        hasher.finish()
    }

    /// Steps that only change the drawing (D1, D3, D4 of `docs/PLAN_PANEL_CAGE.md`) must
    /// keep these. Recorded on Windows when the contacts with the ground were put right
    /// (`ground`, 2026-12-22), and again, all but the thin pillar's front hit and the
    /// default, for `friction`, and the thin pillar's side hit and the default for the bump
    /// stops, and all when the engine's own wheels became the default (both 2026-12-23);
    /// before that they were the same on Linux and Windows. If a
    /// platform gives other values for an unchanged build, record them here.
    #[test]
    fn the_physics_digest_stays_as_recorded() {
        let expected: [(&str, u64, u64); 4] = [
            ("test-thin-front", 400, 0x1451_5c92_a30a_8aff),
            ("test-offset-front", 400, 0x9e34_576a_d968_e9a5),
            ("test-thin-side", 400, 0x3ed4_1b00_1ce7_59b9),
            ("default", 1000, 0x9d3d_53be_b5f5_074f),
        ];
        for (name, ticks, digest) in expected {
            let mut sim = scene_sim(name);
            for tick in 0..ticks {
                // The default scene stands still; it runs the scripted drive into the wall.
                let input = if name == "default" {
                    scripted_input(tick)
                } else {
                    NONE
                };
                sim.step(input);
            }
            let now = physics_digest(&sim);
            println!("{name}: {now:#018x}");
            assert_eq!(now, digest, "{name}: {now:#018x}");
        }
    }
}
