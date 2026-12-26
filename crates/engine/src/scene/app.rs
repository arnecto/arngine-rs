//! The program of a `Scene`: it draws it, lets it be edited, saved and loaded, and is what
//! games are played on (`docs/PLAN_SCENE.md`).
//!
//! The order of the frame is that of the programs on a module: the UI is built from the
//! camera of the frame before, the scene is drawn, and then a grabbed object follows the
//! cursor.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use glam::{Quat, Vec3};
use winit::window::Window;

use super::{FrameEnd, KeyAction, KeyContext, LayerFrame, MAX_MODULES, Scene, SceneModule};
use crate::app::{App, KeyPress};
use crate::assets::Folders;
use crate::base::Pose;
use crate::effects::{BuiltinEffect, Effects, Impact};
use crate::fly_camera::{self, FlyInput};
use crate::game::{Camera as GameCamera, ModuleEvent};
use crate::gpu::{Gpu, RenderOptions};
use crate::hot_reload::{FileSet, ReadyChanges, WatchList};
use crate::input::{Binding, Input, KeyCode};
use crate::level;
use crate::log;
use crate::obstacle::ObstacleKind;
use crate::render::models::{self, ModelLayer};
use crate::render::particles::{self, ParticleLayer};
use crate::render::{
    self, RenderLayer, SceneRenderer, SceneView, Stage as DrawStage, post, skinning,
};
use crate::screen_look::ScreenLook;
use crate::stats::DrawCount;
use crate::sun::Sun;
use crate::ui_layer::UiLayer;
use crate::view_camera::{Placed, ViewCamera};
use crate::world::{ObjectId, World};

#[cfg(feature = "editor")]
use crate::{
    editor::{Editor, Spawn, gizmo::Camera, keys},
    editor_ui,
    level::files::LevelFiles,
    level::message::Message,
};

#[cfg(feature = "editor")]
mod play;
#[cfg(feature = "editor")]
pub(crate) use play::LevelMark;

/// What a program does when an entry of one of its menus is chosen.
#[cfg(feature = "editor")]
type Chosen = Box<dyn FnMut(usize) -> Result<(), String>>;

/// What a program's `on_update` asks for.
#[cfg(feature = "editor")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AfterUpdate {
    Stay,
    /// The model file at this path below the assets of the levels becomes the map of the
    /// level in the editor (`map`). What came of it is shown as a file action is.
    ImportMap(String),
    /// Another window has taken over: this one closes, unless the level has unsaved
    /// changes, in which case it stays and says so.
    Replaced,
}

/// A program's `on_update`.
#[cfg(feature = "editor")]
type OnUpdate = Box<dyn FnMut() -> Result<AfterUpdate, String>>;

/// A program's `on_level_saved`.
#[cfg(feature = "editor")]
type OnSaved = Box<dyn FnMut(&str) -> Result<(), String>>;

/// The sharp shadows are around a point so far before a camera that follows nothing, in
/// metres: they then reach from its feet to twice as far.
const FOCUS_AHEAD: f32 = 4.0;

/// Fills the unused places of the array of layers.
struct NoLayer;

impl RenderLayer for NoLayer {
    fn draw(&self, _stage: DrawStage, _pass: &mut wgpu::RenderPass<'_>, _counted: &mut DrawCount) {}
}

/// A `Scene` with what shows and edits it. Without a window only the scene, the editor and
/// the keys work.
pub struct SceneApp {
    scene: Scene,
    /// A level was loaded, so putting it back sets the modules' things in motion.
    level_loaded: bool,
    camera: ViewCamera,
    /// Those of the free camera and of the modules.
    bindings: &'static [Binding],
    /// The modules' lines for the panels, copied when they change.
    #[cfg(feature = "editor")]
    report: Vec<Message>,
    renderer: Option<Box<SceneRenderer>>,
    /// Draws the models; there with a renderer.
    models: Option<Box<ModelLayer>>,
    /// Draws the particles of the effects; there with a renderer.
    particles: Option<Box<ParticleLayer>>,
    /// The light of the level. The renderer is given it for each frame.
    sun: Sun,
    /// The screen effects of a game; edit mode shows none.
    look: ScreenLook,
    #[cfg(feature = "editor")]
    editor: Editor<Scene>,
    #[cfg(feature = "editor")]
    files: LevelFiles<Scene>,
    #[cfg(feature = "editor")]
    panels: editor_ui::EditorUi,
    /// What the program does for each of its menus, in the order they were added.
    #[cfg(feature = "editor")]
    menus: Vec<Chosen>,
    #[cfg(feature = "editor")]
    on_update: Option<OnUpdate>,
    #[cfg(feature = "editor")]
    on_saved: Option<OnSaved>,
    /// The window is to close.
    #[cfg(feature = "editor")]
    exit: bool,
    /// The folder of the level files.
    #[cfg(feature = "editor")]
    levels: Option<PathBuf>,
    /// `EditorUi::asset_revision` when the model files were last looked at.
    #[cfg(feature = "editor")]
    asset_revision: u64,
    /// What the editor was at when a game began to play its level (`play`).
    #[cfg(feature = "editor")]
    desk: Option<Box<play::Desk>>,
}

impl SceneApp {
    /// An empty scene: the ground. The editor keeps its levels and settings in `folders`.
    pub fn new(folders: &Folders) -> Self {
        Self::of(Scene::new(), folders)
    }

    /// The program on the scene of `modules`, beginning with the level in the file
    /// `start`, if there is one, else with the modules' first scene.
    pub fn open(
        folders: &Folders,
        modules: Vec<Box<dyn SceneModule>>,
        start: Option<&Path>,
    ) -> Result<Self, String> {
        let mut app = Self::with_modules(folders, modules)?;
        if let Some(path) = start {
            app.load(path)?;
        }
        Ok(app)
    }

    /// Puts `level`, read from `path`, in place of what there is, at its beginning.
    fn begin_level(&mut self, path: &Path, level: &level::Level) {
        self.scene.load(level);
        self.scene.begin();
        self.level_loaded = true;
        self.sun = level.sun;
        #[cfg(feature = "editor")]
        {
            // A level that a game in the editor changes to is not the one that is edited.
            if self.desk.is_none() {
                self.editor = self.editor.afresh();
                self.files =
                    LevelFiles::new(self.levels.clone(), Some(path), &self.scene, level.sun);
            }
        }
        #[cfg(not(feature = "editor"))]
        let _ = path;
    }

    /// `new` with modules in the scene, in this order; an error if their catalogs cannot
    /// be joined.
    pub(crate) fn with_modules(
        folders: &Folders,
        modules: Vec<Box<dyn SceneModule>>,
    ) -> Result<Self, String> {
        Ok(Self::of(Scene::with_modules(modules)?, folders))
    }

    /// Enters edit mode, as E does; nothing if already in it. For a program that opens in
    /// the editor.
    #[cfg(feature = "editor")]
    pub fn start_editing(&mut self) {
        if !self.editor.active() {
            self.editor.toggle();
        }
    }

    /// Adds a menu of the program's own to the editor's toolbar. `chosen` is told the
    /// place of the chosen entry in `entries`; an error it returns is logged and shown as a
    /// failed file action is.
    #[cfg(feature = "editor")]
    pub fn add_menu(
        &mut self,
        title: &str,
        entries: &[&str],
        chosen: impl FnMut(usize) -> Result<(), String> + 'static,
    ) {
        self.panels.add_program_menu(title, entries);
        self.menus.push(Box::new(chosen));
    }

    /// Does what the program wants for the entry of its menus that was chosen.
    #[cfg(feature = "editor")]
    fn run_chosen(&mut self) {
        if let Some((menu, entry)) = self.panels.take_chosen()
            && let Some(chosen) = self.menus.get_mut(menu)
            && let Err(error) = chosen(entry)
        {
            self.files.fail(error);
        }
    }

    /// Loads the level in the file, as `open` does with its `start`; a level that cannot be
    /// loaded is shown as a failed file action is, and nothing changes. It ends edit mode.
    #[cfg(feature = "editor")]
    pub fn open_level(&mut self, path: &Path) {
        if let Err(error) = self.load(path) {
            let shown = path.display();
            self.files.fail(format!("cannot load {shown}: {error}"));
        }
    }

    /// What the program does once in every frame of the window, such as waiting for
    /// something of its own; an error is shown as a failed file action is.
    #[cfg(feature = "editor")]
    pub fn on_update(&mut self, update: impl FnMut() -> Result<AfterUpdate, String> + 'static) {
        self.on_update = Some(Box::new(update));
    }

    /// What the program does after the editor saved a level, with its name.
    #[cfg(feature = "editor")]
    pub fn on_level_saved(&mut self, saved: impl FnMut(&str) -> Result<(), String> + 'static) {
        self.on_saved = Some(Box::new(saved));
    }

    /// Tells the program of a saved level, then does what it wants of this frame.
    #[cfg(feature = "editor")]
    fn run_program(&mut self) {
        // What it asks for is about the level in the editor, so it waits until a game is over.
        if self.desk.is_some() {
            return;
        }
        self.tell_saved();
        let Some(update) = &mut self.on_update else {
            return;
        };
        match update() {
            Ok(AfterUpdate::Stay) => {}
            Ok(AfterUpdate::ImportMap(path)) => {
                self.start_editing();
                self.import_map(&path);
            }
            Ok(AfterUpdate::Replaced) if self.files.unsaved(&self.scene, self.sun) => {
                self.files
                    .fail("this window stays open, as its level has unsaved changes".to_string());
            }
            Ok(AfterUpdate::Replaced) => self.exit = true,
            Err(error) => self.files.fail(error),
        }
    }

    #[cfg(feature = "editor")]
    fn tell_saved(&mut self) {
        if let Some(name) = self.files.take_saved()
            && let Some(saved) = &mut self.on_saved
            && let Err(error) = saved(&name)
        {
            self.files.fail(error);
        }
    }

    /// The scene that the program edits and shows.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// `scene`, to change it.
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    /// The editor on its scene, for the tests of a game's program.
    #[cfg(all(test, feature = "editor"))]
    pub(crate) fn editing_parts(&mut self) -> (&mut Editor<Scene>, &mut Scene) {
        (&mut self.editor, &mut self.scene)
    }

    /// The message and the name that the file panel shows, for tests.
    #[cfg(all(test, feature = "editor"))]
    pub(crate) fn file_panel(&self) -> (Option<Message>, String) {
        (self.files.message().cloned(), self.files.name.clone())
    }

    #[cfg(all(test, feature = "editor"))]
    pub(crate) fn sun(&self) -> Sun {
        self.sun
    }

    #[cfg(all(test, feature = "editor"))]
    pub(crate) fn unsaved(&self) -> bool {
        self.files.unsaved(&self.scene, self.sun)
    }

    fn of(mut scene: Scene, folders: &Folders) -> Self {
        scene.set_assets(folders.content_assets().cloned());
        let sun = Sun::default();
        #[cfg(feature = "editor")]
        let files = LevelFiles::new(folders.scenes.clone(), None, &scene, sun);
        let bindings = scene.modules.bindings(&fly_camera::BINDINGS);
        Self {
            bindings,
            #[cfg(feature = "editor")]
            report: Vec::new(),
            scene,
            level_loaded: false,
            camera: ViewCamera::new(),
            renderer: None,
            models: None,
            particles: None,
            sun,
            look: ScreenLook::default(),
            #[cfg(feature = "editor")]
            editor: Editor::default(),
            #[cfg(feature = "editor")]
            files,
            #[cfg(feature = "editor")]
            panels: editor_ui::EditorUi::open(folders.editor_settings.clone()).browsing(folders),
            #[cfg(feature = "editor")]
            menus: Vec::new(),
            #[cfg(feature = "editor")]
            on_update: None,
            #[cfg(feature = "editor")]
            on_saved: None,
            #[cfg(feature = "editor")]
            exit: false,
            #[cfg(feature = "editor")]
            levels: folders.scenes.clone(),
            #[cfg(feature = "editor")]
            asset_revision: 0,
            #[cfg(feature = "editor")]
            desk: None,
        }
    }

    /// Whether edit mode has paused the scene, in which there are no steps.
    pub(crate) fn editing(&self) -> bool {
        #[cfg(feature = "editor")]
        let editing = self.editor.active();
        #[cfg(not(feature = "editor"))]
        let editing = false;
        editing
    }

    /// Places the model at `path` below `assets` where the ray through `cursor` meets the
    /// ground; a click into the sky keeps waiting for one on it.
    #[cfg(feature = "editor")]
    fn place_model(&mut self, camera: &Camera, cursor: (f64, f64)) {
        let Some(at) = camera.ray(cursor).ground() else {
            return;
        };
        let Some(path) = self.panels.placing().map(str::to_owned) else {
            return;
        };
        self.add_model_at(&path, at);
        self.panels.stop_placing();
    }

    /// Makes the model at `path` below `assets` the map of the level, and says what came of
    /// it.
    #[cfg(feature = "editor")]
    fn import_map(&mut self, path: &str) {
        let name = path.rsplit('/').next().unwrap_or(path);
        match self.editor.import_map(&mut self.scene, path) {
            Ok(imported) => {
                for warning in &imported.warnings {
                    log::warning("map", format_args!("{name}: {warning}"));
                }
                self.files.tell(format!(
                    "map {name} is in the level: {}",
                    imported.summary()
                ));
                self.files
                    .suggest_name(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
            }
            Err(why) => self
                .files
                .fail(format!("cannot import the map {name}: {why}")),
        }
    }

    /// Puts the model at `path` below `assets` on the ground at `at`; a map, which has a
    /// place of its own, where that is.
    #[cfg(feature = "editor")]
    fn add_model_at(&mut self, path: &str, at: Vec3) {
        let geometry = self.scene.library.geometry(path);
        if geometry.is_ok_and(|geometry| !geometry.markers.is_empty()) {
            return self.import_map(path);
        }
        match self.scene.library.model_ref(path) {
            Ok(model) => {
                if !self.editor.add_model(&mut self.scene, model, at) {
                    log::error("editor", format_args!("no room for one more model"));
                }
            }
            Err(error) => log::error("editor", format_args!("cannot place {path}: {error}")),
        }
    }

    /// Places a model that was dragged from the asset browser and let go over the view.
    #[cfg(feature = "editor")]
    fn drop_model(&mut self, camera: &Camera) {
        if let Some((path, pixel)) = self.panels.take_dropped()
            && let Some(at) = camera.ray(pixel).ground()
        {
            self.add_model_at(&path, at);
        }
    }

    /// The object that the editor shows as selected.
    fn selected(&self) -> Option<ObjectId> {
        #[cfg(feature = "editor")]
        let selected = self.editor.selected();
        #[cfg(not(feature = "editor"))]
        let selected = None;
        selected
    }

    /// The camera of the picture being drawn on the renderer's surface.
    #[cfg(feature = "editor")]
    fn picture_camera(camera: &ViewCamera, renderer: &SceneRenderer) -> Camera {
        let config = &renderer.gpu().config;
        camera.camera((config.width as f32, config.height as f32))
    }

    /// Without the editor: R begins again, Enter sets things in motion, too, and C looks at
    /// the middle; the other keys are the modules'.
    #[cfg(not(feature = "editor"))]
    fn scene_key(&mut self, key: KeyCode, repeat: bool) {
        match key {
            KeyCode::KeyR if !repeat => self.scene.reset(),
            KeyCode::Enter | KeyCode::NumpadEnter if !repeat => {
                self.scene.reset();
                self.scene.begin();
            }
            KeyCode::KeyC if !repeat => self.camera.centre_view(Vec3::ZERO),
            _ => {
                self.module_key(key, repeat);
            }
        }
    }

    /// Offers a key to the modules, in their order, and does what the first that uses it
    /// wants; whether one did.
    fn module_key(&mut self, key: KeyCode, repeat: bool) -> bool {
        let context = KeyContext {
            editing: self.editing(),
            repeat,
            selected: self.selected(),
        };
        let mut modules = self.scene.modules.0.iter_mut();
        let Some(action) = modules.find_map(|module| module.key(key, &context)) else {
            return false;
        };
        if let KeyAction::Set {
            id,
            property,
            value,
            undo_step,
        } = action
        {
            #[cfg(feature = "editor")]
            if undo_step {
                self.editor.commit();
                self.editor.set_value(&mut self.scene, id, property, value);
                self.editor.commit();
                return true;
            }
            #[cfg(not(feature = "editor"))]
            let _ = undo_step;
            self.scene.set_value(id, property, value);
        }
        true
    }

    fn tell_key(&mut self, key: KeyCode) {
        for module in &mut self.scene.modules.0 {
            module.key_pressed(key);
        }
    }

    /// The object the camera follows and where it is: the one it was told, else the
    /// modules' own choice.
    fn followed(&self) -> Option<(ObjectId, Pose)> {
        let at = |id| Some((id, self.scene.pose(id)?));
        let told = self.camera.follow().and_then(at);
        told.or_else(|| self.scene.subject().and_then(at))
    }

    /// Copies the modules' lines for the panels if they have changed; their title.
    #[cfg(feature = "editor")]
    fn refresh_report(&mut self) -> &'static str {
        let modules = &self.scene.modules.0;
        let lines = modules.iter().flat_map(|module| module.report().lines);
        if !lines.clone().eq(self.report.iter()) {
            self.report.clear();
            self.report.extend(lines.cloned());
        }
        let mut reports = modules.iter().map(|module| module.report());
        let first = reports.find(|report| !report.lines.is_empty());
        first.map_or("Data", |report| report.title)
    }

    /// Puts the level in the file in place of what there is, as it is at its beginning. On
    /// an error nothing has changed.
    pub(crate) fn load(&mut self, path: &Path) -> Result<(), String> {
        let level =
            level::load_file(path, self.scene.catalog()).map_err(|error| error.to_string())?;
        if let Some(warning) = level.unknown.warning() {
            log::warning("level", format_args!("{}: {warning}", path.display()));
        }
        self.begin_level(path, &level);
        Ok(())
    }

    /// Puts the level back as `load` left it, with what was added since, and drops what has
    /// been commanded. It runs like a fresh load.
    pub(crate) fn restart(&mut self) {
        self.scene.reset();
        if self.level_loaded {
            self.scene.begin();
        }
    }

    pub(crate) fn world(&self) -> &World {
        self.scene.world()
    }

    /// The object that the editor lists under `name`.
    pub(crate) fn object(&self, name: &str) -> Option<ObjectId> {
        self.scene.object(name)
    }

    /// Where an object is now.
    pub(crate) fn pose(&self, id: ObjectId) -> Option<Pose> {
        self.scene.pose(id)
    }

    /// The modules' and those that the game has moved.
    pub(crate) fn movers(&self, each: &mut dyn FnMut(ObjectId, Vec3)) {
        self.scene.movers(each);
    }

    /// Moves an object of the level there at once, in the running scene alone: a restart
    /// puts it back. The object becomes one of the `movers`. Returns whether it did: not
    /// for an object that cannot be moved, nor to a place that is none.
    pub(crate) fn put(&mut self, id: ObjectId, pose: Pose) -> bool {
        self.scene.put(id, pose)
    }

    /// Runs one fixed step with what the game has commanded since the last one.
    pub(crate) fn advance(&mut self) {
        self.scene.advance();
    }

    /// Gives `each` what happened in the last step, in its order.
    pub(crate) fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        self.scene.events(each);
    }

    /// Changes each time the scene is put back to the beginning of its level or gets
    /// another one, so that the game can start anew.
    pub(crate) fn restarts(&self) -> u64 {
        self.scene.restarts()
    }

    /// What the camera follows from the next frame on; `None` is the modules' own choice.
    pub(crate) fn follow(&mut self, id: Option<ObjectId>) {
        self.camera.set_follow(id);
    }

    /// Where a game has put the camera; `None` lets it follow.
    pub(crate) fn place_camera(&mut self, camera: Option<GameCamera>) {
        self.camera.place(camera.map(|camera| {
            let [fov, roll] = [camera.fov, camera.roll].map(f32::to_radians);
            Placed::new(camera.eye, camera.target, fov, roll)
        }));
    }

    /// The screen effects from the next frame on.
    pub(crate) fn set_look(&mut self, look: ScreenLook) {
        self.look = look;
    }

    /// Eye and target of the last drawn frame.
    pub(crate) fn view(&self) -> Option<(Vec3, Vec3)> {
        self.camera.last_view()
    }

    /// `App::gpu_mut` to read only: the game's UI is built while the program is read.
    pub(crate) fn gpu(&self) -> Option<&Gpu> {
        self.renderer.as_ref().map(|renderer| renderer.gpu())
    }

    pub(crate) fn set_effects(&mut self, on: bool) {
        self.scene.set_effects(on);
    }

    pub(crate) fn set_effect(&mut self, effect: BuiltinEffect, on: bool) {
        self.scene.set_effect(effect, on);
    }

    pub(crate) fn effects(&self) -> &Effects {
        self.scene.effects()
    }

    pub(crate) fn effects_mut(&mut self) -> &mut Effects {
        self.scene.effects_mut()
    }

    /// The impacts of models in the last step.
    pub(crate) fn impacts(&self) -> &[Impact] {
        self.scene.impacts()
    }

    /// Reads the shaders of the scene and of all that draws in it.
    fn reload_scene_shaders(&mut self) -> Result<(), String> {
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        // All or nothing: the engine's pipelines and those of the modules fit together.
        let pipelines = renderer.build_pipelines()?;
        if let Some(models) = &mut self.models {
            models.load_shader(renderer)?;
        }
        if let Some(particles) = &mut self.particles {
            particles.load_shader(renderer)?;
        }
        for module in &mut self.scene.modules.0 {
            module.load_shader(renderer)?;
        }
        renderer.use_pipelines(pipelines);
        if let Some(models) = &mut self.models {
            models.use_shader();
        }
        if let Some(particles) = &mut self.particles {
            particles.use_shader();
        }
        for module in &mut self.scene.modules.0 {
            module.use_shader();
        }
        Ok(())
    }

    /// The hash of the simulation's state.
    pub(crate) fn state_hash(&self) -> u64 {
        self.scene.state_hash()
    }
}

impl App for SceneApp {
    fn bindings(&self) -> &'static [Binding] {
        self.bindings
    }

    fn watch_list(&self) -> WatchList {
        let mut list = self.scene.modules.watch_list(render::SHADER_FILE);
        list.shaders.push(models::SHADER_FILE);
        list.shaders.extend(skinning::SHADER_FILES);
        list.shaders.push(particles::SHADER_FILE);
        list.shaders.push(post::SHADER_FILE);
        list
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        measure: bool,
    ) -> Result<(), String> {
        let start = Instant::now();
        let has_assets = assets_dir.is_some();
        let mut renderer = SceneRenderer::new(window, options, assets_dir)?;
        renderer.prepare_props(ObstacleKind::ALL.map(ObstacleKind::half_extents));
        for module in &mut self.scene.modules.0 {
            module.create_layer(&self.scene.world, &renderer, measure)?;
        }
        self.models = Some(Box::new(ModelLayer::new(renderer.gpu())));
        self.particles = Some(Box::new(ParticleLayer::new(renderer.gpu())));
        self.renderer = Some(Box::new(renderer));
        // Without the folder the window has reported it.
        if has_assets && let Err(error) = self.reload_shader() {
            log::error("renderer", format_args!("{error}"));
        }
        if measure {
            for module in &mut self.scene.modules.0 {
                module.renderer_created(start.elapsed());
            }
        }
        Ok(())
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        self.renderer.as_mut().map(|renderer| renderer.gpu_mut())
    }

    fn ready(&self) -> bool {
        self.renderer
            .as_ref()
            .is_some_and(|renderer| renderer.ready())
            && self.scene.modules.0.iter().all(|module| module.ready())
    }

    fn step(&mut self, input: &Input) {
        if !self.editing() {
            for module in &mut self.scene.modules.0 {
                module.drive(input);
            }
            self.scene.advance();
        }
    }

    fn scripted_step(&mut self, tick: u64) {
        if !self.editing() {
            for module in &mut self.scene.modules.0 {
                module.scripted(tick);
            }
            self.scene.advance();
        }
    }

    #[cfg(feature = "editor")]
    fn wants_exit(&self) -> bool {
        self.exit
    }

    #[cfg(feature = "editor")]
    fn closing(&mut self) {
        // A level saved in the last frame.
        self.tell_saved();
    }

    fn update(&mut self, input: &Input, seconds: f32) {
        #[cfg(feature = "editor")]
        self.run_program();
        // The editor shows and changes the level as loaded, without what a game did to it.
        #[cfg(feature = "editor")]
        if self.editing() {
            self.scene.drop_runtime();
            self.scene.step_preview(seconds);
        } else {
            self.scene.end_preview();
        }
        #[cfg_attr(not(feature = "editor"), expect(unused_mut))]
        let mut fly = FlyInput::held(input);
        #[cfg(feature = "editor")]
        fly.leave_ctrl_to_the_editor(input.looking());
        self.camera.fly(fly, seconds);
    }

    #[cfg(feature = "editor")]
    fn ui_theme(&self) -> Option<fn(&egui::Context)> {
        Some(editor_ui::install_theme)
    }

    #[cfg(feature = "editor")]
    fn build_ui(&mut self, layer: &mut UiLayer, window: &Window, seconds: f32) -> bool {
        let title = self.refresh_report();
        let Self {
            scene,
            camera,
            renderer: Some(renderer),
            sun,
            editor,
            files,
            panels,
            report,
            asset_revision,
            ..
        } = self
        else {
            return false;
        };
        let before = (
            editor.active(),
            editor.selected(),
            editor.selection().len(),
            scene.edits(),
        );
        let spawn = Spawn {
            at: camera.look_point(),
            facing: camera
                .last_view()
                .map_or(Vec3::X, |(eye, target)| target - eye),
        };
        let frame = editor_ui::FrameContext {
            spawn,
            seconds,
            camera: Self::picture_camera(camera, renderer),
        };
        let picture = frame.camera;
        let mut focus = false;
        layer.run(window, renderer.gpu(), |ui| {
            let model = editor_ui::Model {
                editor,
                scene,
                sun,
                files,
                data: editor_ui::DataReport {
                    title,
                    lines: report,
                },
            };
            focus |= panels.show(ui, model, frame).focus;
        });
        if focus {
            camera.centre_view(editor.centre(scene));
        }
        // A model file that changed is read again when it is next drawn.
        let revision = panels.asset_revision();
        if std::mem::replace(asset_revision, revision) != revision {
            scene.reread_models();
        }
        self.drop_model(&picture);
        if let Some(path) = self.panels.take_map() {
            self.import_map(&path);
        }
        self.run_chosen();
        (
            self.editor.active(),
            self.editor.selected(),
            self.editor.selection().len(),
            self.scene.edits(),
        ) != before
    }

    /// Esc ends the wait for a click that places a model, and a drag of one, or closes an
    /// open popup.
    #[cfg(feature = "editor")]
    fn escape(&mut self, _repeat: bool) -> bool {
        self.panels.close_view_menu() || self.panels.stop_placing() || self.panels.popup_open()
    }

    /// Only in edit mode.
    fn ui_takes_keys(&self) -> bool {
        self.editing()
    }

    #[cfg(feature = "editor")]
    fn status(&self) -> Option<String> {
        Some(self.editor.status(&self.scene))
    }

    fn render(&mut self, ui: Option<&mut UiLayer>) {
        let editing = self.editing();
        for module in &mut self.scene.modules.0 {
            module.before_frame(&mut self.scene.world, editing);
        }
        self.camera.set_editing(editing);
        let subject = self.followed();
        #[cfg(feature = "editor")]
        let highlight = self.editor.selection();
        #[cfg(not(feature = "editor"))]
        let highlight: &[ObjectId] = &[];
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let Some(frame) = renderer.gpu_mut().acquire() else {
            return;
        };
        // With nothing to follow it looks at the middle of the ground.
        let pose = subject.map_or(
            Pose {
                position: Vec3::ZERO,
                rotation: Quat::IDENTITY,
            },
            |(_, pose)| pose,
        );
        let time = self.scene.world().time();
        let (eye, target) = self.camera.update(subject.map(|(id, _)| id), pose, time);
        // A camera that was put somewhere with nothing followed is about what is before it.
        let follows = self.camera.follow().and_then(|id| self.scene.pose(id));
        let focus = match self.camera.placed() {
            Some(placed) if follows.is_none() => placed.eye + placed.ahead * FOCUS_AHEAD,
            _ => pose.position,
        };
        renderer.sun = self.sun;
        let info = LayerFrame {
            gpu: renderer.gpu(),
            followed: subject.map(|(id, _)| id),
            highlight,
            focus,
        };
        for module in &mut self.scene.modules.0 {
            if !module.prepare(&self.scene.world, &info) {
                return;
            }
        }
        let view = SceneView {
            eye,
            target,
            roll: self.camera.roll(),
            fov_y: self.camera.fov_y(),
            focus,
            props: self.scene.world.props(),
            highlight,
            look: if editing {
                &ScreenLook::default()
            } else {
                &self.look
            },
            time,
        };
        // The engine's models and particles, then the modules.
        let mut layers: [&dyn RenderLayer; MAX_MODULES + 2] = [&NoLayer; MAX_MODULES + 2];
        let mut count = 0;
        #[cfg(feature = "editor")]
        let animations = if editing {
            &self.scene.preview.animations
        } else {
            &self.scene.runtime.animations
        };
        #[cfg(not(feature = "editor"))]
        let animations = &self.scene.runtime.animations;
        if let Some(models) = &mut self.models {
            models.prepare(
                renderer,
                &mut self.scene.library,
                self.scene.runtime.models(&self.scene.layout),
                &self.scene.world,
                highlight,
                animations,
                &self.scene.runtime.attachments,
                &self.scene.runtime.seen,
            );
            layers[count] = &**models;
            count += 1;
        }
        if let Some(particles) = &mut self.particles {
            particles.prepare(renderer.gpu(), self.scene.effects.particles.alive());
            layers[count] = &**particles;
            count += 1;
        }
        for layer in self
            .scene
            .modules
            .0
            .iter()
            .filter_map(|module| module.layer())
        {
            layers[count] = layer;
            count += 1;
        }
        let cost = renderer.render(frame, &view, &layers[..count], ui);
        for module in &mut self.scene.modules.0 {
            module.drawn(&cost);
        }
    }

    /// Tells the modules of the frame; then a grabbed object follows a still cursor while
    /// the camera moves.
    #[cfg_attr(not(feature = "editor"), expect(unused_variables))]
    fn after_render(&mut self, seconds: f32, cursor: Option<(f64, f64)>) {
        let editing = self.editing();
        if self.renderer.is_none() {
            return;
        }
        if let Some((eye, target)) = self.camera.last_view() {
            let frame = FrameEnd {
                seconds,
                editing,
                eye,
                target,
            };
            for module in &mut self.scene.modules.0 {
                module.after_frame(&self.scene.world, &frame);
            }
        }
        #[cfg(feature = "editor")]
        if let (Some(renderer), Some(cursor)) = (&self.renderer, cursor) {
            let camera = Self::picture_camera(&self.camera, renderer);
            self.editor.drag_view(&mut self.scene, &camera, cursor);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if let Some(renderer) = &mut self.renderer {
            renderer.gpu_mut().resize(width, height);
        }
    }

    #[cfg(feature = "editor")]
    fn holds_key(&self, press: KeyPress, input: &Input) -> bool {
        keys::holds(&self.editor, press, input)
    }

    /// The editor's keys (`editor::keys`), then the modules'.
    #[cfg(feature = "editor")]
    fn key(&mut self, press: KeyPress, input: &mut Input) -> Option<String> {
        if !press.pressed {
            return None;
        }
        let target = keys::Target {
            editor: &mut self.editor,
            scene: &mut self.scene,
            files: &mut self.files,
            sun: Some(&mut self.sun),
            look: self.camera.look_point(),
        };
        let pressed = keys::press(target, press, input);
        let restarted = matches!(pressed, keys::Pressed::Restarted);
        let status = match pressed {
            keys::Pressed::Restarted => None,
            keys::Pressed::Unused => {
                if self.module_key(press.key, press.repeat) {
                    self.status()
                } else {
                    None
                }
            }
            keys::Pressed::Used => self.status(),
            keys::Pressed::Centre(point) => {
                self.camera.centre_view(point);
                self.status()
            }
        };
        // The modules do not hear of a restart.
        if !restarted && !press.repeat {
            self.tell_key(press.key);
        }
        status
    }

    #[cfg(not(feature = "editor"))]
    fn key(&mut self, press: KeyPress, _input: &mut Input) -> Option<String> {
        if press.pressed {
            self.scene_key(press.key, press.repeat);
            if !press.repeat {
                self.tell_key(press.key);
            }
        }
        None
    }

    #[cfg(feature = "editor")]
    fn left_button(
        &mut self,
        pressed: bool,
        cursor: Option<(f64, f64)>,
        input: &mut Input,
    ) -> bool {
        let Some(renderer) = &self.renderer else {
            return false;
        };
        match cursor {
            Some(cursor) if pressed => {
                let camera = Self::picture_camera(&self.camera, renderer);
                // A click beside the menu only closes it.
                if self.panels.close_view_menu() {
                    return true;
                }
                if self.editor.active() && self.panels.placing().is_some() {
                    self.place_model(&camera, cursor);
                    return true;
                }
                // Ctrl with a click is a shortcut: it does not fly the camera down.
                let add = input.ctrl() || input.shift();
                if input.ctrl() && self.editor.active() {
                    input.use_ctrl();
                }
                self.editor
                    .press_view_adding(&self.scene, &camera, cursor, add)
            }
            _ => {
                self.editor.release(cursor);
                false
            }
        }
    }

    /// A menu for the selection, after choosing the object clicked if it is not of it.
    #[cfg(feature = "editor")]
    fn right_click(&mut self, cursor: (f64, f64)) {
        let Some(renderer) = &self.renderer else {
            return;
        };
        if !self.editor.active() || self.panels.stop_placing() {
            return;
        }
        let camera = Self::picture_camera(&self.camera, renderer);
        if let Some(object) = self.editor.pick_view(&self.scene, &camera, cursor)
            && !self.editor.is_selected(object)
        {
            self.editor.select(Some(object));
        }
        self.panels.open_view_menu(cursor);
    }

    /// Moves a grabbed object with the cursor, and turns the camera.
    #[cfg_attr(not(feature = "editor"), expect(unused_variables))]
    fn cursor_moved(&mut self, cursor: (f64, f64), turn: Option<(f32, f32)>) {
        #[cfg(feature = "editor")]
        if let Some(renderer) = &self.renderer {
            let camera = Self::picture_camera(&self.camera, renderer);
            self.editor.drag_view(&mut self.scene, &camera, cursor);
        }
        if let Some((dx, dy)) = turn {
            self.camera.look(dx, dy);
        }
    }

    fn scroll(&mut self, lines: f32) {
        self.camera.scroll(lines);
    }

    fn reload_shader(&mut self) -> Result<(), String> {
        let Some(renderer) = &mut self.renderer else {
            return Ok(());
        };
        // By itself: a mistake in it takes nothing else from the picture.
        let effects = renderer.load_screen_effects();
        self.reload_scene_shaders().and(effects)
    }

    fn effects_changed(&mut self) {
        self.scene.reload_effects();
    }

    fn files_changed(&mut self, files: FileSet, ready: ReadyChanges) {
        let Scene { modules, world, .. } = &mut self.scene;
        modules.files_changed(world, files, ready.first_change);
    }

    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        let mut modules = self.scene.modules.0.iter_mut();
        modules.find_map(|module| module.take_measurements())
    }
}

#[cfg(all(test, feature = "editor"))]
mod tests {
    use super::*;
    use crate::editor::EditScene;

    fn app() -> SceneApp {
        SceneApp::new(&Folders::default())
    }

    /// A key pressed once; the new status line if the key was one of the editor's.
    fn press(app: &mut SceneApp, key: KeyCode, input: &mut Input) -> Option<String> {
        let press = KeyPress {
            key,
            pressed: true,
            repeat: false,
        };
        app.key(press, input)
    }

    fn walls(app: &SceneApp) -> usize {
        app.scene.layout().objects().len()
    }

    #[test]
    fn a_dropped_model_rests_on_the_ground_selected_and_is_one_undo_step() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut app = SceneApp::new(&Folders {
            assets: Some(assets),
            ..Folders::default()
        });
        let mut input = Input::default();
        press(&mut app, KeyCode::KeyE, &mut input);
        // Straight down but for a little, at the middle of the picture.
        let camera = Camera {
            eye: Vec3::new(3.0, 10.0, 2.01),
            target: Vec3::new(3.0, 0.0, 2.0),
            fov_y: 1.0,
            size: (1280.0, 720.0),
        };
        app.panels.drop_at("models/crate.glb", (640.0, 360.0));
        app.drop_model(&camera);
        let id = app.editor.selected().expect("the new one is selected");
        let pose = app.scene.pose(id).expect("placed");
        assert!((pose.position.x - 3.0).abs() < 0.01 && (pose.position.z - 2.0).abs() < 0.01);
        let bottom = app
            .scene
            .library
            .model_ref("models/crate.glb")
            .expect("reads");
        assert!(
            (pose.position.y + bottom.bounds[0].y).abs() < 1e-4,
            "{pose:?}"
        );
        app.editor.undo(&mut app.scene, &mut app.sun);
        assert!(app.scene.objects().next().is_none());
        assert!(!app.editor.can_undo());

        // Above the horizon nothing is placed.
        let level = Camera {
            target: Vec3::new(30.0, 10.0, 2.0),
            ..camera
        };
        app.panels.drop_at("models/crate.glb", (640.0, 100.0));
        app.drop_model(&level);
        assert!(app.scene.objects().next().is_none());
        assert!(!app.editor.can_undo());
    }

    #[test]
    fn e_enters_and_leaves_edit_mode_and_no_step_runs_in_it() {
        let (mut app, mut input) = (app(), Input::default());
        let status = press(&mut app, KeyCode::KeyE, &mut input).expect("a key of the editor");
        assert!(status.starts_with("EDIT"), "{status}");
        assert!(app.editing() && app.ui_takes_keys());
        app.step(&input);
        assert_eq!(app.scene.world().time(), 0.0);
        let status = press(&mut app, KeyCode::KeyE, &mut input).expect("a key of the editor");
        assert!(status.starts_with("RUN"), "{status}");
        app.step(&input);
        assert!(app.scene.world().time() > 0.0);
    }

    #[test]
    fn a_replaced_window_closes_only_without_unsaved_changes() {
        let mut app = app();
        app.on_update(|| Ok(AfterUpdate::Replaced));
        let spawn = Spawn {
            at: Vec3::ZERO,
            facing: Vec3::X,
        };
        app.start_editing();
        app.editor.add(&mut app.scene, 0, spawn);
        app.update(&Input::default(), 0.0);
        assert!(!app.wants_exit());
        assert!(app.files.message().is_some_and(|message| message.error));
        app.editor.undo(&mut app.scene, &mut app.sun);
        app.update(&Input::default(), 0.0);
        assert!(app.wants_exit());
    }

    #[test]
    fn a_saved_level_is_told_to_the_program_once() {
        let dir = std::env::temp_dir().join(format!("arngine-saved-{}", std::process::id()));
        let mut app = SceneApp::new(&Folders {
            scenes: Some(dir.clone()),
            ..Folders::default()
        });
        let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let hears = told.clone();
        app.on_level_saved(move |name| {
            hears.borrow_mut().push(name.to_string());
            Ok(())
        });
        app.files.name = "main".to_string();
        app.files.save(&app.scene, app.sun);
        app.update(&Input::default(), 0.0);
        app.closing();
        assert_eq!(*told.borrow(), ["main"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_editing_enters_edit_mode_once() {
        let mut app = app();
        app.start_editing();
        app.start_editing();
        assert!(app.editing());
        app.step(&Input::default());
        assert_eq!(app.scene.world().time(), 0.0);
    }

    #[test]
    fn r_and_enter_begin_again_and_enter_leaves_edit_mode() {
        let (mut app, mut input) = (app(), Input::default());
        let start = app.restarts();
        app.step(&input);
        press(&mut app, KeyCode::KeyR, &mut input);
        assert_eq!(app.restarts(), start + 1);
        assert_eq!(app.scene.world().time(), 0.0);
        press(&mut app, KeyCode::KeyE, &mut input);
        press(&mut app, KeyCode::Enter, &mut input);
        assert!(!app.editing());
    }

    #[test]
    fn ctrl_z_takes_back_an_addition_and_backspace_brings_the_default_scene() {
        let (mut app, mut input) = (app(), Input::default());
        press(&mut app, KeyCode::KeyE, &mut input);
        let spawn = Spawn {
            at: Vec3::ZERO,
            facing: Vec3::X,
        };
        app.editor.add(&mut app.scene, 0, spawn);
        assert_eq!(walls(&app), 1);
        input.set(KeyCode::ControlLeft, true);
        press(&mut app, KeyCode::KeyZ, &mut input);
        assert_eq!(walls(&app), 0);
        press(&mut app, KeyCode::KeyY, &mut input);
        assert_eq!(walls(&app), 1);
        input.set(KeyCode::ControlLeft, false);
        press(&mut app, KeyCode::Backspace, &mut input);
        assert_eq!(walls(&app), 0);
        assert!(app.scene.objects().next().is_none());
    }
}
