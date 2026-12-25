//! A script as a game of the engine.

#[path = "../../engine/examples/shared/gate_game.rs"]
#[allow(dead_code, reason = "only its rules are used here")]
mod gate_game;

use std::path::{Path, PathBuf};
use std::time::Duration;

use engine::calls::Shown;
use engine::{Game, Headless, Place, PlayerId, Program};
use gate_game::Gate;
use script::{Limits, ScriptGame};

const STEPS: u32 = 200;

/// The level of the engine's example `gate`: walls, one of which the script can move.
fn program() -> Program {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Program::new("Script")
        .assets(root.join("assets"))
        .levels(root.join("crates/engine/examples/levels"))
        .action("again", &["R"])
}

fn hashes<G: Game>(game: &mut Headless<G>) -> Vec<u64> {
    (0..STEPS)
        .map(|_| {
            game.steps(1);
            game.state_hash()
        })
        .collect()
}

fn play(game: ScriptGame) -> Headless<ScriptGame> {
    program().headless(game.level("gate")).expect("it loads")
}

/// The game of a script whose handlers are `body`.
fn of(body: &str) -> Headless<ScriptGame> {
    let text = format!("local Main = {{}}\n{body}\nreturn Main");
    play(ScriptGame::with_text("main.luau", &text))
}

/// The lines of all panels.
fn shown(game: &Headless<ScriptGame>) -> Vec<String> {
    let panels = game.game().panels().iter();
    let items = panels.flat_map(|(_, items)| items);
    items
        .map(|item| match item {
            Shown::Text(text) | Shown::Title(text) | Shown::Button { text, .. } => text.clone(),
            Shown::Bar(filled) => filled.to_string(),
        })
        .collect()
}

fn sample(file: &str) -> Headless<ScriptGame> {
    let path = format!("{}/examples/scripts/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).expect("a sample");
    play(ScriptGame::with_text(file, &text))
}

/// The run in which no script does anything.
fn empty_run() -> Vec<u64> {
    hashes(&mut of(""))
}

#[test]
fn a_script_moves_the_wall_as_the_game_in_rust_does() {
    let mut game = sample("good.luau");
    let first = hashes(&mut game);
    assert_eq!(game.game().stopped(), None);
    assert!(first.windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!(hashes(&mut sample("good.luau")), first);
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
        let mut game = sample(file);
        assert_eq!(hashes(&mut game).len(), STEPS as usize);
        let error = game.game().stopped().unwrap_or_default();
        assert!(error.starts_with(wanted), "{error}");
    }
}

#[test]
fn every_kind_of_error_stops_the_script_and_not_the_game() {
    let quiet = empty_run();
    for (body, wanted) in [
        ("function Main:tick(", "main.luau:3: Expected"),
        ("local x = nil + 1", "main.luau:2: attempt to perform"),
        (
            "game.time()",
            "main.luau:2: game.time works only in a handler",
        ),
        (
            "table.freeze(Main)",
            "main.luau: the table of handlers must not be frozen",
        ),
        (
            "Main = nil",
            "main.luau: the file has to return its table of handlers",
        ),
        (
            "Main.tick = 5",
            "main.luau: 'tick' is not a function but integer",
        ),
        (
            "function Main:start() error('mine') end",
            "main.luau:2: mine",
        ),
        (
            "function Main:start() error({}) end",
            "main.luau:2: the script called error()",
        ),
        (
            "function Main:tick() missing() end",
            "main.luau:2: attempt to call a nil value",
        ),
        (
            "function Main:tick() game.fly() end",
            "main.luau:2: there is no game.fly",
        ),
        (
            "function Main:tick() game.remove(5) end",
            "main.luau:2: game.remove: `object` must be of kind object, not number",
        ),
        (
            "function Main:tick() game.spawn('models/no.glb', vector.zero) end",
            "main.luau:2: game.spawn: ",
        ),
        (
            "function Main:tick() game.change_level('no') end",
            "main.luau:2: game.change_level: ",
        ),
        (
            "function Main:tick() self:tick() end",
            "main.luau:2: stack overflow",
        ),
        (
            "function Main:ui() ui.text('x') end",
            "main.luau:2: ui.text: it has to be in a panel",
        ),
        (
            "function Main:ui() ui.panel('top', function() error('in it') end) end",
            "main.luau:2: in it",
        ),
        (
            "function Main:ui() ui.panel('here', function() end) end",
            "main.luau:2: ui.panel: there is no place \"here\"",
        ),
        (
            "function Main:tick() ui.panel('top', print) end",
            "main.luau:2: ui.panel: only the",
        ),
        (
            "function Main:ui() ui.panel('top', function() ui.panel('left', print) end) end",
            "main.luau:2: ui.panel: a panel cannot be inside another",
        ),
        (
            "function Main:ui() ui.panel('top', function() while true do ui.text('x') end end) end",
            "main.luau:2: ui.text: too much is shown",
        ),
        (
            "function Main:tick() while true do game.start_timer(1e9) end end",
            "main.luau:2: game.start_timer: there are 1000 timers already",
        ),
    ] {
        let mut game = of(body);
        assert_eq!(hashes(&mut game), quiet, "{body}");
        let error = game.game().stopped().unwrap_or("it still runs");
        assert!(error.starts_with(wanted), "{body}: {error}");
        assert_eq!(shown(&game), [""; 0], "{body}");
        assert!(!game.quit_requested());
    }
}

#[test]
fn a_loop_and_a_table_without_an_end_are_stopped_wherever_they_are() {
    let quiet = empty_run();
    let limits = Limits {
        load: Duration::from_millis(300),
        step: Duration::from_millis(200),
        ..Limits::default()
    };
    for body in [
        "while true do end",
        "function Main:start() while true do end end",
        "function Main:tick() while true do pcall(game.time) end end",
        "function Main:ui() while true do end end",
        "function Main:ui() ui.panel('top', function() while true do end end) end",
        "function Main:start() local t = {} while true do t[#t + 1] = {} end end",
        "function Main:start() self.t = {} end\nfunction Main:tick() while true do pcall(game.write_save) end end",
    ] {
        let text = format!("local Main = {{}}\n{body}\nreturn Main");
        let mut game = play(ScriptGame::with_text("main.luau", &text).limits(limits));
        assert_eq!(hashes(&mut game), quiet, "{body}");
        let error = game.game().stopped().unwrap_or("it still runs");
        assert!(error.starts_with("main.luau:"), "{body}: {error}");
    }
}

/// `ui` can ask, show and be wrong, but each command is refused and nothing changes.
#[test]
fn ui_cannot_command() {
    let quiet = empty_run();
    for command in [
        "game.remove(game.object('wall 1'))",
        "game.place(game.object('wall 1'), vector.zero)",
        "game.restart_level()",
        "game.save('a', 1)",
        "game.random()",
        "game.start_timer(1, 'a')",
        "game.quit()",
    ] {
        let mut game = of(&format!(
            "function Main:ui()
                local done, why = pcall(function() {command} end)
                ui.panel('top', function() ui.text(tostring(done)) ui.text(why) end)
            end"
        ));
        assert_eq!(hashes(&mut game), quiet, "{command}");
        assert_eq!(game.game().stopped(), None);
        assert!(!game.quit_requested());
        let lines = shown(&game);
        assert_eq!(lines[0], "false", "{command}");
        assert!(
            lines[1].contains("`ui` only shows the game"),
            "{}",
            lines[1]
        );
    }
}

#[test]
fn what_ui_shows_is_kept_for_the_frames() {
    let mut game = of("function Main:start() self.state.n = 0 end
        function Main:tick() self.state.n += 1 end
        function Main:ui()
            ui.panel('top_right', function()
                ui.title(`Step {self.state.n}`)
                ui.bar(0.5)
                ui.button('again', 'Again')
            end)
            pcall(ui.panel, 'left', function() ui.text('kept') error('caught') end)
            ui.panel('left', function() ui.text(tostring(game.paused())) end)
        end");
    // It is there from the first frame on.
    assert_eq!(shown(&game)[0], "Step 0");
    game.steps(3);
    assert_eq!(shown(&game), ["Step 3", "0.5", "Again", "kept", "false"]);
    let places: Vec<_> = game
        .game()
        .panels()
        .iter()
        .map(|(place, _)| *place)
        .collect();
    assert_eq!(places, [Place::TopRight, Place::Left, Place::Left]);
}

/// Writes what the handlers are given onto the screen.
const NOTES: &str = "
local seen = {}
local function note(...)
    local texts = {}
    for index = 1, select('#', ...) do texts[index] = tostring((select(index, ...))) end
    seen[#seen + 1] = table.concat(texts, ' ')
end
function Main:zone_entered(zone, object) note('in', game.name(object), zone == game.zone('gate')) end
function Main:zone_left(zone, object) note('out', game.name(object)) end
function Main:contact_began(object, other) note('touch', object == self.state.crate, other and game.name(other)) end
function Main:impact(object, other, position, speed) note('hit', object == self.state.crate, other, speed > 2) end
function Main:ui()
    ui.panel('top', function() for _, line in seen do ui.text(line) end end)
end
";

#[test]
fn the_events_reach_their_handlers_in_order() {
    let mut game = of(&format!(
        "{NOTES}
        function Main:start()
            self.state.crate = game.spawn('models/crate.glb', vector.create(6, 3, 0), true)
            game.start_timer(0.5, 'first')
            game.start_timer(0.25)
            self.state.stopped = game.start_timer(0.75, 'never')
            self.state.late = game.start_timer(0.5, 'stopped by the first')
        end
        function Main:timer(name, timer)
            note('timer', name, game.time_left(timer))
            game.stop_timer(self.state.stopped)
            game.stop_timer(self.state.late)
        end"
    ));
    game.steps(STEPS);
    assert_eq!(game.game().stopped(), None);
    let lines = shown(&game);
    let entered = lines.iter().position(|line| line.starts_with("in"));
    assert_eq!(entered, Some(0), "{lines:?}");
    assert!(lines[0].ends_with("true"), "{lines:?}");
    assert!(
        lines.contains(&"hit true nil true".to_string()),
        "{lines:?}"
    );
    let timers: Vec<_> = lines
        .iter()
        .filter(|line| line.starts_with("timer"))
        .collect();
    assert_eq!(timers, ["timer nil 0", "timer first 0"]);
}

/// Everything that belongs to one try begins again; what is saved stays.
#[test]
fn a_restart_is_a_first_run() {
    let game = || {
        of("local count = 0
        function Main:start()
            self.state.tries = (game.saved('tries') or 0) + 1
            game.save('tries', self.state.tries)
            game.start_timer(1, 'over')
        end
        function Main:timer(name) self.state.over = name end
        function Main:tick()
            count += 1
            if game.pressed('again') then game.restart_level() end
            if self.state.over then
                local wall = game.object('wall 1')
                game.place(wall, game.pose(wall) + vector.create(0, 0, game.random()))
            end
        end
        function Main:ui()
            ui.panel('top', function()
                ui.text(tostring(count))
                ui.text(tostring(self.state.tries))
                ui.text(tostring(self.state.over))
            end)
        end")
    };
    let mut fresh = game();
    let first = hashes(&mut fresh);
    assert_eq!(shown(&fresh), ["200", "1", "over"]);
    assert_ne!(first, empty_run());
    assert!(fresh.hold(PlayerId::FIRST, "again", true));
    fresh.steps(1);
    assert_eq!(shown(&fresh), ["0", "2", "nil"]);
    fresh.hold(PlayerId::FIRST, "again", false);
    assert_eq!(hashes(&mut fresh), first);
    assert_eq!(shown(&fresh), ["200", "2", "over"]);
}

#[test]
fn a_restart_begins_a_stopped_script_again() {
    let mut game = of("function Main:tick()
            if game.pressed('again') then game.restart_level() error('stopped') end
        end");
    game.steps(1);
    assert!(game.hold(PlayerId::FIRST, "again", true));
    game.steps(1);
    // The restart was asked for before the error, and it is done.
    assert_eq!(game.game().stopped(), None);
}

#[test]
fn a_paused_game_has_its_own_tick() {
    let mut game = of("function Main:start() self.state.a, self.state.b = 0, 0 end
        function Main:tick() self.state.a += 1 if self.state.a == 5 then game.pause(true) end end
        function Main:paused_tick()
            self.state.b += 1
            if self.state.b == 7 then game.pause(false) end
        end
        function Main:ui()
            ui.panel('top', function() ui.text(`{self.state.a} {self.state.b} {game.paused()}`) end)
        end");
    game.steps(5);
    assert_eq!(shown(&game), ["5 0 true"]);
    game.steps(7);
    assert_eq!(shown(&game), ["5 7 false"]);
    game.steps(3);
    assert_eq!(shown(&game), ["8 7 false"]);
}

fn folder(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("arngine-script-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

#[test]
fn a_script_is_read_from_its_folder_or_the_reason_is_told() {
    let folder = folder("files");
    let stopped = |folder: &Path| {
        let mut game = play(ScriptGame::open(folder));
        game.steps(5);
        game.game().stopped().map(str::to_string)
    };
    let why = stopped(&folder).expect("nothing is there");
    assert!(why.starts_with("there is no script "), "{why}");
    std::fs::write(folder.join("main.lua"), "return {}").expect("written");
    let why = stopped(&folder).expect("another name");
    assert!(
        why.contains("has to be called main.luau, not main.lua"),
        "{why}"
    );
    // As Notepad may save it.
    std::fs::write(folder.join("main.luau"), "\u{feff}return {}\r\n").expect("written");
    assert_eq!(stopped(&folder), None);
    std::fs::write(folder.join("main.luau"), vec![b' '; (1 << 20) + 1]).expect("written");
    let why = stopped(&folder).expect("too large");
    assert!(why.contains("larger than 1 MB"), "{why}");
    std::fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn a_level_that_is_not_there_is_told_like_an_error_of_the_script() {
    let game = ScriptGame::with_text("main.luau", "return {}").level("nowhere");
    let mut game = program().headless(game).expect("it loads all the same");
    game.steps(5);
    let why = game.game().stopped().expect("no level");
    assert!(why.contains("nowhere"), "{why}");
}
