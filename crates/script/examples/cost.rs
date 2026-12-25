//! What the machine costs: `cargo run --release -p script --example cost`.
//!
//! The numbers of `docs/PLAN_SCRIPTING.md`, 3.11: an empty call, `game.pose`, and 100 ticks,
//! with a real level behind them. Each is the best of many rounds, to leave out what else the
//! computer does.

#[path = "shared/trial.rs"]
mod trial;

use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;
use std::time::Instant;

use engine::{Game, Setup, Tick};
use script::{Lent, Limits, Machine, Script, Value};

const ROUNDS: u32 = 200;
const CALLS: u32 = 10_000;

const SCRIPT: &str = "
local Main = {}
local wall
function Main:loop(n) for i = 1, n do end end
function Main:own(n) local function f(x) return x end for i = 1, n do f(i) end end
function Main:nothing(n) for i = 1, n do game.nothing() end end
function Main:time(n) for i = 1, n do game.time() end end
function Main:pose(n)
    wall = wall or game.object('wall 1')
    for i = 1, n do game.pose(wall) end
end
function Main:position(n)
    wall = wall or game.object('wall 1')
    for i = 1, n do game.position(wall) end
end
function Main:sin(n) local x = 0.5 for i = 1, n do math.sin(x) end end
function Main:floor(n) local x = 0.5 for i = 1, n do math.floor(x) end end
function Main:max(n) local x = 0.5 for i = 1, n do math.max(x, i) end end
function Main:empty() end
function Main:tick()
    wall = wall or game.object('wall 1')
    local position = game.pose(wall).position
    if game.time() > 1e9 or position.y > 1e9 then game.place(wall, position) end
end
return Main";

struct Cost {
    machine: Machine,
    script: Script,
    done: bool,
}

/// Seconds of the fastest round.
fn best(mut round: impl FnMut()) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..ROUNDS {
        let began = Instant::now();
        round();
        best = best.min(began.elapsed().as_secs_f64());
    }
    best
}

impl Cost {
    fn lend<R>(&mut self, cx: &mut Tick, run: impl FnOnce(&Lent, &Script) -> R) -> R {
        let mut host = |row: usize, args: &[Value]| trial::call(cx, row, args);
        let script = &self.script;
        self.machine
            .lend(&mut host, |lent| run(lent, script))
            .expect("it can be lent")
    }

    /// Nanoseconds of one of `count` things that the handler `name` does.
    fn handler(&mut self, cx: &mut Tick, name: &str, count: u32) -> f64 {
        let args = [Value::Number(count.into())];
        let seconds = best(|| {
            let called = self.lend(cx, |lent, script| lent.call(script, name, &args));
            assert_eq!(called, Ok(true), "{name}");
        });
        seconds * 1e9 / f64::from(count)
    }
}

impl Game for Cost {
    fn load(&mut self, cx: &mut Setup) -> Result<(), engine::Error> {
        cx.level("gate")
    }

    fn tick(&mut self, cx: &mut Tick) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        let nothing = self.handler(cx, "loop", CALLS);
        println!("one turn of an empty loop:      {nothing:8.1} ns (taken off below)");
        for (name, what) in [
            ("own", "a function of the script"),
            ("floor", "math.floor"),
            ("max", "math.max"),
            ("sin", "math.sin (from libm)"),
            ("nothing", "game.nothing, an empty call"),
            ("time", "game.time"),
            ("position", "game.position, a vector"),
            ("pose", "game.pose, two tables"),
        ] {
            let cost = self.handler(cx, name, CALLS) - nothing;
            println!("{what:31} {cost:8.1} ns");
        }
        let lend = best(|| self.lend(cx, |_, _| ())) * 1e6;
        println!("lending the engine for a step:  {lend:8.2} us");
        let call = |cost: &mut Self, cx: &mut Tick, name: &str| {
            let seconds = best(|| {
                cost.lend(cx, |lent, script| {
                    for _ in 0..100 {
                        assert_eq!(lent.call(script, name, &[]), Ok(true));
                    }
                });
            });
            seconds * 1e6
        };
        let empty = call(self, cx, "empty");
        println!("100 empty handlers in a step:   {empty:8.2} us");
        let ticks = call(self, cx, "tick");
        println!("100 ticks with 2 calls each:    {ticks:8.2} us");
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let printed = Rc::new(Cell::new(0));
    let machine = || {
        let printed = Rc::clone(&printed);
        Machine::new(Limits::default(), &[trial::LIBRARY], move |_| {
            printed.set(printed.get() + 1);
        })
    };
    let start = best(|| drop(machine().expect("a machine"))) * 1e6;
    println!("a new machine, made and ended:  {start:8.1} us");
    let mut machine = machine()?;
    let load = best(|| {
        drop(
            machine
                .load("cost.luau", SCRIPT.as_bytes())
                .expect("it loads"),
        )
    }) * 1e6;
    println!("loading a file of 25 lines:     {load:8.1} us");

    let script = machine.load("cost.luau", SCRIPT.as_bytes())?;
    let cost = Cost {
        machine,
        script,
        done: false,
    };
    trial::program().headless(cost)?.steps(1);
    Ok(())
}
