//! Whole games of two sessions, over a network made up here that loses, repeats and reorders
//! packets, and over a real socket.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use super::lockstep::MAX_DELAY;
use super::packet::{GamePacket, Packet, encode};
use super::*;
use crate::hash::Fnv1a64;
use crate::random::XorShift64Star;

const HOST: SocketAddr = address(1);
const JOINER: SocketAddr = address(2);
const STRANGER: SocketAddr = address(3);
const NUMBER: u32 = 77;
const PATIENCE: Duration = Duration::from_secs(20);
const FRAME: Duration = Duration::from_millis(16);

const fn address(port: u16) -> SocketAddr {
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

const GAME: Game<1> = Game {
    build: 11,
    content: 22,
    valid: |input| input[0] < 128,
};

/// A simulation that never forgets an input, and what it shows of itself.
struct Toy {
    state: u64,
    ticks: u32,
    last: u32,
    /// The tick at which it goes wrong.
    wrong_at: Option<u32>,
}

impl Toy {
    fn new(last: u32) -> Self {
        Self {
            state: 1,
            ticks: 0,
            last,
            wrong_at: None,
        }
    }

    fn step(&mut self, inputs: [[u8; 1]; 2]) {
        let mut hash = Fnv1a64::new();
        hash.write(&self.state.to_le_bytes());
        hash.write(inputs.as_flattened());
        if self.wrong_at == Some(self.ticks) {
            hash.write(&[1]);
        }
        self.state = hash.finish();
        self.ticks += 1;
    }

    fn script(player: Player, tick: u32) -> [u8; 1] {
        [(tick * 7 + tick / 5 + player.index() as u32 * 31) as u8 & 127]
    }

    /// The run of one process that has the inputs of both.
    fn alone(delay: u32, last: u32) -> u64 {
        let mut toy = Self::new(last);
        for tick in 0..last {
            let input = |player| match tick {
                _ if tick < delay => [0],
                _ => Self::script(player, tick),
            };
            toy.step([input(Player::Host), input(Player::Joiner)]);
        }
        toy.state
    }

    /// A frame of a program: up to `most` ticks, as many as can run.
    fn frame(&mut self, session: &mut Session<1>, most: u32) {
        for _ in 0..most {
            if self.ticks == self.last {
                break;
            }
            if let Some(tick) = session.wants_input() {
                session.add_input(Self::script(session.player(), tick));
            }
            let Some(tick) = session.next_tick() else {
                break;
            };
            assert_eq!(tick.number, self.ticks);
            self.step(tick.inputs);
            if self.ticks.is_multiple_of(30) {
                session.report(self.state);
            }
        }
        if self.ticks == self.last {
            session.finish(self.state);
        }
    }
}

/// Packets on their way. Each is lost, sent twice or delayed at random, so that later ones
/// overtake it.
struct Air {
    rng: XorShift64Star,
    loss: f32,
    /// The longest way, in frames.
    way: u64,
    /// Frame of arrival, order of sending, from, to, bytes.
    flying: Vec<(u64, u64, SocketAddr, SocketAddr, Vec<u8>)>,
    sent: u64,
    /// By sender, the packets that arrived after a later one.
    overtaken: HashMap<SocketAddr, (u64, u32)>,
}

impl Air {
    fn new(seed: u64, loss: f32, way: u64) -> Self {
        Self {
            rng: XorShift64Star::new(seed),
            loss,
            way,
            flying: Vec::new(),
            sent: 0,
            overtaken: HashMap::new(),
        }
    }

    fn put(&mut self, frame: u64, from: SocketAddr, to: SocketAddr, bytes: &[u8]) {
        self.sent += 1;
        for _ in 0..if self.rng.next_f32() < 0.1 { 2 } else { 1 } {
            if self.rng.next_f32() >= self.loss {
                let way = self.rng.next_u64() % (self.way + 1);
                let packet = (frame + way, self.sent, from, to, bytes.to_vec());
                self.flying.push(packet);
            }
        }
    }

    /// What arrives at `to` in `frame`.
    fn take(&mut self, frame: u64, to: SocketAddr) -> Vec<(SocketAddr, Vec<u8>)> {
        let there = |packet: &mut (u64, u64, SocketAddr, SocketAddr, Vec<u8>)| {
            packet.0 <= frame && packet.3 == to
        };
        let mut arrived: Vec<_> = self.flying.extract_if(.., there).collect();
        arrived.sort_by_key(|packet| (packet.0, packet.1));
        for &(_, order, from, ..) in &arrived {
            let (newest, late) = self.overtaken.entry(from).or_default();
            *late += u32::from(order < *newest);
            *newest = order.max(*newest);
        }
        arrived.into_iter().map(|p| (p.2, p.4)).collect()
    }
}

struct Pair {
    sessions: [Session<1>; 2],
    toys: [Toy; 2],
    air: Air,
    now: Instant,
    frame: u64,
}

const ADDRESSES: [SocketAddr; 2] = [HOST, JOINER];

impl Pair {
    fn new(delay: u8, last: u32, air: Air) -> Self {
        let now = Instant::now();
        let setup = HostSetup {
            delay,
            setup: vec![5, 6],
        };
        Self {
            sessions: [
                Session::host(GAME, setup, PATIENCE, now),
                Session::join(GAME, HOST, NUMBER, PATIENCE, now),
            ],
            toys: [Toy::new(last), Toy::new(last)],
            air,
            now,
            frame: 0,
        }
    }

    /// One frame of `side`; the clock stands still.
    fn frame_of(&mut self, side: usize) {
        let own = ADDRESSES[side];
        for (from, bytes) in self.air.take(self.frame, own) {
            self.sessions[side].receive(from, &bytes, self.now);
        }
        self.toys[side].frame(&mut self.sessions[side], 2);
        let (air, frame) = (&mut self.air, self.frame);
        self.sessions[side].send(self.now, &mut |to, bytes| air.put(frame, own, to, bytes));
    }

    fn pass(&mut self) {
        self.frame += 1;
        self.now += FRAME;
    }

    fn statuses(&self) -> [Status; 2] {
        [self.sessions[0].status(), self.sessions[1].status()]
    }

    /// Frames of both until both have ended.
    fn run(&mut self) -> [End; 2] {
        for _ in 0..100_000 {
            if let [Status::Ended(a), Status::Ended(b)] = self.statuses() {
                return [a, b];
            }
            self.frame_of(0);
            self.frame_of(1);
            self.pass();
        }
        panic!("it never ends: {:?}", self.statuses());
    }

    /// Frames of both until both play.
    fn connect(&mut self) {
        while self.statuses() != [Status::Playing; 2] {
            self.frame_of(0);
            self.frame_of(1);
            self.pass();
            assert!(self.frame < 1000);
        }
    }
}

#[test]
fn both_come_to_the_state_of_one_process() {
    for delay in [0, 1, 2, 5, MAX_DELAY] {
        let mut pair = Pair::new(delay, 500, Air::new(1, 0.0, 0));
        assert_eq!(pair.run(), [End::Finished; 2], "delay {delay}");
        let expected = Toy::alone(u32::from(delay), 500);
        assert_eq!(pair.toys[0].state, expected);
        assert_eq!(pair.toys[1].state, expected);
        assert_eq!(pair.sessions[1].setup().setup, [5, 6]);
        assert_eq!(pair.sessions[1].setup().delay, delay);
    }
}

#[test]
fn lost_repeated_and_overtaken_packets_change_nothing() {
    let mut late = 0;
    for seed in 1..=60 {
        let delay = [1, 2, 4, MAX_DELAY][seed as usize % 4];
        let loss = [0.05, 0.3, 0.6][seed as usize % 3];
        let mut pair = Pair::new(delay, 700, Air::new(seed, loss, 6));
        assert_eq!(pair.run(), [End::Finished; 2], "seed {seed}");
        let expected = Toy::alone(u32::from(delay), 700);
        assert_eq!(pair.toys[0].state, expected, "seed {seed}");
        assert_eq!(pair.toys[1].state, expected, "seed {seed}");
        late += pair.air.overtaken.values().map(|v| v.1).sum::<u32>();
    }
    assert!(late > 1000, "only {late} packets were overtaken");
}

#[test]
fn different_states_end_the_game_on_both_sides() {
    for (seed, wrong_side) in [(1, 0), (2, 1), (3, 0)] {
        let mut pair = Pair::new(2, 500, Air::new(seed, 0.3, 4));
        pair.toys[wrong_side].wrong_at = Some(100);
        assert_eq!(pair.run(), [End::Desync { ticks: 120 }; 2]);
        assert!(pair.toys.iter().all(|toy| toy.ticks < 160));
    }
    // Also when only the last state shows it.
    let mut pair = Pair::new(2, 95, Air::new(4, 0.3, 4));
    pair.toys[0].wrong_at = Some(93);
    assert_eq!(pair.run(), [End::Desync { ticks: 95 }; 2]);
}

/// Each side gets what the other says of its state, through losses, and only then.
#[test]
fn after_a_difference_each_side_is_told_the_state_of_the_other() {
    let mut pair = Pair::new(2, 500, Air::new(5, 0.4, 4));
    pair.toys[0].wrong_at = Some(100);
    pair.connect();
    pair.sessions[0].explain(&[1]);
    assert_eq!(pair.run(), [End::Desync { ticks: 120 }; 2]);
    let own = [vec![1, 2, 3], vec![9; MAX_DETAIL_BYTES]];
    for (session, details) in pair.sessions.iter_mut().zip(&own) {
        assert_eq!(session.explained(), None);
        session.explain(&[0; MAX_DETAIL_BYTES + 1]);
        session.explain(details);
        // Another's word, or one about another tick, does not count.
        let mut bytes = Vec::new();
        for (ticks, from) in [(120, STRANGER), (90, session.other().expect("there"))] {
            let packet = Packet::Details {
                ticks,
                details: &[4],
            };
            encode(NUMBER, &packet, 1, &mut bytes);
            session.receive(from, &bytes, pair.now);
        }
    }
    for _ in 0..200 {
        pair.frame_of(0);
        pair.frame_of(1);
        pair.pass();
    }
    assert_eq!(pair.sessions[0].explained(), Some(&own[1][..]));
    assert_eq!(pair.sessions[1].explained(), Some(&own[0][..]));
    // After some seconds it is quiet.
    pair.now += Duration::from_secs(3);
    pair.sessions[0].send(pair.now, &mut |_, _| panic!("it still speaks"));
}

#[test]
fn the_round_trip_and_the_silence_are_measured() {
    let mut pair = Pair::new(6, 5000, Air::new(1, 0.0, 0));
    assert_eq!(pair.sessions[0].round_trip(), None);
    pair.connect();
    for _ in 0..200 {
        pair.frame_of(0);
        pair.frame_of(1);
        pair.pass();
    }
    // The joiner is asked last in a frame, so it has its answer in the next one.
    let trips = pair.sessions.each_ref().map(Session::round_trip);
    for trip in trips.map(|trip| trip.expect("measured")) {
        assert!(trip <= 2 * FRAME, "{trips:?}");
    }
    assert!(trips[1] >= Some(FRAME), "{trips:?}");
    assert!(pair.sessions[0].silence() <= FRAME);
    for _ in 0..60 {
        pair.frame_of(0);
        pair.pass();
    }
    assert!(pair.sessions[0].silence() > 50 * FRAME);
}

#[test]
fn a_side_waits_for_the_other_and_goes_on() {
    let mut pair = Pair::new(2, 500, Air::new(1, 0.0, 0));
    pair.connect();
    // The joiner stands still for two seconds: the host runs what it can and no more.
    for _ in 0..120 {
        pair.frame_of(0);
        pair.pass();
    }
    let ticks = [pair.toys[0].ticks, pair.toys[1].ticks];
    assert!(ticks[0] <= ticks[1] + 3, "{ticks:?}");
    assert_eq!(pair.statuses(), [Status::Playing; 2]);
    assert_eq!(pair.run(), [End::Finished; 2]);
    assert_eq!(pair.toys[0].state, Toy::alone(2, 500));
}

#[test]
fn a_silent_side_is_lost_and_one_that_leaves_is_heard() {
    let mut pair = Pair::new(2, 5000, Air::new(1, 0.0, 0));
    pair.connect();
    let start = pair.now;
    while pair.sessions[0].status() == Status::Playing {
        pair.frame_of(0);
        pair.pass();
    }
    assert_eq!(pair.sessions[0].status(), Status::Ended(End::Lost));
    let waited = pair.now - start;
    assert!(waited > Duration::from_secs(5) && waited < Duration::from_secs(6));

    let mut pair = Pair::new(2, 5000, Air::new(1, 0.0, 0));
    pair.connect();
    pair.sessions[1].leave();
    assert_eq!(pair.run(), [End::OtherQuit, End::Quit]);
}

#[test]
fn nobody_there_is_no_answer() {
    let mut pair = Pair::new(2, 10, Air::new(1, 1.0, 0));
    assert_eq!(pair.run(), [End::NoAnswer; 2]);
    assert!(pair.frame > 1000);
}

#[test]
fn a_joiner_with_another_program_or_other_files_is_refused() {
    let other = [
        (Game { build: 12, ..GAME }, Refusal::Build),
        (
            Game {
                content: 23,
                ..GAME
            },
            Refusal::Content,
        ),
    ];
    for (game, why) in other {
        let mut pair = Pair::new(2, 100, Air::new(1, 0.2, 2));
        pair.sessions[1] = Session::join(game, HOST, NUMBER, PATIENCE, pair.now);
        while pair.sessions[1].status() == Status::Connecting {
            pair.frame_of(0);
            pair.frame_of(1);
            pair.pass();
        }
        assert_eq!(
            pair.sessions[1].status(),
            Status::Ended(End::Refused(why)),
            "{why:?}"
        );
        assert_eq!(pair.sessions[0].take_refused(), Some((JOINER, why)));
        // The host goes on waiting, and plays with the next one.
        pair.sessions[1] = Session::join(GAME, HOST, NUMBER + 1, PATIENCE, pair.now);
        assert_eq!(pair.run(), [End::Finished; 2]);
    }
}

#[test]
fn another_version_of_the_packets_is_refused() {
    let now = Instant::now();
    let mut host = Session::host(GAME, HostSetup::default(), PATIENCE, now);
    // The header of any version, then something this one does not know.
    host.receive(JOINER, &[b'A', b'N', 9, 1, 77, 0, 0, 0, 1, 2, 3], now);
    let mut answer = Vec::new();
    host.send(now, &mut |to, bytes| answer.push((to, bytes.to_vec())));
    let mut expected = Vec::new();
    encode(77, &Packet::Refuse(Refusal::Protocol), 1, &mut expected);
    assert_eq!(answer, [(JOINER, expected)]);
    assert_eq!(host.status(), Status::Connecting);

    let mut joiner = Session::join(GAME, HOST, 77, PATIENCE, now);
    let from_newer = [b'A', b'N', 9, 2, 77, 0, 0, 0, 1];
    joiner.receive(STRANGER, &from_newer, now);
    assert_eq!(joiner.status(), Status::Connecting);
    joiner.receive(HOST, &from_newer, now);
    let refused = End::Refused(Refusal::Protocol);
    assert_eq!(joiner.status(), Status::Ended(refused));
}

/// Packets of others, of another session and broken ones, all through a game.
#[test]
fn nothing_but_the_packets_of_the_other_side_counts() {
    let mut rng = XorShift64Star::new(5);
    let mut pair = Pair::new(2, 400, Air::new(1, 0.1, 2));
    let packet = |number, packet: Packet<'_>| {
        let mut bytes = Vec::new();
        encode(number, &packet, 1, &mut bytes);
        bytes
    };
    let quit = packet(NUMBER, Packet::Farewell(Farewell::Quit));
    let quit_other = packet(NUMBER + 1, Packet::Farewell(Farewell::Quit));
    let inputs = |first, inputs, need| {
        Packet::Game(GamePacket {
            first,
            inputs,
            need,
            done: false,
            report: None,
        })
    };
    let bad = [
        // An input that means nothing, a gap, and one that was never given.
        packet(NUMBER, inputs(2, &[200], 2)),
        packet(NUMBER, inputs(100_000, &[1], 2)),
        packet(NUMBER, inputs(2, &[], u32::MAX)),
        packet(NUMBER, Packet::Refuse(Refusal::Build)),
    ];
    pair.connect();
    while pair.statuses() == [Status::Playing; 2] {
        for side in 0..2 {
            let (now, other) = (pair.now, ADDRESSES[1 - side]);
            let session = &mut pair.sessions[side];
            session.receive(STRANGER, &quit, now);
            session.receive(other, &quit_other, now);
            for bytes in &bad {
                session.receive(other, bytes, now);
            }
            let rubbish: Vec<u8> = (0..40).map(|_| rng.next_u64() as u8).collect();
            session.receive(other, &rubbish, now);
            pair.frame_of(side);
        }
        pair.pass();
    }
    assert_eq!(pair.run(), [End::Finished; 2]);
    assert_eq!(pair.toys[0].state, Toy::alone(2, 400));
    assert_eq!(pair.toys[1].state, Toy::alone(2, 400));
}

#[test]
fn two_connections_play_over_a_real_socket() {
    let setup = HostSetup {
        delay: 2,
        setup: vec![1],
    };
    let any = address(0);
    let mut host = Connection::host(any, GAME, setup, PATIENCE).expect("a socket");
    let at = host.address().expect("bound");
    let mut joiner = Connection::join(at, GAME, PATIENCE).expect("a socket");
    // A stranger sends rubbish and a datagram longer than any packet.
    let stranger = UdpSocket::bind(any).expect("a socket");
    let mut toys = [Toy::new(600), Toy::new(600)];
    let start = Instant::now();
    loop {
        for (side, toy) in [&mut host, &mut joiner].into_iter().zip(&mut toys) {
            side.poll().expect("the socket works");
            toy.frame(side.session(), 1);
        }
        stranger.send_to(&[7; 2000], at).expect("sent");
        stranger.send_to(b"AN", at).expect("sent");
        let statuses = [host.session().status(), joiner.session().status()];
        if statuses == [Status::Ended(End::Finished); 2] {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "{statuses:?} after {} ticks",
            toys[0].ticks
        );
    }
    assert_eq!(toys[0].state, Toy::alone(2, 600));
    assert_eq!(toys[1].state, Toy::alone(2, 600));
}

/// A joiner that starts first, and a connection that is dropped.
#[test]
fn a_connection_survives_a_closed_port_and_says_goodbye() {
    // A port that was free a moment ago.
    let port = UdpSocket::bind(address(0)).expect("a socket");
    let at = port.local_addr().expect("bound");
    drop(port);
    let mut joiner = Connection::join(at, GAME, PATIENCE).expect("a socket");
    for _ in 0..3 {
        joiner.poll().expect("the socket works");
        std::thread::sleep(Duration::from_millis(110));
    }
    let mut host = Connection::host(at, GAME, HostSetup::default(), PATIENCE).expect("free again");
    let start = Instant::now();
    while joiner.session().status() != Status::Playing {
        joiner.poll().expect("the socket works");
        host.poll().expect("the socket works");
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    drop(host);
    while joiner.session().status() == Status::Playing {
        joiner.poll().expect("the socket works");
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    assert_eq!(joiner.session().status(), Status::Ended(End::OtherQuit));
}

#[test]
fn a_setup_that_does_not_fit_is_an_error() {
    let host = |setup| Connection::host(address(0), GAME, setup, PATIENCE).map(|_| ());
    let delay = HostSetup {
        delay: MAX_DELAY + 1,
        setup: Vec::new(),
    };
    assert!(host(delay).is_err());
    let long = HostSetup {
        delay: 2,
        setup: vec![0; MAX_SETUP_BYTES + 1],
    };
    assert!(host(long).is_err());
}
