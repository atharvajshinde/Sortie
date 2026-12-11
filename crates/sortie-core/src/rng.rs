//! Deterministic pseudo-random numbers and integer hashing.
//!
//! Everything that must reproduce exactly (terrain generation, later the
//! simulation, PLAN.md §4.4) uses these instead of an OS-seeded generator.
//! The algorithms are fixed and documented, so a given seed produces the same
//! sequence on every platform and in every future build.

/// SplitMix64 (Steele, Lea and Flood, "Fast splittable pseudorandom number
/// generators", OOPSLA 2014): a 64-bit state advanced by a Weyl sequence and
/// passed through a strong output mix. Small, fast and statistically sound
/// for procedural content; not cryptographic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

const GOLDEN_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

impl SplitMix64 {
    /// Creates a generator from a seed. Every seed, including zero, is valid.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GOLDEN_GAMMA);
        mix64(self.state)
    }

    /// A uniform `f64` in `[0, 1)` with 53 bits of precision.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// A uniform `f32` in `[0, 1)` with 24 bits of precision.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / (1u32 << 24) as f32)
    }

    /// A uniform `f64` in `[lo, hi)`.
    pub fn range_f64(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }

    /// A uniform integer in `0..n` (`n > 0`), without modulo bias
    /// (Lemire's multiply-shift with rejection).
    pub fn below(&mut self, n: u32) -> u32 {
        let n = n.max(1);
        let threshold = n.wrapping_neg() % n;
        loop {
            let m = u64::from(self.next_u64() as u32) * u64::from(n);
            if (m as u32) >= threshold {
                return (m >> 32) as u32;
            }
        }
    }
}

/// The SplitMix64 / MurmurHash3 64-bit finaliser: a bijective mix in which
/// every input bit affects every output bit.
pub fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Hashes a seed and two signed lattice coordinates to 64 well-mixed bits.
/// Used for value and gradient noise and per-cell random choices.
pub fn hash2(seed: u64, x: i64, y: i64) -> u64 {
    let a = mix64(seed ^ (x as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93));
    mix64(a ^ (y as u64).wrapping_mul(0xA076_1D64_78BD_642F))
}

/// [`hash2`] mapped to a uniform `f32` in `[0, 1)`.
pub fn hash2_unit(seed: u64, x: i64, y: i64) -> f32 {
    (hash2(seed, x, y) >> 40) as f32 * (1.0 / (1u32 << 24) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_reference_values() {
        // First outputs for seed 0, from the reference C implementation.
        let mut r = SplitMix64::new(0);
        assert_eq!(r.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(r.next_u64(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(r.next_u64(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn same_seed_same_sequence() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        assert_ne!(SplitMix64::new(1).next_u64(), SplitMix64::new(2).next_u64());
    }

    #[test]
    fn unit_floats_stay_in_range_and_cover_it() {
        let mut r = SplitMix64::new(7);
        let (mut lo, mut hi) = (1.0f64, 0.0f64);
        for _ in 0..10_000 {
            let v = r.next_f64();
            assert!((0.0..1.0).contains(&v));
            lo = lo.min(v);
            hi = hi.max(v);
            let f = r.next_f32();
            assert!((0.0..1.0).contains(&f));
        }
        assert!(lo < 0.001 && hi > 0.999);
    }

    #[test]
    fn below_is_bounded_and_roughly_uniform() {
        let mut r = SplitMix64::new(3);
        let mut counts = [0u32; 6];
        for _ in 0..60_000 {
            let v = r.below(6);
            counts[v as usize] += 1;
        }
        for c in counts {
            assert!((9_400..10_600).contains(&c), "{counts:?}");
        }
        assert_eq!(r.below(1), 0);
    }

    #[test]
    fn hash_is_deterministic_and_coordinate_sensitive() {
        assert_eq!(hash2(9, -3, 5), hash2(9, -3, 5));
        assert_ne!(hash2(9, -3, 5), hash2(9, 5, -3));
        assert_ne!(hash2(9, 0, 0), hash2(10, 0, 0));
        let u = hash2_unit(1, 2, 3);
        assert!((0.0..1.0).contains(&u));
    }
}
