//! The packets and their bytes, little-endian. Every packet starts with the same header in
//! every version of the protocol: `AN`, the version, the kind and the number of the session.
//!
//! `decode` never panics and never allocates; a packet with anything wrong in it, or with
//! bytes left over, is no packet.

use super::lockstep::MAX_INPUTS;

const MAGIC: [u8; 2] = *b"AN";
/// Rises with every change of the packets or of the rules of the lockstep.
pub(super) const PROTOCOL: u8 = 2;
/// More than any packet; it also fits a single frame of every network.
pub(super) const MAX_PACKET: usize = 512;
/// The most bytes of one player's input of one tick.
pub const MAX_INPUT_BYTES: usize = 8;
/// The most bytes that a host tells the other about the game (`HostSetup::setup`).
pub const MAX_SETUP_BYTES: usize = 64;
/// The most bytes that a side tells the other about its state after a difference
/// (`Session::explain`).
pub const MAX_DETAIL_BYTES: usize = 256;

const _: () = assert!(32 + MAX_INPUTS as usize * MAX_INPUT_BYTES <= MAX_PACKET);
const _: () = assert!(32 + MAX_DETAIL_BYTES <= MAX_PACKET);

const HELLO: u8 = 1;
const REFUSE: u8 = 2;
const START: u8 = 3;
const GAME: u8 = 4;
const FAREWELL: u8 = 5;
const DETAILS: u8 = 6;

const FLAG_DONE: u8 = 1 << 0;
const FLAG_REPORT: u8 = 1 << 1;

/// Why a host does not play with somebody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Another version of the packets.
    Protocol,
    /// Another build of the program (`Game::build`).
    Build,
    /// Other levels or files (`Game::content`).
    Content,
}

impl Refusal {
    /// What the two have different, after "another".
    pub fn what(self) -> &'static str {
        match self {
            Self::Protocol => "version of the network code",
            Self::Build => "build of the program",
            Self::Content => "level or other files",
        }
    }
}

/// Why a side leaves a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Farewell {
    Quit,
    /// The states of the two differ after `ticks` ticks.
    Desync {
        ticks: u32,
    },
}

/// The hash of a side's state after `ticks` ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub(super) ticks: u32,
    pub(super) hash: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Packet<'a> {
    /// The joiner asks to play, again and again until it is answered.
    Hello {
        build: u64,
        content: u64,
        input_bytes: u8,
    },
    Refuse(Refusal),
    /// The host agrees.
    Start {
        delay: u8,
        setup: &'a [u8],
    },
    Game(GamePacket<'a>),
    Farewell(Farewell),
    /// After a difference: what the sender's state was after `ticks` ticks, for the game.
    Details {
        ticks: u32,
        details: &'a [u8],
    },
}

/// See `Lockstep` for the ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GamePacket<'a> {
    /// The tick that the first of `inputs` is for.
    pub(super) first: u32,
    /// One after the other, each of the session's size.
    pub(super) inputs: &'a [u8],
    /// The first tick for which the sender lacks the receiver's input.
    pub(super) need: u32,
    /// The sender has run its last tick and has all it needs from the receiver.
    pub(super) done: bool,
    /// The newest hash of the sender.
    pub(super) report: Option<Report>,
}

/// A packet of this protocol, but not one that this version can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unreadable {
    Broken,
    OtherVersion { session: u32 },
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.array().map(|[byte]| byte)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }
}

/// The packet in `bytes` and the number of its session; an input has `input_bytes` bytes.
pub(super) fn decode(bytes: &[u8], input_bytes: usize) -> Result<(u32, Packet<'_>), Unreadable> {
    let mut reader = Reader(bytes);
    let (version, kind, session) = header(&mut reader).ok_or(Unreadable::Broken)?;
    if version != PROTOCOL {
        return Err(Unreadable::OtherVersion { session });
    }
    let packet = body(kind, &mut reader, input_bytes).ok_or(Unreadable::Broken)?;
    if !reader.0.is_empty() {
        return Err(Unreadable::Broken);
    }
    Ok((session, packet))
}

fn header(reader: &mut Reader<'_>) -> Option<(u8, u8, u32)> {
    if reader.array()? != MAGIC {
        return None;
    }
    Some((reader.byte()?, reader.byte()?, reader.u32()?))
}

fn body<'a>(kind: u8, reader: &mut Reader<'a>, input_bytes: usize) -> Option<Packet<'a>> {
    match kind {
        HELLO => Some(Packet::Hello {
            build: reader.u64()?,
            content: reader.u64()?,
            input_bytes: reader.byte()?,
        }),
        REFUSE => match reader.byte()? {
            0 => Some(Packet::Refuse(Refusal::Protocol)),
            1 => Some(Packet::Refuse(Refusal::Build)),
            2 => Some(Packet::Refuse(Refusal::Content)),
            _ => None,
        },
        START => {
            let delay = reader.byte()?;
            let length = usize::from(reader.byte()?);
            let setup = reader.take(length)?;
            (length <= MAX_SETUP_BYTES).then_some(Packet::Start { delay, setup })
        }
        GAME => {
            let flags = reader.byte()?;
            if flags & !(FLAG_DONE | FLAG_REPORT) != 0 {
                return None;
            }
            let first = reader.u32()?;
            let need = reader.u32()?;
            let count = reader.byte()?;
            if u32::from(count) > MAX_INPUTS {
                return None;
            }
            let inputs = reader.take(usize::from(count) * input_bytes)?;
            let report = if flags & FLAG_REPORT == 0 {
                None
            } else {
                Some(Report {
                    ticks: reader.u32()?,
                    hash: reader.u64()?,
                })
            };
            Some(Packet::Game(GamePacket {
                first,
                inputs,
                need,
                done: flags & FLAG_DONE != 0,
                report,
            }))
        }
        FAREWELL => match (reader.byte()?, reader.u32()?) {
            (0, 0) => Some(Packet::Farewell(Farewell::Quit)),
            (1, ticks) => Some(Packet::Farewell(Farewell::Desync { ticks })),
            _ => None,
        },
        DETAILS => {
            let ticks = reader.u32()?;
            let length = usize::from(u16::from_le_bytes(reader.array()?));
            let details = reader.take(length)?;
            (length <= MAX_DETAIL_BYTES).then_some(Packet::Details { ticks, details })
        }
        _ => None,
    }
}

/// Writes `packet` into `out`, in place of what is there. `input_bytes` as for `decode`.
pub(super) fn encode(session: u32, packet: &Packet<'_>, input_bytes: usize, out: &mut Vec<u8>) {
    out.clear();
    out.extend(MAGIC);
    let kind = match packet {
        Packet::Hello { .. } => HELLO,
        Packet::Refuse(_) => REFUSE,
        Packet::Start { .. } => START,
        Packet::Game(_) => GAME,
        Packet::Farewell(_) => FAREWELL,
        Packet::Details { .. } => DETAILS,
    };
    out.extend([PROTOCOL, kind]);
    out.extend(session.to_le_bytes());
    match *packet {
        Packet::Hello {
            build,
            content,
            input_bytes,
        } => {
            out.extend(build.to_le_bytes());
            out.extend(content.to_le_bytes());
            out.push(input_bytes);
        }
        Packet::Refuse(why) => out.push(match why {
            Refusal::Protocol => 0,
            Refusal::Build => 1,
            Refusal::Content => 2,
        }),
        Packet::Start { delay, setup } => {
            // At most `MAX_SETUP_BYTES`, which the session has checked.
            out.extend([delay, setup.len() as u8]);
            out.extend(setup);
        }
        Packet::Game(GamePacket {
            first,
            inputs,
            need,
            done,
            report,
        }) => {
            let done = if done { FLAG_DONE } else { 0 };
            let reported = if report.is_some() { FLAG_REPORT } else { 0 };
            out.push(done | reported);
            out.extend(first.to_le_bytes());
            out.extend(need.to_le_bytes());
            // At most `MAX_INPUTS` of them (`Lockstep::unknown_to_other`).
            out.push((inputs.len() / input_bytes) as u8);
            out.extend(inputs);
            if let Some(report) = report {
                out.extend(report.ticks.to_le_bytes());
                out.extend(report.hash.to_le_bytes());
            }
        }
        Packet::Farewell(why) => {
            let (why, ticks) = match why {
                Farewell::Quit => (0, 0),
                Farewell::Desync { ticks } => (1, ticks),
            };
            out.push(why);
            out.extend(ticks.to_le_bytes());
        }
        Packet::Details { ticks, details } => {
            out.extend(ticks.to_le_bytes());
            // At most `MAX_DETAIL_BYTES`, which the session has checked.
            out.extend((details.len() as u16).to_le_bytes());
            out.extend(details);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::XorShift64Star;

    const SIZE: usize = 2;

    fn samples() -> Vec<Packet<'static>> {
        let game = GamePacket {
            first: 7,
            inputs: &[1, 2, 3, 4, 5, 6],
            need: 9,
            done: false,
            report: None,
        };
        let report = Some(Report {
            ticks: 30,
            hash: 0x0123_4567_89ab_cdef,
        });
        vec![
            Packet::Hello {
                build: 1,
                content: u64::MAX,
                input_bytes: 2,
            },
            Packet::Refuse(Refusal::Protocol),
            Packet::Refuse(Refusal::Build),
            Packet::Refuse(Refusal::Content),
            Packet::Start {
                delay: 3,
                setup: &[],
            },
            Packet::Start {
                delay: 0,
                setup: &[9; MAX_SETUP_BYTES],
            },
            Packet::Game(game),
            Packet::Game(GamePacket {
                inputs: &[],
                done: true,
                ..game
            }),
            Packet::Game(GamePacket {
                inputs: &[8; MAX_INPUTS as usize * SIZE],
                report,
                ..game
            }),
            Packet::Farewell(Farewell::Quit),
            Packet::Farewell(Farewell::Desync { ticks: 30 }),
            Packet::Details {
                ticks: 30,
                details: &[],
            },
            Packet::Details {
                ticks: 60,
                details: &[7; MAX_DETAIL_BYTES],
            },
        ]
    }

    fn encoded(packet: &Packet<'_>) -> Vec<u8> {
        let mut bytes = vec![1, 2, 3];
        encode(77, packet, SIZE, &mut bytes);
        bytes
    }

    #[test]
    fn every_packet_comes_back() {
        for packet in samples() {
            let bytes = encoded(&packet);
            assert!(bytes.len() <= MAX_PACKET);
            assert_eq!(decode(&bytes, SIZE), Ok((77, packet)));
        }
    }

    /// What the plan says of the size: a packet of a game with a hash and a few inputs of a
    /// byte is below 50 bytes.
    #[test]
    fn a_game_packet_is_small() {
        let packet = Packet::Game(GamePacket {
            first: 1000,
            inputs: &[0; 6],
            need: 1000,
            done: false,
            report: Some(Report {
                ticks: 990,
                hash: 1,
            }),
        });
        let mut bytes = Vec::new();
        encode(1, &packet, 1, &mut bytes);
        assert!(bytes.len() < 50, "{}", bytes.len());
    }

    #[test]
    fn a_packet_cut_short_or_too_long_is_broken() {
        for packet in samples() {
            let mut bytes = encoded(&packet);
            for length in 0..bytes.len() {
                assert_eq!(decode(&bytes[..length], SIZE), Err(Unreadable::Broken));
            }
            bytes.push(0);
            assert_eq!(decode(&bytes, SIZE), Err(Unreadable::Broken));
        }
    }

    #[test]
    fn wrong_values_are_broken() {
        let broken = |bytes: &[u8]| assert_eq!(decode(bytes, SIZE), Err(Unreadable::Broken));
        let hello = encoded(&samples()[0]);
        let changed = |bytes: &[u8], at: usize, value: u8| {
            let mut bytes = bytes.to_vec();
            bytes[at] = value;
            bytes
        };
        broken(&changed(&hello, 0, b'X'));
        for kind in [0, 7, u8::MAX] {
            broken(&changed(&hello, 3, kind));
        }
        broken(&changed(&encoded(&samples()[1]), 8, 3));
        // A setup longer than allowed, with all its bytes there.
        let mut start = encoded(&samples()[5]);
        start[9] += 1;
        start.push(0);
        broken(&start);
        // The same of the details.
        let mut details = encoded(&samples()[12]);
        details[12] += 1;
        details.push(0);
        broken(&details);
        let game = encoded(&samples()[6]);
        broken(&changed(&game, 8, 0b100));
        broken(&changed(&game, 17, u8::MAX));
        // One input more than allowed, with all its bytes there.
        let mut full = encoded(&Packet::Game(GamePacket {
            first: 0,
            inputs: &[0; MAX_INPUTS as usize * SIZE],
            need: 0,
            done: false,
            report: None,
        }));
        full[17] += 1;
        full.extend([0; SIZE]);
        broken(&full);
        broken(&changed(&encoded(&samples()[9]), 8, 2));
        broken(&changed(&encoded(&samples()[9]), 9, 1));
    }

    #[test]
    fn another_version_is_told_from_rubbish() {
        let mut bytes = encoded(&samples()[0]);
        bytes[2] = PROTOCOL + 1;
        // Whatever that version puts after the header.
        bytes.truncate(8);
        assert_eq!(
            decode(&bytes, SIZE),
            Err(Unreadable::OtherVersion { session: 77 })
        );
    }

    #[test]
    fn no_bytes_make_the_decoder_panic() {
        let mut rng = XorShift64Star::new(12345);
        let samples = samples();
        for round in 0..200_000_usize {
            // Rubbish, and good packets with a few bytes changed.
            let mut bytes = if round % 2 == 0 {
                vec![0; (rng.next_u64() % 64) as usize]
            } else {
                encoded(&samples[round / 2 % samples.len()])
            };
            let changes = if round % 2 == 0 { bytes.len() } else { 3 };
            for change in 0..changes {
                let at = if round % 2 == 0 {
                    change
                } else {
                    (rng.next_u64() % bytes.len() as u64) as usize
                };
                bytes[at] = (rng.next_u64() >> 56) as u8;
            }
            if let Ok((session, packet)) = decode(&bytes, SIZE) {
                // What is read is what was written.
                let mut again = Vec::new();
                encode(session, &packet, SIZE, &mut again);
                assert_eq!(again, bytes);
            }
        }
    }
}
