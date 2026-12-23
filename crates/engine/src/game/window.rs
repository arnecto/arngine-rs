//! A game as the program of the window (`app::App`). The module's own program does the
//! drawing, the reloading and the editing; the game takes the steps, the keys and the UI.
//!
//! Esc pauses the game and lets it go on; the game shows its pause menu, or else the
//! engine's.
//!
//! With the feature `editor`, F1 opens the editor of the module, which pauses the game. In
//! it all keys are the editor's. When it has put the level back, the game starts anew.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use winit::window::Window;

use super::Game;
use super::actions::Players;
use super::run::Run;
use super::stage::Stage;
use super::state::{Request, State};
use super::ui::{Choice, Ui};
use crate::app::{App, KeyPress};
use crate::gpu::{Gpu, RenderOptions};
use crate::hot_reload::{FileSet, ReadyChanges, WatchList};
use crate::input::{Binding, Input, KeyCode};
use crate::ui_layer::UiLayer;

/// What opens the editor: the module knows it as E.
const EDITOR_KEY: KeyCode = KeyCode::F1;
/// In the title while the game is played.
const PLAYING: &str = "playing (F1 edits)";

pub(super) struct GameApp<G> {
    pub(super) run: Run<G>,
    /// The actions whose keys or buttons went down since the last step.
    begun: u32,
    /// Those that were down in the last step.
    down: u32,
    /// Whether the editor was open in the last frame.
    edited: bool,
    /// Whether the loops were silent in the last frame: in the editor and while paused.
    quiet: bool,
}

impl<G: Game> GameApp<G> {
    pub(super) fn new(run: Run<G>) -> Self {
        Self {
            run,
            begun: 0,
            down: 0,
            edited: false,
            quiet: false,
        }
    }

    fn editing(&self) -> bool {
        self.run.stage.editing()
    }

    /// Counts `actions` as begun, for the next step.
    pub(super) fn begin(&mut self, actions: u32) {
        self.begun |= actions;
    }

    /// What the engine's pause menu was told.
    pub(super) fn choose(&mut self, choice: Choice) {
        let state = &mut self.run.state;
        match choice {
            Choice::Resume => state.set_paused(false),
            // Done by the next step.
            Choice::Restart => state.request = Some(Request::Restart),
            Choice::Quit => state.quit = true,
        }
    }

    /// The input of a step whose held keys are the actions `held`.
    fn players(&mut self, held: u32) -> Players {
        let begun = std::mem::take(&mut self.begun);
        let mut players = Players::default();
        // An action that two keys hold does not begin again with the second.
        players[0].pressed = begun & !self.down;
        players[0].down = held | begun;
        self.down = held;
        players
    }
}

/// Draws what the game shows, and its pause menu or else the engine's; what the latter was
/// told.
pub(super) fn show<G: Game>(
    game: &G,
    stage: &dyn Stage,
    state: &State,
    root: &mut egui::Ui,
    clicked: &mut u32,
) -> Option<Choice> {
    let mut ui = Ui::new(stage, state, root, clicked);
    game.ui(&mut ui);
    if state.paused && !game.pause_menu(&mut ui) {
        return ui.default_menu();
    }
    None
}

impl<G: Game> App for GameApp<G> {
    /// Those of the module, for its editor; a game's own are not in the list.
    fn bindings(&self) -> &'static [Binding] {
        self.run.stage.bindings()
    }

    fn watch_list(&self) -> WatchList {
        self.run.stage.watch_list()
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        measure: bool,
    ) -> Result<(), String> {
        let stage = &mut self.run.stage;
        stage.create_renderer(window, options, assets_dir, measure)
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        self.run.stage.gpu_mut()
    }

    fn ready(&self) -> bool {
        self.run.stage.ready()
    }

    fn step(&mut self, input: &Input) {
        if self.editing() {
            return;
        }
        let held = self.run.state.actions.held(input);
        let players = self.players(held);
        self.run.step(players);
    }

    fn update(&mut self, input: &Input, seconds: f32) {
        self.run.stage.update(input, seconds);
        let editing = self.editing();
        if editing != self.edited {
            self.edited = editing;
            self.begun = 0;
        }
        let quiet = editing || self.run.state.paused;
        if quiet != self.quiet {
            self.quiet = quiet;
            self.run.state.audio.pause_loops(quiet);
        }
    }

    fn ui_theme(&self) -> Option<fn(&egui::Context)> {
        // The game's own widgets have their colours, whatever the theme.
        Some(self.run.stage.ui_theme().unwrap_or(|_| {}))
    }

    fn build_ui(&mut self, layer: &mut UiLayer, window: &Window, seconds: f32) -> bool {
        if self.editing() {
            return self.run.stage.build_ui(layer, window, seconds);
        }
        let Run {
            game, stage, state, ..
        } = &self.run;
        let begun = &mut self.begun;
        let Some(gpu) = stage.gpu() else {
            return false;
        };
        let mut choice = None;
        layer.run(window, gpu, |root| {
            choice = show(game, &**stage, state, root, begun);
        });
        if let Some(choice) = choice {
            self.choose(choice);
        }
        false
    }

    fn escape(&mut self, repeat: bool) -> bool {
        // In the editor it closes the window, as in other programs.
        if self.editing() {
            return false;
        }
        if !repeat {
            let paused = !self.run.state.paused;
            self.run.state.set_paused(paused);
        }
        true
    }

    fn wants_exit(&self) -> bool {
        self.run.state.quit
    }

    fn closing(&mut self) {
        self.run.state.save.write_or_report();
    }

    fn ui_takes_keys(&self) -> bool {
        self.run.stage.ui_takes_keys()
    }

    fn status(&self) -> Option<String> {
        if self.editing() {
            self.run.stage.status()
        } else {
            cfg!(feature = "editor").then(|| PLAYING.to_string())
        }
    }

    fn render(&mut self, ui: Option<&mut UiLayer>) {
        let followed = self.run.state.followed;
        self.run.stage.follow(followed);
        self.run.stage.render(ui);
    }

    fn after_render(&mut self, seconds: f32, cursor: Option<(f64, f64)>) {
        self.run.stage.after_render(seconds, cursor);
        if let Some((eye, target)) = self.run.stage.view() {
            self.run.state.audio.set_listener(eye, target - eye);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.run.stage.resize(width, height);
    }

    fn holds_key(&self, press: KeyPress, input: &Input) -> bool {
        !self.editing() || self.run.stage.holds_key(press, input)
    }

    fn key(&mut self, press: KeyPress, input: &mut Input) -> Option<String> {
        let KeyPress {
            key,
            pressed,
            repeat,
        } = press;
        if cfg!(feature = "editor") && key == EDITOR_KEY {
            let toggle = KeyPress {
                key: KeyCode::KeyE,
                ..press
            };
            self.run.stage.key(toggle, input);
            return self.status();
        }
        if self.editing() {
            self.run.stage.key(press, input);
            return self.status();
        }
        if pressed && !repeat {
            self.begin(self.run.state.actions.of_key(key));
        }
        None
    }

    fn left_button(&mut self, pressed: bool, cursor: Option<(f64, f64)>) -> bool {
        self.run.stage.left_button(pressed, cursor)
    }

    fn cursor_moved(&mut self, cursor: (f64, f64), turn: Option<(f32, f32)>) {
        self.run.stage.cursor_moved(cursor, turn);
    }

    fn scroll(&mut self, lines: f32) {
        self.run.stage.scroll(lines);
    }

    fn files_changed(&mut self, files: FileSet, ready: ReadyChanges) {
        self.run.stage.files_changed(files, ready);
    }

    fn reload_shader(&mut self) -> Result<(), String> {
        self.run.stage.reload_shader()
    }

    fn reload_mesh(&mut self) -> Option<Result<Option<String>, String>> {
        self.run.stage.reload_mesh()
    }

    fn reload_texture(&mut self) -> Option<Result<bool, String>> {
        self.run.stage.reload_texture()
    }

    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        self.run.stage.take_measurements()
    }
}
