//! The smallest program: the engine's scene with nothing but the ground, in a window. F1
//! opens the editor.

use engine::{Error, Game, Program};

struct Empty;

impl Game for Empty {}

fn main() -> Result<(), Error> {
    Program::new("Empty").run(Empty)
}
