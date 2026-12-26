//! Characters that play clips and hold things, by a script (`docs/PLAN_ANIMATION.md`, 3.6).

use std::path::{Path, PathBuf};

use engine::calls::Shown;
use engine::{
    AnimationAdd, AnimationBlend, AnimationLayer, AnimationPlay, Event, Game, Headless, ModelSpawn,
    ObjectId, PlayerId, Pose, Program, Quat, Tick, Vec3,
};
use script::ScriptGame;

const SOLDIER: &str = "models/soldier_rigged.glb";
const RIFLE: &str = "models/rifle_parts.glb";

fn program() -> Program {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Program::new("Script")
        .assets(root.join("assets"))
        .levels(root.join("crates/engine/examples/levels"))
        .action("again", &["R"])
}

/// A script with a soldier in the origin, `me`, for whom `body` has the handlers.
fn text_of(body: &str) -> String {
    format!(
        "local Main = {{}}
        local me
        local step = 0
        local function begin() me = game.spawn('{SOLDIER}', vector.zero) step = 0 end
        {body}
        return Main"
    )
}

fn of(body: &str) -> Headless<ScriptGame> {
    let game = ScriptGame::with_text("main.luau", &text_of(body));
    program().headless(game).expect("it loads")
}

/// The texts of all panels.
fn shown(game: &Headless<ScriptGame>) -> Vec<&str> {
    let items = game.game().panels().iter().flat_map(|(_, items)| items);
    let texts = items.filter_map(|item| match item {
        Shown::Text(text) | Shown::Title(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

fn hashes<G: Game>(game: &mut Headless<G>, steps: u32) -> Vec<u64> {
    let one = |_| {
        game.steps(1);
        game.state_hash()
    };
    (0..steps).map(one).collect()
}

fn fine(game: &Headless<ScriptGame>) {
    assert_eq!(game.game().stopped(), None);
}

/// The game of `every_call_does_what_that_of_rust_does`, in Rust.
struct Same {
    me: Option<ObjectId>,
    step: u32,
}

impl Game for Same {
    fn start(&mut self, cx: &mut Tick) {
        let pose = Pose {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        };
        let me = cx.spawn(SOLDIER, ModelSpawn::at(pose)).expect("spawned");
        cx.play_animation(me, "walk", AnimationPlay::default())
            .expect("it plays");
        (self.me, self.step) = (Some(me), 0);
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        if let Event::AnimationDone { object, layer } = event
            && layer == AnimationLayer::Upper
        {
            let aim = AnimationPlay {
                from_bone: Some("spine"),
                ..AnimationPlay::default()
            };
            cx.play_animation(object, "aim", aim).expect("it plays");
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        let me = self.me.expect("spawned");
        self.step += 1;
        match self.step {
            5 => {
                let reload = AnimationPlay {
                    looped: false,
                    speed: 2.0,
                    fade: 0.2,
                    from_bone: Some("spine"),
                    blend: None,
                };
                cx.play_animation(me, "reload", reload)
            }
            20 => {
                let clip = "run";
                let play = AnimationPlay {
                    speed: 1.1,
                    blend: Some(AnimationBlend { clip, weight: 0.4 }),
                    ..AnimationPlay::default()
                };
                cx.play_animation(me, "walk", play)
            }
            110 => cx.add_animation(me, "shoot", AnimationAdd::default()),
            140 => {
                let add = AnimationAdd {
                    weight: 0.5,
                    fade: 0.1,
                    looped: true,
                    speed: -1.0,
                    from_bone: Some("chest"),
                };
                cx.add_animation(me, "shoot", add)
            }
            160 => {
                assert!(cx.stop_animation(me, AnimationLayer::Added, 0.1));
                assert!(cx.stop_animation(me, AnimationLayer::Upper, 0.15));
                Ok(())
            }
            180 => {
                assert!(cx.stop_animation(me, AnimationLayer::Lower, 0.15));
                Ok(())
            }
            _ => Ok(()),
        }
        .expect("it plays");
    }
}

#[test]
fn every_call_does_what_that_of_rust_does() {
    const BODY: &str = "
        function Main:start() begin() game.play_animation(me, 'walk') end
        function Main:animation_done(object, layer)
            if layer == 'upper' then game.play_animation(object, 'aim', nil, nil, nil, 'spine') end
        end
        function Main:tick()
            step += 1
            if step == 5 then
                game.play_animation(me, 'reload', false, 2, 0.2, 'spine')
            elseif step == 20 then
                game.play_animation(me, 'walk', true, 1.1, nil, nil, 'run', 0.4)
            elseif step == 110 then
                game.add_animation(me, 'shoot')
            elseif step == 140 then
                game.add_animation(me, 'shoot', true, -1, 0.1, 'chest', 0.5)
            elseif step == 160 then
                assert(game.stop_animation(me, 'added', 0.1) and game.stop_animation(me, 'upper'))
            elseif step == 180 then
                assert(game.stop_animation(me) and not game.stop_animation(me))
            end
        end";
    let mut game = of(BODY);
    let first = hashes(&mut game, 220);
    fine(&game);
    assert_eq!(hashes(&mut of(BODY), 220), first);
    let rust = Same { me: None, step: 0 };
    let mut rust = program().headless(rust).expect("it loads");
    assert_eq!(hashes(&mut rust, 220), first);
    // After the last fade he stands as at the beginning, and is in the hash no more.
    let mut still = of("function Main:start() begin() end");
    let still = hashes(&mut still, 220);
    assert_ne!(first[..180], still[..180]);
    assert_eq!(first.last(), still.last());
}

#[test]
fn a_script_asks_for_the_clip_and_the_bones() {
    let mut game = of("
        function Main:start()
            begin()
            assert(game.animation(me) == nil and game.bone_pose(me, 'tail') == nil)
            game.play_animation(me, 'walk', true, 1, 0)
            game.play_animation(me, 'reload', false, 1, 0, 'spine')
            game.add_animation(me, 'shoot')
        end
        function Main:tick()
            step += 1
            if step ~= 13 then return end
            local clip, time, length = game.animation(me)
            assert(clip == 'walk' and math.abs(time - 0.2) < 1e-5 and math.abs(length - 1) < 1e-5)
            assert(select('#', game.animation(me, 'lower')) == 3)
            assert(game.animation(me, 'upper') == 'reload' and game.animation(me, 'added') == 'shoot')
            local at, rotation = game.bone_pose(me, 'weapon')
            assert(at.y > 0.9 and at.y < 1.6 and vector.magnitude(at) < 2)
            -- As `pose` has it: he is moved and turned, and the bone with him.
            assert(game.place(me, vector.create(5, 1, 2), vector.create(90, 0, 0)))
            local there, turned = game.bone_pose(me, 'weapon')
            local wanted = vector.create(5 + at.z, 1 + at.y, 2 - at.x)
            assert(vector.magnitude(there - wanted) < 1e-4, `{there}, not {wanted}`)
            assert(math.abs((turned.x - rotation.x) % 360 - 90) < 0.01, `{turned}, {rotation}`)
            assert(game.bone_pose(game.spawn('models/crate.glb', vector.zero), 'weapon') == nil)
        end");
    game.steps(13);
    fine(&game);
}

/// The end of a clip comes in the step in which a game in Rust hears of it: `reload` is 3 s.
#[test]
fn the_end_of_a_clip_is_told_once_with_its_layer() {
    let mut game = of("
        local seen = {}
        function Main:start()
            begin()
            game.play_animation(me, 'death', false)
            game.play_animation(me, 'reload', false, 1, 0.15, 'spine')
            game.add_animation(me, 'shoot')
            game.start_timer(3, 'both')
        end
        function Main:timer() table.insert(seen, 'timer') end
        function Main:animation_done(object, layer)
            assert(object == me)
            table.insert(seen, `{layer} {step}`)
        end
        function Main:tick() step += 1 end
        function Main:ui()
            ui.panel('top', function() for _, line in seen do ui.text(line) end end)
        end");
    game.steps(300);
    fine(&game);
    let wanted = ["added 20", "lower 84", "timer", "upper 180"];
    assert_eq!(shown(&game), wanted);
}

/// What is wrong stops the script with the place and with what there is.
#[test]
fn a_mistake_is_told_with_its_line_and_what_there_is() {
    let clips = "only: idle, walk, run, aim, shoot, reload, death";
    for (call, wanted) in [
        (
            "game.play_animation(me, 'swim')",
            vec![
                "game.play_animation: playing \"swim\"",
                SOLDIER,
                "no clip \"swim\"",
                clips,
            ],
        ),
        (
            "game.play_animation(me, 'walk', true, 1, 0, nil, 'swim', 0.5)",
            vec!["no clip \"swim\"", clips],
        ),
        (
            "game.play_animation(me, 'aim', true, 1, 0, 'tail')",
            // The last of all: nothing is cut off.
            vec!["no bone \"tail\"", "only: root, hips, spine", "toe.R"],
        ),
        (
            "game.play_animation(me, 'run', true, 5)",
            vec!["the speed must be from -4 to 4"],
        ),
        (
            "game.play_animation(me, 'run', true, 1, -1)",
            vec!["the fade must be 0 seconds or more"],
        ),
        (
            "game.play_animation(me, 'run', 2)",
            vec!["game.play_animation: `looped` must be of kind boolean, not number"],
        ),
        (
            "game.play_animation(me, 'walk', true, 1, 0, nil, 'run')",
            vec!["game.play_animation: `blend` needs a `weight` from 0 to 1"],
        ),
        (
            "game.play_animation(me, 'walk', true, 1, 0, nil, nil, 0.5)",
            vec!["game.play_animation: `weight` needs the name of a second loop, `blend`"],
        ),
        (
            "game.play_animation(me, 'walk', true, 1, 0, nil, 'run', 1.5)",
            vec!["the weight must be from 0 to 1"],
        ),
        (
            "game.play_animation(me, 'walk', false, 1, 0, nil, 'run', 0.5)",
            vec!["only loops can be mixed"],
        ),
        (
            "game.play_animation(game.spawn('models/crate.glb', vector.zero), 'run')",
            vec!["models/crate.glb has no bones"],
        ),
        (
            "game.add_animation(me, 'swim')",
            vec!["game.add_animation: playing \"swim\"", clips],
        ),
        (
            "game.add_animation(me, 'shoot', false, 1, 0, nil, 2)",
            vec!["the weight must be from 0 to 1"],
        ),
        (
            "game.stop_animation(me, 'top')",
            vec!["game.stop_animation: `layer` must be \"lower\", \"upper\" or \"added\""],
        ),
        (
            "game.animation(me, 'Upper')",
            vec!["game.animation: `layer` must be \"lower\", \"upper\" or \"added\""],
        ),
        (
            "game.attach(me, 'tail', 'models/rifle_parts.glb')",
            vec!["game.attach: attaching", "no bone \"tail\"", "toe.R"],
        ),
        (
            "game.attach(me, 'weapon', 'models/rifle_parts.glb', 'stock')",
            vec!["no part \"stock\"", "only: ", "rifle", "magazine"],
        ),
        (
            "game.attach(me, 'weapon', 'models/none.glb')",
            vec!["game.attach: attaching \"models/none.glb\": "],
        ),
        (
            "game.attach(me, 'weapon', '../Cargo.toml')",
            vec!["game.attach: attaching \"../Cargo.toml\": "],
        ),
    ] {
        let mut game = of(&format!(
            "function Main:start() begin() end\nfunction Main:tick()\n{call}\nend"
        ));
        game.steps(3);
        let error = game.game().stopped().unwrap_or("it still runs");
        assert!(error.starts_with("main.luau:7: "), "{call}: {error}");
        for part in wanted {
            assert!(error.contains(part), "{call}: {error}");
        }
    }
}

/// `ui` can ask what plays, but each command is refused.
#[test]
fn ui_cannot_change_what_plays() {
    for command in [
        "game.play_animation(me, 'run')",
        "game.add_animation(me, 'shoot')",
        "game.stop_animation(me)",
        "game.attach(me, 'weapon', 'models/rifle_parts.glb')",
        "game.detach(me, 'weapon')",
    ] {
        let mut game = of(&format!(
            "function Main:start() begin() game.play_animation(me, 'walk') end
            function Main:ui()
                local done, why = pcall(function() {command} end)
                assert(not done and game.animation(me) == 'walk' and game.bone_pose(me, 'head'))
                ui.panel('top', function() ui.text(why) end)
            end"
        ));
        game.steps(2);
        fine(&game);
        let lines = shown(&game);
        assert!(lines[0].contains("`ui` only shows the game"), "{lines:?}");
    }
}

#[test]
fn things_in_the_hand_change_nothing_but_the_picture() {
    let body = |tick: &str| {
        format!(
            "function Main:start() begin() game.play_animation(me, 'reload') end
            function Main:tick() {tick} end"
        )
    };
    let mut armed = of(&body(&format!(
        "step += 1
        if step < 9 then
            game.attach(me, 'weapon', '{RIFLE}', 'rifle')
            game.attach(me, 'magazine', '{RIFLE}', 'magazine')
            game.attach(me, 'hand.L', 'models/crate.glb')
        elseif step == 9 then
            assert(#game.objects() == 1)
            assert(game.detach(me, 'weapon') and not game.detach(me, 'weapon'))
            assert(not game.detach(me, 'tail') and not game.detach(me, 'head'))
        end"
    )));
    let got = hashes(&mut armed, 20);
    fine(&armed);
    assert_eq!(got, hashes(&mut of(&body("")), 20));
}

/// The sample: he shoots three times and reloads while he goes, again and again.
#[test]
fn the_sample_walks_and_reloads() {
    let sample = || {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/scripts/soldier.luau");
        let text = std::fs::read_to_string(folder).expect("a sample");
        let game = ScriptGame::with_text("soldier.luau", &text).level("gate");
        program().headless(game).expect("it loads")
    };
    let mut game = sample();
    let (mut lines, mut first) = (Vec::new(), Vec::new());
    for _ in 0..600 {
        first.extend(hashes(&mut game, 1));
        let now = shown(&game).join(" ");
        if lines.last() != Some(&now) {
            lines.push(now);
        }
    }
    fine(&game);
    let once = [
        "3 rounds aim",
        "2 rounds aim",
        "1 rounds aim",
        "0 rounds aim",
        "0 rounds reload",
    ];
    assert_eq!(lines[..5], once);
    assert_eq!(lines[5..10], once);
    assert_eq!(hashes(&mut sample(), 600), first);
}

/// A folder of scripts that is gone after the test.
struct Scripts(PathBuf);

impl Scripts {
    fn new(test: &str) -> Self {
        let name = format!("arngine-animation-{}-{test}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        Self(folder)
    }

    fn write(&self, text: &str) {
        std::fs::write(self.0.join("main.luau"), text).expect("written");
    }
}

impl Drop for Scripts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A script that reloads; `word` is what differs after a save.
fn reloading(word: &str, tick: &str) -> String {
    format!(
        "local Main = {{}}
        function Main:start()
            local me = game.spawn('{SOLDIER}', vector.zero)
            self.state.me, self.state.busy = me, true
            game.play_animation(me, 'walk')
            game.play_animation(me, 'reload', false, 1, 0.15, 'spine')
        end
        function Main:animation_done(object, layer)
            if object == self.state.me and layer == 'upper' then self.state.busy = false end
        end
        function Main:tick() {tick} end
        function Main:ui()
            local clip, time = game.animation(self.state.me, 'upper')
            ui.panel('top', function()
                ui.text(`{word} {{self.state.busy}} {{clip}} {{math.round((time or 0) * 60)}}`)
            end)
        end
        return Main"
    )
}

#[test]
fn a_saved_script_does_not_stop_the_clip() {
    let scripts = Scripts::new("saved");
    scripts.write(&reloading("old", ""));
    let play = || {
        let game = ScriptGame::open(&scripts.0);
        program().headless(game).expect("it loads")
    };
    let mut game = play();
    game.steps(100);
    assert_eq!(shown(&game), ["old true reload 99"]);
    scripts.write(&reloading("new", ""));
    game.files_changed(&[]);
    game.steps(1);
    assert_eq!(shown(&game), ["new true reload 100"]);
    game.steps(81);
    fine(&game);
    assert!(
        shown(&game)[0].starts_with("new false"),
        "{:?}",
        shown(&game)
    );

    // The clip ends while the script is stopped. It hears of it when it is repaired, or it
    // would wait for ever.
    scripts.write(&reloading(
        "old",
        "if game.pressed('again') then missing() end",
    ));
    let mut game = play();
    game.steps(100);
    assert!(game.hold(PlayerId::FIRST, "again", true));
    game.steps(1);
    game.hold(PlayerId::FIRST, "again", false);
    assert!(game.game().stopped().is_some());
    game.steps(120);
    scripts.write(&reloading("new", ""));
    game.files_changed(&[]);
    game.steps(1);
    fine(&game);
    assert!(
        shown(&game)[0].starts_with("new false"),
        "{:?}",
        shown(&game)
    );
}
