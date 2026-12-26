//! What a game is given to ask and to command with.

use glam::{Vec2, Vec3};

use super::Error;
use super::actions::PlayerId;
use super::animation::{AnimationAdd, AnimationLayer, AnimationPlay};
use super::camera::{self, Camera};
use super::event::TimerId;
use super::module::{Context, ContextMut};
use super::objects::{CharacterSpawn, ModelSpawn};
use super::save::SaveValue;
use super::state::{Request, State, level_error};
use crate::audio::{LoopId, PlayParams, SoundId};
use crate::base::Pose;
use crate::effects::{BuiltinEffect, Effect, Emission, Emitter, EmitterId};
use crate::model_object::check_relative;
use crate::scene::{SceneApp, SeenIn};
use crate::screen_look::ScreenEffect;
use crate::world::ObjectId;

/// What a game can do before anything runs. A module may add to it.
pub struct Setup<'a> {
    pub(super) app: &'a mut SceneApp,
    pub(super) state: &'a mut State,
}

/// What a game can ask and command in a step. A module may add to it.
pub struct Tick<'a> {
    pub(super) app: &'a mut SceneApp,
    pub(super) state: &'a mut State,
}

impl Context for Setup<'_> {
    fn app(&self) -> &SceneApp {
        self.app
    }
}

impl ContextMut for Setup<'_> {
    fn app_mut(&mut self) -> &mut SceneApp {
        self.app
    }
}

impl Context for Tick<'_> {
    fn app(&self) -> &SceneApp {
        self.app
    }
}

impl ContextMut for Tick<'_> {
    fn app_mut(&mut self) -> &mut SceneApp {
        self.app
    }
}

/// The switches of the engine's effects, which are on at first, and the game's own effects.
/// A switch and a name hold until they are set again, also over a restart and another level.
/// Effects only look: they never change a run.
macro_rules! effect_commands {
    ($context:ident) => {
        impl $context<'_> {
            /// Switches all effects, those the engine emits by itself included.
            pub fn set_effects(&mut self, on: bool) {
                self.app.set_effects(on);
            }

            /// Switches one of the engine's effects on impacts, for example the sparks.
            /// What the game emits itself is not touched.
            pub fn set_effect(&mut self, effect: BuiltinEffect, on: bool) {
                self.app.set_effect(effect, on);
            }

            /// Names an effect built in code, for `emit`; up to 64 of `a-z`, `0-9`, `-`
            /// and `_`. It replaces one of the code with that name and goes before a file's.
            /// An error for a bad name, the name of a built-in effect or a value that is no
            /// number.
            pub fn add_effect(&mut self, name: &str, effect: Effect) -> Result<(), Error> {
                Ok(self.app.effects_mut().add(name, effect)?)
            }

            /// The effect called `name`, of the code, of a file or built in.
            pub fn find_effect(&self, name: &str) -> Option<Effect> {
                self.app.effects().find(name)
            }
        }
    };
}

effect_commands!(Setup);
effect_commands!(Tick);

impl Setup<'_> {
    /// Loads the level called `name`: a file of the folder of levels, without `.json`. A
    /// game that loads none has the scene that the module begins with.
    pub fn level(&mut self, name: &str) -> Result<(), Error> {
        let path = self.state.level_path(name)?;
        self.app.load(&path).map_err(|why| level_error(name, &why))
    }

    /// Reads a sound of the folder `sounds` in the assets, for example `horn.wav`. One that
    /// is missing or broken is reported and stays silent.
    pub fn sound(&mut self, file: &str) -> SoundId {
        let sound = read_sound(self.state, file);
        let files = &mut self.state.sound_files;
        files.entry(file.to_string()).or_insert(sound);
        sound
    }

    /// Reads a sound that plays over and over for as long as the program runs. It is not
    /// heard until `Tick::set_loop` gives it a volume. There can be 8 of them.
    pub fn sound_loop(&mut self, file: &str) -> LoopId {
        let sound = self.sound(file);
        let silent = PlayParams::new(0.0, 1.0);
        self.state.audio.start_loop(sound, silent)
    }
}

fn read_sound(state: &mut State, file: &str) -> SoundId {
    let folder = state.sounds.as_deref();
    let path = folder.unwrap_or(std::path::Path::new("")).join(file);
    state.audio.load(&path)
}

/// The questions that a game can ask in a step and while it draws.
macro_rules! queries {
    ($context:ident) => {
        impl $context<'_> {
            /// The object with this name in the editor's list, for example "wall 2".
            pub fn object(&self, name: &str) -> Option<ObjectId> {
                self.app.object(name)
            }

            /// All objects of the running level: those of the level in the order of its
            /// layout (modules' first, then obstacles, then models), then the spawned ones in
            /// the order of their spawning. Removed ones are not in it, nor are zones.
            /// Collect the ids before changing the level.
            pub fn objects(&self) -> impl Iterator<Item = ObjectId> + '_ {
                self.app.scene().object_ids()
            }

            /// The name of an object in the editor's list, the reverse of `object`.
            pub fn name(&self, id: ObjectId) -> Option<String> {
                self.app.scene().name(id)
            }

            /// The kind of an object, as level files call it, for example `wall` or `model`.
            pub fn kind(&self, id: ObjectId) -> Option<&'static str> {
                self.app.scene().kind(id)
            }

            /// The model file of an object, relative to `assets`; `None` for one that is no
            /// model.
            pub fn model_of(&self, id: ObjectId) -> Option<&str> {
                self.app.scene().model_of(id)
            }

            /// Whether forces move it: a movable model, or what a module moves, such as a car.
            pub fn is_movable(&self, id: ObjectId) -> bool {
                self.app.scene().is_movable(id)
            }

            /// How fast an object moves and turns; `None` for what has no velocity.
            pub fn velocity(&self, id: ObjectId) -> Option<super::objects::Velocity> {
                self.app.scene().velocity(id)
            }

            /// The clip that a layer of a character plays, or whose last pose it holds. `None`
            /// for a layer that plays nothing, also while it fades out, and for what is no
            /// character.
            pub fn animation(
                &self,
                object: ObjectId,
                layer: super::animation::AnimationLayer,
            ) -> Option<super::animation::AnimationState<'_>> {
                self.app.scene().animation(object, layer)
            }

            /// Where a bone of a character is in the world, as its clips have it now, and how
            /// it is turned: for a flash at the muzzle or a thing that falls from the hand.
            /// It is part of the simulation and the same in every run. `None` for what is no
            /// character and a bone that its file has not.
            pub fn bone_pose(&self, object: ObjectId, bone: &str) -> Option<Pose> {
                self.app.scene().bone_pose(object, bone)
            }

            /// Whether a character stood on something after the last step; false for anything
            /// else.
            pub fn on_ground(&self, id: ObjectId) -> bool {
                self.app.scene().on_ground(id)
            }

            /// The first thing that a ray from `from` along `direction`, of any length but 0,
            /// hits within `max_distance` metres, leaving out the object `ignore`. It sees
            /// where things are now, also what was spawned, removed or placed in this step.
            /// A ray that starts inside a thing hits it at distance 0. `None` also for values
            /// that are no numbers.
            pub fn ray(
                &self,
                from: glam::Vec3,
                direction: glam::Vec3,
                max_distance: f32,
                ignore: Option<ObjectId>,
            ) -> Option<super::objects::RayHit> {
                self.app.scene().ray(from, direction, max_distance, ignore)
            }

            /// The zone with this name. A start point of a map from Blender is one too,
            /// called `spawn_1`, `spawn_2` and so on; `pose` gives the point and the way one
            /// faces there, which is +x.
            pub fn zone(&self, name: &str) -> Option<ObjectId> {
                self.app.world().passive.zones.id_of(name)
            }

            /// Where an object or a zone is and how it is turned.
            pub fn pose(&self, id: ObjectId) -> Option<Pose> {
                let zones = &self.app.world().passive.zones;
                self.app
                    .pose(id)
                    .or_else(|| zones.get(id).map(|zone| zone.pose))
            }

            /// Whether an object is in a zone, by the events there have been.
            pub fn is_inside(&self, zone: ObjectId, object: ObjectId) -> bool {
                self.state.presence.is_inside(zone, object)
            }

            /// Seconds of the simulation since the level began.
            pub fn time(&self) -> f32 {
                self.state.time()
            }

            /// How long a timer still runs, in seconds; 0 when it is done or stopped.
            pub fn time_left(&self, timer: TimerId) -> f32 {
                self.state.timers.left(self.state.steps, timer)
            }
        }
    };
}
pub(super) use queries;

queries!(Tick);

/// What can be asked about the saved progress, at any time.
macro_rules! saved_queries {
    ($context:ident) => {
        impl $context<'_> {
            /// A value of the saved progress.
            pub fn saved(&self, key: &str) -> Option<SaveValue> {
                self.state.save.get(key)
            }
        }
    };
}
pub(super) use saved_queries;

/// What changes the saved progress.
macro_rules! saved_commands {
    ($context:ident) => {
        impl $context<'_> {
            /// Sets a value of the saved progress: a number, `bool` or text. It is written
            /// to the disk by `write_save`, and by itself when the game is paused, restarts,
            /// changes the level or ends. A name has 1 to 64 bytes, a text at most 512, and
            /// there are at most 256 values.
            pub fn save(&mut self, key: &str, value: impl Into<SaveValue>) -> Result<(), Error> {
                Ok(self.state.save.set(key, value.into())?)
            }

            /// Takes a value out of the saved progress.
            pub fn forget_saved(&mut self, key: &str) {
                self.state.save.remove(key);
            }

            /// Writes the saved progress now, if it has changed. It is for moments, not for
            /// every step: it waits for the disk.
            pub fn write_save(&mut self) -> Result<(), Error> {
                Ok(self.state.save.write()?)
            }
        }
    };
}

saved_queries!(Setup);
saved_queries!(Tick);
saved_commands!(Setup);
saved_commands!(Tick);

impl Tick<'_> {
    /// Puts a model into the running level: the `.glb` or `.gltf` file at `model`, relative
    /// to `assets`. It is drawn, hit, moved and hashed as a model of the level. It is gone
    /// after a restart, another level or the editor; the level is not changed. The first
    /// spawn of a file reads it from the disk.
    ///
    /// An error for a file that is missing or broken, a path, pose or scale that is not
    /// allowed, or when there are 500 models.
    pub fn spawn(&mut self, model: &str, spawn: ModelSpawn) -> Result<ObjectId, Error> {
        Ok(self.app.scene_mut().spawn_model(model, &spawn)?)
    }

    /// Takes an object of the engine's out of the running level: one of the level or a
    /// spawned one. A restart brings the level's back. Returns whether it did: not for an
    /// object of a module (a car), a zone or the ground, nor for one that is gone.
    pub fn remove(&mut self, object: ObjectId) -> bool {
        self.app.scene_mut().despawn(object)
    }

    /// Lets a spawned still model be hit and in the way, as it is at first, or be only seen:
    /// rays and characters go through it. It is for what is shown and is no thing of the
    /// level, such as a rifle in the hands. Returns whether it did: not for a movable model,
    /// a character or an object of the level.
    pub fn set_solid(&mut self, object: ObjectId, solid: bool) -> bool {
        self.app.scene_mut().set_solid(object, solid)
    }

    /// Shows a model, with what is at its bones, in the picture and with a shadow, as it is at
    /// first, only in the picture or only as a shadow. A game that is seen through the eyes of
    /// the player shows the hands so without a shadow, and lets a whole body cast one that is
    /// not in the way of the eyes. It is only about how it looks: all else about the object
    /// stays, and the state hash. It lasts until the object is gone, a restart, another level
    /// or the editor. Returns whether it did: not for an object that shows no model.
    pub fn set_seen_in(&mut self, object: ObjectId, seen: SeenIn) -> bool {
        self.app.scene_mut().set_seen_in(object, seen)
    }

    /// Plays a clip of its file on a character, a model with bones: over and over or once,
    /// with the whole body or from a bone on. The character goes over to it from the pose
    /// that it has now, also in the middle of such a change. The clip moves it in place:
    /// where it stands is the game's.
    ///
    /// The loop that the layer plays already goes on where it is and only gets the new speed,
    /// so a game can call this in every step. The same holds for two loops that are mixed
    /// (`AnimationBlend`), whose weight can change with it. Any other clip begins at its beginning, and so
    /// does one that plays once each time it is played.
    ///
    /// An error for an object that is no model with bones, a clip or a bone that its file has
    /// not, which names those that it has, a speed that is not from -4 to 4, a weight that is
    /// not from 0 to 1, a fade that is negative or no number, or a mix that does not loop.
    pub fn play_animation(
        &mut self,
        object: ObjectId,
        clip: &str,
        play: AnimationPlay,
    ) -> Result<(), Error> {
        Ok(self.app.scene_mut().play_animation(object, clip, &play)?)
    }

    /// Adds the movement of a clip to whatever the character plays, for example the recoil of
    /// a shot to `walk`: each bone moves on by as much as the clip has moved it since its
    /// first frame. It is once and ends by itself with `Event::AnimationDone`, if `add` does
    /// not say otherwise. There is one such clip at a time; a new one takes its place, but
    /// the loop that is added already only gets the new speed and weight.
    ///
    /// Errors are those of `play_animation`.
    pub fn add_animation(
        &mut self,
        object: ObjectId,
        clip: &str,
        add: AnimationAdd,
    ) -> Result<(), Error> {
        Ok(self.app.scene_mut().add_animation(object, clip, &add)?)
    }

    /// Ends the clip of a layer within `fade` seconds: the upper layer gives the body back to
    /// the lower one, and without that the character stands as it was modelled; what was
    /// added goes. There is no
    /// event of it. Returns whether the layer played something; nothing happens for a fade
    /// that is negative or no number.
    pub fn stop_animation(&mut self, object: ObjectId, layer: AnimationLayer, fade: f32) -> bool {
        self.app.scene_mut().stop_animation(object, layer, fade)
    }

    /// Draws a model at a bone of a character, for example a rifle in its hand: the file at
    /// `model`, relative to `assets`, or only its node `part` with all that hang on it. The
    /// frame of the bone is that of the file, so the thing is where the file has it, seen
    /// from the bone, and it has the size of the character's scale. What was at that bone
    /// before is gone, and the same call again changes nothing, so it can be made in every
    /// step.
    ///
    /// The thing is no object: it has no collider and no id, rays pass through it, and it
    /// does not change the state hash. It is gone with its character, after a restart,
    /// another level or the editor. The first use of a file reads it from the disk. To drop
    /// it, detach it and `spawn` a movable model at `bone_pose`.
    ///
    /// An error for an object that is no model with bones, a bone, file or node that there
    /// is not, which names what there is, or a ninth thing on one character.
    pub fn attach(
        &mut self,
        object: ObjectId,
        bone: &str,
        model: &str,
        part: Option<&str>,
    ) -> Result<(), Error> {
        let scene = self.app.scene_mut();
        Ok(scene.attach(object, bone, model, part)?)
    }

    /// Takes away what `attach` has put at a bone. Returns whether there was something.
    pub fn detach(&mut self, object: ObjectId, bone: &str) -> bool {
        self.app.scene_mut().detach(object, bone)
    }

    /// Puts a character into the running level: an upright body that goes where `walk` says,
    /// stands on floors, falls, climbs small steps and slopes and does not go through things.
    /// It is an object: rays hit it, zones notice its middle, things bounce off it, `pose` and
    /// `place` are about its feet, and it is gone when a spawned model would be. Nothing pushes
    /// it. `model`, a file as for `spawn`, is drawn with its origin at the feet and its +x
    /// where the character faces; without one nothing is seen.
    ///
    /// An error for a value outside its limits, a model that is missing or broken, or when
    /// there are 64 characters.
    pub fn spawn_character(
        &mut self,
        model: Option<&str>,
        spawn: CharacterSpawn,
    ) -> Result<ObjectId, Error> {
        Ok(self.app.scene_mut().spawn_character(model, &spawn)?)
    }

    /// Lets a character go with this velocity (m/s), of which only the horizontal part
    /// counts, until it is called again. On the ground it has that velocity at once, in the
    /// air little by little. `velocity` tells how it really moves. Returns whether it is a
    /// character and the velocity is one, of at most 50 m/s.
    pub fn walk(&mut self, character: ObjectId, velocity: Vec3) -> bool {
        self.app.scene_mut().walk(character, velocity)
    }

    /// Lets a character jump so high in this step, up to 20 m. Returns whether it does: only
    /// from the ground.
    pub fn jump(&mut self, character: ObjectId, height: f32) -> bool {
        self.app.scene_mut().jump(character, height)
    }

    /// Turns a character so that it faces `direction(yaw, 0)`, which its model shows. Where it
    /// goes is a matter of `walk`. Returns whether it is a character and `yaw` a number.
    pub fn turn(&mut self, character: ObjectId, yaw: f32) -> bool {
        self.app.scene_mut().turn(character, yaw)
    }

    /// Gives a movable model a push (N·s) at its centre of mass. Returns whether it did: not
    /// for anything else, such as a car or a still model, nor for values that are not finite
    /// or are over 10 million.
    pub fn apply_impulse(&mut self, object: ObjectId, impulse: Vec3) -> bool {
        self.app.scene_mut().apply_impulse(object, impulse, None)
    }

    /// `apply_impulse` at a point of the world, which also turns the model.
    pub fn apply_impulse_at(&mut self, object: ObjectId, impulse: Vec3, point: Vec3) -> bool {
        let scene = self.app.scene_mut();
        scene.apply_impulse(object, impulse, Some(point))
    }

    /// One burst of the effect called `name`. An error if there is none of that name. While
    /// all effects are switched off (`set_effects`) nothing is seen.
    pub fn emit(&mut self, name: &str, emission: Emission) -> Result<(), Error> {
        let effect = self.app.effects().named(name)?;
        self.emit_effect(&effect, emission)
    }

    /// One burst of an effect that needs no name.
    pub fn emit_effect(&mut self, effect: &Effect, emission: Emission) -> Result<(), Error> {
        Ok(self.app.effects_mut().emit(*effect, &emission)?)
    }

    /// Starts an emitter of the effect called `name`, which it keeps as that is now. A
    /// restart or another level ends all emitters, so `Game::start` is a place for those
    /// that belong to a level. There can be 64.
    pub fn start_emitter(&mut self, name: &str, emitter: Emitter) -> Result<EmitterId, Error> {
        let effect = self.app.effects().named(name)?;
        self.start_emitter_of(&effect, emitter)
    }

    /// Starts an emitter of an effect that needs no name.
    pub fn start_emitter_of(
        &mut self,
        effect: &Effect,
        emitter: Emitter,
    ) -> Result<EmitterId, Error> {
        Ok(self.app.effects_mut().start_emitter(*effect, emitter)?)
    }

    /// Ends an emitter; what it has emitted lives on. Nothing if it has ended.
    pub fn stop_emitter(&mut self, emitter: EmitterId) {
        self.app.effects_mut().stop_emitter(emitter);
    }

    /// Whether a player holds an action. One that the program does not have is never held.
    pub fn down(&self, player: PlayerId, action: &str) -> bool {
        self.state.held(player).down & self.state.actions.bit(action) != 0
    }

    /// Whether a player has begun an action since the last step.
    pub fn pressed(&self, player: PlayerId, action: &str) -> bool {
        self.state.held(player).pressed & self.state.actions.bit(action) != 0
    }

    /// -1 while a player holds `negative`, 1 for `positive`, 0 for both or neither.
    pub fn axis(&self, player: PlayerId, negative: &str, positive: &str) -> f32 {
        let down = |action| i8::from(self.down(player, action));
        f32::from(down(positive) - down(negative))
    }

    /// How far a player turned the view with the mouse since the last step, in degrees: `x` to
    /// the right, `y` up. It counts only while the game has the mouse (`capture_mouse`). For a
    /// mouse that turns faster or slower, multiply it.
    pub fn look(&self, player: PlayerId) -> Vec2 {
        self.state.held(player).turn()
    }

    /// Takes the mouse for the game, or gives it back: the cursor is hidden, stays in the
    /// window, and its movement is `look`. The player has it back at once in the pause (Esc), in
    /// the editor and in another window, which pauses the game; it is taken again when the game
    /// goes on. A start of the level gives it back, so `Game::start` is a place for this.
    pub fn capture_mouse(&mut self, captured: bool) {
        self.state.captures_mouse = captured;
    }

    /// Whether the game has taken the mouse with `capture_mouse`, also while it is paused.
    pub fn mouse_captured(&self) -> bool {
        self.state.captures_mouse
    }

    /// Starts a timer of so many seconds of the simulation; `Event::TimerDone` tells when
    /// they are over.
    pub fn start_timer(&mut self, seconds: f32) -> TimerId {
        self.state.timers.start(self.state.steps, seconds)
    }

    /// Stops a timer; there is no event of it.
    pub fn stop_timer(&mut self, timer: TimerId) {
        self.state.timers.stop(timer);
    }

    /// Whether the game is paused.
    pub fn paused(&self) -> bool {
        self.state.paused
    }

    /// Pauses the game or lets it go on, from the next step on (`Game::paused_tick`).
    pub fn pause(&mut self, paused: bool) {
        self.state.set_paused(paused);
    }

    /// Puts the level back to its beginning, as it was loaded, with what the game added to
    /// it in `load`. It is done after this step; then `Game::start` is called and the game
    /// is not paused.
    pub fn restart_level(&mut self) {
        self.state.request = Some(Request::Restart);
    }

    /// Changes to the level called `name` after this step, as `restart_level` does. A name
    /// that cannot be one and a file that is not there are errors at once; a file that
    /// cannot be loaded is reported when it is tried, and the old level stays.
    pub fn change_level(&mut self, name: &str) -> Result<(), Error> {
        let path = self.state.level_path(name)?;
        if !path.is_file() {
            return Err(level_error(name, "there is no such file"));
        }
        self.state.request = Some(Request::Level(path));
        Ok(())
    }

    /// Ends the program: the window closes after this frame.
    pub fn quit(&mut self) {
        self.state.quit = true;
    }

    /// Puts an object of the level somewhere else, for example a gate that opens. It jumps
    /// there and pushes nothing, and from then on zones notice it. The place is kept over
    /// the ground and above it, as in the editor; restarting the level puts the object back.
    ///
    /// Returns whether it was moved: not for a position that is no number, a rotation that
    /// is no unit quaternion or an object that cannot be moved. On a module, objects may
    /// not be movable at all.
    pub fn place(&mut self, object: ObjectId, pose: Pose) -> bool {
        self.app.put(object, pose)
    }

    /// Lets the camera follow an object from behind.
    pub fn follow(&mut self, object: ObjectId) {
        self.state.followed = Some(object);
        self.state.camera = None;
    }

    /// Puts the camera somewhere, where it stays until it is put elsewhere, `follow` is called
    /// or the level starts again. For a view through somebody's eyes this is called in every
    /// step. It only looks and changes no run. An object that was followed before remains the
    /// one with the sharpest shadow.
    ///
    /// An error for places that are no numbers or are the same, and for a field of view that is
    /// not from 5 to 120 degrees.
    pub fn set_camera(&mut self, camera: Camera) -> Result<(), Error> {
        camera.check()?;
        self.state.camera = Some(camera);
        Ok(())
    }

    /// The way one looks with these angles in degrees, of length 1, for `set_camera`, `ray` and
    /// a push. They are the first two of a rotation in the editor: with `yaw` 0 one looks along
    /// +x, and a larger one turns to the left; a larger `pitch` looks up, to 89 at most.
    pub fn direction(&self, yaw: f32, pitch: f32) -> Vec3 {
        camera::direction(yaw, pitch)
    }

    /// Shows a small cross in the middle of the picture, which is where the camera looks, or
    /// hides it. It is hidden while the game is paused and after a start of the level.
    pub fn show_crosshair(&mut self, on: bool) {
        self.state.crosshair = on;
    }

    /// Changes the finished picture, below the panels and the crosshair: each effect with a
    /// strength of its own, where 0 is off. All are off after a start of the level. They only
    /// look and change no run, and the middle of the picture stays where it is.
    ///
    /// An error for a strength that the effect does not have (`ScreenEffect`).
    pub fn set_screen_effect(&mut self, effect: ScreenEffect, strength: f32) -> Result<(), Error> {
        Ok(self.state.look.set(effect, strength)?)
    }

    /// The sound of a file of the folder `sounds` in the assets, for example `horn.wav`.
    /// The first call for a file reads it, unless `Setup::sound` has; one that is missing
    /// or broken is reported and stays silent.
    ///
    /// An error for a path that leaves that folder or is no `.wav` file.
    pub fn sound(&mut self, file: &str) -> Result<SoundId, Error> {
        if let Some(&sound) = self.state.sound_files.get(file) {
            return Ok(sound);
        }
        let failed = |why: &str| {
            let file = crate::level::quoted(file);
            Error::new(format!("sound \"{file}\": {why}"))
        };
        // Before anything is read: nothing outside the assets.
        check_relative(file).map_err(failed)?;
        if !file.to_ascii_lowercase().ends_with(".wav") {
            return Err(failed("the file must be a .wav"));
        }
        let sound = read_sound(self.state, file);
        self.state.sound_files.insert(file.to_string(), sound);
        Ok(sound)
    }

    /// A number in [0, 1) from the engine's seeded generator: after every start of a level
    /// the same numbers in the same order. It is for the game's own chances and changes no
    /// state hash by itself.
    pub fn random(&mut self) -> f32 {
        self.state.random.next_f32()
    }

    /// Plays a sound once. Nothing comes back, because what can be heard may differ from
    /// player to player.
    pub fn play(&mut self, sound: SoundId, params: PlayParams) {
        self.state.audio.play(sound, params);
    }

    /// Plays a sound once at a place in the world, as loud and as high as it was recorded.
    pub fn play_at(&mut self, sound: SoundId, position: Vec3) {
        self.play(sound, PlayParams::new(1.0, 1.0).at(position));
    }

    /// Changes how a loop sounds.
    pub fn set_loop(&mut self, id: LoopId, params: PlayParams) {
        self.state.audio.set_loop(id, params);
    }
}
