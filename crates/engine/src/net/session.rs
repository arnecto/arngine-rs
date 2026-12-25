//! One side of a game for two, without a socket or a clock (`net`).

use std::collections::VecDeque;
use std::fmt;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use super::lockstep::{Lockstep, MAX_DELAY, Tick};
use super::packet::{
    Farewell, GamePacket, MAX_DETAIL_BYTES, MAX_INPUT_BYTES, Packet, Refusal, Report, Unreadable,
    decode, encode,
};

/// Between two requests to play.
const HELLO_EVERY: Duration = Duration::from_millis(100);
/// Between two packets of a game when there is nothing new to say.
const REPEAT_EVERY: Duration = Duration::from_micros(16_667);
/// After this long without a packet the other side is lost.
const LOST_AFTER: Duration = Duration::from_secs(5);
/// A side that needs nothing more waits this long for the other to say the same.
const LINGER: Duration = Duration::from_secs(1);
/// The last packet of a session is not repaired by a later one, so it goes out this often.
const LAST_COPIES: usize = 3;
/// For so long after a difference a side says what its state was, and so often.
const EXPLAIN_FOR: Duration = Duration::from_secs(3);
const EXPLAIN_EVERY: Duration = Duration::from_millis(100);
/// How many hashes wait for that of the other side.
const REPORTS_KEPT: usize = 8;

/// What the two sides must have in common, and what an input may be.
#[derive(Clone, Copy, Debug)]
pub struct Game<const N: usize> {
    /// Names the build of the program: only the same one is known to give the same bits.
    pub build: u64,
    /// Names the level and every file that the simulation reads.
    pub content: u64,
    /// Whether an input means something. A packet with another is dropped.
    pub valid: fn(&[u8; N]) -> bool,
}

/// What the host decides for both.
#[derive(Clone, Debug, Default)]
pub struct HostSetup {
    /// Ticks between a player's input and its effect, at most `MAX_DELAY`.
    pub delay: u8,
    /// For the game, at most `MAX_SETUP_BYTES`: who plays what, for example.
    pub setup: Vec<u8>,
}

/// The two players. As a number (`index`), the place of their inputs in a `Tick`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    Host,
    Joiner,
}

impl Player {
    pub fn index(self) -> usize {
        match self {
            Self::Host => 0,
            Self::Joiner => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Nobody to play with yet.
    Connecting,
    Playing,
    Ended(End),
}

/// How a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Both ran their last tick to the same state (`Session::finish`).
    Finished,
    /// This side left (`Session::leave`).
    Quit,
    /// The other side left.
    OtherQuit,
    /// Nobody came, or nobody answered, for as long as this side was to wait.
    NoAnswer,
    /// The host does not play with this side.
    Refused(Refusal),
    /// The other side is silent, or did not come to the end of the game.
    Lost,
    /// The states of the two are different after `ticks` ticks. They may have become so at
    /// any time since the hash before.
    Desync { ticks: u32 },
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Finished => "the game is finished",
            Self::Quit => "the game was left",
            Self::OtherQuit => "the other player left",
            Self::NoAnswer => "there was no answer",
            Self::Refused(why) => return write!(f, "the host has another {}", why.what()),
            Self::Lost => "the connection to the other player is lost",
            Self::Desync { ticks } => {
                return write!(f, "the two simulations differ after {ticks} ticks");
            }
        };
        f.write_str(text)
    }
}

/// See the module's description. A frame of the program gives it the packets that came and
/// the time, then per tick: asks `wants_input` and answers with `add_input`, runs what
/// `next_tick` gives, and hands over a hash of the state every so often (`report`).
pub struct Session<const N: usize> {
    game: Game<N>,
    player: Player,
    /// Of the host; the joiner gets it with the start of the game.
    setup: HostSetup,
    /// Chosen by the joiner; keeps the packets of another game out.
    number: u32,
    /// The host's is known to the joiner from the beginning, the joiner's when it asked.
    other: Option<SocketAddr>,
    stage: Stage<N>,
    now: Instant,
    /// When this side began to wait for the other.
    began: Instant,
    /// How long it waits.
    patience: Duration,
    /// When the last packet went out, and when the last good one came in.
    sent: Option<Instant>,
    heard: Instant,
    refusing: Option<(SocketAddr, u32, Refusal)>,
    refused: Option<(SocketAddr, Refusal)>,
    /// The last packet of the session, still to be sent.
    last_words: Option<Vec<u8>>,
    /// After a difference: what this side says of its state, and what the other said.
    details: Option<Details>,
    other_details: Option<Vec<u8>>,
    buffer: Vec<u8>,
}

struct Details {
    packet: Vec<u8>,
    until: Instant,
}

enum Stage<const N: usize> {
    Connecting,
    Playing(Box<Play<N>>),
    Ended(End),
}

struct Play<const N: usize> {
    lockstep: Lockstep<N>,
    /// The host has to tell the joiner that the game starts.
    start_due: bool,
    /// Something was added since the last packet.
    news: bool,
    /// The newest hashes of each side that the other has not matched yet, oldest first.
    mine: VecDeque<Report>,
    theirs: VecDeque<Report>,
    /// The newest of this side: it goes into every packet.
    newest: Option<Report>,
    /// The newest state that is known to be the same on both sides.
    agreed: Option<u32>,
    /// Since when this side has run its last tick.
    finished: Option<Instant>,
    other_done: bool,
    /// An input on its way, as the end of the ticks that have one, and since when.
    probe: Option<(u32, Instant)>,
    round_trip: Option<Duration>,
}

impl<const N: usize> Play<N> {
    fn new(delay: u8, start_due: bool) -> Self {
        Self {
            lockstep: Lockstep::new(delay),
            start_due,
            news: true,
            mine: VecDeque::with_capacity(REPORTS_KEPT),
            theirs: VecDeque::with_capacity(REPORTS_KEPT),
            newest: None,
            agreed: None,
            finished: None,
            other_done: false,
            probe: None,
            round_trip: None,
        }
    }

    /// This side needs nothing more of the other, and the other nothing more of this one,
    /// except to know it.
    fn done(&self) -> bool {
        self.finished.is_some()
            && self.lockstep.other_has_all()
            && self.agreed == Some(self.lockstep.ticks())
    }

    /// Compares the hashes that both have; the first difference is an error.
    fn compare(&mut self) -> Result<(), End> {
        while let (Some(mine), Some(theirs)) = (self.mine.front(), self.theirs.front()) {
            if mine.ticks == theirs.ticks {
                if mine.hash != theirs.hash {
                    return Err(End::Desync { ticks: mine.ticks });
                }
                self.agreed = Some(mine.ticks);
            }
            // The one behind can have no partner any more.
            let (mine, theirs) = (mine.ticks, theirs.ticks);
            if mine <= theirs {
                self.mine.pop_front();
            }
            if theirs <= mine {
                self.theirs.pop_front();
            }
        }
        Ok(())
    }

    /// Notes that a packet with all inputs that the other lacks goes out.
    fn time_input(&mut self, now: Instant) {
        let given = self.lockstep.mine_end();
        if self.probe.is_none() && given > self.lockstep.other_needs() {
            self.probe = Some((given, now));
        }
    }

    /// Notes what the other has by now.
    fn time_answer(&mut self, now: Instant) {
        if let Some((given, at)) = self.probe
            && self.lockstep.other_needs() >= given
        {
            let took = now.saturating_duration_since(at);
            // A running average, so that it can be read.
            let average = self.round_trip.map_or(took, |last| (last * 7 + took) / 8);
            self.round_trip = Some(average);
            self.probe = None;
        }
    }

    fn take(&mut self, packet: &GamePacket<'_>, game: &Game<N>, now: Instant) -> Result<bool, End> {
        let inputs = packet.inputs.as_chunks::<N>().0;
        // The other side can be this far ahead (`lockstep`).
        let ahead = self.lockstep.ticks() + u32::from(MAX_DELAY) + 1;
        if !inputs.iter().all(game.valid)
            || packet.report.is_some_and(|report| report.ticks > ahead)
            || !(self.lockstep).receive(packet.first, packet.inputs, packet.need)
        {
            return Ok(false);
        }
        self.time_answer(now);
        self.other_done |= packet.done;
        if let Some(report) = packet.report
            && self.theirs.back().is_none_or(|b| report.ticks > b.ticks)
            && self.agreed.is_none_or(|agreed| report.ticks > agreed)
        {
            push(&mut self.theirs, report);
        }
        self.compare()?;
        Ok(true)
    }
}

fn push(reports: &mut VecDeque<Report>, report: Report) {
    if reports.len() == REPORTS_KEPT {
        reports.pop_front();
    }
    reports.push_back(report);
}

impl<const N: usize> Session<N> {
    /// Waits for a joiner for at most `patience`.
    pub(super) fn host(game: Game<N>, setup: HostSetup, patience: Duration, now: Instant) -> Self {
        Self::new(game, Player::Host, setup, 0, None, patience, now)
    }

    /// Asks `host` to play for at most `patience`. `number` should not be that of a session
    /// before.
    pub(super) fn join(
        game: Game<N>,
        host: SocketAddr,
        number: u32,
        patience: Duration,
        now: Instant,
    ) -> Self {
        let setup = HostSetup::default();
        Self::new(
            game,
            Player::Joiner,
            setup,
            number,
            Some(host),
            patience,
            now,
        )
    }

    fn new(
        game: Game<N>,
        player: Player,
        setup: HostSetup,
        number: u32,
        other: Option<SocketAddr>,
        patience: Duration,
        now: Instant,
    ) -> Self {
        const { assert!(N > 0 && N <= MAX_INPUT_BYTES) };
        Self {
            game,
            player,
            setup,
            number,
            other,
            stage: Stage::Connecting,
            now,
            began: now,
            patience,
            sent: None,
            heard: now,
            refusing: None,
            refused: None,
            last_words: None,
            details: None,
            other_details: None,
            buffer: Vec::new(),
        }
    }

    pub fn status(&self) -> Status {
        match self.stage {
            Stage::Connecting => Status::Connecting,
            Stage::Playing(_) => Status::Playing,
            Stage::Ended(end) => Status::Ended(end),
        }
    }

    /// Which of the two this side is.
    pub fn player(&self) -> Player {
        self.player
    }

    /// What the host decided; the joiner has it once the game is on.
    pub fn setup(&self) -> &HostSetup {
        &self.setup
    }

    /// The address of the other side, once there is one.
    pub fn other(&self) -> Option<SocketAddr> {
        self.other
    }

    /// How long this side has heard nothing from the other in a game that is on. After
    /// some seconds of it the other is lost.
    pub fn silence(&self) -> Duration {
        match self.stage {
            Stage::Playing(_) => self.now.saturating_duration_since(self.heard),
            _ => Duration::ZERO,
        }
    }

    /// How long it takes from sending an input until the other is heard to have it, on
    /// average: twice the way, and the waits for the next frame of both programs.
    pub fn round_trip(&self) -> Option<Duration> {
        match &self.stage {
            Stage::Playing(play) => play.round_trip,
            _ => None,
        }
    }

    /// After a difference (`End::Desync`): tells the other side what the state of this one
    /// was, at most `MAX_DETAIL_BYTES` that only the game understands. It is sent while the
    /// session is polled, for some seconds. Nothing happens at any other time, or with more
    /// bytes.
    pub fn explain(&mut self, details: &[u8]) {
        if let Stage::Ended(End::Desync { ticks }) = self.stage
            && details.len() <= MAX_DETAIL_BYTES
        {
            let mut packet = Vec::new();
            encode(
                self.number,
                &Packet::Details { ticks, details },
                N,
                &mut packet,
            );
            self.details = Some(Details {
                packet,
                until: self.now + EXPLAIN_FOR,
            });
            self.sent = None;
        }
    }

    /// What the other side gave to `explain`, once it is here. It can be anything.
    pub fn explained(&self) -> Option<&[u8]> {
        self.other_details.as_deref()
    }

    /// Whom this host refused since the last call, and why.
    pub fn take_refused(&mut self) -> Option<(SocketAddr, Refusal)> {
        self.refused.take()
    }

    fn play(&mut self) -> Option<&mut Play<N>> {
        match &mut self.stage {
            Stage::Playing(play) => Some(play),
            _ => None,
        }
    }

    /// The tick that an input of this side's player is wanted for now. Without it no tick
    /// runs.
    pub fn wants_input(&self) -> Option<u32> {
        match &self.stage {
            Stage::Playing(play) if play.finished.is_none() => play.lockstep.wants_input(),
            _ => None,
        }
    }

    /// The answer to `wants_input`; nothing happens if none is wanted.
    pub fn add_input(&mut self, input: [u8; N]) {
        if self.wants_input().is_some()
            && let Some(play) = self.play()
        {
            play.lockstep.add_input(input);
            play.news = true;
        }
    }

    /// The next tick, which the caller must then run; `None` while an input for it is
    /// missing.
    pub fn next_tick(&mut self) -> Option<Tick<N>> {
        let player = self.player;
        let play = self.play().filter(|play| play.finished.is_none())?;
        let (number, mine, theirs) = play.lockstep.next()?;
        let inputs = match player {
            Player::Host => [mine, theirs],
            Player::Joiner => [theirs, mine],
        };
        Some(Tick { number, inputs })
    }

    /// Gives the hash of the state after all ticks run so far, to be compared with that of
    /// the other. Both sides must do so after the same ticks.
    pub fn report(&mut self, hash: u64) {
        let Some(play) = self.play() else {
            return;
        };
        let report = Report {
            ticks: play.lockstep.ticks(),
            hash,
        };
        if play.newest.is_some_and(|last| last.ticks == report.ticks) {
            return;
        }
        play.newest = Some(report);
        play.news = true;
        push(&mut play.mine, report);
        if let Err(end) = play.compare() {
            self.differ(end);
        }
    }

    /// Runs no more ticks: `hash` is that of the last state. The session ends when both sides
    /// have come as far and to the same state.
    pub fn finish(&mut self, hash: u64) {
        self.report(hash);
        let now = self.now;
        if let Some(play) = self.play()
            && play.finished.is_none()
        {
            play.finished = Some(now);
            play.news = true;
        }
    }

    /// Ends the session and tells the other side.
    pub fn leave(&mut self) {
        if matches!(self.stage, Stage::Playing(_)) {
            self.say_last(&Packet::Farewell(Farewell::Quit));
        }
        if !matches!(self.stage, Stage::Ended(_)) {
            self.stage = Stage::Ended(End::Quit);
        }
    }

    fn say_last(&mut self, packet: &Packet<'_>) {
        let mut bytes = Vec::new();
        encode(self.number, packet, N, &mut bytes);
        self.last_words = Some(bytes);
    }

    /// Ends the session because of a difference that this side found.
    fn differ(&mut self, end: End) {
        if let End::Desync { ticks } = end {
            self.say_last(&Packet::Farewell(Farewell::Desync { ticks }));
        }
        self.stage = Stage::Ended(end);
    }

    /// Takes a datagram that came `from` somewhere, whatever is in it.
    pub(super) fn receive(&mut self, from: SocketAddr, bytes: &[u8], now: Instant) {
        self.now = now;
        let known = self.other == Some(from);
        match (decode(bytes, N), &mut self.stage) {
            (
                Ok((number, Packet::Details { ticks, details })),
                Stage::Ended(End::Desync { ticks: own }),
            ) if known && number == self.number && ticks == *own => {
                self.other_details.get_or_insert_with(|| details.to_vec());
            }
            (Err(Unreadable::Broken), _) | (_, Stage::Ended(_)) => {}
            (Err(Unreadable::OtherVersion { session }), Stage::Connecting) => match self.player {
                Player::Host => self.refuse(from, session, Refusal::Protocol),
                Player::Joiner if known && session == self.number => {
                    self.stage = Stage::Ended(End::Refused(Refusal::Protocol));
                }
                Player::Joiner => {}
            },
            (Err(Unreadable::OtherVersion { .. }), Stage::Playing(_)) => {}
            (Ok((number, packet)), Stage::Connecting) => match self.player {
                Player::Host => self.receive_request(from, number, packet),
                Player::Joiner if known && number == self.number => self.receive_answer(packet),
                Player::Joiner => {}
            },
            (Ok((number, packet)), Stage::Playing(play)) => {
                if !known || number != self.number {
                    return;
                }
                match packet {
                    // It has not heard that the game is on.
                    Packet::Hello { .. } if self.player == Player::Host => play.start_due = true,
                    Packet::Start { .. } if self.player == Player::Joiner => {}
                    Packet::Game(packet) => match play.take(&packet, &self.game, now) {
                        Ok(true) => {}
                        Ok(false) => return,
                        Err(end) => self.differ(end),
                    },
                    Packet::Farewell(why) => {
                        self.stage = Stage::Ended(match why {
                            Farewell::Quit => End::OtherQuit,
                            Farewell::Desync { ticks } => End::Desync { ticks },
                        });
                    }
                    _ => return,
                }
                self.heard = now;
            }
        }
    }

    fn refuse(&mut self, from: SocketAddr, number: u32, why: Refusal) {
        self.refusing = Some((from, number, why));
        self.refused = Some((from, why));
    }

    fn receive_request(&mut self, from: SocketAddr, number: u32, packet: Packet<'_>) {
        let Packet::Hello {
            build,
            content,
            input_bytes,
        } = packet
        else {
            return;
        };
        if build != self.game.build || usize::from(input_bytes) != N {
            self.refuse(from, number, Refusal::Build);
        } else if content != self.game.content {
            self.refuse(from, number, Refusal::Content);
        } else {
            self.other = Some(from);
            self.number = number;
            self.start(true);
        }
    }

    fn receive_answer(&mut self, packet: Packet<'_>) {
        match packet {
            Packet::Refuse(why) => self.stage = Stage::Ended(End::Refused(why)),
            Packet::Start { delay, setup } if delay <= MAX_DELAY => {
                self.setup = HostSetup {
                    delay,
                    setup: setup.to_vec(),
                };
                self.start(false);
            }
            _ => {}
        }
    }

    fn start(&mut self, start_due: bool) {
        self.stage = Stage::Playing(Box::new(Play::new(self.setup.delay, start_due)));
        self.heard = self.now;
        self.sent = None;
    }

    /// Ends the session if its time is over.
    fn check_time(&mut self) {
        let silent = self.now.saturating_duration_since(self.heard);
        match &self.stage {
            Stage::Connecting => {
                if self.now.saturating_duration_since(self.began) > self.patience {
                    self.stage = Stage::Ended(End::NoAnswer);
                }
            }
            Stage::Playing(play) if play.done() => {
                if play.other_done || silent > LINGER {
                    self.write_game_packet();
                    self.last_words = Some(self.buffer.clone());
                    self.stage = Stage::Ended(End::Finished);
                }
            }
            Stage::Playing(play) => {
                let waiting = play
                    .finished
                    .map(|at| self.now.saturating_duration_since(at));
                if silent > LOST_AFTER || waiting.is_some_and(|waiting| waiting > LOST_AFTER) {
                    self.stage = Stage::Ended(End::Lost);
                }
            }
            Stage::Ended(_) => {}
        }
    }

    /// Puts the next packet of the game into `buffer`.
    fn write_game_packet(&mut self) {
        let Stage::Playing(play) = &self.stage else {
            return;
        };
        let (first, unknown) = play.lockstep.unknown_to_other();
        let mut inputs = [0; super::packet::MAX_PACKET];
        let mut length = 0;
        for input in unknown {
            inputs[length..length + N].copy_from_slice(input);
            length += N;
        }
        let packet = Packet::Game(GamePacket {
            first,
            inputs: &inputs[..length],
            need: play.lockstep.need(),
            done: play.done(),
            report: play.newest,
        });
        encode(self.number, &packet, N, &mut self.buffer);
    }

    /// Hands every packet that is due to `out`.
    pub(super) fn send(&mut self, now: Instant, out: &mut dyn FnMut(SocketAddr, &[u8])) {
        self.now = now;
        self.check_time();
        if let Some((to, number, why)) = self.refusing.take() {
            encode(number, &Packet::Refuse(why), N, &mut self.buffer);
            out(to, &self.buffer);
        }
        let Some(other) = self.other else {
            return;
        };
        if let Some(bytes) = self.last_words.take() {
            for _ in 0..LAST_COPIES {
                out(other, &bytes);
            }
        }
        let since = self.sent.map(|at| now.saturating_duration_since(at));
        let due = |every| since.is_none_or(|since| since >= every);
        match &mut self.stage {
            Stage::Connecting if due(HELLO_EVERY) => {
                let hello = Packet::Hello {
                    build: self.game.build,
                    content: self.game.content,
                    input_bytes: N as u8,
                };
                encode(self.number, &hello, N, &mut self.buffer);
            }
            Stage::Playing(play) => {
                if std::mem::take(&mut play.start_due) {
                    let start = Packet::Start {
                        delay: self.setup.delay,
                        setup: &self.setup.setup,
                    };
                    encode(self.number, &start, N, &mut self.buffer);
                    out(other, &self.buffer);
                }
                if !(std::mem::take(&mut play.news) || due(REPEAT_EVERY)) {
                    return;
                }
                play.time_input(now);
                self.write_game_packet();
            }
            Stage::Ended(_) if due(EXPLAIN_EVERY) => match &self.details {
                Some(details) if now <= details.until => self.buffer.clone_from(&details.packet),
                _ => return,
            },
            _ => return,
        }
        out(other, &self.buffer);
        self.sent = Some(now);
    }
}
