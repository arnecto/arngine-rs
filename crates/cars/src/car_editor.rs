//! The cars in the engine's editor: tests of the engine's scene with them.

pub(crate) mod tests {
    use std::f32::consts::PI;

    use glam::{Quat, Vec3};

    use crate::car::launch::{Launch, MAX_SPEED_KMH, MAX_SPIN_DPS};
    use crate::car::{CAR_REST_HEIGHT, CarId, MAX_CARS, WALL};
    use crate::car_module::CarModule;
    use crate::car_module::tests::{drive, scene as scene_with, view};
    use crate::car_objects::{self, DIRECTION, DRIVEN, SPEED, SPIN, TYPE};
    use crate::car_type::CarType;
    use crate::vehicle::CarInput;
    use engine::module::base::Pose;
    use engine::module::editor::{self, Command, EditScene, ObjectView, Ray, Spawn, pick};
    use engine::module::editor_ui;
    use engine::module::input::KeyCode;
    use engine::module::level::Level;
    use engine::module::level::files::LevelFiles;
    use engine::module::object::Value;
    use engine::module::obstacle::{MAX_OBSTACLES, ObstacleKind, RAMP_ANGLE_DEG};
    use engine::module::placement::{AREA, MAX_HEIGHT, floor_height, footprints_overlap};
    use engine::module::scene::{KeyAction, KeyContext, Scene, SceneModule};
    use engine::module::sun::Sun;
    use engine::module::world::ObjectId;

    pub(crate) type Editor = editor::Editor<Scene>;

    /// Adds as the Add menu does.
    pub(crate) fn add(editor: &mut Editor, scene: &mut Scene, what: &str, at: Vec3, facing: Vec3) {
        let mut entries = scene.catalog().additions.iter();
        let index = entries.position(|entry| entry.label == what);
        editor.add(scene, index.expect("an entry"), Spawn { at, facing });
    }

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

    fn new_scene() -> Scene {
        scene_with(None, CarType::SEDAN)
    }

    /// The object of the default scene called `name`.
    fn named(scene: &Scene, name: &str) -> ObjectId {
        scene.object(name).expect("the object exists")
    }

    fn car_object(scene: &Scene) -> ObjectId {
        named(scene, "sedan 1")
    }

    fn wall_object(scene: &Scene) -> ObjectId {
        named(scene, "wall 1")
    }

    fn pillar_object(scene: &Scene) -> ObjectId {
        named(scene, "pillar 1")
    }

    fn object_of(scene: &Scene, id: ObjectId) -> ObjectView<'_> {
        EditScene::object(scene, id).expect("the object exists")
    }

    fn pose_of(scene: &Scene, id: ObjectId) -> Pose {
        object_of(scene, id).pose
    }

    fn name_of(scene: &Scene, id: ObjectId) -> String {
        object_of(scene, id).name.to_string()
    }

    fn names(scene: &Scene) -> Vec<String> {
        EditScene::objects(scene)
            .map(|object| object.name.to_string())
            .collect()
    }

    fn wall(scene: &Scene) -> Pose {
        pose_of(scene, wall_object(scene))
    }

    fn pillar(scene: &Scene) -> Pose {
        pose_of(scene, pillar_object(scene))
    }

    fn obstacle_count(scene: &Scene) -> usize {
        EditScene::objects(scene).count() - view(scene).car_count()
    }

    /// Throws the driven car, as `CarSim::launch` does.
    fn launch_driven(scene: &mut Scene, velocity: Vec3) {
        let (cars, world) = scene.module_mut::<CarModule>().expect("there");
        cars.cars_mut().launch(world, velocity);
    }

    /// The car whose launch the keys change: the selected one in edit mode, else the driven
    /// one.
    fn target(editor: &Editor, scene: &Scene) -> CarId {
        car_objects::target(view(scene).layout(), editor.selected())
    }

    fn launch(editor: &Editor, scene: &Scene) -> Launch {
        let car = view(scene).layout().car(target(editor, scene));
        car.map_or_else(Launch::default, |c| c.launch)
    }

    /// Presses a launch key and does what the cars want, as `SceneApp` does.
    pub(crate) fn launch_key(editor: &mut Editor, scene: &mut Scene, key: KeyCode) {
        let context = KeyContext {
            editing: editor.active(),
            repeat: false,
            selected: editor.selected(),
        };
        let (cars, _) = scene.module_mut::<CarModule>().expect("there");
        let Some(KeyAction::Set {
            id,
            property,
            value,
            undo_step: true,
        }) = cars.key(key, &context)
        else {
            panic!("a launch key");
        };
        editor.commit();
        editor.set_value(scene, id, property, value);
        editor.commit();
    }

    fn select(editor: &mut Editor, scene: &Scene, object: ObjectId) {
        let at = pose_of(scene, object).position;
        assert!(editor.press(scene, &down(at.x, at.z), (0.0, 0.0)));
        editor.release(Some((0.0, 0.0)));
        assert_eq!(editor.selected(), Some(object));
    }

    fn press(editor: &mut Editor, scene: &mut Scene, command: Command, times: u32) {
        for _ in 0..times {
            editor.command(scene, command);
        }
    }

    fn run(scene: &mut Scene, ticks: u32) {
        drive(scene, CarInput::default(), ticks);
    }

    /// As the buttons of the inspector do for the car that is selected.
    fn set_type(editor: &mut Editor, scene: &mut Scene, car_type: CarType) {
        let value = Value::Choice(car_type.index());
        let id = view(scene).layout().cars[0].id.object();
        editor.choose(scene, id, TYPE, value);
    }

    /// As the fields of the inspector do for the car whose launch the keys change.
    fn set_launch(editor: &mut Editor, scene: &mut Scene, property: &str, value: Value) {
        let id = target(editor, scene).object();
        editor.set_value(scene, id, property, value);
    }

    fn state(scene: &Scene) -> Level {
        editor::capture(scene, Sun::default())
    }

    #[test]
    fn start_launches_reset_restores_the_layout_and_default_restores_the_scene() {
        let mut scene = new_scene();
        let default = scene.state_hash();
        let mut editor = editing();
        select(&mut editor, &scene, pillar_object(&scene));
        press(&mut editor, &mut scene, Command::YawLeft, 3);
        select(&mut editor, &scene, car_object(&scene));
        press(&mut editor, &mut scene, Command::Raise, 4);
        for _ in 0..5 {
            launch_key(&mut editor, &mut scene, KeyCode::Equal);
        }
        let (car, turned) = (view(&scene).car_pose(), pillar(&scene));
        editor.start(&mut scene);
        assert!(!editor.active());
        let speed = view(&scene).car_velocity().0;
        assert!(speed.distance(Vec3::NEG_X * (50.0 / 3.6)) < 1e-4, "{speed}");
        run(&mut scene, 120);
        let first = scene.state_hash();
        assert!(view(&scene).car_pose().position.distance(car.position) > 3.0);
        // Pausing and resuming changes nothing.
        editor.toggle();
        editor.toggle();
        assert_eq!(scene.state_hash(), first);
        // Enter while running replays.
        editor.start(&mut scene);
        run(&mut scene, 120);
        assert_eq!(scene.state_hash(), first);
        scene.reset();
        assert_eq!(view(&scene).car_pose().position, car.position);
        assert!(view(&scene).car_pose().rotation.angle_between(car.rotation) < 1e-3);
        assert_eq!(pillar(&scene).rotation, turned.rotation);
        assert_eq!(view(&scene).car_velocity(), (Vec3::ZERO, Vec3::ZERO));
        editor.restore_default(&mut scene);
        assert_eq!(scene.state_hash(), default);
        assert_eq!(pillar(&scene).rotation, Quat::IDENTITY);
        assert_eq!(launch(&editor, &scene).speed_kmh, 0);
    }

    #[test]
    fn the_launch_spins_the_car_and_can_be_undone() {
        let mut scene = new_scene();
        run(&mut scene, 30);
        let mut editor = editing();
        set_launch(
            &mut editor,
            &mut scene,
            SPIN,
            Value::Integers([-180, 0, 1000]),
        );
        assert_eq!(launch(&editor, &scene).spin_dps, [-180, 0, MAX_SPIN_DPS]);
        set_launch(&mut editor, &mut scene, SPIN, Value::Integers([-180, 0, 0]));
        // Lift the car, so that the ground does not stop the spin at once.
        editor.select(Some(car_object(&scene)));
        editor.set_position(&mut scene, Vec3::new(50.0, 15.0, 0.0));
        editor.start(&mut scene);
        let (_, spin) = view(&scene).car_velocity();
        let local = view(&scene).car_pose().rotation.inverse() * spin;
        assert!(local.distance(Vec3::new(0.0, 0.0, -PI)) < 1e-4, "{local}");
        run(&mut scene, 20);
        let nose = view(&scene).car_pose().rotation * Vec3::X;
        assert!(nose.y < -0.5, "{nose}");
        editor.toggle();
        editor.undo(&mut scene, &mut Sun::default());
        editor.undo(&mut scene, &mut Sun::default());
        assert_eq!(launch(&editor, &scene).spin_dps, [0; 3]);
    }

    #[test]
    fn a_car_jumps_off_an_added_ramp() {
        let mut scene = new_scene();
        run(&mut scene, 30);
        let mut editor = editing();
        add(
            &mut editor,
            &mut scene,
            "Ramp",
            Vec3::new(30.0, 0.0, 0.0),
            Vec3::X,
        );
        let id = editor.selected().expect("the ramp is selected");
        let ramp = pose_of(&scene, id);
        // On the ground, rising towards where the car looks (-x).
        let bounds = ObstacleKind::Ramp.bounds();
        assert!((ramp.position.y - floor_height(ramp.rotation, bounds)).abs() < 1e-5);
        let up = ramp.rotation * Vec3::X;
        assert!(up.x < -0.95 && (up.y - RAMP_ANGLE_DEG.to_radians().sin()).abs() < 1e-4);
        editor.toggle();
        launch_driven(&mut scene, Vec3::NEG_X * (60.0 / 3.6));
        let (mut highest, mut farthest) = (0.0_f32, 0.0_f32);
        for _ in 0..240 {
            drive(&mut scene, CarInput::default(), 1);
            let position = view(&scene).car_pose().position;
            highest = highest.max(position.y);
            farthest = farthest.max(50.0 - position.x);
        }
        assert!(highest > CAR_REST_HEIGHT + 1.2, "{highest}");
        // It flies on well past the ramp's top end, at about x = 27.6.
        assert!(farthest > 30.0, "{farthest}");
    }

    #[test]
    fn a_moved_pillar_is_solid_where_it_now_stands() {
        let mut scene = new_scene();
        run(&mut scene, 10);
        let mut moved = pillar(&scene);
        moved.position = Vec3::new(44.0, 2.0, 0.0);
        let id = pillar_object(&scene);
        scene.place(id, moved);
        launch_driven(&mut scene, Vec3::NEG_X * 10.0);
        run(&mut scene, 90);
        assert!(view(&scene).damage_version() > 0);
        assert!(view(&scene).car_pose().position.x > 45.0);
    }

    #[test]
    fn the_type_of_the_car_is_a_change_of_the_layout_that_can_be_undone() {
        let mut scene = new_scene();
        let mut sun = Sun::default();
        let mut editor = Editor::default();
        // Outside edit mode nothing changes.
        set_type(&mut editor, &mut scene, CarType::CROSSOVER);
        assert_eq!(view(&scene).layout().cars[0].car_type, CarType::SEDAN);
        editor.toggle();
        editor.select(Some(car_object(&scene)));
        set_type(&mut editor, &mut scene, CarType::CROSSOVER);
        assert_eq!(view(&scene).layout().cars[0].car_type, CarType::CROSSOVER);
        assert_eq!(view(&scene).wanted_type(), Some(CarType::CROSSOVER));
        assert_eq!(names(&scene)[0], "crossover 1");
        assert!(editor.status(&scene).contains("selected: crossover 1"));
        // Asking again for the same type is not a step.
        set_type(&mut editor, &mut scene, CarType::CROSSOVER);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(view(&scene).layout().cars[0].car_type, CarType::SEDAN);
        assert_eq!(view(&scene).wanted_type(), None);
        assert!(!editor.can_undo());
        editor.redo(&mut scene, &mut sun);
        assert_eq!(view(&scene).layout().cars[0].car_type, CarType::CROSSOVER);
        // The limits that keep the car above the ground are those of its type: turned
        // onto its roof, the crossover's is higher.
        let roof_height = |scene: &Scene| view(scene).layout().cars[0].pose.position.y;
        editor.set_angles(&mut scene, [0.0, 0.0, 180.0]);
        let low = Vec3::new(50.0, 0.0, 0.0);
        editor.set_position(&mut scene, low);
        assert!(
            (roof_height(&scene) - 0.85).abs() < 1e-4,
            "{}",
            roof_height(&scene)
        );
        set_type(&mut editor, &mut scene, CarType::SEDAN);
        editor.set_position(&mut scene, low);
        assert!(
            (roof_height(&scene) - 0.65).abs() < 1e-4,
            "{}",
            roof_height(&scene)
        );
        // Going to a taller type lifts a car that would then be in the ground.
        set_type(&mut editor, &mut scene, CarType::CROSSOVER);
        assert!(
            (roof_height(&scene) - 0.85).abs() < 1e-4,
            "{}",
            roof_height(&scene)
        );
        // Loading the default scene brings the sedan back.
        editor.restore_default(&mut scene);
        assert_eq!(view(&scene).layout().cars[0].car_type, CarType::SEDAN);
    }

    #[test]
    fn obstacles_are_added_and_deleted_and_the_last_car_cannot_be() {
        let mut scene = new_scene();
        let mut editor = editing();
        assert_eq!(names(&scene), ["sedan 1", "wall 1", "pillar 1"]);
        add(
            &mut editor,
            &mut scene,
            "Wall",
            Vec3::new(500.0, 7.0, 3.0),
            Vec3::X,
        );
        let added = editor.selected().expect("selected");
        assert_eq!(name_of(&scene, added), "wall 2");
        assert_eq!(
            pose_of(&scene, added).position,
            Vec3::new(AREA, WALL.half_extents.y, 3.0)
        );
        // Deleting an earlier one changes neither the other's identity nor its name.
        editor.select(Some(wall_object(&scene)));
        editor.delete(&mut scene);
        assert_eq!(editor.selected(), None);
        assert_eq!(names(&scene), ["sedan 1", "pillar 1", "wall 2"]);
        assert_eq!(name_of(&scene, added), "wall 2");
        editor.select(Some(car_object(&scene)));
        editor.delete(&mut scene);
        assert_eq!(names(&scene)[0], "sedan 1");
        for _ in 0..MAX_OBSTACLES + 3 {
            add(
                &mut editor,
                &mut scene,
                "Pillar",
                Vec3::new(30.0, 0.0, 30.0),
                Vec3::X,
            );
        }
        assert_eq!(obstacle_count(&scene), MAX_OBSTACLES);
        scene.reset();
        assert_eq!(obstacle_count(&scene), MAX_OBSTACLES);
        editor.toggle();
        add(&mut editor, &mut scene, "Pillar", Vec3::ZERO, Vec3::X);
        editor.delete(&mut scene);
        assert_eq!(obstacle_count(&scene), MAX_OBSTACLES);
    }

    #[test]
    fn several_cars_move_turn_and_go_as_one_step_and_one_car_stays() {
        let mut scene = new_scene();
        let mut editor = editing();
        let mut sun = Sun::default();
        add(
            &mut editor,
            &mut scene,
            "Sedan",
            Vec3::new(30.0, 0.0, 9.0),
            Vec3::X,
        );
        let second = editor.selected().expect("selected");
        let first = car_object(&scene);
        let start = state(&scene);
        let apart = pose_of(&scene, second).position - pose_of(&scene, first).position;
        editor.toggle_selected(first);
        assert_eq!(editor.selection(), [second, first]);
        // Both cars: the set may not go.
        assert!(!editor.can_delete(&scene));
        editor.delete(&mut scene);
        assert_eq!(state(&scene), start);
        press(&mut editor, &mut scene, Command::Raise, 4);
        let now = pose_of(&scene, second).position - pose_of(&scene, first).position;
        assert!(now.distance(apart) < 1e-3, "{now} {apart}");
        for _ in 0..4 {
            editor.undo(&mut scene, &mut sun);
        }
        assert_eq!(state(&scene), start);
        press(&mut editor, &mut scene, Command::YawLeft, 12);
        let now = pose_of(&scene, second).position - pose_of(&scene, first).position;
        assert!(now.distance(-apart) < 1e-2, "{now} {apart}");
        // The launch of both, as one step.
        let before = state(&scene);
        editor.choose_selected(&mut scene, SPEED, Value::Integer(40));
        for id in [first, second] {
            assert_eq!(scene.value(id, SPEED), Some(Value::Integer(40)));
        }
        editor.undo(&mut scene, &mut sun);
        assert_eq!(state(&scene), before);
        // With a wall instead of a car, the driven car goes and the other takes the wheel.
        editor.select(Some(first));
        editor.toggle_selected(wall_object(&scene));
        editor.delete(&mut scene);
        assert_eq!(names(&scene), ["sedan 2", "pillar 1"]);
        assert_eq!(view(&scene).layout().driven.object(), second);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(state(&scene), before);
    }

    #[test]
    fn a_car_is_copied_with_its_settings_but_not_the_wheel_and_up_to_the_limit() {
        let mut scene = new_scene();
        let mut editor = editing();
        let mut sun = Sun::default();
        let first = car_object(&scene);
        editor.choose(
            &mut scene,
            first,
            TYPE,
            Value::Choice(CarType::CROSSOVER.index()),
        );
        editor.choose(&mut scene, first, SPEED, Value::Integer(60));
        editor.choose(&mut scene, first, SPIN, Value::Integers([1, 2, 3]));
        let start = state(&scene);
        editor.select(Some(first));
        editor.duplicate(&mut scene);
        let copy = editor.selected().expect("the copy");
        assert_eq!(name_of(&scene, copy), "crossover 2");
        for name in [TYPE, SPEED, DIRECTION, SPIN] {
            assert_eq!(scene.value(copy, name), scene.value(first, name), "{name}");
        }
        assert_eq!(scene.value(copy, DRIVEN), Some(Value::Flag(false)));
        assert_eq!(view(&scene).layout().driven.object(), first);
        let of = |id| {
            let object = object_of(&scene, id);
            (object.pose, object.bounds)
        };
        assert!(!footprints_overlap(of(first), of(copy)));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(state(&scene), start);
        editor.select(Some(first));
        editor.copy(&scene);
        for n in 1..MAX_CARS + 2 {
            editor.paste(&mut scene, Vec3::new(20.0, 0.0, 20.0));
            assert_eq!(view(&scene).layout().cars.len(), (n + 1).min(MAX_CARS));
        }
    }

    #[test]
    fn undo_and_redo_cover_every_kind_of_edit() {
        let mut scene = new_scene();
        let mut editor = editing();
        let mut sun = Sun::default();
        let mut states = vec![state(&scene)];
        add(
            &mut editor,
            &mut scene,
            "Pillar",
            Vec3::new(20.0, 0.0, 9.0),
            Vec3::X,
        );
        states.push(state(&scene));
        press(&mut editor, &mut scene, Command::YawLeft, 1);
        states.push(state(&scene));
        editor.select(Some(wall_object(&scene)));
        editor.delete(&mut scene);
        states.push(state(&scene));
        launch_key(&mut editor, &mut scene, KeyCode::Equal);
        states.push(state(&scene));
        launch_key(&mut editor, &mut scene, KeyCode::KeyT);
        states.push(state(&scene));
        editor.select(Some(car_object(&scene)));
        editor.set_angles(&mut scene, [20.0, 0.0, 0.0]);
        editor.commit();
        states.push(state(&scene));
        editor.restore_default(&mut scene);
        states.push(state(&scene));
        for expected in states.iter().rev().skip(1) {
            editor.undo(&mut scene, &mut sun);
            assert_eq!(&state(&scene), expected);
        }
        assert!(!editor.can_undo() && editor.can_redo());
        editor.undo(&mut scene, &mut sun);
        assert_eq!(state(&scene), states[0]);
        for expected in &states[1..] {
            editor.redo(&mut scene, &mut sun);
            assert_eq!(&state(&scene), expected);
        }
        assert!(!editor.can_redo());
        // A new change forgets what was undone.
        editor.undo(&mut scene, &mut sun);
        launch_key(&mut editor, &mut scene, KeyCode::Equal);
        assert!(!editor.can_redo());
    }

    #[test]
    fn deleted_and_added_obstacles_keep_damage_and_are_solid() {
        let mut scene = new_scene();
        let mut editor = editing();
        let mut sun = Sun::default();
        run(&mut scene, 10);
        add(
            &mut editor,
            &mut scene,
            "Pillar",
            Vec3::new(44.0, 0.0, 0.0),
            Vec3::X,
        );
        launch_driven(&mut scene, Vec3::NEG_X * 10.0);
        run(&mut scene, 90);
        let version = view(&scene).damage_version();
        assert!(version > 0);
        assert!(view(&scene).car_pose().position.x > 45.0);
        let car = view(&scene).car_pose();
        editor.delete(&mut scene);
        editor.undo(&mut scene, &mut sun);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(view(&scene).damage_version(), version);
        assert_eq!(view(&scene).car_pose().position, car.position);
        assert_eq!(obstacle_count(&scene), 2);
        // Without the added pillar the same launch goes further.
        scene.reset();
        launch_driven(&mut scene, Vec3::NEG_X * 10.0);
        run(&mut scene, 90);
        assert!(view(&scene).car_pose().position.x < 40.0);
    }

    #[test]
    fn cars_are_added_driven_launched_and_deleted_with_undo() {
        let mut scene = new_scene();
        let mut sun = Sun::default();
        let mut editor = Editor::default();
        let facing = Vec3::new(0.0, -0.5, 1.0);
        // Outside edit mode nothing is added.
        add(&mut editor, &mut scene, "Sedan", Vec3::ZERO, facing);
        assert_eq!(view(&scene).car_count(), 1);
        editor.toggle();
        let start = scene.layout().clone();
        add(
            &mut editor,
            &mut scene,
            "Crossover",
            Vec3::new(20.0, 3.0, 12.0),
            facing,
        );
        let added = editor.selected().expect("selected");
        assert_eq!(name_of(&scene, added), "crossover 1");
        let pose = pose_of(&scene, added);
        assert!(
            pose.position
                .distance(Vec3::new(20.0, CAR_REST_HEIGHT, 12.0))
                < 1e-4
        );
        assert!((pose.rotation * Vec3::X).distance(Vec3::Z) < 1e-4);
        assert_eq!(
            pick(&scene, &down(20.0, 12.0)).map(|(object, _)| object),
            Some(added)
        );
        // Keys and fields change the selected car's launch only.
        launch_key(&mut editor, &mut scene, KeyCode::Equal);
        assert_eq!(view(&scene).layout().cars[1].launch.speed_kmh, 10);
        assert_eq!(view(&scene).layout().cars[0].launch.speed_kmh, 0);
        assert!(
            editor
                .status(&scene)
                .contains("launch of crossover 1 10 km/h")
        );
        editor.choose(&mut scene, added, DRIVEN, Value::Flag(true));
        assert_eq!(view(&scene).driven_index(), 1);
        // Without a selection they change the driven car's.
        editor.select(None);
        launch_key(&mut editor, &mut scene, KeyCode::Equal);
        assert_eq!(view(&scene).layout().cars[1].launch.speed_kmh, 20);
        for _ in 0..MAX_CARS {
            add(
                &mut editor,
                &mut scene,
                "Sedan",
                Vec3::new(30.0, 0.0, 30.0),
                facing,
            );
        }
        assert_eq!(view(&scene).car_count(), MAX_CARS);
        for _ in 0..MAX_CARS - 2 {
            editor.undo(&mut scene, &mut sun);
        }
        assert_eq!(view(&scene).car_count(), 2);
        // Delete the driven car; undo brings it back, driven again.
        let before = scene.layout().clone();
        editor.select(Some(added));
        editor.delete(&mut scene);
        assert_eq!(
            (view(&scene).car_count(), view(&scene).driven_index()),
            (1, 0)
        );
        assert_eq!(editor.selected(), None);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(scene.layout(), &before);
        while editor.can_undo() {
            editor.undo(&mut scene, &mut sun);
        }
        assert_eq!(scene.layout(), &start);
    }

    #[test]
    fn a_new_car_takes_the_nearest_free_spot() {
        let mut scene = new_scene();
        let mut editor = editing();
        let first = view(&scene).layout().cars[0].pose.position;
        for _ in 1..MAX_CARS {
            add(&mut editor, &mut scene, "Crossover", first, Vec3::X);
        }
        assert_eq!(view(&scene).car_count(), MAX_CARS);
        let layout = view(&scene).layout();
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
        let mut scene = new_scene();
        let mut editor = editing();
        add(
            &mut editor,
            &mut scene,
            "Sedan",
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::X,
        );
        set_launch(&mut editor, &mut scene, SPEED, Value::Integer(36));
        editor.select(Some(car_object(&scene)));
        set_launch(&mut editor, &mut scene, SPEED, Value::Integer(72));
        editor.start(&mut scene);
        let speeds: Vec<f32> = view(&scene)
            .cars()
            .map(|c| c.velocity().0.length())
            .collect();
        assert!((speeds[0] - 20.0).abs() < 1e-4 && (speeds[1] - 10.0).abs() < 1e-4);
    }

    #[test]
    fn a_damaged_car_stays_damaged_when_moved_and_its_hanging_parts_move_too() {
        let mut scene = new_scene();
        let car = car_object(&scene);
        let position = Vec3::new(2.6, CAR_REST_HEIGHT, 0.0);
        let pose = Pose {
            position,
            ..pose_of(&scene, car)
        };
        scene.place(car, pose);
        launch_driven(&mut scene, Vec3::NEG_X * 8.33);
        run(&mut scene, 90);
        let version = view(&scene).damage_version();
        assert!(version > 0);
        let hanging = |scene: &Scene| {
            let part = &view(scene).detachable_parts()[0];
            let pose = view(scene).part_pose(part).expect("the front bumper hangs");
            let car = view(scene).car_pose();
            car.rotation.inverse() * (pose.position - car.position)
        };
        let before = hanging(&scene);
        let mut editor = editing();
        select(&mut editor, &scene, car_object(&scene));
        press(&mut editor, &mut scene, Command::Raise, 8);
        press(&mut editor, &mut scene, Command::YawLeft, 4);
        assert_eq!(view(&scene).damage_version(), version);
        assert!(hanging(&scene).distance(before) < 1e-3);
        assert_eq!(view(&scene).car_velocity(), (Vec3::ZERO, Vec3::ZERO));
        scene.reset();
        assert_eq!(view(&scene).damage_version(), 0);
        assert!(view(&scene).car_pose().position.y > 2.0);
    }

    #[test]
    fn keys_move_and_turn_above_the_ground() {
        let mut scene = new_scene();
        let mut editor = editing();
        select(&mut editor, &scene, car_object(&scene));
        press(&mut editor, &mut scene, Command::Lower, 10);
        assert!((view(&scene).car_pose().position.y - CAR_REST_HEIGHT).abs() < 1e-5);
        press(&mut editor, &mut scene, Command::Raise, 4);
        assert!((view(&scene).car_pose().position.y - CAR_REST_HEIGHT - 1.0).abs() < 1e-5);
        press(&mut editor, &mut scene, Command::RollRight, 12);
        assert!((view(&scene).car_pose().rotation * Vec3::Y).y < -0.999);
        press(&mut editor, &mut scene, Command::Lower, 40);
        assert!((view(&scene).car_pose().position.y - 0.65).abs() < 1e-4);
        // Turning only ever pushes it up, so it is lowered onto its side again.
        press(&mut editor, &mut scene, Command::RollRight, 6);
        press(&mut editor, &mut scene, Command::Lower, 4);
        assert!((view(&scene).car_pose().position.y - 0.93).abs() < 1e-4);
        press(&mut editor, &mut scene, Command::Raise, 200);
        assert_eq!(view(&scene).car_pose().position.y, MAX_HEIGHT);
        // Walls only yaw.
        select(&mut editor, &scene, wall_object(&scene));
        press(&mut editor, &mut scene, Command::RollRight, 1);
        press(&mut editor, &mut scene, Command::PitchUp, 1);
        assert_eq!(wall(&scene).rotation, Quat::IDENTITY);
        press(&mut editor, &mut scene, Command::YawLeft, 6);
        assert!((wall(&scene).rotation * Vec3::X).z < -0.999);
        press(&mut editor, &mut scene, Command::Lower, 1);
        assert_eq!(wall(&scene).position.y, WALL.half_extents.y);
    }

    #[test]
    fn fields_obey_the_limits_and_need_a_selection_in_edit_mode() {
        let mut scene = new_scene();
        let mut editor = editing();
        let start = scene.state_hash();
        editor.set_position(&mut scene, Vec3::ZERO);
        editor.set_angles(&mut scene, [0.0, 0.0, 180.0]);
        assert_eq!(scene.state_hash(), start);
        editor.select(Some(car_object(&scene)));
        editor.set_position(&mut scene, Vec3::new(500.0, -3.0, -500.0));
        let position = view(&scene).car_pose().position;
        assert_eq!(position, Vec3::new(AREA, CAR_REST_HEIGHT, -AREA));
        editor.set_position(&mut scene, Vec3::new(0.0, 100.0, 0.0));
        assert_eq!(view(&scene).car_pose().position.y, MAX_HEIGHT);
        editor.set_position(&mut scene, Vec3::new(0.0, 0.0, 0.0));
        editor.set_angles(&mut scene, [0.0, 0.0, 180.0]);
        assert!(view(&scene).car_pose().position.y >= CAR_REST_HEIGHT - 1e-4);
        set_launch(&mut editor, &mut scene, SPEED, Value::Integer(900));
        assert_eq!(launch(&editor, &scene).speed_kmh, MAX_SPEED_KMH);
        editor.toggle();
        let paused = scene.state_hash();
        editor.set_position(&mut scene, Vec3::ZERO);
        assert_eq!(scene.state_hash(), paused);
    }

    #[test]
    fn dragging_keeps_the_grabbed_point_under_the_cursor() {
        let mut scene = new_scene();
        let mut editor = editing();
        let eye = Vec3::new(60.0, 10.0, 8.0);
        let towards = |point: Vec3| Ray {
            origin: eye,
            direction: (point - eye).normalize(),
        };
        let start = view(&scene).car_pose().position;
        // A point on the car's roof, off its centre.
        let grabbed = start + Vec3::new(1.0, 0.56, 0.3);
        let ray = towards(grabbed);
        assert!(editor.press(&scene, &ray, (0.0, 0.0)));
        let (_, distance) = pick(&scene, &ray).expect("hit");
        let point = ray.origin + ray.direction * distance;
        editor.drag(&mut scene, &ray);
        assert!(
            view(&scene).car_pose().position.distance(start) < 1e-3,
            "no jump"
        );
        let moved = point + Vec3::new(-20.0, 0.0, 5.0);
        editor.drag(&mut scene, &towards(moved));
        let now = view(&scene).car_pose().position;
        assert!(
            now.distance(start + Vec3::new(-20.0, 0.0, 5.0)) < 1e-3,
            "{now}"
        );
        // Above the horizon: stays.
        editor.drag(&mut scene, &towards(eye + Vec3::new(-1.0, 0.5, 0.0)));
        assert_eq!(view(&scene).car_pose().position, now);
        editor.release(None);
        editor.drag(&mut scene, &towards(point));
        assert_eq!(view(&scene).car_pose().position, now);
    }

    /// Each change through the inspector's description ends where the car's own calls do.
    #[test]
    fn the_values_of_a_car_are_read_and_set_by_name() {
        let mut scene = new_scene();
        // Found by name once: another type renames it.
        let car = car_object(&scene);
        for (name, value) in [
            (TYPE, Value::Choice(1)),
            (DRIVEN, Value::Flag(true)),
            (SPEED, Value::Integer(70)),
            (DIRECTION, Value::Choice(2)),
            (SPIN, Value::Integers([1, 2, -3])),
        ] {
            scene.set_value(car, name, value);
            assert_eq!(scene.value(car, name), Some(value), "{name}");
        }
        assert_eq!(scene.value(car, "colour"), None);
        assert_eq!(scene.value(wall_object(&scene), TYPE), None);
        // One car always has the driver.
        scene.set_value(car, DRIVEN, Value::Flag(false));
        assert_eq!(scene.value(car, DRIVEN), Some(Value::Flag(true)));
    }

    #[test]
    fn launch_keys_stop_at_the_limits_and_the_directions_go_round() {
        let mut scene = new_scene();
        let mut editor = Editor::default();
        launch_key(&mut editor, &mut scene, KeyCode::Minus);
        assert_eq!(launch(&editor, &scene), Launch::default());
        for _ in 0..30 {
            launch_key(&mut editor, &mut scene, KeyCode::Equal);
        }
        assert_eq!(launch(&editor, &scene).speed_kmh, MAX_SPEED_KMH);
        let mut direction = Launch::default().direction;
        for _ in 0..5 {
            launch_key(&mut editor, &mut scene, KeyCode::KeyT);
            direction = direction.next();
            assert_eq!(launch(&editor, &scene).direction, direction);
        }
    }

    /// The panels write a value only when it was changed: numbers with more decimals than
    /// are shown, in every section a car or an obstacle has, stay as they are.
    #[test]
    fn showing_the_panels_of_the_car_scene_changes_nothing() {
        let context = egui::Context::default();
        editor_ui::install_theme(&context);
        let mut panels = editor_ui::EditorUi::open(None);
        let mut scene = new_scene();
        let mut editor = editing();
        let mut sun = Sun::default();
        let car = "Crossover";
        add(&mut editor, &mut scene, car, Vec3::ZERO, Vec3::X);
        let added = editor.selected().expect("selected");
        let launch = Value::Integers([-181, 7, 33]);
        editor.set_value(&mut scene, added, SPIN, launch);
        let turned = Pose {
            position: Vec3::new(10.123_456, 25.0, -0.000_123),
            rotation: Quat::from_euler(glam::EulerRot::YZX, 1.234_567, 0.3, 2.9),
        };
        for id in [added, wall_object(&scene)] {
            scene.place(id, turned);
        }
        let mut files = LevelFiles::new(None, None, &scene, sun);
        let (cars, _) = scene.module::<CarModule>().expect("there");
        let lines = cars.report().lines.to_vec();
        let ids: Vec<ObjectId> = EditScene::objects(&scene).map(|object| object.id).collect();
        for id in ids.into_iter().map(Some).chain([None]) {
            editor.select(id);
            let (hash, layout) = (scene.state_hash(), scene.layout().clone());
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
                        scene: &mut scene,
                        sun: &mut sun,
                        files: &mut files,
                        data: editor_ui::DataReport {
                            title: "Car data",
                            lines: &lines,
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
            assert_eq!(scene.state_hash(), hash, "{id:?}");
            assert_eq!(scene.layout(), &layout, "{id:?}");
            assert!(!files.unsaved(&scene, sun));
        }
    }
}
