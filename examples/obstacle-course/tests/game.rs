//! The game on its level, without a window.

use std::fs;
use std::path::{Path, PathBuf};

use engine::{Headless, PlayerId};
use obstacle_course::{BEST, LEVEL, LEVELS, ObstacleCourse, Phase};

/// More steps than a run of the demo takes.
const RUN: u32 = 90 * 60;

fn headless(game: ObstacleCourse) -> Headless<ObstacleCourse> {
    obstacle_course::program().headless(game).expect("it loads")
}

/// A fresh, empty folder for one test.
fn scratch(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("obstacle-course-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// The game on the shipped level with its text changed.
fn changed(
    folder: &Path,
    change: impl FnOnce(String) -> String,
    demo: bool,
) -> Headless<ObstacleCourse> {
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("levels/obstacle-course.json");
    let text = fs::read_to_string(shipped).expect("the level is there");
    fs::write(folder.join("changed.json"), change(text)).expect("written");
    let mut game = ObstacleCourse::on("changed");
    if demo {
        game = game.demo();
    }
    obstacle_course::program()
        .levels(folder)
        .headless(game)
        .expect("it loads")
}

/// Runs the demo to the finish and returns its time and whether it was a record.
fn finish(game: &mut Headless<ObstacleCourse>) -> (f32, bool) {
    let mut passed = 0;
    for step in 0..RUN {
        game.steps(1);
        let now = game.game().progress().0;
        if now != passed {
            println!("checkpoint {now} at {:.1} s", step as f32 / 60.0);
            passed = now;
        }
        if let Phase::Finished { time, record } = game.game().phase() {
            return (time, record);
        }
    }
    panic!(
        "no finish: {:?}, {:?} checkpoints, car at {}",
        game.game().phase(),
        game.game().progress(),
        game.game().car_position()
    );
}

#[test]
fn time_waits_for_the_driver_and_a_restart_begins_again() {
    let mut game = headless(ObstacleCourse::on(LEVEL));
    game.steps(120);
    assert_eq!(game.game().phase(), Phase::Waiting);
    assert_eq!(game.game().progress(), (0, 2));
    // The handbrake alone starts nothing.
    game.hold(PlayerId::FIRST, "brake", true);
    game.steps(30);
    assert_eq!(game.game().phase(), Phase::Waiting);
    game.hold(PlayerId::FIRST, "brake", false);
    assert!(game.hold(PlayerId::FIRST, "left", true));
    game.steps(1);
    assert!(matches!(game.game().phase(), Phase::Driving { .. }));
    game.hold(PlayerId::FIRST, "left", false);
    assert!(game.hold(PlayerId::FIRST, "restart", true));
    game.steps(5);
    assert_eq!(game.game().phase(), Phase::Waiting);
    assert_eq!(game.game().starts, 2);
}

#[test]
fn the_course_can_be_finished_and_runs_the_same_twice() {
    let run = || {
        let mut game = headless(ObstacleCourse::on(LEVEL).demo());
        let (time, _) = finish(&mut game);
        assert_eq!(game.game().progress(), (2, 2));
        (time, game.state_hash())
    };
    let first = run();
    println!("finished in {:.2} s", first.0);
    assert!(first.0 > 10.0 && first.0 < 90.0, "{}", first.0);
    assert_eq!(run(), first);
}

#[test]
fn the_checkpoints_must_be_passed_in_their_order() {
    let folder = scratch("order");
    let swapped = |text: String| {
        text.replace("checkpoint 1", "checkpoint x")
            .replace("checkpoint 2", "checkpoint 1")
            .replace("checkpoint x", "checkpoint 2")
    };
    let mut game = changed(&folder, swapped, true);
    let mut missed = false;
    for _ in 0..RUN {
        game.steps(1);
        missed |= game.game().missed();
    }
    assert!(missed);
    assert!(matches!(game.game().phase(), Phase::Driving { .. }));
    assert_eq!(game.game().progress(), (1, 2));
    fs::remove_dir_all(folder).expect("removed");
}

#[test]
fn the_best_time_is_saved_and_a_broken_file_does_no_harm() {
    let saves = scratch("best");
    fs::write(saves.join("save.json"), "not json").expect("written");
    let start = |saves: &Path| {
        obstacle_course::program()
            .saves(saves)
            .headless(ObstacleCourse::new().demo())
            .expect("it loads")
    };
    let mut game = start(&saves);
    assert_eq!(game.game().best(), None);
    let (time, record) = finish(&mut game);
    assert!(record);
    assert_eq!(game.game().best(), Some(time));
    drop(game);
    // Read again by the next program; the same time is no new record.
    let mut game = start(&saves);
    assert_eq!(game.game().best(), Some(time));
    assert_eq!(finish(&mut game), (time, false));
    drop(game);
    fs::remove_dir_all(saves).expect("removed");
}

#[test]
fn the_car_drives_up_the_ramp() {
    let folder = scratch("ramp");
    // The car stands before the foot of the ramp and faces it.
    let moved = |text: String| {
        text.replace(
            "\"position\": [-35.0, 0.845, 0.25], \"rotation\": [0, 0, 0, 1]",
            "\"position\": [-3.0, 0.845, 16.5], \"rotation\": [0, 1, 0, 0]",
        )
    };
    let mut game = changed(&folder, moved, false);
    game.steps(30);
    let rest = game.game().car_position().y;
    game.hold(PlayerId::FIRST, "gas", true);
    let mut highest = rest;
    let mut furthest = -3.0_f32;
    for _ in 0..4 * 60 {
        game.steps(1);
        let car = game.game().car_position();
        highest = highest.max(car.y);
        furthest = furthest.min(car.x);
    }
    println!("rest {rest:.2}, highest {highest:.2}, reached x {furthest:.1}");
    assert!(highest > rest + 0.6, "{rest} {highest}");
    assert!(furthest < -14.0, "{furthest}");
    fs::remove_dir_all(folder).expect("removed");
}

#[test]
fn the_demo_finishes_every_level() {
    for level in &LEVELS {
        println!("{}", level.title);
        let mut game = headless(ObstacleCourse::on(level.file).demo());
        let (time, record) = finish(&mut game);
        let (passed, all) = game.game().progress();
        println!("{} finished in {time:.2} s", level.title);
        assert!(record && passed == all && all >= 2, "{passed}/{all}");
        assert_eq!(game.game().times(), [time]);
    }
}

/// One press of an action.
fn press(game: &mut Headless<ObstacleCourse>, action: &str) {
    assert!(game.hold(PlayerId::FIRST, action, true), "{action}");
    game.steps(2);
    game.hold(PlayerId::FIRST, action, false);
}

#[test]
fn the_menu_opens_levels_and_the_finish_leads_to_the_next() {
    let mut game = headless(ObstacleCourse::new().demo().menu());
    game.steps(60);
    assert!(game.game().in_menu());
    assert_eq!(game.game().phase(), Phase::Waiting);
    // Down and Enter: the second level.
    press(&mut game, "reverse");
    press(&mut game, "choose");
    assert!(!game.game().in_menu());
    assert_eq!(game.game().level(), LEVELS[1].file);
    finish(&mut game);
    press(&mut game, "next");
    assert_eq!(game.game().level(), LEVELS[2].file);
    finish(&mut game);
    // The last level has no next one.
    press(&mut game, "next");
    assert_eq!(game.game().level(), LEVELS[2].file);
    assert!(matches!(game.game().phase(), Phase::Finished { .. }));
    press(&mut game, "menu");
    assert!(game.game().in_menu());
    assert_eq!(game.game().phase(), Phase::Waiting);
    press(&mut game, "level1");
    assert!(!game.game().in_menu());
    assert_eq!(game.game().level(), LEVEL);
    assert_eq!(game.game().progress(), (0, 2));
}

#[test]
fn the_old_best_time_is_the_start_of_the_first_table() {
    let saves = scratch("old");
    fs::write(
        saves.join("save.json"),
        format!(r#"{{ "version": 1, "values": {{ "{BEST}": 12.5 }} }}"#),
    )
    .expect("written");
    let start = |level| {
        obstacle_course::program()
            .saves(&saves)
            .headless(ObstacleCourse::on(level).demo())
            .expect("it loads")
    };
    assert_eq!(start(LEVELS[1].file).game().times(), [0.0_f32; 0]);
    let mut game = start(LEVEL);
    assert_eq!(game.game().times(), [12.5]);
    let (time, record) = finish(&mut game);
    assert!(!record);
    drop(game);
    assert_eq!(start(LEVEL).game().times(), [12.5, time]);
    fs::remove_dir_all(saves).expect("removed");
}

#[test]
fn a_saved_value_of_the_wrong_kind_is_no_table() {
    let saves = scratch("kinds");
    fs::write(
        saves.join("save.json"),
        r#"{ "version": 1, "values": { "best": "fast", "times.obstacle-course": true } }"#,
    )
    .expect("written");
    let game = obstacle_course::program()
        .saves(&saves)
        .headless(ObstacleCourse::new())
        .expect("it loads");
    assert_eq!(game.game().times(), [0.0_f32; 0]);
    drop(game);
    fs::remove_dir_all(saves).expect("removed");
}
