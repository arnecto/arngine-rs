//! What the engine lends to a script, and that the script loses it afterwards.

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{Bench, TEST, echo};
use engine::{Error, Vec3};
use script::{CallValue, Function, Library, Limits, Machine, Sort};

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
    let mut host = |_: usize, args: &[CallValue]| {
        if let Some(CallValue::Number(number)) = args.first() {
            *on_stack += number;
        }
        Ok(CallValue::Nothing)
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
    let id = CallValue::Id;
    let values = [
        CallValue::Nothing,
        CallValue::Bool(true),
        CallValue::Number(0.1),
        CallValue::Number(-3.0),
        CallValue::Text("a \u{444} \0 b".into()),
        CallValue::Vector(Vec3::new(1.5, -2.25, 0.1)),
        id(Sort::Object, 0),
        id(Sort::Timer, u32::MAX),
    ];
    let script = b"return {run = function(self, value) test.echo(value) end}";
    let script = bench.machine.load("a.luau", script).unwrap();
    for value in values {
        let mut got = None;
        let mut host = |_: usize, args: &[CallValue]| {
            got = args.first().cloned();
            Ok(CallValue::Nothing)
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
    let id = CallValue::Id;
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
fn a_list_is_one_table_and_several_results_stand_beside_each_other() {
    let mut bench = Bench::new();
    let script = b"return {run = function()
        local list = test.echo('list')
        print(#list, list[2])
        print(select('#', test.echo('several')), test.echo('several'))
        print(select('#', test.echo('none')), (test.echo('several')))
    end}";
    let script = bench.machine.load("a.luau", script).unwrap();
    let mut host = |_: usize, args: &[CallValue]| {
        let numbers = [1.0, 2.0].map(CallValue::Number).to_vec();
        Ok(match args {
            [CallValue::Text(what)] if what == "list" => CallValue::List(numbers),
            [CallValue::Text(what)] if what == "several" => CallValue::Several(numbers),
            _ => CallValue::Nothing,
        })
    };
    let called = bench
        .machine
        .lend(&mut host, |lent| lent.call(&script, "run", &[]));
    assert_eq!(called, Ok(Ok(true)));
    assert_eq!(bench.printed(), ["2 2", "2 1 2", "1 1"]);
}

#[test]
fn an_id_says_what_it_is() {
    let mut bench = Bench::new();
    let script = b"return {run = function(self, id) print(id, `{id}`) end}";
    let script = bench.machine.load("a.luau", script).unwrap();
    let args = [CallValue::Id(Sort::Object, 5)];
    let called = bench
        .machine
        .lend(&mut echo, |lent| lent.call(&script, "run", &args));
    assert_eq!(called, Ok(Ok(true)));
    assert_eq!(bench.printed(), ["object 5 object 5"]);
}

#[test]
fn a_wrong_way_to_call_is_said_with_the_name_and_the_line() {
    let mut bench = Bench::new();
    for (call, wanted) in [
        ("test.ecko(1)", "there is no test.ecko"),
        (
            "test.echo(1, {})",
            "test.echo: argument 2: a table cannot be passed",
        ),
        (
            "test:echo(1)",
            "test.echo: argument 1: a table cannot be passed; if there is a colon before the \
             name of the call, write a dot",
        ),
        ("test.fail()", "it does not work"),
    ] {
        let error = bench.run(&format!("\n {call}")).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("test.luau:2: {wanted} (in 'run')")
        );
    }
}

/// `test.around` runs a function between two calls.
#[test]
fn a_function_that_encloses_another_is_always_ended() {
    let library = Library {
        name: "test",
        functions: &[
            Function {
                encloses: true,
                ..Function::new("around")
            },
            Function::new("echo"),
        ],
    };
    let mut machine = Machine::new(Limits::default(), &[library], |_| {}).unwrap();
    let text = "return {run = function()
        test.around('a', function() test.echo() end)
        pcall(test.around, 'b', function() error('caught') end)
        test.around('c', 5)
    end}";
    let script = machine.load("a.luau", text.as_bytes()).unwrap();
    let mut rows = Vec::new();
    let mut host = |row: usize, _: &[CallValue]| {
        rows.push(row);
        Ok(CallValue::Nothing)
    };
    let error = machine
        .lend(&mut host, |lent| lent.call(&script, "run", &[]))
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "a.luau:4: test.around: its second argument must be a function, not number (in 'run')"
    );
    assert_eq!(rows, [0, 2, 1, 0, 1]);

    let text = "return {run = function()
        test.around('a', function()
            local x = nil + 1
        end)
    end}";
    let script = machine.load("b.luau", text.as_bytes()).unwrap();
    let error = machine
        .lend(&mut echo, |lent| lent.call(&script, "run", &[]))
        .unwrap()
        .unwrap_err();
    assert_eq!((error.file.as_str(), error.line), ("b.luau", Some(3)));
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
    let mut host = |_: usize, _: &[CallValue]| -> Result<CallValue, Error> {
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
            functions: &[Function::new("drive")],
        },
    ];
    let mut machine = Machine::new(Limits::default(), &libraries, |_| {}).unwrap();
    let script = b"return {run = function() test.fail() cars.drive() test.echo() end}";
    let script = machine.load("a.luau", script).unwrap();
    let mut rows = Vec::new();
    let mut host = |row: usize, _: &[CallValue]| {
        rows.push(row);
        Ok(CallValue::Nothing)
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
