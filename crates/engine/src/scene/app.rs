//! The program of a `Scene`: it draws it, lets it be edited, saved and loaded, and is the
//! stage that a game without a module of its own is played on (`docs/PLAN_SCENE.md`).
//!
//! The order of the frame is that of the programs on a module: the UI is built from the
//! camera of the frame before, the scene is drawn, and then a grabbed object follows the
//! cursor.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Quat, Vec3};
use winit::window::Window;

use super::{Scene, SceneModule};
use crate::app::{App, KeyPress};
use crate::assets::Folders;
use crate::base::Pose;
use crate::fly_camera::{self, FlyInput};
use crate::game::{ModuleEvent, Stage};
use crate::gpu::{Gpu, RenderOptions};
use crate::hot_reload::WatchList;
#[cfg(not(feature = "editor"))]
use crate::input::KeyCode;
use crate::input::{Binding, Input};
use crate::level;
use crate::log;
use crate::obstacle::ObstacleKind;
use crate::render::{self, SceneRenderer, SceneView};
use crate::sun::Sun;
use crate::ui_layer::UiLayer;
use crate::view_camera::ViewCamera;
use crate::world::{ObjectId, World};

#[cfg(feature = "editor")]
use crate::{
    editor::{Editor, Spawn, gizmo::Camera, keys},
    editor_ui,
    level::files::LevelFiles,
};

/// A `Scene` with what shows and edits it. Without a window only the scene, the editor and
/// the keys work.
pub struct SceneApp {
    scene: Scene,
    /// A level was loaded, so putting it back sets the modules' things in motion.
    level_loaded: bool,
    camera: ViewCamera,
    renderer: Option<Box<SceneRenderer>>,
    /// The light of the level. The renderer is given it for each frame.
    sun: Sun,
    #[cfg(feature = "editor")]
    editor: Editor<Scene>,
    #[cfg(feature = "editor")]
    files: LevelFiles<Scene>,
    #[cfg(feature = "editor")]
    panels: editor_ui::EditorUi,
    /// The folder of the level files.
    #[cfg(feature = "editor")]
    levels: Option<PathBuf>,
}

impl SceneApp {
    /// An empty scene: the ground. The editor keeps its levels and settings in `folders`.
    pub fn new(folders: &Folders) -> Self {
        Self::of(Scene::new(), folders)
    }

    /// `new` with modules in the scene, in this order; an error if their catalogs cannot
    /// be joined.
    pub(crate) fn with_modules(
        folders: &Folders,
        modules: Vec<Box<dyn SceneModule>>,
    ) -> Result<Self, String> {
        Ok(Self::of(Scene::with_modules(modules)?, folders))
    }

    /// The scene that the program edits and shows.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// `scene`, to change it.
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    #[cfg_attr(not(feature = "editor"), expect(unused_variables))]
    fn of(scene: Scene, folders: &Folders) -> Self {
        let sun = Sun::default();
        #[cfg(feature = "editor")]
        let files = LevelFiles::new(folders.scenes.clone(), None, &scene, sun);
        Self {
            scene,
            level_loaded: false,
            camera: ViewCamera::new(),
            renderer: None,
            sun,
            #[cfg(feature = "editor")]
            editor: Editor::default(),
            #[cfg(feature = "editor")]
            files,
            #[cfg(feature = "editor")]
            panels: editor_ui::EditorUi::open(folders.editor_settings.clone()).browsing(folders),
            #[cfg(feature = "editor")]
            levels: folders.scenes.clone(),
        }
    }

    /// Whether edit mode has paused the scene.
    fn is_editing(&self) -> bool {
        #[cfg(feature = "editor")]
        let editing = self.editor.active();
        #[cfg(not(feature = "editor"))]
        let editing = false;
        editing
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

    /// Without the editor: R and Enter begin again, C looks at the middle.
    #[cfg(not(feature = "editor"))]
    fn scene_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::KeyR | KeyCode::Enter | KeyCode::NumpadEnter => self.scene.reset(),
            KeyCode::KeyC => self.camera.centre_view(Vec3::ZERO),
            _ => {}
        }
    }
}

impl App for SceneApp {
    fn bindings(&self) -> &'static [Binding] {
        &fly_camera::BINDINGS
    }

    fn watch_list(&self) -> WatchList {
        WatchList {
            shaders: &[render::SHADER_FILE],
            files: Vec::new(),
        }
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        _measure: bool,
    ) -> Result<(), String> {
        let has_assets = assets_dir.is_some();
        let mut renderer = SceneRenderer::new(window, options, assets_dir)?;
        renderer.prepare_props(ObstacleKind::ALL.map(ObstacleKind::half_extents));
        self.renderer = Some(Box::new(renderer));
        // Without the folder the window has reported it.
        if has_assets && let Err(error) = self.reload_shader() {
            log::error("renderer", format_args!("{error}"));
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
    }

    fn step(&mut self, _input: &Input) {
        if !self.is_editing() {
            self.scene.advance();
        }
    }

    fn update(&mut self, input: &Input, seconds: f32) {
        self.camera.fly(FlyInput::held(input), seconds);
    }

    #[cfg(feature = "editor")]
    fn ui_theme(&self) -> Option<fn(&egui::Context)> {
        Some(editor_ui::install_theme)
    }

    #[cfg(feature = "editor")]
    fn build_ui(&mut self, layer: &mut UiLayer, window: &Window, seconds: f32) -> bool {
        let Self {
            scene,
            camera,
            renderer: Some(renderer),
            sun,
            editor,
            files,
            panels,
            ..
        } = self
        else {
            return false;
        };
        let before = (editor.active(), editor.selected(), scene.edits());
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
        let mut focus = false;
        layer.run(window, renderer.gpu(), |ui| {
            let model = editor_ui::Model {
                editor,
                scene,
                sun,
                files,
                data: editor_ui::DataReport {
                    title: "Data",
                    lines: &[],
                },
            };
            focus |= panels.show(ui, model, frame).focus;
        });
        if focus {
            camera.centre_view(editor.centre(scene));
        }
        (editor.active(), editor.selected(), scene.edits()) != before
    }

    /// Only in edit mode.
    fn ui_takes_keys(&self) -> bool {
        self.is_editing()
    }

    #[cfg(feature = "editor")]
    fn status(&self) -> Option<String> {
        Some(self.editor.status(&self.scene))
    }

    fn render(&mut self, ui: Option<&mut UiLayer>) {
        let editing = self.is_editing();
        let highlight = self.selected();
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let Some(frame) = renderer.gpu_mut().acquire() else {
            return;
        };
        self.camera.set_editing(editing);
        let subject = self
            .camera
            .follow()
            .or_else(|| self.scene.subject())
            .and_then(|id| Some((id, self.scene.pose(id)?)));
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
        renderer.sun = self.sun;
        let view = SceneView {
            eye,
            target,
            focus: pose.position,
            props: self.scene.world().props(),
            highlight,
        };
        renderer.render(frame, &view, &[], ui);
    }

    /// A grabbed object stays under a still cursor while the camera moves.
    #[cfg(feature = "editor")]
    fn after_render(&mut self, _seconds: f32, cursor: Option<(f64, f64)>) {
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

    /// The editor's keys (`editor::keys`); the scene adds none.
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
        };
        match keys::press(target, press, input) {
            keys::Pressed::Restarted | keys::Pressed::Unused => None,
            keys::Pressed::Used => self.status(),
            keys::Pressed::Centre(point) => {
                self.camera.centre_view(point);
                self.status()
            }
        }
    }

    #[cfg(not(feature = "editor"))]
    fn key(&mut self, press: KeyPress, _input: &mut Input) -> Option<String> {
        if press.pressed && !press.repeat {
            self.scene_key(press.key);
        }
        None
    }

    #[cfg(feature = "editor")]
    fn left_button(&mut self, pressed: bool, cursor: Option<(f64, f64)>) -> bool {
        let Some(renderer) = &self.renderer else {
            return false;
        };
        match cursor {
            Some(cursor) if pressed => {
                let camera = Self::picture_camera(&self.camera, renderer);
                self.editor.press_view(&self.scene, &camera, cursor)
            }
            _ => {
                self.editor.release(cursor);
                false
            }
        }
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
        let pipelines = renderer.build_pipelines()?;
        renderer.use_pipelines(pipelines);
        Ok(())
    }
}

impl Stage for SceneApp {
    fn load(&mut self, path: &Path) -> Result<(), String> {
        let level =
            level::load_file(path, self.scene.catalog()).map_err(|error| error.to_string())?;
        if let Some(warning) = level.unknown.warning() {
            log::warning("level", format_args!("{}: {warning}", path.display()));
        }
        self.scene.load(&level);
        self.scene.begin();
        self.level_loaded = true;
        self.sun = level.sun;
        #[cfg(feature = "editor")]
        {
            self.editor = Editor::default();
            self.files = LevelFiles::new(self.levels.clone(), Some(path), &self.scene, level.sun);
        }
        Ok(())
    }

    fn restart(&mut self) {
        self.scene.reset();
        if self.level_loaded {
            self.scene.begin();
        }
    }

    fn world(&self) -> &World {
        self.scene.world()
    }

    fn object(&self, name: &str) -> Option<ObjectId> {
        self.scene.object(name)
    }

    fn pose(&self, id: ObjectId) -> Option<Pose> {
        self.scene.pose(id)
    }

    /// The modules' and those that the game has moved.
    fn movers(&self, each: &mut dyn FnMut(ObjectId, Vec3)) {
        self.scene.movers(each);
    }

    fn put(&mut self, id: ObjectId, pose: Pose) -> bool {
        self.scene.put(id, pose)
    }

    fn advance(&mut self) {
        self.scene.advance();
    }

    fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        self.scene.events(each);
    }

    fn restarts(&self) -> u64 {
        self.scene.restarts()
    }

    fn editing(&self) -> bool {
        self.is_editing()
    }

    fn follow(&mut self, id: Option<ObjectId>) {
        self.camera.set_follow(id);
    }

    fn view(&self) -> Option<(Vec3, Vec3)> {
        self.camera.last_view()
    }

    fn gpu(&self) -> Option<&Gpu> {
        self.renderer.as_ref().map(|renderer| renderer.gpu())
    }

    fn state_hash(&self) -> u64 {
        self.scene.state_hash()
    }
}

#[cfg(all(test, feature = "editor"))]
mod tests {
    use super::*;
    use crate::editor::EditScene;
    use crate::input::KeyCode;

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
    fn e_enters_and_leaves_edit_mode_and_no_step_runs_in_it() {
        let (mut app, mut input) = (app(), Input::default());
        let status = press(&mut app, KeyCode::KeyE, &mut input).expect("a key of the editor");
        assert!(status.starts_with("EDIT"), "{status}");
        assert!(Stage::editing(&app) && app.ui_takes_keys());
        app.step(&input);
        assert_eq!(app.scene.world().time(), 0.0);
        let status = press(&mut app, KeyCode::KeyE, &mut input).expect("a key of the editor");
        assert!(status.starts_with("RUN"), "{status}");
        app.step(&input);
        assert!(app.scene.world().time() > 0.0);
    }

    #[test]
    fn r_and_enter_begin_again_and_enter_leaves_edit_mode() {
        let (mut app, mut input) = (app(), Input::default());
        let start = Stage::restarts(&app);
        app.step(&input);
        press(&mut app, KeyCode::KeyR, &mut input);
        assert_eq!(Stage::restarts(&app), start + 1);
        assert_eq!(app.scene.world().time(), 0.0);
        press(&mut app, KeyCode::KeyE, &mut input);
        press(&mut app, KeyCode::Enter, &mut input);
        assert!(!Stage::editing(&app));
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
