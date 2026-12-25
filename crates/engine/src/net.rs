//! Play over a local network for two: deterministic lockstep over UDP
//! (`docs/PLAN_NETWORK.md`). Both computers run the same simulation and send each other only
//! what the players hold, so the simulation has to give the same bits for the same inputs.
//!
//! An input is a fixed number of bytes (`N`, at most `MAX_INPUT_BYTES`) that mean something
//! to the game only; all zeros is a player who does nothing.
//!
//! - `Session` is one side of a game: the handshake, the inputs of both (`Lockstep`), the
//!   comparison of the state hashes and the end. It has no socket and no clock: it is given
//!   the packets and the time, so tests run it without either.
//! - `Connection` is a `Session` on a UDP socket, without threads: `poll` never blocks.
//!
//! The packets are neither encrypted nor signed. Anyone on the network can read them, and one
//! who forges the address of a player and guesses the number of the session can end a game or
//! put inputs into it. A packet can do no more: it is checked whole before anything of it is
//! used, and no size in it is trusted. It is for a network whose users trust each other, not
//! for the internet.

mod connection;
mod lockstep;
mod packet;
mod session;
#[cfg(test)]
mod tests;

pub use connection::Connection;
pub use lockstep::{MAX_DELAY, Tick};
pub use packet::{Farewell, MAX_DETAIL_BYTES, MAX_INPUT_BYTES, MAX_SETUP_BYTES, Refusal};
pub use session::{End, Game, HostSetup, Player, Session, Status};
