//! Every error is one line with the file and the line of the script.

mod common;

use common::Bench;
use script::{CallSite, ErrorKind};

/// The error of a file as text.
fn error(text: &str) -> String {
    let error = Bench::new().run_file(text).expect_err("an error");
    let line = error.to_string();
    assert!(!line.contains('\n'), "{line}");
    line
}

#[test]
fn a_file_that_is_no_luau_names_the_line() {
    let mut bench = Bench::new();
    let text = "local Main = {}\nfunction Main:run()\nreturn Main";
    let error = bench.run_file(text).expect_err("a mistake");
    assert_eq!((error.kind, error.line), (ErrorKind::Syntax, Some(3)));
    assert_eq!(
        error.to_string(),
        "test.luau:3: Expected 'end' (to close 'function' at line 2), got <eof>"
    );
}

#[test]
fn an_error_names_the_line_the_function_and_who_called() {
    let text = "local Main = {}
local function inner(x) return x.y.z end
function Main:run()
    inner({})
end
return Main";
    let mut bench = Bench::new();
    let found = bench.run_file(text).expect_err("an error");
    let site = |line, name: &str| CallSite {
        file: "test.luau".into(),
        line,
        function: Some(name.into()),
    };
    assert_eq!(found.trace, [site(2, "inner"), site(4, "run")]);
    assert_eq!(
        found.to_string(),
        "test.luau:2: attempt to index nil with 'z' (in 'inner', called from test.luau:4 in 'run')"
    );
}

#[test]
fn an_error_while_the_file_loads_names_its_line() {
    let text = "local Main = {}\nlocal x = nil + 1\nreturn Main";
    assert_eq!(
        error(text),
        "test.luau:2: attempt to perform arithmetic (add) on nil and number"
    );
}

#[test]
fn what_a_script_says_itself_is_kept() {
    let say = |call: &str| Bench::new().run(call).expect_err("an error").to_string();
    assert_eq!(
        say("\n error('my words')"),
        "test.luau:2: my words (in 'run')"
    );
    assert_eq!(
        say("error('no place', 0)"),
        "test.luau:1: no place (in 'run')"
    );
    assert_eq!(
        say("error('two\\nlines')"),
        "test.luau:1: two lines (in 'run')"
    );
    assert_eq!(say("error(12)"), "test.luau:1: 12 (in 'run')");
    assert_eq!(
        say("error({})"),
        "test.luau:1: the script called error() with a value of type table (in 'run')"
    );
    assert_eq!(
        say("error()"),
        "test.luau:1: the script called error() with a value of type nil (in 'run')"
    );
    assert_eq!(say("error('\\255')"), "test.luau:1: \u{fffd} (in 'run')");
    let long = say("error(string.rep('x', 10000))");
    assert!(long.len() < 600 && long.contains("xxx..."), "{long}");
}

#[test]
fn an_error_of_the_engine_names_the_line_that_called_it() {
    let say = |call: &str| Bench::new().run(call).expect_err("an error").to_string();
    assert_eq!(
        say("\n\n test.fail()"),
        "test.luau:3: it does not work (in 'run')"
    );
    assert_eq!(
        say("test.echo(1, {})"),
        "test.luau:1: test.echo: argument 2: a table cannot be passed (in 'run')"
    );
    assert_eq!(
        say("math.sin('x')"),
        "test.luau:1: argument 1 must be a number, not string (in 'run')"
    );
    assert_eq!(
        say("string.rep()"),
        "test.luau:1: missing argument #1 to 'rep' (string expected) (in 'run')"
    );
}

#[test]
fn an_error_in_a_coroutine_is_found() {
    let text = "local Main = {}
local function inner() error('deep') end
function Main:run()
    coroutine.wrap(inner)()
end
return Main";
    assert_eq!(
        error(text),
        "test.luau:2: deep (called from test.luau:4 in 'run')"
    );
}

#[test]
fn a_script_goes_on_after_an_error_that_it_catches() {
    let mut bench = Bench::new();
    bench
        .run("local ok, why = pcall(test.fail) print(ok, why) print('on')")
        .expect("it was caught");
    let printed = bench.printed();
    assert!(
        printed[0].starts_with("false it does not work"),
        "{printed:?}"
    );
    assert_eq!(printed[1], "on");
}

#[test]
fn a_handler_that_is_no_function_is_an_error_and_a_missing_one_is_not() {
    let mut bench = Bench::new();
    let script = bench.machine.load("a.luau", b"return {run = 5}").unwrap();
    let mut host = common::echo;
    let (run, other) = bench
        .machine
        .lend(&mut host, |lent| {
            (
                lent.call(&script, "run", &[]),
                lent.call(&script, "other", &[]),
            )
        })
        .unwrap();
    assert_eq!(
        run.unwrap_err().to_string(),
        "a.luau: 'run' is not a function but integer"
    );
    assert_eq!(other, Ok(false));
}
