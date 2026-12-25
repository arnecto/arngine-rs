//! 100 reloads do not grow the memory. It is that of the whole program, so this test is alone
//! in its file.

use std::path::Path;

use engine::Program;
use script::ScriptGame;

/// Bytes that the program has for itself.
fn memory() -> u64 {
    let id = std::process::id().to_string();
    let (program, args) = if cfg!(windows) {
        let ask = format!("(Get-Process -Id {id}).PrivateMemorySize64");
        (
            "powershell",
            vec!["-NoProfile".into(), "-Command".into(), ask],
        )
    } else {
        ("ps", vec!["-o".into(), "rss=".into(), "-p".into(), id])
    };
    let output = std::process::Command::new(program).args(args).output();
    let text = String::from_utf8(output.expect("it runs").stdout).expect("a number");
    let number: u64 = text.trim().parse().expect("a number");
    number * if cfg!(windows) { 1 } else { 1024 }
}

#[test]
fn a_hundred_reloads_do_not_grow_the_memory() {
    let name = format!("arngine-reload-memory-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).expect("a folder");
    let main = folder.join("main.luau");
    // A state of several MB: one machine that is not given back would be seen, and so would
    // garbage in the new one.
    let write = |number: u32| {
        let broken = if number % 3 == 0 { "(" } else { "" };
        let text = format!(
            "local Main = {{}}
            function Main:start()
                self.state.count, self.state.all = 0, {{}}
                for i = 1, 40000 do self.state.all[i] = {{i, tostring(i)}} end
            end
            function Main:tick()
                self.state.count += 1
                self.state.number = {number}
                assert(#self.state.all == 40000 and self.state.all[40000][2] == '40000')
            end {broken}
            return Main"
        );
        std::fs::write(&main, text).expect("written");
    };
    write(1);
    let levels = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/examples/levels");
    let program = Program::new("Memory").levels(levels);
    let game = ScriptGame::open(&folder).level("gate");
    let mut game = program.headless(game).expect("it loads");
    let mut early = 0;
    for number in 2..=121 {
        write(number);
        game.files_changed(&[]);
        game.steps(1);
        assert_eq!(game.game().stopped(), None);
        assert_eq!(game.game().refused().is_some(), number % 3 == 0);
        if number == 21 {
            early = memory();
        }
    }
    let late = memory();
    println!("{} MB after 20, {} MB after 120", early >> 20, late >> 20);
    // The state alone takes about 5 MB, so 100 of them would be 500.
    assert!(late < early + (30 << 20), "{early} {late}");
    std::fs::remove_dir_all(&folder).expect("removed");
}
