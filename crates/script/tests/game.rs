//! The machine in a game of the engine: a script does what the same game in Rust does.

#[path = "../../engine/examples/shared/gate_game.rs"]
#[allow(dead_code, reason = "only its rules are used here")]
mod gate_game;
#[path = "../examples/shared/trial.rs"]
mod trial;
#[path = "../examples/shared/trial_game.rs"]
mod trial_game;

use engine::{Game, Headless};
use gate_game::Gate;
use trial::program;
use trial_game::Trial;

const STEPS: u32 = 200;

fn hashes<G: Game>(game: &mut Headless<G>) -> Vec<u64> {
    (0..STEPS)
        .map(|_| {
            game.steps(1);
            game.state_hash()
        })
        .collect()
}

fn run(file: &str) -> (Vec<u64>, Option<String>) {
    let path = format!("{}/examples/scripts/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(path).expect("a sample");
    let trial = Trial::new(file, &text, |_| {}).expect("a machine");
    let mut game = program().headless(trial).expect("it loads");
    let hashes = hashes(&mut game);
    (
        hashes,
        game.game().error.as_ref().map(|error| error.to_string()),
    )
}

#[test]
fn a_script_moves_the_wall_as_the_game_in_rust_does() {
    let (first, error) = run("good.luau");
    assert_eq!(error, None);
    assert!(first.windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!(run("good.luau").0, first);
    let mut rust = program().headless(Gate::on("gate")).expect("it loads");
    assert_eq!(hashes(&mut rust), first);
}

/// The samples that the owner tries: each ends with its line, and the engine runs on.
#[test]
fn the_samples_with_mistakes_name_their_line() {
    for (file, wanted) in [
        ("typo.luau", "typo.luau:9: attempt to index nil with 'pose'"),
        ("not_luau.luau", "not_luau.luau:6: Expected 'then'"),
        ("endless.luau", "endless.luau:7: stopped after 1 s"),
        ("grows.luau", "grows.luau:10: not enough memory"),
    ] {
        let (hashes, error) = run(file);
        let error = error.unwrap_or_default();
        assert!(error.starts_with(wanted), "{error}");
        assert_eq!(hashes.len(), STEPS as usize);
    }
}
