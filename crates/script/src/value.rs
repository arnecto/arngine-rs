//! What passes between a script and Rust. No type of `mlua` is in it.

use engine::Vec3;
use mlua::{LightUserData, Lua, Vector};

/// A plain value.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Nothing,
    Bool(bool),
    Number(f64),
    Text(String),
    Vector(Vec3),
    Id(Id),
    /// Only from Rust to a script, for now.
    List(Vec<Value>),
    /// Values with names. Only from Rust to a script, for now.
    Fields(Vec<(&'static str, Value)>),
}

/// What an id is of, so that a timer cannot be passed as an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Sort {
    Object = 1,
    Timer,
    Sound,
    Loop,
    Emitter,
}

impl Sort {
    const ALL: [Self; 5] = [
        Self::Object,
        Self::Timer,
        Self::Sound,
        Self::Loop,
        Self::Emitter,
    ];
}

/// Something of the engine, by its number. In Lua it is a plain value: two of the same are
/// equal, and as a key of a table it has the same place in every run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id {
    pub sort: Sort,
    pub number: u32,
}

/// An id is kept in the bits of a pointer that nothing ever follows.
const _: () = assert!(usize::BITS == 64);

impl Id {
    fn to_lua(self) -> LightUserData {
        let bits = (self.sort as usize) << 32 | self.number as usize;
        LightUserData(std::ptr::without_provenance_mut(bits))
    }

    fn from_lua(id: LightUserData) -> Option<Self> {
        let bits = id.0.addr();
        let sort = Sort::ALL
            .into_iter()
            .find(|sort| *sort as usize == bits >> 32)?;
        let number = u32::try_from(bits & 0xffff_ffff).ok()?;
        Some(Self { sort, number })
    }
}

impl Value {
    /// The value for a script. It fails when the memory of the scripts is used up.
    pub(crate) fn to_lua(&self, lua: &Lua) -> mlua::Result<mlua::Value> {
        Ok(match self {
            Self::Nothing => mlua::Value::Nil,
            Self::Bool(yes) => mlua::Value::Boolean(*yes),
            Self::Number(number) => mlua::Value::Number(*number),
            Self::Text(text) => mlua::Value::String(lua.create_string(text)?),
            Self::Vector(v) => mlua::Value::Vector(Vector::new(v.x, v.y, v.z)),
            Self::Id(id) => mlua::Value::LightUserData(id.to_lua()),
            Self::List(values) => {
                let table = lua.create_table_with_capacity(values.len(), 0)?;
                for (index, value) in values.iter().enumerate() {
                    table.raw_set(index + 1, value.to_lua(lua)?)?;
                }
                mlua::Value::Table(table)
            }
            Self::Fields(fields) => {
                let table = lua.create_table_with_capacity(0, fields.len())?;
                for (name, value) in fields {
                    table.raw_set(*name, value.to_lua(lua)?)?;
                }
                mlua::Value::Table(table)
            }
        })
    }

    /// The value that a script passes, or what it is if it cannot be passed.
    pub(crate) fn from_lua(value: &mlua::Value) -> Result<Self, &'static str> {
        Ok(match value {
            mlua::Value::Nil => Self::Nothing,
            mlua::Value::Boolean(yes) => Self::Bool(*yes),
            mlua::Value::Integer(number) => Self::Number(*number as f64),
            mlua::Value::Number(number) => Self::Number(*number),
            mlua::Value::String(text) => match text.to_str() {
                Ok(text) => Self::Text(text.to_string()),
                Err(_) => return Err("a text that is not UTF-8"),
            },
            mlua::Value::Vector(v) => Self::Vector(Vec3::new(v.x(), v.y(), v.z())),
            mlua::Value::LightUserData(id) => {
                Id::from_lua(*id).map(Self::Id).ok_or("an unknown id")?
            }
            mlua::Value::Table(_) => return Err("a table"),
            mlua::Value::Function(_) => return Err("a function"),
            mlua::Value::Thread(_) => return Err("a coroutine"),
            _ => return Err("a value of another kind"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_comes_back_as_it_went() {
        for sort in Sort::ALL {
            for number in [0, 1, u32::MAX] {
                let id = Id { sort, number };
                assert_eq!(Id::from_lua(id.to_lua()), Some(id));
            }
        }
        for bits in [0, 7, 6 << 32, usize::MAX] {
            let unknown = LightUserData(std::ptr::without_provenance_mut(bits));
            assert_eq!(Id::from_lua(unknown), None);
        }
    }
}
