//! A game played in the editor, on the level that is there, and a game whose level the editor
//! has changed.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use glam::Vec3;

use super::objects::folder;
use crate::app::{App, KeyPress};
use crate::assets::Folders;
use crate::editor::{self, Spawn};
use crate::effects::BuiltinEffect;
use crate::game::host::{EditorGame, Guest, hosted};
use crate::game::window::GameApp;
use crate::input::{Input, KeyCode};
use crate::level::{self, Level};
use crate::object::Value;
use crate::scene::SceneApp;
use crate::world::ObjectId;
use crate::{Effect, Error, Event, Game, ModelSpawn, PlayerId, Pose, Program, Setup, Tick};

const CRATE: &str = "models/crate.glb";

/// Does `act` in every step, the first after a start being 0, and notes what it is told.
struct Player {
    act: fn(&mut Tick, u32),
    /// The level that it begins with, unless it is played in the editor.
    level: Option<&'static str>,
    step: u32,
    starts: u32,
    events: Vec<Event>,
}

impl Player {
    fn new(act: fn(&mut Tick, u32)) -> Self {
        Self {
            act,
            level: None,
            step: 0,
            starts: 0,
            events: Vec::new(),
        }
    }
}

impl Game for Player {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        self.level.map_or(Ok(()), |level| cx.level(level))
    }

    fn start(&mut self, _cx: &mut Tick) {
        self.step = 0;
        self.starts += 1;
        self.events.clear();
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        self.events.push(event);
    }

    fn tick(&mut self, cx: &mut Tick) {
        (self.act)(cx, self.step);
        self.step += 1;
    }
}

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn program() -> Program {
    let program = Program::new("played").assets(assets()).levels(folder());
    program.action("go", &["W"])
}

type Plays = Box<dyn FnMut() -> Result<Option<(Program, Player)>, Error>>;

/// Gives the editor what `plays` makes.
struct Source {
    plays: Plays,
    saved: Rc<RefCell<Option<Result<String, Error>>>>,
}

impl EditorGame for Source {
    type Game = Player;

    fn play(&mut self) -> Result<Option<(Program, Player)>, Error> {
        (self.plays)()
    }

    fn saved(&mut self) -> Option<Result<String, Error>> {
        self.saved.borrow_mut().take()
    }
}

/// The editor on the level `objects`, with its keys.
struct Window {
    app: GameApp<Guest<Player>>,
    input: Input,
}

impl Window {
    fn new(plays: impl FnMut() -> Result<Option<(Program, Player)>, Error> + 'static) -> Self {
        let mut app = SceneApp::new(&Folders {
            assets: Some(assets()),
            scenes: Some(folder()),
            ..Folders::default()
        });
        app.open_level(&level::path_in(&folder(), "objects"));
        app.start_editing();
        let source = Source {
            plays: Box::new(plays),
            saved: Rc::default(),
        };
        Self {
            app: hosted(app, source, false),
            input: Input::default(),
        }
    }

    fn acting(act: fn(&mut Tick, u32)) -> Self {
        Self::new(move || Ok(Some((program(), Player::new(act)))))
    }

    fn tap(&mut self, key: KeyCode) {
        for pressed in [true, false] {
            let press = KeyPress {
                key,
                pressed,
                repeat: false,
            };
            if self.app.holds_key(press, &self.input) {
                self.input.set(key, pressed);
            }
            self.app.key(press, &mut self.input);
        }
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.app.step(&self.input);
            self.app.update(&self.input, 1.0 / 60.0);
        }
    }

    /// F1, and the frame that does it.
    fn switch(&mut self) {
        self.tap(KeyCode::F1);
        self.app.update(&self.input, 1.0 / 60.0);
    }

    fn scene(&self) -> &SceneApp {
        &self.app.run.app
    }

    fn game(&self) -> &Player {
        self.app.run.game.0.as_ref().expect("a game is played")
    }

    fn captured(&self) -> Level {
        editor::capture(self.scene().scene(), self.scene().sun())
    }

    fn message(&self) -> Option<(String, bool)> {
        let message = self.scene().file_panel().0?;
        Some((message.text, message.error))
    }
}

fn at(x: f32) -> Spawn {
    Spawn {
        at: Vec3::new(x, 0.0, 0.0),
        facing: Vec3::X,
    }
}

fn select(window: &mut Window, name: &str) -> ObjectId {
    let id = window.scene().object(name).expect(name);
    window.app.run.app.editing_parts().0.select(Some(id));
    id
}

/// The bytes that the editor would save.
fn file(window: &Window, name: &str) -> Vec<u8> {
    let path = folder().join(format!("{name}-{}.tmp", std::process::id()));
    let catalog = window.scene().scene().catalog();
    level::save_file(&path, &window.captured(), catalog).expect("saved");
    let bytes = std::fs::read(&path).expect("it is there");
    std::fs::remove_file(&path).expect("removed");
    bytes
}

/// Does all that a game can do to a level.
fn vandal(cx: &mut Tick, step: u32) {
    match step {
        0 if cx.saved("came").is_none() => {
            cx.save("came", true).expect("saved");
            assert!(cx.object("wall 2").is_some(), "the unsaved wall");
            let wall = cx.object("wall 1").expect("a wall");
            assert!(cx.remove(wall));
            let still = cx.object("model 2").expect("a still crate");
            let pose = Pose {
                position: Vec3::new(9.0, 3.0, 9.0),
                ..cx.pose(still).expect("it is somewhere")
            };
            assert!(cx.place(still, pose));
            let spawn = ModelSpawn {
                movable: true,
                ..ModelSpawn::at(pose)
            };
            cx.spawn(CRATE, spawn).expect("spawned");
            let crate_ = cx.object("model 1").expect("a movable crate");
            assert!(cx.apply_impulse(crate_, Vec3::new(500.0, 900.0, 0.0)));
            cx.set_effects(false);
            cx.set_effect(BuiltinEffect::Dust, false);
            cx.add_effect("mine", Effect::DUST).expect("named");
        }
        // Another level takes the place of the one in the editor.
        10 if cx.object("wall 2").is_some() => cx.change_level("objects").expect("it is there"),
        12 => cx.restart_level(),
        _ => {}
    }
}

#[test]
fn stop_brings_the_level_back_as_it_was_with_its_history_and_what_was_not_saved() {
    let mut window = Window::acting(vandal);
    let files = |window: &Window| window.scene().file_panel().1;
    let (editor, scene) = window.app.run.app.editing_parts();
    editor.add(scene, 0, at(-15.0));
    editor.add_zone(scene, at(12.0));
    let crate_ = select(&mut window, "model 1");
    let (editor, scene) = window.app.run.app.editing_parts();
    editor.set_position(scene, Vec3::new(1.5, 0.5, -2.25));
    editor.commit();
    editor.choose(scene, crate_, "scale", Value::Integer(150));
    // One step to do again.
    window.input.set(KeyCode::ControlLeft, true);
    window.tap(KeyCode::KeyZ);
    window.input.set(KeyCode::ControlLeft, false);
    select(&mut window, "wall 2");
    let state = |window: &mut Window| {
        let unsaved = window.scene().unsaved();
        let (editor, _) = window.app.run.app.editing_parts();
        let steps = (editor.can_undo(), editor.can_redo());
        (editor.active(), editor.selection().to_vec(), steps, unsaved)
    };
    let before = (window.captured(), state(&mut window), files(&window));
    let bytes = file(&window, "before");
    let layout = window.scene().scene().layout().clone();
    assert_eq!(before.1.2, (true, true));
    assert!(before.1.3, "there are unsaved changes");

    for frames in [1, 5, 11, 40] {
        window.switch();
        assert!(window.app.playing() && !window.scene().editing());
        window.frames(frames);
        assert!(window.game().starts >= 1);
        assert!(!window.scene().effects().emits_by_itself());
        window.switch();
        assert!(!window.app.playing());
        let after = (window.captured(), state(&mut window), files(&window));
        assert_eq!(after, before, "after {frames} frames");
        assert_eq!(file(&window, "after"), bytes);
        // The ids too, on which the history rests.
        assert_eq!(window.scene().scene().layout(), &layout);
        let effects = window.scene().effects();
        assert!(effects.emits_by_itself() && effects.find("mine").is_none());
        // Everything stands where the layout has it.
        for object in ["model 1", "model 2", "wall 1", "wall 2"] {
            let id = window.scene().object(object).expect(object);
            let mut all = layout.models().iter().chain(layout.objects());
            let there = all.find(|placed| placed.id == id).expect("in the layout");
            let wanted = there.object.pose;
            assert_eq!(window.scene().pose(id), Some(wanted), "{object}");
        }
        window.frames(3);
        assert_eq!(window.captured(), before.0, "nothing runs in the editor");
    }

    // The history goes on as if nothing had been played.
    window.input.set(KeyCode::ControlLeft, true);
    window.tap(KeyCode::KeyY);
    let scale = |window: &Window| window.scene().scene().value(crate_, "scale");
    assert_eq!(scale(&window), Some(Value::Integer(150)));
    for _ in 0..4 {
        window.tap(KeyCode::KeyZ);
    }
    assert!(!window.scene().unsaved());
    assert!(!window.app.run.app.editing_parts().0.can_undo());
    let path = level::path_in(&folder(), "objects");
    let saved = level::load_file(&path, window.scene().scene().catalog()).expect("it loads");
    assert_eq!(window.captured(), saved);
}

/// The game looks through eyes of its own and takes the mouse; the editor gets both back.
#[test]
fn stop_gives_back_the_mouse_and_the_camera() {
    let mut window = Window::acting(|cx, step| {
        if step == 0 {
            cx.capture_mouse(true);
            let camera = crate::Camera::at(Vec3::Y, Vec3::X);
            cx.set_camera(camera).expect("a camera");
        }
        if step == 5 {
            cx.quit();
        }
    });
    let shown = |window: &Window| {
        let state = &window.app.run.state;
        (window.app.captures_mouse(), state.camera.is_some())
    };
    assert_eq!(shown(&window), (false, false));
    for stops_itself in [false, true] {
        window.switch();
        window.frames(1);
        assert_eq!(shown(&window), (true, true));
        // Paused, the button Stop can be clicked.
        assert!(window.app.escape(false));
        assert!(!window.app.captures_mouse());
        assert!(window.app.escape(false));
        assert!(window.app.captures_mouse());
        if stops_itself {
            window.frames(10);
        } else {
            window.switch();
        }
        assert!(window.scene().editing());
        assert_eq!(shown(&window), (false, false));
        // Leaving the window while editing pauses nothing.
        window.app.mouse_lost();
        assert!(!window.app.run.state.paused);
    }
}

fn push(cx: &mut Tick, step: u32) {
    let crate_ = cx.object("model 1").expect("a movable crate");
    if step % 7 == 0 && cx.down(PlayerId::FIRST, "go") {
        cx.apply_impulse(crate_, Vec3::new(120.0, 60.0, 10.0));
    }
}

#[test]
fn a_play_is_the_run_of_the_game_alone_each_time() {
    let mut window = Window::acting(push);
    let mut alone = program()
        .headless(Player {
            level: Some("objects"),
            ..Player::new(push)
        })
        .expect("it loads");
    assert!(alone.hold(PlayerId::FIRST, "go", true));
    let run: Vec<u64> = (0..90)
        .map(|_| {
            alone.steps(1);
            alone.state_hash()
        })
        .collect();
    assert_ne!(run[0], run[89]);
    for _ in 0..2 {
        window.switch();
        window.input.set(KeyCode::KeyW, true);
        for hash in &run {
            window.frames(1);
            assert_eq!(window.scene().state_hash(), *hash);
        }
        window.input.set(KeyCode::KeyW, false);
        window.switch();
    }
    // What is moved in between is where the next one begins.
    let crate_ = select(&mut window, "model 1");
    let (editor, scene) = window.app.run.app.editing_parts();
    editor.set_position(scene, Vec3::new(-6.0, 0.5, 3.0));
    window.switch();
    window.frames(1);
    let position = window.scene().pose(crate_).expect("it is there").position;
    assert!(position.distance(Vec3::new(-6.0, 0.5, 3.0)) < 0.05);
}

#[test]
fn play_by_every_way_and_the_end_of_the_game_only_comes_back() {
    let quits = |cx: &mut Tick, step| {
        if step == 2 {
            cx.quit();
        }
    };
    let mut window = Window::acting(quits);
    let status = |window: &Window| window.app.status().expect("a title");
    assert!(status(&window).starts_with("EDIT (Enter or F1 play)"));
    for key in [KeyCode::KeyE, KeyCode::Enter, KeyCode::F1] {
        window.tap(key);
        window.frames(1);
        assert!(window.app.playing(), "{key:?}");
        assert!(status(&window).starts_with("PLAY"));
        // Keys of the editor are the game's.
        for key in [KeyCode::KeyE, KeyCode::Backspace, KeyCode::KeyR] {
            window.tap(key);
        }
        window.frames(1);
        assert!(window.app.playing());
        window.frames(4);
        assert!(!window.app.playing() && window.scene().editing());
        assert!(!window.app.wants_exit());
    }
    // Esc pauses the game; the menu's Quit is Stop.
    let mut window = Window::acting(|_, _| {});
    window.switch();
    window.frames(2);
    assert!(window.app.escape(false));
    window.frames(2);
    assert_eq!(window.game().step, 2);
    window.app.choose(crate::game::ui::Choice::Quit);
    window.frames(1);
    assert!(window.scene().editing() && !window.app.wants_exit());
}

#[test]
fn a_level_without_a_game_runs_as_before_and_an_error_stays_in_the_editor() {
    let mut window = Window::new(|| Ok(None));
    for (play, back) in [
        (KeyCode::KeyE, KeyCode::KeyE),
        (KeyCode::Enter, KeyCode::F1),
        (KeyCode::F1, KeyCode::KeyE),
    ] {
        window.tap(play);
        window.frames(4);
        assert!(!window.scene().editing() && !window.app.playing());
        assert!(window.scene().world().time() > 0.0);
        window.tap(back);
        assert!(window.scene().editing());
        let time = window.scene().world().time();
        window.frames(4);
        assert_eq!(window.scene().world().time(), time);
    }
    let mut window = Window::new(|| Err("the keys are wrong".into()));
    let before = window.captured();
    window.switch();
    assert!(window.scene().editing());
    let (text, error) = window.message().expect("it is said");
    assert!(error && text.contains("the keys are wrong"), "{text}");
    // Also one that comes from the program or from the game.
    let mut window = Window::new(|| {
        let program = program().action("jump", &["Spcae"]);
        Ok(Some((program, Player::new(|_, _| {}))))
    });
    window.switch();
    assert!(window.scene().editing());
    assert!(window.message().expect("it is said").0.contains("Spcae"));
    let mut window = Window::new(|| {
        let player = Player {
            level: Some("nowhere"),
            ..Player::new(|_, _| {})
        };
        Ok(Some((program(), player)))
    });
    window.switch();
    assert!(window.scene().editing() && !window.app.playing());
    assert!(window.message().expect("it is said").0.contains("nowhere"));
    assert_eq!(window.captured(), before);
}

#[test]
fn what_the_program_waits_for_waits_for_stop() {
    let mut window = Window::acting(|_, _| {});
    let asked = Rc::new(RefCell::new(0));
    let counts = asked.clone();
    window.app.run.app.on_update(move || {
        *counts.borrow_mut() += 1;
        Ok(crate::scene::AfterUpdate::Stay)
    });
    window.switch();
    let before = *asked.borrow();
    window.frames(5);
    assert_eq!(*asked.borrow(), before);
    window.switch();
    window.frames(1);
    assert!(*asked.borrow() > before);
}

/// The game alone, with the editor behind F1.
struct Alone {
    app: GameApp<Player>,
    input: Input,
}

impl Alone {
    fn new() -> Self {
        let player = Player {
            level: Some("objects"),
            ..Player::new(|_, _| {})
        };
        let game = program().headless(player).expect("it loads");
        Self {
            app: GameApp::new(game.run),
            input: Input::default(),
        }
    }

    fn f1(&mut self) {
        let press = KeyPress {
            key: KeyCode::F1,
            pressed: true,
            repeat: false,
        };
        self.app.key(press, &mut self.input);
    }

    fn step(&mut self) {
        self.app.step(&self.input);
        self.app.update(&self.input, 1.0 / 60.0);
    }
}

#[test]
fn a_game_begins_anew_after_an_edit_and_goes_on_without_one() {
    let mut alone = Alone::new();
    for _ in 0..5 {
        alone.step();
    }
    alone.f1();
    alone.step();
    alone.f1();
    alone.step();
    assert_eq!((alone.app.run.game.starts, alone.app.run.game.step), (1, 6));

    // An object.
    alone.f1();
    alone.step();
    let (editor, scene) = alone.app.run.app.editing_parts();
    let id = scene.object("model 1").expect("a movable crate");
    editor.select(Some(id));
    editor.set_position(scene, Vec3::new(3.0, 0.5, 0.0));
    alone.f1();
    alone.step();
    assert_eq!((alone.app.run.game.starts, alone.app.run.game.step), (2, 1));
    let position = alone.app.run.app.pose(id).expect("it is there").position;
    assert!((position.x - 3.0).abs() < 0.01, "{position}");

    // A zone, which is not one of the objects.
    alone.f1();
    let (editor, scene) = alone.app.run.app.editing_parts();
    let pit = scene.world().passive.zones.id_of("pit").expect("a zone");
    editor.select(Some(pit));
    editor.set_position(scene, Vec3::new(3.0, 1.0, 0.0));
    alone.f1();
    alone.step();
    alone.step();
    let game = &alone.app.run.game;
    assert_eq!((game.starts, game.step), (3, 2));
    let entered = |event: &Event| matches!(event, Event::ZoneEntered { zone, .. } if *zone == pit);
    assert!(game.events.iter().any(entered), "{:?}", game.events);
}
