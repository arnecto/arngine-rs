//! Pause, restart, change of level, quitting and saved progress.

use std::fs;
use std::path::PathBuf;

use super::*;
use crate::game::ui::Choice;
use crate::game::window::show;

/// Runs while "go" is held; the other actions command the engine.
#[derive(Default)]
struct Screens {
    starts: u32,
    ticks: u32,
    paused_ticks: u32,
    timer: Option<TimerId>,
    entered: u32,
    own_menu: bool,
}

impl Game for Screens {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        assert_eq!(cx.saved("starts"), None);
        cx.level("track")
    }

    fn start(&mut self, cx: &mut Tick) {
        assert!(!cx.paused());
        self.starts += 1;
        self.timer = Some(cx.start_timer(1.0));
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        self.entered += u32::from(matches!(event, Event::ZoneEntered { .. }));
    }

    fn tick(&mut self, cx: &mut Tick) {
        self.ticks += 1;
        if cx.down(PlayerId::FIRST, "go") {
            cx.run(0.5);
        }
        self.command(cx);
    }

    fn paused_tick(&mut self, cx: &mut Tick) {
        self.paused_ticks += 1;
        if cx.pressed(PlayerId::FIRST, "resume") {
            cx.pause(false);
        }
        self.command(cx);
    }

    fn pause_menu(&self, cx: &mut Ui) -> bool {
        if self.own_menu {
            cx.panel(Place::Centre, |panel| panel.button("resume", "Back"));
        }
        self.own_menu
    }
}

impl Screens {
    fn command(&mut self, cx: &mut Tick) {
        let pressed = |action| cx.pressed(PlayerId::FIRST, action);
        if pressed("pause") {
            cx.pause(true);
        } else if pressed("restart") {
            cx.restart_level();
        } else if pressed("next") {
            assert!(cx.change_level("missing").is_err());
            assert!(cx.change_level("../levels/far").is_err());
            cx.change_level("far").expect("it is there");
        } else if pressed("bad") {
            cx.change_level("broken").expect("the file is there");
        } else if pressed("save") {
            cx.save("starts", self.starts).expect("good");
        } else if pressed("quit") {
            cx.quit();
        }
    }
}

const ACTIONS: [&str; 7] = ["pause", "resume", "restart", "next", "bad", "save", "quit"];

fn screens() -> Program {
    ACTIONS
        .iter()
        .fold(program(), |program, name| program.action(name, &[]))
}

fn run(program: Program) -> Headless<Screens> {
    program.headless(Screens::default()).expect("it loads")
}

fn press(game: &mut Headless<Screens>, action: &str) {
    assert!(game.hold(PlayerId::FIRST, action, true));
    game.steps(1);
    game.hold(PlayerId::FIRST, action, false);
}

#[test]
fn a_paused_game_has_no_ticks_and_its_time_stands() {
    let mut game = run(screens());
    assert!(game.hold(PlayerId::FIRST, "go", true));
    game.steps(3);
    press(&mut game, "pause");
    assert!(game.paused());
    let (hash, steps) = (game.state_hash(), game.run.state.steps);
    let timer = game.game().timer.expect("started");
    let left = game.run.state.timers.left(steps, timer);
    game.steps(100);
    assert_eq!(game.state_hash(), hash);
    assert_eq!((game.game().ticks, game.game().paused_ticks), (4, 100));
    assert_eq!(game.run.state.steps, steps);
    assert_eq!(game.run.state.timers.left(steps, timer), left);
    // The step that goes on moves nothing yet; the next one does.
    press(&mut game, "resume");
    assert!(!game.paused());
    assert_eq!(game.state_hash(), hash);
    game.steps(1);
    assert_ne!(game.state_hash(), hash);
}

#[test]
fn a_restart_and_a_change_of_level_run_like_a_fresh_load() {
    // What a fresh load does in 12 steps: where it is and what the game is told.
    let played = |game: &mut Headless<Screens>| {
        let entered = game.game().entered;
        game.hold(PlayerId::FIRST, "go", true);
        let hashes: Vec<u64> = (0..12)
            .map(|_| {
                game.steps(1);
                game.state_hash()
            })
            .collect();
        game.hold(PlayerId::FIRST, "go", false);
        (hashes, game.game().entered - entered, game.run.state.steps)
    };
    let fresh = played(&mut run(screens()));
    assert_eq!(fresh.1, 1);

    let mut game = run(screens());
    played(&mut game);
    press(&mut game, "restart");
    assert_eq!((game.game().starts, game.run.state.steps), (2, 0));
    assert_eq!(played(&mut game), fresh);

    // From the pause, too.
    press(&mut game, "pause");
    press(&mut game, "restart");
    assert!(!game.paused());
    assert_eq!(played(&mut game), fresh);

    // The other level has its own goal and no wall.
    let wall = game.run.stage.object("wall 2");
    assert!(wall.is_some());
    press(&mut game, "next");
    assert_eq!(game.game().starts, 4);
    assert_eq!(game.run.stage.object("wall 2"), None);
    assert_eq!(game.run.stage.world().props().len(), 1);
    let changed = played(&mut game);
    assert_eq!(changed.0, fresh.0);
    assert_eq!(changed.1, 0);

    // A level that cannot be loaded leaves everything as it was.
    let starts = game.game().starts;
    press(&mut game, "bad");
    assert_eq!(game.game().starts, starts);
    assert_eq!(game.run.state.steps, changed.2 + 1);
}

#[test]
fn a_game_saves_and_reads_its_progress() {
    let dir = std::env::temp_dir().join(format!("engine-game-save-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let file: PathBuf = dir.join("save.json");
    let mut game = run(screens().saves(&dir));
    press(&mut game, "save");
    assert!(!file.exists(), "not in every step");
    press(&mut game, "pause");
    assert!(file.is_file());
    fs::remove_file(&file).expect("removed");
    press(&mut game, "resume");
    press(&mut game, "restart");
    press(&mut game, "save");
    drop(game);
    let text = fs::read_to_string(&file).expect("written at the end");
    assert!(text.contains("\"starts\": 2.0"), "{text}");
    // A new run reads it (`load` asserts that there is none without a folder).
    let read = screens().saves(&dir).headless(Notes::default());
    let read = read.expect("it loads").run.state.save.get("starts");
    assert_eq!(read, Some(SaveValue::Number(2.0)));
    // A broken one does not stop the game.
    fs::write(&file, "{").expect("written");
    let game = screens().saves(&dir).headless(Notes::default());
    assert_eq!(game.expect("it loads").run.state.save.get("starts"), None);
    fs::remove_dir_all(dir).expect("removed");
}

#[test]
fn a_game_can_end_the_program() {
    let mut game = run(screens());
    assert!(!game.quit_requested());
    press(&mut game, "quit");
    assert!(game.quit_requested());
}

#[test]
fn esc_pauses_and_lets_go_on_and_the_menu_does_what_it_says() {
    let mut app = GameApp::new(run(screens()).run);
    let step = |app: &mut GameApp<Screens>| app.step(&Input::default());
    assert!(app.escape(false));
    assert!(app.run.state.paused);
    // A held key does not switch again.
    assert!(app.escape(true));
    assert!(app.run.state.paused);
    step(&mut app);
    assert_eq!((app.run.game.ticks, app.run.game.paused_ticks), (0, 1));
    assert!(app.escape(false));
    assert!(!app.run.state.paused);

    app.escape(false);
    app.choose(Choice::Resume);
    assert!(!app.run.state.paused);
    app.escape(false);
    app.choose(Choice::Restart);
    step(&mut app);
    assert_eq!((app.run.game.starts, app.run.state.paused), (2, false));
    assert!(!app.wants_exit());
    app.choose(Choice::Quit);
    assert!(app.wants_exit());
}

/// The texts of a frame and what the engine's menu was told.
fn frame(
    context: &egui::Context,
    app: &GameApp<Screens>,
    events: Vec<egui::Event>,
) -> (Vec<(String, egui::Rect)>, Option<Choice>, u32) {
    let run = &app.run;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };
    let (mut clicked, mut choice) = (0, None);
    let mut output = context.run_ui(input, |root| {
        choice = show(&run.game, &*run.stage, &run.state, root, &mut clicked);
    });
    output.textures_delta.clear();
    let mut texts = Vec::new();
    for shape in &output.shapes {
        collect_texts(&shape.shape, &mut texts);
    }
    (texts, choice, clicked)
}

/// Clicks the text `wanted`; what came of it.
fn click(app: &GameApp<Screens>, wanted: &str) -> (Option<Choice>, u32) {
    let context = egui::Context::default();
    frame(&context, app, Vec::new());
    let (texts, ..) = frame(&context, app, Vec::new());
    let found = texts.iter().find(|(text, _)| text == wanted);
    let at = found.unwrap_or_else(|| panic!("{wanted} in {texts:?}")).1;
    let at = at.center();
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut told = (None, 0);
    for event in [egui::Event::PointerMoved(at), button(true), button(false)] {
        let (_, choice, clicked) = frame(&context, app, vec![event]);
        told = (told.0.or(choice), told.1 | clicked);
    }
    told
}

#[test]
fn a_paused_game_shows_its_menu_or_that_of_the_engine() {
    let mut app = GameApp::new(run(screens()).run);
    let context = egui::Context::default();
    frame(&context, &app, Vec::new());
    assert!(frame(&context, &app, Vec::new()).0.is_empty());
    app.escape(false);
    for (text, choice) in [
        ("Resume", Choice::Resume),
        ("Restart", Choice::Restart),
        ("Quit", Choice::Quit),
    ] {
        assert_eq!(click(&app, text), (Some(choice), 0));
    }
    // Its own menu, with an action of the game, and no other.
    app.run.game.own_menu = true;
    let resume = app.run.state.actions.bit("resume");
    assert_eq!(click(&app, "Back"), (None, resume));
    let context = egui::Context::default();
    frame(&context, &app, Vec::new());
    let (texts, ..) = frame(&context, &app, Vec::new());
    assert!(texts.iter().all(|(text, _)| text != "Paused"), "{texts:?}");
}
