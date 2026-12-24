# Effects

The engine draws particle effects where a placed model is hit or hits something. A game can
change them and add its own with JSON files in `assets/effects/`, without code, or emit and
program them from Rust ([below](#from-code)). The files are read at the start and again each
time they are saved.

Effects only look. They never change a run or a state hash, and use no random numbers of the
game.

## Names

One file is one effect, named after the file: `assets/effects/<name>.json`, where `<name>` has
up to 64 of `a-z`, `0-9`, `-` and `_`.

- `sparks.json`, `dust.json` and `shards.json` change the built-in effect of that name. Only
  what the file says changes; deleting the file brings the built-in effect back.
- Any other name is a new effect. It needs `shape`; what else it leaves out is as in the
  built-in effect of that shape. Without a `trigger` it is loaded and nothing emits it.

## Fields

| Field | Value | Meaning |
|---|---|---|
| `shape` | `"spark"`, `"dust"`, `"shard"` | glowing streak, soft puff, solid tumbling piece |
| `count` | 0 to 500 | particles of one impact at 8 m/s; slower hits get fewer, faster up to 1.5 times |
| `speed` | `[low, high]`, 0 to 50 | m/s |
| `spread_degrees` | 0 to 180 | half angle of the cone around the burst |
| `lifetime` | `[low, high]`, 0.02 to 20 | s |
| `size` | `[low, high]`, 0.005 to 2 | m: spark length, dust radius, shard side |
| `colour` | `[[r, g, b, a], [r, g, b, a]]`, 0 to 1 | at the start and the end of the life; linear light; `a` counts for dust only |
| `gravity` | -2 to 4 | share of gravity; negative rises |
| `drag` | 0 to 20 | share of the speed that the air takes each second |
| `bounce` | 0 to 1 | share of the speed kept off the ground and still boxes |
| `trigger` | object | which impacts emit it |

## Trigger

| Field | Value | Meaning |
|---|---|---|
| `min_speed` | 2 to 100 | least closing speed of the impact, m/s (2 without it) |
| `model` | for example `"models/crate.glb"` | only impacts in which this model takes part; `/`, as in the level file |
| `replaces` | list of `"sparks"`, `"dust"`, `"shards"` | built-in effects that such an impact then does not get; new effects only |

The built-in effects have `min_speed` 5 (sparks), 2 (dust) and 3 (shards), which their files may
change. An effect of shape `spark` is left out where a module's body, such as a car, strikes a
still model, because the module makes its own sparks there.

## Errors

A file with broken JSON, a wrong or out-of-range value, more than 16 KiB or that cannot be read
is reported in the console with its name and field. The last good version of it stays; if there
is none, the file is ignored. Unknown keys are reported and do nothing. At most 32 files are
read, the first by name. There are never more than 4096 particles at once; a new one then takes
the place of the oldest.

## Switches

`Program::effects(false)` and `set_effects(false)` switch off all effects, own ones too.
`Program::effect` and `set_effect` switch one built-in effect, changed by a file or not. They
are about impacts only: what a game emits itself is held back by the switch of all alone.

## From code

`Tick` (in `Game::start`, `event`, `tick`) emits; `Setup` and `Tick` name own effects.

| Method | What it does |
|---|---|
| `add_effect(name, effect)` | names an `Effect` built in Rust |
| `find_effect(name)` | the `Effect` of that name, to change and use |
| `emit(name, emission)`, `emit_effect(&effect, emission)` | one burst |
| `start_emitter(name, emitter)`, `start_emitter_of(&effect, emitter)` | particles that keep coming; gives an `EmitterId` |
| `stop_emitter(id)` | ends it |

A name is looked up among the effects of the code, then the built-in ones (as their files have
them) and the files. A built-in name cannot be taken by code. An unknown name is an `Error`,
and so is a value that is no number.

- `Effect` has the fields of a file (`spread` in radians) and `behaviour`. Start from
  `Effect::SPARKS`, `DUST` or `SHARDS`.
- `Emission` is where and which way (`at`, `direction`, `velocity`) and what differs this time:
  `count`, `colour`, `speed_scale`, `size_scale`, `behaviour`.
- `Emitter` adds `rate` (particles a second), `seconds` (`None`: until stopped) and `on`, an
  object or zone that it moves and turns with. It keeps the effect as it was when it started.
  A restart or another level ends all emitters; there are at most 64.

### Behaviour

`behaviour` is a plain `fn(&mut ParticleView)`, called once a step (1/60 s) for each living
particle of the effect. It may change `position`, `velocity` (both stay), `size` and `colour`
(both start again from the effect in every step) and call `kill`. It reads `progress`, `age`,
`lifetime`, `origin`, `dt` and `random` (a number of the particle's own). A function without
captures needs no memory and cannot reach the game, and its cost is bounded by the 4096
particles. A particle whose values stop being numbers ends.

### Impacts

`Event::Impact { object, other, position, speed }` tells a game of each impact of a model, also
while effects are switched off. The engine's burst is then already there. A game that wants
only its own switches the built-in ones off (`set_effect`), or names them in `replaces` of an
effect file for one model.

### Example

`cargo run --release --example gate` shows this (`crates/engine/examples/shared/gate_game.rs`).

```rust
use engine::{
    Effect, Emission, Emitter, Error, Event, Game, ParticleView, Setup, Tick, Vec3,
};

fn swirl(particle: &mut ParticleView) {
    let out = particle.position - particle.origin();
    particle.velocity += Vec3::new(-out.z, 0.0, out.x) * (4.0 * particle.dt());
}

struct Magic;

impl Game for Magic {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        let effect = Effect {
            count: 60,
            gravity: -0.1,
            behaviour: Some(swirl),
            ..Effect::DUST
        };
        cx.add_effect("magic", effect)
    }

    fn start(&mut self, cx: &mut Tick) {
        let chimney = Emitter::at(Vec3::new(4.0, 2.0, 0.0), 20.0);
        if let Err(error) = cx.start_emitter("dust", chimney) {
            eprintln!("{error}");
        }
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        if let Event::Impact { position, speed, .. } = event
            && speed > 6.0
        {
            let emission = Emission {
                count: Some(20),
                ..Emission::at(position)
            };
            if let Err(error) = cx.emit("magic", emission) {
                eprintln!("{error}");
            }
        }
    }
}
```
