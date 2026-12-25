//! A session on a UDP socket.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use super::lockstep::MAX_DELAY;
use super::packet::{MAX_PACKET, MAX_SETUP_BYTES};
use super::session::{Game, HostSetup, Session};

/// The most datagrams read in one `poll`, so that a flood of them cannot hold the program.
const MAX_PER_POLL: usize = 256;

/// A `Session` and the socket it plays through. Dropping it leaves the game.
pub struct Connection<const N: usize> {
    socket: UdpSocket,
    session: Session<N>,
}

impl<const N: usize> Connection<N> {
    /// Waits on `address` for somebody to play with, for at most `patience`. The address
    /// 0.0.0.0 is reached from the whole network, 127.0.0.1 from this computer only.
    pub fn host(
        address: SocketAddr,
        game: Game<N>,
        setup: HostSetup,
        patience: Duration,
    ) -> io::Result<Self> {
        if setup.delay > MAX_DELAY || setup.setup.len() > MAX_SETUP_BYTES {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("a delay above {MAX_DELAY} or a setup above {MAX_SETUP_BYTES} bytes"),
            ));
        }
        let socket = open(address)?;
        let session = Session::host(game, setup, patience, Instant::now());
        Ok(Self { socket, session })
    }

    /// Asks the host at `host` to play, for at most `patience`.
    pub fn join(host: SocketAddr, game: Game<N>, patience: Duration) -> io::Result<Self> {
        // On this computer only, if the host is.
        let own: IpAddr = match host.ip() {
            IpAddr::V4(ip) if ip.is_loopback() => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
            IpAddr::V6(ip) if ip.is_loopback() => Ipv6Addr::LOCALHOST.into(),
            IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
        };
        let socket = open(SocketAddr::new(own, 0))?;
        // The standard library's only source of random numbers.
        let number = RandomState::new().build_hasher().finish() as u32;
        let session = Session::join(game, host, number, patience, Instant::now());
        Ok(Self { socket, session })
    }

    /// The address of this side's socket.
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn session(&mut self) -> &mut Session<N> {
        &mut self.session
    }

    /// Takes the packets that have come and sends those that are due; never waits. To be
    /// called at least once per frame, also while no tick can run. An error means that the
    /// socket does not work any more.
    pub fn poll(&mut self) -> io::Result<()> {
        let now = Instant::now();
        // One byte more than any packet, so that a longer datagram is seen to be too long.
        let mut buffer = [0; MAX_PACKET + 1];
        for _ in 0..MAX_PER_POLL {
            match self.socket.recv_from(&mut buffer) {
                Ok((length, from)) => self.session.receive(from, &buffer[..length], now),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if concerns_one_datagram(&error) => {}
                Err(error) => return Err(error),
            }
        }
        self.send(now);
        Ok(())
    }

    fn send(&mut self, now: Instant) {
        let socket = &self.socket;
        self.session.send(now, &mut |to, bytes| {
            // A packet that cannot be sent is a lost packet: the next one repairs it, and
            // if none gets through, the session ends by its own clock.
            let _ = socket.send_to(bytes, to);
        });
    }
}

impl<const N: usize> Drop for Connection<N> {
    fn drop(&mut self) {
        self.session.leave();
        self.send(Instant::now());
    }
}

fn open(address: SocketAddr) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind(address)?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// Whether the socket goes on after `error`. Windows reports a datagram sent before to a port
/// that nobody listens on (`ConnectionReset`), and one that is longer than the buffer (which
/// has no `ErrorKind`; elsewhere it is cut off).
fn concerns_one_datagram(error: &io::Error) -> bool {
    const WINDOWS_MESSAGE_TOO_LONG: i32 = 10040;
    matches!(
        error.kind(),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionRefused | ErrorKind::Interrupted
    ) || (cfg!(windows) && error.raw_os_error() == Some(WINDOWS_MESSAGE_TOO_LONG))
}
