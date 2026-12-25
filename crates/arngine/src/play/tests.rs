//! The sample project `examples/goal`, played without a window.

use std::path::{Path, PathBuf};

use engine::calls::Shown;
use engine::{Game, Headless, PlayerId};
use script::ScriptGame;

use super::goal::{Goal, KEYS};
use super::{game, program};
use crate::project::Project;

/// The time of the game and a little more.
const LONGEST: usize = 62 * 60;

type Held = [bool; 4];

fn sample() -> Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Project::open(&root.join("examples/goal")).expect("the sample")
}

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn play<G: Game>(rules: G) -> Headless<G> {
    let program = program(&sample()).assets(assets());
    program.headless(rules).expect("it loads")
}

/// A step with these keys held; the hash after it.
fn step<G: Game>(game: &mut Headless<G>, held: Held) -> u64 {
    for (key, down) in KEYS.into_iter().zip(held) {
        assert!(game.hold(PlayerId::FIRST, key, down), "{key}");
    }
    game.steps(1);
    game.state_hash()
}

fn shown(game: &Headless<ScriptGame>) -> Vec<&str> {
    let items = game.game().panels().iter().flat_map(|(_, items)| items);
    items
        .filter_map(|item| match item {
            Shown::Text(text) | Shown::Title(text) | Shown::Button { text, .. } => {
                Some(text.as_str())
            }
            Shown::Bar(_) => None,
        })
        .collect()
}

/// A good player of the game in Rust plays the script as well: both are the same in every
/// step, and won. Then the same keys again: the same run.
#[test]
fn the_sample_is_won_and_is_the_same_game_as_the_one_in_rust() {
    let mut rust = play(Goal::default());
    let mut script = play(game(&sample()));
    assert_eq!(script.game().stopped(), None);
    assert_eq!(shown(&script)[0], "Crates left: 3");
    let mut run: Vec<(Held, u64)> = Vec::new();
    while rust.game().over.is_none() && run.len() < LONGEST {
        let held = rust.game().wanted;
        let hash = step(&mut rust, held);
        assert_eq!(step(&mut script, held), hash, "step {}", run.len());
        run.push((held, hash));
    }
    assert_eq!(rust.game().over, Some(true), "{} left", rust.game().left);
    assert_eq!(script.game().stopped(), None);
    let time = format!("Time: {:.1} s", rust.game().seconds);
    let best = format!("Best time: {:.1} s", rust.game().seconds);
    for text in ["Crates left: 0", &time, "You won!", &best, "Again"] {
        assert!(
            shown(&script).contains(&text),
            "{text}: {:?}",
            shown(&script)
        );
    }
    println!("won after {time}");

    let mut again = play(game(&sample()));
    for (index, (held, hash)) in run.iter().enumerate() {
        assert_eq!(step(&mut again, *held), *hash, "step {index}");
    }
    assert_eq!(shown(&again), shown(&script));

    // The button of the panel is this action. A restart is a first run, but for the record.
    assert!(script.hold(PlayerId::FIRST, "restart", true));
    script.steps(1);
    script.hold(PlayerId::FIRST, "restart", false);
    assert_eq!(shown(&script)[0], "Crates left: 3");
    for (index, (held, hash)) in run.iter().enumerate() {
        assert_eq!(
            step(&mut script, *held),
            *hash,
            "step {index} of the restart"
        );
    }
    assert!(!shown(&script).contains(&"That is your best time so far"));
}

#[test]
fn the_sample_is_lost_when_the_time_is_up() {
    let mut script = play(game(&sample()));
    for _ in 0..LONGEST {
        step(&mut script, [false; 4]);
    }
    assert_eq!(script.game().stopped(), None);
    assert!(shown(&script).contains(&"The time is up"));
    assert!(shown(&script).contains(&"Crates left: 3"));
}

/// The sample says that a number can be changed; the others are used too.
#[test]
fn the_numbers_of_the_sample_can_be_changed() {
    let path = sample().scripts().join("main.luau");
    let text = std::fs::read_to_string(path).expect("the script");
    for (number, other) in [
        ("local TIME = 60 ", "local TIME = 1 "),
        ("local SPEED = 8 ", "local SPEED = 14 "),
        ("local TURN = 130 ", "local TURN = 60 "),
        ("local KICK = 0 ", "local KICK = 2000 "),
    ] {
        assert_eq!(text.matches(number).count(), 1, "{number}");
        let changed = text.replace(number, other);
        let mut before = play(ScriptGame::with_text("main.luau", &text).level("goal"));
        let mut after = play(ScriptGame::with_text("main.luau", &changed).level("goal"));
        let mut differs = false;
        for index in 0..90 {
            let held = [true, false, index > 45, false];
            differs |= step(&mut before, held) != step(&mut after, held);
        }
        assert_eq!(after.game().stopped(), None, "{other}");
        assert!(differs || shown(&before) != shown(&after), "{other}");
    }
}

#[test]
fn a_key_that_does_not_exist_is_an_error_before_the_window() {
    let mut project = sample();
    project.actions = vec![("jump".to_string(), vec!["Spcae".to_string()])];
    let error = program(&project).headless(game(&project)).err();
    let error = error.expect("no such key").to_string();
    assert!(error.contains("jump") && error.contains("Spcae"), "{error}");
}
