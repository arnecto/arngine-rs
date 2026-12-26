//! Engine library: the window and the programs it runs, input, GPU setup, assets, audio,
//! cameras, the world and its fixed step, the scene renderer, levels and the editor.
//!
//! - The root of the crate is the game API: what a game is written with. It shows no type of
//!   rapier, wgpu, winit or egui. A game implements `Game`, and `Program` runs it on the
//!   engine's scene or on a module, such as the one of `crates/cars`.
//! - `module` is what authors of modules and programs get. It shows those types and makes no
//!   promise to games.
//! - Everything else is internal. An item is `pub` only if `module` lists it (or its type);
//!   the lint below reports the others.

#![warn(unreachable_pub)]

mod animation;
mod app;
#[cfg(feature = "editor")]
mod asset_index;
mod assets;
mod audio;
mod base;
mod bmp;
#[cfg(test)]
mod boundary;
#[cfg(feature = "editor")]
mod editor;
#[cfg(feature = "editor")]
mod editor_settings;
#[cfg(feature = "editor")]
mod editor_ui;
mod effects;
mod environment;
mod fly_camera;
mod follow_camera;
mod game;
mod gpu;
mod hash;
mod hierarchy;
mod hot_reload;
mod input;
mod level;
mod log;
#[cfg(feature = "editor")]
mod map;
mod model;
mod model_collider;
mod model_library;
mod model_object;
pub mod module;
mod mouse_capture;
mod net;
mod object;
mod obstacle;
mod orbit_camera;
mod placement;
mod profile;
mod random;
mod render;
mod rig;
mod scene;
mod screen_look;
mod shader;
mod shadow;
mod stats;
mod stats_overlay;
mod sun;
mod texture;
mod time;
mod ui_layer;
mod view_camera;
mod window;
mod world;
mod zone;

/// The code of `docs/EFFECTS.md` compiles.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/EFFECTS.md")]
struct EffectsDoc;

pub use audio::{LoopId, PlayParams, SoundId};
pub use base::Pose;
pub use effects::{
    Behaviour, BuiltinEffect, Effect, Emission, Emitter, EmitterId, ParticleShape, ParticleView,
};
/// What a script can call, as plain data: for the crate that binds a scripting language.
pub use game::calls;
pub use game::{
    AnimationAdd, AnimationBlend, AnimationLayer, AnimationPlay, AnimationState, Camera,
    CharacterSpawn, Error, Event, Game, Headless, ModelSpawn, ModuleEvent, Panel, Place, PlayerId,
    Program, RayHit, SaveValue, Setup, Tick, TimerId, Ui, Velocity,
};
pub use glam::{Quat, Vec2, Vec3};
pub use model_collider::ColliderKind;
pub use scene::SeenIn;
pub use screen_look::ScreenEffect;
pub use world::ObjectId;
