//! How much memory and time the scripts of a machine may take. A thread watches the clock, so
//! a script pays nothing for it while it is in time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mlua::InterruptHandle;

/// What a machine allows its scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes for all scripts together, garbage that was not yet cleared away included.
    pub memory: usize,
    /// How long a file may run while it is loaded.
    pub load: Duration,
    /// How long all handlers of one step may run together.
    pub step: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory: 64 << 20,
            load: Duration::from_secs(5),
            step: Duration::from_secs(1),
        }
    }
}

#[derive(Debug, Default)]
struct Times {
    /// When the scripts that run now have to be done.
    deadline: Option<Instant>,
    /// When the thread looks again by itself; `None` while it waits to be woken.
    looks_at: Option<Instant>,
    closed: bool,
}

#[derive(Debug, Default)]
struct Shared {
    times: Mutex<Times>,
    wake: Condvar,
    /// The time is up, until the clock starts or stops again.
    over: AtomicBool,
}

impl Shared {
    /// No code that holds the lock can panic, so the times are whole even if it was poisoned.
    fn times(&self) -> MutexGuard<'_, Times> {
        self.times.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn watch(&self, interrupt: &InterruptHandle) {
        let mut times = self.times();
        while !times.closed {
            let now = Instant::now();
            times.looks_at = times.deadline;
            times = match times.deadline {
                None => self
                    .wake
                    .wait(times)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(deadline) if deadline <= now => {
                    times.deadline = None;
                    // Under the lock, so it cannot hit scripts that start after these.
                    self.over.store(true, Ordering::Relaxed);
                    interrupt.arm();
                    times
                }
                Some(deadline) => {
                    self.wake
                        .wait_timeout(times, deadline - now)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }
}

/// Whether the time of the running scripts is up; for the interrupt of the machine.
#[derive(Clone, Debug, Default)]
pub(crate) struct TimeUp(Arc<Shared>);

impl TimeUp {
    pub fn is_over(&self) -> bool {
        self.0.over.load(Ordering::Relaxed)
    }
}

/// The clock of a machine.
#[derive(Debug)]
pub(crate) struct Watchdog {
    time_up: TimeUp,
    interrupt: InterruptHandle,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    pub fn new(time_up: TimeUp, interrupt: InterruptHandle) -> std::io::Result<Self> {
        let (shared, handle) = (Arc::clone(&time_up.0), interrupt.clone());
        let thread = std::thread::Builder::new()
            .name("script watchdog".into())
            .spawn(move || shared.watch(&handle))?;
        Ok(Self {
            time_up,
            interrupt,
            thread: Some(thread),
        })
    }

    /// Scripts begin to run and have to be done after `limit`.
    pub fn start(&self, limit: Duration) {
        self.set(Some(Instant::now() + limit));
    }

    /// No script runs.
    pub fn stop(&self) {
        self.set(None);
    }

    fn set(&self, deadline: Option<Instant>) {
        let shared = &self.time_up.0;
        let mut times = shared.times();
        times.deadline = deadline;
        shared.over.store(false, Ordering::Relaxed);
        self.interrupt.disarm();
        // While steps follow each other the thread sleeps on towards an older deadline and
        // finds the new one then, so it is woken about once in a second and not in each step.
        let too_late = |deadline| times.looks_at.is_none_or(|looks_at| looks_at > deadline);
        if deadline.is_some_and(too_late) {
            shared.wake.notify_one();
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.time_up.0.times().closed = true;
        self.time_up.0.wake.notify_one();
        if let Some(thread) = self.thread.take() {
            // It cannot panic, and there is nobody to tell.
            let _ = thread.join();
        }
    }
}
