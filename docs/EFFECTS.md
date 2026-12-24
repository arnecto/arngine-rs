# Effect files

The engine draws particle effects where a placed model is hit or hits something. A game can
change them and add its own with JSON files in `assets/effects/`, without code. The files are
read at the start and again each time they are saved.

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
`Program::effect` and `set_effect` switch one built-in effect, changed by a file or not.
