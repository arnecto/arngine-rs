//! The sample project `examples/first-person`, played without a window and in the editor.

use engine::module::input::{KeyCode, MouseButton};
use engine::{Headless, PlayerId};
use script::ScriptGame;

use super::tests::{Copy, Editing, assets, sample_of, shown};
use super::{game, program};

const ME: PlayerId = PlayerId::FIRST;

/// The sample with a mouse sensitivity of 1, so that the angles below are the ones turned,
/// whatever number the sample ships with.
fn play(copy: &Copy) -> Headless<ScriptGame> {
    let shipped = std::fs::read_to_string(sample_of("first-person").dir.join("scripts/main.luau"))
        .expect("the script");
    let line = shipped
        .lines()
        .find(|line| line.starts_with("local SENSITIVITY"))
        .expect("the sensitivity line");
    copy.script(&shipped.replace(line, "local SENSITIVITY = 1"));
    let project = copy.project();
    let program = program(&project).assets(assets());
    program.headless(game(&project)).expect("it loads")
}

/// Looks around, walks, jumps, pushes and makes a crate; the hash after each step.
fn round(game: &mut Headless<ScriptGame>) -> Vec<u64> {
    let press = |game: &mut Headless<ScriptGame>, action| {
        assert!(game.hold(ME, action, true), "{action}");
        game.steps(1);
        game.hold(ME, action, false);
        game.state_hash()
    };
    let mut hashes = Vec::new();
    for turn in 0..60 {
        game.look(ME, 0.3 - turn as f32 * 0.01, 0.05);
        game.hold(ME, "forward", turn % 3 != 0);
        game.steps(1);
        hashes.push(game.state_hash());
        if turn % 15 == 7 {
            hashes.push(press(game, "push"));
        }
        if turn == 40 {
            hashes.push(press(game, "jump"));
        }
    }
    game.hold(ME, "forward", false);
    hashes.push(press(game, "crate"));
    game.steps(60);
    hashes.push(game.state_hash());
    hashes
}

#[test]
fn what_is_aimed_at_is_pushed_and_the_same_mouse_gives_the_same_run() {
    let copy = Copy::of("first-person", "aim");
    let mut first = play(&copy);
    assert_eq!(first.game().stopped(), None);
    first.steps(1);
    // Straight ahead is the crate in the middle.
    let aimed = |game: &Headless<ScriptGame>| {
        let last = shown(game).last().map(|text| text.to_string());
        last.expect("something is shown")
    };
    assert_eq!(aimed(&first), "model 5, 13.5 m");
    let hashes = round(&mut first);
    assert_eq!(first.game().stopped(), None);
    // The other two went between the crates and met the wall, which nobody pushes.
    assert!(shown(&first).contains(&"Pushed: 2"), "{:?}", shown(&first));
    let mut second = play(&copy);
    second.steps(1);
    assert_eq!(round(&mut second), hashes);
    assert_eq!(shown(&first), shown(&second));

    // Down at one's own feet, and up at the sky; one's own body is not in the way.
    first.look(ME, 0.0, -300.0);
    first.steps(1);
    assert!(
        aimed(&first).starts_with("the ground, 1.7 m"),
        "{}",
        aimed(&first)
    );
    first.look(ME, 0.0, 300.0);
    first.steps(1);
    assert!(shown(&first).last().expect("a text").starts_with("Pushed"));

    // A restart is a first run.
    first.hold(ME, "restart", true);
    first.steps(1);
    first.hold(ME, "restart", false);
    first.steps(1);
    assert_eq!(round(&mut first), hashes);
}

#[test]
fn the_other_level_is_the_arena_in_which_one_begins_at_its_start_point() {
    let copy = Copy::of("first-person", "arena");
    for file in ["levels/arena.json", "assets/models/arena.glb"] {
        let from = sample_of("first-person").dir.join(file);
        std::fs::copy(from, copy.project().dir.join(file)).expect(file);
    }
    let mut game = play(&copy);
    let press = |game: &mut Headless<ScriptGame>, action| {
        assert!(game.hold(ME, action, true), "{action}");
        game.steps(1);
        game.hold(ME, action, false);
    };
    press(&mut game, "map");
    game.steps(30);
    assert_eq!(game.game().stopped(), None);
    let aimed = |game: &Headless<ScriptGame>| shown(game).last().map(|text| text.to_string());
    // The wall that hides the start.
    let first = aimed(&game).expect("a text");
    assert!(first.starts_with("model 1, "), "{first}");
    // It stops whoever runs against it.
    game.hold(ME, "forward", true);
    game.steps(240);
    game.hold(ME, "forward", false);
    let near = aimed(&game).expect("a text");
    assert!(near.starts_with("model 1, 0."), "{first}, then {near}");
    press(&mut game, "map");
    game.steps(2);
    assert_eq!(aimed(&game).as_deref(), Some("model 5, 13.5 m"));
    assert_eq!(game.game().stopped(), None);
}

#[test]
fn the_editor_has_its_mouse_back_after_stop_and_after_a_mistake() {
    let copy = Copy::of("first-person", "mouse");
    let mut editing = Editing::new(&copy);
    let before = editing.saved();
    assert!(!editing.app.captures_mouse());
    editing.tap(KeyCode::F1);
    assert!(editing.app.captures_mouse(), "{}", editing.title());
    editing.app.mouse_moved(100.0, 30.0);
    editing.app.button(MouseButton::Left, true);
    editing.frames(30);
    editing.tap(KeyCode::F1);
    assert!(!editing.app.captures_mouse());
    assert!(editing.saved() == before, "the sample changed its level");

    // A script that stops with an error does not keep the mouse.
    copy.script(
        "local Main = {}
        function Main:start() game.capture_mouse(true) end
        function Main:tick() if game.time() > 0.1 then missing() end end
        return Main",
    );
    editing.tap(KeyCode::F1);
    assert!(editing.app.captures_mouse());
    editing.frames(20);
    assert!(editing.title().starts_with("PLAY"), "{}", editing.title());
    assert!(!editing.app.captures_mouse());
}
