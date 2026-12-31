//! Targets that stand on the ground: what they are, how big, and what it
//! takes to destroy them.

use glam::DVec3;

use crate::gun::segment_aabb_intersect;

/// Kind of ground target. Sizes, strength and blast distances are estimates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum GroundTargetKind {
    /// Lorry with a covered bed.
    Truck,
    /// Armoured vehicle: needs a close bomb, and shrugs off most rounds.
    Armour,
    /// Steel shipping container.
    Container,
}

impl GroundTargetKind {
    /// Half of its length, width and height, metres.
    pub fn half_size_m(self) -> DVec3 {
        match self {
            Self::Truck => DVec3::new(4.0, 1.25, 1.5),
            Self::Armour => DVec3::new(3.5, 1.7, 1.2),
            Self::Container => DVec3::new(6.1, 1.22, 1.3),
        }
    }

    /// Name for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Truck => "Truck",
            Self::Armour => "Armour",
            Self::Container => "Container",
        }
    }

    /// 20 mm hits that destroy it.
    fn rounds_to_kill(self) -> f64 {
        match self {
            Self::Truck => 6.0,
            Self::Armour => 60.0,
            Self::Container => 25.0,
        }
    }

    /// Fraction of a bomb's blast radius within which the blast destroys it.
    fn blast_reach(self) -> f64 {
        match self {
            Self::Truck => 0.45,
            Self::Armour => 0.12,
            Self::Container => 0.25,
        }
    }
}

/// One target on the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundTarget {
    /// What it is.
    pub kind: GroundTargetKind,
    /// Ground under its centre, NED metres.
    pub pos_ned_m: DVec3,
    /// Heading of its length, radians from north.
    pub heading_rad: f64,
    /// What is left of it, 1 when whole.
    pub health: f64,
}

impl GroundTarget {
    /// A whole target.
    pub fn new(kind: GroundTargetKind, pos_ned_m: DVec3, heading_rad: f64) -> Self {
        Self {
            kind,
            pos_ned_m,
            heading_rad,
            health: 1.0,
        }
    }

    /// True once it is a wreck.
    pub fn destroyed(&self) -> bool {
        self.health <= 0.0
    }

    /// Where the segment `from -> to` enters it, as a fraction of the segment.
    pub fn crossed_by(&self, from: DVec3, to: DVec3) -> Option<f64> {
        let half = self.kind.half_size_m();
        let (s, c) = self.heading_rad.sin_cos();
        let local = |p: DVec3| {
            let d = p - self.pos_ned_m + DVec3::Z * half.z;
            DVec3::new(d.x * c + d.y * s, d.y * c - d.x * s, d.z)
        };
        segment_aabb_intersect(local(from), local(to), half)
    }

    /// Takes one cannon round; true if that destroyed it.
    pub fn hit_by_round(&mut self) -> bool {
        self.weaken(1.0 / self.kind.rounds_to_kill())
    }

    /// Takes the blast of a bomb `distance_m` from its centre; true if that
    /// destroyed it.
    pub fn hit_by_blast(&mut self, distance_m: f64, blast_radius_m: f64) -> bool {
        let gap = (distance_m - self.kind.half_size_m().x).max(0.0);
        let reach = blast_radius_m * self.kind.blast_reach();
        // Full strength within reach, fading to nothing at twice that.
        self.weaken((2.0 - gap / reach).clamp(0.0, 1.0))
    }

    fn weaken(&mut self, by: f64) -> bool {
        if self.destroyed() {
            return false;
        }
        self.health -= by;
        if self.health < 1e-6 {
            self.health = 0.0;
        }
        self.destroyed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_through_the_side_is_a_hit_and_one_past_the_end_is_not() {
        let h = 0.6_f64;
        let t = GroundTarget::new(GroundTargetKind::Truck, DVec3::new(50.0, 20.0, -100.0), h);
        let along = DVec3::new(h.cos(), h.sin(), 0.0);
        let across = DVec3::new(-h.sin(), h.cos(), 0.0);
        let mid = t.pos_ned_m - DVec3::Z;
        for (shift, hit) in [(0.0, true), (3.8, true), (4.3, false)] {
            let c = mid + along * shift;
            let at = t.crossed_by(c - across * 20.0, c + across * 20.0);
            assert_eq!(at.is_some(), hit, "shift {shift}");
        }
    }

    #[test]
    fn a_near_miss_kills_a_truck_but_not_armour() {
        let at = |kind| GroundTarget::new(kind, DVec3::ZERO, 0.0);
        assert!(at(GroundTargetKind::Truck).hit_by_blast(25.0, 60.0));
        assert!(!at(GroundTargetKind::Armour).hit_by_blast(25.0, 60.0));
        assert!(at(GroundTargetKind::Armour).hit_by_blast(8.0, 60.0));
        assert!(!at(GroundTargetKind::Truck).hit_by_blast(200.0, 60.0));
    }
}
