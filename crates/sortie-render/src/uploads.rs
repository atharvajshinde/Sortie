//! How much the parts that fill in the world while flying may hand to the
//! driver in one frame. They share one limit, so that new ground, trees and
//! plants that are ready at the same moment do not all land in the same frame.

use crate::atmosphere::QualityTier;

/// What is left of one frame's limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadLimit {
    /// `None` for pictures, which wait until everything is there.
    left: Option<usize>,
}

impl UploadLimit {
    /// For a frame of play on `tier`.
    pub fn for_tier(tier: QualityTier) -> Self {
        let bytes = match tier {
            QualityTier::Potato => 256 << 10,
            QualityTier::Medium => 512 << 10,
            QualityTier::High => 768 << 10,
        };
        Self { left: Some(bytes) }
    }

    /// No limit, and each part waits until nothing is missing.
    pub fn patient() -> Self {
        Self { left: None }
    }

    /// Whether to wait for what is missing.
    pub fn is_patient(&self) -> bool {
        self.left.is_none()
    }

    /// Whether another piece may go. The last one may be larger than what is
    /// left, so that a large piece never waits for ever.
    pub fn has_room(&self) -> bool {
        self.left != Some(0)
    }

    /// Notes that `bytes` went to the driver.
    pub fn spend(&mut self, bytes: usize) {
        if let Some(left) = &mut self.left {
            *left = left.saturating_sub(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_piece_goes_and_ends_the_frame() {
        let mut limit = UploadLimit::for_tier(QualityTier::Potato);
        assert!(limit.has_room() && !limit.is_patient());
        limit.spend(10 << 20);
        assert!(!limit.has_room());
        let mut all = UploadLimit::patient();
        all.spend(10 << 20);
        assert!(all.has_room() && all.is_patient());
    }
}
