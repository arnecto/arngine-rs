//! The cars, a module on top of the engine: driving, deformation, parts, glass, paint and
//! debris, their renderer layer, their data files, and the car scene with its editor. A game uses
//! `game` only.
pub mod breakage;
pub mod car;
pub mod car_body;
#[cfg(all(test, feature = "editor"))]
mod car_editor;
pub mod car_list;
pub mod car_model;
pub mod car_module;
pub mod car_objects;
pub mod car_params;
pub mod car_profile;
pub mod car_renderer;
pub mod car_type;
mod crease;
pub mod damage;
pub mod debris;
pub mod engine_bay;
pub mod game;
pub mod hooks;
pub mod input_log;
mod lattice;
pub mod paint_damage;
pub mod panels;
pub mod parts;
pub mod players;
pub mod scene_file;
pub mod shading;
pub mod sheet;
mod side_crease;
pub mod underside;
pub mod vehicle;
