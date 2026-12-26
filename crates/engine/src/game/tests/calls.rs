//! The list of what a script can call: every row is called, and every method of the
//! contexts of a game has a row or a reason.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::*;
use crate::game::calls::{Call, CallValue, RUST_ONLY, Run, Shown, Sort, calls};
use crate::game::window::show;
use crate::screen_look::ScreenEffect;

/// Calls rows as a script would and keeps the names of those that were called.
#[derive(Default)]
struct Caller {
    called: RefCell<BTreeSet<&'static str>>,
    panels: Vec<(Place, Vec<Shown>)>,
    steps: u32,
}

fn find(name: &str) -> &'static Call {
    let found = calls().find(|call| call.name == name);
    found.unwrap_or_else(|| panic!("no row {name}"))
}

impl Caller {
    fn call(&self, cx: &mut Tick, name: &str, args: &[CallValue]) -> CallValue {
        let call = find(name);
        self.called.borrow_mut().insert(call.name);
        let result = call.call(cx, args);
        let value = result.unwrap_or_else(|error| panic!("{error}"));
        // As many results as the row says.
        match &value {
            CallValue::Several(values) => assert_eq!(values.len(), call.gives.len(), "{name}"),
            CallValue::Nothing => {}
            _ => assert_eq!(call.gives.len(), 1, "{name}"),
        }
        value
    }
}

fn text(text: &str) -> CallValue {
    CallValue::Text(text.to_string())
}

fn number(number: f64) -> CallValue {
    CallValue::Number(number)
}

fn vector(x: f32, y: f32, z: f32) -> CallValue {
    CallValue::Vector(Vec3::new(x, y, z))
}

const YES: CallValue = CallValue::Bool(true);
const NO: CallValue = CallValue::Bool(false);

fn several(value: CallValue) -> Vec<CallValue> {
    match value {
        CallValue::Several(values) => values,
        other => panic!("{other:?}"),
    }
}

impl Caller {
    fn first_step(&mut self, cx: &mut Tick) {
        let wall = self.call(cx, "object", &[text("wall 2")]);
        assert!(matches!(wall, CallValue::Id(Sort::Object, _)), "{wall:?}");
        assert_eq!(
            self.call(cx, "object", &[text("no such")]),
            CallValue::Nothing
        );
        let CallValue::List(objects) = self.call(cx, "objects", &[]) else {
            panic!("a list");
        };
        assert!(objects.contains(&wall));
        let zone = self.call(cx, "zone", &[text("goal")]);
        let one = std::slice::from_ref(&wall);
        assert_eq!(self.call(cx, "name", one), text("wall 2"));
        assert_eq!(self.call(cx, "kind", one), text("wall"));
        assert_eq!(self.call(cx, "model_of", one), CallValue::Nothing);
        assert_eq!(self.call(cx, "is_movable", one), NO);
        assert_eq!(self.call(cx, "velocity", one), CallValue::Nothing);
        let inside = [zone.clone(), wall.clone()];
        assert_eq!(self.call(cx, "is_inside", &inside), NO);

        let ray = [vector(9.0, 8.0, 0.0), vector(0.0, -1.0, 0.0), number(20.0)];
        let hit = several(self.call(cx, "ray", &ray));
        assert_eq!(hit[3], wall);
        let mut past = ray.to_vec();
        past.push(wall.clone());
        // Down to the ground, which has no id.
        assert_eq!(several(self.call(cx, "ray", &past))[3], CallValue::Nothing);

        let crate_file = text("models/crate.glb");
        let spawned = self.call(
            cx,
            "spawn",
            &[
                crate_file,
                vector(0.0, 5.0, 8.0),
                YES,
                number(1.0),
                text("hull"),
            ],
        );
        let one = std::slice::from_ref(&spawned);
        assert_eq!(self.call(cx, "is_movable", one), YES);
        let turned = [
            spawned.clone(),
            vector(2.0, 6.0, 8.0),
            vector(90.0, 0.0, 0.0),
        ];
        assert_eq!(self.call(cx, "place", &turned), YES);
        let pose = several(self.call(cx, "pose", one));
        assert_eq!(pose[0], vector(2.0, 6.0, 8.0));
        let CallValue::Vector(degrees) = pose[1] else {
            panic!("a vector");
        };
        assert!(
            degrees.abs_diff_eq(Vec3::new(90.0, 0.0, 0.0), 1e-3),
            "{degrees}"
        );
        // Without a rotation it stays turned.
        let moved = [spawned.clone(), vector(2.0, 7.0, 8.0)];
        assert_eq!(self.call(cx, "place", &moved), YES);
        assert_eq!(several(self.call(cx, "pose", one))[1], pose[1]);
        let push = [spawned.clone(), vector(1.0, 0.0, 0.0)];
        assert_eq!(self.call(cx, "apply_impulse", &push), YES);
        let push = [
            spawned.clone(),
            vector(1.0, 0.0, 0.0),
            vector(2.0, 7.0, 8.0),
        ];
        assert_eq!(self.call(cx, "apply_impulse_at", &push), YES);
        for seen in ["picture", "shadow", "both"] {
            let args = [spawned.clone(), text(seen)];
            assert_eq!(self.call(cx, "set_seen_in", &args), YES);
        }
        // Only a still one can be let through.
        assert_eq!(self.call(cx, "set_solid", &[spawned.clone(), NO]), NO);
        assert_eq!(several(self.call(cx, "velocity", one)).len(), 2);
        self.call(cx, "follow", one);
        let ahead = self.call(cx, "direction", &[number(-90.0), number(0.0)]);
        let CallValue::Vector(ahead) = ahead else {
            panic!("a vector");
        };
        assert!(ahead.distance(Vec3::Z) < 1e-5, "{ahead}");
        let view = [
            vector(0.0, 2.0, 0.0),
            vector(5.0, 0.0, 0.0),
            number(75.0),
            number(-4.0),
        ];
        for (count, fov, roll) in [(2, 60.0, 0.0), (3, 75.0, 0.0), (4, 75.0, -4.0)] {
            self.call(cx, "set_camera", &view[..count]);
            let camera = cx.state.camera.expect("it was set");
            assert_eq!(camera.eye, Vec3::Y * 2.0);
            assert_eq!((camera.fov, camera.roll), (fov, roll));
        }
        assert_eq!(self.call(cx, "remove", one), YES);
        assert_eq!(self.call(cx, "remove", one), NO);
        assert_eq!(self.call(cx, "place", &moved[..2]), NO);

        let one = [self.call(
            cx,
            "spawn_character",
            &[vector(3.0, 0.0, 9.0), number(90.0)],
        )];
        assert_eq!(self.call(cx, "kind", &one), text("character"));
        assert_eq!(self.call(cx, "on_ground", &one), NO);
        assert_eq!(self.call(cx, "jump", &one), NO);
        assert_eq!(self.call(cx, "turn", &[one[0].clone(), number(45.0)]), YES);
        let there = [one[0].clone(), vector(1.0, 0.0, 0.0)];
        assert_eq!(self.call(cx, "walk", &there), YES);
        assert_eq!(self.call(cx, "remove", &one), YES);
        assert_eq!(self.call(cx, "walk", &there), NO);

        self.animations(cx);

        assert_eq!(self.call(cx, "down", &[text("go")]), NO);
        assert_eq!(self.call(cx, "pressed", &[text("jump"), number(2.0)]), NO);
        assert_eq!(
            self.call(cx, "axis", &[text("go"), text("jump")]),
            number(0.0)
        );
        let still = [number(0.0), number(0.0)];
        assert_eq!(several(self.call(cx, "look", &[])), still);
        assert_eq!(several(self.call(cx, "look", &[number(4.0)])), still);
        assert_eq!(self.call(cx, "mouse_captured", &[]), NO);
        self.call(cx, "capture_mouse", &[YES]);
        assert_eq!(self.call(cx, "mouse_captured", &[]), YES);
        self.call(cx, "show_crosshair", &[YES]);
        assert!(cx.state.look.is_plain());
        for effect in ScreenEffect::ALL {
            let strength = [text(effect.name()), number(0.25)];
            self.call(cx, "set_screen_effect", &strength);
            assert_eq!(cx.state.look.strength(effect), 0.25);
        }
        assert_eq!(self.call(cx, "time", &[]), number(0.0));
        let timer = self.call(cx, "start_timer", &[number(2.0), text("over")]);
        let one = std::slice::from_ref(&timer);
        assert_eq!(self.call(cx, "time_left", one), number(2.0));
        self.call(cx, "stop_timer", one);
        assert_eq!(self.call(cx, "time_left", one), number(0.0));
        let CallValue::Number(chance) = self.call(cx, "random", &[]) else {
            panic!("a number");
        };
        assert!((0.0..1.0).contains(&chance));

        for (key, value) in [("a", YES), ("b", number(2.5)), ("c", text("x"))] {
            self.call(cx, "save", &[text(key), value.clone()]);
            assert_eq!(self.call(cx, "saved", &[text(key)]), value);
        }
        self.call(cx, "forget_saved", &[text("a")]);
        assert_eq!(self.call(cx, "saved", &[text("a")]), CallValue::Nothing);
        self.call(cx, "write_save", &[]);

        let sound = self.call(cx, "sound", &[text("impact_light.wav")]);
        assert_eq!(self.call(cx, "sound", &[text("impact_light.wav")]), sound);
        assert_ne!(self.call(cx, "sound", &[text("impact_heavy.wav")]), sound);
        self.call(cx, "play", std::slice::from_ref(&sound));
        let all = [
            sound.clone(),
            number(0.5),
            number(2.0),
            vector(0.0, 0.0, 0.0),
        ];
        self.call(cx, "play", &all);
        self.call(cx, "play_at", &[sound, vector(1.0, 0.0, 0.0)]);

        self.call(cx, "emit", &[text("sparks"), vector(0.0, 1.0, 0.0)]);
        let emitter = self.call(
            cx,
            "start_emitter",
            &[text("dust"), vector(0.0, 1.0, 0.0), number(5.0), wall],
        );
        self.call(cx, "stop_emitter", &[emitter]);
        self.call(cx, "set_effects", &[YES]);
        self.call(cx, "set_effect", &[text("dust"), NO]);

        assert_eq!(self.call(cx, "paused", &[]), NO);
        self.panels = self.build_panels();
    }

    fn animations(&self, cx: &mut Tick) {
        let file = text("models/soldier_rigged.glb");
        let me = self.call(cx, "spawn", &[file, vector(-9.0, 0.0, 9.0)]);
        let with = |args: &[CallValue]| [std::slice::from_ref(&me), args].concat();
        let none = CallValue::Nothing;
        assert_eq!(self.call(cx, "animation", &with(&[])), none);
        self.call(cx, "play_animation", &with(&[text("walk")]));
        let reload = [text("reload"), NO, number(2.0), number(0.0), text("spine")];
        self.call(cx, "play_animation", &with(&reload));
        self.call(cx, "add_animation", &with(&[text("shoot")]));
        for (layer, clip, length) in [
            ("lower", "walk", 1.0),
            ("upper", "reload", 3.0),
            ("added", "shoot", 1.0 / 3.0),
        ] {
            let now = several(self.call(cx, "animation", &with(&[text(layer)])));
            assert_eq!(now[..2], [text(clip), number(0.0)]);
            let CallValue::Number(found) = now[2] else {
                panic!("a number");
            };
            assert!((found - length).abs() < 1e-5, "{clip}: {found}");
        }
        let hand = several(self.call(cx, "bone_pose", &with(&[text("weapon")])));
        assert!(matches!(
            hand[..],
            [CallValue::Vector(_), CallValue::Vector(_)]
        ));
        assert_eq!(self.call(cx, "bone_pose", &with(&[text("tail")])), none);
        assert_eq!(self.call(cx, "stop_animation", &with(&[])), YES);
        assert_eq!(self.call(cx, "stop_animation", &with(&[])), NO);
        let fade = [text("upper"), number(-1.0)];
        assert_eq!(self.call(cx, "stop_animation", &with(&fade)), NO);
        let rifle = [
            text("weapon"),
            text("models/rifle_parts.glb"),
            text("rifle"),
        ];
        self.call(cx, "attach", &with(&rifle));
        assert_eq!(self.call(cx, "detach", &with(&rifle[..1])), YES);
        assert_eq!(self.call(cx, "detach", &with(&rifle[..1])), NO);
        assert_eq!(self.call(cx, "remove", &with(&[])), YES);
    }

    /// What `ui` of a script would have left.
    fn build_panels(&self) -> Vec<(Place, Vec<Shown>)> {
        let panel = find("panel");
        self.called.borrow_mut().insert(panel.name);
        let place = panel.place(&[text("top")]).expect("a place");
        let shown = [
            ("title", vec![text("Score")]),
            ("text", vec![text("12 left")]),
            ("bar", vec![number(0.5)]),
            ("button", vec![text("jump"), text("Again")]),
        ];
        let items = shown.map(|(name, args)| {
            let call = find(name);
            self.called.borrow_mut().insert(call.name);
            call.shown(&args).expect("it shows")
        });
        vec![(place, items.into())]
    }
}

impl Game for Caller {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("track")
    }

    fn tick(&mut self, cx: &mut Tick) {
        match self.steps {
            0 => self.first_step(cx),
            1 => {
                self.call(cx, "pause", &[YES]);
            }
            _ => {}
        }
        self.steps += 1;
    }

    fn paused_tick(&mut self, cx: &mut Tick) {
        match self.steps {
            2 => {
                assert_eq!(self.call(cx, "paused", &[]), YES);
                self.call(cx, "change_level", &[text("far")]);
            }
            3 => {
                self.call(cx, "restart_level", &[]);
            }
            _ => {
                self.call(cx, "quit", &[]);
            }
        }
        self.steps += 1;
    }

    fn start(&mut self, cx: &mut Tick) {
        // A level that has been changed or restarted is not paused; stay where the script
        // of the test is.
        if self.steps > 0 {
            cx.pause(true);
        }
    }

    fn ui(&self, cx: &mut Ui) {
        for (place, items) in &self.panels {
            cx.panel(*place, |panel| {
                items.iter().for_each(|item| item.show(panel));
            });
        }
    }
}

fn caller_program() -> Program {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    program().assets(assets)
}

#[test]
fn every_row_is_called() {
    let mut game = caller_program()
        .headless(Caller::default())
        .expect("it loads");
    game.steps(5);
    assert!(game.quit_requested());
    let all: BTreeSet<_> = calls().map(|call| call.name).collect();
    assert_eq!(all.len(), calls().count(), "two rows of one name");
    let called = game.game().called.borrow().clone();
    let missing: Vec<_> = all.difference(&called).collect();
    assert!(missing.is_empty(), "not called: {missing:?}");

    // What the rows of a panel show is on the screen.
    let context = egui::Context::default();
    let mut texts = Vec::new();
    for _ in 0..2 {
        let run = &game.run;
        let mut clicked = 0;
        let mut output = context.run_ui(egui::RawInput::default(), |root| {
            show(&run.game, &run.app, &run.state, root, &mut clicked);
        });
        output.textures_delta.clear();
        texts.clear();
        for shape in &output.shapes {
            collect_texts(&shape.shape, &mut texts);
        }
    }
    for wanted in ["Score", "12 left", "Again"] {
        assert!(texts.iter().any(|(text, _)| text == wanted), "{texts:?}");
    }
}

/// Calls rows with what they do not take.
struct Wrong;

impl Game for Wrong {
    fn start(&mut self, cx: &mut Tick) {
        let timer = CallValue::Id(Sort::Timer, 0);
        for (name, args, expected) in [
            (
                "remove",
                vec![timer],
                "game.remove: `object` must be of kind object, not timer",
            ),
            ("time", vec![YES], "game.time: takes 0 arguments, not 1"),
            (
                "pause",
                vec![],
                "game.pause: `paused` must be of kind boolean, not nothing",
            ),
            (
                "pressed",
                vec![text("go"), number(0.0)],
                "game.pressed: `player` must be 1, 2, 3 or 4",
            ),
            (
                "set_camera",
                vec![vector(1.0, 0.0, 0.0), vector(1.0, 0.0, 0.0)],
                "game.set_camera: the camera must look at another place than its own",
            ),
            (
                "set_camera",
                vec![vector(1.0, 0.0, 0.0), vector(0.0, 0.0, 0.0), number(179.0)],
                "game.set_camera: the field of view must be from 5 to 120 degrees",
            ),
            (
                "set_screen_effect",
                vec![text("grain"), number(1.5)],
                "game.set_screen_effect: the strength of \"grain\" must be from 0 to 1",
            ),
            (
                "set_screen_effect",
                vec![text("contrast"), number(-2.0)],
                "game.set_screen_effect: the strength of \"contrast\" must be from -1 to 1",
            ),
            (
                "set_screen_effect",
                vec![text("bloom"), number(1.0)],
                "game.set_screen_effect: `effect` must be one of \"wide_lens\", \"vignette\", \
                 \"grain\", \"fringe\", \"exposure\", \"contrast\", \"desaturate\", \"smear\"",
            ),
            ("text", vec![text("x")], "ui.text: is for `ui` only"),
        ] {
            let error = find(name).call(cx, &args).expect_err(name);
            assert_eq!(error.to_string(), expected);
        }
        for file in [
            "../sounds/impact_light.wav",
            "C:/a.wav",
            "/a.wav",
            "a\\b.wav",
            "horn.mp3",
            "",
        ] {
            let error = find("sound").call(cx, &[text(file)]).expect_err(file);
            assert!(error.to_string().starts_with("game.sound: "), "{error}");
        }
        // A command is no question.
        assert!(find("quit").ask(cx, &[]).is_err());
        assert!(matches!(find("quit").run, Run::Do(_)));
    }
}

#[test]
fn what_a_call_does_not_take_is_an_error_with_its_name() {
    let game = program().headless(Wrong).expect("it loads");
    assert!(!game.quit_requested());
}

/// The first numbers of `Tick::random` after a start.
#[derive(Default)]
struct Chance {
    drawn: Vec<f32>,
}

impl Game for Chance {
    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "jump") {
            cx.restart_level();
        } else {
            self.drawn.push(cx.random());
        }
    }
}

#[test]
fn chance_begins_again_with_the_level_and_is_no_part_of_the_hash() {
    let mut game = program().headless(Chance::default()).expect("it loads");
    game.steps(3);
    assert!(game.hold(PlayerId::FIRST, "jump", true));
    game.steps(1);
    game.steps(3);
    let drawn = game.game().drawn.clone();
    assert_eq!(drawn[..3], drawn[3..]);
    assert!(drawn[0] != drawn[1] && drawn.iter().all(|n| (0.0..1.0).contains(n)));
    let mut plain = program().headless(Notes::default()).expect("it loads");
    plain.steps(3);
    let mut drawing = program().headless(Chance::default()).expect("it loads");
    drawing.steps(3);
    assert_eq!(drawing.state_hash(), plain.state_hash());
}

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("a folder of the engine") {
        let path = entry.expect("readable").path();
        if path.is_dir() {
            sources(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn every_method_of_a_game_has_a_row_or_a_reason() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // Methods of the contexts are in these two files only, so that all are seen here.
    let holders = [src.join("game/context.rs"), src.join("game/ui.rs")];
    let mut methods = BTreeSet::new();
    for path in &holders {
        let source = std::fs::read_to_string(path).expect("a source");
        for line in source.lines() {
            if let Some(rest) = line.trim_start().strip_prefix("pub fn ") {
                let end = rest.find(['(', '<']).expect("a function");
                methods.insert(rest[..end].to_string());
            }
        }
    }
    assert!(methods.len() > 40, "only {methods:?}");
    let mut all = Vec::new();
    sources(&src, &mut all);
    for path in all.iter().filter(|path| !holders.contains(path)) {
        let source = std::fs::read_to_string(path).expect("a source");
        for line in source.lines().filter(|line| line.starts_with("impl")) {
            let adds = ["Setup<", "Tick<", "Ui<", "Panel<"].iter().any(|context| {
                let own = line.strip_prefix("impl ");
                own.is_some_and(|rest| rest.starts_with(context))
                    || line.starts_with(&format!("impl<'a> {context}"))
            });
            assert!(!adds, "methods of a context in {}", path.display());
        }
    }
    let rows: BTreeSet<_> = calls().map(|call| call.name.to_string()).collect();
    let reasons: BTreeSet<_> = RUST_ONLY.iter().map(|(name, _)| name.to_string()).collect();
    let without: Vec<_> = methods
        .iter()
        .filter(|name| !rows.contains(*name) && !reasons.contains(*name))
        .collect();
    assert!(without.is_empty(), "no row and no reason: {without:?}");
    let gone: Vec<_> = rows
        .union(&reasons)
        .filter(|n| !methods.contains(*n))
        .collect();
    assert!(gone.is_empty(), "no such method: {gone:?}");
    assert!(rows.is_disjoint(&reasons));
}
