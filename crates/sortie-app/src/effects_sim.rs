//! Visual particle-trail emitter converting [`CombatWorld`] state into
//! batched camera-relative [`EffectScene`] tracers and billboards.

use glam::{DVec3, Vec3};
use sortie_render::color::Rgba8;
use sortie_render::effects::{BillboardParticle, EffectScene, Ribbon, TracerStreak};
use sortie_sim::aircraft::AircraftState;
use sortie_sim::combat::{CombatAircraft, CombatTickEvents, CombatWorld, ExplosionKind};
use sortie_sim::frames;

use crate::contrails::{Contrails, Shown, Source, add_band};
use crate::drawn::Blend;

/// One persistent world-space smoke / dust / fire puff.
#[derive(Debug, Clone, Copy)]
struct SmokePuff {
    pos_render_m: DVec3,
    vel_render_mps: DVec3,
    radius_m: f32,
    grow_rate_mps: f32,
    age_s: f32,
    lifetime_s: f32,
    base_rgb: [u8; 3],
    base_alpha: u8,
    additive: bool,
}

impl SmokePuff {
    /// How dense it still is, `0..=1`.
    fn alpha(&self) -> f32 {
        let life = (self.age_s / self.lifetime_s.max(0.01)).clamp(0.0, 1.0);
        f32::from(self.base_alpha) / 255.0 * (1.0 - life).powf(1.25)
    }

    /// The same as a point of the smoke that a missile draws behind it.
    fn in_band(&self, camera_m: DVec3) -> Shown {
        Shown {
            rel_m: (self.pos_render_m - camera_m).as_vec3(),
            half_m: self.radius_m,
            alpha: self.alpha(),
            joined: true,
            smoke: Some(self.base_rgb),
        }
    }
}

/// What the ground is made of, as far as dust goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Water,
    /// Bare earth, scrub and ripe fields.
    Loose,
    /// Grass, woods and concrete.
    Firm,
}

/// Maintains transient smoke, dust, fire and explosion trails for rendering.
#[derive(Debug)]
pub struct CombatEffects {
    puffs: Vec<SmokePuff>,
    /// Smoke of missiles, oldest first, with the missile that left it.
    trails: Vec<(u64, SmokePuff)>,
    contrails: Contrails,
    emit_accum_s: f32,
    /// Time since wrecks on the ground last smoked.
    wreck_accum_s: f32,
    /// Time since crashed jets last burned or tore up the ground.
    crash_accum_s: f32,
    /// Aircraft whose guns fired since the last frame.
    firing: Vec<u32>,
    /// Counts frames, to make the muzzle flash flicker.
    flicker: u32,
}

/// Shape of the puffs that one strike throws up.
struct Burst {
    count: u32,
    /// Speed up and to the sides, m/s.
    up_mps: f64,
    out_mps: f64,
    radius_m: f32,
    grow_rate_mps: f32,
    lifetime_s: f32,
    rgb: [u8; 3],
    alpha: u8,
}

/// Dry ground and water thrown up, and smoke of a wreck.
const DUST: [u8; 3] = [168, 150, 124];
/// The thin dust that a jet stirs up is paler than what a bomb throws.
const WAKE_DUST: [u8; 3] = [200, 186, 164];
const SPRAY: [u8; 3] = [226, 234, 238];
const SOOT: [u8; 3] = [40, 38, 38];
/// Where the exhaust leaves a jet, metres behind its middle.
const NOZZLE_BEHIND_M: f32 = 7.0;
/// Time between two puffs of a steady trail, seconds.
const EMIT_S: f32 = 0.032;
/// Puffs of flame of a burning jet for each of these.
const FLAMES: u32 = 3;
/// A jet lower than this stirs up the ground, metres, and one faster than
/// sound does so from this much higher (both set by eye).
const WAKE_M: f64 = 24.0;
const WAKE_SHOCK_M: f64 = 22.0;
/// Wrecks farther than this do not smoke, metres.
const WRECK_SMOKE_M: f64 = 15_000.0;
/// Sparks from metal on a hard surface, each time it scrapes.
const SPARKS: u32 = 6;
/// Time between two puffs of a crashed jet, how long it burns before it only
/// smoulders, and how long the water foams over it, seconds (set by eye).
const CRASH_EMIT_S: f32 = 0.05;
const BURNS_S: f64 = 150.0;
const FOAMS_S: f64 = 25.0;
/// A fire has blackened a wreck after this time, seconds.
const BLACK_S: f64 = 25.0;

/// Whether a jet touches ground or water.
fn has_come_down(s: &AircraftState) -> bool {
    s.agl_m < 4.0 || s.gear.crashed
}

/// How black the fire has made a wreck, `0..=1`.
pub fn burnt(ac: &CombatAircraft) -> f32 {
    if ac.is_alive() || ac.state.gear.over_water || !has_come_down(&ac.state) {
        return 0.0;
    }
    (ac.destroyed_age_s / BLACK_S).clamp(0.0, 1.0) as f32
}

impl Default for CombatEffects {
    fn default() -> Self {
        Self::new()
    }
}

impl CombatEffects {
    /// Creates an empty particle emitter.
    pub fn new() -> Self {
        Self {
            trails: Vec::new(),
            puffs: Vec::with_capacity(512),
            contrails: Contrails::default(),
            emit_accum_s: 0.0,
            wreck_accum_s: 0.0,
            crash_accum_s: 0.0,
            firing: Vec::new(),
            flicker: 0,
        }
    }

    /// Clears all lingering trails (e.g. on mission restart).
    pub fn clear(&mut self) {
        self.puffs.clear();
        self.trails.clear();
        self.contrails.clear();
        self.firing.clear();
        self.emit_accum_s = 0.0;
    }

    /// Moves the contrails on with the wind, and lets every jet leave one
    /// where the air allows it. `cirrus` is the share of the sky under ice
    /// clouds, which shows how moist the upper air is.
    pub fn update_contrails(
        &mut self,
        world: &CombatWorld,
        ground_height_m: &impl Fn(f64, f64) -> f64,
        cirrus: f64,
        blend: Blend,
        dt_s: f32,
    ) {
        let sources = world.aircraft.iter().map(|ac| {
            let drawn = blend.aircraft(ac);
            let tail = frames::sim_quat_to_render_gltf(drawn.att) * (Vec3::NEG_Z * NOZZLE_BEHIND_M);
            Source {
                id: ac.id,
                nozzle_m: drawn.render_pos_m() + tail.as_dvec3(),
                drift_mps: frames::ned_to_render_vec(
                    world.known_wind(drawn.pos_ned_m, ground_height_m),
                ),
                running: ac.is_alive() && ac.state.engine.running,
            }
        });
        self.contrails.update(sources, cirrus, dt_s.clamp(0.0, 0.1));
    }

    /// Advances existing puffs and emits fresh ones from `world` and what
    /// happened in it since the last frame. `blend` places their sources;
    /// `ground` is the height of the ground at `(x, z)` and `surface` its kind.
    pub fn update(
        &mut self,
        world: &CombatWorld,
        events: &CombatTickEvents,
        ground: &impl Fn(f64, f64) -> f64,
        surface: &impl Fn(DVec3) -> Surface,
        blend: Blend,
        dt_s: f32,
    ) {
        let dt = dt_s.clamp(0.0, 0.1);
        let trails = self.trails.iter_mut().map(|t| &mut t.1);
        for p in self.puffs.iter_mut().chain(trails) {
            p.pos_render_m += p.vel_render_mps * f64::from(dt);
            p.vel_render_mps *= (1.0 - f64::from(dt) * 1.4).max(0.0);
            p.radius_m += p.grow_rate_mps * dt;
            p.age_s += dt;
        }
        self.puffs.retain(|p| p.age_s < p.lifetime_s);
        self.trails.retain(|(_, p)| p.age_s < p.lifetime_s);
        self.strikes(events, &|at| surface(at) == Surface::Water);
        self.firing.clear();
        for p in &world.projectiles {
            if p.age_s <= f64::from(dt) + 0.002 && !self.firing.contains(&p.shooter_id) {
                self.firing.push(p.shooter_id);
            }
        }
        self.flicker = self.flicker.wrapping_add(1);
        self.wreck_accum_s += dt;
        if self.wreck_accum_s >= 0.3 {
            self.wreck_accum_s = 0.0;
            self.wreck_smoke(world);
        }
        self.crash_accum_s += dt;
        if self.crash_accum_s >= CRASH_EMIT_S {
            self.crash_accum_s = 0.0;
            self.crashes(world, ground, surface);
            self.scrapes(events, surface);
        }

        // 2. Continuous Mach-2 AIM-9 rocket-motor smoke trails placed every ~7.5 m along path
        // (runs every frame independent of `emit_accum_s` so trails never look dotted).
        for m in &world.missiles {
            if m.motor_burning {
                // The whole way since the last frame, which may be several ticks.
                let p1 = frames::ned_to_render_pos(blend.missile(m));
                let flown_s = f64::from(dt).min(m.age_s);
                let p0 = p1 - frames::ned_to_render_vec(m.vel_ned_mps) * flown_s;
                let seg_len = (p1 - p0).length();
                let spacing_m = 7.5_f64;
                let count = ((seg_len / spacing_m).ceil() as usize).clamp(1, 8);
                for i in 1..=count {
                    let frac = i as f64 / count as f64;
                    let pos_r = p0.lerp(p1, frac);
                    let puff = SmokePuff {
                        pos_render_m: pos_r,
                        vel_render_mps: DVec3::new(0.0, 1.2, 0.0),
                        radius_m: 1.45,
                        grow_rate_mps: 2.0,
                        age_s: 0.0,
                        lifetime_s: 2.8,
                        base_rgb: [232, 234, 238],
                        base_alpha: 185,
                        additive: false,
                    };
                    self.trails.push((m.id, puff));
                }
            }
        }

        self.emit_accum_s += dt;
        if self.emit_accum_s < EMIT_S {
            return;
        }
        self.emit_accum_s = 0.0;

        // 1. Aircraft damage smoke, engine fire, and dust and spray under low jets.
        for ac in &world.aircraft {
            let drawn = blend.aircraft(ac);
            let pos_r = drawn.render_pos_m();
            let rot = frames::sim_quat_to_render_gltf(drawn.att);
            // A jet on the ground burns as a wreck does.
            let g = &ac.state.gear;
            let swims = g.over_water && ac.state.agl_m < 3.0;
            let lies = swims || (!ac.is_alive() && has_come_down(&ac.state));
            // A slow jet leaves its smoke in one place, where it adds up.
            let slides = has_come_down(&ac.state) && !g.weight_on_wheels;
            let thin = if slides {
                0.12
            } else {
                (ac.state.tas_mps / 90.0).clamp(0.3, 1.0)
            };
            if !lies && (ac.damage.smoking || ac.damage.on_fire) {
                let tail = pos_r + (rot * Vec3::new(0.0, 0.0, -5.5)).as_dvec3();
                self.push_puff(SmokePuff {
                    pos_render_m: tail,
                    vel_render_mps: DVec3::new(0.0, 4.0, 0.0),
                    radius_m: if ac.damage.destroyed { 4.2 } else { 2.4 },
                    grow_rate_mps: 3.6,
                    age_s: 0.0,
                    lifetime_s: 3.2,
                    base_rgb: [36, 36, 38],
                    base_alpha: (190.0 * thin) as u8,
                    additive: false,
                });
            }
            if self.firing.contains(&ac.id) {
                // Gun gas, left behind along the fuselage.
                let (muzzle, _) = muzzle_render_m(world, &drawn);
                self.push_puff(SmokePuff {
                    pos_render_m: muzzle,
                    vel_render_mps: frames::ned_to_render_vec(drawn.vel_ned_mps) * 0.35,
                    radius_m: 0.35,
                    grow_rate_mps: 2.2,
                    age_s: 0.0,
                    lifetime_s: 0.7,
                    base_rgb: [206, 204, 200],
                    base_alpha: 70,
                    additive: false,
                });
            }
            if !lies && ac.damage.on_fire {
                let tail = pos_r + (rot * Vec3::new(0.0, 0.1, -4.6)).as_dvec3();
                // Laid along the way since the last ones, so that a fast jet
                // drags one flame and not a row of balls.
                let way = frames::ned_to_render_vec(drawn.vel_ned_mps) * f64::from(EMIT_S);
                for k in 0..FLAMES {
                    self.push_puff(SmokePuff {
                        pos_render_m: tail - way * (f64::from(k) / f64::from(FLAMES)),
                        vel_render_mps: DVec3::new(0.0, 2.5, 0.0),
                        radius_m: 2.8,
                        grow_rate_mps: 1.4,
                        age_s: 0.0,
                        lifetime_s: 0.35,
                        base_rgb: [255, 130, 32],
                        base_alpha: 120,
                        additive: true,
                    });
                }
            }
            if ac.is_alive() {
                self.ground_wake(&drawn, ac.state.mach, ground, surface);
            }
        }

        // 3. Burning IR flare smoke puffs.
        for fl in &world.flares {
            let pos_r = frames::ned_to_render_pos(blend.flare(fl));
            self.push_puff(SmokePuff {
                pos_render_m: pos_r,
                vel_render_mps: DVec3::new(0.0, 1.2, 0.0),
                radius_m: 1.0,
                grow_rate_mps: 1.8,
                age_s: 0.0,
                lifetime_s: 1.8,
                base_rgb: [224, 222, 214],
                base_alpha: 135,
                additive: false,
            });
        }
    }

    /// Dust or spray torn up behind a jet that flies fast and very low.
    fn ground_wake(
        &mut self,
        jet: &AircraftState,
        mach: f64,
        ground: &impl Fn(f64, f64) -> f64,
        surface: &impl Fn(DVec3) -> Surface,
    ) {
        let vel = frames::ned_to_render_vec(jet.vel_ned_mps);
        let speed = vel.x.hypot(vel.z);
        let reach_m = WAKE_M + if mach > 1.0 { WAKE_SHOCK_M } else { 0.0 };
        let under = jet.render_pos_m();
        let height_m = under.y - ground(under.x, under.z);
        if speed < 90.0 || !(2.5..reach_m).contains(&height_m) {
            return;
        }
        let along = DVec3::new(vel.x, 0.0, vel.z) / speed;
        let aside = DVec3::new(-along.z, 0.0, along.x);
        // The wake needs a moment to reach the ground.
        let behind = under - along * (5.0 + 0.5 * height_m);
        let (rgb, alpha) = match surface(behind) {
            Surface::Water => (SPRAY, 150.0),
            Surface::Loose => (WAKE_DUST, 120.0),
            Surface::Firm => return,
        };
        let strength = (1.0 - height_m / reach_m) * (speed / 220.0).min(1.0);
        // Two pairs, so that no gaps show at speed.
        for (side, back) in [(-1.0, 0.0), (1.0, 0.0), (-1.0, 0.5), (1.0, 0.5)] {
            let gap_m = back * speed * f64::from(EMIT_S);
            let mut at = behind - along * gap_m + aside * (side * 3.2);
            at.y = ground(at.x, at.z) + 0.8;
            self.push_puff(SmokePuff {
                pos_render_m: at,
                vel_render_mps: along * (0.10 * speed)
                    + aside * (side * 7.0)
                    + DVec3::Y * (2.0 + 6.0 * strength),
                radius_m: 1.9,
                grow_rate_mps: 3.8,
                age_s: 0.0,
                lifetime_s: 1.7,
                base_rgb: rgb,
                base_alpha: (alpha * strength.sqrt()) as u8,
                additive: false,
            });
        }
    }

    /// Sparks, dust, spray and the cloud of a bomb.
    fn strikes(&mut self, events: &CombatTickEvents, wet: &impl Fn(DVec3) -> bool) {
        let on_jets = events.gun_hits.iter().map(|h| h.pos_ned_m);
        for at in on_jets.chain(events.target_hits.iter().copied()) {
            let at = frames::ned_to_render_pos(at);
            self.push_puff(SmokePuff {
                pos_render_m: at,
                vel_render_mps: DVec3::ZERO,
                radius_m: 0.9,
                grow_rate_mps: 9.0,
                age_s: 0.0,
                lifetime_s: 0.14,
                base_rgb: [255, 224, 150],
                base_alpha: 255,
                additive: true,
            });
            self.push_puff(SmokePuff {
                pos_render_m: at,
                vel_render_mps: DVec3::Y,
                radius_m: 0.6,
                grow_rate_mps: 2.4,
                age_s: 0.0,
                lifetime_s: 0.7,
                base_rgb: [96, 92, 88],
                base_alpha: 150,
                additive: false,
            });
        }
        for hit in &events.ground_impacts {
            let at = frames::ned_to_render_pos(hit.pos_ned_m);
            let rgb = if wet(at) { SPRAY } else { DUST };
            let burst = Burst {
                count: 1,
                up_mps: 7.0,
                out_mps: 0.6,
                radius_m: 0.7,
                grow_rate_mps: 2.6,
                lifetime_s: 1.5,
                rgb,
                alpha: 190,
            };
            self.throw_up(at, &burst);
        }
        for r in &events.bomb_results {
            let at = frames::ned_to_render_pos(r.impact.pos_ned_m);
            let rgb = if wet(at) { SPRAY } else { DUST };
            let small = Burst {
                count: 6,
                up_mps: 14.0,
                out_mps: 5.0,
                radius_m: 2.0,
                grow_rate_mps: 3.0,
                lifetime_s: 2.5,
                rgb,
                alpha: 190,
            };
            if !r.impact.armed {
                self.throw_up(at, &small);
                continue;
            }
            // A skirt of dust along the ground, and a column over it.
            let skirt = Burst {
                count: 14,
                up_mps: 6.0,
                out_mps: 38.0,
                radius_m: 7.0,
                grow_rate_mps: 6.0,
                lifetime_s: 6.0,
                ..small
            };
            let column = Burst {
                count: 12,
                up_mps: 52.0,
                out_mps: 7.0,
                radius_m: 7.0,
                grow_rate_mps: 4.5,
                lifetime_s: 9.0,
                rgb: SOOT,
                alpha: 205,
            };
            self.throw_up(at, &skirt);
            self.throw_up(at, &column);
        }
    }

    /// Throws `burst` up from the ground at `at`. The directions are spread
    /// evenly and turned by where it struck, so no two look alike.
    fn throw_up(&mut self, at: DVec3, burst: &Burst) {
        let turn = (at.x * 0.37 + at.z * 0.71).rem_euclid(std::f64::consts::TAU);
        for k in 0..burst.count {
            // Golden angle: an even spread for any count.
            let a = turn + f64::from(k) * 2.399_963;
            let level = f64::from(k + 1) / f64::from(burst.count);
            let vel = DVec3::new(
                a.cos() * burst.out_mps,
                burst.up_mps * (0.35 + 0.65 * level),
                a.sin() * burst.out_mps,
            );
            self.push_puff(SmokePuff {
                pos_render_m: at + DVec3::Y * 0.5,
                vel_render_mps: vel,
                radius_m: burst.radius_m,
                grow_rate_mps: burst.grow_rate_mps,
                age_s: 0.0,
                lifetime_s: burst.lifetime_s,
                base_rgb: burst.rgb,
                base_alpha: burst.alpha,
                additive: false,
            });
        }
    }

    /// Flames and smoke of jets that came down, and foam where one sinks.
    fn crashes(
        &mut self,
        world: &CombatWorld,
        ground: &impl Fn(f64, f64) -> f64,
        surface: &impl Fn(DVec3) -> Surface,
    ) {
        let from = world.player().state.pos_ned_m;
        for (k, ac) in world.shown_wrecks().into_iter().enumerate() {
            let s = &ac.state;
            if s.pos_ned_m.distance(from) > WRECK_SMOKE_M || !has_come_down(s) {
                continue;
            }
            let at = s.render_pos_m();
            let age_s = ac.destroyed_age_s;
            // Wrecks take turns, so that many together cost no more.
            let turn = self.flicker.wrapping_add(k as u32);
            let spread = |n: u32| f64::from(turn.wrapping_mul(n) % 7) / 3.0 - 1.0;
            if s.gear.over_water || surface(at) == Surface::Water {
                if age_s < FOAMS_S {
                    self.push_puff(SmokePuff {
                        pos_render_m: at.with_y(ground(at.x, at.z) + 0.4)
                            + DVec3::new(spread(3) * 4.0, 0.0, spread(5) * 4.0),
                        vel_render_mps: DVec3::Y * 1.2,
                        radius_m: 1.6,
                        grow_rate_mps: 1.5,
                        age_s: 0.0,
                        lifetime_s: 2.4,
                        base_rgb: SPRAY,
                        base_alpha: 120,
                        additive: false,
                    });
                }
                continue;
            }
            let along = s.att * DVec3::new(spread(3) * 4.5 - 1.5, spread(5) * 1.8, 0.0);
            let along = along.with_z(0.0);
            let seat = at + frames::ned_to_render_vec(along);
            let burns = (1.0 - age_s / BURNS_S).clamp(0.0, 1.0) as f32;
            if burns > 0.0 {
                self.push_puff(SmokePuff {
                    pos_render_m: seat + DVec3::Y * 0.8,
                    vel_render_mps: DVec3::new(0.8, 4.0 + 2.5 * spread(4), 0.4),
                    radius_m: 0.7 + 0.8 * burns,
                    grow_rate_mps: 0.5,
                    age_s: 0.0,
                    lifetime_s: 0.4 + 0.25 * burns,
                    base_rgb: [255, 116, 30],
                    base_alpha: 120,
                    additive: true,
                });
            }
            if turn.is_multiple_of(3) {
                self.push_puff(SmokePuff {
                    pos_render_m: seat + DVec3::Y * 2.0,
                    vel_render_mps: DVec3::new(3.0, 9.0 + 8.0 * f64::from(burns), 1.5),
                    radius_m: 1.6 + 1.4 * burns,
                    grow_rate_mps: 1.5 + 1.2 * burns,
                    age_s: 0.0,
                    lifetime_s: 4.0 + 3.5 * burns,
                    base_rgb: SOOT,
                    base_alpha: 20 + (24.0 * burns) as u8,
                    additive: false,
                });
            }
        }
    }

    /// Dust, sparks or spray where a jet slides over the ground or hits it.
    fn scrapes(&mut self, events: &CombatTickEvents, surface: &impl Fn(DVec3) -> Surface) {
        let mut shown: Option<u32> = None;
        for (id, hit) in &events.impacts {
            if shown == Some(*id) || (hit.speed_mps < 1.0 && hit.rubbed_j_per_kg < 0.5) {
                continue;
            }
            shown = Some(*id);
            let at = frames::ned_to_render_pos(hit.pos_ned_m);
            let ground = surface(at);
            if ground == Surface::Water && hit.speed_mps < 1.0 && hit.rubbed_j_per_kg < 2.0 {
                continue;
            }
            let hard = ((hit.speed_mps - 5.0) / 25.0).clamp(0.0, 1.0);
            let (rgb, alpha) = match ground {
                Surface::Water => (SPRAY, 80),
                Surface::Loose => (DUST, 170),
                Surface::Firm => (WAKE_DUST, 90),
            };
            let up = if ground == Surface::Water { 11.0 } else { 3.5 };
            let burst = Burst {
                count: 2 + (10.0 * hard) as u32,
                up_mps: up + 20.0 * hard,
                out_mps: 3.0 + 16.0 * hard,
                radius_m: 1.1 + 3.0 * hard as f32,
                grow_rate_mps: 2.6,
                lifetime_s: 1.6 + 2.0 * hard as f32,
                rgb,
                alpha,
            };
            self.throw_up(at, &burst);
            if ground == Surface::Firm {
                // Sparks: small, many, and quickly gone.
                for k in 0..SPARKS {
                    let a = at.x * 3.1 + at.z * 1.7 + f64::from(k) * 2.399_963;
                    let out = 2.0 + 1.2 * f64::from(k);
                    self.push_puff(SmokePuff {
                        pos_render_m: at + DVec3::Y * 0.1,
                        vel_render_mps: DVec3::new(a.cos() * out, 1.5 + out * 0.6, a.sin() * out),
                        radius_m: 0.09,
                        grow_rate_mps: 0.1,
                        age_s: 0.0,
                        lifetime_s: 0.16 + 0.05 * k as f32,
                        base_rgb: [255, 196, 104],
                        base_alpha: 255,
                        additive: true,
                    });
                }
            }
        }
    }

    /// One puff from every wreck on the ground.
    fn wreck_smoke(&mut self, world: &CombatWorld) {
        let from = world.player().state.pos_ned_m;
        for t in world.ground_targets.iter().filter(|t| t.destroyed()) {
            if t.pos_ned_m.distance(from) > WRECK_SMOKE_M {
                continue;
            }
            let at = frames::ned_to_render_pos(t.pos_ned_m);
            self.push_puff(SmokePuff {
                pos_render_m: at + DVec3::Y * 1.5,
                // The puffs slow down, so they start fast.
                vel_render_mps: DVec3::new(3.0, 13.0, 1.5),
                radius_m: 1.8,
                grow_rate_mps: 1.6,
                age_s: 0.0,
                lifetime_s: 5.0,
                base_rgb: SOOT,
                base_alpha: 170,
                additive: false,
            });
        }
    }

    fn push_puff(&mut self, puff: SmokePuff) {
        if self.puffs.len() >= 900 {
            self.puffs.remove(0);
        }
        self.puffs.push(puff);
    }

    /// The smoke of each missile as the points of a band, oldest first.
    fn smoke_lines(&self, camera_m: DVec3) -> Vec<Vec<Shown>> {
        let mut lines: Vec<(u64, Vec<Shown>)> = Vec::new();
        for (missile, puff) in &self.trails {
            let shown = puff.in_band(camera_m);
            match lines.iter_mut().find(|l| l.0 == *missile) {
                Some((_, line)) => line.push(shown),
                None => lines.push((*missile, vec![shown])),
            }
        }
        for (_, line) in &mut lines {
            // A band is flat: cut off at full strength, its end is a hard edge
            // for whoever looks along it.
            let last = line.len() - 1;
            line[0].alpha = 0.0;
            line[last].alpha = 0.0;
        }
        lines.into_iter().map(|l| l.1).collect()
    }

    /// Builds a camera-relative [`EffectScene`] snapshot for rendering.
    pub fn build_effect_scene(
        &self,
        world: &CombatWorld,
        blend: Blend,
        camera_pos_m: DVec3,
    ) -> EffectScene {
        let mut tracers = Vec::with_capacity(world.projectiles.len() / 4 + 8);
        let mut particles = Vec::with_capacity(
            self.puffs.len()
                + world.missiles.len() * 2
                + world.flares.len() * 2
                + world.explosions.len() * 6,
        );

        // 1. High-priority layered explosions FIRST so Potato's particle cap never drops them.
        for exp in &world.explosions {
            let rel = (frames::ned_to_render_pos(exp.pos_ned_m) - camera_pos_m).as_vec3();
            let t = (exp.age_s / exp.duration_s.max(0.1)).clamp(0.0, 1.0) as f32;
            let r0 = exp.radius_m as f32;
            let grow = 0.35 + 1.15 * t.sqrt();

            // Outer dark smoke cloud (lingers longest). A bomb's cloud is made
            // of the dust it throws up instead.
            let dense = if exp.kind == ExplosionKind::Bomb {
                90.0
            } else {
                215.0
            };
            let smoke_a = ((1.0 - t).powf(0.8) * dense) as u8;
            particles.push(BillboardParticle {
                pos_rel_m: rel + Vec3::new(0.0, t * r0 * 0.45, 0.0),
                radius_m: r0 * grow * 1.25,
                color: Rgba8([34, 30, 28, smoke_a]),
                additive: false,
            });

            // Orange-red fireball (fades over first 75% of duration).
            let fire_f = (1.0 - t / 0.78).clamp(0.0, 1.0);
            if fire_f > 0.02 {
                particles.push(BillboardParticle {
                    pos_rel_m: rel,
                    radius_m: r0 * (0.4 + 0.85 * t.sqrt()),
                    color: Rgba8([255, 118, 28, (fire_f * 250.0) as u8]),
                    additive: true,
                });
            }

            // White-gold flash core (first 38% of duration).
            let flash_f = (1.0 - t / 0.38).clamp(0.0, 1.0);
            if flash_f > 0.02 {
                particles.push(BillboardParticle {
                    pos_rel_m: rel,
                    radius_m: r0 * (0.25 + 0.55 * t.sqrt()),
                    color: Rgba8([255, 246, 200, (flash_f * 255.0) as u8]),
                    additive: true,
                });
            }
        }

        // 2. M61A1 burning 20 mm tracers as crisp elongated glowing streaks.
        for p in &world.projectiles {
            if p.tracer_remaining_s <= 0.0 {
                continue;
            }
            let head_r = frames::ned_to_render_pos(blend.projectile(p));
            let vel_r = frames::ned_to_render_vec(p.vel_ned_mps);
            // The streak is what the round flies in 22 ms, but it grows out of
            // the muzzle, which moves on with the jet.
            let flown_s = blend.age_s(p.age_s).min(0.022);
            let carried = world
                .aircraft_by_id(p.shooter_id)
                .filter(|_| p.age_s < 0.1)
                .map_or(DVec3::ZERO, |a| {
                    frames::ned_to_render_vec(a.state.vel_ned_mps)
                });
            let tail_r = head_r - (vel_r - carried) * flown_s;
            let rel_head = (head_r - camera_pos_m).as_vec3();
            let rel_tail = (tail_r - camera_pos_m).as_vec3();
            let dist = rel_head.length();
            if dist > 4_500.0 {
                continue;
            }
            // Thin beside the cockpit, wide enough to see far away.
            let width = (0.035 + dist * 0.0007).clamp(0.035, 0.75);
            tracers.push(TracerStreak {
                start_rel_m: rel_tail,
                end_rel_m: rel_head,
                half_width_m: width,
                color: Rgba8([255, 224, 128, 255]),
            });
        }

        // Muzzle flash, a new shape every frame.
        for ac in &world.aircraft {
            if !self.firing.contains(&ac.id) {
                continue;
            }
            let (muzzle, ahead) = muzzle_render_m(world, &blend.aircraft(ac));
            let rel = (muzzle - camera_pos_m).as_vec3();
            let jitter = 0.75 + 0.25 * f32::from((self.flicker * 7 % 5) as u8) / 4.0;
            for (along_m, radius_m, color) in [
                (0.25_f32, 0.42_f32, [255, 170, 70, 190]),
                (0.7, 0.30, [255, 196, 110, 170]),
                (0.15, 0.20, [255, 246, 214, 255]),
            ] {
                particles.push(BillboardParticle {
                    pos_rel_m: rel + ahead * along_m * jitter,
                    radius_m: radius_m * jitter,
                    color: Rgba8(color),
                    additive: true,
                });
            }
        }

        let mut bodies: Vec<Ribbon> = Vec::with_capacity(world.missiles.len() * 2);
        // 3. Active AIM-9 missile body streak + bright rocket motor plume.
        for m in &world.missiles {
            let head_r = frames::ned_to_render_pos(blend.missile(m));
            let vel_r = frames::ned_to_render_vec(m.vel_ned_mps);
            let dir = vel_r.try_normalize().unwrap_or(DVec3::NEG_Z);
            let rel_head = (head_r - camera_pos_m).as_vec3();
            let rel_tail = ((head_r - dir * 3.2) - camera_pos_m).as_vec3();
            bodies.extend(missile_glint(rel_tail, rel_head));
            if m.motor_burning {
                particles.push(BillboardParticle {
                    pos_rel_m: rel_tail,
                    radius_m: 2.0,
                    color: Rgba8([255, 196, 92, 245]),
                    additive: true,
                });
                particles.push(BillboardParticle {
                    pos_rel_m: rel_tail,
                    radius_m: 0.9,
                    color: Rgba8([255, 248, 224, 255]),
                    additive: true,
                });
            }
        }

        // 4. Burning IR flare cores (crisp white-amber glow).
        for fl in &world.flares {
            let rel = (frames::ned_to_render_pos(blend.flare(fl)) - camera_pos_m).as_vec3();
            let intensity = (fl.ir_strength() / 2.6).clamp(0.0, 1.0) as f32;
            particles.push(BillboardParticle {
                pos_rel_m: rel,
                radius_m: 1.7 * (0.5 + 0.5 * intensity),
                color: Rgba8([255, 200, 90, (230.0 * intensity) as u8]),
                additive: true,
            });
            particles.push(BillboardParticle {
                pos_rel_m: rel,
                radius_m: 0.75 * (0.5 + 0.5 * intensity),
                color: Rgba8([255, 252, 232, (255.0 * intensity) as u8]),
                additive: true,
            });
        }

        // 5. Persistent smoke / dust / fire puffs (lowest priority if Potato cap trims).
        let mut ribbons = self.contrails.ribbons(camera_pos_m);
        let contrails = ribbons.len();
        for line in self.smoke_lines(camera_pos_m) {
            add_band(&line, &mut ribbons);
        }
        // Where there are too many, the oldest smoke goes first.
        ribbons[contrails..].reverse();
        // The band joins the puffs of a missile. They stay as a faint core, for
        // whoever looks along it.
        let trails = self.trails.iter().map(|t| (&t.1, 0.25));
        for (pf, share) in self.puffs.iter().map(|p| (p, 1.0)).chain(trails) {
            let rel = (pf.pos_render_m - camera_pos_m).as_vec3();
            let a = (pf.alpha() * share * 255.0) as u8;
            if a < 4 {
                continue;
            }
            particles.push(BillboardParticle {
                pos_rel_m: rel,
                radius_m: pf.radius_m,
                color: Rgba8([pf.base_rgb[0], pf.base_rgb[1], pf.base_rgb[2], a]),
                additive: pf.additive,
            });
        }

        EffectScene {
            tracers,
            particles,
            ribbons: [bodies, ribbons].concat(),
            ..EffectScene::default()
        }
    }
}

/// The bright body of a missile, soft on all sides: it leaves the rail right
/// beside a camera on the wing, where a cut edge would show.
fn missile_glint(tail: Vec3, head: Vec3) -> [Ribbon; 2] {
    let middle = 0.5 * (tail + head);
    let side = (head - tail).cross(middle).normalize_or(Vec3::Y) * 0.4;
    let [bright, gone] = [255, 0].map(|a| Rgba8([240, 244, 248, a]));
    [(tail, gone, middle, bright), (middle, bright, head, gone)].map(|(a, from, b, to)| Ribbon {
        ends_rel_m: [a, b],
        sides_m: [side; 2],
        colors: [from, to],
        additive: true,
        smoke: false,
    })
}

/// Muzzle of `drawn`'s gun and the way it points, render world.
fn muzzle_render_m(world: &CombatWorld, drawn: &AircraftState) -> (DVec3, Vec3) {
    let at = drawn.att * DVec3::from_array(world.gun_spec.muzzle_body_m);
    let ahead = frames::ned_to_render_vec(drawn.att * DVec3::X).as_vec3();
    (frames::ned_to_render_pos(drawn.pos_ned_m + at), ahead)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_sim::bombs::BombImpact;
    use sortie_sim::combat::BombResult;
    use sortie_sim::gun::GroundImpact;

    fn bomb(armed: bool) -> CombatTickEvents {
        let impact = BombImpact {
            shooter_id: 1,
            pos_ned_m: DVec3::new(100.0, 50.0, -10.0),
            armed,
            aimed: true,
        };
        CombatTickEvents {
            bomb_results: vec![BombResult {
                impact,
                miss_m: None,
                destroyed: 0,
            }],
            ..CombatTickEvents::default()
        }
    }

    #[test]
    fn the_smoke_of_a_missile_is_one_band() {
        let mut fx = CombatEffects::new();
        for k in 0..100 {
            let puff = |x: f64| SmokePuff {
                pos_render_m: DVec3::new(f64::from(k) * 7.5, x, 0.0),
                vel_render_mps: DVec3::ZERO,
                radius_m: 1.45,
                grow_rate_mps: 2.0,
                age_s: 0.5,
                lifetime_s: 2.8,
                base_rgb: [232, 234, 238],
                base_alpha: 185,
                additive: false,
            };
            fx.trails.push((1, puff(0.0)));
            fx.trails.push((2, puff(40.0)));
        }
        let mut both = Vec::new();
        for line in fx.smoke_lines(DVec3::Z * 60.0) {
            assert_eq!((line[0].alpha, line[99].alpha), (0.0, 0.0), "soft ends");
            assert!(line[1..99].iter().all(|p| p.alpha > 0.1));
            add_band(&line, &mut both);
        }
        assert_eq!(both.len(), 198);
        for w in both
            .windows(2)
            .filter(|w| w[0].ends_rel_m[1].y == w[1].ends_rel_m[0].y)
        {
            assert_eq!(w[0].ends_rel_m[1], w[1].ends_rel_m[0], "no gap");
        }
        assert!(both.iter().all(|r| r.smoke && r.sides_m[0].length() > 1.4));
    }

    #[test]
    fn a_live_bomb_throws_up_more_than_a_dud() {
        let puffs = |armed| {
            let mut fx = CombatEffects::new();
            fx.strikes(&bomb(armed), &|_| false);
            fx.puffs.len()
        };
        assert!(puffs(true) > 3 * puffs(false) && puffs(false) > 0);
    }

    #[test]
    fn a_low_pass_raises_spray_or_dust_but_not_from_concrete() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let spec =
            sortie_sim::aircraft::AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron"))
                .expect("f16c");
        let puffs = |height_m: f64, mach: f64, kind: Surface| {
            let at = DVec3::new(0.0, 0.0, -height_m);
            let jet = AircraftState::airborne(&spec, at, 0.0, 240.0, 0.65, 0.8);
            let mut fx = CombatEffects::new();
            fx.ground_wake(&jet, mach, &|_, _| 0.0, &|_| kind);
            fx.puffs
        };
        assert_eq!(puffs(12.0, 0.8, Surface::Water)[0].base_rgb, SPRAY);
        assert_eq!(puffs(12.0, 0.8, Surface::Loose)[0].base_rgb, WAKE_DUST);
        assert!(puffs(12.0, 0.8, Surface::Firm).is_empty());
        assert!(puffs(35.0, 0.8, Surface::Loose).is_empty());
        assert!(!puffs(35.0, 1.1, Surface::Loose).is_empty());
    }

    #[test]
    fn rounds_raise_dust_on_land_and_spray_on_water() {
        let hit = GroundImpact {
            shooter_id: 1,
            pos_ned_m: DVec3::ZERO,
            vel_ned_mps: DVec3::X,
        };
        let events = CombatTickEvents {
            ground_impacts: vec![hit],
            ..CombatTickEvents::default()
        };
        for (wet, rgb) in [(false, DUST), (true, SPRAY)] {
            let mut fx = CombatEffects::new();
            fx.strikes(&events, &|_| wet);
            assert_eq!(fx.puffs[0].base_rgb, rgb);
        }
    }
}
