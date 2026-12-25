//! The limits of memory and time of `docs/PLAN_SCRIPTING.md`, 3.7: they hold, a script cannot
//! hide them by catching them, and the machine goes on afterwards.

mod common;

use std::time::{Duration, Instant};

use common::{Bench, SHORT, echo};
use script::{CallValue, ErrorKind, Function, Library, Limits, Machine, ScriptError};

/// The machine still works, for this and for other scripts.
fn goes_on(bench: &mut Bench) {
    bench.printed();
    assert_eq!(bench.eval("#string.rep('x', 1000000)"), "1000000");
}

/// Runs a handler that must be stopped by the clock, in little more than its time.
fn stopped(body: &str) -> ScriptError {
    let mut bench = Bench::impatient();
    let began = Instant::now();
    let error = bench.run(body).expect_err(body);
    let took = began.elapsed();
    assert_eq!(error.kind, ErrorKind::Time, "{body}: {error}");
    assert!(took >= SHORT.step, "{body}: {took:?}");
    assert!(
        took < SHORT.step + Duration::from_secs(2),
        "{body}: {took:?}"
    );
    goes_on(&mut bench);
    error
}

#[test]
fn an_endless_loop_is_stopped_with_its_line() {
    let error = stopped("\n while true do\n end");
    assert_eq!(
        error.to_string(),
        "test.luau:2: stopped after 0.2 s; is this a loop without an end? (in 'run')"
    );
    stopped("repeat until false");
    stopped("for i = 1, math.huge do end");
    stopped("local t = {1} for k in function() return 1 end do end");
}

#[test]
fn a_loop_cannot_hide_behind_pcall() {
    stopped("while true do pcall(function() while true do end end) end");
    stopped("while true do pcall(error) end");
    stopped("local function f() pcall(f) pcall(f) end f()");
    stopped(
        "while true do xpcall(function() while true do end end, function() while true do end end) end",
    );
    stopped("while true do pcall(pcall, pcall, function() while true do end end) end");
}

#[test]
fn a_loop_cannot_hide_in_a_coroutine() {
    stopped(
        "while true do coroutine.resume(coroutine.create(function() while true do end end)) end",
    );
    stopped(
        "local f = coroutine.wrap(function() while true do coroutine.yield() end end) while true do f() end",
    );
    stopped("while true do pcall(coroutine.wrap(function() while true do end end)) end");
}

#[test]
fn a_loop_cannot_hide_in_a_function_of_the_libraries() {
    // Patterns that try for longer than the world is old.
    stopped(
        "local s = string.rep('a', 40) string.find(s, string.rep('a?', 40) .. string.rep('a', 41))",
    );
    stopped("local s = string.rep('a', 200000) string.match(s, '.-.-.-.-b')");
    stopped("string.gsub(string.rep('a', 100), '', function() while true do end end)");
    stopped("table.sort({1, 2, 3}, function() while true do end end)");
    stopped("local t = setmetatable({}, {__index = function() while true do end end}) print(t.x)");
    stopped("print(setmetatable({}, {__tostring = function() while true do end end}))");
}

#[test]
fn a_script_that_swallows_its_end_and_returns_is_stopped_too() {
    let error = stopped("pcall(function() while true do end end)");
    assert_eq!(error.line, Some(1));
}

#[test]
fn a_file_that_does_not_end_is_stopped_while_it_loads() {
    let mut bench = Bench::impatient();
    let began = Instant::now();
    let error = bench
        .run_file("local Main = {}\nwhile true do end\nreturn Main")
        .expect_err("endless");
    assert!(began.elapsed() >= SHORT.load);
    assert_eq!(
        error.to_string(),
        "test.luau:2: stopped after 0.3 s; is this a loop without an end?"
    );
    goes_on(&mut bench);
}

#[test]
fn a_script_after_a_stopped_one_has_its_own_time() {
    let mut bench = Bench::impatient();
    let endless = b"return {run = function() while true do end end}";
    let endless = bench.machine.load("endless.luau", endless).unwrap();
    let short = b"return {run = function() for i = 1, 1000 do end print('done') end}";
    let short = bench.machine.load("short.luau", short).unwrap();
    let results = bench
        .machine
        .lend(&mut echo, |lent| {
            [&short, &endless, &short, &endless].map(|script| lent.call(script, "run", &[]).is_ok())
        })
        .unwrap();
    assert_eq!(results, [true, false, true, false]);
    assert_eq!(bench.printed(), ["done", "done"]);
}

/// The time is counted while scripts run and not between the steps.
#[test]
fn many_short_steps_are_never_stopped() {
    let mut bench = Bench::impatient();
    let short = b"return {run = function() for i = 1, 1000 do end end}";
    let short = bench.machine.load("short.luau", short).unwrap();
    let began = Instant::now();
    while began.elapsed() < SHORT.step * 10 {
        let called = bench
            .machine
            .lend(&mut echo, |lent| lent.call(&short, "run", &[]));
        assert_eq!(called, Ok(Ok(true)));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A slow disk stops no script, but waiting is no way to run for ever.
#[test]
fn waiting_for_the_disk_is_not_the_time_of_the_script_within_reason() {
    let library = |waits| Library {
        name: "test",
        functions: if waits {
            &[Function {
                name: "read",
                waits: true,
                encloses: false,
            }]
        } else {
            &[Function {
                name: "read",
                waits: false,
                encloses: false,
            }]
        },
    };
    let run = |waits, wait, body: &str| {
        let limits = Limits { wait, ..SHORT };
        let mut machine = Machine::new(limits, &[library(waits)], |_| {}).unwrap();
        let text = format!("return {{run = function() {body} end}}");
        let script = machine.load("a.luau", text.as_bytes()).unwrap();
        let mut slow = |_: usize, _: &[CallValue]| {
            std::thread::sleep(SHORT.step / 4);
            Ok(CallValue::Nothing)
        };
        machine
            .lend(&mut slow, |lent| lent.call(&script, "run", &[]))
            .unwrap()
            .map_err(|error| error.kind)
    };
    let eight = "for i = 1, 8 do test.read() end";
    let long = Duration::from_secs(20);
    assert_eq!(run(true, long, eight), Ok(true));
    assert_eq!(run(false, long, eight), Err(ErrorKind::Time));
    assert_eq!(run(true, SHORT.step / 2, eight), Err(ErrorKind::Time));
    // The clock goes on after the waiting.
    let after = "test.read() while true do end";
    assert_eq!(run(true, long, after), Err(ErrorKind::Time));
    let hidden = "while true do pcall(test.read) end";
    assert_eq!(run(true, SHORT.step, hidden), Err(ErrorKind::Time));
}

/// Runs a handler that must fail for want of memory.
fn too_much(body: &str) -> ScriptError {
    let mut bench = Bench::new();
    let error = bench.run(body).expect_err(body);
    assert_eq!(error.kind, ErrorKind::Memory, "{body}: {error}");
    goes_on(&mut bench);
    error
}

#[test]
fn a_table_that_grows_for_ever_is_stopped_with_its_line() {
    let error = too_much("\n local t = {}\n while true do\n  t[#t + 1] = 1\n end");
    assert_eq!(
        error.to_string(),
        "test.luau:4: not enough memory: all scripts together may use 64 MB (in 'run')"
    );
}

#[test]
fn whatever_uses_too_much_memory_is_stopped_with_its_line() {
    for body in [
        "local t = {} while true do t[#t + 1] = {} end",
        "local t = {} while true do t[#t + 1] = tostring(#t) .. 'x' end",
        "local t = {} while true do t[#t + 1] = function() return t end end",
        "local t = {} while true do t[tostring(#t)] = 1 t[#t + 1] = 1 end",
        "local t = {} while true do t[#t + 1] = coroutine.create(print) end",
        "local s = 'x' while true do s = s .. s end",
        "string.rep('x', 1000000000)",
        "table.create(50000000, 0)",
        "buffer.create(1000000000)",
        "local t = {} while true do t = {t} end",
        "local t = {} while true do t[#t + 1] = buffer.create(1000) end",
    ] {
        assert_eq!(too_much(body).line, Some(1), "{body}");
    }
}

#[test]
fn memory_cannot_be_exceeded_behind_pcall() {
    // The script goes on after the error, and so does the limit.
    let mut bench = Bench::new();
    bench
        .run(
            "for i = 1, 20 do
                local ok, why = pcall(function() local t = {} while true do t[#t + 1] = i end end)
                assert(not ok)
                print(why)
            end",
        )
        .expect("each was caught");
    assert_eq!(bench.printed(), ["not enough memory"; 20]);
    goes_on(&mut bench);
    stopped(
        "while true do pcall(function() local t = {} while true do t[#t + 1] = {} end end) end",
    );
}

/// Garbage counts until it is cleared away; that has to happen in time.
#[test]
fn garbage_does_not_use_the_memory_up() {
    let mut bench = Bench::new();
    for body in [
        "for i = 1, 3000000 do local t = {i, i} end",
        "for i = 1, 300 do local b = buffer.create(5000000) end",
        "local s = '' for i = 1, 20000 do s = s .. 'x' end",
        // Half of what is allowed is held all the time.
        "local held = table.create(2000000, 0) for i = 1, 3000000 do local t = {i, i} end",
    ] {
        bench
            .run(body)
            .unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}

#[test]
fn a_file_that_uses_too_much_while_it_loads_is_stopped() {
    let mut bench = Bench::new();
    let error = bench
        .run_file("local t = {}\nwhile true do t[#t + 1] = {} end\nreturn t")
        .expect_err("too much");
    assert_eq!((error.kind, error.line), (ErrorKind::Memory, Some(2)));
    goes_on(&mut bench);
}
