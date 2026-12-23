//! The seeded random generator of the simulation.

/// xorshift64* PRNG, exactly as documented in `docs/EXPERIMENT.md` section 3.5.
pub struct XorShift64Star {
    state: u64,
}

impl XorShift64Star {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform value in [0, 1): the top 24 bits divided by 2^24.
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / 16_777_216.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prng_known_values() {
        // Reference values computed independently (Python big-integer arithmetic).
        let mut rng = XorShift64Star::new(12345);
        let first: Vec<u64> = (0..3).map(|_| rng.next_u64()).collect();
        assert_eq!(first, PRNG_FIRST_THREE);
    }

    #[test]
    fn prng_f32_in_unit_range() {
        let mut rng = XorShift64Star::new(12345);
        for _ in 0..100_000 {
            let v = rng.next_f32();
            assert!((0.0..1.0).contains(&v));
        }
    }

    const PRNG_FIRST_THREE: [u64; 3] = [
        0x9857_fb32_c9ef_b5e4,
        0xc0ce_ba4b_4a71_bce4,
        0x1399_ce5b_8adb_52c4,
    ];
}
