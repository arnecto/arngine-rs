//! A LAN game in the window (`docs/PLAN_NETWORK.md`, step 5): the program of the car scene
//! whose steps wait for the inputs of both players. Each side drives and watches its own car.
//!
//! Only a tick with the inputs of both changes the scene (`net_run`), so whatever this side
//! does by itself cannot make the two differ: the camera, the sound and the menu are local.
//! The menu (Esc) is no pause: the game goes on, and this side's player lets go of
//! everything. A real pause would have to stop the other player as well.
//!
//! Of the keys only those named here do anything. The editor, Tab, Enter, Backspace and the
//! launch keys would change the scene outside the ticks, so they never reach it; nor does a
//! changed car data file.

use std::any::Any;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cars::car_module::car_input;
use cars::players::{PlayerInput, SceneTrack, Track, scripted_player_input};
use cars::vehicle::CarInput;
use egui::{Align2, Area, Button, Color32, Frame, Id, Label, Margin, Order, RichText, vec2};
use engine::module::app::{App, KeyPress, RunReport};
use engine::module::gpu::{Gpu, RenderOptions};
use engine::module::hot_reload::WatchList;
use engine::module::input::{Binding, Input, KeyCode};
use engine::module::log;
use engine::module::net::{End, Player};
use engine::module::time::DT;
use engine::module::ui_layer::UiLayer;
use winit::window::Window;

use crate::car_run::save_log;
use crate::net_run::{EXPLAIN_WAIT, NetRun, Progress, Side};

/// The port of a game whose address names none.
pub const DEFAULT_PORT: u16 = 47000;
/// A wait for the other player is not shown before it has lasted this long.
const SHORT_WAIT: Duration = Duration::from_millis(300);
/// After this long without an answer the joiner is told what may be wrong.
const PATIENT: Duration = Duration::from_secs(5);
const HINT_FOR: Duration = Duration::from_secs(3);

/// How the user wants the game.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The players' scripted input in place of the keys.
    pub scripted: bool,
    /// The game has a fixed number of ticks: the window closes by itself at its end.
    pub fixed: bool,
    /// Where to write the input log when the window closes.
    pub record: Option<PathBuf>,
}

/// What came of a game, as `RunReport::measurements`.
pub struct NetReport {
    /// What the program on the scene measured.
    measurements: Option<Box<dyn Any>>,
    /// An error if the game broke off.
    pub outcome: Result<(), String>,
    pub ticks: u32,
    /// `CarSim::state_hash` of the last state.
    pub hash: u64,
}

impl NetReport {
    /// Takes the report of a LAN game out of that of the window, which keeps the
    /// measurements of the scene.
    pub fn take(report: &mut RunReport) -> Option<Self> {
        let mut net = *report.measurements.take()?.downcast::<Self>().ok()?;
        report.measurements = net.measurements.take();
        Some(net)
    }
}

/// The game is over.
struct Over {
    title: &'static str,
    lines: Vec<String>,
    outcome: Result<(), String>,
    /// The states differ. The other side is still to say what of them, for which the window
    /// stays a little.
    desync: bool,
    parts: bool,
    since: Instant,
}

impl Over {
    fn new(title: &'static str, lines: Vec<String>, outcome: Result<(), String>) -> Self {
        Self {
            title,
            lines,
            outcome,
            desync: false,
            parts: false,
            since: Instant::now(),
        }
    }
}

/// What gives this side's player its input.
struct Hands {
    scripted: bool,
    /// The menu is open: the player lets go of everything.
    menu: bool,
    /// The host wants to restart, with the next input.
    restart: bool,
}

impl Hands {
    /// What the player does in `tick`, with `held` on the keyboard.
    fn input(&mut self, player: Player, held: &Input, tick: u32) -> PlayerInput {
        let restart = std::mem::take(&mut self.restart);
        if self.scripted {
            return scripted_player_input(player.index(), tick.into());
        }
        let car = if self.menu {
            CarInput::default()
        } else {
            car_input(held)
        };
        PlayerInput { car, restart }
    }
}

/// See the module's description.
pub struct NetApp {
    net: NetRun<SceneTrack>,
    side: Side,
    options: Options,
    /// Whether the other player is there.
    playing: bool,
    over: Option<Over>,
    /// When this side began, and when the last tick ran.
    began: Instant,
    ran: Instant,
    hands: Hands,
    /// A line that is shown until then.
    hint: Option<(&'static str, Instant)>,
    /// This computer in the local network, as far as it can be told.
    own_ip: Option<IpAddr>,
    leaving: bool,
    status: &'static str,
}

impl NetApp {
    pub fn new(net: NetRun<SceneTrack>, side: Side, options: Options) -> Self {
        let now = Instant::now();
        let hands = Hands {
            scripted: options.scripted,
            menu: false,
            restart: false,
        };
        // Asked for only if it is shown: Windows may ask about the firewall for a socket that
        // is not of this computer alone.
        let own_ip = match side {
            Side::Host { at, .. } if at.ip().is_unspecified() => own_ip(),
            _ => None,
        };
        let mut app = Self {
            net,
            side,
            options,
            hands,
            playing: false,
            over: None,
            began: now,
            ran: now,
            hint: None,
            own_ip,
            leaving: false,
            status: "",
        };
        app.status = app.status_now();
        app
    }

    fn inner(&mut self) -> &mut dyn App {
        self.net.run.sim.app_mut()
    }

    fn end(&mut self, end: End) {
        if self.over.is_some() {
            return;
        }
        let failed = Err(end.to_string());
        let over = |title, lines: &[&str], outcome| {
            let lines = lines.iter().map(|line| line.to_string()).collect();
            Over::new(title, lines, outcome)
        };
        let same =
            "Both computers need the same slice.exe and the same files: copy the whole folder.";
        let over = match end {
            End::Finished => over("The game is finished", &[], Ok(())),
            End::Quit => over("You left the game", &[], Ok(())),
            // Of a game of a fixed length it is a failure.
            End::OtherQuit if !self.options.fixed => over("The other player left", &[], Ok(())),
            End::OtherQuit => over("The other player left", &[], failed),
            End::NoAnswer => over("Nobody answered", &[], failed),
            End::Refused(why) => {
                let line = format!("The host has another {}.", why.what());
                over(
                    "The host does not play with this side",
                    &[&line, same],
                    failed,
                )
            }
            End::Lost => over(
                "The other player is lost",
                &["Nothing was heard from the other computer for 5 seconds."],
                failed,
            ),
            End::Desync { ticks } => {
                let seconds = ticks as f32 * DT;
                let line = format!("They differ after tick {ticks} ({seconds:.1} s).");
                let saved = self.net.save_after_desync(self.options.record.as_deref());
                let mut over = over("The two games are no longer the same", &[&line], failed);
                over.lines.push(format!("To look into it, {saved}"));
                over.desync = true;
                over
            }
        };
        self.finish(over);
    }

    /// Something other than the game failed.
    fn fail(&mut self, error: String) {
        if self.over.is_none() {
            self.net.leave();
            let lines = vec![error.clone()];
            self.finish(Over::new("The network game broke off", lines, Err(error)));
        }
    }

    fn finish(&mut self, over: Over) {
        let ticks = self.net.ticks();
        log::info(
            "net",
            format_args!("{} after {ticks} ticks", over.title.to_lowercase()),
        );
        for line in &over.lines {
            log::info("net", line);
        }
        self.hands.menu = false;
        self.over = Some(over);
    }

    /// Adds what differs to the text once the other side has said it.
    fn name_parts(&mut self) {
        if let Some(over) = &mut self.over
            && over.desync
            && !over.parts
            && let Some(parts) = self.net.differences()
        {
            over.parts = true;
            for part in &parts {
                log::info("net", format_args!("different: {part}"));
            }
            let at = 1.min(over.lines.len());
            over.lines.splice(at..at, parts);
        }
    }

    /// Exchanges packets without running a tick: in every frame, also while no step is due,
    /// so that an input goes out in the frame it was given in.
    fn poll(&mut self) {
        match self.net.poll() {
            Ok(None) => {}
            Ok(Some(end)) => self.end(end),
            Err(error) => self.fail(error),
        }
        self.name_parts();
        self.note_start();
    }

    fn note_start(&mut self) {
        if !self.playing && self.over.is_none() && self.net.is_on() {
            self.playing = true;
            self.ran = Instant::now();
        }
    }

    /// For how long the other player has been waited for, if it is worth showing.
    fn waiting(&self) -> Option<Duration> {
        let waited = self.ran.elapsed();
        (self.playing && self.over.is_none() && waited > SHORT_WAIT).then_some(waited)
    }

    fn status_now(&self) -> &'static str {
        let states = match self.side.player() {
            Player::Host => [
                "LAN host: over",
                "LAN host: waiting for the other player to join",
                "LAN host: waiting for the other player",
                "LAN host: playing",
            ],
            Player::Joiner => [
                "LAN guest: over",
                "LAN guest: looking for the host",
                "LAN guest: waiting for the other player",
                "LAN guest: playing",
            ],
        };
        states[if self.over.is_some() {
            0
        } else if !self.playing {
            1
        } else if self.waiting().is_some() {
            2
        } else {
            3
        }]
    }

    /// What is in the middle of the window, if anything: a title and lines.
    fn notice(&self) -> Option<(String, Vec<String>)> {
        if let Some(over) = &self.over {
            let mut lines = over.lines.clone();
            lines.push("Esc closes the window.".to_string());
            return Some((over.title.to_string(), lines));
        }
        if !self.playing {
            let mut lines = match self.side {
                Side::Host { at, .. } => self.invitation(self.net.address().unwrap_or(at)),
                Side::Join { host } => search(host, self.began.elapsed()),
            };
            lines.extend(self.net.refused().map(|refused| format!("{refused}.")));
            lines.push("Esc closes the window.".to_string());
            let title = match self.side {
                Side::Host { .. } => "Waiting for the other player",
                Side::Join { .. } => "Looking for the host",
            };
            return Some((title.to_string(), lines));
        }
        let waited = self.waiting()?;
        Some((
            "Waiting for the other player".to_string(),
            vec![format!("{:.1} s", waited.as_secs_f32())],
        ))
    }

    /// What the host has to tell the other player.
    fn invitation(&self, at: SocketAddr) -> Vec<String> {
        let port = match at.port() {
            DEFAULT_PORT => String::new(),
            port => format!(":{port}"),
        };
        let ip = if at.ip().is_unspecified() {
            self.own_ip
        } else {
            Some(at.ip())
        };
        let ip = ip.map_or("<address of this computer>".to_string(), |ip| {
            ip.to_string()
        });
        let mut lines = vec![
            "On the other computer start".to_string(),
            format!("slice.exe --net-join {ip}{port}"),
        ];
        if at.ip().is_loopback() {
            lines[0] = "Only this computer can join; start".to_string();
        } else {
            lines.push(format!(
                "If Windows asks about the firewall, allow the kind of network you are in (UDP port {}).",
                at.port()
            ));
        }
        lines
    }

    /// The line in the corner while playing.
    fn corner(&mut self) -> String {
        let car = self.net.run.players.cars()[self.net.player().index()];
        let car = self.net.run.sim.view().car_name(car);
        let who = match self.net.player() {
            Player::Host => "host",
            Player::Joiner => "guest",
        };
        let session = self.net.session();
        let delay = session.setup().delay;
        let ms = f32::from(delay) * DT * 1000.0;
        let trip = session.round_trip().map_or("-".to_string(), |trip| {
            format!("{:.0} ms", trip.as_secs_f32() * 1000.0)
        });
        format!("{car} ({who})   delay {delay} ticks, {ms:.0} ms   round trip {trip}")
    }
}

/// What the joiner is shown after `waited`.
fn search(host: SocketAddr, waited: Duration) -> Vec<String> {
    let mut lines = vec![format!("Asking {host} for {} s", waited.as_secs())];
    if waited > PATIENT {
        lines.extend([
            "No answer yet. Is the game started there (--net-host)?".to_string(),
            "Are both computers in the same network?".to_string(),
            format!(
                "Does the firewall there let slice.exe in (UDP port {})?",
                host.port()
            ),
        ]);
    }
    lines
}

/// The address of this computer in the network that leads out of it; `None` without one.
/// Nothing is sent: a UDP socket that is connected only looks up the way. The address is one
/// kept for documentation, which nobody has.
fn own_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// What the menu was told.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Continue,
    Restart,
    Leave,
}

const TEXT: Color32 = Color32::from_rgb(0xf0, 0xf1, 0xf3);
const TITLE_SIZE: f32 = 26.0;
const TEXT_SIZE: f32 = 16.0;
const SMALL_SIZE: f32 = 13.0;
const EDGE: f32 = 10.0;

/// A panel as large as what `content` puts into it.
fn panel(root: &egui::Ui, name: &str, anchor: Align2, content: impl FnOnce(&mut egui::Ui)) {
    let inwards = vec2(-anchor.x().to_sign(), -anchor.y().to_sign()) * EDGE;
    let width = root.ctx().content_rect().width() - 4.0 * EDGE;
    Area::new(Id::unique(name))
        .order(Order::Middle)
        .anchor(anchor, inwards)
        .fade_in(false)
        .show(root.ctx(), |ui| {
            Frame::NONE
                .fill(Color32::from_black_alpha(190))
                .corner_radius(6)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width(width);
                    content(ui);
                });
        });
}

fn line(ui: &mut egui::Ui, text: &str, size: f32) {
    let text = RichText::new(text).size(size).color(TEXT);
    ui.add(Label::new(text).selectable(false).wrap());
}

impl App for NetApp {
    fn bindings(&self) -> &'static [Binding] {
        self.net.run.sim.app().bindings()
    }

    /// Shaders and effects are looks. The car data is part of the game, which both have to
    /// have the same, so no change of it is taken over.
    fn watch_list(&self) -> WatchList {
        WatchList {
            files: Vec::new(),
            ..self.net.run.sim.app().watch_list()
        }
    }

    fn create_renderer(
        &mut self,
        window: Arc<Window>,
        options: RenderOptions,
        assets_dir: Option<PathBuf>,
        measure: bool,
    ) -> Result<(), String> {
        self.inner()
            .create_renderer(window, options, assets_dir, measure)
    }

    fn gpu_mut(&mut self) -> Option<&mut Gpu> {
        self.inner().gpu_mut()
    }

    fn ready(&self) -> bool {
        self.net.run.sim.app().ready()
    }

    fn step(&mut self, input: &Input) {
        self.try_step(input);
    }

    /// Runs the next tick if the inputs of both are there.
    fn try_step(&mut self, input: &Input) -> bool {
        if self.over.is_some() {
            return false;
        }
        let (hands, player) = (&mut self.hands, self.net.player());
        let result = self.net.update(|tick| hands.input(player, input, tick));
        self.note_start();
        match result {
            Ok(Progress::Ran) => {
                self.ran = Instant::now();
                return true;
            }
            Ok(Progress::Waiting) => {}
            Ok(Progress::Ended(end)) => self.end(end),
            Err(error) => self.fail(error),
        }
        false
    }

    fn update(&mut self, input: &Input, seconds: f32) {
        self.poll();
        self.inner().update(input, seconds);
    }

    fn ui_theme(&self) -> Option<fn(&egui::Context)> {
        Some(|_| {})
    }

    fn build_ui(&mut self, layer: &mut UiLayer, window: &Window, _seconds: f32) -> bool {
        let notice = self.notice();
        let corner = (self.playing && self.over.is_none()).then(|| self.corner());
        let hint = self.hint.filter(|(_, until)| Instant::now() < *until);
        let (menu, host) = (self.hands.menu, self.net.player() == Player::Host);
        let mut choice = None;
        if let Some(gpu) = self.gpu_mut() {
            layer.run(window, gpu, |root| {
                if let Some(text) = &corner {
                    panel(root, "net corner", Align2::LEFT_TOP, |ui| {
                        line(ui, text, SMALL_SIZE);
                    });
                }
                if let Some((text, _)) = hint {
                    panel(root, "net hint", Align2::CENTER_BOTTOM, |ui| {
                        line(ui, text, TEXT_SIZE);
                    });
                }
                if menu {
                    panel(root, "net menu", Align2::CENTER_CENTER, |ui| {
                        choice = show_menu(ui, host).or(choice);
                    });
                }
                if let Some((title, lines)) = &notice {
                    // The menu keeps the middle.
                    let anchor = if menu {
                        Align2::CENTER_TOP
                    } else {
                        Align2::CENTER_CENTER
                    };
                    panel(root, "net notice", anchor, |ui| {
                        line(ui, title, TITLE_SIZE);
                        for text in lines {
                            line(ui, text, TEXT_SIZE);
                        }
                    });
                }
            });
        }
        match choice {
            Some(Choice::Continue) => self.hands.menu = false,
            Some(Choice::Restart) => {
                self.hands.menu = false;
                self.hands.restart = true;
            }
            Some(Choice::Leave) => self.leaving = true,
            None => {}
        }
        let status = self.status_now();
        std::mem::replace(&mut self.status, status) != status
    }

    /// Esc opens and closes the menu while the game is on; else it closes the window.
    fn escape(&mut self, repeat: bool) -> bool {
        if !self.playing || self.over.is_some() {
            return false;
        }
        if !repeat {
            self.hands.menu = !self.hands.menu;
        }
        true
    }

    fn wants_exit(&self) -> bool {
        let told = |over: &Over| !over.desync || over.since.elapsed() > EXPLAIN_WAIT;
        self.leaving || (self.options.fixed && self.over.as_ref().is_some_and(told))
    }

    fn closing(&mut self) {
        self.net.leave();
        // After a difference it is written already.
        let desync = self.over.as_ref().is_some_and(|over| over.desync);
        if let Some(path) = self.options.record.as_ref().filter(|_| !desync) {
            self.net.run.sample_now();
            if let Some(log) = &self.net.run.log
                && let Err(error) = save_log(log, path)
            {
                log::error("net", error);
            }
        }
    }

    fn status(&self) -> Option<String> {
        Some(self.status.to_string())
    }

    fn render(&mut self, ui: Option<&mut UiLayer>) {
        self.inner().render(ui);
    }

    fn after_render(&mut self, seconds: f32, cursor: Option<(f64, f64)>) {
        self.inner().after_render(seconds, cursor);
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.inner().resize(width, height);
    }

    fn key(&mut self, press: KeyPress, input: &mut Input) -> Option<String> {
        if !press.pressed || press.repeat {
            return None;
        }
        match press.key {
            // The chase view and the sound: local, and no part of the run.
            KeyCode::KeyC | KeyCode::KeyM => {
                self.inner().key(press, input);
            }
            KeyCode::KeyR if self.playing && self.over.is_none() => match self.net.player() {
                Player::Host => self.hands.restart = true,
                Player::Joiner => {
                    let until = Instant::now() + HINT_FOR;
                    self.hint = Some(("Only the host can restart.", until));
                }
            },
            _ => {}
        }
        None
    }

    fn cursor_moved(&mut self, cursor: (f64, f64), turn: Option<(f32, f32)>) {
        self.inner().cursor_moved(cursor, turn);
    }

    fn scroll(&mut self, lines: f32) {
        self.inner().scroll(lines);
    }

    fn effects_changed(&mut self) {
        self.inner().effects_changed();
    }

    fn reload_shader(&mut self) -> Result<(), String> {
        self.inner().reload_shader()
    }

    fn take_measurements(&mut self) -> Option<Box<dyn Any>> {
        let outcome = match &self.over {
            Some(over) => over.outcome.clone(),
            None if self.options.fixed => Err("the window was closed before the end".to_string()),
            None => Ok(()),
        };
        Some(Box::new(NetReport {
            measurements: self.inner().take_measurements(),
            outcome,
            ticks: self.net.ticks(),
            hash: self.net.run.sim.view().state_hash(),
        }))
    }
}

/// Draws the menu; what was clicked.
fn show_menu(ui: &mut egui::Ui, host: bool) -> Option<Choice> {
    let mut choice = None;
    line(ui, "Menu", TITLE_SIZE);
    line(ui, "The game goes on; your car is not driven.", TEXT_SIZE);
    let mut button = |ui: &mut egui::Ui, text: &str, told| {
        let text = RichText::new(text).size(TEXT_SIZE);
        if ui.add(Button::new(text)).clicked() {
            choice = Some(told);
        }
    };
    button(ui, "Continue (Esc)", Choice::Continue);
    if host {
        button(ui, "Restart for both (R)", Choice::Restart);
    }
    button(ui, "Leave the game", Choice::Leave);
    line(
        ui,
        "W/S throttle and brake, A/D steer, Space handbrake, C chase view, M sound, F3 statistics",
        SMALL_SIZE,
    );
    choice
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::car_run::CarRun;
    use crate::car_run::tests::{scene, started};
    use crate::net_run::{ENDLESS, PATIENCE, PLAYERS};
    use cars::car_type::CarType;
    use cars::game::Cars;
    use cars::input_log::content_with_models;
    use cars::players::Players;
    use engine::module::assets::Folders;
    use engine::module::scene::SceneApp;

    const HERE: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

    /// `test-two-head-on` in the engine's scene, without a window.
    fn track() -> SceneTrack {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        track_of(&root.join("scenes/test-two-head-on.json"))
    }

    fn track_of(path: &Path) -> SceneTrack {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let folders = Folders {
            editor_settings: None,
            ..Folders::beside(root.join("assets"))
        };
        let cars = Cars::new().with_type(CarType::default());
        let cars = cars.module(folders.assets.clone());
        let app = SceneApp::open(&folders, vec![Box::new(cars)], Some(path)).expect("opens");
        SceneTrack::new(app).expect("with cars")
    }

    fn side(side: Side, total: u32, scripted: bool) -> NetApp {
        let track = track();
        let players = Players::of(track.view(), PLAYERS).expect("two cars");
        let mut run = CarRun::new(track, players);
        run.record(scene(), 5);
        let net = NetRun::new(run, side, 6, total, PATIENCE).expect("a socket");
        let options = Options {
            scripted,
            fixed: total != ENDLESS,
            record: None,
        };
        NetApp::new(net, side, options)
    }

    fn pair(total: u32, scripted: bool) -> [NetApp; 2] {
        let host = side(Side::Host { at: HERE, delay: 2 }, total, scripted);
        let at = host.net.address().expect("bound");
        [host, side(Side::Join { host: at }, total, scripted)]
    }

    /// Frames of both windows with one step due in each, until `done`.
    fn frames(
        apps: &mut [NetApp; 2],
        held: &[Input; 2],
        mut done: impl FnMut(&[NetApp; 2]) -> bool,
    ) {
        let start = Instant::now();
        while !done(apps) {
            let mut ran = false;
            for (app, held) in apps.iter_mut().zip(held) {
                ran |= app.try_step(held);
                app.update(held, DT);
            }
            if !ran {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(start.elapsed() < Duration::from_secs(120), "it never ends");
        }
    }

    fn no_keys(apps: &[NetApp; 2]) -> [Input; 2] {
        apps.each_ref().map(|app| Input::new(app.bindings()))
    }

    fn press(app: &mut NetApp, key: KeyCode) {
        let press = KeyPress {
            key,
            pressed: true,
            repeat: false,
        };
        app.key(press, &mut Input::default());
    }

    fn hashes(apps: &[NetApp; 2]) -> [u64; 2] {
        apps.each_ref()
            .map(|app| app.net.run.sim.view().state_hash())
    }

    fn ran(ticks: u32) -> impl FnMut(&[NetApp; 2]) -> bool {
        move |apps| apps.iter().all(|app| app.net.ticks() >= ticks)
    }

    /// The scene of the window gives the run of the cars alone, whichever car it shows.
    #[test]
    fn two_windows_end_as_one_process_with_both_scripts() {
        const TICKS: u32 = 400;
        let mut apps = pair(TICKS, true);
        let none = no_keys(&apps);
        frames(&mut apps, &none, |apps| apps.iter().all(App::wants_exit));
        let sim = started();
        let players = Players::of(&sim, PLAYERS).expect("two cars");
        let mut alone = CarRun::new(sim, players);
        alone.record(scene(), 5);
        alone.run_script(TICKS.into());
        alone.sample_now();
        assert_eq!(hashes(&apps), [alone.sim.state_hash(); 2]);
        let driven = apps
            .each_ref()
            .map(|app| app.net.run.sim.view().driven_index());
        assert_eq!(driven, [0, 1]);
        for app in &mut apps {
            assert_eq!(app.net.run.log, alone.log);
            assert_eq!(app.status_now().split(": ").nth(1), Some("over"));
            let mut report = RunReport {
                measurements: app.take_measurements(),
                ..RunReport::default()
            };
            let net = NetReport::take(&mut report).expect("of a network game");
            assert_eq!((net.outcome, net.ticks), (Ok(()), TICKS));
            assert_eq!(net.hash, alone.sim.state_hash());
            assert!(cars::car_module::CarMeasurements::take(&mut report).is_some());
        }
    }

    #[test]
    fn no_key_changes_the_scene_outside_the_ticks_and_only_the_host_restarts() {
        let mut apps = pair(ENDLESS, false);
        let mut held = no_keys(&apps);
        held[0].set(KeyCode::KeyW, true);
        held[1].set(KeyCode::KeyA, true);
        held[1].set(KeyCode::ArrowUp, true);
        frames(&mut apps, &held, ran(30));
        for app in &mut apps {
            for key in [
                KeyCode::KeyE,
                KeyCode::Tab,
                KeyCode::Enter,
                KeyCode::Backspace,
                KeyCode::Delete,
                KeyCode::Equal,
                KeyCode::KeyT,
                KeyCode::KeyC,
                KeyCode::KeyM,
                KeyCode::F1,
            ] {
                press(app, key);
            }
            assert!(!app.ui_takes_keys());
            assert!(app.watch_list().files.is_empty());
        }
        press(&mut apps[1], KeyCode::KeyR);
        assert!(apps[1].hint.is_some());
        let restarts = |apps: &[NetApp; 2]| {
            apps.each_ref()
                .map(|app| app.net.run.sim.app().scene().restarts())
        };
        let before = restarts(&apps);
        frames(&mut apps, &held, ran(60));
        assert_eq!(restarts(&apps), before);
        press(&mut apps[0], KeyCode::KeyR);
        frames(&mut apps, &held, ran(90));
        assert_eq!(restarts(&apps), before.map(|count| count + 1));
        // Everything is in the log: the cars alone run it again, with the restart.
        let mut log = apps[0].net.run.log.clone().expect("recorded");
        let input = |log: &cars::input_log::InputLog, player| log.input(player, 50);
        assert!(input(&log, 0).is_some_and(|input| input.car.throttle && !input.car.left));
        assert!(input(&log, 1).is_some_and(|input| input.car.throttle && input.car.left));
        log.content = 0;
        let again = crate::car_run::replay(&mut started(), &log, u64::MAX).expect("its cars");
        assert_eq!((again.compared, again.first), (3, None));
        assert!(apps.iter().all(|app| app.over.is_none()));
    }

    #[test]
    fn the_menu_lets_go_of_the_car_and_the_game_goes_on() {
        let mut apps = pair(ENDLESS, false);
        // Before the game Esc is the window's.
        assert!(!apps[0].escape(false));
        let mut held = no_keys(&apps);
        held[0].set(KeyCode::KeyW, true);
        frames(&mut apps, &held, ran(30));
        assert!(apps[0].escape(false) && apps[0].escape(true));
        let opened = apps[0].net.ticks();
        frames(&mut apps, &held, ran(opened + 30));
        let log = apps[1].net.run.log.as_ref().expect("recorded");
        let throttle = |tick: u32| log.input(0, tick as usize).map(|i| i.car.throttle);
        assert_eq!(throttle(opened - 1), Some(true));
        assert_eq!(throttle(opened + 10), Some(false));
        assert!(apps[0].escape(false));
        assert!(!apps[0].hands.menu);
        // The one leaves, the other hears of it and stays open with the news.
        apps[0].closing();
        frames(&mut apps, &held, |apps| apps[1].over.is_some());
        let (title, _) = apps[1].notice().expect("something to read");
        assert_eq!(title, "The other player left");
        assert!(!apps[1].wants_exit() && !apps[1].escape(false));
        assert!(!apps[1].try_step(&held[1]));
    }

    #[test]
    fn a_difference_is_shown_with_its_tick_and_parts() {
        let mut apps = pair(ENDLESS, false);
        for app in &mut apps {
            let name = format!("arngine-net-window-{}.json", std::process::id());
            app.options.record = Some(std::env::temp_dir().join(name));
        }
        // The joiner runs a step that nobody agreed on.
        apps[1].net.run.sim.advance(Default::default());
        let none = no_keys(&apps);
        frames(&mut apps, &none, |apps| {
            let told = |app: &NetApp| app.over.as_ref().is_some_and(|over| over.parts);
            apps.iter().all(told)
        });
        for app in &apps {
            let (title, lines) = app.notice().expect("something to read");
            assert_eq!(title, "The two games are no longer the same");
            assert!(lines[0].contains("tick 30 (0.5 s)"), "{lines:?}");
            assert!(lines[1].starts_with("sedan 1: motion"), "{lines:?}");
            assert!(lines[2].starts_with("crossover 1: motion"), "{lines:?}");
            assert!(lines[3].contains("--replay"), "{lines:?}");
            let path = app.options.record.as_ref().expect("given");
            // Both have the same path here.
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn the_scene_of_a_network_game_has_a_car_for_each_and_no_models() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let track = track_of(&root.join("scenes/lan.json"));
        assert!(Players::of(track.view(), PLAYERS).is_ok());
        assert_eq!(track.hash_of_others(), None);
        let content = content_with_models(7, track.app().scene(), Some(&root.join("assets")));
        assert_eq!(content, 7);
    }

    const CRATES: &str = r#"{ "version": 3, "sun": null, "objects": [
        { "kind": "cars.car", "number": 1, "position": [35.0, 0.845, 3.0], "rotation": [0, 1, 0, 0],
          "properties": { "type": "sedan", "driven": true, "speed_kmh": 40, "direction": "forward", "spin_dps": [0, 0, 0] } },
        { "kind": "cars.car", "number": 2, "position": [-35.0, 0.845, -3.0], "rotation": [0, 0, 0, 1],
          "properties": { "type": "sedan", "driven": false, "speed_kmh": 0, "direction": "forward", "spin_dps": [0, 0, 0] } },
        { "kind": "model", "number": 1, "position": [28.0, 0.5, 3.0], "rotation": [0, 0, 0, 1],
          "model": { "path": "models/crate.glb", "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5] },
          "properties": { "scale": 100, "collider": "box", "motion": "movable" } } ] }"#;

    /// A crate before one car: it moves the same on both sides and is compared.
    #[test]
    fn a_level_with_crates_is_compared_with_them() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let name = format!("arngine-net-crates-{}.json", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, CRATES).expect("written");
        let mut tracks = [track_of(&path), track_of(&path)];
        std::fs::remove_file(&path).expect("removed");
        let assets = root.join("assets");
        let content = |assets| content_with_models(7, tracks[0].app().scene(), assets);
        assert_ne!(content(Some(&*assets)), 7);
        assert_ne!(content(Some(&*assets)), content(None));
        let start = tracks[0].hash_of_others();
        assert!(start.is_some());
        for track in &mut tracks {
            let players = Players::of(track.view(), PLAYERS).expect("two cars");
            for tick in 0..240 {
                let inputs = [cars::players::scripted_player_input(0, tick); PLAYERS];
                players.step(track, &inputs);
            }
        }
        let ends = tracks.each_ref().map(Track::hash_of_others);
        assert_eq!(ends[0], ends[1]);
        assert_ne!(ends[0], start);
    }

    #[test]
    fn both_say_what_they_wait_for() {
        let mut host = side(Side::Host { at: HERE, delay: 2 }, ENDLESS, false);
        let port = host.net.address().expect("bound").port();
        let (title, lines) = host.notice().expect("something to read");
        assert_eq!(title, "Waiting for the other player");
        assert_eq!(lines[1], format!("slice.exe --net-join 127.0.0.1:{port}"));
        let all = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), DEFAULT_PORT);
        host.own_ip = Some(Ipv4Addr::new(10, 0, 0, 7).into());
        assert_eq!(host.invitation(all)[1], "slice.exe --net-join 10.0.0.7");
        assert!(host.invitation(all)[2].contains("firewall"));
        host.own_ip = None;
        assert!(host.invitation(all)[1].contains("<address"));
        let there = SocketAddr::new(Ipv4Addr::new(10, 0, 0, 7).into(), 5);
        assert_eq!(search(there, Duration::from_secs(1)).len(), 1);
        assert!(search(there, Duration::from_secs(9)).len() > 3);
    }
}
