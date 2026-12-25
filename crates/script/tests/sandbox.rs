//! What a script cannot reach: a test for each removal of `docs/PLAN_SCRIPTING.md`, 3.6 and
//! 3.7, and a list of everything that is left.

mod common;

use common::Bench;
use script::ErrorKind;

#[test]
fn what_reaches_out_or_differs_from_run_to_run_is_gone() {
    let mut bench = Bench::new();
    for gone in [
        "require",
        "loadstring",
        "load",
        "loadfile",
        "dofile",
        "io",
        "package",
        "os",
        "getfenv",
        "setfenv",
        "collectgarbage",
        "gcinfo",
        "newproxy",
        "math.random",
        "math.randomseed",
        "debug.getupvalue",
        "debug.getregistry",
        "string.dump",
    ] {
        assert_eq!(bench.eval(gone), "nil", "{gone}");
        // Nor in the table of all globals.
        assert_eq!(bench.eval(&format!("_G.{gone}")), "nil", "_G.{gone}");
    }
}

/// A newer Luau that brings a new function to a library fails here, so that somebody looks at
/// it first: may a script have it, does it end, and is it the same in every run?
#[test]
fn only_known_functions_are_left() {
    let mut bench = Bench::new();
    bench
        .run(
            "local names = {}
            for name, value in _G do
                if type(value) == 'table' and value ~= _G then
                    for member in value do table.insert(names, name .. '.' .. member) end
                else
                    table.insert(names, name)
                end
            end
            table.sort(names)
            for _, name in names do print(name) end",
        )
        .expect("it runs");
    let left = bench.printed();
    let expected: Vec<&str> = KNOWN.split_whitespace().collect();
    assert_eq!(left, expected);
}

const KNOWN: &str = "\
    _G _VERSION assert bit32.arshift bit32.band bit32.bnot bit32.bor bit32.btest bit32.bxor \
    bit32.byteswap bit32.countlz bit32.countrz bit32.extract bit32.lrotate bit32.lshift \
    bit32.replace bit32.rrotate bit32.rshift buffer.copy buffer.create buffer.fill \
    buffer.fromstring buffer.len buffer.readbits buffer.readf32 buffer.readf64 buffer.readi16 \
    buffer.readi32 buffer.readi8 buffer.readstring buffer.readu16 buffer.readu32 buffer.readu8 \
    buffer.tostring buffer.writebits buffer.writef32 buffer.writef64 buffer.writei16 \
    buffer.writei32 buffer.writei8 buffer.writestring buffer.writeu16 buffer.writeu32 \
    buffer.writeu8 coroutine.close coroutine.create coroutine.isyieldable coroutine.resume \
    coroutine.running coroutine.status coroutine.wrap coroutine.yield debug.info \
    debug.traceback error getmetatable ipairs math.abs math.acos math.asin math.atan \
    math.atan2 math.ceil math.clamp math.cos math.cosh math.deg math.e math.exp math.floor \
    math.fmod math.frexp math.huge math.isfinite math.isinf math.isnan math.ldexp math.lerp \
    math.log math.log10 math.map math.max math.min math.modf math.nan math.noise math.phi \
    math.pi math.pow math.rad math.round math.sign math.sin math.sinh math.sqrt math.sqrt2 \
    math.tan math.tanh math.tau next pairs pcall print rawequal rawget rawlen rawset select \
    setmetatable string.byte string.char string.find string.format string.gmatch string.gsub \
    string.len string.lower string.match string.pack string.packsize string.rep string.reverse \
    string.split string.sub string.unpack string.upper table.clear table.clone table.concat \
    table.create table.find table.foreach table.foreachi table.freeze table.getn table.insert \
    table.isfrozen table.maxn table.move table.pack table.remove table.sort table.unpack \
    test.echo test.fail tonumber tostring type typeof utf8.char utf8.charpattern \
    utf8.codepoint utf8.codes utf8.len utf8.offset vector.abs vector.angle vector.ceil \
    vector.clamp vector.create vector.cross vector.dot vector.floor vector.lerp \
    vector.magnitude vector.max vector.min vector.normalize vector.one vector.sign vector.zero \
    xpcall";

#[test]
fn the_libraries_cannot_be_changed() {
    let mut bench = Bench::new();
    for change in [
        "math.floor = nil",
        "string.rep = nil",
        "test.echo = nil",
        "_G.print = nil",
        "getmetatable('').__index = nil",
        "getmetatable(vector.zero).__index = nil",
        "rawset(math, 'floor', nil)",
        "setmetatable(math, {})",
        "table.clear(math)",
    ] {
        let error = bench.run(change).expect_err(change);
        assert!(error.text.contains("readonly"), "{change}: {error}");
        assert_eq!((error.kind, error.line), (ErrorKind::Run, Some(1)));
    }
}

#[test]
fn the_variables_of_one_script_are_not_those_of_another() {
    let mut bench = Bench::new();
    bench
        .run("shared = 1; math = 2; print(shared, math)")
        .unwrap();
    assert_eq!(bench.printed(), ["1 2"]);
    assert_eq!(bench.eval("shared"), "nil");
    assert_eq!(bench.eval("math.abs(-3)"), "3");
}

#[test]
fn bytecode_is_not_run() {
    let mut bench = Bench::new();
    let bytecode = mlua::chunk::Compiler::new()
        .compile("return {run = function() print('bytecode') end}")
        .expect("it compiles");
    let error = bench
        .machine
        .load("bad.luau", &bytecode)
        .expect_err("text only");
    assert_eq!(error.kind, ErrorKind::Syntax);
    assert_eq!(bench.printed(), [""; 0]);
}

#[test]
fn a_file_that_cannot_be_a_script_is_refused() {
    let mut bench = Bench::new();
    let load = |bench: &mut Bench, name: &str, text: &str| {
        let error = bench.machine.load(name, text.as_bytes()).expect_err(name);
        error.to_string()
    };
    let large = " ".repeat((1 << 20) + 1);
    assert_eq!(
        load(&mut bench, "a", &large),
        "a: the file is larger than 1 MB"
    );
    let bad = "this name cannot be one of a script";
    assert!(load(&mut bench, "a\nb", "return {}").ends_with(bad));
    assert!(load(&mut bench, &"a".repeat(300), "return {}").ends_with(bad));
    let error = load(&mut bench, "a", "return 1");
    assert_eq!(
        error,
        "a: the file has to return its table of handlers, not integer"
    );
    let empty = load(&mut bench, "a", "");
    assert_eq!(
        empty,
        "a: the file has to return its table of handlers, not nil"
    );
}
