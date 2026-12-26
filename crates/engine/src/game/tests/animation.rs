//! Characters that play their clips, by the game API and without a window
//! (`docs/PLAN_ANIMATION.md`, 3.3 and 3.4). The soldier stands in the origin and looks
//! along x, so a place in the world is one in his file.

use std::path::Path;

use glam::{Quat, Vec3};

use crate::base::Pose;
use crate::game::AnimationLayer::{Added, Lower, Upper};
use crate::world::ObjectId;
use crate::{
    AnimationAdd, AnimationBlend, AnimationPlay, CharacterSpawn, Event, Game, Headless, ModelSpawn,
    PlayerId, Program, SeenIn, Tick,
};

const SOLDIER: &str = "models/soldier_rigged.glb";
const BONES: [&str; 9] = [
    "hips", "spine", "head", "hand.L", "weapon", "magazine", "foot.L", "foot.R", "toe.R",
];

const ORIGIN: Pose = Pose {
    position: Vec3::ZERO,
    rotation: Quat::IDENTITY,
};
/// Over and over at once.
const AT_ONCE: AnimationPlay = AnimationPlay {
    fade: 0.0,
    looped: true,
    speed: 1.0,
    from_bone: None,
    blend: None,
};
/// With the usual fade.
const LOOP: AnimationPlay = AnimationPlay {
    fade: 0.15,
    ..AT_ONCE
};
const ONCE: AnimationPlay = AnimationPlay {
    looped: false,
    ..LOOP
};
const OVER: AnimationPlay = AnimationPlay {
    from_bone: Some("spine"),
    ..LOOP
};
const ONCE_OVER: AnimationPlay = AnimationPlay {
    looped: false,
    ..OVER
};

/// Does what `run` says to the character in each step, the first of a try being 0.
struct Stage {
    file: &'static str,
    run: fn(&mut Tick, ObjectId, u32),
    who: Option<ObjectId>,
    step: u32,
    events: Vec<(u32, Event)>,
    /// The places of `BONES` at the beginning of each step.
    places: Vec<[Vec3; BONES.len()]>,
}

impl Game for Stage {
    fn start(&mut self, cx: &mut Tick) {
        self.step = 0;
        self.events.clear();
        self.places.clear();
        let spawned = cx.spawn(self.file, ModelSpawn::at(ORIGIN));
        self.who = Some(spawned.expect("it is there"));
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        self.events.push((self.step, event));
    }

    fn tick(&mut self, cx: &mut Tick) {
        let who = self.who.expect("spawned");
        if cx.pressed(PlayerId::FIRST, "again") {
            return cx.restart_level();
        }
        if cx.pressed(PlayerId::FIRST, "wait") {
            return cx.pause(true);
        }
        if cx.objects().any(|id| id == who) {
            self.places.push(BONES.map(|bone| place(cx, who, bone)));
        }
        (self.run)(cx, who, self.step);
        self.step += 1;
    }

    fn paused_tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "wait") {
            cx.pause(false);
        }
    }
}

fn place(cx: &Tick, who: ObjectId, bone: &str) -> Vec3 {
    cx.bone_pose(who, bone).expect("a bone").position
}

fn stage(file: &'static str, run: fn(&mut Tick, ObjectId, u32)) -> Headless<Stage> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let program = Program::new("stage").assets(assets);
    let program = program.action("again", &["R"]).action("wait", &["P"]);
    let stage = Stage {
        file,
        run,
        who: None,
        step: 0,
        events: Vec::new(),
        places: Vec::new(),
    };
    program.headless(stage).expect("it loads")
}

fn soldier(run: fn(&mut Tick, ObjectId, u32)) -> Headless<Stage> {
    stage(SOLDIER, run)
}

fn play(cx: &mut Tick, who: ObjectId, clip: &str, play: AnimationPlay) {
    cx.play_animation(who, clip, play).expect("it plays");
}

/// The clip and the time of a layer.
fn now(cx: &Tick, who: ObjectId, layer: crate::AnimationLayer) -> Option<(String, f32)> {
    let state = cx.animation(who, layer)?;
    assert!((0.0..=state.length).contains(&state.time), "{state:?}");
    Some((state.clip.to_string(), state.time))
}

fn at(clip: &str, time: f32) -> Option<(String, f32)> {
    Some((clip.to_string(), time))
}

fn press(game: &mut Headless<Stage>, action: &str) {
    assert!(game.hold(PlayerId::FIRST, action, true));
    game.steps(1);
    game.hold(PlayerId::FIRST, action, false);
}

/// The steps in which a clip was over, and its layer.
fn done(game: &Headless<Stage>) -> Vec<(u32, crate::AnimationLayer)> {
    let events = game.game().events.iter();
    let done = events.map(|&(step, event)| match event {
        Event::AnimationDone { object, layer } => {
            assert_eq!(Some(object), game.game().who);
            (step, layer)
        }
        other => panic!("{other:?}"),
    });
    done.collect()
}

/// The farthest that one of `BONES` goes in one of the steps, in metres.
fn largest_move(places: &[[Vec3; BONES.len()]]) -> f32 {
    let moves = places.windows(2).flat_map(|pair| {
        let bones = pair[0].iter().zip(&pair[1]);
        bones.map(|(a, b)| a.distance(*b))
    });
    moves.fold(0.0, f32::max)
}

/// Clip, steps from its beginning, bone, place of its head. Worked out of the files by a
/// program of its own (Python, 64 bits, `slerp` between the keys); Blender 5.3 has them at
/// the same places to 0.01 mm.
const PLACES: [(&str, u32, &str, Vec3); 11] = [
    (
        "idle",
        50,
        "head",
        Vec3::new(0.0691247, 1.54237, -0.00970798),
    ),
    (
        "walk",
        17,
        "foot.L",
        Vec3::new(-0.00996639, 0.0811761, -0.0982596),
    ),
    ("walk", 17, "hand.R", Vec3::new(0.308678, 1.14793, 0.192496)),
    ("run", 12, "toe.R", Vec3::new(0.400292, 0.116655, 0.0967754)),
    ("run", 12, "head", Vec3::new(0.242137, 1.4503, -0.0107843)),
    ("aim", 30, "weapon", Vec3::new(0.352, 1.43275, 0.114)),
    ("shoot", 3, "weapon", Vec3::new(0.329944, 1.43953, 0.114005)),
    (
        "reload",
        75,
        "hand.L",
        Vec3::new(0.245533, 1.13218, -0.174657),
    ),
    (
        "reload",
        75,
        "magazine",
        Vec3::new(0.206132, 1.23441, -0.199269),
    ),
    ("death", 84, "head", Vec3::new(-1.07302, 0.320404, 0.144059)),
    (
        "death",
        84,
        "foot.R",
        Vec3::new(0.251713, 0.10613, 0.128924),
    ),
];

/// Within a tenth of a millimetre; the plan asks for one.
#[test]
fn bones_are_where_another_program_finds_them() {
    let mut game = soldier(|cx, who, step| {
        // Each clip for 100 steps, held at its end.
        let (index, within) = (step / 100, step % 100);
        let Some(&(clip, ..)) = PLACES.get(index as usize) else {
            return;
        };
        if within == 0 {
            let once = AnimationPlay {
                looped: false,
                ..AT_ONCE
            };
            play(cx, who, clip, once);
        }
        for &(clip, steps, bone, wanted) in &PLACES[index as usize..=index as usize] {
            if within == steps {
                let found = place(cx, who, bone);
                let off = found.distance(wanted);
                assert!(off < 1e-4, "{clip} {steps} {bone}: {found}, {off} m off");
            }
        }
    });
    game.steps(100 * PLACES.len() as u32);
}

#[test]
fn a_bone_goes_with_the_character_and_keeps_its_place_in_a_scaled_one() {
    let mut game = soldier(|cx, who, step| {
        if step != 0 {
            return;
        }
        // Without a clip the bones are as modelled, also of one that the game places.
        let head = place(cx, who, "head");
        assert!((1.4..1.7).contains(&head.y) && head.x.abs() < 0.1, "{head}");
        let there = Pose {
            position: Vec3::new(5.0, 0.0, -3.0),
            rotation: Quat::from_rotation_y(1.0),
        };
        let spawn = ModelSpawn {
            scale: 2.0,
            ..ModelSpawn::at(there)
        };
        let large = cx.spawn(SOLDIER, spawn).expect("spawned");
        for id in [who, large] {
            play(cx, id, "aim", AT_ONCE);
        }
        let [small, moved] = [who, large].map(|id| cx.bone_pose(id, "weapon").expect("a bone"));
        let wanted = there.position + there.rotation * (small.position * 2.0);
        assert!(moved.position.distance(wanted) < 1e-5, "{moved:?}");
        // Who aims has the barrel, +x of the bone, along his own x.
        let barrel = there.rotation.inverse() * moved.rotation * Vec3::X;
        assert!(barrel.distance(Vec3::X) < 0.01, "{barrel}");
        assert!(moved.rotation.is_normalized());

        assert_eq!(cx.bone_pose(who, "tail"), None);
        // A node above the skeleton is no bone.
        assert_eq!(cx.bone_pose(who, "Soldier skeleton"), None);
        assert!(cx.remove(large));
        assert_eq!(cx.bone_pose(large, "head"), None);
        assert_eq!(cx.animation(large, Lower), None);
    });
    game.steps(1);
}

#[test]
fn a_loop_goes_on_and_only_gets_another_speed() {
    let mut game = soldier(|cx, who, step| {
        // In every step, as a game that walks does.
        let speed = if step < 30 { 1.0 } else { 0.5 };
        play(cx, who, "walk", AnimationPlay { speed, ..LOOP });
        let time = if step < 30 {
            step as f32 / 60.0
        } else {
            (0.5 + (step - 30) as f32 / 120.0) % 1.0
        };
        let (clip, found) = now(cx, who, Lower).expect("it plays");
        // The end is the beginning.
        let off = (found - time).abs();
        assert!(
            clip == "walk" && off.min(1.0 - off) < 1e-5,
            "{step} {found}"
        );
        assert_eq!(now(cx, who, Upper), None);
    });
    game.steps(400);
    assert_eq!(done(&game), []);
}

#[test]
fn a_clip_that_plays_once_is_told_once_in_its_step_and_stays_at_its_end() {
    let mut game = soldier(|cx, who, step| {
        if step == 0 {
            play(cx, who, "reload", ONCE);
        }
        let time = (step as f32 / 60.0).min(3.0);
        let (clip, found) = now(cx, who, Lower).expect("it plays or holds");
        assert!(clip == "reload" && (found - time).abs() < 1e-5, "{found}");
    });
    // 90 frames at 30 a second.
    game.steps(400);
    assert_eq!(done(&game), [(180, Lower)]);
    let places = &game.game().places;
    assert!(largest_move(&places[..180]) > 0.01);
    assert_eq!(
        places[180..].iter().filter(|p| **p != places[180]).count(),
        0
    );

    // Each length comes out to the step, also at another speed, backwards and again.
    let mut game = soldier(|cx, who, step| {
        let (clip, speed) = match step {
            0 | 30 => ("shoot", 1.0),
            100 => ("death", 1.0),
            200 => ("reload", 4.0),
            300 => ("reload", -2.0),
            _ => return,
        };
        play(cx, who, clip, AnimationPlay { speed, ..ONCE });
        let begins = if speed < 0.0 { 3.0 } else { 0.0 };
        assert_eq!(now(cx, who, Lower), at(clip, begins));
    });
    game.steps(500);
    let steps = [20, 50, 184, 245, 390].map(|step| (step, Lower));
    assert_eq!(done(&game), steps);
}

#[test]
fn backwards_is_the_same_the_other_way_round() {
    let mut game = soldier(|cx, who, step| {
        let speed = if step < 20 { 1.0 } else { -1.0 };
        play(cx, who, "walk", AnimationPlay { speed, ..AT_ONCE });
    });
    game.steps(60);
    let places = &game.game().places;
    // Forwards to step 20, back over the beginning to what is step 41 the other way.
    for back in 0..20 {
        let pair = places[20 - back].iter().zip(&places[20 + back]);
        assert!(pair.into_iter().all(|(a, b)| a.distance(*b) < 1e-5));
    }
    let mut on = soldier(|cx, who, _| play(cx, who, "walk", AT_ONCE));
    on.steps(60);
    let forwards = &on.game().places;
    // 15 steps before the beginning is 45 after it.
    let pair = places[55].iter().zip(&forwards[45]);
    assert!(pair.into_iter().all(|(a, b)| a.distance(*b) < 1e-4));
}

/// Clips change at bad moments: in the middle of a fade, in both layers, with another first
/// bone. No bone may go farther in a step than the fastest clip or a fade takes it.
#[test]
fn nothing_jumps_when_clips_change_also_during_a_fade() {
    let mut game = soldier(|cx, who, step| {
        let arm = AnimationPlay {
            from_bone: Some("upper_arm.R"),
            ..OVER
        };
        match step {
            0 => play(cx, who, "idle", AT_ONCE),
            60 => play(cx, who, "walk", LOOP),
            64 => play(cx, who, "run", LOOP),
            67 => play(cx, who, "walk", LOOP),
            100 => play(cx, who, "aim", OVER),
            104 => play(cx, who, "reload", ONCE_OVER),
            107 => play(cx, who, "aim", OVER),
            140 => play(cx, who, "idle", arm),
            144 => play(cx, who, "aim", OVER),
            148 => assert!(cx.stop_animation(who, Upper, 0.15)),
            152 => play(cx, who, "reload", ONCE_OVER),
            155 => play(cx, who, "idle", LOOP),
            400 => assert!(cx.stop_animation(who, Lower, 0.3)),
            _ => {}
        }
    });
    game.steps(450);
    let places = &game.game().places;
    // `run` alone takes a toe 10 cm in a step.
    let run = {
        let mut run = soldier(|cx, who, _| play(cx, who, "run", AT_ONCE));
        run.steps(41);
        // Before the first step it stands as modelled.
        largest_move(&run.game().places[1..])
    };
    assert!((0.05..0.15).contains(&run), "{run}");
    for (index, pair) in places[1..].windows(2).enumerate() {
        assert!(largest_move(pair) < run, "{index}: {}", largest_move(pair));
    }
    // `reload` has let the body go by itself.
    assert_eq!(done(&game), [(152 + 180, Upper)]);

    // Without a fade it does jump: the check above can see it.
    let mut hard = soldier(|cx, who, step| {
        let clip = if step < 5 { "idle" } else { "aim" };
        play(cx, who, clip, AT_ONCE);
    });
    hard.steps(10);
    assert!(largest_move(&hard.game().places[1..]) > 2.0 * run);
}

#[test]
fn a_fade_goes_from_the_pose_of_that_moment_to_the_new_clip_in_its_time() {
    let mut game = soldier(|cx, who, step| match step {
        0 => play(cx, who, "idle", AT_ONCE),
        // Nine steps.
        10 => play(cx, who, "aim", LOOP),
        _ => {}
    });
    game.steps(40);
    let mut aim = soldier(|cx, who, step| {
        if step == 10 {
            play(cx, who, "aim", AT_ONCE);
        }
    });
    aim.steps(40);
    let (faded, aim) = (&game.game().places, &aim.game().places);
    let weapon = 4;
    let off = |step: usize| faded[step][weapon].distance(aim[step][weapon]);
    // From step to step nearer, and there with the ninth.
    let first = faded[10][weapon].distance(aim[11][weapon]);
    assert!(first > 0.2 && off(11) < first, "{first}");
    assert!((11..19).all(|step| off(step + 1) < off(step)));
    assert!(off(18) > 0.0);
    assert_eq!(faded[19..], aim[19..]);
}

#[test]
fn the_upper_layer_takes_the_body_from_its_bone_on_and_gives_it_back() {
    let mut game = soldier(|cx, who, step| {
        play(cx, who, "walk", AT_ONCE);
        if step == 10 {
            play(cx, who, "reload", ONCE_OVER);
        }
        let upper = now(cx, who, Upper);
        match step {
            10 => assert_eq!(upper, at("reload", 0.0)),
            189 => assert!(upper.is_some()),
            // It is over: what is seen now is the fade.
            190..=300 => assert_eq!(upper, None),
            _ => {}
        }
        assert_eq!(
            now(cx, who, Lower).map(|(clip, _)| clip).as_deref(),
            Some("walk")
        );
        if step == 250 {
            assert!(!cx.stop_animation(who, Upper, 0.1));
        }
    });
    game.steps(300);
    assert_eq!(done(&game), [(190, Upper)]);
    let mut walk = soldier(|cx, who, _| play(cx, who, "walk", AT_ONCE));
    walk.steps(300);
    let (both, walk) = (&game.game().places, &walk.game().places);
    let moved = |step: usize| {
        let bones = both[step].iter().zip(&walk[step]).zip(BONES);
        let moved = bones.filter(|((a, b), _)| a.distance(**b) > 1e-3);
        moved.map(|(_, bone)| bone).collect::<Vec<_>>()
    };
    assert_eq!(moved(10), [""; 0]);
    // The place of the spine is that of the hips; its turn is the clip's.
    assert_eq!(moved(100), ["head", "hand.L", "weapon", "magazine"]);
    assert_eq!(moved(190), ["head", "hand.L", "weapon", "magazine"]);
    assert_eq!(moved(195).len(), 4);
    // Nine steps after the end.
    assert_eq!(both[199..], walk[199..]);
}

/// `walk` turns the hips, on which the upper body hangs, by 7 degrees to each side, and `aim`
/// was made for hips that stand turned by 22.
#[test]
fn who_aims_while_walking_aims_at_the_same_place() {
    let mut game = soldier(|cx, who, step| {
        play(cx, who, "walk", LOOP);
        play(cx, who, "aim", OVER);
        let weapon = cx.bone_pose(who, "weapon").expect("a bone");
        let barrel = weapon.rotation * Vec3::X;
        if step >= 9 {
            let off = barrel.angle_between(Vec3::X).to_degrees();
            assert!(off < 0.5, "{step}: {off} degrees");
            // It goes up and down with the steps, but not to the side.
            assert!((weapon.position.z - 0.11).abs() < 0.02, "{weapon:?}");
        }
    });
    game.steps(200);
}

#[test]
fn a_stopped_character_stands_as_modelled_and_leaves_nothing_in_the_hash() {
    let mut game = soldier(|cx, who, step| match step {
        5 => {
            play(cx, who, "run", LOOP);
            play(cx, who, "aim", OVER);
        }
        60 => {
            assert!(cx.stop_animation(who, Lower, 0.15) && cx.stop_animation(who, Upper, 0.3));
            assert_eq!((now(cx, who, Lower), now(cx, who, Upper)), (None, None));
            assert!(!cx.stop_animation(who, Lower, 0.15));
        }
        90 => {
            play(cx, who, "run", AT_ONCE);
            for fade in [f32::NAN, -1.0, f32::INFINITY] {
                assert!(!cx.stop_animation(who, Lower, fade));
            }
            assert!(cx.stop_animation(who, Lower, 0.0));
        }
        _ => {}
    });
    game.steps(5);
    let still = game.state_hash();
    game.steps(55);
    assert_ne!(game.state_hash(), still);
    game.steps(17);
    assert_ne!(game.state_hash(), still);
    game.steps(1);
    assert_eq!(game.state_hash(), still);
    game.steps(20);
    assert_eq!(game.state_hash(), still);
    assert_eq!(done(&game), []);
    let places = &game.game().places;
    assert_eq!(places[79], places[0]);
}

#[test]
fn what_cannot_be_played_is_refused_and_says_what_there_is() {
    let mut game = soldier(|cx, who, step| {
        if step != 0 {
            return;
        }
        play(cx, who, "walk", AT_ONCE);
        let mut refused = |id, clip: &str, play: AnimationPlay, parts: &[&str]| {
            let error = cx.play_animation(id, clip, play).expect_err(parts[0]);
            let error = error.to_string();
            assert!(
                error.starts_with(&format!("playing \"{clip}\": ")),
                "{error}"
            );
            for part in parts {
                assert!(error.contains(part), "{error}");
            }
        };
        let clips = "only: idle, walk, run, aim, shoot, reload, death";
        refused(who, "swim", LOOP, &[SOLDIER, "no clip \"swim\"", clips]);
        let tail = AnimationPlay {
            from_bone: Some("tail"),
            ..LOOP
        };
        refused(
            who,
            "aim",
            tail,
            &["no bone \"tail\"", "only: ", "hips, ", "magazine"],
        );
        for speed in [4.01, -4.01, f32::NAN, f32::INFINITY] {
            refused(
                who,
                "run",
                AnimationPlay { speed, ..LOOP },
                &["from -4 to 4"],
            );
        }
        for fade in [-0.1, f32::NAN, f32::INFINITY] {
            refused(
                who,
                "run",
                AnimationPlay { fade, ..LOOP },
                &["0 seconds or more"],
            );
        }
        refused(ObjectId::GROUND, "run", LOOP, &["no such model"]);
        assert_eq!(now(cx, who, Lower), at("walk", 0.0));
        let crate_there = cx.spawn("models/crate.glb", ModelSpawn::at(ORIGIN));
        let crate_there = crate_there.expect("spawned");
        let error = cx
            .play_animation(crate_there, "run", LOOP)
            .expect_err("no bones");
        assert!(error.to_string().contains("models/crate.glb has no bones"));
        assert_eq!(cx.bone_pose(crate_there, "hips"), None);
        assert!(!cx.stop_animation(crate_there, Lower, 0.0));
        for speed in [4.0, -4.0, 0.0] {
            play(cx, who, "run", AnimationPlay { speed, ..LOOP });
        }
        assert!(cx.remove(who));
        assert!(cx.play_animation(who, "run", LOOP).is_err());
    });
    game.steps(3);
}

/// `walk` with so much of `run`.
fn gait(weight: f32) -> AnimationPlay<'static> {
    let clip = "run";
    AnimationPlay {
        blend: Some(AnimationBlend { clip, weight }),
        ..AT_ONCE
    }
}

/// How fast a character has to move for `gait(weight)` at a speed of 1: the metres of a round
/// of `walk` (1 s at 1.2 m/s) and of `run` (2/3 s at 3.2 m/s), and the rounds a second.
fn natural_speed(weight: f32) -> f32 {
    let mixed = |walk: f32, run: f32| walk + (run - walk) * weight;
    mixed(1.2, 3.2 * 2.0 / 3.0) * mixed(1.0, 1.5)
}

/// The farthest that a bone of the one is from that of the other.
fn largest_gap(a: &[[Vec3; BONES.len()]], b: &[[Vec3; BONES.len()]]) -> f32 {
    assert_eq!(a.len(), b.len());
    let pairs = a.iter().flatten().zip(b.iter().flatten());
    pairs.map(|(a, b)| a.distance(*b)).fold(0.0, f32::max)
}

/// The places of a run of `steps` steps, without the first, in which nothing plays yet.
fn places(steps: u32, run: fn(&mut Tick, ObjectId, u32)) -> Vec<[Vec3; BONES.len()]> {
    let mut game = soldier(run);
    game.steps(steps);
    game.game().places[1..].to_vec()
}

#[test]
fn a_mix_is_the_one_loop_or_the_other_at_its_ends_and_between_them_else() {
    let walk = places(200, |cx, who, _| play(cx, who, "walk", AT_ONCE));
    let run = places(200, |cx, who, _| play(cx, who, "run", AT_ONCE));
    assert_eq!(
        places(200, |cx, who, _| play(cx, who, "walk", gait(0.0))),
        walk
    );
    let all_run = places(200, |cx, who, _| play(cx, who, "walk", gait(1.0)));
    let gap = largest_gap(&all_run, &run);
    assert!(gap < 1e-5, "{gap}");
    // At the beginning of a round all three have the left foot in front.
    let half = places(200, |cx, who, _| play(cx, who, "walk", gait(0.5)));
    // 48 steps are a round: 1.25 in a second.
    assert!(largest_gap(&half[..100], &half[48..148]) < 1e-4);
    for places in [&walk[..60], &run[..40], &half[..48]] {
        let (left, right) = (6, 7);
        assert!(places[0][left].x > 0.2 && places[0][right].x < -0.15);
        let middle = places[places.len() / 2 - 1];
        assert!(
            middle[left].x < -0.15 && middle[right].x > 0.2,
            "{middle:?}"
        );
    }
}

/// The weight goes up and down in every step: both loops go on, at a pace between theirs.
#[test]
fn a_weight_changes_without_beginning_anew() {
    fn weight(step: u32) -> f32 {
        (step % 200).min(200 - step % 200) as f32 / 100.0
    }
    let mut game = soldier(|cx, who, step| {
        let share = |cx: &Tick| {
            let state = cx.animation(who, Lower).expect("it plays");
            assert_eq!((state.clip, state.length), ("walk", 1.0));
            state.time / state.length
        };
        let before = (step > 0).then(|| share(cx));
        play(cx, who, "walk", gait(weight(step)));
        if let Some(before) = before {
            assert_eq!(share(cx), before);
        }
        // What the steps so far should add up to.
        let rounds: f32 = (0..step)
            .map(|step| (1.0 + 0.5 * weight(step)) / 60.0)
            .sum();
        let off = (share(cx) - rounds).rem_euclid(1.0);
        assert!(off.min(1.0 - off) < 1e-3, "{step}: {off}");
    });
    game.steps(700);
    let run = places(41, |cx, who, _| play(cx, who, "run", AT_ONCE));
    // No step is wider than those of `run` alone.
    assert!(largest_move(&game.game().places[1..]) < largest_move(&run) + 0.01);
    assert_eq!(done(&game), []);
}

/// The sole that carries the body stays where it is on the ground if the character moves as
/// fast as `natural_speed` says.
#[test]
fn feet_do_not_slide_in_a_mix() {
    let slip = |places: Vec<[Vec3; BONES.len()]>, weight: f32| {
        // The left foot is flat on the ground in both clips from 0.1 to 0.2 of a round; then
        // the heel of `run` goes up. `places` begins one step into the clip.
        let round = 60.0 / (1.0 + 0.5 * weight);
        let from = (0.1 * round).ceil() as usize - 1;
        let to = (0.2 * round) as usize - 1;
        let foot = |step: usize| places[step][6].x + natural_speed(weight) * step as f32 / 60.0;
        let slid = (foot(to) - foot(from)).abs();
        slid / ((to - from) as f32 / 60.0)
    };
    let found = [
        slip(
            places(60, |cx, who, _| play(cx, who, "walk", gait(0.0))),
            0.0,
        ),
        slip(
            places(60, |cx, who, _| play(cx, who, "walk", gait(0.25))),
            0.25,
        ),
        slip(
            places(60, |cx, who, _| play(cx, who, "walk", gait(0.5))),
            0.5,
        ),
        slip(
            places(60, |cx, who, _| play(cx, who, "walk", gait(0.75))),
            0.75,
        ),
        slip(
            places(60, |cx, who, _| play(cx, who, "walk", gait(1.0))),
            1.0,
        ),
    ];
    // Metres a second.
    assert!(found.iter().all(|slip| *slip < 0.1), "{found:?}");
}

#[test]
fn a_mix_fades_in_and_out_and_plays_in_the_upper_layer_too() {
    let mut game = soldier(|cx, who, step| match step {
        0 => play(cx, who, "idle", AT_ONCE),
        30..100 => play(
            cx,
            who,
            "walk",
            AnimationPlay {
                fade: 0.15,
                ..gait(0.5)
            },
        ),
        100 => play(cx, who, "idle", LOOP),
        // In the middle of that fade.
        104..200 => play(
            cx,
            who,
            "walk",
            AnimationPlay {
                fade: 0.15,
                ..gait(0.8)
            },
        ),
        // The first of the two alone is another thing to play.
        200 => play(cx, who, "walk", LOOP),
        260 => {
            let upper = AnimationPlay {
                from_bone: Some("spine"),
                blend: Some(AnimationBlend {
                    clip: "aim",
                    weight: 0.5,
                }),
                ..LOOP
            };
            play(cx, who, "idle", upper);
            assert_eq!(now(cx, who, Upper), at("idle", 0.0));
        }
        _ => {}
    });
    game.steps(330);
    let run = places(41, |cx, who, _| play(cx, who, "run", AT_ONCE));
    let widest = largest_move(&run);
    for (index, pair) in game.game().places[1..].windows(2).enumerate() {
        assert!(
            largest_move(pair) < widest,
            "{index}: {}",
            largest_move(pair)
        );
    }
    // The hands are between those of the two clips.
    let height = |step: usize| game.game().places[step][4].y;
    let [low, high] = ["idle", "aim"].map(|clip| {
        let mut one = soldier(match clip {
            "idle" => |cx, who, _| play(cx, who, "idle", AT_ONCE),
            _ => |cx, who, _| play(cx, who, "aim", AT_ONCE),
        });
        one.steps(60);
        one.game().places[50][4].y
    });
    assert!(
        (low + 0.03..high - 0.03).contains(&height(320)),
        "{low} {high}"
    );
}

fn add(cx: &mut Tick, who: ObjectId, add: AnimationAdd) {
    cx.add_animation(who, "shoot", add).expect("it is added");
}

/// Without a fade.
const SHOT: AnimationAdd = AnimationAdd {
    weight: 1.0,
    fade: 0.0,
    looped: false,
    speed: 1.0,
    from_bone: None,
};

#[test]
fn what_is_added_is_the_clip_since_its_first_frame() {
    // On the pose with which `shoot` begins it is `shoot`.
    let added = places(25, |cx, who, step| {
        if step == 0 {
            play(
                cx,
                who,
                "aim",
                AnimationPlay {
                    speed: 0.0,
                    ..AT_ONCE
                },
            );
            add(cx, who, SHOT);
            assert_eq!(now(cx, who, Added), at("shoot", 0.0));
        }
    });
    let shoot = places(25, |cx, who, step| {
        if step == 0 {
            play(
                cx,
                who,
                "shoot",
                AnimationPlay {
                    looped: false,
                    ..AT_ONCE
                },
            );
        }
    });
    let gap = largest_gap(&added, &shoot);
    assert!(gap < 1e-4, "{gap}");
    assert!(largest_move(&added) > 0.005);
}

/// The places with and without a shot in step 20, which is over in step 40, as `run` begins.
fn with_and_without(
    run: fn(&mut Tick, ObjectId, u32),
    shot: AnimationAdd<'static>,
) -> [Vec<[Vec3; BONES.len()]>; 2] {
    struct Shooter(Stage, Option<AnimationAdd<'static>>);
    impl Game for Shooter {
        fn start(&mut self, cx: &mut Tick) {
            self.0.start(cx);
        }
        fn event(&mut self, cx: &mut Tick, event: Event) {
            self.0.event(cx, event);
        }
        fn tick(&mut self, cx: &mut Tick) {
            let step = self.0.step;
            self.0.tick(cx);
            if let Some(shot) = self.1.filter(|_| step == 20) {
                add(cx, self.0.who.expect("spawned"), shot);
            }
        }
    }
    [Some(shot), None].map(|shot| {
        let stage = Stage {
            file: SOLDIER,
            run,
            who: None,
            step: 0,
            events: Vec::new(),
            places: Vec::new(),
        };
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let program = Program::new("stage").assets(assets);
        let program = program.action("again", &["R"]).action("wait", &["P"]);
        let mut game = program.headless(Shooter(stage, shot)).expect("it loads");
        game.steps(80);
        let done: Vec<_> = game
            .game()
            .0
            .events
            .iter()
            .map(|&(step, e)| (step, e))
            .collect();
        let object = game.game().0.who.expect("spawned");
        let wanted = Event::AnimationDone {
            object,
            layer: Added,
        };
        let wanted = shot.map(|_| (40, wanted));
        assert_eq!(done, wanted.into_iter().collect::<Vec<_>>());
        game.game().0.places.clone()
    })
}

#[test]
fn a_shot_is_added_to_whatever_plays_and_leaves_nothing_behind() {
    let below: [fn(&mut Tick, ObjectId, u32); 5] = [
        |cx, who, _| play(cx, who, "idle", AT_ONCE),
        |cx, who, _| play(cx, who, "walk", AT_ONCE),
        |cx, who, _| play(cx, who, "run", AT_ONCE),
        |cx, who, _| play(cx, who, "walk", gait(0.5)),
        |cx, who, step| {
            play(cx, who, "walk", AT_ONCE);
            if step == 0 {
                play(cx, who, "reload", ONCE_OVER);
            }
        },
    ];
    let weapon = 4;
    let feet = 6..9;
    for (index, run) in below.into_iter().enumerate() {
        let [shot, plain] = with_and_without(run, AnimationAdd::default());
        // Its first frame adds nothing, and so does what is over.
        assert_eq!(shot[..=20], plain[..=20]);
        assert!(largest_gap(&shot[41..], &plain[41..]) < 1e-5);
        let kick = largest_gap(&shot, &plain);
        assert!((0.01..0.08).contains(&kick), "{index}: {kick}");
        assert!(shot[24][weapon].distance(plain[24][weapon]) > 0.01);

        let half = AnimationAdd {
            weight: 0.5,
            ..AnimationAdd::default()
        };
        let [half, _] = with_and_without(run, half);
        let share = largest_gap(&half, &plain) / kick;
        assert!((0.4..0.6).contains(&share), "{index}: {share}");

        let nothing = AnimationAdd {
            weight: 0.0,
            ..AnimationAdd::default()
        };
        let [none, _] = with_and_without(run, nothing);
        assert_eq!(none, plain);

        let upper = AnimationAdd {
            from_bone: Some("spine"),
            ..AnimationAdd::default()
        };
        let [upper, _] = with_and_without(run, upper);
        assert!(largest_gap(&upper, &plain) > 0.01);
        for (upper, plain) in upper.iter().zip(&plain) {
            assert_eq!(upper[feet.clone()], plain[feet.clone()]);
        }
    }
}

#[test]
fn shots_in_a_row_do_not_jump_and_the_upper_layer_may_change_under_them() {
    let mut game = soldier(|cx, who, step| {
        play(cx, who, "walk", AT_ONCE);
        if step % 5 == 0 && (20..60).contains(&step) {
            add(cx, who, AnimationAdd::default());
        }
        match step {
            10 => play(cx, who, "aim", OVER),
            // At the height of a shot.
            43 => play(cx, who, "reload", ONCE_OVER),
            53 => assert!(cx.stop_animation(who, Upper, 0.15)),
            58 => assert!(cx.stop_animation(who, Added, 0.05)),
            59 => assert_eq!(now(cx, who, Added), None),
            _ => {}
        }
    });
    game.steps(100);
    let places = &game.game().places;
    // The arms go up to `aim` faster than that; from there on it is small.
    for (index, pair) in places.windows(2).enumerate().skip(20) {
        assert!(largest_move(pair) < 0.08, "{index}: {}", largest_move(pair));
    }
    assert_eq!(done(&game), []);
    let mut walk = soldier(|cx, who, _| play(cx, who, "walk", AT_ONCE));
    walk.steps(100);
    assert!(largest_gap(&places[63..], &walk.game().places[63..]) < 1e-5);
}

#[test]
fn a_mix_or_an_addition_that_cannot_be_is_refused() {
    let mut game = soldier(|cx, who, _| {
        for weight in [-0.01, 1.01, f32::NAN] {
            let error = cx.play_animation(who, "walk", gait(weight));
            let error = error.expect_err("no weight").to_string();
            assert!(error.contains("from 0 to 1"), "{error}");
            let error = cx.add_animation(who, "shoot", AnimationAdd { weight, ..SHOT });
            let error = error.expect_err("no weight").to_string();
            assert!(error.contains("from 0 to 1"), "{error}");
        }
        let once = AnimationPlay {
            looped: false,
            ..gait(0.5)
        };
        let error = cx.play_animation(who, "walk", once).expect_err("once");
        assert!(error.to_string().contains("only loops can be mixed"));
        let swim = AnimationPlay {
            blend: Some(AnimationBlend {
                clip: "swim",
                weight: 0.5,
            }),
            ..LOOP
        };
        let error = cx.play_animation(who, "walk", swim).expect_err("no clip");
        assert!(
            error.to_string().contains("no clip \"swim\", only: idle, "),
            "{error}"
        );
        let error = cx.add_animation(who, "swim", SHOT).expect_err("no clip");
        assert!(
            error.to_string().contains("no clip \"swim\", only: idle, "),
            "{error}"
        );
        let tail = AnimationAdd {
            from_bone: Some("tail"),
            ..SHOT
        };
        let error = cx.add_animation(who, "shoot", tail).expect_err("no bone");
        assert!(
            error.to_string().contains("no bone \"tail\", only: "),
            "{error}"
        );
        assert_eq!((now(cx, who, Lower), now(cx, who, Added)), (None, None));
    });
    game.steps(1);
}

/// All layers with fades, a mix, a shot, a clip that ends and one that is held.
fn busy(cx: &mut Tick, who: ObjectId, step: u32) {
    match step {
        0 => play(cx, who, "idle", LOOP),
        20 => play(cx, who, "walk", AnimationPlay { speed: 0.9, ..LOOP }),
        25 => play(cx, who, "aim", OVER),
        40 => play(cx, who, "reload", ONCE_OVER),
        90..150 => {
            let weight = (step - 90) as f32 / 60.0;
            play(
                cx,
                who,
                "walk",
                AnimationPlay {
                    fade: 0.15,
                    ..gait(weight)
                },
            );
        }
        150 => play(cx, who, "run", LOOP),
        160 => add(cx, who, AnimationAdd::default()),
        230 => play(cx, who, "death", ONCE),
        _ => {}
    }
}

/// The hash after each step.
fn hashes(game: &mut Headless<Stage>, steps: u32) -> Vec<u64> {
    let step = |_| {
        game.steps(1);
        game.state_hash()
    };
    (0..steps).map(step).collect()
}

#[test]
fn a_run_with_clips_repeats_also_after_a_pause_and_a_restart() {
    let mut first = soldier(busy);
    let run = hashes(&mut first, 330);
    // Every step changes something until `death` is over.
    assert!(run[..310].windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!(hashes(&mut soldier(busy), 330), run);
    let events = done(&first);
    assert_eq!(
        events,
        [(160 + 20, Added), (40 + 180, Upper), (230 + 84, Lower)]
    );

    // In the pause nothing moves, and then it goes on as if there had been none.
    let mut paused = soldier(busy);
    assert_eq!(hashes(&mut paused, 45), run[..45]);
    press(&mut paused, "wait");
    assert!(paused.paused());
    // The step in which the game paused itself has still run.
    let still = paused.state_hash();
    assert_eq!(hashes(&mut paused, 50), [still; 50]);
    press(&mut paused, "wait");
    let after = hashes(&mut paused, 200);
    let layers = done(&paused).into_iter().map(|(_, layer)| layer);
    assert_eq!(layers.collect::<Vec<_>>(), [Added, Upper]);
    assert!(after.windows(2).take(150).all(|pair| pair[0] != pair[1]));

    // A restart leaves nothing of it.
    press(&mut first, "again");
    assert_eq!(first.game().step, 0);
    assert_eq!(hashes(&mut first, 330), run);
    assert_eq!(done(&first), events);
}

/// The same on Windows and Linux: CI runs it on both. In the middle of the fades of both
/// layers, during `reload`, in the mix of `walk` and `run`, during the shot, in the fade after
/// `reload`, and with `death` held; and the places of the bones, which the hash does not have.
#[test]
fn the_recorded_state_and_bones_of_a_run_are_the_same_everywhere() {
    for (file, wanted, bones) in [
        (
            SOLDIER,
            [
                0xca1de175f9b39907,
                0x44aee9d844e5c96b,
                0x48e0965a75df25b5,
                0xd925cadb5a8755b2,
                0x553b0c625ea05048,
                0xa03a462d8038e389,
                0x7463ce65fc83a9d4,
            ],
            0x80f5775c53ed0e7c,
        ),
        (
            "models/raider_rigged.glb",
            [
                0x31ef43db83a905e0,
                0x44aee9d844e5c96b,
                0xcb2d30a9c4b0cb0c,
                0x25d9d2b6cae4d5d9,
                0x553b0c625ea05048,
                0x86b85a9ff2f73ea1,
                0x7463ce65fc83a9d4,
            ],
            0x11a6c898808c8e66,
        ),
    ] {
        let mut game = stage(file, busy);
        let run = hashes(&mut game, 330);
        let found = [23, 28, 44, 95, 163, 223, 329].map(|step| run[step]);
        let mut hasher = crate::hash::Fnv1a64::new();
        for value in game
            .game()
            .places
            .iter()
            .flatten()
            .flat_map(|p| p.to_array())
        {
            hasher.write(&value.to_bits().to_le_bytes());
        }
        let found = (found, hasher.finish());
        assert_eq!(found, (wanted, bones), "{file}: {found:#x?}");
    }
}

const RIFLE: &str = "models/rifle_parts.glb";

/// Puts the rifle and its magazine into the hand.
fn arm(cx: &mut Tick, who: ObjectId) {
    for (bone, part) in [("weapon", "rifle"), ("magazine", "magazine")] {
        cx.attach(who, bone, RIFLE, Some(part)).expect("attached");
    }
}

/// How many things the character has, and their files and nodes.
fn held(game: &Headless<Stage>) -> Vec<(String, Option<String>)> {
    let who = game.game().who.expect("spawned");
    let things = game.run.app.scene().attached(who);
    let things = things.iter();
    let owned = things.map(|&(_, model, part)| (model.to_string(), part.map(String::from)));
    owned.collect()
}

#[test]
fn a_wrong_bone_file_or_node_names_what_there_is() {
    let mut game = soldier(|cx, who, step| {
        if step != 0 {
            return;
        }
        let refused = |cx: &mut Tick, object, bone, model, part, words: &[&str]| {
            let error = cx.attach(object, bone, model, part).expect_err("refused");
            let error = error.to_string();
            for word in words {
                assert!(error.contains(word), "{error}");
            }
        };
        let none = None;
        let words = ["no bone \"tail\"", "weapon", "magazine", "hips"];
        refused(cx, who, "tail", RIFLE, none, &words);
        let words = ["no part \"stock\"", "rifle", "magazine"];
        refused(cx, who, "weapon", RIFLE, Some("stock"), &words);
        refused(cx, who, "weapon", "models/none.glb", none, &["cannot read"]);
        refused(cx, who, "weapon", "../Cargo.toml", none, &["attaching"]);
        refused(
            cx,
            ObjectId::GROUND,
            "weapon",
            RIFLE,
            none,
            &["no such model"],
        );
        let crate_there = cx.spawn("models/crate.glb", ModelSpawn::at(ORIGIN));
        let crate_there = crate_there.expect("spawned");
        refused(cx, crate_there, "weapon", RIFLE, none, &["has no bones"]);
        assert!(!cx.detach(crate_there, "weapon"));
        assert!(!cx.detach(who, "weapon"));
        assert!(!cx.detach(who, "tail"));
        // One thing a bone, 8 a character.
        let bones = [
            "hips", "spine", "head", "hand.L", "hand.R", "foot.L", "foot.R", "weapon",
        ];
        for bone in bones {
            cx.attach(who, bone, RIFLE, none).expect("attached");
        }
        refused(cx, who, "magazine", RIFLE, none, &["at most 8"]);
        // Another thing at a bone that has one takes its place, also when all are taken.
        cx.attach(who, "weapon", "models/rifle.glb", none)
            .expect("replaced");
        assert!(cx.detach(who, "hips"));
        assert!(!cx.detach(who, "hips"));
        cx.attach(who, "magazine", RIFLE, Some("magazine"))
            .expect("there is room");
    });
    game.steps(2);
    let held = held(&game);
    assert_eq!(held.len(), 8);
    let whole = |file: &str| (file.to_string(), None);
    assert!(held.contains(&whole("models/rifle.glb")));
    assert!(held.contains(&(RIFLE.to_string(), Some("magazine".to_string()))));
}

#[test]
fn attached_things_are_no_objects_and_not_in_the_hash() {
    let bare = |cx: &mut Tick, who: ObjectId, step: u32| {
        if step == 0 {
            play(cx, who, "walk", LOOP);
        }
    };
    let armed = |cx: &mut Tick, who: ObjectId, step: u32| {
        if step == 0 {
            play(cx, who, "walk", LOOP);
        }
        // The same call in every step changes nothing.
        arm(cx, who);
        assert_eq!(cx.objects().count(), 1);
        // Across the rifle: only the character could be in the way.
        let weapon = place(cx, who, "weapon") + Vec3::X * 0.2;
        let ray = cx.ray(weapon - Vec3::Z * 3.0, Vec3::Z, 6.0, Some(who));
        assert_eq!(ray, None);
    };
    let mut one = soldier(bare);
    let mut other = soldier(armed);
    for _ in 0..20 {
        one.steps(1);
        other.steps(1);
        assert_eq!(one.state_hash(), other.state_hash());
    }
    assert_eq!(held(&other).len(), 2);
    assert_eq!(one.game().places, other.game().places);
}

#[test]
fn attached_things_go_with_their_character_and_with_a_restart() {
    let mut game = soldier(|cx, who, step| match step {
        0 => arm(cx, who),
        2 => {
            assert!(cx.remove(who));
        }
        _ => {}
    });
    game.steps(2);
    assert_eq!(held(&game).len(), 2);
    game.steps(2);
    assert_eq!(held(&game), []);

    let mut game = soldier(|cx, who, step| {
        if step == 0 {
            arm(cx, who);
        }
    });
    game.steps(2);
    let before = game.game().who.expect("spawned");
    assert_eq!(game.run.app.scene().attached(before).len(), 2);
    game.run.app.restart();
    assert_eq!(game.run.app.scene().attached(before), []);
}

/// A walking character (step G6) is one of the models: it plays clips and holds things.
struct Walker(Option<ObjectId>);

impl Game for Walker {
    fn start(&mut self, cx: &mut Tick) {
        let spawn = CharacterSpawn::at(Vec3::ZERO);
        let who = cx.spawn_character(Some(SOLDIER), spawn).expect("it is");
        play(cx, who, "walk", LOOP);
        arm(cx, who);
        self.0 = Some(who);
    }

    fn tick(&mut self, cx: &mut Tick) {
        assert!(cx.walk(self.0.expect("spawned"), Vec3::X));
    }
}

#[test]
fn a_walking_character_plays_clips_and_holds_things() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let program = Program::new("walker").assets(assets);
    let mut game = program.headless(Walker(None)).expect("it loads");
    let weapon = |game: &Headless<Walker>| {
        let who = game.game().0.expect("spawned");
        let scene = game.run.app.scene();
        assert_eq!(scene.attached(who).len(), 2);
        scene.bone_pose(who, "weapon").expect("a bone").position
    };
    game.steps(1);
    let first = weapon(&game);
    let hash = game.state_hash();
    game.steps(60);
    // It has walked about a metre, and its rifle with it.
    assert!(weapon(&game).x - first.x > 0.8);
    assert_ne!(game.state_hash(), hash);
}

/// What `who` is seen in. The scene of a game without a window has no picture to look at.
fn seen(game: &Headless<Stage>, who: ObjectId) -> SeenIn {
    game.run.app.scene().seen_in(who)
}

#[test]
fn what_a_character_is_seen_in_is_not_in_the_hash() {
    let shown = |cx: &mut Tick, who: ObjectId, step: u32| {
        if step == 0 {
            play(cx, who, "walk", LOOP);
        }
        let kinds = [SeenIn::Picture, SeenIn::Shadow, SeenIn::Both];
        assert!(cx.set_seen_in(who, kinds[step as usize % 3]));
        // It is still hit.
        let ray = cx.ray(Vec3::new(0.0, 1.0, 5.0), Vec3::NEG_Z, 10.0, None);
        assert_eq!(ray.and_then(|hit| hit.object), Some(who));
    };
    let mut one = soldier(|cx, who, step| {
        if step == 0 {
            play(cx, who, "walk", LOOP);
        }
    });
    let mut other = soldier(shown);
    let mut found = Vec::new();
    for _ in 0..6 {
        one.steps(1);
        other.steps(1);
        assert_eq!(one.state_hash(), other.state_hash());
        found.push(seen(&other, other.game().who.expect("spawned")));
    }
    for kind in [SeenIn::Picture, SeenIn::Shadow, SeenIn::Both] {
        assert!(found.contains(&kind), "{found:?}");
    }
}

#[test]
fn what_a_character_is_seen_in_ends_with_it_and_with_a_restart() {
    let mut game = soldier(|cx, who, step| match step {
        0 => assert!(cx.set_seen_in(who, SeenIn::Shadow)),
        2 => {
            assert!(cx.remove(who));
            assert!(!cx.set_seen_in(who, SeenIn::Picture));
            assert!(!cx.set_seen_in(ObjectId::GROUND, SeenIn::Picture));
        }
        _ => {}
    });
    game.steps(2);
    let who = game.game().who.expect("spawned");
    assert_eq!(seen(&game, who), SeenIn::Shadow);
    game.steps(2);
    assert_eq!(seen(&game, who), SeenIn::Both);

    let mut game = soldier(|cx, who, step| {
        if step == 0 {
            assert!(cx.set_seen_in(who, SeenIn::Picture));
        }
    });
    game.steps(2);
    let before = game.game().who.expect("spawned");
    assert_eq!(seen(&game, before), SeenIn::Picture);
    game.run.app.restart();
    assert_eq!(seen(&game, before), SeenIn::Both);
}
