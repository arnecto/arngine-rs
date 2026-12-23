//! Games on a small stage of the engine's own: a runner that a game moves along x, past the
//! obstacles and zones of a level.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Quat, Vec3};
use winit::window::Window;

use super::actions::Players;
use super::ui::Ui;
use super::window::GameApp;
use super::*;
use crate::app::{App, KeyPress};
use crate::assets::Folders;
use crate::base::Pose;
use crate::gpu::{Gpu, RenderOptions};
use crate::hash::Fnv1a64;
use crate::hot_reload::WatchList;
use crate::input::{Input, KeyCode};
use crate::level;
use crate::object::Catalog;
use crate::obstacle::{self, ObstacleKind, Obstacles};
use crate::ui_layer::UiLayer;
use crate::world::{ObjectId, PropLook, PropSpec, World};

mod screens;

static CATALOG: Catalog = Catalog {
    groups: &[obstacle::GROUP],
    kinds: &[ObstacleKind::Wall.object_kind(0)],
    additions: &[],
    older: None,
    objects: "obstacle",
    keys: "",
};

const GROUND: PropSpec = PropSpec {
    half_extents: Vec3::new(100.0, 0.5, 100.0),
    friction: 0.6,
    restitution: 0.1,
    look: PropLook::plain([0.3; 3]),
};

struct Track;

impl Module for Track {
    fn open(self: Box<Self>, _folders: &Folders) -> Result<Box<dyn Stage>, String> {
        let mut world = World::new(GROUND, Vec3::NEG_Y * 0.5);
        Ok(Box::new(TrackStage {
            runner: world.ids.issue(),
            world,
            obstacles: Obstacles::default(),
            x: 0.0,
            speed: 0.0,
            jumped: false,
            restarts: 0,
            editing: false,
        }))
    }
}

struct TrackStage {
    world: World,
    obstacles: Obstacles,
    runner: ObjectId,
    x: f32,
    /// Metres in a step, for the next one.
    speed: f32,
    jumped: bool,
    restarts: u64,
    editing: bool,
}

impl App for TrackStage {
    fn watch_list(&self) -> WatchList {
        WatchList {
            shaders: &[],
            files: Vec::new(),
        }
    }

    fn create_renderer(
        &mut self,
        _window: Arc<Window>,
        _options: RenderOptions,
        _assets_dir: Option<PathBuf>,
        _measure: bool,
    ) -> Result<(), String> {
        Err("there is none".to_string())
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        None
    }

    fn ready(&self) -> bool {
        false
    }

    fn step(&mut self, _input: &Input) {}

    fn render(&mut self, _ui: Option<&mut UiLayer>) {}

    fn resize(&mut self, _width: u32, _height: u32) {}

    /// E edits, R puts the runner back.
    fn key(&mut self, press: KeyPress, _input: &mut Input) -> Option<String> {
        match press.key {
            KeyCode::KeyE if press.pressed => self.editing = !self.editing,
            KeyCode::KeyR if press.pressed => {
                self.x = 0.0;
                self.restarts += 1;
            }
            _ => {}
        }
        None
    }
}

impl Stage for TrackStage {
    fn load(&mut self, path: &Path) -> Result<(), String> {
        let level = level::load_file(path, &CATALOG).map_err(|error| error.to_string())?;
        let obstacles = level.objects.iter().map(|object| {
            let kind = ObstacleKind::of(object.kind).unwrap_or(ObstacleKind::Wall);
            (kind, object.number, object.pose)
        });
        // The old world goes; its ids are not used again.
        let mut world = World::new(GROUND, Vec3::NEG_Y * 0.5);
        world.ids.follow(self.world.ids);
        self.world = world;
        self.obstacles = Obstacles::with_ids(obstacles, &mut self.world.ids);
        self.obstacles.build(&mut self.world);
        self.world.load_passive(&level.zones, level.unknown);
        (self.x, self.speed, self.jumped) = (0.0, 0.0, false);
        self.restarts += 1;
        Ok(())
    }

    fn restart(&mut self) {
        self.x = 0.0;
        self.speed = 0.0;
        self.jumped = false;
        self.restarts += 1;
    }

    fn world(&self) -> &World {
        &self.world
    }

    fn object(&self, name: &str) -> Option<ObjectId> {
        if name == "runner" {
            return Some(self.runner);
        }
        self.obstacles.find(name)
    }

    fn pose(&self, id: ObjectId) -> Option<Pose> {
        if id == self.runner {
            return Some(Pose {
                position: Vec3::X * self.x,
                rotation: Quat::IDENTITY,
            });
        }
        self.obstacles.pose(id)
    }

    fn movers(&self, each: &mut dyn FnMut(ObjectId, Vec3)) {
        each(self.runner, Vec3::X * self.x);
    }

    fn advance(&mut self) {
        self.x += std::mem::take(&mut self.speed);
        self.jumped = self.x > 4.5 && !self.jumped;
    }

    fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        if self.jumped {
            each(ModuleEvent {
                name: "track.jumped",
                object: self.runner,
                other: None,
                part: "left foot",
                position: Vec3::X * self.x,
                amount: 0.5,
            });
        }
    }

    fn restarts(&self) -> u64 {
        self.restarts
    }

    fn editing(&self) -> bool {
        self.editing
    }

    fn follow(&mut self, _id: Option<ObjectId>) {}

    fn view(&self) -> Option<(Vec3, Vec3)> {
        None
    }

    fn gpu(&self) -> Option<&Gpu> {
        None
    }

    fn state_hash(&self) -> u64 {
        let mut hash = Fnv1a64::new();
        hash.write(&self.x.to_bits().to_le_bytes());
        hash.finish()
    }
}

/// What a module gives a game: its own commands.
trait RunnerCommands {
    fn run(&mut self, metres: f32);
}

impl<C: ContextMut> RunnerCommands for C {
    fn run(&mut self, metres: f32) {
        if let Some(track) = stage_mut::<TrackStage>(self) {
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
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        self.level.map_or(Ok(()), |level| cx.level(level))
    }

    fn start(&mut self, cx: &mut Tick) {
        self.starts += 1;
        self.timer = Some(cx.start_timer(0.1));
        cx.follow(cx.object("runner").expect("it is there"));
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        let step = (cx.time() * 60.0).round();
        let runner = cx.object("runner").expect("it is there");
        let goal = cx.zone("goal");
        self.lines.push(match event {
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

#[test]
fn a_program_has_one_module_at_most() {
    let two = program().module(Track).headless(Notes::default());
    let error = two.err().expect("an error").to_string();
    assert!(error.contains("one module"), "{error}");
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
        let runner = self.app.run.stage.object("runner").expect("it is there");
        let pose = self.app.run.stage.pose(runner);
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
            .ui(&mut Ui::new(&*run.stage, &run.state, root, &mut clicked));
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
    assert_eq!(desk.app.run.stage.state_hash(), game.state_hash());
    assert_eq!(game.players, {
        let mut players = Players::default();
        players[0].down = 1;
        players
    });
}
