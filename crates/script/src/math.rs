//! The math functions that a C library computes, taken from `libm` instead: the last bit of
//! those differs between Windows and Linux, and a run has to be the same on both.
//!
//! What is left as Luau has it is exact by its definition (`sqrt`, `fmod`, `floor`) or made of
//! exact steps (`noise`, `lerp`). The operator `^` cannot be replaced.

use mlua::{Lua, Table, Vector};

type OfOne = fn(f64) -> f64;
type OfTwo = fn(f64, f64) -> f64;

/// `vector.angle` as Luau computes it, but for the function that gives the angle.
fn angle(a: Vector, b: Vector, axis: Option<Vector>) -> f64 {
    let [a, b] = [a, b].map(|v| engine::Vec3::new(v.x(), v.y(), v.z()));
    let cross = a.cross(b);
    let angle = libm::atan2(f64::from(cross.length()), f64::from(a.dot(b)));
    match axis {
        Some(axis) if cross.dot(engine::Vec3::new(axis.x(), axis.y(), axis.z())) < 0.0 => -angle,
        _ => angle,
    }
}

fn log(x: f64, base: Option<f64>) -> f64 {
    match base {
        None => libm::log(x),
        Some(2.0) => libm::log2(x),
        Some(10.0) => libm::log10(x),
        Some(base) => libm::log(x) / libm::log(base),
    }
}

/// Puts the functions into the libraries `math` and `vector`.
pub(crate) fn replace(lua: &Lua, math: &Table, vector: &Table) -> mlua::Result<()> {
    let one: [(&str, OfOne); 11] = [
        ("acos", libm::acos),
        ("asin", libm::asin),
        ("atan", libm::atan),
        ("cos", libm::cos),
        ("cosh", libm::cosh),
        ("exp", libm::exp),
        ("log10", libm::log10),
        ("sin", libm::sin),
        ("sinh", libm::sinh),
        ("tan", libm::tan),
        ("tanh", libm::tanh),
    ];
    for (name, function) in one {
        math.raw_set(name, lua.create_function(move |_, x: f64| Ok(function(x)))?)?;
    }
    let two: [(&str, OfTwo); 2] = [("atan2", libm::atan2), ("pow", libm::pow)];
    for (name, function) in two {
        let function = lua.create_function(move |_, (x, y): (f64, f64)| Ok(function(x, y)))?;
        math.raw_set(name, function)?;
    }
    let log = lua.create_function(|_, (x, base): (f64, Option<f64>)| Ok(log(x, base)))?;
    math.raw_set("log", log)?;
    let angle = lua.create_function(|_, (a, b, axis)| Ok(angle(a, b, axis)))?;
    vector.raw_set("angle", angle)
}
