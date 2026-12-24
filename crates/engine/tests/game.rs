//! A game without a module, written with nothing but the game API: it loads a level of the
//! engine's scene, moves a wall through a zone and does the same every time.

#[path = "../examples/shared/gate_game.rs"]
mod gate_game;

use engine::{Headless, PlayerId};
use gate_game::Gate;

/// Longer than the wall takes through the gate of either level.
const STEPS: u32 = 200;

fn game(level: &'static str) -> Headless<Gate> {
    let program = gate_game::program();
    program.headless(Gate::on(level)).expect("it loads")
}

/// The hashes of a try, step by step.
fn a_try(game: &mut Headless<Gate>) -> Vec<u64> {
    (0..STEPS)
        .map(|_| {
            game.steps(1);
            game.state_hash()
        })
        .collect()
}

fn press(game: &mut Headless<Gate>, action: &str) {
    assert!(game.hold(PlayerId::FIRST, action, true));
    game.steps(1);
    game.hold(PlayerId::FIRST, action, false);
}

#[test]
fn a_moved_wall_is_entered_and_left_and_the_run_is_the_same_twice() {
    let mut first = game("gate");
    let hashes = a_try(&mut first);
    assert_eq!((first.game().entered, first.game().left), (1, 1));
    // The wall moves in every step, so no two states are the same.
    assert!(hashes.windows(2).all(|pair| pair[0] != pair[1]));
    let mut second = game("gate");
    assert_eq!(a_try(&mut second), hashes);
    assert_eq!(second.game(), first.game());
}

#[test]
fn the_effects_of_the_game_change_no_run() {
    let run = |effects| {
        let program = gate_game::program().effects(effects);
        let mut game = program.headless(Gate::on("gate")).expect("it loads");
        press(&mut game, "confetti");
        (a_try(&mut game), game.game().clone())
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_restart_runs_like_a_fresh_load() {
    let fresh = a_try(&mut game("gate"));
    let mut again = game("gate");
    a_try(&mut again);
    press(&mut again, "again");
    assert_eq!(again.game().starts, 2);
    assert_eq!((again.game().entered, again.game().left), (0, 0));
    assert_eq!(a_try(&mut again), fresh);
    assert_eq!((again.game().entered, again.game().left), (1, 1));
}

#[test]
fn a_change_of_level_runs_like_a_fresh_load_of_that_level() {
    let fresh = a_try(&mut game("gate-near"));
    assert_ne!(fresh, a_try(&mut game("gate")));
    let mut changed = game("gate");
    a_try(&mut changed);
    press(&mut changed, "next");
    assert_eq!(changed.game().starts, 2);
    assert_eq!(a_try(&mut changed), fresh);
    assert_eq!((changed.game().entered, changed.game().left), (1, 1));
}
