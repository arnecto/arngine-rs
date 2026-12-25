//! The same in every run and on every system (`docs/PLAN_SCRIPTING.md`, 3.6).

mod common;

use common::Bench;
use engine::Vec3;

/// The bits of the numbers that `expressions` give, one for each.
fn bits(bench: &mut Bench, expressions: &[String]) -> Vec<u64> {
    let prints: Vec<String> = expressions
        .iter()
        .map(|expression| {
            format!("print(string.format('%08x%08x', string.unpack('>I4I4', string.pack('>d', {expression}))))")
        })
        .collect();
    bench.run(&prints.join("\n")).expect("it runs");
    let hex = |line: &String| u64::from_str_radix(line, 16).expect("hex");
    bench.printed().iter().map(hex).collect()
}

const INPUTS: [f64; 9] = [0.0, 1e-9, 0.1, 0.5, 0.7, 0.99, 1.0, -0.3, 0.123456789];

type Function = fn(f64) -> f64;

fn functions() -> Vec<(&'static str, Function)> {
    vec![
        ("acos", libm::acos),
        ("asin", libm::asin),
        ("atan", libm::atan),
        ("cos", libm::cos),
        ("cosh", libm::cosh),
        ("exp", libm::exp),
        ("log", libm::log),
        ("log10", libm::log10),
        ("sin", libm::sin),
        ("sinh", libm::sinh),
        ("tan", libm::tan),
        ("tanh", libm::tanh),
        ("sqrt", libm::sqrt),
    ]
}

/// Checks every function in one way of calling it; `#` stands for the number.
fn check(before: &str, call: impl Fn(&str) -> String) {
    let mut bench = Bench::new();
    for (name, function) in functions() {
        for scale in [1.0, 1.7, 23.0] {
            let inputs = INPUTS.map(|x| x * scale);
            let calls: Vec<String> = inputs
                .iter()
                .map(|x| call(name).replace('#', &format!("({x:?})")))
                .collect();
            let mut all = vec![format!("(function() {before} return 0 end)()")];
            all.extend(calls);
            let got = bits(&mut bench, &all);
            let wanted = inputs.map(function);
            for (index, wanted) in wanted.iter().enumerate() {
                let (got, x) = (f64::from_bits(got[index + 1]), inputs[index]);
                let same = got.to_bits() == wanted.to_bits() || (got.is_nan() && wanted.is_nan());
                assert!(same, "{name}({x}) is {got:?}, not {wanted:?}");
            }
        }
    }
}

/// The compiler could compute these itself, with the C library.
#[test]
fn math_with_constants_is_that_of_libm() {
    check("", |name| format!("math.{name}(#)"));
}

#[test]
fn math_is_that_of_libm_however_it_is_called() {
    check("", |name| {
        format!("(function(v) return math.{name}(v) end)(#)")
    });
    check("", |name| {
        format!("(function() local f = math.{name} return f(#) end)()")
    });
    check("", |name| {
        format!("(function() local m = math return m.{name}(#) end)()")
    });
    check("", |name| format!("select(2, pcall(math.{name}, #))"));
}

/// Luau's own list of functions that the compiler must not use fails in this case.
#[test]
fn math_is_that_of_libm_beside_a_global_of_the_same_name() {
    let names = functions()
        .iter()
        .map(|(name, _)| format!("{name} = 1"))
        .collect::<Vec<_>>();
    check(&names.join(" "), |name| format!("math.{name}(#)"));
}

#[test]
fn functions_of_two_numbers_are_those_of_libm() {
    let mut bench = Bench::new();
    let mut calls = Vec::new();
    let mut wanted = Vec::new();
    for x in INPUTS {
        for y in [0.3, -1.7, 2.0, 10.0] {
            calls.push(format!("math.pow({x:?}, {y:?})"));
            wanted.push(libm::pow(x, y));
            calls.push(format!("math.atan2({x:?}, {y:?})"));
            wanted.push(libm::atan2(x, y));
            calls.push(format!("math.log({:?}, 3)", x + 1.0));
            wanted.push(libm::log(x + 1.0) / libm::log(3.0));
            calls.push(format!("math.log({:?}, 2)", x + 1.0));
            wanted.push(libm::log2(x + 1.0));
            calls.push(format!("math.log({:?}, 10)", x + 1.0));
            wanted.push(libm::log10(x + 1.0));
        }
    }
    let got = bits(&mut bench, &calls);
    for ((call, got), wanted) in calls.iter().zip(got).zip(wanted) {
        let got = f64::from_bits(got);
        let same = got.to_bits() == wanted.to_bits() || (got.is_nan() && wanted.is_nan());
        assert!(same, "{call} is {got:?}, not {wanted:?}");
    }
}

#[test]
fn the_angle_between_vectors_is_that_of_libm() {
    let mut bench = Bench::new();
    let (a, b) = (Vec3::new(1.0, 2.0, 0.5), Vec3::new(-0.3, 1.0, 4.0));
    let wanted = libm::atan2(a.cross(b).length().into(), a.dot(b).into());
    let call = |rest: &str| {
        format!("vector.angle(vector.create(1, 2, 0.5), vector.create(-0.3, 1, 4){rest})")
    };
    let calls = [
        call(""),
        call(", vector.create(0, 1, 0)"),
        call(", vector.create(0, -1, 0)"),
    ];
    let got = bits(&mut bench, &calls).into_iter().map(f64::from_bits);
    let up = a.cross(b).y;
    let wanted = [
        wanted,
        wanted.copysign(up.into()),
        -wanted.copysign(up.into()),
    ];
    assert_eq!(got.collect::<Vec<_>>(), wanted);
}

/// Text keys, numbers and ids come in the same order from every machine.
#[test]
fn tables_have_the_same_order_in_every_machine() {
    let order = || {
        let mut bench = Bench::new();
        bench
            .run(
                "local t = {}
                for i = 1, 500 do t['key ' .. i * 7919 % 1000] = i t[i * 0.37] = i end
                for i = 1, 500, 3 do t['key ' .. i * 7919 % 1000] = nil end
                for key in pairs(t) do print(key) end",
            )
            .expect("it runs");
        bench.printed()
    };
    let first = order();
    assert!(first.len() > 700);
    for _ in 0..5 {
        assert_eq!(order(), first);
    }
}
