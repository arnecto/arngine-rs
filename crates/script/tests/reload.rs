//! Saved scripts are taken over while the game runs (`docs/PLAN_SCRIPTING.md`, 3.8), and files
//! that a script requires (3.5).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use engine::calls::Shown;
use engine::{Headless, PlayerId, Program};
use script::ScriptGame;

/// A folder of scripts that is gone after the test.
struct Scripts(PathBuf);

impl Scripts {
    fn new(test: &str) -> Self {
        let name = format!("arngine-reload-{}-{test}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).expect("a folder");
        Self(folder)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().expect("it has one")).expect("a folder");
        fs::write(path, text).expect("written");
    }

    /// The main script, whose handlers are `body`.
    fn main(&self, body: &str) {
        let text = format!("local Main = {{}}\n{body}\nreturn Main");
        self.write("main.luau", &text);
    }

    fn play(&self) -> Headless<ScriptGame> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let program = Program::new("Script")
            .assets(root.join("assets"))
            .levels(root.join("crates/engine/examples/levels"))
            .action("again", &["R"])
            .action("pause", &[]);
        let game = ScriptGame::open(&self.0).level("gate");
        program.headless(game).expect("it loads")
    }
}

impl Drop for Scripts {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The lines of all panels.
fn shown(game: &Headless<ScriptGame>) -> Vec<&str> {
    let items = game.game().panels().iter().flat_map(|(_, items)| items);
    items
        .filter_map(|item| match item {
            Shown::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn press(game: &mut Headless<ScriptGame>, action: &str) {
    assert!(game.hold(PlayerId::FIRST, action, true));
    game.steps(1);
    game.hold(PlayerId::FIRST, action, false);
}

/// A step after the files were looked at.
fn saved(game: &mut Headless<ScriptGame>) {
    game.files_changed(&[]);
    game.steps(1);
}

/// Counts the steps in its state and shows them after `word`.
fn counter(word: &str) -> String {
    format!(
        "local word = '{word}'
        function Main:start() self.state.score = 0 end
        function Main:tick()
            self.state.score += 1
            if game.pressed('again') then game.restart_level() end
            if game.pressed('pause') then game.pause(true) end
        end
        function Main:paused_tick() if game.pressed('pause') then game.pause(false) end end
        function Main:ui()
            ui.panel('top', function() ui.text(`{{word}} {{self.state.score}}`) end)
        end"
    )
}

#[test]
fn the_score_survives_a_reload_and_the_simulation_does_not_notice() {
    let scripts = Scripts::new("score");
    scripts.main(&counter("Score"));
    let (mut game, mut other) = (scripts.play(), scripts.play());
    game.steps(10);
    assert_eq!(shown(&game), ["Score 10"]);
    scripts.main(&counter("Points"));
    // Nobody has told it yet, and a restart takes the text that it knows.
    game.steps(1);
    assert_eq!(shown(&game), ["Score 11"]);
    saved(&mut game);
    assert_eq!(shown(&game), ["Points 12"]);
    // Nothing is new now.
    saved(&mut game);
    assert_eq!(shown(&game), ["Points 13"]);
    game.steps(50);
    other.steps(63);
    assert_eq!(game.state_hash(), other.state_hash());
    // A restart is one of the new script.
    press(&mut game, "again");
    assert_eq!(shown(&game), ["Points 0"]);
    assert_eq!(shown(&other), ["Score 63"]);
}

#[test]
fn a_paused_game_takes_a_script_over_and_stays_paused() {
    let scripts = Scripts::new("paused");
    scripts.main(&counter("Score"));
    let mut game = scripts.play();
    game.steps(5);
    press(&mut game, "pause");
    game.steps(3);
    assert_eq!((shown(&game), game.paused()), (vec!["Score 6"], true));
    scripts.main(&counter("Points"));
    saved(&mut game);
    assert_eq!((shown(&game), game.paused()), (vec!["Points 6"], true));
    scripts.main("function Main:start(");
    saved(&mut game);
    assert_eq!((shown(&game), game.paused()), (vec!["Points 6"], true));
    assert!(game.game().refused().is_some());
    press(&mut game, "pause");
    game.steps(1);
    assert_eq!((shown(&game), game.paused()), (vec!["Points 7"], false));
}

#[test]
fn a_broken_file_leaves_the_script_from_before_running() {
    let scripts = Scripts::new("broken");
    scripts.main(&counter("Score"));
    let mut game = scripts.play();
    let mut score = 0;
    for (broken, why) in [
        ("function Main:tick(", "main.luau:3: Expected"),
        ("local x = nil + 1", "main.luau:2: attempt to perform"),
        ("Main = nil", "main.luau: the file has to return its table"),
        ("while true do pcall(error) end", "main.luau:2: stopped"),
        ("require('nothing')", "main.luau:2: there is no script "),
    ] {
        scripts.main(broken);
        saved(&mut game);
        score += 1;
        assert_eq!(game.game().stopped(), None, "{broken}");
        let refused = game.game().refused().unwrap_or("it was taken");
        assert!(refused.starts_with(why), "{broken}: {refused}");
        assert_eq!(shown(&game), [format!("Score {score}")], "{broken}");
    }
    // As some editors save: for a moment there is no file.
    fs::remove_file(scripts.0.join("main.luau")).expect("removed");
    saved(&mut game);
    let refused = game.game().refused().unwrap_or_default();
    assert!(refused.starts_with("there is no script "), "{refused}");
    // A restart is one of the script that runs.
    press(&mut game, "again");
    game.steps(1);
    assert_eq!(shown(&game), ["Score 1"]);
    assert!(game.game().refused().is_some());
    // The old text again is good, too.
    scripts.main(&counter("Score"));
    saved(&mut game);
    assert_eq!(game.game().refused(), None);
    assert_eq!(shown(&game), ["Score 2"]);
}

#[test]
fn a_script_that_has_stopped_goes_on_once_it_is_repaired() {
    let scripts = Scripts::new("repaired");
    let body = |timer: &str, tick: &str| {
        format!(
            "function Main:start()
                self.state.log = {{}}
                game.start_timer(0.2, 'early')
                game.start_timer(0.5, 'late')
            end
            function Main:timer(name) table.insert(self.state.log, name) {timer} end
            function Main:tick() {tick} end
            function Main:ui()
                ui.panel('top', function() ui.text(table.concat(self.state.log, ' ')) end)
            end"
        )
    };
    scripts.main(&body("missing()", ""));
    let mut game = scripts.play();
    // It stops at the first timer, and the second one is done meanwhile.
    game.steps(60);
    let why = game.game().stopped().expect("it has stopped").to_string();
    assert!(
        why.contains("main.luau:7: attempt to call a nil value"),
        "{why}"
    );
    assert_eq!(shown(&game), [""; 0]);
    // Still broken, in another way.
    scripts.main("function");
    saved(&mut game);
    assert_eq!(game.game().stopped(), Some(why.as_str()));
    assert!(game.game().refused().is_some());
    scripts.main(&body("", ""));
    saved(&mut game);
    assert_eq!((game.game().stopped(), game.game().refused()), (None, None));
    assert_eq!(shown(&game), ["early late"]);
    // It loads and fails at once: that is no broken file but a script that has stopped.
    scripts.main(&body("", "missing()"));
    saved(&mut game);
    assert!(game.game().stopped().is_some());
    scripts.main(&body("", ""));
    saved(&mut game);
    assert_eq!(shown(&game), ["early late"]);
}

/// One that lacks a file is tried again after each save, though its own text is the same.
#[test]
fn a_stopped_script_is_tried_again_when_the_same_text_is_saved() {
    let scripts = Scripts::new("again");
    let body = "function Main:start() self.state.n = 0 end
        function Main:tick()
            self.state.n += 1
            if self.state.n == 2 then error('once') end
        end
        function Main:ui() ui.panel('top', function() ui.text(tostring(self.state.n)) end) end";
    scripts.main(body);
    let mut game = scripts.play();
    game.steps(5);
    assert!(game.game().stopped().is_some());
    // The same file, not saved again.
    saved(&mut game);
    assert!(game.game().stopped().is_some());
    let file = fs::File::options()
        .write(true)
        .open(scripts.0.join("main.luau"))
        .expect("it is there");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    file.set_modified(later).expect("another time");
    drop(file);
    saved(&mut game);
    assert_eq!(game.game().stopped(), None);
    assert_eq!(shown(&game), ["3"]);
}

/// Without a `start` that was done there is nothing to go on with.
#[test]
fn a_script_that_never_began_begins_with_the_level() {
    let scripts = Scripts::new("began");
    let mut game = scripts.play();
    game.steps(30);
    assert!(game.game().stopped().is_some(), "there is no file");
    scripts.main("function Main:start() missing() end");
    saved(&mut game);
    let why = game.game().stopped().expect("it fails").to_string();
    assert!(why.starts_with("main.luau:2: attempt to call"), "{why}");
    scripts.main("function Main:start(");
    saved(&mut game);
    let why = game.game().stopped().expect("it does not load");
    assert!(why.starts_with("main.luau:3: Expected"), "{why}");
    assert_eq!(game.game().refused(), None);
    scripts.main(&counter("Score"));
    saved(&mut game);
    assert_eq!(shown(&game), ["Score 0"]);
    let mut fresh = scripts.play();
    for _ in 0..30 {
        game.steps(1);
        fresh.steps(1);
        assert_eq!(game.state_hash(), fresh.state_hash());
    }
    assert_eq!(shown(&game), ["Score 30"]);
}

#[test]
fn all_plain_values_are_kept_and_the_rest_is_left() {
    let scripts = Scripts::new("values");
    scripts.main(
        "function Main:start()
            local s = self.state
            s.number, s.text, s.yes, s.no = 0.1, 'a\\0\\255', true, false
            s.place, s.wall = vector.create(1, 2, 3), game.object('wall 1')
            s.list = {1, 2, 3, 'four'}
            s.shared = {name = 'shared'}
            s.deep = {{{s.shared}}}
            s.itself = s
            s.by = {[s.wall] = 'wall', [s.place] = 'place', [true] = 'true', [-0.5] = 'half'}
            s.frozen = table.freeze({5})
            s.long = {}
            for i = 1, 1000 do s.long = {s.long} end
            s.call, s.thread, s.buffer = print, coroutine.create(print), buffer.create(4)
            s.thing = setmetatable({field = 7}, {__index = {method = print}})
            s.keys = {[{}] = 1, [print] = 2, good = 3}
            self.lost = 5
        end",
    );
    let mut game = scripts.play();
    game.steps(2);
    scripts.main(
        "Main.state = {added = 'new', number = 100}
        function Main:tick()
            local s = self.state
            assert(s.number == 0.1 and s.text == 'a\\0\\255' and s.yes == true and s.no == false)
            assert(s.place == vector.create(1, 2, 3) and s.wall == game.object('wall 1'))
            assert(#s.list == 4 and s.list[4] == 'four')
            assert(s.shared.name == 'shared' and s.deep[1][1][1] == s.shared)
            assert(s.itself == s)
            assert(s.by[s.wall] == 'wall' and s.by[s.place] == 'place')
            assert(s.by[true] == 'true' and s.by[-0.5] == 'half')
            assert(table.isfrozen(s.frozen) and s.frozen[1] == 5 and not table.isfrozen(s.list))
            local depth, at = 0, s.long
            while at[1] do depth, at = depth + 1, at[1] end
            assert(depth == 1000)
            assert(s.call == nil and s.thread == nil and s.buffer == nil)
            assert(s.thing.field == 7 and getmetatable(s.thing) == nil)
            assert(s.keys.good == 3 and next(s.keys, 'good') == nil)
            assert(s.added == 'new')
            assert(self.lost == nil)
            s.checked = true
        end
        function Main:ui() ui.panel('top', function() ui.text(tostring(self.state.checked)) end) end",
    );
    saved(&mut game);
    assert_eq!((game.game().stopped(), game.game().refused()), (None, None));
    assert_eq!(shown(&game), ["true"]);
}

/// The memory is full of what the state holds: the level begins again, or no repair would help.
#[test]
fn a_state_that_does_not_fit_begins_the_level_again() {
    let scripts = Scripts::new("full");
    scripts.main(
        "function Main:start() self.state.all = {} end
        function Main:tick()
            local all = self.state.all
            for i = 1, 150000 do all[#all + 1] = {} end
        end",
    );
    let mut game = scripts.play();
    game.steps(60);
    let why = game.game().stopped().expect("the memory is used up");
    assert!(why.contains("not enough memory"), "{why}");
    scripts.main(&counter("Score"));
    saved(&mut game);
    assert_eq!(game.game().stopped(), None);
    assert_eq!(shown(&game), ["Score 0"]);
}

#[test]
fn a_script_can_require_others_and_each_of_them_is_watched() {
    let scripts = Scripts::new("require");
    let part = |word: &str| {
        format!(
            "local count = 0
            local Part = {{}}
            function Part.word() count += 1 return '{word}' end
            function Part.count() return count end
            return Part"
        )
    };
    scripts.write("parts/word.luau", &part("one"));
    scripts.write(
        "parts/other.luau",
        "local Word = require('parts/word')\nWord.word()\nreturn {word = Word.word}",
    );
    scripts.main(
        "local Word = require('parts/word')
        local Other = require('parts/other')
        assert(Other.word == Word.word and Word.count() == 1)
        function Main:start() self.state.n = 0 end
        function Main:tick()
            self.state.n += 1
            assert(require('parts/word') == Word)
        end
        function Main:ui()
            ui.panel('top', function() ui.text(`{Other.word()} {self.state.n}`) end)
        end",
    );
    let mut game = scripts.play();
    game.steps(3);
    assert_eq!(game.game().stopped(), None);
    assert_eq!(shown(&game), ["one 3"]);
    scripts.write("parts/word.luau", &part("two"));
    scripts.write("notes.txt", "of no interest");
    saved(&mut game);
    assert_eq!(shown(&game), ["two 4"]);
    // A mistake is told with its own place, and by whom the file was wanted.
    scripts.write(
        "parts/word.luau",
        "local Part = {}\nPart.x.y = 1\nreturn Part",
    );
    saved(&mut game);
    assert_eq!(shown(&game), ["two 5"]);
    let why = game.game().refused().expect("it is broken");
    assert!(why.starts_with("parts/word.luau:2: attempt to"), "{why}");
    assert!(why.contains("called from main.luau:2"), "{why}");
    scripts.write(
        "parts/word.luau",
        "local Part = {}\nPart.x. = 1\nreturn Part",
    );
    saved(&mut game);
    let why = game.game().refused().expect("it is broken");
    assert!(why.starts_with("parts/word.luau:2: Expected"), "{why}");
    // It is missing, and comes back.
    fs::remove_file(scripts.0.join("parts/word.luau")).expect("removed");
    saved(&mut game);
    let why = game.game().refused().expect("it is missing");
    assert!(why.starts_with("main.luau:2: there is no script "), "{why}");
    scripts.write("parts/word.luau", &part("three"));
    saved(&mut game);
    assert_eq!(shown(&game), ["three 8"]);
}

/// A link of a folder that every user may make.
fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).expect("a link");
    #[cfg(windows)]
    {
        let made = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([at, to])
            .output();
        assert!(made.expect("cmd").status.success(), "a junction");
    }
}

#[test]
fn require_finds_only_scripts_of_the_folder() {
    let (scripts, outside) = (Scripts::new("inside"), Scripts::new("outside"));
    outside.write("secret.luau", "return 'secret'");
    link(&outside.0, &scripts.0.join("out"));
    scripts.write("Part.luau", "return 1");
    scripts.write("empty.luau", "");
    scripts.write("old.lua", "return 1");
    scripts.write("a.luau", "require('b') return 1");
    scripts.write("b.luau", "require('a') return 1");
    let secret = outside.0.join("secret").display().to_string();
    let up = format!("../{}/secret", outside.0.file_name().unwrap().display());
    for (name, wanted) in [
        (secret.as_str(), "is no file of the folder of the scripts"),
        (up.as_str(), "is no file of the folder of the scripts"),
        ("./Part", "is no file of the folder of the scripts"),
        ("/Part", "is no file of the folder of the scripts"),
        ("", "there is no script "),
        ("a:b", "is no file of the folder of the scripts"),
        ("out/secret", "is a link to another place"),
        ("Part.luau", "there is no script "),
        ("old", "one that ends in .lua: a script has to end in .luau"),
        ("empty", "require: empty has to return something"),
        ("main", "main.luau is the script that is loaded"),
        ("a", "require: a needs itself"),
        #[cfg(windows)]
        ("part", "the script is called Part.luau, not part.luau"),
        #[cfg(windows)]
        ("NUL", "NUL.luau"),
    ] {
        scripts.main(&format!("require({name:?})"));
        let game = scripts.play();
        let why = game.game().stopped().unwrap_or("it was found");
        assert!(why.contains(wanted), "{name}: {why}");
        assert!(!why.contains("'secret'"), "{name}: {why}");
    }
    for (body, wanted) in [
        ("require(5)", "main.luau:2: require: the name of a file has"),
        (
            "function Main:start() require('Part') end",
            "main.luau:2: require works only while a file is loaded",
        ),
    ] {
        scripts.main(body);
        let game = scripts.play();
        let why = game.game().stopped().unwrap_or("it was found");
        assert!(why.starts_with(wanted), "{body}: {why}");
    }
    // Before the folders are removed with all that is in them.
    let link = scripts.0.join("out");
    let removed = fs::remove_dir(&link).or_else(|_| fs::remove_file(&link));
    removed.expect("only the link");
}

/// Set for the run of this program whose console is read.
const TOLD: &str = "ARNGINE_TEST_CONSOLE";

/// What a test of this program writes to the console, but for what is only informed about.
fn console_of(test: &str) -> Vec<String> {
    let program = std::env::current_exe().expect("this program");
    let output = Command::new(program)
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(TOLD, "1")
        .output()
        .expect("it runs");
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stderr).into_owned();
    let told = |line: &&str| !line.starts_with("info: ") && !line.is_empty();
    text.lines().filter(told).map(str::to_string).collect()
}

#[test]
fn each_error_is_one_line_of_the_console() {
    if std::env::var_os(TOLD).is_none() {
        let lines = console_of("each_error_is_one_line_of_the_console");
        let wanted = [
            "error: main.luau:3: Expected",
            "warning: main.luau: the new script does not get state.call (a function)",
            "error: main.luau:2: attempt to call a nil value",
            "warning: main.luau: the scripts take ",
        ];
        assert_eq!(lines.len(), wanted.len(), "{lines:#?}");
        for (line, wanted) in lines.iter().zip(wanted) {
            assert!(line.starts_with(wanted), "{line}");
        }
        assert!(lines[0].ends_with("; the script from before goes on"));
        return;
    }
    let scripts = Scripts::new("console");
    scripts.main("function Main:start() self.state.call = print end");
    let mut game = scripts.play();
    game.steps(10);
    // Each is told of several times, as an editor may write a file in several goes.
    let several = |game: &mut Headless<ScriptGame>| {
        for _ in 0..3 {
            saved(game);
        }
        game.steps(70);
    };
    scripts.main("function Main:start(");
    several(&mut game);
    // It is taken over and fails in the first step.
    scripts.main("function Main:tick() missing() end");
    several(&mut game);
    scripts.main(
        "function Main:tick()
            local sum = 0
            for i = 1, 5000000 do sum += i end
        end",
    );
    several(&mut game);
    game.steps(130);
}

#[test]
fn a_script_is_checked_without_a_game() {
    let scripts = Scripts::new("check");
    let why = ScriptGame::check(&scripts.0).expect_err("nothing is there");
    assert!(why.contains("main.luau"), "{why}");
    scripts.write("rules.luau", "return { points = 3 }");
    let required = "local rules = require('rules')\n";
    let good = "local Main = {}\nfunction Main:start() end\nreturn Main";
    scripts.write("main.luau", &format!("{required}{good}"));
    assert_eq!(ScriptGame::check(&scripts.0), Ok(()));
    scripts.write("rules.luau", "return { points = }");
    let why = ScriptGame::check(&scripts.0).expect_err("it does not load");
    assert!(why.contains("rules.luau"), "{why}");
}

/// Whoever repairs a script needs the mouse, which the repaired one gets back.
#[test]
fn a_stopped_script_lets_go_of_the_mouse_and_a_repaired_one_has_it_again() {
    let scripts = Scripts::new("mouse");
    let body = |tick: &str| {
        format!(
            "function Main:start() game.capture_mouse(true) end
            function Main:tick() {tick} end
            function Main:ui()
                ui.panel('top', function() ui.text(`{{game.mouse_captured()}}`) end)
            end"
        )
    };
    scripts.main(&body(
        "if game.pressed('again') then game.capture_mouse(false) end",
    ));
    let mut game = scripts.play();
    game.steps(2);
    assert_eq!(shown(&game), ["true"]);
    scripts.main(&body("missing()"));
    saved(&mut game);
    assert!(game.game().stopped().is_some());
    assert!(!game.mouse_captured());
    // One mistake for another.
    scripts.main(&body("missing_too()"));
    saved(&mut game);
    assert!(game.game().stopped().is_some() && !game.mouse_captured());
    scripts.main(&body(""));
    saved(&mut game);
    assert_eq!(game.game().stopped(), None);
    assert!(game.mouse_captured());
    assert_eq!(shown(&game), ["true"]);
}
