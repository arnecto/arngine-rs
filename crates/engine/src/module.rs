//! The engine for those who write a module or a program: what `crates/cars` and
//! `crates/slice` are made with. This file is the whole list of what other crates can use;
//! everything that is not here is internal to the engine and changes freely.
//!
//! This level shows types of `rapier3d`, `wgpu`, `winit` and `egui` where a module has to
//! work with them (a module depends on the versions of the workspace). It changes with the
//! engine and makes no promise. **A game does not use it.** What games get is at the root of
//! the crate, without any of those types.
//!
//! | A module | implements | and gives it to |
//! |---|---|---|
//! | runs in the window | [`app::App`] | [`window::run`] |
//! | moves things | [`world::System`] | [`world::World::step`] |
//! | draws things | [`render::RenderLayer`] | [`render::SceneRenderer::render`] |
//! | describes objects of levels | an [`object::Catalog`] | [`level::load_file`] |
//! | lets the editor change them | [`editor::EditScene`] | [`editor::Editor`], [`editor_ui::EditorUi`] |
//! | adds things of its own to the engine's scene | [`scene::SceneModule`] | [`scene::SceneApp::open`] |
//! | has games played on it | [`scene::SceneModule`], [`game::Module`] | [`crate::Program::module`] |
//! | is an editor that plays a game | [`game::EditorGame`] | [`game::in_editor`] |
//! | measures itself | [`profile::Phases`] | [`profile::Profile`] |

// Programs: the window, its input and the files.

pub mod app {
    pub use crate::app::{App, KeyPress, RunReport};
}

pub mod assets {
    pub use crate::assets::{
        Folders, MeshData, TextureLoad, find_assets_dir, load_base_color_texture, load_gltf,
    };
}

pub mod hot_reload {
    pub use crate::hot_reload::{Changes, FileSet, ReadyChanges, WatchList, WatchedFiles};
}

pub mod input {
    pub use crate::input::{Binding, Input, KeyCode, MouseButton};
}

pub mod log {
    pub use crate::log::{error, info, warning};
}

pub mod model {
    pub use crate::model::{Bounds, Material, Mesh, Model, ModelError, Node, Primitive, load};
}

pub mod ui_layer {
    pub use crate::ui_layer::UiLayer;
}

pub mod window {
    pub use crate::window::{Screenshot, WindowConfig, run};
}

// Games: what a module does for them. The game API itself is at the root of the crate.

pub mod game {
    pub use crate::game::{Context, ContextMut, Module, into_app, raw_ui};
    #[cfg(feature = "editor")]
    pub use crate::game::{EditorGame, in_editor};
}

// The simulation.

pub mod base {
    pub use crate::base::{
        GRAVITY, Pose, from_rapier, integration_parameters, to_rapier, to_rapier_rotation,
    };
}

pub mod hash {
    pub use crate::hash::Fnv1a64;
}

pub mod net {
    pub use crate::net::{
        Connection, End, Farewell, Game, HostSetup, MAX_DELAY, MAX_DETAIL_BYTES, MAX_INPUT_BYTES,
        MAX_SETUP_BYTES, Player, Refusal, Session, Status, Tick,
    };
}

pub mod random {
    pub use crate::random::XorShift64Star;
}

pub mod time {
    pub use crate::time::DT;
}

pub mod world {
    pub use crate::world::{
        Character, CharacterSpec, Events, ObjectId, ObjectIds, Prop, PropLook, PropSpec,
        SCENE_GROUP, Solid, SolidSpec, Still, System, World, solved_on_ground,
    };
}

// Levels and the editor. The editor is there with the feature `editor` only.

#[cfg(feature = "editor")]
pub mod editor {
    pub use crate::editor::{
        Command, EditScene, Editor, Name, ObjectView, Ray, Spawn, capture, look_point, pick,
    };

    pub mod gizmo {
        pub use crate::editor::gizmo::{Camera, Tool};
    }

    pub mod keys {
        pub use crate::editor::keys::{Pressed, Target, help, holds, press};
    }
}

#[cfg(feature = "editor")]
pub mod editor_ui {
    pub use crate::editor_ui::{Actions, DataReport, EditorUi, FrameContext, Model, install_theme};
}

pub mod scene {
    #[cfg(feature = "editor")]
    pub use crate::map::check_map_file;
    #[cfg(feature = "editor")]
    pub use crate::scene::AfterUpdate;
    pub use crate::scene::{
        FrameEnd, GROUND, GROUND_CENTRE, KeyAction, KeyContext, LayerFrame, Layout, MAX_MODULES,
        Scene, SceneApp, SceneModule, SceneObject, module, module_mut,
    };
}

pub mod level {
    pub use crate::level::{
        DIR_NAME, Draft, DraftObject, Level, LevelError, LevelObject, MAX_FILE_BYTES, Passive,
        UnknownObjects, list_levels, load_file, quoted, save_file,
    };

    pub mod files {
        #[cfg(feature = "editor")]
        pub use crate::level::files::LevelFiles;
        pub use crate::level::message::{DataReport, Message};
    }
}

pub mod object {
    pub use crate::object::{
        Addition, Catalog, Choice, Group, Mark, ModelRef, ObjectKind, OlderReader, Part, Property,
        PropertyKind, Section, Stands, Turns, Value, Values,
    };
}

pub mod obstacle {
    pub use crate::obstacle::{
        CATALOG, GROUP, MAX_OBSTACLES, Obstacle, ObstacleId, ObstacleKind, Obstacles,
        RAMP_ANGLE_DEG,
    };
}

pub mod placement {
    pub use crate::placement::{
        AREA, MAX_HEIGHT, clamped, facing, floor_height, footprints_overlap, free_spot, heading,
    };
}

pub mod zone {
    pub use crate::zone::{Zone, ZoneShape, Zones};
}

// Drawing.

pub mod fly_camera {
    pub use crate::fly_camera::{BINDINGS, FlyCamera, FlyInput};
}

pub mod follow_camera {
    pub use crate::follow_camera::FollowCamera;
}

pub mod orbit_camera {
    pub use crate::orbit_camera::OrbitCamera;
}

pub mod view_camera {
    pub use crate::view_camera::ViewCamera;
}

pub mod gpu {
    pub use crate::gpu::{
        CLEAR_COLOR, DEPTH_FORMAT, Frame, Gpu, RenderOptions, check_shader, create_shadow_sampler,
    };
}

pub mod render {
    pub use crate::render::{
        FOV_Y_DEGREES, FrameCost, GroundShade, GroundShades, LitPipeline, MAX_GROUND_SHADES,
        MESH_BUFFERS, RenderLayer, SHADER_FILE, ScenePipelines, SceneRenderer, SceneShader,
        SceneView, ShadowMap, Stage, in_far_shadow_map, in_near_shadow_map, shader_files,
    };
    pub use crate::screen_look::ScreenLook;

    pub mod mesh {
        pub use crate::render::mesh::{
            FLOATS_PER_INSTANCE, FLOATS_PER_VERTEX, INSTANCE_LAYOUT, Mesh, VERTEX_LAYOUT, box_mesh,
            highlighted, instance, instance_buffer,
        };
    }
}

pub mod shader {
    pub use crate::shader::{CheckedShader, ShaderSource};
}

pub mod shadow {
    pub use crate::shadow::{
        DEFAULT_SHADOW_MAP_SIZE, DEPTH_BIAS, NORMAL_OFFSET_TEXELS, light_view_proj,
        texel_world_size,
    };
}

pub mod sun {
    pub use crate::environment::{Colour, Environment, Fog};
    pub use crate::sun::Sun;
}

pub mod texture {
    pub use crate::texture::{ImageRgba8, mip_chain};
}

// Sound and measurements.

pub mod audio {
    pub use crate::audio::{Audio, LoopId, PlayParams, SOUNDS_DIR, SoundId};
}

pub mod profile {
    pub use crate::profile::{Histogram, Phases, Profile, Summary};
}

pub mod stats {
    pub use crate::stats::{DrawCount, FrameStats, WARM_UP_FRAMES, after_warm_up, frame_stats};
}
