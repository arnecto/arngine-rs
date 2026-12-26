//! A game seen through somebody's eyes: the mouse turns the view and its button pushes what is
//! aimed at.

use super::objects::folder;
use super::*;
use crate::game::actions::Held;
use crate::input::MouseButton;
use crate::{Camera, Headless, ScreenEffect};

const EYE: Vec3 = Vec3::new(-4.0, 0.5, 0.0);

/// Stands before the movable crate of the level `objects` and shoots at what it aims at.
#[derive(Default)]
struct Shooter {
    yaw: f32,
    pitch: f32,
    shots: u32,
    hits: u32,
    /// How strong all screen effects are, and how far the camera leans.
    look: f32,
}

impl Game for Shooter {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("objects")
    }

    fn start(&mut self, cx: &mut Tick) {
        *self = Self {
            look: self.look,
            ..Self::default()
        };
        assert!(!cx.mouse_captured());
        cx.capture_mouse(true);
        cx.show_crosshair(true);
        cx.set_camera(Camera::first_person(EYE, 0.0, 0.0).fov(75.0))
            .expect("a camera");
    }

    fn tick(&mut self, cx: &mut Tick) {
        let turn = cx.look(PlayerId::FIRST);
        self.yaw -= turn.x;
        self.pitch = (self.pitch + turn.y).clamp(-80.0, 80.0);
        let ahead = cx.direction(self.yaw, self.pitch);
        let camera = Camera::first_person(EYE, self.yaw, self.pitch).fov(75.0);
        cx.set_camera(camera.roll(self.look * 20.0))
            .expect("a camera");
        for effect in ScreenEffect::ALL {
            cx.set_screen_effect(effect, self.look).expect("a strength");
        }
        if cx.pressed(PlayerId::FIRST, "shoot") {
            self.shots += 1;
            let hit = cx.ray(EYE, ahead, 100.0, None);
            if let Some((object, point)) = hit.and_then(|hit| Some((hit.object?, hit.point))) {
                self.hits += u32::from(cx.apply_impulse_at(object, ahead * 900.0, point));
            }
        }
        if cx.pressed(PlayerId::FIRST, "again") {
            cx.restart_level();
        }
    }
}

fn shooter() -> Headless<Shooter> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let program = Program::new("Shooter")
        .assets(assets)
        .levels(folder())
        .action("shoot", &["MouseLeft", "Space"])
        .action("again", &["R"]);
    program.headless(Shooter::default()).expect("it loads")
}

/// The game in its window: the mouse is told to the program only while that has it, as
/// `window` does.
struct Desk {
    app: GameApp<Shooter>,
    input: Input,
}

impl Desk {
    fn new() -> Self {
        Self {
            app: GameApp::new(shooter().run),
            input: Input::default(),
        }
    }

    fn mouse(&mut self, x: f64, y: f64) {
        if self.app.captures_mouse() {
            self.app.mouse_moved(x, y);
        }
    }

    fn button(&mut self, pressed: bool) {
        self.input.set_button(MouseButton::Left, pressed);
        self.app.button(MouseButton::Left, pressed);
    }

    fn tap(&mut self, key: KeyCode) {
        for pressed in [true, false] {
            let press = KeyPress {
                key,
                pressed,
                repeat: false,
            };
            self.app.key(press, &mut self.input);
        }
    }

    /// A frame with so many steps, each with the input that it had.
    fn frame(&mut self, steps: u32, record: &mut Vec<(Players, u64)>) {
        for _ in 0..steps {
            self.app.step(&self.input);
            let run = &self.app.run;
            record.push((run.state.players, run.app.state_hash()));
        }
        self.app.update(&self.input, steps as f32 / 60.0);
    }

    fn game(&self) -> &Shooter {
        &self.app.run.game
    }
}

/// Frames of uneven length, movements between them in uneven numbers with fractions, and
/// clicks that fall between two steps: what the steps were given is all that a second run
/// needs to be the same.
#[test]
fn the_recorded_input_of_a_window_with_a_mouse_gives_the_same_run_again() {
    let mut desk = Desk::new();
    let mut record = Vec::new();
    let mut total = (0.0, 0.0);
    for frame in 0..240_u32 {
        for part in 0..frame % 4 {
            let turn = f64::from(frame % 37) - 18.0;
            let (x, y) = (turn * 0.3, f64::from(part) * 0.7 - 0.6);
            desk.mouse(x, y);
            total = (total.0 + x, total.1 + y);
        }
        if frame % 20 == 5 {
            desk.button(true);
            desk.button(false);
        }
        desk.frame([1, 0, 2, 1, 1][frame as usize % 5], &mut record);
    }
    let game = desk.game();
    assert_eq!(game.shots, 12);
    // The crate flies off after some.
    assert!(game.hits > 1, "{} hits", game.hits);
    assert!(record.first().expect("steps").1 != record.last().expect("steps").1);
    // No count was lost or came twice.
    let sum = |axis: usize| {
        let all = record.iter().map(|(players, _)| players[0].look[axis]);
        all.map(f64::from).sum::<f64>()
    };
    assert!((sum(0) - total.0).abs() <= 1.0 && (sum(1) - total.1).abs() <= 1.0);

    let mut again = shooter();
    for (index, (players, hash)) in record.iter().enumerate() {
        again.run.step(*players);
        assert_eq!(again.state_hash(), *hash, "step {index}");
    }
    let (first, second) = (desk.app.run.state.camera, again.run.state.camera);
    assert!(first.is_some() && first == second);

    // Another movement is another run.
    let mut other = shooter();
    for (players, _) in &record {
        let mut players = *players;
        players[0].look[1] = 0;
        other.run.step(players);
    }
    assert_ne!(other.state_hash(), again.state_hash());
}

/// What a test tells a game without a window is what a mouse would.
#[test]
fn a_game_without_a_window_is_turned_in_degrees() {
    let mut game = shooter();
    assert!(game.look(PlayerId::FIRST, 10.0, -5.0));
    game.steps(3);
    assert_eq!((game.game().yaw, game.game().pitch), (-10.0, -5.0));
    // Another player's mouse is not the first one's.
    assert!(game.look(PlayerId::from_index(1), 10.0, 0.0));
    assert!(!game.look(PlayerId::from_index(4), 10.0, 0.0));
    game.steps(1);
    assert_eq!(game.game().yaw, -10.0);

    let mut desk = Desk::new();
    desk.mouse(200.0, 100.0);
    desk.frame(1, &mut Vec::new());
    assert_eq!((desk.game().yaw, desk.game().pitch), (-10.0, -5.0));
}

#[test]
fn the_mouse_is_the_games_only_while_it_is_played() {
    let mut desk = Desk::new();
    let mut record = Vec::new();
    assert!(desk.app.captures_mouse());
    desk.frame(1, &mut record);

    // Esc gives it back at once, and what it does meanwhile is not the game's.
    desk.app.mouse_moved(7.0, 0.0);
    assert!(desk.app.escape(false));
    assert!(!desk.app.captures_mouse());
    desk.frame(2, &mut record);
    assert!(desk.app.escape(false));
    assert!(desk.app.captures_mouse());
    desk.frame(1, &mut record);
    assert_eq!(desk.game().yaw, 0.0);
    assert!(record.iter().all(|(players, _)| players[0].look == [0; 2]));

    // Another window takes it: the game waits.
    desk.app.mouse_lost();
    assert!(desk.app.run.state.paused && !desk.app.captures_mouse());
    assert!(desk.app.escape(false));

    // A restart gives it back, and the game takes it again in the same step.
    desk.tap(KeyCode::KeyR);
    desk.frame(1, &mut record);
    assert!(desk.app.captures_mouse());

    #[cfg(feature = "editor")]
    {
        desk.tap(KeyCode::F1);
        assert!(!desk.app.captures_mouse());
        desk.button(true);
        desk.button(false);
        desk.app.mouse_lost();
        desk.app.update(&desk.input, 0.0);
        desk.tap(KeyCode::F1);
        assert!(desk.app.captures_mouse());
        desk.frame(1, &mut record);
        assert_eq!(desk.game().shots, 0);
    }

    desk.app.run.state.quit = true;
    assert!(!desk.app.captures_mouse());
}

#[test]
fn a_click_shorter_than_a_step_is_a_press_and_a_held_button_is_down() {
    let mut desk = Desk::new();
    let mut record = Vec::new();
    desk.button(true);
    desk.button(false);
    desk.frame(2, &mut record);
    desk.button(true);
    desk.frame(2, &mut record);
    let seen = record.iter().map(|(p, _)| (p[0].down, p[0].pressed));
    let seen: Vec<_> = seen.collect();
    assert_eq!(seen, [(1, 1), (0, 0), (1, 1), (1, 0)]);
    assert_eq!(desk.game().shots, 2);
}

/// Follows, looks, or starts again, as the actions say.
struct Views;

impl Game for Views {
    fn tick(&mut self, cx: &mut Tick) {
        let camera = Camera::at(Vec3::Y, Vec3::X);
        if cx.pressed(PlayerId::FIRST, "look") {
            cx.set_camera(camera).expect("good");
            // A wrong one changes nothing.
            assert!(cx.set_camera(camera.fov(500.0)).is_err());
        }
        if cx.pressed(PlayerId::FIRST, "follow") {
            cx.follow(cx.object("runner 1").expect("it is there"));
        }
        if cx.pressed(PlayerId::FIRST, "again") {
            cx.restart_level();
        }
    }
}

#[test]
fn a_camera_stays_until_something_is_followed_or_the_level_starts_again() {
    let program = program()
        .action("look", &[])
        .action("follow", &[])
        .action("again", &[]);
    let mut game = program.headless(Views).expect("it loads");
    let hash = game.state_hash();
    let mut press = |action| {
        game.hold(PlayerId::FIRST, action, true);
        game.steps(1);
        game.hold(PlayerId::FIRST, action, false);
        game.steps(1);
        (game.run.state.camera.is_some(), game.run.state.followed)
    };
    let (seen, followed) = press("look");
    assert!(seen && followed.is_none());
    let (seen, followed) = press("follow");
    assert!(!seen && followed.is_some());
    // What was followed is still what the picture is about.
    assert_eq!(press("look"), (true, followed));
    assert_eq!(press("again"), (false, None));
    assert_eq!(game.state_hash(), hash, "a camera only looks");
}

/// The input of a step stays small and made of whole numbers.
#[test]
fn the_input_of_a_player_is_one_small_plain_value() {
    assert_eq!(size_of::<Held>(), 12);
}

/// The picture is another and the run the same: the hash of every step, and what is hit. A new
/// start of the level has no effects until the game sets them again.
#[test]
fn screen_effects_and_a_leaning_camera_change_no_run() {
    let run = |look: f32| {
        let mut game = shooter();
        game.run.game.look = look;
        let mut hashes = Vec::new();
        for step in 0..120 {
            game.look(PlayerId::FIRST, if step < 60 { 0.3 } else { -0.3 }, 0.1);
            game.hold(PlayerId::FIRST, "shoot", step % 20 == 0);
            game.steps(1);
            hashes.push(game.state_hash());
        }
        assert_eq!(game.screen_effect(ScreenEffect::Grain), look);
        assert_eq!(game.camera().expect("it was put").roll, look * 20.0);
        (hashes, game.game().shots, game.game().hits, game)
    };
    let (plain, shots, hits, _) = run(0.0);
    let (looked, same_shots, same_hits, mut game) = run(1.0);
    assert!(shots > 0 && hits > 0, "{shots} {hits}");
    assert_eq!((same_shots, same_hits), (shots, hits));
    assert_eq!(looked, plain);

    game.run.game.look = 0.0;
    game.run.restart();
    assert!(game.run.state.look.is_plain());
}
