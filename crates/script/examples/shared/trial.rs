//! A few functions of the engine for a script, by hand: enough to try and to measure the
//! machine with a real level. The list of all calls comes with step L2 of
//! `docs/PLAN_SCRIPTING.md` and takes the place of this.

use std::path::Path;

use engine::{Error, ObjectId, Pose, Program, Tick};
use script::{Id, Library, Sort, Value};

pub const LIBRARY: Library = Library {
    name: "game",
    functions: &[
        "nothing", "object", "objects", "pose", "place", "time", "position",
    ],
};

fn id_of(object: ObjectId) -> Value {
    let (sort, number) = (Sort::Object, object.raw());
    Value::Id(Id { sort, number })
}

fn object(value: Option<&Value>) -> Result<ObjectId, Error> {
    match value {
        Some(Value::Id(id)) if id.sort == Sort::Object => Ok(ObjectId::from_raw(id.number)),
        _ => Err("argument 1 must be an object".into()),
    }
}

/// Runs the function number `row` of `LIBRARY`.
pub fn call(cx: &mut Tick, row: usize, args: &[Value]) -> Result<Value, Error> {
    Ok(match LIBRARY.functions.get(row) {
        Some(&"nothing") => Value::Nothing,
        Some(&"object") => match args.first() {
            Some(Value::Text(name)) => cx.object(name).map_or(Value::Nothing, id_of),
            _ => return Err("argument 1 must be the name of an object".into()),
        },
        Some(&"objects") => Value::List(cx.objects().map(id_of).collect()),
        Some(&"pose") => match cx.pose(object(args.first())?) {
            Some(pose) => {
                let [x, y, z, w] = pose.rotation.to_array();
                let rotation = [x, y, z, w].map(|part| Value::Number(part.into()));
                Value::Fields(vec![
                    ("position", Value::Vector(pose.position)),
                    ("rotation", Value::List(rotation.into())),
                ])
            }
            None => Value::Nothing,
        },
        Some(&"place") => {
            let object = object(args.first())?;
            let Some(Value::Vector(position)) = args.get(1) else {
                return Err("argument 2 must be a vector".into());
            };
            let rotation = cx.pose(object).map(|pose| pose.rotation);
            Value::Bool(rotation.is_some_and(|rotation| {
                let position = *position;
                cx.place(object, Pose { position, rotation })
            }))
        }
        Some(&"position") => cx
            .pose(object(args.first())?)
            .map_or(Value::Nothing, |pose| Value::Vector(pose.position)),
        Some(&"time") => Value::Number(cx.time().into()),
        _ => return Err(format!("there is no function number {row}").into()),
    })
}

/// The level of the engine's example `gate`: walls, one of which the script can move.
pub fn program() -> Program {
    let levels = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/examples/levels");
    Program::new("Trial").levels(levels)
}
