//! The sample project `examples/shooter`, played without a window.

use engine::{Camera, Headless, PlayerId, ScreenEffect};
use script::ScriptGame;

use super::program;
use super::tests::{assets, sample_of, shown};

const ME: PlayerId = PlayerId::FIRST;

/// A spawn point 3 m straight ahead of where the player begins.
const AHEAD: &str = "vector.create(-14.81, 0.1, 13.95)";

/// The sample with other numbers at the top: each is the name of a number and its new value.
fn play(numbers: &[(&str, &str)]) -> Headless<ScriptGame> {
    play_with(numbers, "")
}

/// Also with `more` script before the end, which may replace what the sample's `Main` does.
fn play_with(numbers: &[(&str, &str)], more: &str) -> Headless<ScriptGame> {
    let project = sample_of("shooter");
    let text = std::fs::read_to_string(project.scripts().join("main.luau")).expect("the script");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for (name, value) in numbers {
        let start = format!("local {name} = ");
        let line = lines.iter_mut().find(|line| line.starts_with(&start));
        *line.expect(name) = format!("{start}{value}");
    }
    let text = lines.join("\n");
    let end = text.rfind("return Main").expect("the end");
    let text = format!("{}{more}\nreturn Main\n", &text[..end]);
    let game = ScriptGame::with_text("main.luau", &text).level("arena");
    let program = program(&project).assets(assets());
    let mut game = program.headless(game).expect("it loads");
    assert_eq!(game.game().stopped(), None);
    game.steps(1);
    game
}

/// One raider who stands in front of the player and hits nothing.
fn range(wins_after: &str) -> Headless<ScriptGame> {
    let spawns = format!("{{ {AHEAD} }}");
    play(&[
        ("SENSITIVITY", "1"),
        ("SPAWNS", &spawns),
        ("SPAWN_AWAY", "0"),
        ("ENEMY_SPEED", "0"),
        ("ACCURACY", "0"),
        ("AT_ONCE", "1"),
        ("ENEMIES_TO_WIN", wins_after),
    ])
}

fn sees(game: &Headless<ScriptGame>, text: &str) -> bool {
    shown(game).contains(&text)
}

/// Holds an action for so many steps.
fn hold(game: &mut Headless<ScriptGame>, action: &str, steps: u32) {
    assert!(game.hold(ME, action, true), "{action}");
    game.steps(steps);
    game.hold(ME, action, false);
    assert_eq!(game.game().stopped(), None);
}

/// Waits until the first raider has come.
fn arrived(game: &mut Headless<ScriptGame>) {
    game.steps(90);
    assert_eq!(game.game().stopped(), None);
}

#[test]
fn a_shot_in_the_head_fells_a_raider_and_three_in_the_body_do() {
    let mut head = range("10");
    arrived(&mut head);
    hold(&mut head, "fire", 1);
    assert!(sees(&head, "Score: 100"), "{:?}", shown(&head));
    assert!(sees(&head, "Ammo: 29 / 30"), "{:?}", shown(&head));
    assert!(sees(&head, "Raiders left: 9"));

    let mut body = range("10");
    arrived(&mut body);
    body.look(ME, 0.0, -10.0);
    for shot in 0..3 {
        assert!(sees(&body, "Score: 0"), "{shot}: {:?}", shown(&body));
        hold(&mut body, "fire", 1);
        body.steps(10);
    }
    assert!(sees(&body, "Score: 100"), "{:?}", shown(&body));
}

/// The hands are farther out than a character's body is wide.
#[test]
fn what_is_seen_of_a_raider_can_be_hit_and_beside_him_is_nothing() {
    let mut game = range("10");
    arrived(&mut game);
    game.look(ME, 8.5, -15.0);
    hold(&mut game, "fire", 1);
    assert!(sees(&game, "Hit"), "{:?}", shown(&game));
    game.steps(30);
    game.look(ME, 6.0, 0.0);
    hold(&mut game, "fire", 1);
    assert!(!sees(&game, "Hit"), "{:?}", shown(&game));
    assert!(sees(&game, "Ammo: 28 / 30"));
}

/// Shows the clips of the first raider, and of the first who has fallen.
const CLIPS: &str = r#"
local ui_of_sample = Main.ui
function Main:ui()
    ui_of_sample(self)
    local enemy, corpse = self.state.enemies[1], self.state.corpses[1]
    ui.panel("bottom", function()
        if enemy then
            local lower, upper = game.animation(enemy.body), game.animation(enemy.body, "upper")
            ui.text(`raider: {lower or "-"} {upper or "-"}`)
        end
        ui.text(if corpse then `fallen: {game.animation(corpse.object) or "-"}` else "none fallen")
    end)
end
"#;

#[test]
fn a_raider_walks_aims_and_falls_and_is_gone_after_a_while() {
    let spawns = format!("{{ {AHEAD} }}");
    let mut game = play_with(
        &[
            ("SPAWNS", &spawns),
            ("SPAWN_AWAY", "0"),
            ("ACCURACY", "0"),
            ("AT_ONCE", "1"),
            ("KEEP_DISTANCE", "1"),
            ("SPAWN_DELAY", "60"),
        ],
        CLIPS,
    );
    game.steps(75);
    assert!(sees(&game, "raider: walk aim"), "{:?}", shown(&game));
    game.steps(120);
    assert!(sees(&game, "raider: idle aim"), "{:?}", shown(&game));
    // Up to his head, which is near by now.
    game.look(ME, 0.0, -1.0);
    hold(&mut game, "fire", 30);
    assert!(sees(&game, "fallen: death"), "{:?}", shown(&game));
    assert!(sees(&game, "Score: 100"), "{:?}", shown(&game));
    game.steps(240);
    assert!(sees(&game, "none fallen"), "{:?}", shown(&game));
    assert_eq!(game.game().stopped(), None);
}

#[test]
fn the_magazine_empties_and_a_new_one_takes_its_time() {
    let mut game = range("10");
    // Up at the sky.
    game.look(ME, 0.0, 60.0);
    hold(&mut game, "fire", 60);
    let fired = shown(&game).into_iter().find(|t| t.starts_with("Ammo"));
    // A shot every 0.12 s, which is every 7 steps.
    assert_eq!(fired, Some("Ammo: 21 / 30"));
    hold(&mut game, "reload", 1);
    game.steps(60);
    assert!(sees(&game, "Reloading..."), "{:?}", shown(&game));
    hold(&mut game, "fire", 20);
    assert!(sees(&game, "Ammo: 21 / 30"), "{:?}", shown(&game));
    game.steps(20);
    assert!(sees(&game, "Ammo: 30 / 30"), "{:?}", shown(&game));
    // The last shot, and the next pull of the trigger reloads by itself.
    hold(&mut game, "fire", 29 * 7 + 1);
    assert!(sees(&game, "Ammo: 0 / 30"), "{:?}", shown(&game));
    assert!(sees(&game, "Empty: press R"));
    hold(&mut game, "fire", 10);
    assert!(sees(&game, "Reloading..."));
    game.steps(120);
    assert!(sees(&game, "Ammo: 30 / 30"));
}

/// Looks, walks, shoots and reloads; the hash after each step.
fn round(game: &mut Headless<ScriptGame>) -> Vec<u64> {
    let mut hashes = Vec::new();
    for step in 0..600 {
        game.look(ME, if step % 120 < 60 { 0.2 } else { -0.2 }, 0.0);
        game.hold(ME, "forward", step % 200 < 20);
        game.hold(ME, "fire", step % 90 < 30);
        game.hold(ME, "reload", step == 300);
        game.steps(1);
        hashes.push(game.state_hash());
    }
    for action in ["forward", "fire", "reload"] {
        game.hold(ME, action, false);
    }
    assert_eq!(game.game().stopped(), None);
    hashes
}

#[test]
fn the_same_input_gives_the_same_run_also_after_winning_and_beginning_again() {
    let new = || play(&[("SENSITIVITY", "1"), ("ENEMIES_TO_WIN", "1")]);
    let mut first = new();
    let hashes = round(&mut first);
    let mut second = new();
    assert_eq!(round(&mut second), hashes);
    assert_eq!(shown(&first), shown(&second));

    let mut game = range("1");
    let hashes = round(&mut game);
    assert!(sees(&game, "You won!"), "{:?}", shown(&game));
    assert!(sees(&game, "Play again (Enter)"));
    assert!(!game.mouse_captured());
    hold(&mut game, "restart", 1);
    game.steps(1);
    assert!(sees(&game, "Score: 0") && !sees(&game, "You won!"));
    assert!(game.mouse_captured());
    assert_eq!(round(&mut game), hashes);
}

#[test]
fn who_stands_still_is_shot_down_and_begins_again() {
    let mut game = play(&[]);
    for _ in 0..180 {
        game.steps(60);
        if sees(&game, "You were shot down") {
            break;
        }
    }
    assert_eq!(game.game().stopped(), None);
    assert!(sees(&game, "You were shot down"), "{:?}", shown(&game));
    assert!(sees(&game, "Health: 0"));
    hold(&mut game, "restart", 1);
    game.steps(1);
    assert!(sees(&game, "Health: 100"), "{:?}", shown(&game));
    assert!(sees(&game, "Raiders left: 10"));
}

/// Without shooting, and without starting again elsewhere, so that the walking alone counts:
/// from every place where raiders appear one comes up to a player behind the wall at the start.
#[test]
fn a_raider_finds_his_way_from_every_place() {
    let project = sample_of("shooter");
    let text = std::fs::read_to_string(project.scripts().join("main.luau")).expect("the script");
    let line = text
        .lines()
        .find(|line| line.starts_with("local SPAWNS = "));
    let line = line.expect("the places");
    let inside = &line[line.find('{').expect("a list") + 1..line.rfind('}').expect("its end")];
    let mut places = vec!["\"spawn_2\"".to_string()];
    let vectors = inside.split("vector.create").skip(1);
    places.extend(vectors.map(|rest| {
        let end = rest.find(')').expect("closed");
        format!("vector.create{})", &rest[..end])
    }));
    assert_eq!(places.len(), 5);
    let mut late = Vec::new();
    for place in &places {
        let spawns = format!("{{ {place} }}");
        let mut game = play(&[
            ("SPAWNS", &spawns),
            ("AT_ONCE", "1"),
            ("SHOOT_RANGE", "0"),
            ("KEEP_DISTANCE", "1"),
            ("GIVE_UP", "10000"),
        ]);
        let mut seconds = 0;
        while sees(&game, "Health: 100") && seconds < 120 {
            game.steps(60);
            seconds += 1;
        }
        assert_eq!(game.game().stopped(), None);
        println!("{place}: {seconds} s");
        if seconds == 120 {
            late.push(place.clone());
        }
    }
    assert!(late.is_empty(), "{late:?}");
}

fn camera(game: &Headless<ScriptGame>) -> Camera {
    game.camera().expect("the sample puts it")
}

/// The effects of the bodycam that are on.
fn effects(game: &Headless<ScriptGame>) -> usize {
    let all = [
        ScreenEffect::WideLens,
        ScreenEffect::Vignette,
        ScreenEffect::Grain,
        ScreenEffect::Fringe,
        ScreenEffect::Exposure,
        ScreenEffect::Contrast,
        ScreenEffect::Desaturate,
        ScreenEffect::Smear,
    ];
    let on = all.iter().filter(|e| game.screen_effect(**e) != 0.0);
    on.count()
}

/// The lowest and the highest that the eyes are in a second of walking ahead, and the most that
/// the camera leans to each side in a second of walking to the right.
fn walked(game: &mut Headless<ScriptGame>) -> ([f32; 2], [f32; 2]) {
    let mut seen = |action: &str, of: fn(Camera) -> f32| {
        assert!(game.hold(ME, action, true));
        let mut range = [f32::INFINITY, f32::NEG_INFINITY];
        for _ in 0..60 {
            game.steps(1);
            let now = of(camera(game));
            range = [range[0].min(now), range[1].max(now)];
        }
        game.hold(ME, action, false);
        game.steps(60);
        range
    };
    let height = seen("forward", |camera| camera.eye.y);
    let lean = seen("right", |camera| camera.roll);
    assert_eq!(game.game().stopped(), None);
    (height, lean)
}

#[test]
fn the_bodycam_moves_with_the_player_and_a_key_switches_it() {
    let mut game = play(&[("SPAWN_DELAY", "1000"), ("AT_ONCE", "0")]);
    game.steps(60);
    assert_eq!((effects(&game), camera(&game).fov), (8, 96.0));
    let ([low, high], [_, right]) = walked(&mut game);
    assert!((0.02..0.08).contains(&(high - low)), "{low} {high}");
    assert!((1.5..5.0).contains(&right), "{right}");
    let rest = camera(&game);
    assert!((rest.eye.y - high).abs() < 0.005 && rest.roll.abs() < 0.05);

    hold(&mut game, "bodycam", 1);
    assert_eq!((effects(&game), camera(&game).fov), (0, 70.0));
    let ([low, high], lean) = walked(&mut game);
    assert!(high - low < 0.001, "{low} {high}");
    assert_eq!(lean, [0.0, 0.0]);
    hold(&mut game, "bodycam", 1);
    assert_eq!((effects(&game), camera(&game).fov), (8, 96.0));
}

/// A kick so large that the picture is far above the raider at the second shot: it goes there,
/// too, and only the third, with the camera back, is the second that hits him.
#[test]
fn a_shot_goes_to_the_middle_of_the_picture_however_the_camera_moves() {
    let spawns = format!("{{ {AHEAD} }}");
    let mut game = play(&[
        ("SENSITIVITY", "1"),
        ("SPAWNS", &spawns),
        ("SPAWN_AWAY", "0"),
        ("ENEMY_SPEED", "0"),
        ("ENEMY_HEALTH", "2"),
        ("ACCURACY", "0"),
        ("AT_ONCE", "1"),
        ("KICK", "100"),
    ]);
    arrived(&mut game);
    game.look(ME, 0.0, -10.0);
    // The rifle fires every 7 steps. After the step of a shot the camera is where it was fired.
    for (shot, wait, pitch, score) in [
        (1, 6, -10.2..-9.8, "Score: 0"),
        (2, 40, 15.0..25.0, "Score: 0"),
        (3, 0, -10.2..-9.8, "Score: 100"),
    ] {
        hold(&mut game, "fire", 1);
        let camera = camera(&game);
        let found = (camera.target - camera.eye).y.asin().to_degrees();
        assert!(pitch.contains(&found), "{shot}: {found}");
        assert!(sees(&game, score), "{shot}: {:?}", shown(&game));
        game.steps(wait);
    }
}

/// Shows what the body does that casts the player's shadow.
const SHADOW: &str = r#"
local ui_of_sample = Main.ui
function Main:ui()
    ui_of_sample(self)
    local state = self.state
    local feet, turned = game.pose(state.me)
    local head = game.bone_pose(state.me, "head")
    local left, right = game.bone_pose(state.me, "foot.L"), game.bone_pose(state.me, "foot.R")
    local ahead = game.direction(state.yaw, 0)
    local lower, upper = game.animation(state.me), game.animation(state.me, "upper")
    local added = game.animation(state.me, "added")
    ui.panel("bottom", function()
        ui.text(`you: {lower or "-"} {upper or "-"} {added or "-"}`)
        ui.text(`step: {math.round(vector.dot(left - right, ahead) * 100)}`)
        local upright = turned.y == 0 and turned.z == 0 and head.y - feet.y > 1.3
        local over = vector.magnitude(vector.create(head.x - feet.x, 0, head.z - feet.z)) < 0.4
        ui.text(if upright and over then "upright" else "tilted")
        local _, arms = game.pose(state.arms)
        ui.text(`arms: {math.round(arms.y)}`)
        -- How far the line of the barrel is from the middle of the picture, 3 m ahead.
        local barrel, from = barrel_of(state.arms)
        local eye, camera = state.camera.eye, state.camera
        local off = eye + game.direction(camera.yaw, camera.pitch) * 3 - from
        ui.text(`off: {math.round(vector.magnitude(vector.cross(off, barrel)) * 100)}`)
    end)
end
"#;

/// A number that `SHADOW` shows, by its name.
fn number(game: &Headless<ScriptGame>, name: &str) -> i32 {
    let mut lines = shown(game).into_iter();
    let number = lines.find_map(|t| t.strip_prefix(name)?.strip_prefix(": ")?.parse().ok());
    number.expect(name)
}

/// How far the left foot of the body is ahead of the right one, in centimetres.
fn step(game: &Headless<ScriptGame>) -> i32 {
    number(game, "step")
}

#[test]
fn the_barrel_points_to_the_middle_of_the_picture_of_the_bodycam() {
    let numbers = [("SPAWN_DELAY", "1000"), ("AT_ONCE", "0")];
    let mut game = play_with(&[&numbers[..], &[("SENSITIVITY", "1")]].concat(), SHADOW);
    // Ahead, nearly straight down and nearly straight up.
    for up in [0.0, -85.0, 170.0, 10.0] {
        game.look(ME, 0.0, up);
        game.steps(60);
        let off = number(&game, "off");
        assert!(off <= 5, "{up}: {off}");
    }
    // The plain view holds it at the shoulder, straight ahead.
    game.look(ME, 0.0, -85.0);
    hold(&mut game, "bodycam", 1);
    game.steps(60);
    assert!(number(&game, "off") > 10, "{:?}", shown(&game));
}

#[test]
fn the_shadow_of_the_player_is_an_upright_soldier_who_does_what_the_player_does() {
    let numbers = [("SPAWN_DELAY", "1000"), ("AT_ONCE", "0")];
    let mut game = play_with(&[&numbers[..], &[("SENSITIVITY", "1")]].concat(), SHADOW);
    game.steps(30);
    assert!(sees(&game, "you: idle aim -"), "{:?}", shown(&game));
    let stands = step(&game);
    // Down at the feet: the arms go with the view, the body does not.
    game.look(ME, 0.0, -80.0);
    game.steps(30);
    assert!(number(&game, "arms") < -70, "{:?}", shown(&game));
    assert!(sees(&game, "upright"), "{:?}", shown(&game));
    assert!((step(&game) - stands).abs() <= 1);

    // Backwards, and then ahead again, as there are walls: each foot comes before the other.
    let mut steps = [0; 2];
    assert!(game.hold(ME, "back", true));
    for _ in 0..60 {
        game.steps(1);
        steps = [steps[0].min(step(&game)), steps[1].max(step(&game))];
        assert!(sees(&game, "upright"), "{:?}", shown(&game));
    }
    assert!(steps[0] < -20 && steps[1] > 20, "{steps:?}");
    assert!(sees(&game, "you: walk aim -"), "{:?}", shown(&game));
    hold(&mut game, "fire", 1);
    assert!(sees(&game, "you: walk aim shoot"), "{:?}", shown(&game));
    game.hold(ME, "back", false);
    assert!(game.hold(ME, "forward", true));
    hold(&mut game, "reload", 1);
    game.steps(30);
    assert!(sees(&game, "you: walk reload -"), "{:?}", shown(&game));
    game.hold(ME, "forward", false);
    game.steps(90);
    assert!(sees(&game, "you: idle aim -"), "{:?}", shown(&game));
    assert_eq!(game.game().stopped(), None);
}
