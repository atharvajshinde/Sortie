//! 16-bit sequence numbers that wrap (RFC 1982).

/// A packet or message number. Comparison looks at the shorter way round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Seq(pub u16);

impl Seq {
    /// The number after this one.
    pub fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }

    /// How far this number is ahead of `other`; negative if it is older.
    pub fn ahead_of(self, other: Self) -> i16 {
        self.0.wrapping_sub(other.0) as i16
    }

    /// True if this number was given out after `other`.
    pub fn newer_than(self, other: Self) -> bool {
        self.ahead_of(other) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_holds_across_the_wrap() {
        let mut s = Seq(65_000);
        for _ in 0..2_000 {
            assert!(s.next().newer_than(s));
            assert!(!s.newer_than(s.next()));
            s = s.next();
        }
        assert_eq!(Seq(3).ahead_of(Seq(65_533)), 6);
    }
}
