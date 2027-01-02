//! Where everything on an airfield lies, in one place.
//!
//! [`Layout`] says which arrangement an airfield has. The constants are those
//! of the standard one, which most fields use; the base beside the runway is
//! always built from them, and a layout moves it and its blocks.
//!
//! Runway space: `across` to the right of the runway heading and `along` it,
//! in metres from the runway's midpoint. The simulation asks it for hard
//! ground, the renderer puts buildings, jets and people on it, and the
//! terrain shader paints it: [`glsl`] hands the same numbers to the shader.
//! `scripts/fetch_terrain.py` paints the pavement into the far map and keeps
//! its own copy, which a test here compares.

use serde::{Deserialize, Serialize};

use crate::solids::Solid;

/// Runway centreline to taxiway centreline.
pub const TAXI_OFFSET_M: f64 = 125.0;
/// Half the width of the taxiway.
pub const TAXI_HALF_M: f64 = 12.0;
/// Half the width of the links between runway and taxiway.
pub const CONNECTOR_HALF_M: f64 = 14.0;
/// The outer links lie at this share of the runway's length from its middle.
pub const CONNECTOR_AT_LENGTH: f64 = 0.48;
/// Half the length of the apron.
pub const APRON_HALF_LEN_M: f64 = 320.0;
/// Edge of the apron towards the taxiway.
pub const APRON_NEAR_M: f64 = 135.0;
/// Edge of the apron towards the buildings.
pub const APRON_FAR_M: f64 = 215.0;
/// Far side of the base's grounds.
pub const BASE_FAR_M: f64 = 446.0;
/// Centres of the parking stands from the runway centreline.
pub const STAND_ACROSS_M: f64 = 186.0;
/// Spacing of the stands; they lie at 1, 2 and 3 times it on both sides of
/// the apron's middle.
pub const STAND_M: f64 = 22.0;
/// Stands with a parked jet on them.
pub const PARKED_STANDS: [i32; 4] = [-3, -2, 1, 3];
/// The stand kept free for the player.
pub const PLAYER_STAND: i32 = -1;

/// Centre of a stand, `(across, along)`.
pub fn stand_m(stand: i32) -> (f64, f64) {
    (STAND_ACROSS_M, f64::from(stand) * STAND_M)
}

/// A link between the runway and the taxiway.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    /// Its centreline along the runway.
    pub along_m: f64,
    /// Half its width.
    pub half_m: f64,
}

/// A part of the base that a layout puts elsewhere: a rectangle
/// `(across, across, along, along)` of the standard base, and how far it goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    /// Where the part lies on the standard base.
    pub from_m: (f64, f64, f64, f64),
    /// How far it is moved along the runway.
    pub along_m: f64,
}

/// The arrangement of an airfield.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Layout {
    /// The invented base of this game.
    #[default]
    Standard,
    /// Srinagar. Runway, taxiway, links and the civil side lie as the real ones
    /// do (from OpenStreetMap, © its contributors); the base is invented.
    Srinagar,
}

/// The apron of the airliners at Srinagar, `(across, along)`.
pub const CIVIL_APRON_M: [(f64, f64); 32] = [
    (-440.0, -1790.0),
    (-438.0, -1772.0),
    (-410.0, -1773.0),
    (-410.0, -1746.0),
    (-436.0, -1744.0),
    (-427.0, -1570.0),
    (-377.0, -1570.0),
    (-376.0, -1590.0),
    (-335.0, -1588.0),
    (-262.0, -1702.0),
    (-241.0, -1686.0),
    (-234.0, -1690.0),
    (-221.0, -1686.0),
    (-196.0, -1710.0),
    (-192.0, -1729.0),
    (-202.0, -1738.0),
    (-128.0, -1912.0),
    (-150.0, -1952.0),
    (-221.0, -2126.0),
    (-284.0, -2124.0),
    (-304.0, -2050.0),
    (-315.0, -2042.0),
    (-342.0, -2048.0),
    (-350.0, -2034.0),
    (-324.0, -2002.0),
    (-310.0, -1954.0),
    (-310.0, -1927.0),
    (-320.0, -1889.0),
    (-340.0, -1860.0),
    (-369.0, -1836.0),
    (-427.0, -1818.0),
    (-426.0, -1792.0),
];
/// The two taxiways between that apron and the runway: both ends.
pub const CIVIL_LINKS_M: [[(f64, f64); 2]; 2] = [
    [(0.0, -1665.0), (-182.0, -1783.0)],
    [(0.0, -1757.0), (-138.0, -1884.0)],
];
/// Half their width.
pub const CIVIL_LINK_HALF_M: f64 = 22.5;

/// How the base of Srinagar differs from the standard one: hangars in the
/// middle, all shelters on one side and the tower on the other.
const SRINAGAR_BLOCKS: [Block; 7] = [
    // Tower.
    Block {
        from_m: (214.6, 270.0, -27.0, 19.0),
        along_m: 250.0,
    },
    // The open hangar.
    Block {
        from_m: (214.2, 283.0, -161.0, -82.0),
        along_m: 120.0,
    },
    // Two shelters.
    Block {
        from_m: (214.2, 269.0, 216.0, 309.0),
        along_m: -401.0,
    },
    // Squadron operations and the engine shop change places.
    Block {
        from_m: (294.0, 343.0, -64.0, -16.0),
        along_m: 245.0,
    },
    Block {
        from_m: (294.0, 343.0, 165.0, 205.0),
        along_m: -225.0,
    },
    // So do the fuel farm and the magazines.
    Block {
        from_m: (294.0, 360.0, 355.0, 516.0),
        along_m: -785.0,
    },
    Block {
        from_m: (308.0, 360.0, -407.0, -307.0),
        along_m: 800.0,
    },
];

impl Layout {
    /// Runway centreline to taxiway centreline.
    pub fn taxi_m(self) -> f64 {
        match self {
            Self::Standard => TAXI_OFFSET_M,
            Self::Srinagar => 111.0,
        }
    }

    /// Both ends of the taxiway along the runway.
    pub fn taxiway_m(self, half_length_m: f64) -> (f64, f64) {
        match self {
            Self::Standard => (-half_length_m, half_length_m),
            Self::Srinagar => (-2_080.0, 1_790.0),
        }
    }

    /// The links to the taxiway, in the order along the runway.
    pub fn links(self, half_length_m: f64) -> Vec<Link> {
        let link = |along_m, half_m| Link { along_m, half_m };
        match self {
            Self::Standard => {
                let outer = 2.0 * CONNECTOR_AT_LENGTH * half_length_m;
                [-outer, 0.0, outer]
                    .map(|at| link(at, CONNECTOR_HALF_M))
                    .to_vec()
            }
            Self::Srinagar => vec![
                link(-1_787.0, 40.0),
                link(-737.0, 16.0),
                link(-39.0, 14.0),
                link(1_108.0, 14.0),
                link(1_387.0, 14.0),
                link(1_750.0, 40.0),
            ],
        }
    }

    /// The links at both ends of the runway, and the one beside the apron.
    pub fn link_ends_m(self, half_length_m: f64) -> (f64, f64, f64) {
        match self {
            Self::Standard => {
                let outer = 2.0 * CONNECTOR_AT_LENGTH * half_length_m;
                (-outer, 0.0, outer)
            }
            Self::Srinagar => (-1_787.0, -39.0, 1_750.0),
        }
    }

    /// Runway space of the base's own zero: its apron keeps its distance from
    /// the taxiway, and its middle lies at the link beside it.
    pub fn base_m(self) -> (f64, f64) {
        match self {
            Self::Standard => (0.0, 0.0),
            Self::Srinagar => (self.taxi_m() - TAXI_OFFSET_M, -39.0),
        }
    }

    /// The parts of the base that lie elsewhere than on the standard one.
    pub fn blocks(self) -> &'static [Block] {
        match self {
            Self::Standard => &[],
            Self::Srinagar => &SRINAGAR_BLOCKS,
        }
    }

    /// How far the base as a whole is moved, across and along, and how far
    /// along it the lit hangar and the tower are: for `base_lights.frag`.
    pub fn lamps_moved_m(self) -> [f32; 4] {
        let (a, l) = self.base_m();
        let moved = |at: (f64, f64)| self.placed(at).1 - at.1 - l;
        [a, l, moved((230.0, -120.0)), moved((236.0, -8.0))].map(|v| v as f32)
    }

    /// Runway space of a place on the standard base.
    pub fn placed(self, (across_m, along_m): (f64, f64)) -> (f64, f64) {
        let moved = self.blocks().iter().find(|b| {
            let (a0, a1, l0, l1) = b.from_m;
            (a0..=a1).contains(&across_m) && (l0..=l1).contains(&along_m)
        });
        let (a, l) = self.base_m();
        (across_m + a, along_m + l + moved.map_or(0.0, |b| b.along_m))
    }

    /// Whether hard ground lies at a point: runway, shoulders, taxiway, links,
    /// aprons, or the pads and roads behind the base's.
    pub fn paved(self, across_m: f64, along_m: f64, half_length_m: f64, half_width_m: f64) -> bool {
        let runway = across_m.abs() <= half_width_m + 7.0 && along_m.abs() <= half_length_m + 7.0;
        let (from, to) = self.taxiway_m(half_length_m);
        let taxi = self.taxi_m();
        let taxiway = (across_m - taxi).abs() <= TAXI_HALF_M && (from..=to).contains(&along_m);
        let (a, l) = self.base_m();
        let apron = (APRON_NEAR_M..=400.0).contains(&(across_m - a))
            && (along_m - l).abs() <= APRON_HALF_LEN_M;
        let link = (0.0..=taxi + 10.0).contains(&across_m)
            && (self.links(half_length_m).iter()).any(|k| (along_m - k.along_m).abs() <= k.half_m);
        runway || taxiway || apron || link || self.civil(across_m, along_m)
    }

    /// Ground beyond runway and base that is level and free of plants too:
    /// from and to across the runway, then along it.
    pub fn clear_m(self) -> Option<(f64, f64, f64, f64)> {
        match self {
            Self::Standard => None,
            Self::Srinagar => Some((-450.0, -20.0, -2_140.0, -1_555.0)),
        }
    }

    /// What is solid beside the base, in runway space.
    pub fn others(self) -> Vec<Solid> {
        match self {
            Self::Standard => Vec::new(),
            Self::Srinagar => crate::srinagar::solids(),
        }
    }

    /// Whether a point lies on the civil side's pavement.
    fn civil(self, across_m: f64, along_m: f64) -> bool {
        if self != Self::Srinagar || across_m > 0.0 || along_m > -1_540.0 {
            return false;
        }
        let strip = CIVIL_LINKS_M.iter().any(|[p, q]| {
            let (da, dl) = (q.0 - p.0, q.1 - p.1);
            let (ra, rl) = (across_m - p.0, along_m - p.1);
            let t = ((ra * da + rl * dl) / (da * da + dl * dl)).clamp(0.0, 1.0);
            f64::hypot(ra - da * t, rl - dl * t) <= CIVIL_LINK_HALF_M
        });
        strip || inside(&CIVIL_APRON_M, (across_m, along_m))
    }
}

/// Whether a point lies in a polygon.
pub fn inside(outline: &[(f64, f64)], (x, y): (f64, f64)) -> bool {
    let mut odd = false;
    for (k, &(x1, y1)) in outline.iter().enumerate() {
        let (x0, y0) = outline[(k + outline.len() - 1) % outline.len()];
        if (y0 > y) != (y1 > y) && x < x0 + (x1 - x0) * (y - y0) / (y1 - y0) {
            odd = !odd;
        }
    }
    odd
}

/// The layout as constants for the terrain shader.
pub fn glsl() -> String {
    [
        ("TAXI_OFFSET_M", TAXI_OFFSET_M),
        ("TAXI_HALF_M", TAXI_HALF_M),
        ("CONNECTOR_HALF_M", CONNECTOR_HALF_M),
        ("CONNECTOR_AT_LENGTH", CONNECTOR_AT_LENGTH),
        ("APRON_HALF_LEN_M", APRON_HALF_LEN_M),
        ("APRON_NEAR_M", APRON_NEAR_M),
        ("APRON_FAR_M", APRON_FAR_M),
        ("BASE_FAR_M", BASE_FAR_M),
        ("STAND_ACROSS_M", STAND_ACROSS_M),
        ("STAND_M", STAND_M),
    ]
    .iter()
    .map(|(name, v)| format!("#define {name} {v:?}\n"))
    .chain([srinagar_glsl()])
    .collect()
}

/// What the terrain shader needs of Srinagar's layout.
fn srinagar_glsl() -> String {
    let vec2 = |p: &(f64, f64)| format!("vec2({:?},{:?})", p.0, p.1);
    let list = |v: Vec<String>| v.join(",");
    let links = Layout::Srinagar.links(0.0);
    let link = |k: &Link| format!("vec2({:?},{:?})", k.along_m, k.half_m);
    let (near, _, far) = Layout::Srinagar.link_ends_m(0.0);
    let (from, to) = Layout::Srinagar.taxiway_m(0.0);
    let n = links.len();
    let m = CIVIL_APRON_M.len();
    let mut out = format!(
        "const int LINKS={n};const vec2 LINK[LINKS]=vec2[LINKS]({});\n\
         const vec2 END_LINKS=vec2({near:?},{far:?});const vec2 TAXIWAY=vec2({from:?},{to:?});\n\
         const int CIVIL={m};const vec2 CIVIL_APRON[CIVIL]=vec2[CIVIL]({});\n\
         const vec2 CIVIL_LINK[4]=vec2[4]({});const float CIVIL_LINK_HALF_M={CIVIL_LINK_HALF_M:?};\n\
         vec3 block_source(vec2 p){{\n",
        list(links.iter().map(link).collect()),
        list(CIVIL_APRON_M.iter().map(vec2).collect()),
        list(CIVIL_LINKS_M.iter().flatten().map(vec2).collect()),
    );
    // Back to where a part lies on the standard base; z is 0 where one left.
    let within = |(a0, a1, l0, l1): (f64, f64, f64, f64)| {
        format!("if(p.x>={a0:?}&&p.x<={a1:?}&&p.y>={l0:?}&&p.y<={l1:?})")
    };
    for b in &SRINAGAR_BLOCKS {
        let (a0, a1, l0, l1) = b.from_m;
        let to = (a0, a1, l0 + b.along_m, l1 + b.along_m);
        out += &format!(
            "{}return vec3(p.x,p.y-({:?}),1.0);\n",
            within(to),
            b.along_m
        );
    }
    for b in &SRINAGAR_BLOCKS {
        out += &format!("{}return vec3(p,0.0);\n", within(b.from_m));
    }
    out + "return vec3(p,1.0);}\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_players_stand_is_free_and_paved() {
        assert!(!PARKED_STANDS.contains(&PLAYER_STAND));
        let (across, along) = stand_m(PLAYER_STAND);
        for layout in [Layout::Standard, Layout::Srinagar] {
            let (across, along) = layout.placed((across, along));
            assert!(layout.paved(across, along, 1842.5, 22.5));
        }
    }

    #[test]
    fn blocks_keep_clear_of_each_other() {
        let to = |b: &Block| {
            let (a0, a1, l0, l1) = b.from_m;
            (a0, a1, l0 + b.along_m, l1 + b.along_m)
        };
        for layout in [Layout::Standard, Layout::Srinagar] {
            let blocks = layout.blocks();
            for (i, b) in blocks.iter().enumerate() {
                let (a0, a1, l0, l1) = to(b);
                assert!(a0 >= APRON_FAR_M - 1.0 && a1 < BASE_FAR_M && l0 > -436.0 && l1 < 544.0);
                for c in &blocks[i + 1..] {
                    let (c0, c1, d0, d1) = to(c);
                    assert!(a1 < c0 || c1 < a0 || l1 < d0 || d1 < l0, "{b:?} on {c:?}");
                }
            }
        }
    }

    #[test]
    fn airliners_reach_the_runway_of_srinagar() {
        let hard = |across, along| Layout::Srinagar.paved(across, along, 1842.5, 22.5);
        for [p, q] in CIVIL_LINKS_M {
            for k in 0..=20 {
                let t = f64::from(k) / 20.0;
                assert!(hard(p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t));
            }
        }
        assert!(hard(-250.0, -1_850.0), "the apron");
        assert!(!hard(-360.0, -1_950.0), "the terminal");
        let (a0, a1, l0, l1) = Layout::Srinagar.clear_m().expect("more ground");
        for (a, l) in CIVIL_APRON_M.into_iter().chain(crate::srinagar::TERMINAL_M) {
            assert!(a > a0 && a < a1 && l > l0 && l < l1, "{a}, {l}");
        }
        assert!(!hard(-60.0, 0.0), "the grass");
    }

    #[test]
    fn shader_constants_are_floats() {
        let text = glsl();
        assert!(text.contains("#define TAXI_OFFSET_M 125.0\n"), "{text}");
        let numbers = text.lines().filter(|l| l.starts_with("#define"));
        assert!(numbers.clone().count() == 10 && numbers.into_iter().all(|l| l.contains('.')));
    }

    #[test]
    fn the_map_script_paints_srinagar_as_it_is() {
        let script = include_str!("../../../scripts/fetch_himalayas.py").replace('_', "");
        for (a, l) in CIVIL_APRON_M
            .into_iter()
            .chain(CIVIL_LINKS_M.into_iter().flatten())
        {
            assert!(script.contains(&format!("({a:?}, {l:?})")), "{a}, {l}");
        }
        for k in Layout::Srinagar.links(0.0) {
            let pair = format!("({:?}, {:?})", k.along_m, k.half_m);
            assert!(script.contains(&pair), "{pair}");
        }
        let (from, to) = Layout::Srinagar.taxiway_m(0.0);
        assert!(script.contains(&format!("box(99.0, 123.0, {from:?}, {to:?})")));
    }

    #[test]
    fn the_map_script_paints_the_same_pavement() {
        let script = include_str!("../../../scripts/fetch_terrain.py");
        for line in [
            format!("np.abs(across - {TAXI_OFFSET_M:?}) <= {TAXI_HALF_M:?}"),
            format!("np.abs(along) - length_m * {CONNECTOR_AT_LENGTH:?}) <= {CONNECTOR_HALF_M:?}"),
            format!("np.abs(along) <= {APRON_HALF_LEN_M:?}"),
            format!("(across >= {APRON_NEAR_M:?}) & (across <= {APRON_FAR_M:?})"),
        ] {
            assert!(script.contains(&line), "not in fetch_terrain.py: {line}");
        }
    }
}
