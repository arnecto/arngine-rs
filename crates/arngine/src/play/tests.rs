//! The sample project `examples/goal`, played without a window, and what the tests of the
//! other samples need, too.

use std::path::{Path, PathBuf};

use engine::calls::Shown;
use engine::module::app::{App, KeyPress};
use engine::module::assets::Folders;
use engine::module::game::EditorGame;
use engine::module::input::{Input, KeyCode};
use engine::module::scene::SceneApp;
use engine::{Game, Headless, PlayerId};
use script::ScriptGame;

use super::goal::{Goal, KEYS};
use super::{Player, editor, game, program};
use crate::project::Project;

/// The time of the game and a little more.
const LONGEST: usize = 62 * 60;

type Held = [bool; 4];

fn sample() -> Project {
    sample_of("goal")
}

pub(super) fn sample_of(name: &str) -> Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Project::open(&root.join("examples").join(name)).expect("the sample")
}

pub(super) fn assets() -> PathBuf {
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

pub(super) fn shown(game: &Headless<ScriptGame>) -> Vec<&str> {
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

/// A copy of the sample that is gone after the test.
pub(super) struct Copy(PathBuf);

impl Copy {
    fn new(test: &str) -> Self {
        Self::of("goal", test)
    }

    pub(super) fn of(project: &str, test: &str) -> Self {
        let name = format!("arngine-play-{}-{test}", std::process::id());
        let dir = std::env::temp_dir().join(&name);
        let from = sample_of(project);
        for folder in ["levels", "scripts", "assets/models"] {
            std::fs::create_dir_all(dir.join(folder)).expect("a folder");
        }
        let level = from.start_level.as_ref().expect("a level");
        let level = format!("levels/{level}.json");
        for file in [
            "project.json",
            &level,
            "scripts/main.luau",
            "assets/models/crate.glb",
        ] {
            std::fs::copy(from.dir.join(file), dir.join(file)).expect(file);
        }
        // Its progress is not that of the sample.
        let json = std::fs::read_to_string(dir.join("project.json")).expect("read");
        let named = json.replace(&format!("\"{}\"", from.name), &format!("\"{name}\""));
        assert_ne!(named, json);
        std::fs::write(dir.join("project.json"), named).expect("written");
        Self(dir)
    }

    pub(super) fn script(&self, text: &str) {
        std::fs::write(self.0.join("scripts/main.luau"), text).expect("written");
    }

    pub(super) fn project(&self) -> Project {
        Project::open(&self.0).expect("it opens")
    }

    fn player(&self) -> Player {
        Player {
            dir: self.0.clone(),
            assets: Some(assets()),
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The program's editor on a project, without a window.
pub(super) struct Editing {
    pub(super) app: Box<dyn App>,
    input: Input,
    level: PathBuf,
}

impl Editing {
    pub(super) fn new(copy: &Copy) -> Self {
        let project = Project::open(&copy.0).expect("it opens");
        let folders = project.folders(Folders {
            assets: Some(assets()),
            ..Folders::default()
        });
        let mut app = SceneApp::new(&folders);
        let level = project.start_file().expect("a level");
        app.open_level(&level);
        app.start_editing();
        Self {
            app: editor(app, copy.0.clone(), folders.assets),
            input: Input::default(),
            level,
        }
    }

    pub(super) fn tap(&mut self, key: KeyCode) {
        for pressed in [true, false] {
            let press = KeyPress {
                key,
                pressed,
                repeat: false,
            };
            self.app.key(press, &mut self.input);
        }
        self.frames(1);
    }

    pub(super) fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.app.step(&self.input);
            self.app.update(&self.input, 1.0 / 60.0);
        }
    }

    pub(super) fn title(&self) -> String {
        self.app.status().expect("a title")
    }

    /// What Ctrl+S writes.
    pub(super) fn saved(&mut self) -> Vec<u8> {
        let _ = std::fs::remove_file(&self.level);
        self.input.set(KeyCode::ControlLeft, true);
        self.tap(KeyCode::KeyS);
        self.input.set(KeyCode::ControlLeft, false);
        std::fs::read(&self.level).expect("it was saved")
    }
}

/// The script that the editor plays changes the level, moves on and ends; each Play reads it
/// anew.
#[test]
fn play_in_the_editor_runs_the_script_and_stop_gives_the_level_back() {
    let copy = Copy::new("stop");
    let mut editing = Editing::new(&copy);
    let before = editing.saved();
    editing.tap(KeyCode::F1);
    assert!(editing.title().starts_with("PLAY"), "{}", editing.title());
    editing.frames(30);
    editing.tap(KeyCode::F1);
    assert!(editing.title().starts_with("EDIT"), "{}", editing.title());
    assert!(editing.saved() == before, "the sample changed its level");

    // Ends by itself only if it has found and removed a crate.
    copy.script(
        "local Main = {}
        function Main:start() self.state.steps = 0 end
        function Main:tick()
            self.state.steps += 1
            local crate = game.object('model 1')
            if self.state.steps == 1 and crate then game.remove(crate) end
            if self.state.steps == 3 and not game.object('model 1') then game.quit() end
        end
        return Main",
    );
    for _ in 0..2 {
        editing.tap(KeyCode::Enter);
        assert!(editing.title().starts_with("PLAY"), "{}", editing.title());
        editing.frames(5);
        assert!(editing.title().starts_with("EDIT"), "{}", editing.title());
        assert!(!editing.app.wants_exit());
    }
    assert!(editing.saved() == before, "the script changed the level");
}

#[test]
fn a_saved_script_is_looked_at_while_the_editor_is_open() {
    let copy = Copy::new("saved");
    let mut player = copy.player();
    let said = player.saved().expect("there is a script");
    assert!(said.expect("it loads").contains("Play"));
    copy.script("local Main = {\nreturn Main");
    let why = player.saved().expect("there is a script").expect_err("no");
    assert!(why.to_string().contains("main.luau"), "{why}");
    // Its errors are shown in the game too, so it is played.
    assert!(player.play().expect("it is played").is_some());

    // The keys are read anew.
    let path = copy.0.join("project.json");
    let json = std::fs::read_to_string(&path).expect("read");
    std::fs::write(&path, "{").expect("written");
    assert!(player.play().is_err());
    std::fs::write(&path, json).expect("written");

    let scripts = copy.0.join("scripts");
    std::fs::rename(scripts.join("main.luau"), scripts.join("main.lua")).expect("renamed");
    for why in [
        player.play().err().expect("the name is wrong"),
        player.saved().expect("a script").expect_err("a wrong name"),
    ] {
        assert!(why.to_string().contains("main.lua"), "{why}");
    }
    std::fs::remove_file(scripts.join("main.lua")).expect("removed");
    assert!(player.play().expect("no rules are fine").is_none());
    assert!(player.saved().is_none());
}
