//! What the engine lends to a script, and that the script loses it afterwards.

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{Bench, TEST, echo};
use engine::{Error, Vec3};
use script::{Id, Library, Limits, Machine, Sort, Value};

/// A script that keeps every way to the engine that it can find.
const KEEPER: &[u8] = b"local Main = {}
local kept, thread
function Main:keep()
    kept = test.echo
    thread = coroutine.create(function()
        while true do coroutine.yield(kept('kept')) end
    end)
    print(coroutine.resume(thread))
end
function Main:use() print(kept('used')) print(coroutine.resume(thread)) end
return Main";

#[test]
fn what_is_lent_can_be_changed_and_is_given_back() {
    let mut machine = Machine::new(Limits::default(), &[TEST], |_| {}).unwrap();
    let script = b"return {run = function() for i = 1, 5 do test.echo(i) end end}";
    let script = machine.load("a.luau", script).unwrap();
    // Neither `'static` nor `Send`, as the context of a game.
    let mut sum = 0.0;
    let on_stack = &mut sum;
    let mut host = |_: usize, args: &[Value]| {
        if let Some(Value::Number(number)) = args.first() {
            *on_stack += number;
        }
        Ok(Value::Nothing)
    };
    let called = machine.lend(&mut host, |lent| lent.call(&script, "run", &[]));
    assert_eq!(called, Ok(Ok(true)));
    assert_eq!(sum, 15.0);
}

#[test]
fn a_kept_function_works_in_a_later_step_and_not_between() {
    let mut bench = Bench::new();
    let script = bench.machine.load("a.luau", KEEPER).unwrap();
    for handler in ["keep", "use"] {
        let called = bench
            .machine
            .lend(&mut echo, |lent| lent.call(&script, handler, &[]));
        assert_eq!(called, Ok(Ok(true)));
    }
    assert_eq!(bench.printed(), ["true kept", "used", "true kept"]);
}

#[test]
fn nothing_is_lent_while_a_file_loads() {
    let mut bench = Bench::new();
    let wanted = "test.luau:2: test.echo works only in a handler that the engine calls, \
                  not while a file is loaded";
    let error = bench
        .run_file("local a = 1\ntest.echo(a)\nreturn {}")
        .unwrap_err();
    assert_eq!(error.to_string(), wanted);

    // Also after it was lent to another script, with a function kept from there.
    let sharing = "function test_keep() end
return {run = function() getmetatable(test_keep) end}";
    bench.run_file(sharing).unwrap();
    let error = bench
        .run_file("local a = 1\ntest.echo(a)\nreturn {}")
        .unwrap_err();
    assert_eq!(error.to_string(), wanted);
}

#[test]
fn values_come_back_as_they_went() {
    let mut bench = Bench::new();
    let id = |sort, number| Value::Id(Id { sort, number });
    let values = [
        Value::Nothing,
        Value::Bool(true),
        Value::Number(0.1),
        Value::Number(-3.0),
        Value::Text("a \u{444} \0 b".into()),
        Value::Vector(Vec3::new(1.5, -2.25, 0.1)),
        id(Sort::Object, 0),
        id(Sort::Timer, u32::MAX),
    ];
    let script = b"return {run = function(self, value) test.echo(value) end}";
    let script = bench.machine.load("a.luau", script).unwrap();
    for value in values {
        let mut got = None;
        let mut host = |_: usize, args: &[Value]| {
            got = args.first().cloned();
            Ok(Value::Nothing)
        };
        let args = [value.clone()];
        let called = bench
            .machine
            .lend(&mut host, |lent| lent.call(&script, "run", &args));
        assert_eq!(called, Ok(Ok(true)));
        assert_eq!(got, Some(value));
    }
}

#[test]
fn ids_are_plain_values_in_a_script() {
    let mut machine = Machine::new(Limits::default(), &[TEST], |_| {}).unwrap();
    let script = b"return {run = function(self, first, same, other, timer)
        assert(first == same and first ~= other and first ~= timer)
        local names = {[first] = 'first', [timer] = 'timer'}
        assert(names[same] == 'first' and names[timer] == 'timer' and names[other] == nil)
    end}";
    let script = machine.load("a.luau", script).unwrap();
    let id = |sort, number| Value::Id(Id { sort, number });
    let args = [
        id(Sort::Object, 1),
        id(Sort::Object, 1),
        id(Sort::Object, 2),
        id(Sort::Timer, 1),
    ];
    let called = machine.lend(&mut echo, |lent| lent.call(&script, "run", &args));
    assert_eq!(called, Ok(Ok(true)));
}

#[test]
fn lists_and_fields_reach_a_script() {
    let mut bench = Bench::new();
    let script =
        b"return {run = function() local v = test.echo() print(v.name, #v.list, v.list[2]) end}";
    let script = bench.machine.load("a.luau", script).unwrap();
    let mut host = |_: usize, _: &[Value]| {
        let list = vec![Value::Number(1.0), Value::Number(2.0)];
        Ok(Value::Fields(vec![
            ("name", Value::Text("wall".into())),
            ("list", Value::List(list)),
        ]))
    };
    let called = bench
        .machine
        .lend(&mut host, |lent| lent.call(&script, "run", &[]));
    assert_eq!(called, Ok(Ok(true)));
    assert_eq!(bench.printed(), ["wall 2 2"]);
}

/// A mistake of the engine is not one of the script: it cannot catch it.
#[test]
fn a_panic_of_the_engine_goes_past_the_script() {
    let mut bench = Bench::new();
    let script = b"return {
        run = function() print(pcall(test.echo)) print(pcall(test.echo)) end,
        next = function() print('next') end,
    }";
    let script = bench.machine.load("a.luau", script).unwrap();
    let mut calls = 0;
    let mut host = |_: usize, _: &[Value]| -> Result<Value, Error> {
        calls += 1;
        panic!("broken invariant");
    };
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        bench.machine.lend(&mut host, |lent| {
            assert_eq!(lent.call(&script, "run", &[]), Ok(true));
            assert!(lent.call(&script, "next", &[]).is_err());
        })
    }))
    .expect_err("it goes on");
    assert_eq!(panicked.downcast_ref(), Some(&"broken invariant"));
    // The world of the engine is not touched again once it is broken.
    assert_eq!(calls, 1);
    let line = "false the engine has failed";
    assert_eq!(bench.printed(), [line, line]);
}

#[test]
fn the_functions_are_counted_through_all_libraries() {
    let libraries = [
        TEST,
        Library {
            name: "cars",
            functions: &["drive"],
        },
    ];
    let mut machine = Machine::new(Limits::default(), &libraries, |_| {}).unwrap();
    let script = b"return {run = function() test.fail() cars.drive() test.echo() end}";
    let script = machine.load("a.luau", script).unwrap();
    let mut rows = Vec::new();
    let mut host = |row: usize, _: &[Value]| {
        rows.push(row);
        Ok(Value::Nothing)
    };
    let called = machine.lend(&mut host, |lent| lent.call(&script, "run", &[]));
    assert_eq!(called, Ok(Ok(true)));
    assert_eq!(rows, [1, 2, 0]);
}

/// A game makes a new machine for each start of a level.
#[test]
fn a_machine_leaves_nothing_behind() {
    for _ in 0..200 {
        let mut bench = Bench::new();
        assert_eq!(bench.eval("test.echo('here')"), "here");
    }
}
