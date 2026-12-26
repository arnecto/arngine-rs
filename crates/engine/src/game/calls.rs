//! The list of what a script can call (`docs/PLAN_SCRIPTING.md`, 3.2), as plain data: no
//! type of a scripting language. Each row calls the method of `Tick`, `Ui` or `Panel` that
//! a game in Rust uses. `RUST_ONLY` names the methods that have no row and says why; a test
//! fails for a method that is in neither. `docs/SCRIPT_API.md` is made from this list.

use glam::Vec3;

use super::Error;
use super::actions::PlayerId;
use super::animation::{AnimationAdd, AnimationBlend, AnimationLayer, AnimationPlay};
use super::camera::Camera;
use super::context::Tick;
use super::event::TimerId;
use super::objects::{CharacterSpawn, ModelSpawn};
use super::save::SaveValue;
use super::ui::{Panel, Place};
use crate::audio::{PlayParams, SoundId};
use crate::base::Pose;
use crate::effects::{BuiltinEffect, Emission, Emitter, EmitterId};
use crate::model_collider::ColliderKind;
use crate::placement::{euler_degrees, rotation_from_degrees};
use crate::scene::SeenIn;
use crate::screen_look::ScreenEffect;
use crate::world::ObjectId;

/// What an id is of, so that a timer cannot be passed as an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Object,
    Timer,
    Sound,
    Emitter,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Timer => "timer",
            Self::Sound => "sound",
            Self::Emitter => "emitter",
        }
    }
}

/// A value that a call takes or gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CallValue {
    #[default]
    Nothing,
    Bool(bool),
    Number(f64),
    Text(String),
    Vector(Vec3),
    /// Something of the engine, by its number.
    Id(Sort, u32),
    /// One table of values.
    List(Vec<CallValue>),
    /// Several results beside each other, as `Call::gives` lists them.
    Several(Vec<CallValue>),
}

impl CallValue {
    /// The name of its kind, for an error.
    fn kind_name(&self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Bool(_) => "boolean",
            Self::Number(_) => "number",
            Self::Text(_) => "text",
            Self::Vector(_) => "vector",
            Self::Id(sort, _) => sort.name(),
            Self::List(_) | Self::Several(_) => "list",
        }
    }
}

/// The kind of a value, as the reference says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Number,
    Text,
    Vector,
    Id(Sort),
    /// A value of the saved progress: a number, a boolean or a text.
    Plain,
    /// A value of that kind or nothing.
    Maybe(&'static Kind),
    /// A list of values of that kind.
    ListOf(&'static Kind),
    /// A function of the script, which the call runs.
    Function,
}

impl Kind {
    /// Whether an argument of this kind can be `value`.
    fn holds(self, value: &CallValue) -> bool {
        match (self, value) {
            (Self::Bool, CallValue::Bool(_))
            | (Self::Number, CallValue::Number(_))
            | (Self::Text, CallValue::Text(_))
            | (Self::Vector, CallValue::Vector(_))
            | (Self::Maybe(_), CallValue::Nothing) => true,
            (Self::Id(wanted), CallValue::Id(given, _)) => wanted == *given,
            (Self::Plain, value) => matches!(
                value,
                CallValue::Bool(_) | CallValue::Number(_) | CallValue::Text(_)
            ),
            (Self::Maybe(kind), value) => kind.holds(value),
            _ => false,
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Bool => "boolean".to_string(),
            Self::Number => "number".to_string(),
            Self::Text => "text".to_string(),
            Self::Vector => "vector".to_string(),
            Self::Id(sort) => sort.name().to_string(),
            Self::Plain => "number, boolean or text".to_string(),
            Self::Maybe(kind) => format!("{}?", kind.name()),
            Self::ListOf(kind) => format!("list of {}", kind.name()),
            Self::Function => "function".to_string(),
        }
    }
}

/// An argument of a call.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub kind: Kind,
    /// What holds when it is left out; `None` for one that must be there.
    pub default: Option<&'static str>,
}

/// What a panel of a script shows, kept from the step that made it to the frames that draw it.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Text(String),
    Title(String),
    Bar(f32),
    Button { action: String, text: String },
}

impl Shown {
    /// Draws it with the method of `Panel` of its name.
    pub fn show(&self, panel: &mut Panel) {
        match self {
            Self::Text(text) => panel.text(text),
            Self::Title(text) => panel.title(text),
            Self::Bar(filled) => panel.bar(*filled),
            Self::Button { action, text } => panel.button(action, text),
        }
    }
}

type Args<'a> = &'a [CallValue];

/// What a call does.
#[derive(Clone, Copy)]
pub enum Run {
    /// A question: allowed everywhere.
    Ask(fn(&Tick, Args) -> Result<CallValue, Error>),
    /// A command: refused while the script shows its panels (`ui`).
    Do(fn(&mut Tick, Args) -> Result<CallValue, Error>),
    /// One thing of a panel.
    Show(fn(Args) -> Result<Shown, Error>),
    /// A panel; what is in it comes from the function that is its second argument.
    Panel(fn(Args) -> Result<Place, Error>),
}

/// One thing that a script can call.
#[derive(Clone, Copy)]
pub struct Call {
    /// The name of the method of Rust.
    pub name: &'static str,
    pub help: &'static str,
    pub takes: &'static [Param],
    /// Its results, each beside the others.
    pub gives: &'static [Kind],
    /// Whether it can wait for the disk, so that its time is not the script's.
    pub waits: bool,
    pub run: Run,
}

impl Call {
    /// The table in which a script finds it.
    pub fn table(&self) -> &'static str {
        match self.run {
            Run::Ask(_) | Run::Do(_) => "game",
            Run::Show(_) | Run::Panel(_) => "ui",
        }
    }

    fn error(&self, why: impl std::fmt::Display) -> Error {
        Error::new(format!("{}.{}: {why}", self.table(), self.name))
    }

    /// Whether `args` are what `takes` says. A function is not a value: the caller keeps it.
    fn check(&self, args: Args) -> Result<(), Error> {
        let takes = self.takes.iter().filter(|p| p.kind != Kind::Function);
        let count = takes.clone().count();
        if args.len() > count {
            return Err(self.error(format_args!("takes {count} arguments, not {}", args.len())));
        }
        for (index, param) in takes.enumerate() {
            let value = args.get(index).unwrap_or(&CallValue::Nothing);
            let left_out = *value == CallValue::Nothing && param.default.is_some();
            if !left_out && !param.kind.holds(value) {
                return Err(self.error(format_args!(
                    "`{}` must be of kind {}, not {}",
                    param.name,
                    param.kind.name(),
                    value.kind_name()
                )));
            }
        }
        Ok(())
    }

    /// Asks a question (`Run::Ask`).
    pub fn ask(&self, cx: &Tick, args: Args) -> Result<CallValue, Error> {
        self.check(args)?;
        match self.run {
            Run::Ask(run) => run(cx, args).map_err(|why| self.error(why)),
            _ => Err(self.error("is no question")),
        }
    }

    /// Asks or commands.
    pub fn call(&self, cx: &mut Tick, args: Args) -> Result<CallValue, Error> {
        self.check(args)?;
        match self.run {
            Run::Ask(run) => run(cx, args),
            Run::Do(run) => run(cx, args),
            Run::Show(_) | Run::Panel(_) => return Err(self.error("is for `ui` only")),
        }
        .map_err(|why| self.error(why))
    }

    /// What a `Run::Show` call adds to its panel.
    pub fn shown(&self, args: Args) -> Result<Shown, Error> {
        self.check(args)?;
        match self.run {
            Run::Show(run) => run(args).map_err(|why| self.error(why)),
            _ => Err(self.error("shows nothing")),
        }
    }

    /// Where a `Run::Panel` call puts its panel.
    pub fn place(&self, args: Args) -> Result<Place, Error> {
        self.check(args)?;
        match self.run {
            Run::Panel(run) => run(args).map_err(|why| self.error(why)),
            _ => Err(self.error("is no panel")),
        }
    }
}

/// Calls that belong together, under a heading of the reference.
pub struct Topic {
    pub title: &'static str,
    pub calls: &'static [Call],
}

/// All calls, in the order of `TOPICS`.
pub fn calls() -> impl Iterator<Item = &'static Call> {
    TOPICS.iter().flat_map(|topic| topic.calls)
}

/// The methods of Rust that scripts do not have, and why.
pub const RUST_ONLY: &[(&str, &str)] = &[
    (
        "level",
        "`Setup` only: the first level is the project's, and a script changes it with `change_level`",
    ),
    (
        "sound_loop",
        "`Setup` only: a loop is made once, before anything runs, and scripts have no such moment",
    ),
    (
        "set_loop",
        "a script cannot make a loop to change (see `sound_loop`)",
    ),
    (
        "add_effect",
        "an effect built in code; scripts use effect files (`assets/effects`)",
    ),
    ("find_effect", "it gives an effect built in code"),
    (
        "emit_effect",
        "it takes an effect built in code; see `emit`",
    ),
    (
        "start_emitter_of",
        "it takes an effect built in code; see `start_emitter`",
    ),
    ("raw_ui", "egui itself, which is no part of the game API"),
];

// The arguments of a call, after `Call::check`. An error here is one of the list itself.

fn wrong(index: usize) -> Error {
    Error::new(format!("argument {} is not what was expected", index + 1))
}

fn given(args: Args<'_>, index: usize) -> Option<&CallValue> {
    args.get(index)
        .filter(|value| **value != CallValue::Nothing)
}

fn flag(args: Args, index: usize) -> Result<bool, Error> {
    match args.get(index) {
        Some(CallValue::Bool(yes)) => Ok(*yes),
        _ => Err(wrong(index)),
    }
}

fn flag_or(args: Args, index: usize, default: bool) -> Result<bool, Error> {
    given(args, index).map_or(Ok(default), |_| flag(args, index))
}

fn number(args: Args, index: usize) -> Result<f32, Error> {
    match args.get(index) {
        Some(CallValue::Number(number)) => Ok(*number as f32),
        _ => Err(wrong(index)),
    }
}

fn number_or(args: Args, index: usize, default: f32) -> Result<f32, Error> {
    given(args, index).map_or(Ok(default), |_| number(args, index))
}

fn text(args: Args<'_>, index: usize) -> Result<&str, Error> {
    match args.get(index) {
        Some(CallValue::Text(text)) => Ok(text),
        _ => Err(wrong(index)),
    }
}

fn maybe_text(args: Args<'_>, index: usize) -> Result<Option<&str>, Error> {
    given(args, index).map(|_| text(args, index)).transpose()
}

fn vector(args: Args, index: usize) -> Result<Vec3, Error> {
    match args.get(index) {
        Some(CallValue::Vector(vector)) => Ok(*vector),
        _ => Err(wrong(index)),
    }
}

fn vector_or(args: Args, index: usize, default: Vec3) -> Result<Vec3, Error> {
    given(args, index).map_or(Ok(default), |_| vector(args, index))
}

fn id(args: Args, index: usize, sort: Sort) -> Result<u32, Error> {
    match args.get(index) {
        Some(CallValue::Id(of, number)) if *of == sort => Ok(*number),
        _ => Err(wrong(index)),
    }
}

fn object(args: Args, index: usize) -> Result<ObjectId, Error> {
    id(args, index, Sort::Object).map(ObjectId::from_raw)
}

/// The player that a script counts from 1; the first if it is left out.
fn player(args: Args, index: usize) -> Result<PlayerId, Error> {
    let number = number_or(args, index, 1.0)?;
    if number.fract() != 0.0 || !(1.0..=4.0).contains(&number) {
        return Err(Error::new("`player` must be 1, 2, 3 or 4"));
    }
    Ok(PlayerId::from_index(number as u8 - 1))
}

/// The layer of a character that a script means; the lower one if it is left out.
fn layer(args: Args, index: usize) -> Result<AnimationLayer, Error> {
    let Some(name) = maybe_text(args, index)? else {
        return Ok(AnimationLayer::Lower);
    };
    let found = AnimationLayer::ALL.into_iter().find(|l| l.name() == name);
    found.ok_or_else(|| Error::new("`layer` must be \"lower\", \"upper\" or \"added\""))
}

/// The loop that `play_animation` mixes in: its name and its weight belong together.
fn blend(args: Args<'_>, clip: usize, weight: usize) -> Result<Option<AnimationBlend<'_>>, Error> {
    match (maybe_text(args, clip)?, given(args, weight)) {
        (None, None) => Ok(None),
        (Some(clip), Some(_)) => Ok(Some(AnimationBlend {
            clip,
            weight: number(args, weight)?,
        })),
        (Some(_), None) => Err(Error::new("`blend` needs a `weight` from 0 to 1")),
        (None, Some(_)) => Err(Error::new(
            "`weight` needs the name of a second loop, `blend`",
        )),
    }
}

/// A rotation as a script writes it: yaw, pitch and roll in degrees, as the editor has them.
fn rotation(degrees: Vec3) -> Result<glam::Quat, Error> {
    if !degrees.is_finite() {
        return Err(Error::new("`rotation` must be of numbers"));
    }
    Ok(rotation_from_degrees(degrees.to_array()))
}

fn optional(object: Option<ObjectId>) -> CallValue {
    object.map_or(CallValue::Nothing, object_value)
}

fn object_value(object: ObjectId) -> CallValue {
    CallValue::Id(Sort::Object, object.raw())
}

/// A place and how something is turned there, as `rotation` reads it.
fn placed(pose: Option<Pose>) -> CallValue {
    pose.map_or(CallValue::Nothing, |pose| {
        CallValue::Several(vec![
            CallValue::Vector(pose.position),
            CallValue::Vector(Vec3::from_array(euler_degrees(pose.rotation))),
        ])
    })
}

fn done(result: Result<(), Error>) -> Result<CallValue, Error> {
    result.map(|()| CallValue::Nothing)
}

fn nothing() -> Result<CallValue, Error> {
    Ok(CallValue::Nothing)
}

fn yes(yes: bool) -> Result<CallValue, Error> {
    Ok(CallValue::Bool(yes))
}

fn amount(number: f32) -> Result<CallValue, Error> {
    Ok(CallValue::Number(number.into()))
}

// What the rows are written with.

const fn need(name: &'static str, kind: Kind) -> Param {
    Param {
        name,
        kind,
        default: None,
    }
}

const fn may(name: &'static str, kind: Kind, default: &'static str) -> Param {
    Param {
        name,
        kind,
        default: Some(default),
    }
}

const fn row(
    name: &'static str,
    takes: &'static [Param],
    gives: &'static [Kind],
    run: Run,
    help: &'static str,
) -> Call {
    Call {
        name,
        help,
        takes,
        gives,
        waits: false,
        run,
    }
}

/// A row whose call can wait for the disk.
const fn slow(call: Call) -> Call {
    Call {
        waits: true,
        ..call
    }
}

const OBJECT: Kind = Kind::Id(Sort::Object);
const TIMER: Kind = Kind::Id(Sort::Timer);
const SOUND: Kind = Kind::Id(Sort::Sound);
const EMITTER: Kind = Kind::Id(Sort::Emitter);
const PLAYER: Param = may("player", Kind::Number, "the first player, 1");

pub static TOPICS: &[Topic] = &[
    Topic {
        title: "Finding objects and zones",
        calls: &[
            row(
                "object",
                &[need("name", Kind::Text)],
                &[Kind::Maybe(&OBJECT)],
                Run::Ask(|cx, a| Ok(optional(cx.object(text(a, 0)?)))),
                "The object with this name in the editor's list, for example \"wall 2\".",
            ),
            row(
                "objects",
                &[],
                &[Kind::ListOf(&OBJECT)],
                Run::Ask(|cx, _| Ok(CallValue::List(cx.objects().map(object_value).collect()))),
                "All objects of the running level, zones not among them: those of the level in \
                 their order, then the spawned ones.",
            ),
            row(
                "zone",
                &[need("name", Kind::Text)],
                &[Kind::Maybe(&OBJECT)],
                Run::Ask(|cx, a| Ok(optional(cx.zone(text(a, 0)?)))),
                "The zone with this name. A start point of a map from Blender is a zone too, \
                 called `spawn_1`, `spawn_2` and so on: `pose` gives the point and the way one \
                 faces there.",
            ),
            row(
                "name",
                &[need("object", OBJECT)],
                &[Kind::Maybe(&Kind::Text)],
                Run::Ask(|cx, a| {
                    let name = cx.name(object(a, 0)?);
                    Ok(name.map_or(CallValue::Nothing, CallValue::Text))
                }),
                "The name of an object in the editor's list, the reverse of `object`.",
            ),
            row(
                "kind",
                &[need("object", OBJECT)],
                &[Kind::Maybe(&Kind::Text)],
                Run::Ask(|cx, a| {
                    let kind = cx.kind(object(a, 0)?);
                    Ok(kind.map_or(CallValue::Nothing, |kind| CallValue::Text(kind.into())))
                }),
                "The kind of an object, as level files call it, for example `wall` or `model`.",
            ),
            row(
                "model_of",
                &[need("object", OBJECT)],
                &[Kind::Maybe(&Kind::Text)],
                Run::Ask(|cx, a| {
                    let model = cx.model_of(object(a, 0)?);
                    Ok(model.map_or(CallValue::Nothing, |path| CallValue::Text(path.into())))
                }),
                "The model file of an object, relative to `assets`; nothing for one that is no \
                 model.",
            ),
        ],
    },
    Topic {
        title: "Where things are and how they move",
        calls: &[
            row(
                "pose",
                &[need("object", OBJECT)],
                &[Kind::Maybe(&Kind::Vector), Kind::Maybe(&Kind::Vector)],
                Run::Ask(|cx, a| Ok(placed(cx.pose(object(a, 0)?)))),
                "Where an object or a zone is (metres, y up) and how it is turned: yaw, pitch \
                 and roll in degrees, as the editor shows them.",
            ),
            row(
                "velocity",
                &[need("object", OBJECT)],
                &[Kind::Maybe(&Kind::Vector), Kind::Maybe(&Kind::Vector)],
                Run::Ask(|cx, a| {
                    let velocity = cx.velocity(object(a, 0)?);
                    Ok(velocity.map_or(CallValue::Nothing, |velocity| {
                        CallValue::Several(vec![
                            CallValue::Vector(velocity.linear),
                            CallValue::Vector(velocity.angular),
                        ])
                    }))
                }),
                "How fast an object moves (m/s) and turns (the axis it turns about, as long as \
                 the speed in radians a second); nothing for what has no velocity.",
            ),
            row(
                "is_movable",
                &[need("object", OBJECT)],
                &[Kind::Bool],
                Run::Ask(|cx, a| yes(cx.is_movable(object(a, 0)?))),
                "Whether forces move it: a movable model, or what a module moves.",
            ),
            row(
                "is_inside",
                &[need("zone", OBJECT), need("object", OBJECT)],
                &[Kind::Bool],
                Run::Ask(|cx, a| yes(cx.is_inside(object(a, 0)?, object(a, 1)?))),
                "Whether an object is in a zone, by the events there have been.",
            ),
            row(
                "ray",
                &[
                    need("from", Kind::Vector),
                    need("direction", Kind::Vector),
                    need("max_distance", Kind::Number),
                    may("ignore", OBJECT, "nothing is left out"),
                ],
                &[
                    Kind::Maybe(&Kind::Vector),
                    Kind::Maybe(&Kind::Vector),
                    Kind::Maybe(&Kind::Number),
                    Kind::Maybe(&OBJECT),
                ],
                Run::Ask(|cx, a| {
                    let ignore = given(a, 3).map(|_| object(a, 3)).transpose()?;
                    let hit = cx.ray(vector(a, 0)?, vector(a, 1)?, number(a, 2)?, ignore);
                    Ok(hit.map_or(CallValue::Nothing, |hit| {
                        CallValue::Several(vec![
                            CallValue::Vector(hit.point),
                            CallValue::Vector(hit.normal),
                            CallValue::Number(hit.distance.into()),
                            optional(hit.object),
                        ])
                    }))
                }),
                "The first thing that a ray from `from` along `direction` hits within \
                 `max_distance` metres. It gives the point, the way out of the surface there, \
                 the distance and the object, which is nothing for the ground; all are nothing \
                 if it hits nothing.",
            ),
        ],
    },
    Topic {
        title: "Changing the level",
        calls: &[
            slow(row(
                "spawn",
                &[
                    need("model", Kind::Text),
                    need("position", Kind::Vector),
                    may("movable", Kind::Bool, "false: it stands still"),
                    may("scale", Kind::Number, "1; from 0.1 to 10"),
                    may("collider", Kind::Text, "\"box\"; or \"hull\" or \"mesh\""),
                    may("rotation", Kind::Vector, "not turned"),
                ],
                &[OBJECT],
                Run::Do(|cx, a| {
                    let collider = match given(a, 4).map(|_| text(a, 4)).transpose()? {
                        None | Some("box") => ColliderKind::Box,
                        Some("hull") => ColliderKind::Hull,
                        Some("mesh") => ColliderKind::Mesh,
                        Some(_) => {
                            let why = "`collider` must be \"box\", \"hull\" or \"mesh\"";
                            return Err(Error::new(why));
                        }
                    };
                    let spawn = ModelSpawn {
                        pose: Pose {
                            position: vector(a, 1)?,
                            rotation: rotation(vector_or(a, 5, Vec3::ZERO)?)?,
                        },
                        scale: number_or(a, 3, 1.0)?,
                        collider,
                        movable: given(a, 2).map_or(Ok(false), |_| flag(a, 2))?,
                    };
                    cx.spawn(text(a, 0)?, spawn).map(object_value)
                }),
                "Puts a model (`.glb` or `.gltf`, relative to `assets`) into the running level. \
                 It is gone after a restart; the level file is not changed. An error for a file \
                 that is missing or broken, and when there are 500 models.",
            )),
            row(
                "remove",
                &[need("object", OBJECT)],
                &[Kind::Bool],
                Run::Do(|cx, a| yes(cx.remove(object(a, 0)?))),
                "Takes an object out of the running level; a restart brings it back. False for \
                 an object of a module, a zone, the ground and what is gone already.",
            ),
            row(
                "set_solid",
                &[need("object", OBJECT), need("solid", Kind::Bool)],
                &[Kind::Bool],
                Run::Do(|cx, a| yes(cx.set_solid(object(a, 0)?, flag(a, 1)?))),
                "Lets a spawned still model be hit and in the way, as it is at first, or be only \
                 seen: rays and characters go through it, for example through a rifle in the \
                 hands. False for anything else, such as a movable model or one of the level.",
            ),
            row(
                "set_seen_in",
                &[need("object", OBJECT), need("seen_in", Kind::Text)],
                &[Kind::Bool],
                Run::Do(|cx, a| {
                    let seen = match text(a, 1)? {
                        "both" => SeenIn::Both,
                        "picture" => SeenIn::Picture,
                        "shadow" => SeenIn::Shadow,
                        _ => {
                            let why = "`seen_in` must be \"both\", \"picture\" or \"shadow\"";
                            return Err(Error::new(why));
                        }
                    };
                    yes(cx.set_seen_in(object(a, 0)?, seen))
                }),
                "Shows a model and what is at its bones in \"both\" the picture and the shadows, \
                 as it is at first, only in the \"picture\", without a shadow, or only as a \
                 \"shadow\". For a view through the eyes of the player: the hands are seen only \
                 in the picture, and a whole body at the feet casts the shadow. Rays and bodies \
                 do not notice it. False for an object that shows no model.",
            ),
            row(
                "place",
                &[
                    need("object", OBJECT),
                    need("position", Kind::Vector),
                    may("rotation", Kind::Vector, "it stays turned as it is"),
                ],
                &[Kind::Bool],
                Run::Do(|cx, a| {
                    let (target, position) = (object(a, 0)?, vector(a, 1)?);
                    let rotation = match given(a, 2) {
                        Some(_) => rotation(vector(a, 2)?)?,
                        None => match cx.pose(target) {
                            Some(pose) => pose.rotation,
                            None => return yes(false),
                        },
                    };
                    yes(cx.place(target, Pose { position, rotation }))
                }),
                "Puts an object somewhere else at once, pushing nothing. Rotation as `pose` \
                 gives it. False if it cannot be moved.",
            ),
            row(
                "apply_impulse",
                &[need("object", OBJECT), need("impulse", Kind::Vector)],
                &[Kind::Bool],
                Run::Do(|cx, a| yes(cx.apply_impulse(object(a, 0)?, vector(a, 1)?))),
                "Gives a movable model a push (newton seconds) at its centre of mass. False for \
                 anything else, such as a still model.",
            ),
            row(
                "apply_impulse_at",
                &[
                    need("object", OBJECT),
                    need("impulse", Kind::Vector),
                    need("point", Kind::Vector),
                ],
                &[Kind::Bool],
                Run::Do(|cx, a| {
                    let (target, impulse) = (object(a, 0)?, vector(a, 1)?);
                    yes(cx.apply_impulse_at(target, impulse, vector(a, 2)?))
                }),
                "`apply_impulse` at a point of the world, which also turns the model.",
            ),
            row(
                "restart_level",
                &[],
                &[],
                Run::Do(|cx, _| {
                    cx.restart_level();
                    nothing()
                }),
                "Puts the level back to its beginning, after this step.",
            ),
            row(
                "change_level",
                &[need("name", Kind::Text)],
                &[],
                Run::Do(|cx, a| done(cx.change_level(text(a, 0)?))),
                "Changes to the level of this name after this step. An error if there is no \
                 such file.",
            ),
        ],
    },
    Topic {
        title: "Characters that walk",
        calls: &[
            slow(row(
                "spawn_character",
                &[
                    need("position", Kind::Vector),
                    may("yaw", Kind::Number, "0: it faces +x"),
                    may("model", Kind::Text, "nothing is seen of it"),
                    may("height", Kind::Number, "1.8; from 0.5 to 3"),
                    may("radius", Kind::Number, "0.3; from 0.1 to 1"),
                    may("step", Kind::Number, "0.35; from 0 to 1"),
                    may("slope", Kind::Number, "45; from 0 to 80"),
                    may("push", Kind::Number, "1000; from 0 to 10000"),
                ],
                &[OBJECT],
                Run::Do(|cx, a| {
                    let usual = CharacterSpawn::at(vector(a, 0)?);
                    let spawn = CharacterSpawn {
                        yaw: number_or(a, 1, usual.yaw)?,
                        height: number_or(a, 3, usual.height)?,
                        radius: number_or(a, 4, usual.radius)?,
                        step: number_or(a, 5, usual.step)?,
                        slope: number_or(a, 6, usual.slope)?,
                        push: number_or(a, 7, usual.push)?,
                        ..usual
                    };
                    let model = given(a, 2).map(|_| text(a, 2)).transpose()?;
                    cx.spawn_character(model, spawn).map(object_value)
                }),
                "Puts a character into the running level, its feet at `position`: an upright \
                 body that goes where `walk` says, stands on floors, falls, climbs small steps \
                 and slopes and does not go through things. It is an object: `pose` and `place` \
                 are about its feet, rays hit it (leave it out with `ignore` when you aim \
                 through its eyes), zones notice its middle, and it is gone after a restart. \
                 `model` is a file as for `spawn`. `step` is the highest step (metres) and \
                 `slope` the steepest slope (degrees) that it walks up, `push` the force \
                 (newtons) with which it moves movable models out of its way. An error for a \
                 value outside its limits, a missing model, and when there are 64 characters.",
            )),
            row(
                "walk",
                &[need("character", OBJECT), need("velocity", Kind::Vector)],
                &[Kind::Bool],
                Run::Do(|cx, a| yes(cx.walk(object(a, 0)?, vector(a, 1)?))),
                "Lets a character go with this velocity (m/s, at most 50) until it is called \
                 again; only the horizontal part counts. On the ground it has that velocity at \
                 once, in the air little by little. `velocity` tells how it really moves. False \
                 for what is no character.",
            ),
            row(
                "jump",
                &[
                    need("character", OBJECT),
                    may("height", Kind::Number, "1; at most 20"),
                ],
                &[Kind::Bool],
                Run::Do(|cx, a| yes(cx.jump(object(a, 0)?, number_or(a, 1, 1.0)?))),
                "Lets a character jump so many metres high. False if it does not: it jumps only \
                 from the ground.",
            ),
            row(
                "turn",
                &[need("character", OBJECT), need("yaw", Kind::Number)],
                &[Kind::Bool],
                Run::Do(|cx, a| yes(cx.turn(object(a, 0)?, number(a, 1)?))),
                "Turns a character so that it, and its model, faces `game.direction(yaw, 0)`. \
                 Where it goes is a matter of `walk`. False for what is no character.",
            ),
            row(
                "on_ground",
                &[need("character", OBJECT)],
                &[Kind::Bool],
                Run::Ask(|cx, a| yes(cx.on_ground(object(a, 0)?))),
                "Whether a character stood on something after the last step.",
            ),
        ],
    },
    Topic {
        title: "Animations and things in the hand",
        calls: &[
            row(
                "play_animation",
                &[
                    need("object", OBJECT),
                    need("clip", Kind::Text),
                    may("looped", Kind::Bool, "true"),
                    may("speed", Kind::Number, "1; from -4 to 4, below 0 backwards"),
                    may("fade", Kind::Number, "0.15 seconds"),
                    may(
                        "from_bone",
                        Kind::Text,
                        "the whole body, in the layer \"lower\"",
                    ),
                    may("blend", Kind::Text, "only `clip` plays"),
                    may(
                        "weight",
                        Kind::Number,
                        "it goes with `blend`, and only with it",
                    ),
                ],
                &[],
                Run::Do(|cx, a| {
                    let usual = AnimationPlay::default();
                    let play = AnimationPlay {
                        looped: flag_or(a, 2, usual.looped)?,
                        speed: number_or(a, 3, usual.speed)?,
                        fade: number_or(a, 4, usual.fade)?,
                        from_bone: maybe_text(a, 5)?,
                        blend: blend(a, 6, 7)?,
                    };
                    done(cx.play_animation(object(a, 0)?, text(a, 1)?, play))
                }),
                "Plays a clip of its file on a model with bones, from the pose that it has now \
                 and in place: where the character goes is a matter of `walk` or `place`. A loop \
                 that plays already goes on and only gets the new speed and weight, so this can \
                 be called in every step; any other clip begins anew. With `looped` false it \
                 plays once, and `animation_done` tells when it is over. With `from_bone` it \
                 plays in the layer \"upper\" and moves only this bone and what hangs on it, \
                 over what the rest of the body does: \"spine\" for a `reload` while walking. \
                 `blend` is a second loop that is mixed in, and `weight` how much of it, from 0 \
                 to 1: `game.play_animation(me, \"walk\", true, 1, nil, nil, \"run\", 0.5)`. Both \
                 keep the same share of their rounds. An error for a model without bones, a \
                 clip or bone that the file does not have (it names those that there are), and \
                 a number outside its limits.",
            ),
            row(
                "add_animation",
                &[
                    need("object", OBJECT),
                    need("clip", Kind::Text),
                    may("looped", Kind::Bool, "false"),
                    may("speed", Kind::Number, "1; from -4 to 4, below 0 backwards"),
                    may("fade", Kind::Number, "0.05 seconds"),
                    may("from_bone", Kind::Text, "the whole body"),
                    may("weight", Kind::Number, "1, all of it; from 0"),
                ],
                &[],
                Run::Do(|cx, a| {
                    let usual = AnimationAdd::default();
                    let add = AnimationAdd {
                        looped: flag_or(a, 2, usual.looped)?,
                        speed: number_or(a, 3, usual.speed)?,
                        fade: number_or(a, 4, usual.fade)?,
                        from_bone: maybe_text(a, 5)?,
                        weight: number_or(a, 6, usual.weight)?,
                    };
                    done(cx.add_animation(object(a, 0)?, text(a, 1)?, add))
                }),
                "Adds the movement of a clip, in the layer \"added\", to whatever the character \
                 plays, for example the recoil of `shoot` while it walks. There is one such clip \
                 at a time, and a new one takes its place. If it is not looped it ends by itself, \
                 and `animation_done` tells when. Errors as for `play_animation`.",
            ),
            row(
                "stop_animation",
                &[
                    need("object", OBJECT),
                    may("layer", Kind::Text, "\"lower\"; or \"upper\" or \"added\""),
                    may("fade", Kind::Number, "0.15 seconds"),
                ],
                &[Kind::Bool],
                Run::Do(|cx, a| {
                    let fade = number_or(a, 2, AnimationPlay::default().fade)?;
                    yes(cx.stop_animation(object(a, 0)?, layer(a, 1)?, fade))
                }),
                "Ends what a layer of a character plays; there is no `animation_done` for it. \
                 Without the upper layer the body does what the lower one does, and without \
                 that it stands as it was modelled. False if the layer plays nothing, and for a \
                 fade below 0.",
            ),
            row(
                "animation",
                &[
                    need("object", OBJECT),
                    may("layer", Kind::Text, "\"lower\"; or \"upper\" or \"added\""),
                ],
                &[
                    Kind::Maybe(&Kind::Text),
                    Kind::Maybe(&Kind::Number),
                    Kind::Maybe(&Kind::Number),
                ],
                Run::Ask(|cx, a| {
                    let now = cx.animation(object(a, 0)?, layer(a, 1)?);
                    Ok(now.map_or(CallValue::Nothing, |now| {
                        CallValue::Several(vec![
                            CallValue::Text(now.clip.into()),
                            CallValue::Number(now.time.into()),
                            CallValue::Number(now.length.into()),
                        ])
                    }))
                }),
                "The clip that a layer of a character plays, or whose last pose it holds, where \
                 in the clip it is and how long the clip is, in seconds at a speed of 1. Of two \
                 loops that are mixed it is the first. Nothing for a layer that plays nothing, \
                 also while it fades out.",
            ),
            row(
                "bone_pose",
                &[need("object", OBJECT), need("bone", Kind::Text)],
                &[Kind::Maybe(&Kind::Vector), Kind::Maybe(&Kind::Vector)],
                Run::Ask(|cx, a| Ok(placed(cx.bone_pose(object(a, 0)?, text(a, 1)?)))),
                "Where a bone of a character is in the world now, and how it is turned, as \
                 `pose` tells it: for a flash at the muzzle or a thing that falls from the hand. \
                 Let shots begin at the camera or the body and not here, so that no animation \
                 changes who is hit. Nothing for a model without bones and a bone that its file \
                 does not have.",
            ),
            slow(row(
                "attach",
                &[
                    need("object", OBJECT),
                    need("bone", Kind::Text),
                    need("model", Kind::Text),
                    may("part", Kind::Text, "the whole file"),
                ],
                &[],
                Run::Do(|cx, a| {
                    let (bone, model) = (text(a, 1)?, text(a, 2)?);
                    done(cx.attach(object(a, 0)?, bone, model, maybe_text(a, 3)?))
                }),
                "Shows a model at a bone of a character, for example a rifle in its hand, until \
                 `detach`: a file as for `spawn`, or only its node `part`. It takes the place of \
                 what was at that bone, and the same call again changes nothing. It is only \
                 seen: no object, and nothing hits it. To drop it, detach it and `spawn` a \
                 movable model at `bone_pose`. An error for a model without bones, a bone, file \
                 or part that there is not (it names the bones and parts that there are), and \
                 for a ninth thing on one character.",
            )),
            row(
                "detach",
                &[need("object", OBJECT), need("bone", Kind::Text)],
                &[Kind::Bool],
                Run::Do(|cx, a| yes(cx.detach(object(a, 0)?, text(a, 1)?))),
                "Takes away what `attach` has put at a bone. False if there was nothing.",
            ),
        ],
    },
    Topic {
        title: "Input",
        calls: &[
            row(
                "down",
                &[need("action", Kind::Text), PLAYER],
                &[Kind::Bool],
                Run::Ask(|cx, a| yes(cx.down(player(a, 1)?, text(a, 0)?))),
                "Whether a player holds an action. One that the program does not have is never \
                 held.",
            ),
            row(
                "pressed",
                &[need("action", Kind::Text), PLAYER],
                &[Kind::Bool],
                Run::Ask(|cx, a| yes(cx.pressed(player(a, 1)?, text(a, 0)?))),
                "Whether a player has begun an action since the last step: once for one press \
                 of its key or click of its button.",
            ),
            row(
                "axis",
                &[
                    need("negative", Kind::Text),
                    need("positive", Kind::Text),
                    PLAYER,
                ],
                &[Kind::Number],
                Run::Ask(|cx, a| amount(cx.axis(player(a, 2)?, text(a, 0)?, text(a, 1)?))),
                "-1 while the action `negative` is held, 1 for `positive`, 0 for both or \
                 neither.",
            ),
            row(
                "look",
                &[PLAYER],
                &[Kind::Number, Kind::Number],
                Run::Ask(|cx, a| {
                    let turn = cx.look(player(a, 0)?);
                    Ok(CallValue::Several(vec![
                        CallValue::Number(turn.x.into()),
                        CallValue::Number(turn.y.into()),
                    ]))
                }),
                "How far a player turned the view with the mouse since the last step, in \
                 degrees: to the right, and up. It counts only while the game has the mouse \
                 (`capture_mouse`). For a mouse that turns faster or slower, multiply it.",
            ),
            row(
                "capture_mouse",
                &[need("captured", Kind::Bool)],
                &[],
                Run::Do(|cx, a| {
                    cx.capture_mouse(flag(a, 0)?);
                    nothing()
                }),
                "Takes the mouse for the game, or with false gives it back: the cursor is \
                 hidden and its movement is `look`. The player has it back at once in the pause \
                 (Esc), in the editor and in another window, which pauses the game; it is taken \
                 again when the game goes on. A start of the level gives it back, so `start` is \
                 a place for this.",
            ),
            row(
                "mouse_captured",
                &[],
                &[Kind::Bool],
                Run::Ask(|cx, _| yes(cx.mouse_captured())),
                "Whether the game has taken the mouse with `capture_mouse`, also while it is \
                 paused.",
            ),
        ],
    },
    Topic {
        title: "Time, chance and the game",
        calls: &[
            row(
                "time",
                &[],
                &[Kind::Number],
                Run::Ask(|cx, _| amount(cx.time())),
                "Seconds of the simulation since the level began; they stand while paused.",
            ),
            row(
                "start_timer",
                &[
                    need("seconds", Kind::Number),
                    may("name", Kind::Text, "the timer has none"),
                ],
                &[TIMER],
                // The name is for whoever calls the script's handler; the engine has only the id.
                Run::Do(|cx, a| {
                    let timer = cx.start_timer(number(a, 0)?);
                    Ok(CallValue::Id(Sort::Timer, timer.0))
                }),
                "Starts a timer of so many seconds of the simulation. When they are over, the \
                 handler `timer` is called with the name.",
            ),
            row(
                "stop_timer",
                &[need("timer", TIMER)],
                &[],
                Run::Do(|cx, a| {
                    cx.stop_timer(TimerId(id(a, 0, Sort::Timer)?));
                    nothing()
                }),
                "Stops a timer; it then never reports.",
            ),
            row(
                "time_left",
                &[need("timer", TIMER)],
                &[Kind::Number],
                Run::Ask(|cx, a| amount(cx.time_left(TimerId(id(a, 0, Sort::Timer)?)))),
                "How long a timer still runs, in seconds; 0 when it is done or stopped.",
            ),
            row(
                "random",
                &[],
                &[Kind::Number],
                Run::Do(|cx, _| amount(cx.random())),
                "A number from 0 up to, but not, 1. The numbers are the same, in the same \
                 order, after every start of a level.",
            ),
            row(
                "paused",
                &[],
                &[Kind::Bool],
                Run::Ask(|cx, _| yes(cx.paused())),
                "Whether the game is paused.",
            ),
            row(
                "pause",
                &[need("paused", Kind::Bool)],
                &[],
                Run::Do(|cx, a| {
                    cx.pause(flag(a, 0)?);
                    nothing()
                }),
                "Pauses the game, or with false lets it go on, from the next step on.",
            ),
            row(
                "quit",
                &[],
                &[],
                Run::Do(|cx, _| {
                    cx.quit();
                    nothing()
                }),
                "Ends the program.",
            ),
        ],
    },
    Topic {
        title: "Saved progress",
        calls: &[
            row(
                "save",
                &[need("key", Kind::Text), need("value", Kind::Plain)],
                &[],
                Run::Do(|cx, a| {
                    let key = text(a, 0)?;
                    match a.get(1) {
                        Some(CallValue::Bool(value)) => done(cx.save(key, *value)),
                        Some(CallValue::Number(value)) => done(cx.save(key, *value)),
                        Some(CallValue::Text(value)) => {
                            done(cx.save(key, SaveValue::Text(value.clone())))
                        }
                        _ => Err(wrong(1)),
                    }
                }),
                "Keeps a value for the next run of the program. A key has 1 to 64 bytes, a \
                 text at most 512, and there are at most 256 values.",
            ),
            row(
                "saved",
                &[need("key", Kind::Text)],
                &[Kind::Maybe(&Kind::Plain)],
                Run::Ask(|cx, a| {
                    Ok(match cx.saved(text(a, 0)?) {
                        Some(SaveValue::Bool(value)) => CallValue::Bool(value),
                        Some(SaveValue::Number(value)) => CallValue::Number(value),
                        Some(SaveValue::Text(value)) => CallValue::Text(value),
                        None => CallValue::Nothing,
                    })
                }),
                "A value of the saved progress; nothing if there is none of this key.",
            ),
            row(
                "forget_saved",
                &[need("key", Kind::Text)],
                &[],
                Run::Do(|cx, a| {
                    cx.forget_saved(text(a, 0)?);
                    nothing()
                }),
                "Takes a value out of the saved progress.",
            ),
            slow(row(
                "write_save",
                &[],
                &[],
                Run::Do(|cx, _| done(cx.write_save())),
                "Writes the saved progress to the disk now. It is written anyway when the game \
                 is paused, restarts, changes the level or ends, so this is for moments, not \
                 for every step.",
            )),
        ],
    },
    Topic {
        title: "Camera",
        calls: &[
            row(
                "set_camera",
                &[
                    need("eye", Kind::Vector),
                    need("target", Kind::Vector),
                    may("fov", Kind::Number, "60"),
                    may("roll", Kind::Number, "0, upright"),
                ],
                &[],
                Run::Do(|cx, a| {
                    let camera = Camera::at(vector(a, 0)?, vector(a, 1)?);
                    let camera = camera.fov(number_or(a, 2, camera.fov)?);
                    done(cx.set_camera(camera.roll(number_or(a, 3, 0.0)?)))
                }),
                "Puts the camera at `eye`, looking at `target`, where it stays until it is put \
                 elsewhere, `follow` is called or the level starts again. For a view through \
                 somebody's eyes call it in every step, with `eye + game.direction(yaw, pitch)` \
                 as the target. `fov` is how much is seen from the bottom to the top of the \
                 picture, from 5 to 120 degrees. `roll` is how far the camera leans to its right, \
                 in degrees; the middle of the picture stays. It changes only what is seen.",
            ),
            row(
                "direction",
                &[need("yaw", Kind::Number), need("pitch", Kind::Number)],
                &[Kind::Vector],
                Run::Ask(|cx, a| {
                    Ok(CallValue::Vector(
                        cx.direction(number(a, 0)?, number(a, 1)?),
                    ))
                }),
                "The way one looks with these angles in degrees, of length 1: for `set_camera`, \
                 `ray` and a push. They are the first two of the rotation that `pose` gives: \
                 with `yaw` 0 one looks along +x, and a larger one turns to the left; a larger \
                 `pitch` looks up, to 89 at most.",
            ),
            row(
                "follow",
                &[need("object", OBJECT)],
                &[],
                Run::Do(|cx, a| {
                    cx.follow(object(a, 0)?);
                    nothing()
                }),
                "Lets the camera follow an object from behind.",
            ),
            row(
                "show_crosshair",
                &[need("on", Kind::Bool)],
                &[],
                Run::Do(|cx, a| {
                    cx.show_crosshair(flag(a, 0)?);
                    nothing()
                }),
                "Shows a small cross in the middle of the picture, which is where the camera \
                 looks, or with false hides it. It is hidden while the game is paused and after \
                 a start of the level.",
            ),
            row(
                "set_screen_effect",
                &[need("effect", Kind::Text), need("strength", Kind::Number)],
                &[],
                Run::Do(|cx, a| {
                    let Some(effect) = ScreenEffect::named(text(a, 0)?) else {
                        let names = ScreenEffect::ALL.map(|e| format!("\"{}\"", e.name()));
                        let names = names.join(", ");
                        return Err(Error::new(format!("`effect` must be one of {names}")));
                    };
                    done(cx.set_screen_effect(effect, number(a, 1)?))
                }),
                "Changes the finished picture, below the panels and the crosshair, for example \
                 to that of a small camera. 0 switches an effect off, 1 is its full strength; it \
                 holds until it is set again. `wide_lens` bulges the picture, and its middle \
                 looks nearer, so give `set_camera` a larger `fov` with it; `vignette` darkens \
                 the corners; `grain` is the noise of a sensor; `fringe` colours edges away from \
                 the middle; `desaturate` takes the colour out; `smear` blurs the picture while \
                 the camera turns. `exposure`, how bright it is, and `contrast` go from -1 to 1. \
                 The middle of the picture stays where it is, so what is aimed at does, too. \
                 Everything is off after a start of the level. It changes only what is seen.",
            ),
        ],
    },
    Topic {
        title: "Sound and effects",
        calls: &[
            slow(row(
                "sound",
                &[need("file", Kind::Text)],
                &[SOUND],
                Run::Do(|cx, a| {
                    let sound = cx.sound(text(a, 0)?)?;
                    Ok(CallValue::Id(Sort::Sound, sound.raw().into()))
                }),
                "The sound of a `.wav` file of `assets/sounds`, for `play`. The first call for \
                 a file reads it; one that is missing or broken is reported and stays silent.",
            )),
            row(
                "play",
                &[
                    need("sound", SOUND),
                    may("volume", Kind::Number, "1, as recorded"),
                    may("pitch", Kind::Number, "1; 2 is an octave higher"),
                    may("at", Kind::Vector, "it is heard everywhere alike"),
                ],
                &[],
                Run::Do(|cx, a| {
                    let params = PlayParams::new(number_or(a, 1, 1.0)?, number_or(a, 2, 1.0)?);
                    let params = match given(a, 3) {
                        Some(_) => params.at(vector(a, 3)?),
                        None => params,
                    };
                    {
                        cx.play(sound_id(a, 0)?, params);
                        nothing()
                    }
                }),
                "Plays a sound once.",
            ),
            row(
                "play_at",
                &[need("sound", SOUND), need("position", Kind::Vector)],
                &[],
                Run::Do(|cx, a| {
                    cx.play_at(sound_id(a, 0)?, vector(a, 1)?);
                    nothing()
                }),
                "Plays a sound once at a place in the world.",
            ),
            row(
                "emit",
                &[
                    need("name", Kind::Text),
                    need("at", Kind::Vector),
                    may("direction", Kind::Vector, "up"),
                    may("velocity", Kind::Vector, "none"),
                    may("count", Kind::Number, "as the effect says"),
                    may("speed_scale", Kind::Number, "1"),
                    may("size_scale", Kind::Number, "1"),
                ],
                &[],
                Run::Do(|cx, a| {
                    let count = given(a, 4).map(|_| number(a, 4)).transpose()?;
                    let emission = Emission {
                        direction: vector_or(a, 2, Vec3::Y)?,
                        velocity: vector_or(a, 3, Vec3::ZERO)?,
                        // A cast takes what is no number or below 0 for 0.
                        count: count.map(|count| count as u32),
                        speed_scale: number_or(a, 5, 1.0)?,
                        size_scale: number_or(a, 6, 1.0)?,
                        ..Emission::at(vector(a, 1)?)
                    };
                    done(cx.emit(text(a, 0)?, emission))
                }),
                "One burst of particles of an effect: `sparks`, `dust`, `shards` or one of a \
                 file of `assets/effects`. `direction` is the middle of the cone, `velocity` \
                 (m/s) is added to every particle. An error if there is no effect of this name.",
            ),
            row(
                "start_emitter",
                &[
                    need("name", Kind::Text),
                    need("at", Kind::Vector),
                    need("rate", Kind::Number),
                    may("on", OBJECT, "it stays at its place in the world"),
                    may("seconds", Kind::Number, "until it is stopped"),
                    may("direction", Kind::Vector, "up"),
                ],
                &[EMITTER],
                Run::Do(|cx, a| {
                    let mut emitter = Emitter::at(vector(a, 1)?, number(a, 2)?);
                    emitter.on = given(a, 3).map(|_| object(a, 3)).transpose()?;
                    emitter.seconds = given(a, 4).map(|_| number(a, 4)).transpose()?;
                    emitter.emission.direction = vector_or(a, 5, Vec3::Y)?;
                    let started = cx.start_emitter(text(a, 0)?, emitter)?;
                    Ok(CallValue::Id(Sort::Emitter, started.raw()))
                }),
                "Particles that keep coming, `rate` of them a second, at most 64 emitters. With \
                 `on`, `at` and `direction` are in the object's own frame and turn with it.",
            ),
            row(
                "stop_emitter",
                &[need("emitter", EMITTER)],
                &[],
                Run::Do(|cx, a| {
                    let emitter = EmitterId::from_raw(id(a, 0, Sort::Emitter)?);
                    {
                        cx.stop_emitter(emitter);
                        nothing()
                    }
                }),
                "Ends an emitter; its particles live on.",
            ),
            row(
                "set_effects",
                &[need("on", Kind::Bool)],
                &[],
                Run::Do(|cx, a| {
                    cx.set_effects(flag(a, 0)?);
                    nothing()
                }),
                "Switches all effects, the engine's own on impacts too.",
            ),
            row(
                "set_effect",
                &[need("effect", Kind::Text), need("on", Kind::Bool)],
                &[],
                Run::Do(|cx, a| {
                    let effect = match text(a, 0)? {
                        "sparks" => BuiltinEffect::Sparks,
                        "dust" => BuiltinEffect::Dust,
                        "shards" => BuiltinEffect::Shards,
                        _ => {
                            let why = "`effect` must be \"sparks\", \"dust\" or \"shards\"";
                            return Err(Error::new(why));
                        }
                    };
                    {
                        cx.set_effect(effect, flag(a, 1)?);
                        nothing()
                    }
                }),
                "Switches one of the engine's own effects on impacts.",
            ),
        ],
    },
    Topic {
        title: "Panels over the picture",
        calls: &[
            row(
                "panel",
                &[need("place", Kind::Text), need("content", Kind::Function)],
                &[],
                Run::Panel(|a| place(text(a, 0)?)),
                "A panel at `top_left`, `top`, `top_right`, `left`, `centre`, `right`, \
                 `bottom_left`, `bottom` or `bottom_right`, as large as what `content` puts \
                 into it, one thing below the other.",
            ),
            row(
                "text",
                &[need("text", Kind::Text)],
                &[],
                Run::Show(|a| Ok(Shown::Text(text(a, 0)?.to_string()))),
                "A line of text in a panel.",
            ),
            row(
                "title",
                &[need("text", Kind::Text)],
                &[],
                Run::Show(|a| Ok(Shown::Title(text(a, 0)?.to_string()))),
                "A line of large text in a panel.",
            ),
            row(
                "bar",
                &[need("filled", Kind::Number)],
                &[],
                Run::Show(|a| Ok(Shown::Bar(number(a, 0)?))),
                "A bar in a panel, filled from 0, empty, to 1, full.",
            ),
            row(
                "button",
                &[need("action", Kind::Text), need("text", Kind::Text)],
                &[],
                Run::Show(|a| {
                    Ok(Shown::Button {
                        action: text(a, 0)?.to_string(),
                        text: text(a, 1)?.to_string(),
                    })
                }),
                "A button in a panel. A click on it is `game.pressed(action)` in the next \
                 step, as a key of that action would be.",
            ),
        ],
    },
];

fn sound_id(args: Args, index: usize) -> Result<SoundId, Error> {
    let number = id(args, index, Sort::Sound)?;
    let number = u16::try_from(number).map_err(|_| wrong(index))?;
    Ok(SoundId::from_raw(number))
}

fn place(name: &str) -> Result<Place, Error> {
    Ok(match name {
        "top_left" => Place::TopLeft,
        "top" => Place::Top,
        "top_right" => Place::TopRight,
        "left" => Place::Left,
        "centre" => Place::Centre,
        "right" => Place::Right,
        "bottom_left" => Place::BottomLeft,
        "bottom" => Place::Bottom,
        "bottom_right" => Place::BottomRight,
        _ => return Err(Error::new(format!("there is no place \"{name}\""))),
    })
}
