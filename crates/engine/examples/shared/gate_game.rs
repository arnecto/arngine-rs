//! A small game on the engine's own scene: the wall slides across the level through the
//! zone "gate". `examples/gate.rs` shows it in a window and `tests/game.rs` runs it
//! without one. It uses nothing but the game API.

use std::path::Path;

use engine::{Error, Event, Game, ObjectId, Place, PlayerId, Pose, Program, Setup, Tick, Ui, Vec3};

/// Metres that the wall moves in a step.
const SPEED: f32 = 0.1;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gate {
    /// The level that the game loads at its start.
    pub level: &'static str,
    wall: Option<ObjectId>,
    gate: Option<ObjectId>,
    /// How often the wall came into the gate and went out of it, in this try.
    pub entered: u32,
    pub left: u32,
    /// How often a try began.
    pub starts: u32,
}

impl Gate {
    pub fn on(level: &'static str) -> Self {
        Self {
            level,
            ..Self::default()
        }
    }
}

/// The program of the game, with the levels of the examples.
pub fn program() -> Program {
    let levels = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/levels");
    Program::new("Gate")
        .levels(levels)
        .action("again", &["R"])
        .action("next", &["N"])
}

impl Game for Gate {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level(self.level)
    }

    fn start(&mut self, cx: &mut Tick) {
        self.wall = cx.object("wall 1");
        self.gate = cx.zone("gate");
        (self.entered, self.left) = (0, 0);
        self.starts += 1;
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        match event {
            Event::ZoneEntered { zone, .. } if Some(zone) == self.gate => self.entered += 1,
            Event::ZoneLeft { zone, .. } if Some(zone) == self.gate => self.left += 1,
            _ => {}
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "again") {
            cx.restart_level();
        }
        if cx.pressed(PlayerId::FIRST, "next")
            && let Err(error) = cx.change_level("gate-near")
        {
            eprintln!("error: {error}");
        }
        if let Some(wall) = self.wall
            && let Some(Pose { position, rotation }) = cx.pose(wall)
        {
            let position = position + Vec3::Z * SPEED;
            cx.place(wall, Pose { position, rotation });
        }
    }

    fn ui(&self, cx: &mut Ui) {
        cx.panel(Place::TopLeft, |panel| {
            panel.text(&format!("In: {}  Out: {}", self.entered, self.left));
            panel.text("R restarts, N changes the level");
        });
    }
}
