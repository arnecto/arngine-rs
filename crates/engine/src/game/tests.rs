//! Games on the engine's scene with a small module: a runner that a game moves along x,
//! past the obstacles and zones of a level.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::{Quat, Vec3};

use super::actions::Players;
use super::ui::Ui;
use super::window::GameApp;
use super::*;
use crate::app::{App, KeyPress};
use crate::assets::Folders;
use crate::base::Pose;
use crate::hash::Fnv1a64;
use crate::hot_reload::FolderWatcher;
use crate::input::{Input, KeyCode};
use crate::level::{Level, LevelObject};
use crate::object::{Catalog, Group, ObjectKind, Stands, Turns, Values};
use crate::scene::{SceneModule, SceneObject, module_mut};
use crate::world::{ObjectId, System, World};

mod animation;
mod calls;
mod characters;
mod effects;
#[cfg(feature = "editor")]
mod host;
mod mouse;
mod objects;
mod screens;

static CATALOG: Catalog = Catalog {
    groups: &[Group {
        title: "RUNNERS",
        many: "runners",
        icon: &[],
        least: 0,
        most: 1,
        needed: "",
    }],
    kinds: &[ObjectKind {
        name: RUNNER,
        group: 0,
        turns: Turns::Yaw,
        stands: Stands::AtPoint,
        sections: &[],
        called: |_| "runner",
        bounds: |_| [Vec3::splat(-0.5), Vec3::splat(0.5)],
    }],
    additions: &[],
    older: None,
    objects: "runner",
    keys: "",
};

const RUNNER: &str = "test.runner";

struct Track;

impl Module for Track {
    fn open(self: Box<Self>, _folders: &Folders) -> Result<Box<dyn SceneModule>, String> {
        Ok(Box::new(TrackModule::default()))
    }
}

/// A module with one kind, which the game moves along x. It has no body: only zones notice
/// it.
#[derive(Default)]
struct TrackModule {
    runner: Option<ObjectId>,
    x: f32,
    /// Metres in a step, for the next one.
    speed: f32,
    jumped: bool,
}

impl System for TrackModule {
    fn before_step(&mut self, _world: &mut World) {}

    fn after_step(&mut self, _world: &mut World) {
        self.x += std::mem::take(&mut self.speed);
        self.jumped = self.x > 4.5 && !self.jumped;
    }

    fn hash(&self, _world: &World, hasher: &mut Fnv1a64) {
        hasher.write(&self.x.to_bits().to_le_bytes());
    }
}

impl SceneModule for TrackModule {
    fn catalog(&self) -> &'static Catalog {
        &CATALOG
    }

    fn start(&self) -> Option<Level> {
        let runner = LevelObject {
            kind: &CATALOG.kinds[0],
            number: 1,
            pose: Pose {
                position: Vec3::Y * 0.5,
                rotation: Quat::IDENTITY,
            },
            values: Values::default(),
        };
        Some(Level {
            objects: vec![runner],
            ..Level::default()
        })
    }

    fn build(&mut self, _world: &mut World, objects: &[SceneObject]) {
        *self = Self {
            runner: objects.first().map(|object| object.id),
            ..Self::default()
        };
    }

    fn change(&mut self, _world: &mut World, objects: &[SceneObject]) {
        self.runner = objects.first().map(|object| object.id);
    }

    fn put(&mut self, _world: &mut World, _id: ObjectId, pose: Pose) {
        self.x = pose.position.x;
    }

    fn pose(&self, _world: &World, id: ObjectId) -> Option<Pose> {
        (self.runner == Some(id)).then(|| Pose {
            position: Vec3::X * self.x,
            rotation: Quat::IDENTITY,
        })
    }

    fn movers(&self, _world: &World, each: &mut dyn FnMut(ObjectId, Vec3)) {
        if let Some(runner) = self.runner {
            each(runner, Vec3::X * self.x);
        }
    }

    fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        if let Some(runner) = self.runner.filter(|_| self.jumped) {
            each(ModuleEvent {
                name: "track.jumped",
                object: runner,
                other: None,
                part: "left foot",
                position: Vec3::X * self.x,
                amount: 0.5,
            });
        }
    }
}

/// What a module gives a game: its own commands.
trait RunnerCommands {
    fn run(&mut self, metres: f32);
}

impl<C: ContextMut> RunnerCommands for C {
    fn run(&mut self, metres: f32) {
        if let Some((track, _)) = module_mut::<TrackModule>(self) {
            track.speed = metres;
        }
    }
}

/// Runs while "go" is held and notes everything it is told.
#[derive(Default)]
struct Notes {
    level: Option<&'static str>,
    timer: Option<TimerId>,
    lines: Vec<String>,
    starts: u32,
    jumps: u32,
    /// What `files_changed` was told, each time.
    changed: Vec<Vec<PathBuf>>,
}

impl Notes {
    fn on_track() -> Self {
        Self {
            level: Some("track"),
            ..Self::default()
        }
    }
}

impl Game for Notes {
    fn files_changed(&mut self, _cx: &mut Tick, files: &[PathBuf]) {
        self.changed.push(files.to_vec());
        crate::log::error("notes", format_args!("heard of {files:?}"));
    }

    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        self.level.map_or(Ok(()), |level| cx.level(level))
    }

    fn start(&mut self, cx: &mut Tick) {
        self.starts += 1;
        self.timer = Some(cx.start_timer(0.1));
        cx.follow(cx.object("runner 1").expect("it is there"));
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        let step = (cx.time() * 60.0).round();
        let runner = cx.object("runner 1").expect("it is there");
        let goal = cx.zone("goal");
        self.lines.push(match event {
            Event::Impact { .. } => format!("{step} impact"),
            Event::ContactBegan { .. } | Event::ContactEnded { .. } => {
                format!("{step} contact")
            }
            Event::ZoneEntered { zone, object } => {
                assert_eq!((Some(zone), object), (goal, runner));
                assert!(cx.is_inside(zone, object));
                format!("{step} in")
            }
            Event::ZoneLeft { zone, object } => {
                assert!(!cx.is_inside(zone, object));
                format!("{step} out")
            }
            Event::TimerDone(timer) => {
                assert_eq!(Some(timer), self.timer);
                assert_eq!(cx.time_left(timer), 0.0);
                format!("{step} time")
            }
            Event::AnimationDone { .. } => format!("{step} animation"),
            Event::Module(event) => format!("{step} {} {}", event.name, event.part),
        });
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.down(PlayerId::FIRST, "go") {
            cx.run(0.5);
        }
        self.jumps += u32::from(cx.pressed(PlayerId::FIRST, "jump"));
    }

    fn ui(&self, cx: &mut Ui) {
        cx.panel(Place::TopLeft, |panel| {
            panel.title("Notes");
            panel.text(&format!("{} lines", self.lines.len()));
            panel.bar(f32::NAN);
            panel.bar(0.5);
        });
        let left = self.timer.map_or(0.0, |timer| cx.time_left(timer));
        cx.panel(Place::TopLeft, |panel| panel.text(&format!("{left:.1} s")));
        cx.panel(Place::Bottom, |panel| {
            panel.button("jump", "Jump");
            panel.button("fly", "Fly");
        });
    }
}

fn program() -> Program {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    Program::new("Track")
        .module(Track)
        .assets(folder.join("no assets"))
        .levels(folder.join("tests/levels"))
        .action("go", &["W", "Up"])
        .action("jump", &["Space"])
}

#[test]
fn a_game_hears_of_zones_timers_and_the_module_in_order_and_the_same_twice() {
    let played = || {
        let mut game = program().headless(Notes::on_track()).expect("it loads");
        game.steps(2);
        assert!(game.hold(PlayerId::FIRST, "go", true));
        game.steps(12);
        (game.game().lines.clone(), game.state_hash())
    };
    let (lines, hash) = played();
    // The runner is at 2 after 2 + 4 steps, when the time is over too, past 4 after 2 + 9,
    // and past 4.5 after 2 + 10. The game hears of it in the step that follows.
    assert_eq!(
        lines,
        ["6 in", "6 time", "11 out", "12 track.jumped left foot"]
    );
    assert_eq!(played(), (lines, hash));
}

#[test]
fn an_action_is_pressed_in_one_step_and_held_until_let_go() {
    let mut game = program().headless(Notes::default()).expect("it loads");
    let before = game.state_hash();
    assert!(game.hold(PlayerId::FIRST, "jump", true));
    game.steps(3);
    assert!(game.hold(PlayerId::FIRST, "jump", true));
    game.steps(1);
    assert_eq!(game.game().jumps, 1);
    game.hold(PlayerId::FIRST, "jump", false);
    game.hold(PlayerId::FIRST, "jump", true);
    // Another player's actions are not the first one's.
    assert!(game.hold(PlayerId::from_index(3), "go", true));
    game.steps(1);
    assert_eq!((game.game().jumps, game.state_hash()), (2, before));
    assert!(!game.hold(PlayerId::FIRST, "fly", true));
    assert!(!game.hold(PlayerId::from_index(4), "go", true));
}

#[test]
fn what_cannot_be_loaded_is_an_error_with_the_name() {
    let of = |level| {
        let notes = Notes {
            level: Some(level),
            ..Notes::default()
        };
        program().headless(notes).err().map(|e| e.to_string())
    };
    assert_eq!(of("track"), None);
    for level in ["missing", "broken", "../levels/track", ""] {
        let error = of(level).expect("an error");
        assert!(
            error.starts_with(&format!("level \"{level}\": ")),
            "{error}"
        );
    }
    let wrong = program().action("go", &["Q"]).action("x", &["Pedal"]);
    let error = wrong.headless(Notes::default()).err().expect("an error");
    assert!(error.to_string().contains("two actions \"go\""), "{error}");
}

/// A second module, with nothing of its own.
struct Still;

static STILL: Catalog = Catalog {
    groups: &[],
    kinds: &[],
    additions: &[],
    older: None,
    objects: "",
    keys: "",
};

impl Module for Still {
    fn open(self: Box<Self>, _folders: &Folders) -> Result<Box<dyn SceneModule>, String> {
        Ok(Box::new(Still))
    }
}

impl System for Still {
    fn before_step(&mut self, _world: &mut World) {}

    fn after_step(&mut self, _world: &mut World) {}

    fn hash(&self, _world: &World, _hasher: &mut Fnv1a64) {}
}

impl SceneModule for Still {
    fn catalog(&self) -> &'static Catalog {
        &STILL
    }

    fn build(&mut self, _world: &mut World, _objects: &[SceneObject]) {}

    fn change(&mut self, _world: &mut World, _objects: &[SceneObject]) {}

    fn put(&mut self, _world: &mut World, _id: ObjectId, _pose: Pose) {}

    fn pose(&self, _world: &World, _id: ObjectId) -> Option<Pose> {
        None
    }

    fn movers(&self, _world: &World, _each: &mut dyn FnMut(ObjectId, Vec3)) {}
}

#[test]
fn a_program_takes_several_modules_but_no_module_twice() {
    let two = program().module(Still).headless(Notes::on_track());
    let mut two = two.expect("they join");
    two.steps(1);
    assert!(two.game().starts == 1);
    let twice = program().module(Track).headless(Notes::default());
    let error = twice.err().expect("an error").to_string();
    assert!(
        error.contains("two modules have a kind \"test.runner\""),
        "{error}"
    );
}

/// The game as the window runs it, with the keys of a frame.
struct Desk {
    app: GameApp<Notes>,
    input: Input,
}

impl Desk {
    fn new() -> Self {
        let game = program().headless(Notes::on_track()).expect("it loads");
        Self {
            app: GameApp::new(game.run),
            input: Input::default(),
        }
    }

    fn send(&mut self, key: KeyCode, pressed: bool) {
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

    fn tap(&mut self, key: KeyCode) {
        self.send(key, true);
        self.send(key, false);
    }

    fn step(&mut self) {
        self.app.step(&self.input);
        self.app.update(&self.input, 1.0 / 60.0);
    }

    fn game(&self) -> &Notes {
        &self.app.run.game
    }

    fn x(&self) -> f32 {
        let runner = self.app.run.app.object("runner 1").expect("it is there");
        let pose = self.app.run.app.pose(runner);
        pose.expect("it is somewhere").position.x
    }
}

#[test]
fn keys_hold_actions_and_a_short_tap_is_not_lost() {
    let mut desk = Desk::new();
    desk.send(KeyCode::ArrowUp, true);
    desk.step();
    desk.step();
    desk.send(KeyCode::ArrowUp, false);
    desk.step();
    assert_eq!(desk.x(), 1.0);
    // Down and up again between two steps.
    desk.tap(KeyCode::KeyW);
    desk.tap(KeyCode::Space);
    desk.step();
    desk.step();
    assert_eq!((desk.x(), desk.game().jumps), (1.5, 1));
}

#[cfg(feature = "editor")]
#[test]
fn f1_edits_without_steps_and_the_game_starts_anew_when_the_level_was_put_back() {
    let mut desk = Desk::new();
    desk.send(KeyCode::KeyW, true);
    desk.step();
    // The keys of the editor are the game's while it is played.
    desk.tap(KeyCode::KeyE);
    desk.tap(KeyCode::KeyR);
    desk.step();
    assert_eq!((desk.x(), desk.game().starts), (1.0, 1));
    desk.tap(KeyCode::F1);
    desk.step();
    assert_eq!(desk.x(), 1.0);
    desk.tap(KeyCode::F1);
    desk.step();
    assert_eq!((desk.x(), desk.game().starts), (1.5, 1));
    desk.tap(KeyCode::F1);
    desk.tap(KeyCode::KeyR);
    desk.tap(KeyCode::F1);
    let first = desk.game().timer;
    desk.step();
    assert_eq!((desk.x(), desk.game().starts), (0.5, 2));
    // Time and timers are new.
    let timer = desk.game().timer.expect("started");
    let state = &desk.app.run.state;
    assert_ne!(Some(timer), first);
    assert_eq!(
        (state.steps, state.timers.left(0, timer)),
        (1, 6.0 * crate::time::DT)
    );
}

/// Also in the pause and while the editor is open.
#[test]
fn a_game_hears_of_the_files_that_it_watches() {
    let name = format!("arngine-game-files-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).expect("a folder");
    let mut desk = Desk::new();
    desk.app.watcher = Some(FolderWatcher::start(&folder).expect("it starts"));
    let hears = |desk: &mut Desk, wanted: &str| {
        let end = Instant::now() + Duration::from_secs(60);
        let heard = |game: &Notes| {
            game.changed
                .iter()
                .flatten()
                .any(|f| f == Path::new(wanted))
        };
        while !heard(desk.game()) {
            assert!(Instant::now() < end, "{wanted}: {:?}", desk.game().changed);
            std::thread::sleep(Duration::from_millis(10));
            desk.step();
        }
    };
    std::fs::write(folder.join("a.txt"), "a").expect("written");
    hears(&mut desk, "a.txt");
    assert!(desk.app.escape(false));
    std::fs::write(folder.join("b.txt"), "b").expect("written");
    hears(&mut desk, "b.txt");
    assert!(desk.app.run.state.paused);
    #[cfg(feature = "editor")]
    {
        desk.tap(KeyCode::F1);
        std::fs::write(folder.join("c.txt"), "c").expect("written");
        hears(&mut desk, "c.txt");
        assert!(desk.app.run.app.editing());
        // What the game says about it is shown in the editor.
        let (message, _) = desk.app.run.app.file_panel();
        let message = message.expect("a message");
        assert!(
            message.error && message.text.starts_with("heard of"),
            "{message:?}"
        );
        desk.tap(KeyCode::F1);
    }
    std::fs::remove_dir_all(&folder).expect("removed");
}

/// Draws the UI of the game with `events`; returns the texts and where they are, and the
/// actions that were clicked.
fn draw(
    context: &egui::Context,
    app: &GameApp<Notes>,
    events: Vec<egui::Event>,
) -> (Vec<(String, egui::Rect)>, u32) {
    let run = &app.run;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };
    let mut clicked = 0;
    let mut output = context.run_ui(input, |root| {
        run.game
            .ui(&mut Ui::new(&run.app, &run.state, root, &mut clicked));
    });
    output.textures_delta.clear();
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect_texts(&shape.shape, &mut texts);
    }
    (texts, clicked)
}

fn collect_texts(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_texts(s, texts)),
        egui::Shape::Text(text) => {
            texts.push((text.galley.text().to_string(), text.visual_bounding_rect()));
        }
        _ => {}
    }
}

#[test]
fn the_ui_shows_panels_and_a_button_is_an_action_of_the_next_step() {
    let mut desk = Desk::new();
    let context = egui::Context::default();
    // The first frame only measures.
    draw(&context, &desk.app, Vec::new());
    let (texts, _) = draw(&context, &desk.app, Vec::new());
    let place = |wanted: &str| {
        let found = texts.iter().find(|(text, _)| text == wanted);
        found.unwrap_or_else(|| panic!("{wanted} in {texts:?}")).1
    };
    assert!(place("Notes").max.x < 200.0 && place("Notes").min.y < 40.0);
    assert!(place("0 lines").min.y >= place("Notes").max.y);
    assert!(place("0.1 s").min.y > place("0 lines").max.y, "{texts:?}");
    let jump = place("Jump").center();
    assert!((jump.x - 400.0).abs() < 60.0 && jump.y > 500.0, "{jump:?}");
    let button = |at, pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let click = |at| {
        let events = [
            vec![egui::Event::PointerMoved(at)],
            vec![button(at, true)],
            vec![button(at, false)],
        ];
        events.map(|events| draw(&context, &desk.app, events).1)
    };
    let clicks = click(jump);
    assert_eq!(clicks, [0, 0, desk.app.run.state.actions.bit("jump")]);
    // An action that there is not.
    assert_eq!(click(place("Fly").center()), [0; 3]);
    // Nothing has moved under the pointer.
    assert_eq!(draw(&context, &desk.app, Vec::new()).0, texts);
    desk.app.begin(clicks[2]);
    desk.step();
    desk.step();
    assert_eq!(desk.game().jumps, 1);
}

/// A run in a window and one without are the same for the same input.
#[test]
fn a_run_of_the_window_is_that_of_the_same_input_without_one() {
    let mut desk = Desk::new();
    let mut game = program().headless(Notes::on_track()).expect("it loads");
    desk.send(KeyCode::KeyW, true);
    game.hold(PlayerId::FIRST, "go", true);
    for _ in 0..20 {
        desk.step();
    }
    game.steps(20);
    assert_eq!(desk.game().lines, game.game().lines);
    assert_eq!(desk.app.run.app.state_hash(), game.state_hash());
    assert_eq!(game.players, {
        let mut players = Players::default();
        players[0].down = 1;
        players
    });
}
