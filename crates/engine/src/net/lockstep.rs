//! The inputs of both players by tick, and the rule of the lockstep: a tick runs only when
//! the inputs of both are there.
//!
//! What a player holds while tick `t` is the next one counts for tick `t + delay`, so that it
//! has time to reach the other. Nobody holds anything in the first `delay` ticks.
//!
//! No side can be far ahead. To run tick `t` it needs the other's input for it, which the
//! other gave after running tick `t - delay - 1`; so the next ticks of the two are at most
//! `delay + 1` apart. From that follow the two limits below, which keep a side from storing
//! whatever it is sent: it never lacks more than `2 * delay + 2` inputs, and it is never sent
//! one for a later tick than that. With at most `MAX_DELAY` all inputs that the other may
//! lack fit into one packet, so any packet that arrives repairs all losses before it.

use std::collections::VecDeque;

/// The longest delay, in ticks.
pub const MAX_DELAY: u8 = 15;
/// The most inputs in one packet: `2 * MAX_DELAY + 2`.
pub(super) const MAX_INPUTS: u32 = 2 * MAX_DELAY as u32 + 2;

/// A tick to run now: its number and what each player holds in it, the host first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick<const N: usize> {
    pub number: u32,
    pub inputs: [[u8; N]; 2],
}

pub(super) struct Lockstep<const N: usize> {
    delay: u32,
    /// The next tick to run.
    tick: u32,
    /// This side's inputs from tick `mine_from`: those that are still to run or that the
    /// other may lack.
    mine: VecDeque<[u8; N]>,
    mine_from: u32,
    /// The first tick for which the other lacks this side's input, as far as is known.
    other_needs: u32,
    /// The other's inputs from `tick`.
    theirs: VecDeque<[u8; N]>,
}

impl<const N: usize> Lockstep<N> {
    /// `delay` is at most `MAX_DELAY`.
    pub(super) fn new(delay: u8) -> Self {
        let delay = u32::from(delay.min(MAX_DELAY));
        let nothing = || (0..delay).map(|_| [0; N]).collect();
        Self {
            delay,
            tick: 0,
            mine: nothing(),
            mine_from: 0,
            other_needs: delay,
            theirs: nothing(),
        }
    }

    /// The first tick for which this side has given no input yet.
    pub(super) fn mine_end(&self) -> u32 {
        self.mine_from + self.mine.len() as u32
    }

    /// The first tick for which this side lacks the other's input.
    pub(super) fn need(&self) -> u32 {
        self.tick + self.theirs.len() as u32
    }

    /// The tick that the player's input is wanted for now, if it is not there yet.
    pub(super) fn wants_input(&self) -> Option<u32> {
        let tick = self.tick + self.delay;
        (self.mine_end() == tick).then_some(tick)
    }

    /// Takes the input for the tick of `wants_input`; nothing if none is wanted.
    pub(super) fn add_input(&mut self, input: [u8; N]) {
        if self.wants_input().is_some() {
            self.mine.push_back(input);
        }
    }

    /// The inputs of this side and of the other for the next tick, which then counts as
    /// run; `None` while one is missing: this side's (`wants_input`) or the other's.
    pub(super) fn next(&mut self) -> Option<(u32, [u8; N], [u8; N])> {
        if self.wants_input().is_some() {
            return None;
        }
        let mine = *self.mine.get((self.tick - self.mine_from) as usize)?;
        let theirs = self.theirs.pop_front()?;
        let tick = self.tick;
        self.tick += 1;
        self.forget();
        Some((tick, mine, theirs))
    }

    /// Drops this side's inputs that have run and that the other has.
    fn forget(&mut self) {
        while self.mine_from < self.tick.min(self.other_needs) {
            self.mine.pop_front();
            self.mine_from += 1;
        }
    }

    /// The first tick for which the other may lack this side's input, and those inputs.
    pub(super) fn unknown_to_other(&self) -> (u32, impl Iterator<Item = &[u8; N]>) {
        let known = (self.other_needs - self.mine_from) as usize;
        let inputs = self.mine.iter().skip(known).take(MAX_INPUTS as usize);
        (self.other_needs, inputs)
    }

    /// Takes what the other sent: its `inputs` from tick `first` on, one after the other, and
    /// the first tick for which it lacks an input. False, and nothing is taken, if no honest
    /// side sends this. An old packet that arrives late is taken and changes nothing.
    pub(super) fn receive(&mut self, first: u32, inputs: &[u8], other_needs: u32) -> bool {
        let count = (inputs.len() / N) as u32;
        let Some(end) = first.checked_add(count) else {
            return false;
        };
        let need = self.need();
        // It starts at the latest where this side said that it lacks something.
        let latest = self.tick + 2 * self.delay + 2;
        if first > need || end > latest || other_needs > self.mine_end() {
            return false;
        }
        let known = (need - first) as usize;
        self.theirs
            .extend(inputs.as_chunks::<N>().0.iter().skip(known));
        self.other_needs = self.other_needs.max(other_needs);
        self.forget();
        true
    }

    /// The next tick to run: how many have run.
    pub(super) fn ticks(&self) -> u32 {
        self.tick
    }

    /// The first tick for which the other lacks this side's input, as far as is known.
    pub(super) fn other_needs(&self) -> u32 {
        self.other_needs
    }

    /// Whether the other has what it needs to run as many ticks as this side has.
    pub(super) fn other_has_all(&self) -> bool {
        self.other_needs >= self.tick
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: u8 = 2;

    fn sent(from: &Lockstep<1>) -> (u32, Vec<u8>, u32) {
        let (first, inputs) = from.unknown_to_other();
        (first, inputs.flatten().copied().collect(), from.need())
    }

    fn deliver(from: &Lockstep<1>, to: &mut Lockstep<1>) {
        let (first, inputs, need) = sent(from);
        assert!(to.receive(first, &inputs, need));
    }

    #[test]
    fn a_tick_runs_only_with_the_inputs_of_both() {
        let mut a = Lockstep::<1>::new(DELAY);
        let mut b = Lockstep::<1>::new(DELAY);
        // The first ticks need nothing of the other, but the player is asked first.
        assert_eq!(a.next(), None);
        assert_eq!(a.wants_input(), Some(2));
        a.add_input([12]);
        assert_eq!(a.wants_input(), None);
        a.add_input([99]);
        assert_eq!(a.next(), Some((0, [0], [0])));
        a.add_input([13]);
        assert_eq!(a.next(), Some((1, [0], [0])));
        a.add_input([14]);
        // Now it waits, and wants nothing more of the player.
        assert_eq!(a.next(), None);
        assert_eq!(a.wants_input(), None);
        assert_eq!(sent(&a), (2, vec![12, 13, 14], 2));

        b.add_input([22]);
        deliver(&a, &mut b);
        deliver(&b, &mut a);
        assert_eq!(a.next(), Some((2, [12], [22])));
        a.add_input([15]);
        assert_eq!(a.next(), None);
        for tick in 0..2 {
            assert_eq!(b.next(), Some((tick, [0], [0])));
            b.add_input([23 + tick as u8]);
        }
        assert_eq!(b.next(), Some((2, [22], [12])));
        // Only what the other lacks is sent again.
        deliver(&b, &mut a);
        assert_eq!(sent(&a), (5, vec![15], 5));
    }

    #[test]
    fn old_and_repeated_packets_change_nothing() {
        let mut a = Lockstep::<1>::new(DELAY);
        let mut b = Lockstep::<1>::new(DELAY);
        a.add_input([12]);
        let old = sent(&a);
        assert!(a.next().is_some());
        a.add_input([13]);
        let new = sent(&a);
        for (first, inputs, need) in [&new, &old, &new, &old] {
            assert!(b.receive(*first, inputs, *need));
            assert_eq!(b.need(), 4);
        }
        let mut seen = Vec::new();
        for tick in 0..4 {
            b.add_input([0]);
            let (at, _, theirs) = b.next().expect("all there");
            assert_eq!(at, tick);
            seen.extend(theirs);
        }
        assert_eq!(seen, [0, 0, 12, 13]);
    }

    #[test]
    fn what_no_honest_side_sends_is_not_taken() {
        let mut a = Lockstep::<1>::new(DELAY);
        a.add_input([12]);
        // A gap; more than fits; a wrapped tick; an input that was never given.
        assert!(!a.receive(3, &[1], 2));
        assert!(!a.receive(2, &[1; 5], 2));
        assert!(!a.receive(u32::MAX, &[1], 2));
        assert!(!a.receive(2, &[1], 4));
        assert!(!a.receive(2, &[1], u32::MAX));
        assert_eq!(a.need(), 2);
        assert!(a.receive(2, &[1; 4], 3));
        assert_eq!(a.need(), 6);
    }

    /// Both sides ahead of the other by turns as far as the rule lets them, with every packet
    /// but the last of each turn lost: the limits hold, for every delay.
    #[test]
    fn what_the_other_lacks_always_fits_a_packet() {
        for delay in 0..=MAX_DELAY {
            let mut sides = [Lockstep::<1>::new(delay), Lockstep::<1>::new(delay)];
            let mut most = 0;
            for round in 0..200 {
                let [a, b] = &mut sides;
                let (runs, waits) = if round % 2 == 0 { (a, b) } else { (b, a) };
                loop {
                    runs.add_input([round as u8]);
                    if runs.next().is_none() {
                        break;
                    }
                }
                let (_, inputs, _) = sent(runs);
                most = most.max(inputs.len());
                assert!(runs.mine.len() <= inputs.len() + usize::from(delay) + 1);
                deliver(runs, waits);
            }
            assert!(most as u32 <= 2 * u32::from(delay) + 2, "{delay}: {most}");
            assert!(most as u32 <= MAX_INPUTS);
            assert!(sides[0].ticks() >= 100 * u32::from(delay), "{delay}");
            assert!(sides[0].ticks() > 90);
        }
    }
}
