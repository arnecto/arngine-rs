//! What passes between a script and Rust: the values of the engine's list of calls.

use engine::Vec3;
use engine::calls::{CallValue, Sort};
use mlua::{LightUserData, Lua, MultiValue, Vector};

/// The sorts of ids, each with its number in a script.
const SORTS: [(Sort, usize); 4] = [
    (Sort::Object, 1),
    (Sort::Timer, 2),
    (Sort::Sound, 3),
    (Sort::Emitter, 4),
];

/// An id is kept in the bits of a pointer that nothing ever follows.
const _: () = assert!(usize::BITS == 64);

/// An id in Lua is a plain value: two of the same are equal, and as a key of a table it has
/// the same place in every run.
fn id_to_lua(sort: Sort, number: u32) -> LightUserData {
    let of = SORTS.iter().find(|(known, _)| *known == sort);
    let of = of.map_or(0, |(_, of)| *of);
    LightUserData(std::ptr::without_provenance_mut(of << 32 | number as usize))
}

fn id_from_lua(id: LightUserData) -> Option<(Sort, u32)> {
    let bits = id.0.addr();
    let (sort, _) = SORTS.iter().find(|(_, of)| *of == bits >> 32)?;
    Some((*sort, u32::try_from(bits & 0xffff_ffff).ok()?))
}

/// What `tostring` says of an id, for example `object 5`.
pub(crate) fn id_text(id: LightUserData) -> String {
    match id_from_lua(id) {
        Some((sort, number)) => format!("{} {number}", sort.name()),
        None => "unknown id".to_string(),
    }
}

/// The value for a script. It fails when the memory of the scripts is used up.
pub(crate) fn to_lua(value: &CallValue, lua: &Lua) -> mlua::Result<mlua::Value> {
    Ok(match value {
        CallValue::Nothing => mlua::Value::Nil,
        CallValue::Bool(yes) => mlua::Value::Boolean(*yes),
        CallValue::Number(number) => mlua::Value::Number(*number),
        CallValue::Text(text) => mlua::Value::String(lua.create_string(text)?),
        CallValue::Vector(v) => mlua::Value::Vector(Vector::new(v.x, v.y, v.z)),
        CallValue::Id(sort, number) => mlua::Value::LightUserData(id_to_lua(*sort, *number)),
        CallValue::List(values) | CallValue::Several(values) => {
            let table = lua.create_table_with_capacity(values.len(), 0)?;
            for (index, value) in values.iter().enumerate() {
                table.raw_set(index + 1, to_lua(value, lua)?)?;
            }
            mlua::Value::Table(table)
        }
    })
}

/// Adds the results of a call: `CallValue::Several` beside each other, all else as one.
pub(crate) fn push_results(
    value: &CallValue,
    lua: &Lua,
    results: &mut MultiValue,
) -> mlua::Result<()> {
    match value {
        CallValue::Several(values) => {
            for value in values {
                results.push_back(to_lua(value, lua)?);
            }
        }
        value => results.push_back(to_lua(value, lua)?),
    }
    Ok(())
}

/// The value that a script passes, or what it is if it cannot be passed.
pub(crate) fn from_lua(value: &mlua::Value) -> Result<CallValue, &'static str> {
    Ok(match value {
        mlua::Value::Nil => CallValue::Nothing,
        mlua::Value::Boolean(yes) => CallValue::Bool(*yes),
        mlua::Value::Integer(number) => CallValue::Number(*number as f64),
        mlua::Value::Number(number) => CallValue::Number(*number),
        mlua::Value::String(text) => match text.to_str() {
            Ok(text) => CallValue::Text(text.to_string()),
            Err(_) => return Err("a text that is not UTF-8"),
        },
        mlua::Value::Vector(v) => CallValue::Vector(Vec3::new(v.x(), v.y(), v.z())),
        mlua::Value::LightUserData(id) => {
            let (sort, number) = id_from_lua(*id).ok_or("an unknown id")?;
            CallValue::Id(sort, number)
        }
        mlua::Value::Table(_) => return Err("a table"),
        mlua::Value::Function(_) => return Err("a function"),
        mlua::Value::Thread(_) => return Err("a coroutine"),
        _ => return Err("a value of another kind"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_comes_back_as_it_went() {
        for (sort, _) in SORTS {
            for number in [0, 1, u32::MAX] {
                let id = id_to_lua(sort, number);
                assert_eq!(id_from_lua(id), Some((sort, number)));
                assert_eq!(id_text(id), format!("{} {number}", sort.name()));
            }
        }
        for bits in [0, 7, 5 << 32, usize::MAX] {
            let unknown = LightUserData(std::ptr::without_provenance_mut(bits));
            assert_eq!(id_from_lua(unknown), None);
        }
    }
}
