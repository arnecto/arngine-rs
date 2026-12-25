//! One side of a LAN game of the car scene without a window (`docs/PLAN_NETWORK.md`,
//! section 6): each side gives its own car the scripted input of its player and gets the
//! other's over the network.

use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use cars::car::CarSim;
use cars::car::state::{Component, StateHashes};
use cars::input_log::InputLog;
use cars::players::{PlayerInput, Players, scripted_player_input};
use engine::module::hash::Fnv1a64;
use engine::module::net::{Connection, End, Game, HostSetup, Player, Status};

use crate::car_run::{CarRun, save_log};

/// How long a side waits for the other to come.
const PATIENCE: Duration = Duration::from_secs(60);
/// While nothing can run.
const PAUSE: Duration = Duration::from_millis(1);
pub const PLAYERS: usize = 2;

/// Which side to be, and where the host is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Host { at: SocketAddr, delay: u8 },
    Join { host: SocketAddr },
}

/// See the module's description.
pub struct NetRun {
    run: CarRun,
    connection: Connection<1>,
    /// How many ticks the game has, and how many have run.
    total: u32,
    ticks: u32,
    stage: Stage,
    player: Player,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Connecting,
    Running,
    /// The last tick has run; the other side may still need something.
    Finishing,
}

/// What an `update` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    /// There is nothing to run before the other side sends more.
    Waiting,
    Ran,
    Ended(End),
}

/// What both sides must have the same: `build` is that of the program, the content that of
/// the log.
fn game(build: u64, log: &InputLog) -> Game<1> {
    Game {
        build,
        content: log.content,
        valid: |&[byte]| PlayerInput::from_byte(byte).is_some(),
    }
}

/// A hash of the program's file: only the same build is known to give the same bits.
pub fn build_hash() -> io::Result<u64> {
    let mut hasher = Fnv1a64::new();
    hasher.write(&std::fs::read(std::env::current_exe()?)?);
    Ok(hasher.finish())
}

/// What the host tells the joiner: the car of each player, then the number of ticks.
fn setup_bytes(players: &Players, total: u32) -> Vec<u8> {
    // A scene has at most `MAX_CARS` cars.
    let cars = players.cars().iter().map(|&car| car as u8);
    cars.chain(total.to_le_bytes()).collect()
}

fn read_setup(bytes: &[u8]) -> Option<(Vec<usize>, u32)> {
    let (cars, total) = bytes.split_at_checked(PLAYERS)?;
    let cars = cars.iter().map(|&car| usize::from(car)).collect();
    Some((cars, u32::from_le_bytes(total.try_into().ok()?)))
}

impl NetRun {
    /// `run` has just started, with two players, and is recorded. `total` is the number of
    /// ticks.
    pub fn new(run: CarRun, side: Side, build: u64, total: u32) -> Result<Self, String> {
        let log = run.log.as_ref().ok_or("a network game must be recorded")?;
        let game = game(build, log);
        let player = match side {
            Side::Host { .. } => Player::Host,
            Side::Join { .. } => Player::Joiner,
        };
        let connection = match side {
            Side::Host { at, delay } => {
                let setup = HostSetup {
                    delay,
                    setup: setup_bytes(&run.players, total),
                };
                Connection::host(at, game, setup, PATIENCE)
                    .map_err(|error| format!("cannot wait for a player on {at}: {error}"))?
            }
            Side::Join { host } => Connection::join(host, game, PATIENCE)
                .map_err(|error| format!("cannot open a socket: {error}"))?,
        };
        Ok(Self {
            run,
            connection,
            total,
            ticks: 0,
            stage: Stage::Connecting,
            player,
        })
    }

    /// Takes the host's word for who drives what, once both are there.
    fn begin(&mut self) -> Result<(), String> {
        let (session, player) = (self.connection.session(), self.player);
        let run = &mut self.run;
        if player == Player::Joiner {
            let (cars, total) = read_setup(&session.setup().setup)
                .ok_or("the host sent a setup that this program does not know")?;
            if total != self.total {
                let own = self.total;
                return Err(format!("the host runs {total} ticks, this side {own}"));
            }
            run.players = Players::with_cars(&run.sim, cars).map_err(|error| error.to_string())?;
            // Nothing is in the log yet but who drives what.
            if let Some(log) = run.log.take() {
                run.record(log.scene, log.content);
            }
        }
        // Each side watches its own car, which must make no difference.
        run.sim.set_driven(run.players.cars()[player.index()]);
        if let Some(other) = session.other() {
            println!(
                "playing with {other}, {} ticks of delay",
                session.setup().delay
            );
        }
        self.stage = Stage::Running;
        Ok(())
    }

    /// Exchanges packets and runs at most one tick; never waits.
    pub fn update(&mut self) -> Result<Progress, String> {
        self.connection
            .poll()
            .map_err(|error| format!("the network failed: {error}"))?;
        if let Some((from, why)) = self.connection.session().take_refused() {
            println!("refused {from}, which has another {}", why.what());
        }
        match self.connection.session().status() {
            Status::Connecting => return Ok(Progress::Waiting),
            Status::Ended(end) => return Ok(Progress::Ended(end)),
            Status::Playing => {}
        }
        if self.stage == Stage::Connecting {
            self.begin()?;
        }
        if self.stage == Stage::Finishing {
            return Ok(Progress::Waiting);
        }
        let session = self.connection.session();
        if self.ticks == self.total {
            session.finish(self.run.sample_now().hashes.total());
            self.stage = Stage::Finishing;
            return Ok(Progress::Waiting);
        }
        if let Some(tick) = session.wants_input() {
            let input = scripted_player_input(self.player.index(), tick.into());
            session.add_input([input.to_byte()]);
        }
        let Some(tick) = session.next_tick() else {
            return Ok(Progress::Waiting);
        };
        // The session lets only bytes through that are inputs.
        let inputs = tick
            .inputs
            .map(|[byte]| PlayerInput::from_byte(byte).unwrap_or_default());
        self.run.step(&inputs);
        self.ticks = tick.number + 1;
        if let Some(sample) = self.run.log.as_ref().and_then(|log| log.sample(self.ticks)) {
            session.report(sample.hashes.total());
        }
        Ok(Progress::Ran)
    }

    /// Plays to the end. If the two simulations differ, the log of the game is written to
    /// `log_path`, or else to `desync-host.json` or `desync-joiner.json` in the current
    /// folder.
    pub fn play(mut self, log_path: Option<&Path>) -> Result<CarRun, String> {
        if let Ok(address) = self.connection.address()
            && self.player == Player::Host
        {
            println!("waiting for the other player on {address}");
        }
        let end = loop {
            match self.update()? {
                Progress::Ran => {}
                Progress::Waiting => std::thread::sleep(PAUSE),
                Progress::Ended(end) => break end,
            }
        };
        match end {
            End::Finished => Ok(self.run),
            End::Desync { ticks } => Err(self.explain(ticks, log_path)),
            _ => Err(end.to_string()),
        }
    }

    /// Writes the log and says what there is to compare after a difference.
    fn explain(&self, ticks: u32, log_path: Option<&Path>) -> String {
        let mut text = End::Desync { ticks }.to_string();
        let Some(log) = &self.run.log else {
            return text;
        };
        if let Some(sample) = log.sample(ticks) {
            let state = state_lines(&self.run.sim, &sample.hashes);
            text += &format!(
                "\nthe state here after {ticks} ticks, to compare with the other's:\n{state}"
            );
        }
        let side = match self.player {
            Player::Host => "desync-host.json",
            Player::Joiner => "desync-joiner.json",
        };
        let path = log_path.unwrap_or(Path::new(side));
        match save_log(log, path) {
            Ok(()) => {
                text += &format!(
                    "\nrun it again on both computers: --car --headless-hash --replay {}",
                    path.display()
                );
            }
            Err(error) => text += &format!("\n{error}"),
        }
        text
    }
}

/// The hash of every component of every car, one line per car.
fn state_lines(sim: &CarSim, state: &StateHashes) -> String {
    let lines = state.cars.iter().enumerate().map(|(car, hashes)| {
        let parts = Component::ALL.iter().zip(hashes);
        let parts: Vec<String> = parts
            .map(|(part, hash)| format!("{} {hash:016x}", part.name()))
            .collect();
        format!("  {}: {}", sim.car_name(car), parts.join(", "))
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, UdpSocket};
    use std::time::Instant;

    use super::*;
    use crate::car_run::tests::{scene, started};
    use engine::module::random::XorShift64Star;

    const TICKS: u32 = 400;
    const HERE: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

    fn side(side: Side) -> NetRun {
        let sim = started();
        let players = Players::of(&sim, PLAYERS).expect("two cars");
        let mut run = CarRun::new(sim, players);
        run.record(scene(), 5);
        NetRun::new(run, side, 6, TICKS).expect("a socket")
    }

    fn host() -> (NetRun, SocketAddr) {
        let host = side(Side::Host { at: HERE, delay: 3 });
        let at = host.connection.address().expect("bound");
        (host, at)
    }

    /// Both to their end, with `between` called in every round.
    fn play(sides: &mut [NetRun; 2], mut between: impl FnMut()) -> [End; 2] {
        let start = Instant::now();
        loop {
            between();
            let done = sides
                .each_mut()
                .map(|side| side.update().expect("no error"));
            if let [Progress::Ended(a), Progress::Ended(b)] = done {
                return [a, b];
            }
            if done == [Progress::Waiting, Progress::Waiting] {
                std::thread::sleep(PAUSE);
            }
            assert!(start.elapsed() < Duration::from_secs(300), "it never ends");
        }
    }

    fn alone() -> CarRun {
        let sim = started();
        let players = Players::of(&sim, PLAYERS).expect("two cars");
        let mut run = CarRun::new(sim, players);
        run.record(scene(), 5);
        run.run_script(TICKS.into());
        run.sample_now();
        run
    }

    /// Stands between the two sides, which take it for each other. It loses a quarter of the
    /// packets, repeats some and holds others back, so that later ones overtake them.
    struct Relay {
        socket: UdpSocket,
        host: SocketAddr,
        joiner: Option<SocketAddr>,
        rng: XorShift64Star,
        round: u64,
        /// The round to send it in, where to, and the bytes.
        held: Vec<(u64, SocketAddr, Vec<u8>)>,
        lost: u32,
        late: u32,
    }

    impl Relay {
        fn new(host: SocketAddr) -> Self {
            let socket = UdpSocket::bind(HERE).expect("a socket");
            socket.set_nonblocking(true).expect("non-blocking");
            Self {
                socket,
                host,
                joiner: None,
                rng: XorShift64Star::new(12345),
                round: 0,
                held: Vec::new(),
                lost: 0,
                late: 0,
            }
        }

        fn pass(&mut self) {
            self.round += 1;
            let mut buffer = [0; 1000];
            // Errors are those of sides that have left.
            while let Ok((length, from)) = self.socket.recv_from(&mut buffer) {
                let to = if from == self.host {
                    self.joiner.expect("it spoke first")
                } else {
                    self.joiner = Some(from);
                    self.host
                };
                if self.rng.next_f32() < 0.25 {
                    self.lost += 1;
                    continue;
                }
                let copies = if self.rng.next_f32() < 0.1 { 2 } else { 1 };
                for _ in 0..copies {
                    let hold = self.rng.next_u64() % 5;
                    let packet = (self.round + hold, to, buffer[..length].to_vec());
                    self.held.push(packet);
                }
            }
            let (due, held): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
                .into_iter()
                .partition(|packet| packet.0 <= self.round);
            self.late += held.len() as u32;
            self.held = held;
            for (_, to, bytes) in due {
                self.socket.send_to(&bytes, to).expect("sent");
            }
        }
    }

    #[test]
    fn both_sides_end_as_one_process_with_both_scripts() {
        let alone = alone();
        assert!(alone.sim.cars().all(|car| car.damage_version() > 0));
        let (host, at) = host();
        let mut sides = [host, side(Side::Join { host: at })];
        assert_eq!(play(&mut sides, || ()), [End::Finished; 2]);
        // Each saw its own car.
        let driven = sides.each_ref().map(|side| side.run.sim.driven_index());
        assert_eq!(driven, [0, 1]);
        for side in &sides {
            assert_eq!(side.run.sim.state_hash(), alone.sim.state_hash());
            assert_eq!(side.run.log, alone.log);
        }
    }

    #[test]
    fn lost_and_overtaken_packets_do_not_change_the_end() {
        let alone = alone();
        let (host, at) = host();
        let mut relay = Relay::new(at);
        let through = relay.socket.local_addr().expect("bound");
        let mut sides = [host, side(Side::Join { host: through })];
        assert_eq!(play(&mut sides, || relay.pass()), [End::Finished; 2]);
        assert!(relay.lost > 100 && relay.late > 100);
        for side in &sides {
            assert_eq!(side.run.sim.state_hash(), alone.sim.state_hash());
            assert_eq!(side.run.log, alone.log);
        }
    }

    #[test]
    fn a_difference_stops_both_and_the_log_shows_it() {
        let (host, at) = host();
        let mut sides = [host, side(Side::Join { host: at })];
        // The joiner's first car is a millimetre per second faster.
        let sim = &mut sides[1].run.sim;
        let (velocity, _) = sim.car_velocity();
        sim.launch(velocity + velocity.normalize() * 0.001);
        assert_eq!(play(&mut sides, || ()), [End::Desync { ticks: 30 }; 2]);
        assert!(sides.iter().all(|side| side.ticks < 40));

        let dir = std::env::temp_dir().join(format!("arngine-desync-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let path = dir.join("joiner.json");
        let text = sides[1].explain(30, Some(&path));
        assert!(text.contains("differ after 30 ticks"), "{text}");
        assert!(text.contains("crossover 1: motion "), "{text}");
        let log = InputLog::load(&path).expect("written");
        std::fs::remove_dir_all(&dir).expect("removed");
        let result = crate::car_run::replay(&mut started(), &log, u64::MAX).expect("its cars");
        assert_eq!(result.first.map(|first| first.ticks), Some(30));
    }

    /// What `--players 2`, `--net-host` and `--net-join` print for this scene after 1,000
    /// ticks. Recorded on Windows on 2026-12-25.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_two_scripts_keep_their_recorded_hash() {
        let sim = started();
        let players = Players::of(&sim, PLAYERS).expect("two cars");
        let mut run = CarRun::new(sim, players);
        run.run_script(1000);
        assert_eq!(run.sim.state_hash(), 0xff9c_1774_1d98_faaa);
    }

    #[test]
    fn a_setup_is_read_back_or_refused() {
        let sim = started();
        let players = Players::with_cars(&sim, vec![1, 0]).expect("two cars");
        let bytes = setup_bytes(&players, 70_000);
        assert_eq!(read_setup(&bytes), Some((vec![1, 0], 70_000)));
        for length in 0..bytes.len() {
            assert_eq!(read_setup(&bytes[..length]), None);
        }
        assert_eq!(read_setup(&[0; 7]), None);
    }
}
