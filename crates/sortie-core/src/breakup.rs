//! Where a jet breaks apart, shared by the simulation, which breaks it, and
//! the renderer, which cuts the model along the same lines.
//!
//! Everything is in body axes: forward, right, down from the centre of
//! gravity, metres.

mod table;

/// A part that can break off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Section {
    /// Outer wing.
    WingL,
    /// Outer wing.
    WingR,
    /// Half of the horizontal tail.
    TailL,
    /// Half of the horizontal tail.
    TailR,
    /// Left fin, or the only one.
    FinL,
    /// Right fin of a jet with two.
    FinR,
    /// Everything ahead of the cockpit.
    Nose,
}

impl Section {
    /// Number of sections.
    pub const COUNT: usize = 7;
    /// Every section, in the order of its number.
    pub const ALL: [Self; Self::COUNT] = [
        Self::WingL,
        Self::WingR,
        Self::TailL,
        Self::TailR,
        Self::FinL,
        Self::FinR,
        Self::Nose,
    ];
}

/// A set of sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Sections(u8);

impl Sections {
    /// All that are set in `bits`, lowest first in the order of [`Section`].
    pub fn from_bits(bits: u8) -> Self {
        Self(bits & 0x7f)
    }

    /// One bit for each section.
    pub fn bits(self) -> u8 {
        self.0
    }

    /// Whether it holds `s`.
    pub fn has(self, s: Section) -> bool {
        self.0 >> s as u8 & 1 == 1
    }

    /// Adds `s`.
    pub fn add(&mut self, s: Section) {
        self.0 |= 1 << s as u8;
    }

    /// Whether there is nothing in it.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// What it holds.
    pub fn iter(self) -> impl Iterator<Item = Section> {
        Section::ALL.into_iter().filter(move |s| self.has(*s))
    }
}

/// The outside of one section.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// Middle of the box round it.
    pub middle_m: [f64; 3],
    /// Half the size of that box.
    pub half_m: [f64; 3],
    /// Points of it that meet the ground.
    pub points_m: &'static [[f64; 3]],
    /// Ends of the torn edge that stays on the jet.
    pub stub_m: &'static [[f64; 3]],
}

impl Shape {
    /// A section that this jet does not have.
    pub const NONE: Self = Self {
        middle_m: [0.0; 3],
        half_m: [0.0; 3],
        points_m: &[],
        stub_m: &[],
    };
}

/// Where one kind of jet breaks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Breaks {
    /// The `id` in the jet's data file.
    pub id: &'static str,
    /// The pilot's eye.
    pub eye_m: [f64; 3],
    /// Everything ahead of this is the nose.
    pub nose_from_m: f64,
    /// The outer wing begins this far from the middle.
    pub wing_from_m: f64,
    /// The fins begin this high.
    pub fin_from_m: f64,
    /// Nothing ahead of this is a fin.
    pub fin_front_m: f64,
    /// The sections, by their number.
    pub shapes: [Shape; Section::COUNT],
}

impl Breaks {
    /// The lines of a kind of jet; one that is not known gets the F-16C's.
    pub fn of(id: &str) -> &'static Self {
        let known = table::BREAKS.iter().find(|b| b.id == id);
        known.unwrap_or(&table::BREAKS[0])
    }

    /// One section.
    pub fn shape(&self, s: Section) -> &Shape {
        &self.shapes[s as usize]
    }

    /// Whether this jet has such a section at all.
    pub fn has(&self, s: Section) -> bool {
        !self.shape(s).points_m.is_empty()
    }

    /// The fin on the side of `right_m`.
    pub fn fin(&self, right_m: f64) -> Section {
        if right_m > 0.0 && self.has(Section::FinR) {
            Section::FinR
        } else {
            Section::FinL
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_jet_has_its_pieces_on_the_right_side() {
        for id in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"] {
            let b = Breaks::of(id);
            assert_eq!(b.id, id);
            let y = |s| b.shape(s).middle_m[1];
            assert!(y(Section::WingL) < -b.wing_from_m && y(Section::WingR) > b.wing_from_m);
            assert!(y(Section::TailL) < 0.0 && y(Section::TailR) > 0.0);
            let one_fin = matches!(id, "f16c" | "tejas");
            assert_eq!(b.has(Section::FinR), !one_fin, "{id}");
            for s in Section::ALL.into_iter().filter(|s| b.has(*s)) {
                assert!(b.shape(s).points_m.len() >= 4 && b.shape(s).stub_m.len() >= 2);
            }
        }
    }

    #[test]
    fn a_set_holds_what_was_added() {
        let mut s = Sections::default();
        assert!(s.is_empty());
        s.add(Section::Nose);
        s.add(Section::WingR);
        assert!(s.has(Section::Nose) && !s.has(Section::WingL));
        assert_eq!(Sections::from_bits(s.bits()), s);
        assert_eq!(s.iter().count(), 2);
    }
}
