//! The car scene in the engine's editor: `CarSim` as an `EditScene`, the launch keys and what
//! the status line says of the cars.

use glam::{Quat, Vec3};

use crate::base::Pose;
use crate::car::launch::Launch;
use crate::car::{CarId, CarSim, CarSpawn, Layout, Obstacle, ObstacleKind, RAMP_ANGLE_DEG};
use crate::car_objects::{self, Added, CATALOG, DIRECTION, DRIVEN, SPEED, TYPE};
use crate::car_type::CarType;
use crate::editor::{self, EditScene, Name, ObjectView, Spawn};
use crate::level::{Level, LevelObject};
use crate::object::{Catalog, ObjectKind, Value};
use crate::placement::{clamped, facing, free_spot, heading};
use crate::scene_file::SceneData;
use crate::sun::Sun;
use crate::world::{ObjectId, World};

pub type Editor = editor::Editor<CarSim>;
pub type SceneFiles = crate::level::files::LevelFiles<CarSim>;

const SPEED_STEP_KMH: i32 = 10;

fn view<'a>(
    kind: &'static ObjectKind,
    id: ObjectId,
    name: Name<'a>,
    pose: Pose,
    bounds: [Vec3; 2],
) -> ObjectView<'a> {
    ObjectView {
        id,
        name,
        group: &CATALOG.groups[kind.group],
        turns: kind.turns,
        sections: kind.sections,
        pose,
        bounds,
    }
}

fn obstacle_view(obstacle: &Obstacle) -> ObjectView<'_> {
    let Obstacle { kind, number, .. } = *obstacle;
    view(
        car_objects::kind_of(kind),
        obstacle.id.object(),
        Name::Numbered(kind.name(), number),
        obstacle.pose,
        car_objects::obstacle_bounds(kind),
    )
}

/// The car of the layout with this id.
fn car(sim: &CarSim, id: ObjectId) -> Option<&CarSpawn> {
    let mut cars = sim.layout().cars.iter();
    cars.find(|spawn| spawn.id.object() == id)
}

impl EditScene for CarSim {
    type Layout = Layout;

    fn catalog(&self) -> &'static Catalog {
        &CATALOG
    }

    fn world(&self) -> &World {
        self.world()
    }

    fn world_mut(&mut self) -> &mut World {
        self.world_mut()
    }

    fn layout(&self) -> &Layout {
        self.layout()
    }

    fn set_layout(&mut self, layout: &Layout) {
        self.set_layout(layout);
    }

    fn objects(&self) -> impl Iterator<Item = ObjectView<'_>> {
        let layout = self.layout();
        let cars = layout.cars.iter().filter_map(|spawn| {
            let name = Name::Numbered(spawn.car_type.name(), spawn.number);
            // A car that has driven is not where the layout has it.
            let pose = self.pose_of_car(spawn.id)?;
            let bounds = spawn.car_type.bounds();
            let kind = car_objects::car_kind();
            Some(view(kind, spawn.id.object(), name, pose, bounds))
        });
        cars.chain(layout.obstacles.iter().map(obstacle_view))
    }

    fn value(&self, id: ObjectId, property: &str) -> Option<Value> {
        let spawn = car(self, id)?;
        car_objects::car_kind().property(property)?;
        let driven = self.layout().driven == spawn.id;
        Some(car_objects::car_value(
            property,
            spawn.car_type,
            driven,
            spawn.launch,
        ))
    }

    /// A type is only asked for: the layout gets it, and the car's place there is brought
    /// inside the limits of the type. The running scene is rebuilt for it by whoever owns
    /// the cars' assets (`car_model::CarLibrary::sync`).
    fn set_value(&mut self, id: ObjectId, property: &str, value: Value) {
        let Some(&CarSpawn {
            id: car_id,
            car_type,
            launch,
            pose,
            ..
        }) = car(self, id)
        else {
            return;
        };
        match (property, value) {
            (TYPE, Value::Choice(index)) => {
                let new = CarType::ALL.get(index).copied().unwrap_or(car_type);
                self.set_car_type(car_id, new);
                let lifted = clamped(pose, new.bounds());
                if lifted != pose {
                    self.place_car(car_id, lifted);
                }
            }
            (DRIVEN, Value::Flag(true)) => {
                if let Some(index) = self.layout().index_of(car_id) {
                    self.set_driven(index);
                }
            }
            // It always has a driver.
            (DRIVEN, _) => {}
            _ => {
                let mut values = car_objects::car_values(car_type, false, launch);
                values.set(property, value);
                self.set_launch(car_id, car_objects::launch(&values));
            }
        }
    }

    fn place(&mut self, id: ObjectId, pose: Pose) {
        if let Some(car_id) = car(self, id).map(|spawn| spawn.id) {
            self.place_car(car_id, pose);
        } else if let Some(obstacle) = self.layout().obstacle_of(id) {
            self.place_obstacle(obstacle, pose);
        }
    }

    /// A car stands on its wheels at the nearest spot where it overlaps nothing, looking
    /// where the camera looks. An obstacle stands on the ground at the point itself; a ramp
    /// rises along the driven car's heading, so that the car can drive up it.
    fn add(&mut self, addition: usize, spawn: Spawn) -> Option<ObjectId> {
        let position = Vec3::new(spawn.at.x, 0.0, spawn.at.z);
        match Added::from_index(addition)? {
            Added::Car(car_type) => {
                let along = Vec3::new(spawn.facing.x, 0.0, spawn.facing.z);
                let upright = Pose {
                    position,
                    rotation: facing(along.normalize_or(Vec3::X)),
                };
                let layout = self.layout();
                let cars = layout.cars.iter().map(|c| (c.pose, c.car_type.bounds()));
                let obstacles = layout.obstacles.iter();
                let bounds = |o: &Obstacle| (o.pose, car_objects::obstacle_bounds(o.kind));
                let others = cars.chain(obstacles.map(bounds));
                let pose = free_spot(others, upright, car_type.bounds());
                let index = self.add_car(car_type, pose).ok()?;
                Some(self.layout().cars[index].id.object())
            }
            Added::Obstacle(kind) => {
                let rotation = match kind {
                    ObstacleKind::Ramp => {
                        facing(heading(self.car_pose().rotation))
                            * Quat::from_rotation_z(RAMP_ANGLE_DEG.to_radians())
                    }
                    ObstacleKind::Wall
                    | ObstacleKind::Pillar
                    | ObstacleKind::ThinPillar
                    | ObstacleKind::NarrowBarrier
                    | ObstacleKind::LowBlock => Quat::IDENTITY,
                };
                let upright = Pose { position, rotation };
                let pose = clamped(upright, car_objects::obstacle_bounds(kind));
                self.add_obstacle(kind, pose).map(|id| id.object())
            }
        }
    }

    fn remove(&mut self, id: ObjectId) -> bool {
        if let Some(car_id) = car(self, id).map(|spawn| spawn.id) {
            let index = self.layout().index_of(car_id);
            return index.is_some_and(|index| self.remove_car(index));
        }
        let obstacle = self.layout().obstacle_of(id);
        obstacle.is_some_and(|id| self.remove_obstacle(id))
    }

    fn capture(&self) -> Vec<LevelObject> {
        SceneData::capture(self, Sun::default()).to_level().objects
    }

    fn load(&mut self, objects: &[LevelObject]) {
        let level = Level {
            objects: objects.to_vec(),
            ..Level::default()
        };
        SceneData::from(level).apply(self);
    }

    fn restore_default(&mut self) {
        self.restore_default();
    }

    fn reset(&mut self) {
        self.reset();
    }

    fn begin(&mut self) {
        self.launch_all();
    }

    fn centre(&self) -> Vec3 {
        self.car_pose().position
    }

    /// The driven car and the launch of `launch_target`, named when there are several cars.
    fn status(&self, editing: bool, selected: Option<ObjectId>) -> String {
        let several = self.car_count() > 1;
        let driving = if several {
            let driven = self.car_name(self.driven_index());
            let hint = if editing { "" } else { " (Tab switches)" };
            format!(" | driving {driven}{hint}")
        } else {
            String::new()
        };
        let target = target_of(self, selected);
        let whose = match self.layout().index_of(target) {
            Some(index) if several => format!(" of {}", self.car_name(index)),
            _ => String::new(),
        };
        let launch = self.layout().car(target).map(|c| c.launch);
        let launch = launch.unwrap_or_default();
        let [pitch, roll, yaw] = launch.spin_dps;
        let spin = if launch.spin_dps == [0; 3] {
            String::new()
        } else {
            format!(", spin pitch {pitch} roll {roll} yaw {yaw} deg/s")
        };
        format!(
            "{driving} | launch{whose} {} km/h {}{spin}",
            launch.speed_kmh,
            launch.direction.name()
        )
    }
}

/// The car whose launch the keys change: the selected one, else the driven one.
fn target_of(sim: &CarSim, selected: Option<ObjectId>) -> CarId {
    let selected = selected.and_then(|id| car(sim, id));
    selected.map_or(sim.layout().driven, |spawn| spawn.id)
}

/// The car whose launch the keys change: the selected one in edit mode, else the driven
/// one.
pub fn launch_target(editor: &Editor, sim: &CarSim) -> CarId {
    target_of(sim, editor.selected())
}

/// The launch of `launch_target`.
pub fn launch(editor: &Editor, sim: &CarSim) -> Launch {
    let car = sim.layout().car(launch_target(editor, sim));
    car.map_or_else(Launch::default, |c| c.launch)
}

/// A key that changes the launch of `launch_target`, in edit and in run mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchKey {
    Faster,
    Slower,
    Turn,
}

/// Carries out a launch key. One undo step.
pub fn launch_key(editor: &mut Editor, sim: &mut CarSim, key: LaunchKey) {
    let id = launch_target(editor, sim).object();
    let (name, step) = match key {
        LaunchKey::Faster => (SPEED, SPEED_STEP_KMH),
        LaunchKey::Slower => (SPEED, -SPEED_STEP_KMH),
        LaunchKey::Turn => (DIRECTION, 1),
    };
    // The property keeps the speed within its limits, and the directions go round.
    let value = match (sim.value(id, name), &car_objects::car_kind().property(name)) {
        (Some(Value::Integer(speed)), _) => Value::Integer(speed + step),
        (Some(Value::Choice(index)), Some(property)) => property.next_option(index),
        _ => return,
    };
    editor.commit();
    editor.set_value(sim, id, name, value);
    editor.commit();
}

/// What the status line shows, to notice changes without building it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    active: bool,
    selected: Option<ObjectId>,
    driven: CarId,
    /// Type, number and launch of the car whose launch the status shows.
    car: Option<(CarType, u32, Launch)>,
    cars: usize,
}

pub fn summary(editor: &Editor, sim: &CarSim) -> Summary {
    let target = sim.layout().car(launch_target(editor, sim));
    Summary {
        active: editor.active(),
        selected: editor.selected(),
        driven: sim.layout().driven,
        car: target.map(|c| (c.car_type, c.number, c.launch)),
        cars: sim.car_count(),
    }
}

/// Adds as the Add menu does.
#[cfg(test)]
pub(crate) fn add(editor: &mut Editor, sim: &mut CarSim, what: Added, at: Vec3, facing: Vec3) {
    let index = (0..CATALOG.additions.len()).find(|&i| Added::from_index(i) == Some(what));
    editor.add(sim, index.expect("an entry"), Spawn { at, facing });
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;
    use crate::car::launch::{MAX_SPEED_KMH, MAX_SPIN_DPS};
    use crate::car::{
        CAR_REST_HEIGHT, DEFAULT_CAR, DEFAULT_PILLAR, DEFAULT_WALL, MAX_CARS, MAX_OBSTACLES, WALL,
    };
    use crate::car_objects::{SPIN, obstacle_bounds};
    use crate::car_params::CarFiles;
    use crate::editor::{Command, Ray, pick};
    use crate::editor_ui;
    use crate::placement::{AREA, MAX_HEIGHT, floor_height, footprints_overlap};
    use crate::vehicle::CarInput;

    /// A ray straight down onto (x, z).
    fn down(x: f32, z: f32) -> Ray {
        Ray {
            origin: Vec3::new(x, 30.0, z),
            direction: Vec3::NEG_Y,
        }
    }

    fn editing() -> Editor {
        let mut editor = Editor::default();
        editor.toggle();
        editor
    }

    const CAR_OBJECT: ObjectId = DEFAULT_CAR.object();
    const WALL_OBJECT: ObjectId = DEFAULT_WALL.object();
    const PILLAR_OBJECT: ObjectId = DEFAULT_PILLAR.object();

    fn pose_of(sim: &CarSim, id: ObjectId) -> Pose {
        sim.object(id).expect("the object exists").pose
    }

    fn name_of(sim: &CarSim, id: ObjectId) -> String {
        sim.object(id).expect("the object exists").name.to_string()
    }

    fn names(sim: &CarSim) -> Vec<String> {
        sim.objects()
            .map(|object| object.name.to_string())
            .collect()
    }

    fn wall(sim: &CarSim) -> Pose {
        pose_of(sim, WALL_OBJECT)
    }

    fn pillar(sim: &CarSim) -> Pose {
        pose_of(sim, PILLAR_OBJECT)
    }

    fn select(editor: &mut Editor, sim: &CarSim, object: ObjectId) {
        let at = pose_of(sim, object).position;
        assert!(editor.press(sim, &down(at.x, at.z), (0.0, 0.0)));
        editor.release(Some((0.0, 0.0)));
        assert_eq!(editor.selected(), Some(object));
    }

    fn press(editor: &mut Editor, sim: &mut CarSim, command: Command, times: u32) {
        for _ in 0..times {
            editor.command(sim, command);
        }
    }

    fn run(sim: &mut CarSim, ticks: u32) {
        for _ in 0..ticks {
            sim.step(CarInput::default());
        }
    }

    /// As the buttons of the inspector do for the car that is selected.
    fn set_type(editor: &mut Editor, sim: &mut CarSim, car_type: CarType) {
        let value = Value::Choice(car_type.index());
        editor.choose(sim, CAR_OBJECT, TYPE, value);
    }

    /// As the fields of the inspector do for the car whose launch the keys change.
    fn set_launch(editor: &mut Editor, sim: &mut CarSim, property: &str, value: Value) {
        let id = launch_target(editor, sim).object();
        editor.set_value(sim, id, property, value);
    }

    fn state(sim: &CarSim) -> Level {
        editor::capture(sim, Sun::default())
    }

    #[test]
    fn start_launches_reset_restores_the_layout_and_default_restores_the_scene() {
        let mut sim = CarSim::new();
        let default = sim.state_hash();
        let mut editor = editing();
        select(&mut editor, &sim, PILLAR_OBJECT);
        press(&mut editor, &mut sim, Command::YawLeft, 3);
        select(&mut editor, &sim, CAR_OBJECT);
        press(&mut editor, &mut sim, Command::Raise, 4);
        for _ in 0..5 {
            launch_key(&mut editor, &mut sim, LaunchKey::Faster);
        }
        let (car, turned) = (sim.car_pose(), pillar(&sim));
        editor.start(&mut sim);
        assert!(!editor.active());
        let speed = sim.car_velocity().0;
        assert!(speed.distance(Vec3::NEG_X * (50.0 / 3.6)) < 1e-4, "{speed}");
        run(&mut sim, 120);
        let first = sim.state_hash();
        assert!(sim.car_pose().position.distance(car.position) > 3.0);
        // Pausing and resuming changes nothing.
        editor.toggle();
        editor.toggle();
        assert_eq!(sim.state_hash(), first);
        // Enter while running replays.
        editor.start(&mut sim);
        run(&mut sim, 120);
        assert_eq!(sim.state_hash(), first);
        sim.reset();
        assert_eq!(sim.car_pose().position, car.position);
        assert!(sim.car_pose().rotation.angle_between(car.rotation) < 1e-3);
        assert_eq!(pillar(&sim).rotation, turned.rotation);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
        editor.restore_default(&mut sim);
        assert_eq!(sim.state_hash(), default);
        assert_eq!(pillar(&sim).rotation, Quat::IDENTITY);
        assert_eq!(launch(&editor, &sim).speed_kmh, 0);
    }

    #[test]
    fn the_launch_spins_the_car_and_can_be_undone() {
        let mut sim = CarSim::new();
        run(&mut sim, 30);
        let mut editor = editing();
        set_launch(
            &mut editor,
            &mut sim,
            SPIN,
            Value::Integers([-180, 0, 1000]),
        );
        assert_eq!(launch(&editor, &sim).spin_dps, [-180, 0, MAX_SPIN_DPS]);
        set_launch(&mut editor, &mut sim, SPIN, Value::Integers([-180, 0, 0]));
        // Lift the car, so that the ground does not stop the spin at once.
        editor.select(Some(CAR_OBJECT));
        editor.set_position(&mut sim, Vec3::new(50.0, 15.0, 0.0));
        editor.start(&mut sim);
        let (_, spin) = sim.car_velocity();
        let local = sim.car_pose().rotation.inverse() * spin;
        assert!(local.distance(Vec3::new(0.0, 0.0, -PI)) < 1e-4, "{local}");
        run(&mut sim, 20);
        let nose = sim.car_pose().rotation * Vec3::X;
        assert!(nose.y < -0.5, "{nose}");
        editor.toggle();
        editor.undo(&mut sim, &mut Sun::default());
        editor.undo(&mut sim, &mut Sun::default());
        assert_eq!(launch(&editor, &sim).spin_dps, [0; 3]);
    }

    #[test]
    fn a_car_jumps_off_an_added_ramp() {
        let mut sim = CarSim::new();
        run(&mut sim, 30);
        let mut editor = editing();
        add(
            &mut editor,
            &mut sim,
            Added::Obstacle(ObstacleKind::Ramp),
            Vec3::new(30.0, 0.0, 0.0),
            Vec3::X,
        );
        let id = editor.selected().expect("the ramp is selected");
        let ramp = pose_of(&sim, id);
        // On the ground, rising towards where the car looks (-x).
        let bounds = obstacle_bounds(ObstacleKind::Ramp);
        assert!((ramp.position.y - floor_height(ramp.rotation, bounds)).abs() < 1e-5);
        let up = ramp.rotation * Vec3::X;
        assert!(up.x < -0.95 && (up.y - RAMP_ANGLE_DEG.to_radians().sin()).abs() < 1e-4);
        editor.toggle();
        sim.launch(Vec3::NEG_X * (60.0 / 3.6));
        let (mut highest, mut farthest) = (0.0_f32, 0.0_f32);
        for _ in 0..240 {
            sim.step(CarInput::default());
            let position = sim.car_pose().position;
            highest = highest.max(position.y);
            farthest = farthest.max(50.0 - position.x);
        }
        assert!(highest > CAR_REST_HEIGHT + 1.2, "{highest}");
        // It flies on well past the ramp's top end, at about x = 27.6.
        assert!(farthest > 30.0, "{farthest}");
    }

    #[test]
    fn a_moved_pillar_is_solid_where_it_now_stands() {
        let mut sim = CarSim::new();
        run(&mut sim, 10);
        let mut moved = pillar(&sim);
        moved.position = Vec3::new(44.0, 2.0, 0.0);
        sim.place_obstacle(DEFAULT_PILLAR, moved);
        sim.launch(Vec3::NEG_X * 10.0);
        run(&mut sim, 90);
        assert!(sim.damage_version() > 0);
        assert!(sim.car_pose().position.x > 45.0);
    }

    #[test]
    fn the_type_of_the_car_is_a_change_of_the_layout_that_can_be_undone() {
        let mut sim = CarSim::new();
        let mut sun = Sun::default();
        let mut editor = Editor::default();
        // Outside edit mode nothing changes.
        set_type(&mut editor, &mut sim, CarType::Crossover);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Sedan);
        editor.toggle();
        editor.select(Some(CAR_OBJECT));
        set_type(&mut editor, &mut sim, CarType::Crossover);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Crossover);
        assert_eq!(sim.wanted_type(), Some(CarType::Crossover));
        assert_eq!(names(&sim)[0], "crossover 1");
        assert!(editor.status(&sim).contains("selected: crossover 1"));
        // Asking again for the same type is not a step.
        set_type(&mut editor, &mut sim, CarType::Crossover);
        editor.undo(&mut sim, &mut sun);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Sedan);
        assert_eq!(sim.wanted_type(), None);
        assert!(!editor.can_undo());
        editor.redo(&mut sim, &mut sun);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Crossover);
        // The limits that keep the car above the ground are those of its type: turned
        // onto its roof, the crossover's is higher.
        let roof_height = |sim: &CarSim| sim.layout().cars[0].pose.position.y;
        editor.set_angles(&mut sim, [0.0, 0.0, 180.0]);
        let low = Vec3::new(50.0, 0.0, 0.0);
        editor.set_position(&mut sim, low);
        assert!(
            (roof_height(&sim) - 0.85).abs() < 1e-4,
            "{}",
            roof_height(&sim)
        );
        set_type(&mut editor, &mut sim, CarType::Sedan);
        editor.set_position(&mut sim, low);
        assert!(
            (roof_height(&sim) - 0.65).abs() < 1e-4,
            "{}",
            roof_height(&sim)
        );
        // Going to a taller type lifts a car that would then be in the ground.
        set_type(&mut editor, &mut sim, CarType::Crossover);
        assert!(
            (roof_height(&sim) - 0.85).abs() < 1e-4,
            "{}",
            roof_height(&sim)
        );
        // Loading the default scene brings the sedan back.
        editor.restore_default(&mut sim);
        assert_eq!(sim.layout().cars[0].car_type, CarType::Sedan);
    }

    #[test]
    fn obstacles_are_added_and_deleted_and_the_last_car_cannot_be() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        assert_eq!(names(&sim), ["sedan 1", "wall 1", "pillar 1"]);
        add(
            &mut editor,
            &mut sim,
            Added::Obstacle(ObstacleKind::Wall),
            Vec3::new(500.0, 7.0, 3.0),
            Vec3::X,
        );
        let added = editor.selected().expect("selected");
        assert_eq!(name_of(&sim, added), "wall 2");
        assert_eq!(
            pose_of(&sim, added).position,
            Vec3::new(AREA, WALL.half_extents.y, 3.0)
        );
        // Deleting an earlier one changes neither the other's identity nor its name.
        editor.select(Some(WALL_OBJECT));
        editor.delete(&mut sim);
        assert_eq!(editor.selected(), None);
        assert_eq!(names(&sim), ["sedan 1", "pillar 1", "wall 2"]);
        assert_eq!(name_of(&sim, added), "wall 2");
        editor.select(Some(CAR_OBJECT));
        editor.delete(&mut sim);
        assert_eq!(names(&sim)[0], "sedan 1");
        for _ in 0..MAX_OBSTACLES + 3 {
            add(
                &mut editor,
                &mut sim,
                Added::Obstacle(ObstacleKind::Pillar),
                Vec3::new(30.0, 0.0, 30.0),
                Vec3::X,
            );
        }
        assert_eq!(sim.layout().obstacles.len(), MAX_OBSTACLES);
        sim.reset();
        assert_eq!(sim.layout().obstacles.len(), MAX_OBSTACLES);
        editor.toggle();
        add(
            &mut editor,
            &mut sim,
            Added::Obstacle(ObstacleKind::Pillar),
            Vec3::ZERO,
            Vec3::X,
        );
        editor.delete(&mut sim);
        assert_eq!(sim.layout().obstacles.len(), MAX_OBSTACLES);
    }

    #[test]
    fn undo_and_redo_cover_every_kind_of_edit() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let mut sun = Sun::default();
        let mut states = vec![state(&sim)];
        add(
            &mut editor,
            &mut sim,
            Added::Obstacle(ObstacleKind::Pillar),
            Vec3::new(20.0, 0.0, 9.0),
            Vec3::X,
        );
        states.push(state(&sim));
        press(&mut editor, &mut sim, Command::YawLeft, 1);
        states.push(state(&sim));
        editor.select(Some(WALL_OBJECT));
        editor.delete(&mut sim);
        states.push(state(&sim));
        launch_key(&mut editor, &mut sim, LaunchKey::Faster);
        states.push(state(&sim));
        launch_key(&mut editor, &mut sim, LaunchKey::Turn);
        states.push(state(&sim));
        editor.select(Some(CAR_OBJECT));
        editor.set_angles(&mut sim, [20.0, 0.0, 0.0]);
        editor.commit();
        states.push(state(&sim));
        editor.restore_default(&mut sim);
        states.push(state(&sim));
        for expected in states.iter().rev().skip(1) {
            editor.undo(&mut sim, &mut sun);
            assert_eq!(&state(&sim), expected);
        }
        assert!(!editor.can_undo() && editor.can_redo());
        editor.undo(&mut sim, &mut sun);
        assert_eq!(state(&sim), states[0]);
        for expected in &states[1..] {
            editor.redo(&mut sim, &mut sun);
            assert_eq!(&state(&sim), expected);
        }
        assert!(!editor.can_redo());
        // A new change forgets what was undone.
        editor.undo(&mut sim, &mut sun);
        launch_key(&mut editor, &mut sim, LaunchKey::Faster);
        assert!(!editor.can_redo());
    }

    #[test]
    fn deleted_and_added_obstacles_keep_damage_and_are_solid() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let mut sun = Sun::default();
        run(&mut sim, 10);
        add(
            &mut editor,
            &mut sim,
            Added::Obstacle(ObstacleKind::Pillar),
            Vec3::new(44.0, 0.0, 0.0),
            Vec3::X,
        );
        sim.launch(Vec3::NEG_X * 10.0);
        run(&mut sim, 90);
        let version = sim.damage_version();
        assert!(version > 0);
        assert!(sim.car_pose().position.x > 45.0);
        let car = sim.car_pose();
        editor.delete(&mut sim);
        editor.undo(&mut sim, &mut sun);
        editor.undo(&mut sim, &mut sun);
        assert_eq!(sim.damage_version(), version);
        assert_eq!(sim.car_pose().position, car.position);
        assert_eq!(sim.layout().obstacles.len(), 2);
        // Without the added pillar the same launch goes further.
        sim.reset();
        sim.launch(Vec3::NEG_X * 10.0);
        run(&mut sim, 90);
        assert!(sim.car_pose().position.x < 40.0);
    }

    #[test]
    fn cars_are_added_driven_launched_and_deleted_with_undo() {
        let mut sim = CarSim::new();
        let mut sun = Sun::default();
        let mut editor = Editor::default();
        let facing = Vec3::new(0.0, -0.5, 1.0);
        // Outside edit mode nothing is added.
        add(
            &mut editor,
            &mut sim,
            Added::Car(CarType::Sedan),
            Vec3::ZERO,
            facing,
        );
        assert_eq!(sim.car_count(), 1);
        editor.toggle();
        let start = sim.layout().clone();
        add(
            &mut editor,
            &mut sim,
            Added::Car(CarType::Crossover),
            Vec3::new(20.0, 3.0, 12.0),
            facing,
        );
        let added = editor.selected().expect("selected");
        assert_eq!(name_of(&sim, added), "crossover 1");
        let pose = pose_of(&sim, added);
        assert!(
            pose.position
                .distance(Vec3::new(20.0, CAR_REST_HEIGHT, 12.0))
                < 1e-4
        );
        assert!((pose.rotation * Vec3::X).distance(Vec3::Z) < 1e-4);
        assert_eq!(
            pick(&sim, &down(20.0, 12.0)).map(|(object, _)| object),
            Some(added)
        );
        // Keys and fields change the selected car's launch only.
        launch_key(&mut editor, &mut sim, LaunchKey::Faster);
        assert_eq!(sim.layout().cars[1].launch.speed_kmh, 10);
        assert_eq!(sim.layout().cars[0].launch.speed_kmh, 0);
        assert!(
            editor
                .status(&sim)
                .contains("launch of crossover 1 10 km/h")
        );
        editor.choose(&mut sim, added, DRIVEN, Value::Flag(true));
        assert_eq!(sim.driven_index(), 1);
        // Without a selection they change the driven car's.
        editor.select(None);
        launch_key(&mut editor, &mut sim, LaunchKey::Faster);
        assert_eq!(sim.layout().cars[1].launch.speed_kmh, 20);
        for _ in 0..MAX_CARS {
            add(
                &mut editor,
                &mut sim,
                Added::Car(CarType::Sedan),
                Vec3::new(30.0, 0.0, 30.0),
                facing,
            );
        }
        assert_eq!(sim.car_count(), MAX_CARS);
        for _ in 0..MAX_CARS - 2 {
            editor.undo(&mut sim, &mut sun);
        }
        assert_eq!(sim.car_count(), 2);
        // Delete the driven car; undo brings it back, driven again.
        let before = sim.layout().clone();
        editor.select(Some(added));
        editor.delete(&mut sim);
        assert_eq!((sim.car_count(), sim.driven_index()), (1, 0));
        assert_eq!(editor.selected(), None);
        editor.undo(&mut sim, &mut sun);
        assert_eq!(sim.layout(), &before);
        while editor.can_undo() {
            editor.undo(&mut sim, &mut sun);
        }
        assert_eq!(sim.layout(), &start);
    }

    #[test]
    fn a_new_car_takes_the_nearest_free_spot() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let first = sim.layout().cars[0].pose.position;
        for _ in 1..MAX_CARS {
            add(
                &mut editor,
                &mut sim,
                Added::Car(CarType::Crossover),
                first,
                Vec3::X,
            );
        }
        assert_eq!(sim.car_count(), MAX_CARS);
        let layout = sim.layout();
        for (i, a) in layout.cars.iter().enumerate() {
            assert!(a.pose.position.distance(first) < 8.0);
            for b in &layout.cars[i + 1..] {
                assert!(!footprints_overlap(
                    (a.pose, a.car_type.bounds()),
                    (b.pose, b.car_type.bounds())
                ));
            }
        }
    }

    #[test]
    fn enter_launches_every_car() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        add(
            &mut editor,
            &mut sim,
            Added::Car(CarType::Sedan),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::X,
        );
        set_launch(&mut editor, &mut sim, SPEED, Value::Integer(36));
        editor.select(Some(CAR_OBJECT));
        set_launch(&mut editor, &mut sim, SPEED, Value::Integer(72));
        editor.start(&mut sim);
        let speeds: Vec<f32> = sim.cars().map(|c| c.velocity().0.length()).collect();
        assert!((speeds[0] - 20.0).abs() < 1e-4 && (speeds[1] - 10.0).abs() < 1e-4);
    }

    #[test]
    fn a_damaged_car_stays_damaged_when_moved_and_its_hanging_parts_move_too() {
        let mut sim = CarSim::with_start(Vec3::new(2.6, CAR_REST_HEIGHT, 0.0), Vec3::NEG_X * 8.33);
        run(&mut sim, 90);
        let version = sim.damage_version();
        assert!(version > 0);
        let hanging = |sim: &CarSim| {
            let part = &sim.detachable_parts()[0];
            let pose = sim.part_pose(part).expect("the front bumper hangs");
            let car = sim.car_pose();
            car.rotation.inverse() * (pose.position - car.position)
        };
        let before = hanging(&sim);
        let mut editor = editing();
        select(&mut editor, &sim, CAR_OBJECT);
        press(&mut editor, &mut sim, Command::Raise, 8);
        press(&mut editor, &mut sim, Command::YawLeft, 4);
        assert_eq!(sim.damage_version(), version);
        assert!(hanging(&sim).distance(before) < 1e-3);
        assert_eq!(sim.car_velocity(), (Vec3::ZERO, Vec3::ZERO));
        sim.reset();
        assert_eq!(sim.damage_version(), 0);
        assert!(sim.car_pose().position.y > 2.0);
    }

    #[test]
    fn keys_move_and_turn_above_the_ground() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        select(&mut editor, &sim, CAR_OBJECT);
        press(&mut editor, &mut sim, Command::Lower, 10);
        assert!((sim.car_pose().position.y - CAR_REST_HEIGHT).abs() < 1e-5);
        press(&mut editor, &mut sim, Command::Raise, 4);
        assert!((sim.car_pose().position.y - CAR_REST_HEIGHT - 1.0).abs() < 1e-5);
        press(&mut editor, &mut sim, Command::RollRight, 12);
        assert!((sim.car_pose().rotation * Vec3::Y).y < -0.999);
        press(&mut editor, &mut sim, Command::Lower, 40);
        assert!((sim.car_pose().position.y - 0.65).abs() < 1e-4);
        // Turning only ever pushes it up, so it is lowered onto its side again.
        press(&mut editor, &mut sim, Command::RollRight, 6);
        press(&mut editor, &mut sim, Command::Lower, 4);
        assert!((sim.car_pose().position.y - 0.93).abs() < 1e-4);
        press(&mut editor, &mut sim, Command::Raise, 200);
        assert_eq!(sim.car_pose().position.y, MAX_HEIGHT);
        // Walls only yaw.
        select(&mut editor, &sim, WALL_OBJECT);
        press(&mut editor, &mut sim, Command::RollRight, 1);
        press(&mut editor, &mut sim, Command::PitchUp, 1);
        assert_eq!(wall(&sim).rotation, Quat::IDENTITY);
        press(&mut editor, &mut sim, Command::YawLeft, 6);
        assert!((wall(&sim).rotation * Vec3::X).z < -0.999);
        press(&mut editor, &mut sim, Command::Lower, 1);
        assert_eq!(wall(&sim).position.y, WALL.half_extents.y);
    }

    #[test]
    fn fields_obey_the_limits_and_need_a_selection_in_edit_mode() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let start = sim.state_hash();
        editor.set_position(&mut sim, Vec3::ZERO);
        editor.set_angles(&mut sim, [0.0, 0.0, 180.0]);
        assert_eq!(sim.state_hash(), start);
        editor.select(Some(CAR_OBJECT));
        editor.set_position(&mut sim, Vec3::new(500.0, -3.0, -500.0));
        let position = sim.car_pose().position;
        assert_eq!(position, Vec3::new(AREA, CAR_REST_HEIGHT, -AREA));
        editor.set_position(&mut sim, Vec3::new(0.0, 100.0, 0.0));
        assert_eq!(sim.car_pose().position.y, MAX_HEIGHT);
        editor.set_position(&mut sim, Vec3::new(0.0, 0.0, 0.0));
        editor.set_angles(&mut sim, [0.0, 0.0, 180.0]);
        assert!(sim.car_pose().position.y >= CAR_REST_HEIGHT - 1e-4);
        set_launch(&mut editor, &mut sim, SPEED, Value::Integer(900));
        assert_eq!(launch(&editor, &sim).speed_kmh, MAX_SPEED_KMH);
        editor.toggle();
        let paused = sim.state_hash();
        editor.set_position(&mut sim, Vec3::ZERO);
        assert_eq!(sim.state_hash(), paused);
    }

    #[test]
    fn dragging_keeps_the_grabbed_point_under_the_cursor() {
        let mut sim = CarSim::new();
        let mut editor = editing();
        let eye = Vec3::new(60.0, 10.0, 8.0);
        let towards = |point: Vec3| Ray {
            origin: eye,
            direction: (point - eye).normalize(),
        };
        let start = sim.car_pose().position;
        // A point on the car's roof, off its centre.
        let grabbed = start + Vec3::new(1.0, 0.56, 0.3);
        let ray = towards(grabbed);
        assert!(editor.press(&sim, &ray, (0.0, 0.0)));
        let (_, distance) = pick(&sim, &ray).expect("hit");
        let point = ray.origin + ray.direction * distance;
        editor.drag(&mut sim, &ray);
        assert!(sim.car_pose().position.distance(start) < 1e-3, "no jump");
        let moved = point + Vec3::new(-20.0, 0.0, 5.0);
        editor.drag(&mut sim, &towards(moved));
        let now = sim.car_pose().position;
        assert!(
            now.distance(start + Vec3::new(-20.0, 0.0, 5.0)) < 1e-3,
            "{now}"
        );
        // Above the horizon: stays.
        editor.drag(&mut sim, &towards(eye + Vec3::new(-1.0, 0.5, 0.0)));
        assert_eq!(sim.car_pose().position, now);
        editor.release(None);
        editor.drag(&mut sim, &towards(point));
        assert_eq!(sim.car_pose().position, now);
    }

    /// Each change through the inspector's description ends where the car's own calls do.
    #[test]
    fn the_values_of_a_car_are_read_and_set_by_name() {
        let mut sim = CarSim::new();
        for (name, value) in [
            (TYPE, Value::Choice(1)),
            (DRIVEN, Value::Flag(true)),
            (SPEED, Value::Integer(70)),
            (DIRECTION, Value::Choice(2)),
            (SPIN, Value::Integers([1, 2, -3])),
        ] {
            sim.set_value(CAR_OBJECT, name, value);
            assert_eq!(sim.value(CAR_OBJECT, name), Some(value), "{name}");
        }
        assert_eq!(sim.value(CAR_OBJECT, "colour"), None);
        assert_eq!(sim.value(WALL_OBJECT, TYPE), None);
        // One car always has the driver.
        sim.set_value(CAR_OBJECT, DRIVEN, Value::Flag(false));
        assert_eq!(sim.value(CAR_OBJECT, DRIVEN), Some(Value::Flag(true)));
    }

    #[test]
    fn launch_keys_stop_at_the_limits_and_the_directions_go_round() {
        let mut sim = CarSim::new();
        let mut editor = Editor::default();
        launch_key(&mut editor, &mut sim, LaunchKey::Slower);
        assert_eq!(launch(&editor, &sim), Launch::default());
        for _ in 0..30 {
            launch_key(&mut editor, &mut sim, LaunchKey::Faster);
        }
        assert_eq!(launch(&editor, &sim).speed_kmh, MAX_SPEED_KMH);
        let mut direction = Launch::default().direction;
        for _ in 0..5 {
            launch_key(&mut editor, &mut sim, LaunchKey::Turn);
            direction = direction.next();
            assert_eq!(launch(&editor, &sim).direction, direction);
        }
    }

    /// The panels write a value only when it was changed: numbers with more decimals than
    /// are shown, in every section a car or an obstacle has, stay as they are.
    #[test]
    fn showing_the_panels_of_the_car_scene_changes_nothing() {
        let context = egui::Context::default();
        editor_ui::install_theme(&context);
        let mut panels = editor_ui::EditorUi::open(None);
        let mut sim = CarSim::new();
        let mut editor = editing();
        let mut sun = Sun::default();
        let car = Added::Car(CarType::Crossover);
        add(&mut editor, &mut sim, car, Vec3::ZERO, Vec3::X);
        let added = editor.selected().expect("selected");
        let launch = Value::Integers([-181, 7, 33]);
        editor.set_value(&mut sim, added, SPIN, launch);
        let turned = Pose {
            position: Vec3::new(10.123_456, 25.0, -0.000_123),
            rotation: Quat::from_euler(glam::EulerRot::YZX, 1.234_567, 0.3, 2.9),
        };
        for id in [added, WALL_OBJECT] {
            sim.place(id, turned);
        }
        let mut files = SceneFiles::new(None, None, &sim, sun);
        let car_files = CarFiles::start(None, &mut sim);
        let ids: Vec<ObjectId> = sim.objects().map(|object| object.id).collect();
        for id in ids.into_iter().map(Some).chain([None]) {
            editor.select(id);
            let (hash, layout) = (sim.state_hash(), sim.layout().clone());
            for _ in 0..3 {
                let size = egui::vec2(1280.0, 720.0);
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                let camera = editor::gizmo::Camera {
                    eye: Vec3::new(10.0, 5.0, 0.0),
                    target: Vec3::ZERO,
                    fov_y: 1.0,
                    size: (1280.0, 720.0),
                };
                let output = context.run_ui(input, |ui| {
                    let model = editor_ui::Model {
                        editor: &mut editor,
                        scene: &mut sim,
                        sun: &mut sun,
                        files: &mut files,
                        data: editor_ui::DataReport {
                            title: "Car data",
                            lines: car_files.statuses(),
                        },
                    };
                    let frame = editor_ui::FrameContext {
                        spawn: Spawn {
                            at: Vec3::ZERO,
                            facing: Vec3::X,
                        },
                        seconds: 1.0 / 60.0,
                        camera,
                    };
                    let actions = panels.show(ui, model, frame);
                    assert_eq!(actions, editor_ui::Actions::default());
                });
                output.drop_without_applying_deltas();
            }
            assert_eq!(sim.state_hash(), hash, "{id:?}");
            assert_eq!(sim.layout(), &layout, "{id:?}");
            assert!(!files.unsaved(&sim, sun));
        }
    }
}
