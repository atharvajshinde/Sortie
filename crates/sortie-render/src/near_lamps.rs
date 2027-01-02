//! Lamps that light jets, people and the cockpit at night.
//!
//! `base_lights.frag` gives the ground and the buildings the light of the
//! airbase's lamps, all of them in every pixel. A jet or a person is small
//! against the distance between two lamps, so the few strongest at its place
//! are picked here, once for each object and frame, and its shader adds only
//! those (`near_lamps.frag`). A burning reheat is such a lamp too, and the
//! only kind that this module adds to the ground.
//!
//! Nothing keeps lamplight off what stands behind something else, as on the
//! ground. By day the list is empty and the shaders skip it.

use glam::{Quat, Vec3};
use sortie_gl::{Program, Uniform};

use crate::air::{AirLight, luminance};
use crate::atmosphere::QualityTier;
use crate::lamp::{Beam, FAINT, OwnLight, night_share};

/// Lamps that a shader can take (`near_lamps.frag`).
pub const MOST: usize = 4;

/// Flood lights of the apron: across, height, and along on both sides.
const FLOOD_ACROSS_M: f32 = 219.0;
const FLOOD_HEIGHT_M: f32 = 17.0;
const FLOOD_ALONG_M: [f32; 4] = [-200.0, -78.0, 78.0, 200.0];
const FLOOD_POWER: f32 = 1500.0;
const FLOOD_SOFT_M2: f32 = 60.0;
/// Across, along, height, light at one metre.
const POSTS: [[f32; 4]; 6] = [
    [230.0, -120.0, 8.0, 90.0],
    [233.0, -235.0, 5.5, 50.0],
    [442.0, 60.0, 5.0, 110.0],
    [369.0, 114.0, 9.0, 260.0],
    [236.0, -8.0, 4.0, 35.0],
    [300.0, 40.0, 6.0, 70.0],
];
const POST_SOFT_M2: f32 = 12.0;
const POST_COLOR: Vec3 = Vec3::new(1.0, 0.88, 0.70);
/// Beyond this distance from the middle of the base its lamps are left out.
const BASE_REACH_M: f32 = 900.0;

/// ESTIMATED: light of one engine in full reheat at one metre, on the scale
/// of the lamps above. Its flame lights the runway some 15 m around.
const REHEAT_POWER: f32 = 250.0;
const REHEAT_COLOR: Vec3 = Vec3::new(1.0, 0.56, 0.26);
/// A flame is metres long, so close to it the light rises slowly.
const REHEAT_SOFT_M2: f32 = 5.0;
/// Reheats farther away than this light nothing that could be made out.
const REHEAT_REACH_M: f32 = 4_000.0;
/// As far from below a reheat the ground is drawn with its light, metres.
/// Two engines at the greatest height leave less than `LEAST` there.
const GROUND_REACH_M: f32 = 300.0;

/// Light that is no longer worth a lamp, on the scale where 1 gives half of
/// the brightest place.
const LEAST: f32 = 0.004;
/// A lamp counts in full once it is this much stronger than the first one
/// left out, so that none switches on or off while something moves.
const CLEAR_LEAD: f32 = 1.6;

/// Where the airbase is in a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BasePlace {
    /// Middle of its runway at field level, camera-relative metres.
    pub middle_rel_m: Vec3,
    /// Direction of the runway in x and z.
    pub along: [f32; 2],
    /// `Layout::lamps_moved_m` of the field.
    pub moved_m: [f32; 4],
}

/// One lamp.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lamp {
    at_rel_m: Vec3,
    /// Light at one metre.
    power: Vec3,
    soft_m2: f32,
    /// Where a flood light looks along the ground; it lights nothing behind.
    faces: Option<Vec3>,
}

impl Lamp {
    /// Light at `p` on a surface that faces the lamp.
    fn at(&self, p: Vec3) -> Vec3 {
        let d = self.at_rel_m - p;
        let r2 = d.length_squared();
        let aim = self.faces.map_or(1.0, |f| {
            let t = ((-d.dot(f) / r2.sqrt().max(1e-3) + 0.15) / 0.70).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        });
        self.power * (aim / (r2 + self.soft_m2))
    }
}

/// What `near_lamps.frag` takes. The default is dark.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NearLamps {
    at: [[f32; 4]; MOST],
    power: [[f32; 4]; MOST],
    count: usize,
    night: f32,
    rim: [f32; 4],
}

impl NearLamps {
    /// True if none burns.
    pub fn dark(&self) -> bool {
        self.count == 0
    }

    /// Whether ground at most `radius_m` from the camera-relative place
    /// `x`, `z` needs the program that has these lamps.
    pub(crate) fn reach_ground(&self, x: f32, z: f32, radius_m: f32) -> bool {
        self.at.iter().take(self.count).any(|l| {
            let far = radius_m + GROUND_REACH_M;
            (l[0] - x).powi(2) + (l[2] - z).powi(2) < far * far
        })
    }

    /// The same for the inside of a cockpit whose up axis is `up`: only what
    /// stands above the sill is lit.
    pub(crate) fn on_the_rim(self, up: Vec3) -> Self {
        Self {
            rim: up.extend(1.0).to_array(),
            ..self
        }
    }

    /// The same sum as the shader's `near_light`.
    pub(crate) fn light(&self, p: Vec3, n: Vec3) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for (at, power) in self.at.iter().zip(&self.power).take(self.count) {
            let d = Vec3::from_slice(at) - p;
            let r2 = d.length_squared().max(1e-6);
            sum += Vec3::from_slice(power) * (n.dot(d).max(0.0) / (r2.sqrt() * (r2 + at[3])));
        }
        seen(sum, self.night)
    }
}

/// Light as the eye takes it, see `near_seen`.
fn seen(sum: Vec3, night: f32) -> Vec3 {
    sum * (night / (1.0 + sum.max_element()))
}

/// The uniforms of `near_lamps.frag` in one program.
#[derive(Debug)]
pub struct NearLampUniforms {
    at: Uniform,
    power: Uniform,
    near: Uniform,
    rim: Uniform,
}

impl NearLampUniforms {
    /// Looks them up; programs without lamps have none.
    pub fn new(program: &Program) -> Self {
        Self {
            at: program.uniform("u_near_at"),
            power: program.uniform("u_near_power"),
            near: program.uniform("u_near"),
            rim: program.uniform("u_near_rim"),
        }
    }

    /// Gives `lamps` to what is drawn next with `program`.
    pub fn set(&self, program: &Program, lamps: &NearLamps) {
        program.set_vec2(&self.near, [lamps.count as f32, lamps.night]);
        if lamps.count > 0 {
            program.set_vec4_array(&self.at, &lamps.at);
            program.set_vec4_array(&self.power, &lamps.power);
            program.set_vec4(&self.rim, lamps.rim);
        }
    }
}

/// A jet's reheat: where its flame is, and how much of it burns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reheat {
    /// Middle of the bright part of the flames, camera-relative metres.
    pub at_rel_m: Vec3,
    /// Engines times how far their reheat is lit.
    pub burning: f32,
    /// Whether it is near enough to the ground to light it.
    pub low: bool,
}

/// The lamp that throws somebody's shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShadowLamp {
    /// Camera-relative metres.
    pub at_rel_m: Vec3,
    /// Light on the ground from everything here, and what is left without
    /// this lamp, as the eye sees both.
    pub with: Vec3,
    pub without: Vec3,
}

/// Everything that shines in one frame.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lamps {
    fixed: Vec<Lamp>,
    reheats: Vec<Lamp>,
    /// Those of them that light the ground.
    low: Vec<Lamp>,
    /// The player's landing light and where the jet is that carries it.
    own: Option<(Beam, Vec3)>,
    night: f32,
    most: usize,
    potato: bool,
}

impl Lamps {
    /// The lamps of a frame lit by `light` from `up` (sine of the height of
    /// sun or moon). Empty by day.
    pub(crate) fn new(
        light: &AirLight,
        up: f32,
        tier: QualityTier,
        base: Option<BasePlace>,
        reheats: impl Iterator<Item = Reheat>,
        own: Option<&OwnLight>,
    ) -> Self {
        let night = night_share(luminance(light.sun) * up.max(0.0) + luminance(light.sky_ambient));
        if night < FAINT {
            return Self::default();
        }
        let near = |b: &BasePlace| b.middle_rel_m.length() < BASE_REACH_M;
        let burning = |r: Reheat| Lamp {
            at_rel_m: r.at_rel_m,
            power: REHEAT_COLOR * (REHEAT_POWER * r.burning),
            soft_m2: REHEAT_SOFT_M2,
            faces: None,
        };
        let lit: Vec<Reheat> = reheats
            .filter(|r| r.burning > 0.02 && r.at_rel_m.length() < REHEAT_REACH_M)
            .collect();
        Self {
            fixed: base.filter(near).map_or_else(Vec::new, |b| base_lamps(&b)),
            low: lit.iter().filter(|r| r.low).copied().map(burning).collect(),
            reheats: lit.into_iter().map(burning).collect(),
            own: own
                .filter(|_| light.lamp.shape[0] > 0.0)
                .map(|o| (light.lamp, o.position_rel_m)),
            night,
            // Potato adds them up at every vertex.
            most: if tier == QualityTier::Potato { 2 } else { MOST },
            potato: tier == QualityTier::Potato,
        }
    }

    /// True if nothing at all shines.
    pub(crate) fn dark(&self) -> bool {
        self.fixed.is_empty() && self.reheats.is_empty() && self.own.is_none()
    }

    /// What burns near the camera, for the ground.
    pub(crate) fn on_ground(&self) -> NearLamps {
        // Far from the camera too: a reheat lights the ground below itself.
        self.pick(self.low.iter().copied(), Vec3::ZERO, MOST, 0.0)
    }

    /// The strongest lamps at `middle`, for a jet whose nose, tail and wing
    /// tips are at `ends`, or a person without any.
    pub(crate) fn near(&self, middle: Vec3, ends: &[Vec3]) -> NearLamps {
        if self.dark() {
            return NearLamps::default();
        }
        let beam = self.beam_as_lamp(middle, ends);
        let all = self.fixed.iter().chain(&self.reheats).copied().chain(beam);
        self.pick(all, middle, self.most, LEAST)
    }

    /// The same without what the jet at `middle` carries itself.
    pub(crate) fn round_the_cockpit(&self, up: Vec3) -> NearLamps {
        // The player's own flame is behind the seat.
        let others = |l: &&Lamp| l.at_rel_m.length() > 18.0;
        let all = self.fixed.iter().chain(self.reheats.iter().filter(others));
        self.pick(all.copied(), Vec3::ZERO, self.most, LEAST)
            .on_the_rim(up)
    }

    /// Whether the jet at `middle` carries the player's landing light, which
    /// does not light the jet itself.
    pub(crate) fn carries_beam(&self, middle: Vec3) -> bool {
        self.own
            .is_some_and(|(_, at)| at.distance_squared(middle) < 0.25)
    }

    /// Potato has no beam in its shaders for jets and people: there it counts
    /// as a lamp with the light that falls on the object on average.
    fn beam_as_lamp(&self, middle: Vec3, ends: &[Vec3]) -> Option<Lamp> {
        let (beam, _) = self.own.filter(|_| self.potato)?;
        if self.carries_beam(middle) {
            return None;
        }
        let sum: f32 = ends.iter().map(|p| beam.strength_towards(*p)).sum();
        let mean = (sum + beam.strength_towards(middle)) / (ends.len() + 1) as f32;
        (mean > 0.0).then(|| Lamp {
            at_rel_m: Vec3::from(beam.at_rel_m),
            power: Vec3::from(beam.color) * (mean / self.night),
            soft_m2: 0.5,
            faces: None,
        })
    }

    /// The `most` strongest of `all` at `p` that give more than `least`.
    fn pick(&self, all: impl Iterator<Item = Lamp>, p: Vec3, most: usize, least: f32) -> NearLamps {
        let mut found: Vec<(f32, Lamp)> = all.map(|l| (l.at(p).max_element(), l)).collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let next = found.get(most).map_or(0.0, |f| f.0);
        let mut out = NearLamps {
            night: self.night,
            ..NearLamps::default()
        };
        for (strength, l) in found.iter().take(most) {
            let far_ahead = (strength / next.max(1e-9) - 1.0) / (CLEAR_LEAD - 1.0);
            let part = far_ahead.clamp(0.0, 1.0)
                * ((strength / least.max(1e-9) - 1.0) / 2.0).clamp(0.0, 1.0);
            if part <= 0.0 {
                break;
            }
            // Flood lights look the same way over a whole jet.
            let full = l.power.max_element() / ((l.at_rel_m - p).length_squared() + l.soft_m2);
            let aim = strength / full.max(1e-9);
            out.at[out.count] = l.at_rel_m.extend(l.soft_m2).to_array();
            out.power[out.count] = (l.power * (aim * part)).extend(0.0).to_array();
            out.count += 1;
        }
        out
    }

    /// The lamp whose light on level ground at `p` is strongest, if it hangs
    /// high enough to throw a shadow there.
    pub(crate) fn shadow_lamp(&self, p: Vec3) -> Option<ShadowLamp> {
        let on_ground = |l: &Lamp| {
            let d = l.at_rel_m - p;
            l.at(p).max_element() * d.y.max(0.0) / d.length().max(1e-3)
        };
        let all = || self.fixed.iter().chain(&self.reheats);
        let sum: f32 = all().map(on_ground).sum();
        let mut most = (0.0, None);
        let mut second = 0.0_f32;
        for l in all() {
            let e = on_ground(l);
            if e > most.0 {
                second = most.0;
                most = (e, Some(l));
            } else {
                second = second.max(e);
            }
        }
        let lamp = most.1.filter(|l| l.at_rel_m.y - p.y > 3.0)?;
        // Between two equal lamps neither shadow shows, so that it does not
        // jump from one side to the other.
        let sure = ((1.0 - second / most.0) / 0.15).clamp(0.0, 1.0);
        let eye = |e: f32| POST_COLOR * (self.night * e / (1.0 + e));
        Some(ShadowLamp {
            at_rel_m: lamp.at_rel_m,
            with: eye(sum),
            without: eye(sum - most.0 * sure),
        })
    }
}

/// The lamps of the base at `place`, as in `base_lights.frag`.
fn base_lamps(place: &BasePlace) -> Vec<Lamp> {
    let [x, z] = place.along;
    let along = Vec3::new(x, 0.0, z);
    let right = Vec3::new(-z, 0.0, x);
    let [base_a, base_l, hangar, tower] = place.moved_m;
    let at = |across: f32, l: f32, h: f32| {
        place.middle_rel_m + right * (across + base_a) + along * (l + base_l) + Vec3::Y * h
    };
    let floods = FLOOD_ALONG_M.map(|l| Lamp {
        at_rel_m: at(FLOOD_ACROSS_M, l, FLOOD_HEIGHT_M),
        power: POST_COLOR * FLOOD_POWER,
        soft_m2: FLOOD_SOFT_M2,
        faces: Some(-right),
    });
    let moved = [hangar, 0.0, 0.0, 0.0, tower, 0.0];
    let posts = std::array::from_fn::<_, { POSTS.len() }, _>(|k| {
        let [across, l, h, power] = POSTS[k];
        Lamp {
            at_rel_m: at(across, l + moved[k], h),
            power: POST_COLOR * power,
            soft_m2: POST_SOFT_M2,
            faces: None,
        }
    });
    floods.into_iter().chain(posts).collect()
}

/// Nose, tail and wing tips of a fighter, for [`Lamps::near`].
pub(crate) fn ends_of_jet(at: Vec3, rotation: Quat) -> [Vec3; 4] {
    [Vec3::Z * 6.0, Vec3::Z * -5.0, Vec3::X * 4.5, Vec3::X * -4.5].map(|p| at + rotation * p)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: BasePlace = BasePlace {
        middle_rel_m: Vec3::new(-100.0, 0.0, 30.0),
        along: [0.0, -1.0],
        moved_m: [0.0; 4],
    };

    fn night() -> AirLight {
        AirLight {
            sun: [0.0; 3],
            sky_ambient: [0.01; 3],
            ..AirLight::default()
        }
    }

    fn lamps(light: &AirLight, tier: QualityTier, reheats: &[Reheat]) -> Lamps {
        Lamps::new(light, 0.0, tier, Some(BASE), reheats.iter().copied(), None)
    }

    /// A place in runway space.
    fn at(across: f32, along: f32) -> Vec3 {
        BASE.middle_rel_m + Vec3::new(across, 1.0, -along)
    }

    #[test]
    fn lamps_stand_where_the_ground_is_lit() {
        let text = include_str!("../../../data/shaders/base_lights.frag");
        for [a, l, h, power] in POSTS {
            let line = format!("vec4({a:.1}, {l:.1}, {h:.1}, {power:.1})");
            assert!(text.contains(&line), "{line}");
        }
        assert!(text.contains(&format!("FLOOD_ACROSS_M = {FLOOD_ACROSS_M:.1};")));
        assert!(text.contains(&format!("FLOOD_HEIGHT_M = {FLOOD_HEIGHT_M:.1};")));
        assert!(text.contains("FLOOD_ALONG_M = vec2(78.0, 200.0);"));
        assert!(text.contains(&format!("lit += {FLOOD_POWER:.1} * beam")));
        assert!(text.contains(&format!("(r2 + {FLOOD_SOFT_M2:.1})")));
        assert!(text.contains(&format!("(r2 + {POST_SOFT_M2:.1})")));
        assert!(text.contains("POST_COLOR = vec3(1.0, 0.88, 0.70);"));
    }

    #[test]
    fn by_day_nothing_shines() {
        let day = AirLight {
            sun: [0.9; 3],
            sky_ambient: [0.3; 3],
            ..AirLight::default()
        };
        let flame = Reheat {
            at_rel_m: Vec3::X,
            burning: 2.0,
            low: true,
        };
        let l = Lamps::new(
            &day,
            0.7,
            QualityTier::High,
            Some(BASE),
            [flame].into_iter(),
            None,
        );
        assert!(l.dark());
        assert_eq!(l.near(at(186.0, 66.0), &[]), NearLamps::default());
        assert_eq!(l.on_ground(), NearLamps::default());
        assert!(l.shadow_lamp(at(186.0, 66.0)).is_none());
    }

    #[test]
    fn a_stand_is_lit_from_behind_and_above() {
        let l = lamps(&night(), QualityTier::High, &[]);
        let p = at(186.0, 66.0);
        let near = l.near(p, &[]);
        assert!(!near.dark());
        // The flood lights are across the apron, away from the runway.
        let (behind, ahead) = (near.light(p, Vec3::X), near.light(p, Vec3::NEG_X));
        assert!(behind.x > 0.3 && ahead.x < 0.05, "{behind} {ahead}");
        assert!(near.light(p, Vec3::Y).x > 0.15);
        assert!(near.light(p, Vec3::NEG_Y).x < 0.01);
        // Far out on the runway it is dark.
        assert!(l.near(at(0.0, 800.0), &[]).light(p, Vec3::Y).x < 0.02);
    }

    #[test]
    fn light_never_jumps_on_the_way_along_the_apron() {
        for tier in [QualityTier::Potato, QualityTier::High] {
            let l = lamps(&night(), tier, &[]);
            let up_and_back = (Vec3::X + Vec3::Y).normalize();
            let light = |along: f32| {
                let p = at(125.0, along);
                l.near(p, &[]).light(p, up_and_back).x
            };
            let mut last = light(-300.0);
            for step in 1..=2400 {
                let now = light(-300.0 + 0.25 * step as f32);
                assert!((now - last).abs() < 0.02, "{tier:?} {step}: {last} {now}");
                last = now;
            }
        }
    }

    #[test]
    fn a_reheat_lights_what_is_near_it_in_its_own_colour() {
        let flame = Reheat {
            at_rel_m: at(0.0, 900.0),
            burning: 1.0,
            low: true,
        };
        let l = lamps(&night(), QualityTier::High, &[flame]);
        let p = at(0.0, 912.0);
        let lit = l.near(p, &[]).light(p, Vec3::Z);
        assert!(lit.x > 0.4 && lit.z < 0.4 * lit.x, "{lit}");
        let ground = l.on_ground();
        assert!(!ground.dark());
        // Its light has ended where the ground is drawn without it.
        let at_flame = |far: f32| (flame.at_rel_m.x + far, flame.at_rel_m.z);
        let ((x, z), (out_x, _)) = (at_flame(250.0), at_flame(320.0));
        assert!(ground.reach_ground(x, z, 0.0) && !ground.reach_ground(out_x, z, 0.0));
        assert!(ground.reach_ground(out_x, z, 30.0));
        let edge = flame.at_rel_m + Vec3::new(GROUND_REACH_M, -100.0, 0.0);
        assert!(ground.light(edge, Vec3::Y).x < LEAST);
        // On the ground it is the strongest, but too low to throw a shadow.
        assert!(l.shadow_lamp(p - Vec3::Y).is_none());
        // The flame of the player's own jet does not reach into the cockpit.
        let own = Reheat {
            at_rel_m: Vec3::Z * 16.0,
            burning: 1.0,
            low: true,
        };
        let l = Lamps::new(
            &night(),
            0.0,
            QualityTier::High,
            None,
            [own].into_iter(),
            None,
        );
        assert!(l.round_the_cockpit(Vec3::Y).dark());
    }

    #[test]
    fn the_strongest_lamp_throws_the_shadow() {
        let l = lamps(&night(), QualityTier::High, &[]);
        let p = at(190.0, 80.0) - Vec3::Y;
        let s = l.shadow_lamp(p).expect("a flood light is near");
        assert!((s.at_rel_m - (at(219.0, 78.0) + Vec3::Y * 16.0)).length() < 0.1);
        assert!(s.without.x < 0.6 * s.with.x, "{s:?}");
        // Half way between two lamps no shadow is left to jump.
        let s = l.shadow_lamp(at(190.0, 0.0) - Vec3::Y);
        assert!(s.is_none_or(|s| s.without.x > 0.9 * s.with.x), "{s:?}");
    }

    #[test]
    fn potato_turns_the_landing_light_into_a_lamp_for_others() {
        use sortie_core::ramp::LandingLight;
        let own = OwnLight {
            setting: LandingLight::Taxi,
            position_rel_m: Vec3::new(0.0, 2.0, 0.0),
            rotation: Quat::IDENTITY,
            gear_down: 1.0,
            reheat: 0.0,
            agl_m: 2.0,
        };
        let mut light = night();
        light.lamp = Beam::of(&own, Vec3::new(0.0, -1.0, 3.0), 0.01);
        let l = Lamps::new(
            &light,
            0.0,
            QualityTier::Potato,
            None,
            [].into_iter(),
            Some(&own),
        );
        let ahead = Vec3::new(1.0, 1.0, 25.0);
        assert!(l.near(ahead, &[]).light(ahead, Vec3::NEG_Z).x > 0.3);
        assert!(l.near(-ahead, &[]).dark(), "nothing behind the lamp");
        assert!(l.near(own.position_rel_m, &[]).dark(), "nor on the jet");
    }
}
