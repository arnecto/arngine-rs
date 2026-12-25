//! Deep recursion ends in an error and not in an overflow of the stack, which would end the
//! program. The main thread of a program has 1 MB on Windows, so these run on a thread with no
//! more, and some of it already in use as in a game.

mod common;

use common::Bench;

/// What the calls of the engine above a script may have used.
const IN_USE: usize = 128 << 10;

/// Runs `test` with 1 MB of stack less `IN_USE`.
fn on_a_small_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size((1 << 20) - IN_USE)
        .spawn(test)
        .expect("a thread")
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

#[test]
fn deep_calls_end_in_an_error() {
    on_a_small_stack(|| {
        for body in [
            "local function f() return 1 + f() end f()",
            // Through functions of Luau, which use the stack of the program.
            "local function f() table.sort({1, 2}, function() f() end) end f()",
            "local function f() string.gsub('a', 'a', f) end f()",
            "local t = setmetatable({}, {}) getmetatable(t).__index = function(t, k) return t[k .. 'x'] end print(t.a)",
            "local t = setmetatable({}, {}) getmetatable(t).__tostring = function(t) return tostring(t) end tostring(t)",
            "local t = setmetatable({}, {}) getmetatable(t).__add = function(a, b) return a + b end print(t + t)",
            "local t = setmetatable({}, {}) getmetatable(t).__eq = function(a, b) return a == setmetatable({}, getmetatable(b)) end print(t == setmetatable({}, getmetatable(t)))",
            "local t = setmetatable({}, {}) getmetatable(t).__iter = function(t) for _ in t do end end for _ in t do end",
            "local function f() coroutine.wrap(f)() end f()",
            "local function f() print(setmetatable({}, {__tostring = f})) end f()",
        ] {
            let error = Bench::new().run(body).expect_err(body);
            assert!(error.text.contains("overflow"), "{body}: {error}");
            assert_eq!(error.line, Some(1), "{body}");
        }
    });
}

/// Luau unwinds these by itself: each level catches the error of the one below.
#[test]
fn deep_calls_that_are_caught_do_not_end_the_program() {
    on_a_small_stack(|| {
        for body in [
            "local function f() pcall(f) end f()",
            "local function f() xpcall(f, f) end f()",
            "local function f() pcall(string.gsub, 'a', 'a', f) end f()",
            "local function f() coroutine.resume(coroutine.create(f)) end f()",
            "local function f() table.sort({1, 2}, function() pcall(f) end) end pcall(f)",
        ] {
            let mut bench = Bench::new();
            let _ = bench.run(body);
            assert_eq!(bench.eval("1 + 1"), "2", "{body}");
        }
        // The matcher of patterns calls itself.
        let mut bench = Bench::new();
        let body =
            "string.find(string.rep('a', 100000), string.rep('(', 30) .. string.rep('a?', 5000))";
        assert!(bench.run(body).is_err());
        let body = "print(string.find(string.rep('a', 5000), '.-b'))";
        assert_eq!(bench.run(body), Ok(()));
    });
}

/// The compiler calls itself for everything that is nested.
#[test]
fn deeply_nested_files_are_refused() {
    let nested = |open: &str, inner: &str, close: &str, depth: usize| {
        format!("{}{inner}{}", open.repeat(depth), close.repeat(depth))
    };
    on_a_small_stack(move || {
        let mut refused = 0;
        // The last depths that the compiler allows use the most of the stack.
        for depth in [100, 200, 300, 450, 490, 900, 990, 999, 5000, 50_000] {
            for text in [
                format!("local x = {}", nested("(", "1", ")", depth)),
                format!("local x = {}", nested("{", "", "}", depth)),
                format!(
                    "local x = {}",
                    nested("function() return ", "1", " end", depth)
                ),
                format!(
                    "local x = {}",
                    nested("if a then 1 else (", "1", ")", depth)
                ),
                format!("local x = {}", nested("`{", "1", "}`", depth)),
                format!("local x = {}", nested("f(", "1", ")", depth)),
                format!(
                    "local x = {}",
                    nested("-", "1", "", depth).replace("--", "- -")
                ),
                format!("local x = {}", nested("not ", "1", "", depth)),
                format!("local x = 1{}", "^1".repeat(depth)),
                format!("local x = 1{}", "+a".repeat(depth)),
                format!("local x = 1{}", " and a".repeat(depth)),
                format!("local x = 'a'{}", "..a".repeat(depth)),
                format!("local x = a{}", ".b".repeat(depth)),
                format!("local x = a{}", "[1]".repeat(depth)),
                format!("a{}", "()".repeat(depth)),
                format!("a{}", ":b()".repeat(depth)),
                nested("do ", "", " end ", depth),
                nested("while a do ", "", " end ", depth),
                nested("if a then ", "", " end ", depth),
                nested("local function f() ", "", " end ", depth),
                format!("if a then {} end", "elseif a then ".repeat(depth)),
                format!("local x: {} = 1", nested("{", "number", "}", depth)),
                format!("local x: {} = 1", nested("(", "number", ")", depth)),
                format!("local x: number{} = 1", "?".repeat(depth)),
                format!("local x: number{} = 1", "|number".repeat(depth)),
                format!("type T = {}", nested("typeof(", "1", ")", depth)),
            ] {
                let text = format!("local a, f\nif a then\n{text}\nend\nreturn {{}}");
                refused += u32::from(
                    Bench::new()
                        .machine
                        .load("a.luau", text.as_bytes())
                        .is_err(),
                );
            }
        }
        assert!(refused > 50, "{refused}");
    });
}
