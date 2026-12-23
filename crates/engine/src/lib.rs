//! Engine library: window and the programs it runs, input, GPU setup, assets, audio,
//! cameras, the world and its fixed step, the scene renderer, levels and the editor; and, for
//! now, the car scene (being separated, `docs/PLAN_ENGINE_SPLIT.md`).
//!
//! What other crates can use of the engine is in `module`.
mod app;
mod assets;
mod audio;
mod base;
mod bmp;
#[cfg(test)]
mod boundary;
pub mod breakage;
pub mod car;
pub mod car_app;
pub mod car_body;
pub mod car_editor;
pub mod car_model;
pub mod car_objects;
pub mod car_params;
pub mod car_profile;
pub mod car_renderer;
pub mod car_type;
mod crease;
pub mod damage;
pub mod debris;
mod editor;
mod editor_settings;
mod editor_ui;
pub mod engine_bay;
mod fly_camera;
mod follow_camera;
mod gpu;
mod hash;
pub mod hooks;
mod hot_reload;
mod input;
mod lattice;
mod level;
pub mod module;
mod object;
mod obstacle;
mod orbit_camera;
pub mod paint_damage;
pub mod panels;
pub mod parts;
mod placement;
mod profile;
mod random;
mod render;
pub mod scene_file;
mod shader;
pub mod shading;
mod shadow;
pub mod sheet;
mod side_crease;
mod stats;
mod sun;
mod texture;
mod time;
mod ui_layer;
pub mod underside;
pub mod vehicle;
mod window;
mod world;
mod zone;
