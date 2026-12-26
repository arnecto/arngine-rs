# Plan: skins, animations and things in the hand

Status: accepted by the owner on 2026-12-26 with every recommendation of section 8; A1 starts after walking (G6). Only a document so far: no engine code was changed, nothing was compiled or measured for it. It works out G17 and G18 of `PLAN_ENGINE_GAPS.md` for one use: a soldier and a raider that walk, aim, shoot, reload and die with a rifle in the hand.

Agreed order before it: Lua L5, a camera moved by the mouse (G5), walking (G6). Section 7 says which steps truly need them.

## 1. Recommendation in short

- **Skinning on the GPU**, in the vertex shader of the existing model layer. No new crate, no new workspace crate.
- **What plays is part of the simulation; how it looks is not.** The step moves clip times and tells when a clip is over; bones are computed for drawing, or when a game asks where one is.
- **Two layers a character**: the whole body, and one that replaces it from a chosen bone up. That gives "reload while walking" with the seven clips we have.
- **Things in the hand are attachments, not objects**: a model, or one node of it, drawn at a bone. No collider, no id, nothing in the hash. The rifle and its magazine are two attachments.
- **The same calls in Rust and Luau**, through the list in `game/calls.rs`.
- Six steps, A1 to A6. After A3 a Rust game shows a walking soldier; after A5 a Lua game has all of it.

## 2. What exists

### 2.1 The files

Made by `assets/models/make_rig.py`; two builds give the same bytes.

| | `soldier_rigged.glb` | `raider_rigged.glb` |
|---|---|---|
| Size, of it animations | 1.76 MB, 109 KB | 1.69 MB, 109 KB |
| Triangles, vertices | 14,226, 12,305 | 14,857, 13,191 |
| Skin | 36 joints, at most 4 weights a vertex, joint numbers in 8 bits | the same |

Each has one mesh, one material, one 2048 x 2048 colour texture and seven clips at 30 frames a second, keys `LINEAR` or `STEP`:

| Clip | Length | Plays | Note |
|---|---|---|---|
| `idle` | 90 frames | loop | |
| `walk` | 30 | loop | feet fit 1.2 m/s |
| `run` | 20 | loop | feet fit 3.2 m/s |
| `aim` | 90 | loop | |
| `shoot` | 10 | once | begins and ends on the first pose of `aim` |
| `reload` | 90 | once | the same |
| `death` | 42 | once | begins on the first pose of `idle`, ends lying |

- The bone `root` never moves: the game moves the character, the clip moves it in place.
- The bone `weapon` (child of `hand.R`) has the frame of the rifle files, so a rifle needs no offset. The bone `magazine` (child of `weapon`) moves in `reload` only.
- `rifle_parts.glb` and `raider_rifle_parts.glb` hold two nodes, `rifle` and `magazine`, with one shared texture.

### 2.2 The engine

- **`model::load` reads the whole file**: all nodes, meshes and primitives of the scene, with its own checks and limits, since the accessors of the `gltf` crate panic on broken files (`crates/engine/src/model.rs`). It ignores skins, weights and animations **without a warning**.
- **`model_library::bake` then flattens it**: every mesh is put where its node stands and joined by material. Nodes are gone after that, so a part of a file can neither move nor be drawn alone.
- **Correction.** The journal of 2026-12-26, and the request for this plan, say that the engine reads only the first model of a file. That is true only of `assets::load_gltf`, which the sphere demo of `crates/slice` uses. A model placed in a level has all its meshes, so by the code `rifle_parts.glb` shows rifle and magazine together, and a rigged soldier shows in the pose it was modelled in. Neither file has been opened in the engine yet; A1 begins with that.
- **Drawing** (`render/models.rs`, `assets/shaders/model.wgsl`): one vertex buffer a part, one instanced draw a material, in three passes: near shadow, far shadow, main. The shadow passes take only bind group 0 and the shaders `vs_shadow` and `vs_shadow_far` of the scene. Models are not culled and have no levels of detail.
- **Bind groups**: 0 the scene, 1 the shadow maps, 2 the material. The device is made with wgpu's default limits: 4 groups, so exactly one is free. Vertex attributes 0 to 7 of 16 are used.
- **Steps** are 1/60 s. Drawing shows the state of the last step, without blending between two.
- **Every spawned model has a collider** (box, hull or mesh); there is no "none". The links of `hierarchy.rs` mean something in the editor only.
- **Level properties** hold a choice, whole numbers or a flag, no text.

## 3. Design

### 3.1 Reading

`Model` gets, beside what it has:

- a skin: its joints as node numbers, and an inverse bind matrix for each;
- for each vertex of a skinned primitive 4 joint numbers and 4 weights, brought to a sum of 1;
- clips: name, length, and keys of place, turn and size for each joint.

Rules, in the way of the loader today:

| Case | What happens |
|---|---|
| Joint number out of range, weights that are not finite, key times that do not grow, sizes that do not fit | error: the striped box, as for any broken file |
| More than 4 weights a vertex, `CUBICSPLINE` keys, morph targets, clips of nodes outside the skin | warning; that part is left out |
| More than one skin in a file | error in the first version; no model of ours needs it |
| The node of a skinned mesh has a transform | ignored, as glTF demands |

Proposed limits: 128 joints, 64 clips, 10 minutes a clip, 2 million keys a file.

The box of a rigged file is that of the pose it was modelled in. It serves picking and the box collider. A walking character has the capsule of G6 instead: `spawn_character` with this file as its model makes an object that is drawn, turned and moved with its origin at the feet, so the calls of 3.6 take its id as that of a spawned model. `velocity` gives the speed for `walk` and `run`, and `on_ground` tells a jump or a fall.

`bake` keeps joining by material for still models, with the same result as today. A skinned mesh stays in its own frame with its weights. Named nodes can be asked for alone (3.5).

### 3.2 Drawing

- A second pipeline for skinned parts, with one more vertex buffer (joints as `Uint8x4`, weights as `Unorm8x4`: 8 bytes a vertex) and its own three entry points: main, near shadow, far shadow. Still models keep their pipeline and their speed.
- Joint matrices of all characters of one file lie in one storage buffer in the order of the instances, three `vec4` a joint. The shader finds its own by `instance_index * joints + joint`. The instance layout stays as it is, and characters of one file are still one draw a material.
- The buffer is bind group 3 in the main pass. The shadow layout has group 0 only and gets a place for it.
- 36 joints are 1.7 KB a character; 32 characters are 55 KB a frame.
- Shader and buffers are made the first time a level has a skinned model. A level without one costs nothing more.

**As built (A2, 2026-12-26):** `rig.rs` makes a pose of a clip and a time, `render/skinning.rs` has the pipelines and the poses, `skinned.wgsl` the shader; `skinned_storage.wgsl` and `skinned_uniform.wgsl` differ only in how the poses are declared. The poses begin with a header of 16 bytes that holds the number of joints. The uniform way draws as many characters at once as fit into 64 KB, 37 of ours, not 32. The environment variable `ARNGINE_NO_VERTEX_STORAGE` forces it on any computer. `module::game::show_pose`, which set a pose until A3, is gone. A mesh without a skin in a file with one stays where it was modelled.

**Why storage and not uniform:** a uniform block holds 64 KB, about 37 such characters, and wants a fixed size in the shader. The default limits, which the engine already asks for and the GT 640 already grants, include storage buffers. Whether its driver allows them **in the vertex shader** is a separate flag (`VERTEX_STORAGE`); the first task of A2 is to log it. If it is missing, the uniform way is used: same code, 32 characters a draw.

Not chosen:

| Way | Why not |
|---|---|
| Bones on the CPU, new vertices each frame | 12,000 vertices a character computed and about 300 KB uploaded each frame; the old PC has a Pentium G860 |
| A compute shader that bends each mesh once for all three passes | Saves two thirds of the bending, but needs a vertex buffer for each character and gives up instancing. Kept as the reserve if A2 measures that bending is the limit |

### 3.3 What belongs to the simulation

| Simulated, in the hash | Only looks |
|---|---|
| Which clip each layer plays, its time and speed, the fade | The pose drawn, shadows |
| "The clip is over" | Attachments |

- Two computers in lockstep see the same `AnimationDone` in the same step, so a game may hang its rules on it: the magazine is full when `reload` is over.
- A character without an animation adds nothing to the hash, so all recorded hashes stay.
- `bone_pose` computes the pose when asked, from simulated values with `glam`'s `libm` functions, as the rest of the engine. It should agree on Windows and Linux; a recorded value in CI shows it.
- **Shots should not start at the bone.** The advice for games: aim the ray from the camera or a fixed point of the body, and use the bone for the flash only. Then a changed animation never changes who hits whom.
- Two players need the same clips. The check at the start of a network game already covers the model files of a level (`content_with_models` in `crates/cars/src/input_log.rs`), but not files that a game spawns later. A game over the network with such characters has to add them; today only car scenes run over the network.

### 3.4 Playing and changing

State of a character: two layers, each with one clip, its time, its speed and a fade. The owner added two things while A3 was built: a layer may play two loops mixed by a weight, and a third layer adds to the others. They are described at the end of this section.

- `play` begins a clip and fades from the present pose within a given time, 0.15 s if nothing is said. A `play` during a fade starts from the mixed pose of that moment, so nothing jumps and no more than two poses are mixed.
- Playing the looping clip that already plays only changes its speed. A game can call `play` in every step without starting anew.
- A clip that does not loop stays on its last pose, and `AnimationDone` comes once. In the upper layer it fades out by itself.
- The upper layer replaces the lower from a bone on, with all bones under it. For our skeleton that is `spine`.
- Turns are mixed along the shorter way and normalised; no spherical formula, because keys are 1/30 s apart.
- Speed goes from -4 to 4. Below 0 is backwards, which gives walking backwards without a new clip.
- In the pause nothing moves. A restart of the level begins anew. A saved script keeps what plays.

What a game does with it: `idle`, `walk` or `run` below by speed (`walk` at `v / 1.2`, `run` at `v / 3.2`, so the feet do not slide), `aim`, `shoot` or `reload` above, and `death` on the whole body with the upper layer ended.

**As built (A3, 2026-12-26):** `animation.rs` keeps what plays and mixes the poses, for `bone_pose` and the renderer by the same code; `scene/animation.rs` has the calls. What the text above leaves open:

- **The first bone of the upper layer keeps the turn that it has in the clip, seen from the character** (the way out of section 5). Without it the rifle of `aim` over `walk` pointed 15 to 29 degrees to the side and swung with the steps; now it stays within half a degree.
- A fade starts from the pose of its moment, which stands still while it is left. Only the upper layer, when it begins or ends, is mixed with the moving lower one.
- A clip of the upper layer that is over fades out in the time that was given for its fade in. A clip that plays once begins at its end if the speed is below 0.
- A stopped lower layer fades to the modelled pose. After that the character is out of the hash again.
- A speed outside -4 to 4 and a fade below 0 are errors, not brought into the range. `stop_animation` refuses such a fade with `false`.
- The time counts in 64 bits, so that 180 steps are the 3 seconds of `reload` and long clips do not drift.
- During a fade the hash holds the pose it began with, too, as `bone_pose` depends on it.
- `bone_pose` answers for any model with bones, also one that plays nothing. A game therefore reads the model files of its level when that begins, with a window or without; before, a box collider left the file unread without a window, and the answers would have differed.
- A change of the level in the editor puts a level back in which clips play, as it does for spawned objects.

**Two loops mixed by a weight (added by the owner during A3).** `AnimationPlay` has `blend: Some(AnimationBlend { clip, weight })`, for example `run` into `walk`.

- The weight goes from 0, the first loop alone, to 1, the second alone, and may change in every step: `play_animation` with the same two loops only takes over the weight and the speed.
- Both are always at the same share of their rounds. So the layer keeps one time, and the second loop follows from it. The rounds a second go evenly from the one to the other: `walk` makes 1, `run` 1.5, a weight of 0.5 makes 1.25.
- For feet that do not slide, the metres of a round are mixed, too: at a speed of 1 the character goes at `mix(1.2, 2.13) * mix(1, 1.5)` m/s. That is 1.2 at 0, 2.08 at 0.5 and 3.2 at 1. The engine does not know how fast a clip goes, so this is with the game; the text of `AnimationBlend` shows it. Measured at weights of 0, 0.25, 0.5, 0.75 and 1: the sole that carries the body slides by less than 0.1 m/s.
- `walk` and `run` both begin with the left foot in front, and half a round later the right one is (`make_rig.py`, and measured in the file). So there is no offset between them. **Two loops that begin with different feet are not lined up by the engine**; such a clip has to be exported anew. An offset in `AnimationBlend` can come when there is a file that needs it.
- Both layers can mix. A fade counts a mix as one pose. Going from a mix to one of its loops alone begins that loop anew with a fade, so a game that changes between gaits better stays with the mix; at 0 and at 1 it costs no more than one clip.

**A layer that adds (added by the owner during A3).** `add_animation(object, clip, AnimationAdd { weight, fade, looped, speed, from_bone })` adds to each bone what the clip has moved it since its first frame: the move, the turn about the bone's own axes, and the size as a factor.

- By default it is once, to the whole body, with a fade of 0.05 s, and it ends by itself with `AnimationDone` of the layer `Added`. `shoot` begins and ends on the first pose of `aim`, so it is a clean recoil over `idle`, `walk`, `run`, a mix and `reload`.
- There is one such layer. A new shot takes the place of the one before, with the fade.
- It comes last, so it also moves the bones of the upper layer. Over `aim` the barrel climbs with the shot, as it should. A turn of the hips is added there, too; `from_bone: Some("spine")` leaves the legs alone.
- It is a call of its own and not a field of `AnimationPlay`, as its defaults are others and it has a weight where the other has a mix.

A pose now mixes at most two clips and a kept pose in each of the three layers, and the first frame of the added clip.

**No state machine in the engine.** A few lines of a game do it, and a graph editor would be a large step of its own.

### 3.5 In the hand

`attach(character, bone, model, part?)` draws a model at a bone; `detach(character, bone)` takes it away. One thing a bone, at most 8 a character. `part` names a node of the file; its children come with it.

The soldier takes two calls: `rifle` of `rifle_parts.glb` at the bone `weapon`, `magazine` of the same file at the bone `magazine`. `reload` then moves the magazine with no code in the game.

- Parts of one file share its texture. That matters: a 2048 x 2048 texture with its smaller copies takes about 22 MB on the card, and the two characters with their rifles come to about 90 MB.
- Attached things are not hit by rays and push nothing.
- To drop a rifle, a game detaches it and spawns a movable model where `bone_pose` says. The whole rifle has files of its own for that.
- The muzzle flash is an effect at `bone_pose(..., "weapon")`, moved along +x by the length of the barrel.

**As built (A4, 2026-12-26):** `scene/attach.rs` keeps the list and has the calls, `render/models.rs` draws it.

- A thing at a bone that has one takes its place; the same call again changes nothing, so it can be made in every step. A ninth bone is an error.
- A node is drawn where the file has it, seen from the file's origin, not from the node's own. So the two nodes of the rifle files need no offset at `weapon` and `magazine`.
- A file is uploaded once, whatever of it is shown: a node is a run of the indices of the same buffers, with the same texture.
- A thing has the size of its character's scale. A skinned file that is attached is drawn as it was modelled.

**Not chosen: real objects fixed to a bone.** They would need objects without colliders, links that work in play, an order of removal and a place in the hash: that is G21, large and of high risk. Attachments do not stand in its way.

### 3.6 The calls

A3 took the names of the Rust side as they are here (`AnimationLayer::Lower`, `Upper` and `Added`); A5 settled those of Luau.

| Rust (`Tick`) | Luau (`game.`) | |
|---|---|---|
| `play_animation(object, clip, AnimationPlay { fade, looped, speed, from_bone, blend }) -> Result<(), Error>`, by default 0.15 s, looped, speed 1, whole body, no mix | `play_animation(object, clip, looped?, speed?, fade?, from_bone?, blend?, weight?)` | command |
| `add_animation(object, clip, AnimationAdd { weight, fade, looped, speed, from_bone }) -> Result<(), Error>`, by default all of it, 0.05 s, once, speed 1, whole body | `add_animation(object, clip, looped?, speed?, fade?, from_bone?, weight?)` | command |
| `stop_animation(object, AnimationLayer, fade) -> bool` | `stop_animation(object, layer?, fade?)` | command |
| `animation(object, AnimationLayer) -> Option<AnimationState>` (clip, time, length) | `animation(object, layer?)` gives clip, time, length | question |
| `bone_pose(object, bone) -> Option<Pose>` | `bone_pose(object, bone)` gives position, rotation | question |
| `attach(object, bone, model, part) -> Result<(), Error>` | `attach(object, bone, model, part?)` | command, may read the disk |
| `detach(object, bone) -> bool` | `detach(object, bone)` | command |
| `Event::AnimationDone { object, layer }` | `Main:animation_done(object, layer)` | event |

A wrong clip or bone is an error that lists the names the file has.

```lua
function Main:tick()
    local me = self.state.soldier
    if game.pressed("reload") and not self.state.busy then
        self.state.busy = true
        game.play_animation(me, "reload", false, 1, 0.15, "spine")
    end
end

function Main:animation_done(object, layer)
    if object == self.state.soldier and layer == "upper" then
        self.state.busy = false
        self.state.rounds = 30
    end
end
```

**As built (A5, 2026-12-26):** seven rows in `game/calls.rs` and the handler `animation_done` in `crates/script/src/handlers.rs`. `crates/script/examples/scripts/soldier.luau` is a soldier who goes in a circle, shoots and reloads while he goes.

- **Arguments beside each other, as in all other calls**, and no table of options: no call takes a table, and what passes between a script and the engine has no named fields. The price is a `nil` for each one that is left out in the middle: `game.play_animation(me, "walk", true, speed, nil, nil, "run", 0.4)`.
- The first six arguments of `play_animation` and `add_animation` are the same in the same order. What is left out is as in Rust, so `add_animation(me, "shoot")` is once and `play_animation(me, "walk")` a loop.
- `blend` and `weight` belong together: one without the other is an error, as a forgotten weight would else be a silent 0.
- A layer is `"lower"`, `"upper"` or `"added"`, in the calls and in the handler. Left out it is `"lower"`. Another word is an error that names the three. `stop_animation` fades for 0.15 s if nothing is said.
- What gives nothing or false in Rust does so here: `bone_pose` for a bone that there is not, `stop_animation` for a fade below 0. Turns are in degrees, as `pose` has them.
- `animation_done` comes after `timer` and before `tick`, in the step in which a game in Rust hears of it.
- **The end of a clip is not lost while the script is stopped by an error**; it hears of it once it is repaired, as of a timer. Else the `busy` of the example above would stay true for ever.
- `attach` can read the disk, so its time is not the script's. `play_animation` reads nothing: a file with bones is read when its object comes into the level.

### 3.7 Cost, and the GT 640

What is known: release 0.1.1 ran a car scene at 60 fps on the old PC (GT 640, Pentium G860, 4 GB). A sedan has about 124,000 triangles, a character with rifle about 19,500, all drawn in the same three passes.

| Visible characters | Triangles | In sedans |
|---|---|---|
| 2 | 39,000 | 0.3 |
| 10 | 195,000 | 1.6 |
| 20 | 390,000 | 3.1 |

The arena adds 36,000. So two players are safe, ten are likely to be possible, and twenty are not likely without levels of detail. **These are comparisons by triangle count, not measurements**; bending makes each vertex dearer, by how much is what A2 measures. The CPU part (36 joints, up to four poses mixed) should stay in microseconds a character; A3 measures it.

Aim (owner, 2026-12-26): **10 visible characters with rifles in the arena at 60 fps on the GT 640**, at the resolution the owner plays in there. If it is missed, in this order: no far shadow for characters, simpler models far away (G20), bending once in a compute shader.

Only the owner can measure on that PC. A2 and A4 therefore come with one command to run there.

## 4. Steps

Sizes as in `PLAN_ENGINE_GAPS.md`: S under half a session, M one, L two or more. Every step also passes fmt, clippy, all tests, unchanged recorded hashes, `--frames 120`, resize and close, and ends with a journal entry and one commit. One cargo build at a time (8 GB).

| # | Step | Size | Risk | Who | Acceptance |
|---|---|---|---|---|---|
| A1 | **Read** skins, weights and clips (3.1). First open all four files in `arngine` as they are and note what is seen | M | medium: files from outside must never panic | Sonnet | Both rigged files: 36 joints, 7 clips, the lengths of section 2.1. A test for each row of the rules. Still models give the same geometry as before |
| A2 | **Draw** a skinned model in a given pose with both shadows (3.2); a test program with N characters | L | **high**: new pipeline, old card | Opus | In the modelled pose, equal to `soldier.glb` by eye. A pose of `run` and the last of `death` beside pictures from Blender. The shadow bends too. Car and arena pictures unchanged. Frame time for 1, 10 and 20 characters on the laptop, then on the GT 640 |
| A3 | **Play**: layers, fades, speed, end, hash; `play_animation`, `stop_animation`, `animation`, `bone_pose`, the event in Rust (3.3, 3.4) | L | medium | Opus | Headless: the same hash twice and on both systems; `AnimationDone` of `reload` in step 180; a bone's place against values from Blender within 1 mm. In a window: `idle`, `walk`, `run` without jumps, `reload` while walking |
| A4 | **Attach** a model or a node of it to a bone (3.5) | M | medium | Sonnet | The rifle lies in both hands in every clip as in the page of 2026-12-26; the magazine leaves and returns in `reload`; one texture for both parts; a dropped rifle falls from the hand. GT 640 measured again |
| A5 | **Luau**: rows, handler, `docs/SCRIPT_API.md`, an example (3.6) | S to M | low | Sonnet | A Lua game with a walking, reloading soldier; wrong names give an error with file and line; a saved script does not stop the clip |
| A6 | **Editor**: a model object has "Animation", the clip it loops from the start; it plays in the preview; changed files are read again | M | medium: the level format gets its first text property | Sonnet | Saved and loaded; old levels stay byte for byte the same; a clip that is gone from the file is reported and the model stands still |

**As built (A6, 2026-12-26):** a model object has an "Animation" field in the inspector, a list of the clips of its file and "None". `scene/animation.rs` has the level's clips and the preview.

- A level file has it as the property `"animation": "walk"` of a model, the only property that is text; without a clip nothing is written, so old levels are written byte for byte as before. It is kept in `ModelRef`, so another file of the object has none (importing the same map again keeps it). An older build does not read a level that has one.
- The clip loops on the whole body at speed 1 from the moment the level begins, without a fade. It is played and hashed as any other clip, in builds with and without the editor. A game may play over it or stop it; it begins again with the level. Spawned models have none.
- A clip that the file does not have, or a file without bones, is one warning when the level gets the object, and the model stands still. The inspector shows the name as "not in the file". The list is there only for a file with clips, or for an object that has a name to take away.
- While the editor is open no step runs, so the clips it shows are a preview with a time of its own, which changes nothing of the run. A new choice begins at its start; moving an object does not begin it anew. Enter from the editor begins the level's clips again; E goes on from where the run was.
- With the editor open, the model files that were read are looked at once a second (and when the asset browser sees a change). A model with a changed file begins its level's clip anew and loses what a game had played on it. A broken file is the striped box and one line in the log. Its body stays as it was built.
- Several selected models have no "Animation" field.

Later, each only if wanted: marks in a clip (footstep, magazine out) that become events; hit boxes on bones for shots to the head or leg; feet that stand on slopes and stairs; clips shared between files of one skeleton; a falling body by physics instead of `death`; levels of detail; several skins in a file.

## 5. Risks

| Risk | What is done |
|---|---|
| The old card or its driver refuses storage buffers in the vertex shader | A2 begins with that question; the uniform way is ready |
| Too slow on the GT 640 | Measured in A2, before anything is built on it; three ways out in 3.7 |
| `aim` over `walk` looks wrong: the hips of `walk` turn and carry the upper body | Looked at in A3. Way out: the upper layer keeps the turn of its first bone in the character's frame |
| The sights leave the eye while walking, as no clip was made for it | The same; else a clip `aim_walk` from `make_rig.py` |
| A broken file brings the engine down | Own checks before use, as in the loader today, with tests |
| Another session changes `render/models.rs`, `scene.rs` or `calls.rs` at the same time | A2 to A5 run while no other step touches them |

## 6. What the models still lack

None of this holds up A1 to A6; `make_rig.py` can add it.

- Clips: steps to the side, jump, crouch, being hit, changing the weapon. Until then a step to the side looks like walking forwards.
- Old and new magazine are one object, and it passes through the closed lid of the pouch. The bolt does not move.
- In first person one would see the character's own body from inside. Arms made for that are a task of their own.

## 7. Order

| Step | Truly needs | Better after |
|---|---|---|
| A1, A2 | nothing | |
| A3 | A2 | walking (G6): only then is it seen whether the feet slide |
| A4 | A3 | |
| A5 | A3, A4 | Lua L5, which changes the same crate |
| A6 | A3 | Lua L5, which brings Play and Stop to the editor |

With the agreed order the row is: L5, camera, walking, A1 to A6.

## 8. Decisions of the owner

All taken as recommended on 2026-12-26.

| # | Question | Recommendation |
|---|---|---|
| 1 | How many characters must be seen at once on the GT 640 at 60 fps? | 10. With 2 nothing more is needed; 20 will likely need simpler models for the distance first |
| 2 | First or third person? | Third person first: it needs only what this plan has. First person needs arms of its own |
| 3 | May the thing in the hand be a picture only: no collider, bullets pass through it? | Yes |
| 4 | Where do shots begin: at the camera or at the muzzle? | At the camera, with the flash at the muzzle. Fair, and independent of the animation |
| 5 | Hits by body part (head, leg) now or later? | Later, as a step of its own; one capsule at first |
| 6 | Start A1 now beside the other work, or all of it after walking? | After walking |

## 9. Not verified

- Nothing was compiled, run or measured. All sizes, risks and times are estimates, and so is the table in 3.7.
- That the rigged files and the files of parts open in the engine: concluded from its code only.
- `VERTEX_STORAGE` on the GT 640.
- That bone poses agree between Windows and Linux.
