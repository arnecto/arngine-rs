//! The rules of the game, without a window.

use std::path::Path;

use engine::{Headless, PlayerId};
use wreck_minute::{LEVEL, Phase, SECONDS, WreckMinute};

/// The steps of a whole try and a few more.
const TRY: u32 = (SECONDS as u32 + 2) * 60;
/// The crates of the shipped level.
const CRATES: usize = 14;

fn headless(game: WreckMinute) -> Headless<WreckMinute> {
    wreck_minute::program().headless(game).expect("it loads")
}

fn finished(game: &Headless<WreckMinute>) -> bool {
    matches!(game.game().phase(), Phase::Won { .. } | Phase::Lost)
}

/// Runs until the try is over.
fn finish(game: &mut Headless<WreckMinute>) {
    for _ in 0..TRY {
        game.steps(1);
        if finished(game) {
            return;
        }
    }
    panic!("the try does not end: {:?}", game.game().phase());
}

#[test]
fn the_crates_of_the_level_are_counted_and_time_waits_for_the_driver() {
    let mut game = headless(WreckMinute::on(LEVEL));
    game.steps(TRY);
    assert_eq!(game.game().count(), (0, CRATES));
    assert_eq!(game.game().phase(), Phase::Waiting);
}

#[test]
fn driving_straight_knocks_crates_down_and_time_runs_out() {
    let mut game = headless(WreckMinute::on(LEVEL));
    game.steps(10);
    assert!(game.hold(PlayerId::FIRST, "gas", true));
    game.steps(150);
    let (down, total) = game.game().count();
    assert!(down >= 1, "{down}");
    assert_eq!(total, CRATES);
    assert!(matches!(game.game().phase(), Phase::Playing(_)));
    game.hold(PlayerId::FIRST, "gas", false);
    finish(&mut game);
    assert_eq!(game.game().phase(), Phase::Lost);
    let count = game.game().count();
    // Only the stack ahead: the others stand by themselves for the whole try.
    assert_eq!(count.0, 3, "{count:?}");
    // Nothing is counted after the end.
    game.steps(120);
    assert_eq!(game.game().count(), count);
}

#[test]
fn a_good_drive_wins_the_same_way_twice() {
    let run = || {
        let mut game = headless(WreckMinute::on(LEVEL).demo());
        finish(&mut game);
        (game.game().phase(), game.game().count(), game.state_hash())
    };
    let first = run();
    let (phase, count, _) = first;
    let Phase::Won { time } = phase else {
        panic!("{phase:?} with {count:?}");
    };
    println!("won in {time:.1} s");
    assert!(time > 5.0 && time <= SECONDS, "{time}");
    assert_eq!(count, (CRATES, CRATES));
    assert_eq!(run(), first);
}

#[test]
fn a_restart_stands_everything_up_again() {
    let mut game = headless(WreckMinute::on(LEVEL));
    game.hold(PlayerId::FIRST, "gas", true);
    game.steps(150);
    assert!(game.game().count().0 > 0);
    let restart = |game: &mut Headless<WreckMinute>| {
        game.hold(PlayerId::FIRST, "gas", false);
        assert!(game.hold(PlayerId::FIRST, "restart", true));
        game.steps(1);
        game.hold(PlayerId::FIRST, "restart", false);
        game.steps(5);
        assert_eq!(game.game().count(), (0, CRATES));
        assert_eq!(game.game().phase(), Phase::Waiting);
    };
    // During play, and after the end.
    restart(&mut game);
    game.hold(PlayerId::FIRST, "gas", true);
    finish(&mut game);
    restart(&mut game);
    assert_eq!(game.game().starts, 3);
}

/// What the editor changes: the count follows the movable models of the file.
#[test]
fn only_the_movable_models_of_the_level_are_crates() {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("levels/wreck-minute.json");
    let text = std::fs::read_to_string(shipped).expect("the level is there");
    let folder = std::env::temp_dir().join(format!("wreck-minute-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let changed = text.replacen("\"movable\"", "\"still\"", 2);
    std::fs::write(folder.join("fewer.json"), changed).expect("written");
    let mut game = wreck_minute::program()
        .levels(&folder)
        .headless(WreckMinute::on("fewer"))
        .expect("it loads");
    game.steps(5);
    assert_eq!(game.game().count(), (0, CRATES - 2));
    std::fs::remove_dir_all(&folder).expect("removed");
}
