//! A small game on the engine's own scene: the wall slides across the level through the
//! zone "gate". `examples/gate.rs` shows it in a window and `tests/game.rs` runs it
//! without one. It uses nothing but the game API.
//!
//! It also shows effects from code (`docs/EFFECTS.md`): a fountain beside the gate,
//! dust at an end of the wall, and confetti when the wall goes in or out or when Space is pressed.

use std::path::Path;

use engine::{
    Effect, Emission, Emitter, Error, Event, Game, ObjectId, ParticleShape, ParticleView, Place,
    PlayerId, Pose, Program, Setup, Tick, Ui, Vec3,
};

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
        .action("confetti", &["Space"])
}

/// Each piece of confetti has its own bright colour and sways as it falls.
fn flutter(particle: &mut ParticleView) {
    const COLOURS: [[f32; 4]; 4] = [
        [0.9, 0.05, 0.1, 1.0],
        [1.0, 0.7, 0.0, 1.0],
        [0.05, 0.7, 0.15, 1.0],
        [0.05, 0.25, 1.0, 1.0],
    ];
    particle.colour = COLOURS[(particle.random() * 4.0) as usize % 4];
    let phase = particle.age() * 6.0 + particle.random() * 20.0;
    let sway = Vec3::new(phase.sin(), 0.0, phase.cos());
    particle.velocity += sway * (6.0 * particle.dt());
}

/// The game's own effects, which only this example has.
const CONFETTI: Effect = Effect {
    count: 150,
    speed: [3.0, 9.0],
    spread: 1.0,
    lifetime: [2.0, 3.5],
    size: [0.14, 0.26],
    gravity: 0.35,
    drag: 1.2,
    bounce: 0.1,
    shape: ParticleShape::Shard,
    behaviour: Some(flutter),
    ..Effect::SHARDS
};

const FOUNTAIN: Effect = Effect {
    speed: [7.0, 9.0],
    spread: 0.15,
    lifetime: [1.0, 1.5],
    size: [0.2, 0.35],
    colour: [[0.3, 0.8, 1.0, 1.0], [0.1, 0.2, 1.0, 1.0]],
    ..Effect::SPARKS
};

/// A burst of confetti over the gate, higher than the wall.
fn celebrate(cx: &mut Tick, gate: Option<ObjectId>) {
    let Some(pose) = gate.and_then(|gate| cx.pose(gate)) else {
        return;
    };
    report(cx.emit("confetti", Emission::at(pose.position + Vec3::Y * 1.5)));
}

/// Effects are for the eyes: one that fails is reported and the game goes on.
fn report<T>(result: Result<T, Error>) {
    if let Err(error) = result {
        eprintln!("error: {error}");
    }
}

impl Game for Gate {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.add_effect("confetti", CONFETTI)?;
        cx.level(self.level)
    }

    fn start(&mut self, cx: &mut Tick) {
        self.wall = cx.object("wall 1");
        self.gate = cx.zone("gate");
        (self.entered, self.left) = (0, 0);
        self.starts += 1;
        // Emitters end with their level, so each try starts its own.
        if let Some(gate) = self.gate.and_then(|gate| cx.pose(gate)) {
            // Beside the path of the wall, which would else hide it.
            let at = Vec3::new(gate.position.x - 5.5, 0.1, gate.position.z);
            report(cx.start_emitter_of(&FOUNTAIN, Emitter::at(at, 60.0)));
        }
        if self.wall.is_some() {
            let trail = Emitter {
                on: self.wall,
                ..Emitter::at(Vec3::new(-4.2, -1.2, 0.0), 30.0)
            };
            report(cx.start_emitter("dust", trail));
        }
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        match event {
            Event::ZoneEntered { zone, .. } if Some(zone) == self.gate => {
                self.entered += 1;
                celebrate(cx, self.gate);
            }
            Event::ZoneLeft { zone, .. } if Some(zone) == self.gate => {
                self.left += 1;
                celebrate(cx, self.gate);
            }
            _ => {}
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "again") {
            cx.restart_level();
        }
        if cx.pressed(PlayerId::FIRST, "confetti") {
            celebrate(cx, self.gate);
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
            panel.text("Space throws confetti");
        });
    }
}
