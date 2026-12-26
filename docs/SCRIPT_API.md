# What a script can call

This page is made from the list of calls of the engine (`crates/engine/src/game/calls.rs`). Do not edit it by hand: `UPDATE_SCRIPT_API=1 cargo test -p script` writes it anew, and a test fails while it is out of date.

A script is the file `scripts/main.luau` of a project, and `arngine --play <folder of the project>` runs it. `examples/goal` is a small game to begin with. The language is Luau, a dialect of Lua (<https://luau.org>).

## A script

The file returns a table with the functions that the engine calls, the handlers:

```lua
local Main = {}

function Main:start()
    self.state.crate = game.object("model 1")
end

function Main:tick()
    if game.pressed("jump") then
        game.apply_impulse(self.state.crate, vector.create(0, 300, 0))
    end
end

function Main:ui()
    ui.panel("top", function() ui.text(`Time: {game.time()}`) end)
end

return Main
```

- `self.state` is a table for what the script has to remember. It is empty at `start`.
- A script that is saved while the game runs is taken over at once, also in the pause. The new one gets what is in `self.state`: numbers, texts, booleans, vectors, ids and tables of them. Everything else is as in the new file: `local` variables, other fields of `self`, and functions and metatables that were in `self.state`. `start` is not called again; to begin anew, restart the level.
- A saved file that does not load leaves the script from before running.
- `require("parts/score")` runs the file `scripts/parts/score.luau` and gives what it returns, for example a table of functions. A file runs once, however many require it. Write it at the top of a file: it works only while files are loaded, and only for files in `scripts`, in exactly the letters of their names.
- The keys of an action such as `jump` are in `project.json`: `"actions": {"jump": ["Space"]}`. The keys are `A` to `Z`, `0` to `9`, `Up`, `Down`, `Left`, `Right`, `Space`, `Enter`, `Tab`, `Backspace`, `Shift` and `Ctrl`, and the mouse buttons `MouseLeft`, `MouseRight` and `MouseMiddle`. An action with an empty list is for a button.
- For a view through somebody's eyes, `start` calls `game.capture_mouse(true)`, and `tick` turns the view by `game.look()` and calls `game.set_camera`. Esc always gives the mouse back. `examples/first-person` is a small game of this sort.
- For somebody who walks, `start` calls `game.spawn_character(position)`, and `tick` says with `game.walk(character, velocity)` where to go. Floors, walls, steps, slopes and falling are the engine's.
- A model with bones plays the clips of its file: `game.play_animation(character, "walk")`. One whole soldier who walks, reloads and shoots is `crates/script/examples/scripts/soldier.luau`.
- `print(...)` writes a line to the console.
- An error stops the script until its file is saved again or the level restarts; the console has the file, the line and the reason. The game itself goes on. Of what happens meanwhile the script hears only that its timers and its clips are done.
- All scripts together have 64 MB of memory, and one second for a step. The console warns, once in a level, if they take more than 4 ms of each step.

## How to read it

- `game.name(a, b?)` is a call. An argument or result with `?` can be left out or be nothing.
- `number`, `boolean` and `text` are those of Lua. A `vector` is Luau's own, made with `vector.create(x, y, z)`. Distances are in metres, and y is up.
- An `object` (a zone is one too), `timer`, `sound` or `emitter` is an id: a plain value that can be compared and be the key of a table, and that only the engine makes.
- Several results come beside each other: `local position, rotation = game.pose(crate)`.
- A **question** can be asked everywhere. A **command** changes something and is refused while a script shows its panels (`ui`).
- A wrong argument is an error of the script.

## The same run twice

The game goes in fixed steps of 1/60 s, and the same input gives the same run. For that:

- There is no clock and no `math.random`: use `game.time()` and `game.random()`.
- Write `math.pow(x, y)`, not `x ^ y`, unless `y` is 2, 3 or 0.5 written as a number: the operator may differ between Windows and Linux in the last bit.
- `pairs` over keys that are tables or functions goes in the order of their addresses, which differs from run to run. Keys that are ids, numbers or texts are safe. What `tostring` says of a table or a function is not safe either: it shows the address.
- What a table with weak keys or values still holds differs from run to run.

## Handlers

The engine calls them in this order. All can be left out.

### `start`

```
function Main:start()
```

The level stands at its beginning, also after a restart or a change of level. Each time the script is new: its variables and `self.state` are as in the file.

### `module_event`

```
function Main:module_event(name: text, object: object, other: object?, part: text, position: vector, amount: number)
```

Something that a module of the engine reports.

### `impact`

```
function Main:impact(object: object, other: object?, position: vector, speed: number)
```

A model hit something, or was hit, at 2 m/s or more. `other` is the second object if that is a model too.

### `contact_ended`

```
function Main:contact_ended(object: object, other: object?)
```

They no longer touch, or one of the two is gone.

### `contact_began`

```
function Main:contact_began(object: object, other: object?)
```

Two things began to touch; the first can be moved. The ground does not count.

### `zone_entered`

```
function Main:zone_entered(zone: object, object: object)
```

The middle of an object that moves came into a zone.

### `zone_left`

```
function Main:zone_left(zone: object, object: object)
```

It left the zone, or one of the two is gone.

### `timer`

```
function Main:timer(name: text?, timer: timer)
```

The time of a timer is over. `name` is what `game.start_timer` was given.

### `animation_done`

```
function Main:animation_done(object: object, layer: text)
```

A clip that plays once came to its end (`game.play_animation`, `game.add_animation`). `layer` is `lower`, where the character stays in the last pose, `upper` or `added`. A clip that another one replaced or that was stopped tells nothing.

### `tick`

```
function Main:tick()
```

Once in every step, 60 times a second, after the events.

### `paused_tick`

```
function Main:paused_tick()
```

Instead of all of the above in every step while the game is paused.

### `ui`

```
function Main:ui()
```

Once in every step, after `tick` or `paused_tick`, and after `start`: what the game shows, with the calls of `ui`. It can ask but not command.

## Finding objects and zones

### `game.object`

```
game.object(name: text) -> object?
```

Question. The object with this name in the editor's list, for example "wall 2".

### `game.objects`

```
game.objects() -> list of object
```

Question. All objects of the running level, zones not among them: those of the level in their order, then the spawned ones.

### `game.zone`

```
game.zone(name: text) -> object?
```

Question. The zone with this name. A start point of a map from Blender is a zone too, called `spawn_1`, `spawn_2` and so on: `pose` gives the point and the way one faces there.

### `game.name`

```
game.name(object: object) -> text?
```

Question. The name of an object in the editor's list, the reverse of `object`.

### `game.kind`

```
game.kind(object: object) -> text?
```

Question. The kind of an object, as level files call it, for example `wall` or `model`.

### `game.model_of`

```
game.model_of(object: object) -> text?
```

Question. The model file of an object, relative to `assets`; nothing for one that is no model.

## Where things are and how they move

### `game.pose`

```
game.pose(object: object) -> vector?, vector?
```

Question. Where an object or a zone is (metres, y up) and how it is turned: yaw, pitch and roll in degrees, as the editor shows them.

### `game.velocity`

```
game.velocity(object: object) -> vector?, vector?
```

Question. How fast an object moves (m/s) and turns (the axis it turns about, as long as the speed in radians a second); nothing for what has no velocity.

### `game.is_movable`

```
game.is_movable(object: object) -> boolean
```

Question. Whether forces move it: a movable model, or what a module moves.

### `game.is_inside`

```
game.is_inside(zone: object, object: object) -> boolean
```

Question. Whether an object is in a zone, by the events there have been.

### `game.ray`

```
game.ray(from: vector, direction: vector, max_distance: number, ignore?: object) -> vector?, vector?, number?, object?
```

Question. The first thing that a ray from `from` along `direction` hits within `max_distance` metres. It gives the point, the way out of the surface there, the distance and the object, which is nothing for the ground; all are nothing if it hits nothing.

Left out:

- `ignore`: nothing is left out

## Changing the level

### `game.spawn`

```
game.spawn(model: text, position: vector, movable?: boolean, scale?: number, collider?: text, rotation?: vector) -> object
```

Command. Puts a model (`.glb` or `.gltf`, relative to `assets`) into the running level. It is gone after a restart; the level file is not changed. An error for a file that is missing or broken, and when there are 500 models.

Left out:

- `movable`: false: it stands still
- `scale`: 1; from 0.1 to 10
- `collider`: "box"; or "hull" or "mesh"
- `rotation`: not turned

### `game.remove`

```
game.remove(object: object) -> boolean
```

Command. Takes an object out of the running level; a restart brings it back. False for an object of a module, a zone, the ground and what is gone already.

### `game.set_solid`

```
game.set_solid(object: object, solid: boolean) -> boolean
```

Command. Lets a spawned still model be hit and in the way, as it is at first, or be only seen: rays and characters go through it, for example through a rifle in the hands. False for anything else, such as a movable model or one of the level.

### `game.set_seen_in`

```
game.set_seen_in(object: object, seen_in: text) -> boolean
```

Command. Shows a model and what is at its bones in "both" the picture and the shadows, as it is at first, only in the "picture", without a shadow, or only as a "shadow". For a view through the eyes of the player: the hands are seen only in the picture, and a whole body at the feet casts the shadow. Rays and bodies do not notice it. False for an object that shows no model.

### `game.place`

```
game.place(object: object, position: vector, rotation?: vector) -> boolean
```

Command. Puts an object somewhere else at once, pushing nothing. Rotation as `pose` gives it. False if it cannot be moved.

Left out:

- `rotation`: it stays turned as it is

### `game.apply_impulse`

```
game.apply_impulse(object: object, impulse: vector) -> boolean
```

Command. Gives a movable model a push (newton seconds) at its centre of mass. False for anything else, such as a still model.

### `game.apply_impulse_at`

```
game.apply_impulse_at(object: object, impulse: vector, point: vector) -> boolean
```

Command. `apply_impulse` at a point of the world, which also turns the model.

### `game.restart_level`

```
game.restart_level()
```

Command. Puts the level back to its beginning, after this step.

### `game.change_level`

```
game.change_level(name: text)
```

Command. Changes to the level of this name after this step. An error if there is no such file.

## Characters that walk

### `game.spawn_character`

```
game.spawn_character(position: vector, yaw?: number, model?: text, height?: number, radius?: number, step?: number, slope?: number, push?: number) -> object
```

Command. Puts a character into the running level, its feet at `position`: an upright body that goes where `walk` says, stands on floors, falls, climbs small steps and slopes and does not go through things. It is an object: `pose` and `place` are about its feet, rays hit it (leave it out with `ignore` when you aim through its eyes), zones notice its middle, and it is gone after a restart. `model` is a file as for `spawn`. `step` is the highest step (metres) and `slope` the steepest slope (degrees) that it walks up, `push` the force (newtons) with which it moves movable models out of its way. An error for a value outside its limits, a missing model, and when there are 64 characters.

Left out:

- `yaw`: 0: it faces +x
- `model`: nothing is seen of it
- `height`: 1.8; from 0.5 to 3
- `radius`: 0.3; from 0.1 to 1
- `step`: 0.35; from 0 to 1
- `slope`: 45; from 0 to 80
- `push`: 1000; from 0 to 10000

### `game.walk`

```
game.walk(character: object, velocity: vector) -> boolean
```

Command. Lets a character go with this velocity (m/s, at most 50) until it is called again; only the horizontal part counts. On the ground it has that velocity at once, in the air little by little. `velocity` tells how it really moves. False for what is no character.

### `game.jump`

```
game.jump(character: object, height?: number) -> boolean
```

Command. Lets a character jump so many metres high. False if it does not: it jumps only from the ground.

Left out:

- `height`: 1; at most 20

### `game.turn`

```
game.turn(character: object, yaw: number) -> boolean
```

Command. Turns a character so that it, and its model, faces `game.direction(yaw, 0)`. Where it goes is a matter of `walk`. False for what is no character.

### `game.on_ground`

```
game.on_ground(character: object) -> boolean
```

Question. Whether a character stood on something after the last step.

## Animations and things in the hand

### `game.play_animation`

```
game.play_animation(object: object, clip: text, looped?: boolean, speed?: number, fade?: number, from_bone?: text, blend?: text, weight?: number)
```

Command. Plays a clip of its file on a model with bones, from the pose that it has now and in place: where the character goes is a matter of `walk` or `place`. A loop that plays already goes on and only gets the new speed and weight, so this can be called in every step; any other clip begins anew. With `looped` false it plays once, and `animation_done` tells when it is over. With `from_bone` it plays in the layer "upper" and moves only this bone and what hangs on it, over what the rest of the body does: "spine" for a `reload` while walking. `blend` is a second loop that is mixed in, and `weight` how much of it, from 0 to 1: `game.play_animation(me, "walk", true, 1, nil, nil, "run", 0.5)`. Both keep the same share of their rounds. An error for a model without bones, a clip or bone that the file does not have (it names those that there are), and a number outside its limits.

Left out:

- `looped`: true
- `speed`: 1; from -4 to 4, below 0 backwards
- `fade`: 0.15 seconds
- `from_bone`: the whole body, in the layer "lower"
- `blend`: only `clip` plays
- `weight`: it goes with `blend`, and only with it

### `game.add_animation`

```
game.add_animation(object: object, clip: text, looped?: boolean, speed?: number, fade?: number, from_bone?: text, weight?: number)
```

Command. Adds the movement of a clip, in the layer "added", to whatever the character plays, for example the recoil of `shoot` while it walks. There is one such clip at a time, and a new one takes its place. If it is not looped it ends by itself, and `animation_done` tells when. Errors as for `play_animation`.

Left out:

- `looped`: false
- `speed`: 1; from -4 to 4, below 0 backwards
- `fade`: 0.05 seconds
- `from_bone`: the whole body
- `weight`: 1, all of it; from 0

### `game.stop_animation`

```
game.stop_animation(object: object, layer?: text, fade?: number) -> boolean
```

Command. Ends what a layer of a character plays; there is no `animation_done` for it. Without the upper layer the body does what the lower one does, and without that it stands as it was modelled. False if the layer plays nothing, and for a fade below 0.

Left out:

- `layer`: "lower"; or "upper" or "added"
- `fade`: 0.15 seconds

### `game.animation`

```
game.animation(object: object, layer?: text) -> text?, number?, number?
```

Question. The clip that a layer of a character plays, or whose last pose it holds, where in the clip it is and how long the clip is, in seconds at a speed of 1. Of two loops that are mixed it is the first. Nothing for a layer that plays nothing, also while it fades out.

Left out:

- `layer`: "lower"; or "upper" or "added"

### `game.bone_pose`

```
game.bone_pose(object: object, bone: text) -> vector?, vector?
```

Question. Where a bone of a character is in the world now, and how it is turned, as `pose` tells it: for a flash at the muzzle or a thing that falls from the hand. Let shots begin at the camera or the body and not here, so that no animation changes who is hit. Nothing for a model without bones and a bone that its file does not have.

### `game.attach`

```
game.attach(object: object, bone: text, model: text, part?: text)
```

Command. Shows a model at a bone of a character, for example a rifle in its hand, until `detach`: a file as for `spawn`, or only its node `part`. It takes the place of what was at that bone, and the same call again changes nothing. It is only seen: no object, and nothing hits it. To drop it, detach it and `spawn` a movable model at `bone_pose`. An error for a model without bones, a bone, file or part that there is not (it names the bones and parts that there are), and for a ninth thing on one character.

Left out:

- `part`: the whole file

### `game.detach`

```
game.detach(object: object, bone: text) -> boolean
```

Command. Takes away what `attach` has put at a bone. False if there was nothing.

## Input

### `game.down`

```
game.down(action: text, player?: number) -> boolean
```

Question. Whether a player holds an action. One that the program does not have is never held.

Left out:

- `player`: the first player, 1

### `game.pressed`

```
game.pressed(action: text, player?: number) -> boolean
```

Question. Whether a player has begun an action since the last step: once for one press of its key or click of its button.

Left out:

- `player`: the first player, 1

### `game.axis`

```
game.axis(negative: text, positive: text, player?: number) -> number
```

Question. -1 while the action `negative` is held, 1 for `positive`, 0 for both or neither.

Left out:

- `player`: the first player, 1

### `game.look`

```
game.look(player?: number) -> number, number
```

Question. How far a player turned the view with the mouse since the last step, in degrees: to the right, and up. It counts only while the game has the mouse (`capture_mouse`). For a mouse that turns faster or slower, multiply it.

Left out:

- `player`: the first player, 1

### `game.capture_mouse`

```
game.capture_mouse(captured: boolean)
```

Command. Takes the mouse for the game, or with false gives it back: the cursor is hidden and its movement is `look`. The player has it back at once in the pause (Esc), in the editor and in another window, which pauses the game; it is taken again when the game goes on. A start of the level gives it back, so `start` is a place for this.

### `game.mouse_captured`

```
game.mouse_captured() -> boolean
```

Question. Whether the game has taken the mouse with `capture_mouse`, also while it is paused.

## Time, chance and the game

### `game.time`

```
game.time() -> number
```

Question. Seconds of the simulation since the level began; they stand while paused.

### `game.start_timer`

```
game.start_timer(seconds: number, name?: text) -> timer
```

Command. Starts a timer of so many seconds of the simulation. When they are over, the handler `timer` is called with the name.

Left out:

- `name`: the timer has none

### `game.stop_timer`

```
game.stop_timer(timer: timer)
```

Command. Stops a timer; it then never reports.

### `game.time_left`

```
game.time_left(timer: timer) -> number
```

Question. How long a timer still runs, in seconds; 0 when it is done or stopped.

### `game.random`

```
game.random() -> number
```

Command. A number from 0 up to, but not, 1. The numbers are the same, in the same order, after every start of a level.

### `game.paused`

```
game.paused() -> boolean
```

Question. Whether the game is paused.

### `game.pause`

```
game.pause(paused: boolean)
```

Command. Pauses the game, or with false lets it go on, from the next step on.

### `game.quit`

```
game.quit()
```

Command. Ends the program.

## Saved progress

### `game.save`

```
game.save(key: text, value: number, boolean or text)
```

Command. Keeps a value for the next run of the program. A key has 1 to 64 bytes, a text at most 512, and there are at most 256 values.

### `game.saved`

```
game.saved(key: text) -> number, boolean or text?
```

Question. A value of the saved progress; nothing if there is none of this key.

### `game.forget_saved`

```
game.forget_saved(key: text)
```

Command. Takes a value out of the saved progress.

### `game.write_save`

```
game.write_save()
```

Command. Writes the saved progress to the disk now. It is written anyway when the game is paused, restarts, changes the level or ends, so this is for moments, not for every step.

## Camera

### `game.set_camera`

```
game.set_camera(eye: vector, target: vector, fov?: number, roll?: number)
```

Command. Puts the camera at `eye`, looking at `target`, where it stays until it is put elsewhere, `follow` is called or the level starts again. For a view through somebody's eyes call it in every step, with `eye + game.direction(yaw, pitch)` as the target. `fov` is how much is seen from the bottom to the top of the picture, from 5 to 120 degrees. `roll` is how far the camera leans to its right, in degrees; the middle of the picture stays. It changes only what is seen.

Left out:

- `fov`: 60
- `roll`: 0, upright

### `game.direction`

```
game.direction(yaw: number, pitch: number) -> vector
```

Question. The way one looks with these angles in degrees, of length 1: for `set_camera`, `ray` and a push. They are the first two of the rotation that `pose` gives: with `yaw` 0 one looks along +x, and a larger one turns to the left; a larger `pitch` looks up, to 89 at most.

### `game.follow`

```
game.follow(object: object)
```

Command. Lets the camera follow an object from behind.

### `game.show_crosshair`

```
game.show_crosshair(on: boolean)
```

Command. Shows a small cross in the middle of the picture, which is where the camera looks, or with false hides it. It is hidden while the game is paused and after a start of the level.

### `game.set_screen_effect`

```
game.set_screen_effect(effect: text, strength: number)
```

Command. Changes the finished picture, below the panels and the crosshair, for example to that of a small camera. 0 switches an effect off, 1 is its full strength; it holds until it is set again. `wide_lens` bulges the picture, and its middle looks nearer, so give `set_camera` a larger `fov` with it; `vignette` darkens the corners; `grain` is the noise of a sensor; `fringe` colours edges away from the middle; `desaturate` takes the colour out; `smear` blurs the picture while the camera turns. `exposure`, how bright it is, and `contrast` go from -1 to 1. The middle of the picture stays where it is, so what is aimed at does, too. Everything is off after a start of the level. It changes only what is seen.

## Sound and effects

### `game.sound`

```
game.sound(file: text) -> sound
```

Command. The sound of a `.wav` file of `assets/sounds`, for `play`. The first call for a file reads it; one that is missing or broken is reported and stays silent.

### `game.play`

```
game.play(sound: sound, volume?: number, pitch?: number, at?: vector)
```

Command. Plays a sound once.

Left out:

- `volume`: 1, as recorded
- `pitch`: 1; 2 is an octave higher
- `at`: it is heard everywhere alike

### `game.play_at`

```
game.play_at(sound: sound, position: vector)
```

Command. Plays a sound once at a place in the world.

### `game.emit`

```
game.emit(name: text, at: vector, direction?: vector, velocity?: vector, count?: number, speed_scale?: number, size_scale?: number)
```

Command. One burst of particles of an effect: `sparks`, `dust`, `shards` or one of a file of `assets/effects`. `direction` is the middle of the cone, `velocity` (m/s) is added to every particle. An error if there is no effect of this name.

Left out:

- `direction`: up
- `velocity`: none
- `count`: as the effect says
- `speed_scale`: 1
- `size_scale`: 1

### `game.start_emitter`

```
game.start_emitter(name: text, at: vector, rate: number, on?: object, seconds?: number, direction?: vector) -> emitter
```

Command. Particles that keep coming, `rate` of them a second, at most 64 emitters. With `on`, `at` and `direction` are in the object's own frame and turn with it.

Left out:

- `on`: it stays at its place in the world
- `seconds`: until it is stopped
- `direction`: up

### `game.stop_emitter`

```
game.stop_emitter(emitter: emitter)
```

Command. Ends an emitter; its particles live on.

### `game.set_effects`

```
game.set_effects(on: boolean)
```

Command. Switches all effects, the engine's own on impacts too.

### `game.set_effect`

```
game.set_effect(effect: text, on: boolean)
```

Command. Switches one of the engine's own effects on impacts.

## Panels over the picture

### `ui.panel`

```
ui.panel(place: text, content: function)
```

For `ui`. A panel at `top_left`, `top`, `top_right`, `left`, `centre`, `right`, `bottom_left`, `bottom` or `bottom_right`, as large as what `content` puts into it, one thing below the other.

### `ui.text`

```
ui.text(text: text)
```

For `ui`. A line of text in a panel.

### `ui.title`

```
ui.title(text: text)
```

For `ui`. A line of large text in a panel.

### `ui.bar`

```
ui.bar(filled: number)
```

For `ui`. A bar in a panel, filled from 0, empty, to 1, full.

### `ui.button`

```
ui.button(action: text, text: text)
```

For `ui`. A button in a panel. A click on it is `game.pressed(action)` in the next step, as a key of that action would be.

## What games in Rust have and scripts do not

- `level`: `Setup` only: the first level is the project's, and a script changes it with `change_level`.
- `sound_loop`: `Setup` only: a loop is made once, before anything runs, and scripts have no such moment.
- `set_loop`: a script cannot make a loop to change (see `sound_loop`).
- `add_effect`: an effect built in code; scripts use effect files (`assets/effects`).
- `find_effect`: it gives an effect built in code.
- `emit_effect`: it takes an effect built in code; see `emit`.
- `start_emitter_of`: it takes an effect built in code; see `start_emitter`.
- `raw_ui`: egui itself, which is no part of the game API.
