//! A game as the program of the window (`app::App`). The module's own program does the
//! drawing, the reloading and the editing; the game takes the steps, the keys and the UI.
//!
//! Esc pauses the game and lets it go on; the game shows its pause menu, or else the
//! engine's.
//!
//! A game that wants the mouse (`Tick::capture_mouse`) has it only while it is played and not
//! paused. What the mouse did since the last step is part of the input of the next one.
//!
//! With the feature `editor`, F1 opens the editor of the module, which pauses the game. In
//! it all keys are the editor's. When it has put the level back or changed it, the game starts
//! anew. The other way round, a program that is an editor plays a game when it is asked to:
//! `host`.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use winit::window::Window;

use super::Game;
use super::actions::{Moved, Players};
use super::run::Run;
use super::state::{Request, State};
use super::ui::{Choice, Ui};
use crate::app::{App, KeyPress};
use crate::gpu::{Gpu, RenderOptions};
use crate::hot_reload::{FileSet, FolderWatcher, ReadyChanges, WatchList};
use crate::input::{Binding, Input, KeyCode, MouseButton};
use crate::scene::SceneApp;
use crate::ui_layer::UiLayer;

#[cfg(feature = "editor")]
use super::host::Host;
#[cfg(feature = "editor")]
use crate::{
    editor_ui::stop_chip,
    log::{self, LOG, Level},
    scene::LevelMark,
};

/// What opens the editor: the module knows it as E.
const EDITOR_KEY: KeyCode = KeyCode::F1;
/// In the title while the game is played.
const PLAYING: &str = "playing (F1 edits)";
#[cfg(feature = "editor")]
const PLAYING_IN_EDITOR: &str = "PLAY (F1 stops)";

pub(super) struct GameApp<G> {
    pub(super) run: Run<G>,
    /// The actions whose keys or buttons went down since the last step.
    begun: u32,
    /// Those that were down in the last step.
    down: u32,
    /// The movement of the captured mouse since the last step.
    moved: Moved,
    /// Whether the editor was open in the last frame.
    edited: bool,
    /// Whether the loops were silent in the last frame: in the editor and while paused.
    quiet: bool,
    /// `Program::stats_overlay`.
    pub(super) stats_overlay: bool,
    /// Of `Program::watch`.
    pub(super) watcher: Option<FolderWatcher>,
    /// The level as the open editor found it.
    #[cfg(feature = "editor")]
    found: Option<LevelMark>,
    /// The program is an editor, and the game is there only while it is played.
    #[cfg(feature = "editor")]
    pub(super) host: Option<Host<G>>,
}

impl<G: Game> GameApp<G> {
    pub(super) fn new(run: Run<G>) -> Self {
        Self {
            run,
            begun: 0,
            down: 0,
            moved: Moved::default(),
            edited: false,
            quiet: false,
            stats_overlay: true,
            watcher: None,
            #[cfg(feature = "editor")]
            found: None,
            #[cfg(feature = "editor")]
            host: None,
        }
    }

    fn editing(&self) -> bool {
        self.run.app.editing()
    }

    /// Whether the game has the window; else it is the editor's.
    pub(super) fn playing(&self) -> bool {
        #[cfg(feature = "editor")]
        if let Some(host) = &self.host {
            return host.playing;
        }
        !self.editing()
    }

    /// Begins the game anew if the editor, now closed, has changed the level.
    #[cfg(feature = "editor")]
    fn mind_the_editor(&mut self) {
        if self.host.is_some() {
            return;
        }
        if self.editing() {
            if self.found.is_none() {
                self.found = Some(self.run.app.level_mark());
            }
        } else if let Some(found) = self.found.take()
            && found != self.run.app.level_mark()
        {
            self.run.restart();
        }
    }

    /// Tells the game of saved files, or the editor's program if no game is played.
    fn hear_of_files(&mut self) {
        let watcher = self.watcher.as_mut();
        let Some(files) = watcher.and_then(|watcher| watcher.poll(Instant::now())) else {
            return;
        };
        #[cfg(feature = "editor")]
        if !self.playing() {
            if let Some(host) = &mut self.host {
                match host.source.saved() {
                    Some(Ok(text)) => self.run.app.tell(text),
                    Some(Err(why)) => self.run.app.fail(why.to_string()),
                    None => {}
                }
                return;
            }
            // The game's own panels are not seen, so what it logs is shown in the editor.
            let before = log::lock(&LOG).newest();
            self.run.files_changed(&files);
            let told = {
                let log = log::lock(&LOG);
                let line = log.worst_since(before);
                line.map(|line| (line.text.clone(), line.level == Level::Error))
            };
            if let Some((text, error)) = told {
                self.run.app.show_message(text, error);
            }
            return;
        }
        self.run.files_changed(&files);
    }

    /// The input of the next step begins with nothing.
    #[cfg(feature = "editor")]
    pub(super) fn forget_input(&mut self) {
        (self.begun, self.down) = (0, 0);
        self.moved = Moved::default();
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
        // In the pause the mouse is the player's own.
        let look = self.moved.take();
        if !self.run.state.paused {
            players[0].look = look;
        }
        players
    }
}

/// Draws what the game shows, and its pause menu or else the engine's; what the latter was
/// told.
pub(super) fn show<G: Game>(
    game: &G,
    app: &SceneApp,
    state: &State,
    root: &mut egui::Ui,
    clicked: &mut u32,
) -> Option<Choice> {
    show_in(game, Ui::new(app, state, root, clicked))
}

/// `show` with `height` points in the middle of the top left free.
#[cfg(feature = "editor")]
fn show_below<G: Game>(
    game: &G,
    app: &SceneApp,
    state: &State,
    root: &mut egui::Ui,
    clicked: &mut u32,
    height: f32,
) -> Option<Choice> {
    let mut ui = Ui::new(app, state, root, clicked);
    ui.leave_top(height);
    show_in(game, ui)
}

fn show_in<G: Game>(game: &G, mut ui: Ui) -> Option<Choice> {
    if ui.wants_crosshair() {
        ui.crosshair();
    }
    game.ui(&mut ui);
    if ui.paused() && !game.pause_menu(&mut ui) {
        return ui.default_menu();
    }
    None
}

impl<G: Game> App for GameApp<G> {
    /// Those of the module, for its editor; a game's own are not in the list.
    fn bindings(&self) -> &'static [Binding] {
        self.run.app.bindings()
    }

    fn watch_list(&self) -> WatchList {
        self.run.app.watch_list()
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        measure: bool,
    ) -> Result<(), String> {
        let app = &mut self.run.app;
        app.create_renderer(window, options, assets_dir, measure)
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        self.run.app.gpu_mut()
    }

    fn ready(&self) -> bool {
        self.run.app.ready()
    }

    fn step(&mut self, input: &Input) {
        #[cfg(feature = "editor")]
        self.mind_the_editor();
        self.hear_of_files();
        if !self.playing() {
            // Nothing in edit mode; a level without a game runs.
            return self.run.app.step(input);
        }
        let held = self.run.state.actions.held(input);
        let players = self.players(held);
        self.run.step(players);
    }

    fn update(&mut self, input: &Input, seconds: f32) {
        self.run.app.update(input, seconds);
        #[cfg(feature = "editor")]
        {
            self.mind_the_editor();
            self.play_or_stop();
        }
        let editing = !self.playing();
        if editing != self.edited {
            self.edited = editing;
            self.begun = 0;
            self.moved = Moved::default();
        }
        let quiet = editing || self.run.state.paused;
        if quiet != self.quiet {
            self.quiet = quiet;
            self.run.state.audio.pause_loops(quiet);
        }
    }

    fn ui_theme(&self) -> Option<fn(&egui::Context)> {
        // The game's own widgets have their colours, whatever the theme.
        Some(self.run.app.ui_theme().unwrap_or(|_| {}))
    }

    fn build_ui(&mut self, layer: &mut UiLayer, window: &Window, seconds: f32) -> bool {
        #[cfg(feature = "editor")]
        let changed = self.mode_changed();
        #[cfg(not(feature = "editor"))]
        let changed = false;
        if !self.playing() {
            return self.run.app.build_ui(layer, window, seconds) || changed;
        }
        #[cfg(feature = "editor")]
        let hosted = self.host.is_some();
        let Run {
            game, app, state, ..
        } = &self.run;
        let begun = &mut self.begun;
        let Some(gpu) = app.gpu() else {
            return false;
        };
        let mut choice = None;
        layer.run(window, gpu, |root| {
            #[cfg(feature = "editor")]
            if hosted {
                let chip = stop_chip(root, "Stop (F1)");
                let told = show_below(game, app, state, root, begun, chip.height);
                // The same as leaving the game by its menu.
                choice = if chip.clicked {
                    Some(Choice::Quit)
                } else {
                    told
                };
                return;
            }
            choice = show(game, app, state, root, begun);
        });
        if let Some(choice) = choice {
            self.choose(choice);
        }
        changed
    }

    fn escape(&mut self, repeat: bool) -> bool {
        // In the editor it closes the window, as in other programs, unless the editor uses it.
        if !self.playing() {
            return self.run.app.escape(repeat);
        }
        if !repeat {
            let paused = !self.run.state.paused;
            self.run.state.set_paused(paused);
        }
        true
    }

    fn wants_exit(&self) -> bool {
        // A game that ends in the editor only goes back to it (`play_or_stop`).
        #[cfg(feature = "editor")]
        if self.host.is_some() {
            return self.run.app.wants_exit();
        }
        self.run.state.quit
    }

    fn closing(&mut self) {
        self.run.state.save.write_or_report();
        self.run.app.closing();
    }

    fn stats_overlay(&self) -> bool {
        self.stats_overlay
    }

    fn ui_takes_keys(&self) -> bool {
        self.run.app.ui_takes_keys()
    }

    fn status(&self) -> Option<String> {
        if !self.playing() {
            return self.run.app.status();
        }
        #[cfg(feature = "editor")]
        if self.host.is_some() {
            return Some(PLAYING_IN_EDITOR.to_string());
        }
        cfg!(feature = "editor").then(|| PLAYING.to_string())
    }

    fn render(&mut self, ui: Option<&mut UiLayer>) {
        let followed = self.run.state.followed;
        self.run.app.follow(followed);
        self.run.app.place_camera(self.run.state.camera);
        self.run.app.set_look(self.run.state.look);
        self.run.app.render(ui);
    }

    fn after_render(&mut self, seconds: f32, cursor: Option<(f64, f64)>) {
        self.run.app.after_render(seconds, cursor);
        if let Some((eye, target)) = self.run.app.view() {
            self.run.state.audio.set_listener(eye, target - eye);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.run.app.resize(width, height);
    }

    fn holds_key(&self, press: KeyPress, input: &Input) -> bool {
        self.playing() || self.run.app.holds_key(press, input)
    }

    fn key(&mut self, press: KeyPress, input: &mut Input) -> Option<String> {
        let KeyPress {
            key,
            pressed,
            repeat,
        } = press;
        #[cfg(feature = "editor")]
        if key == EDITOR_KEY && self.host.is_some() && (self.playing() || self.editing()) {
            if pressed && !repeat {
                self.switch();
            }
            return self.status();
        }
        if cfg!(feature = "editor") && key == EDITOR_KEY {
            let toggle = KeyPress {
                key: KeyCode::KeyE,
                ..press
            };
            self.run.app.key(toggle, input);
            #[cfg(feature = "editor")]
            self.mind_the_editor();
            return self.status();
        }
        if !self.playing() {
            self.run.app.key(press, input);
            return self.status();
        }
        if pressed && !repeat {
            self.begin(self.run.state.actions.of_key(key));
        }
        None
    }

    fn button(&mut self, button: MouseButton, pressed: bool) {
        if pressed && self.playing() {
            self.begin(self.run.state.actions.of_button(button));
        }
    }

    fn captures_mouse(&self) -> bool {
        let state = &self.run.state;
        state.captures_mouse && self.playing() && !state.paused && !state.quit
    }

    fn mouse_moved(&mut self, x: f64, y: f64) {
        self.moved.add(x, y);
    }

    fn mouse_lost(&mut self) {
        // Else the game would go on without anybody at the mouse.
        if self.playing() {
            self.run.state.set_paused(true);
        }
    }

    fn right_click(&mut self, cursor: (f64, f64)) {
        self.run.app.right_click(cursor);
    }

    fn left_button(
        &mut self,
        pressed: bool,
        cursor: Option<(f64, f64)>,
        input: &mut Input,
    ) -> bool {
        self.run.app.left_button(pressed, cursor, input)
    }

    fn cursor_moved(&mut self, cursor: (f64, f64), turn: Option<(f32, f32)>) {
        self.run.app.cursor_moved(cursor, turn);
    }

    fn scroll(&mut self, lines: f32) {
        self.run.app.scroll(lines);
    }

    fn effects_changed(&mut self) {
        self.run.app.effects_changed();
    }

    fn files_changed(&mut self, files: FileSet, ready: ReadyChanges) {
        self.run.app.files_changed(files, ready);
    }

    fn reload_shader(&mut self) -> Result<(), String> {
        self.run.app.reload_shader()
    }

    fn reload_mesh(&mut self) -> Option<Result<Option<String>, String>> {
        self.run.app.reload_mesh()
    }

    fn reload_texture(&mut self) -> Option<Result<bool, String>> {
        self.run.app.reload_texture()
    }

    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        self.run.app.take_measurements()
    }
}
