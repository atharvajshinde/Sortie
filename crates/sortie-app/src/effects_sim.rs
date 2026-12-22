//! Visual particle-trail emitter converting [`CombatWorld`] state into
//! batched camera-relative [`EffectScene`] tracers and billboards.

use glam::{DVec3, Vec3};
use sortie_render::color::Rgba8;
use sortie_render::effects::{BillboardParticle, EffectScene, TracerStreak};
use sortie_sim::combat::CombatWorld;
use sortie_sim::frames;

use crate::drawn::Blend;

/// One persistent world-space smoke / vapor / fire puff.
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

/// Maintains transient smoke, contrail, fire and explosion trails for rendering.
#[derive(Debug)]
pub struct CombatEffects {
    puffs: Vec<SmokePuff>,
    emit_accum_s: f32,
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
            puffs: Vec::with_capacity(512),
            emit_accum_s: 0.0,
        }
    }

    /// Clears all lingering trails (e.g. on mission restart).
    pub fn clear(&mut self) {
        self.puffs.clear();
        self.emit_accum_s = 0.0;
    }

    /// Advances existing puffs and emits fresh smoke/contrail/fire puffs from `world`,
    /// where `blend` draws their sources.
    pub fn update(&mut self, world: &CombatWorld, blend: Blend, dt_s: f32) {
        let dt = dt_s.clamp(0.0, 0.1);
        for p in &mut self.puffs {
            p.pos_render_m += p.vel_render_mps * f64::from(dt);
            p.vel_render_mps *= (1.0 - f64::from(dt) * 1.4).max(0.0);
            p.radius_m += p.grow_rate_mps * dt;
            p.age_s += dt;
        }
        self.puffs.retain(|p| p.age_s < p.lifetime_s);

        // 2. Continuous Mach-2 AIM-9 rocket-motor smoke trails placed every ~7.5 m along path
        // (runs every frame independent of `emit_accum_s` so trails never look dotted).
        for m in &world.missiles {
            if m.motor_burning {
                let p0 = frames::ned_to_render_pos(m.prev_pos_ned_m);
                let p1 = frames::ned_to_render_pos(m.pos_ned_m);
                let behind = p1 - frames::ned_to_render_pos(blend.missile(m));
                let (p0, p1) = (p0 - behind, p1 - behind);
                let seg_len = (p1 - p0).length();
                let spacing_m = 7.5_f64;
                let count = ((seg_len / spacing_m).ceil() as usize).clamp(1, 8);
                for i in 1..=count {
                    let frac = i as f64 / count as f64;
                    let pos_r = p0.lerp(p1, frac);
                    self.push_puff(SmokePuff {
                        pos_render_m: pos_r,
                        vel_render_mps: DVec3::new(0.0, 1.2, 0.0),
                        radius_m: 1.45,
                        grow_rate_mps: 2.0,
                        age_s: 0.0,
                        lifetime_s: 2.8,
                        base_rgb: [232, 234, 238],
                        base_alpha: 185,
                        additive: false,
                    });
                }
            }
        }

        self.emit_accum_s += dt;
        if self.emit_accum_s < 0.032 {
            return;
        }
        self.emit_accum_s = 0.0;

        // 1. Aircraft damage smoke, engine fire, high-G wingtip vapor and high-altitude contrails.
        for ac in &world.aircraft {
            let drawn = blend.aircraft(ac);
            let pos_r = drawn.render_pos_m();
            let rot = frames::sim_quat_to_render_gltf(drawn.att);
            if ac.damage.smoking || ac.damage.on_fire {
                let tail = pos_r + (rot * Vec3::new(0.0, 0.0, -5.5)).as_dvec3();
                self.push_puff(SmokePuff {
                    pos_render_m: tail,
                    vel_render_mps: DVec3::new(0.0, 4.0, 0.0),
                    radius_m: if ac.damage.destroyed { 4.2 } else { 2.4 },
                    grow_rate_mps: 3.6,
                    age_s: 0.0,
                    lifetime_s: 3.2,
                    base_rgb: [36, 36, 38],
                    base_alpha: 190,
                    additive: false,
                });
            }
            if ac.damage.on_fire {
                let tail = pos_r + (rot * Vec3::new(0.0, 0.1, -4.6)).as_dvec3();
                self.push_puff(SmokePuff {
                    pos_render_m: tail,
                    vel_render_mps: DVec3::new(0.0, 2.5, 0.0),
                    radius_m: 2.8,
                    grow_rate_mps: 1.4,
                    age_s: 0.0,
                    lifetime_s: 0.35,
                    base_rgb: [255, 130, 32],
                    base_alpha: 245,
                    additive: true,
                });
            }
            // High-altitude contrails (> 7,000 m) or high-G wingtip vapor (> 4.5 G).
            if ac.is_alive() && (ac.state.altitude_m() > 7_000.0 || ac.state.nz_g.abs() > 4.5) {
                for side in [-1.0_f32, 1.0_f32] {
                    let tip = pos_r + (rot * Vec3::new(4.7 * side, 0.0, -1.6)).as_dvec3();
                    self.push_puff(SmokePuff {
                        pos_render_m: tip,
                        vel_render_mps: DVec3::ZERO,
                        radius_m: 0.85,
                        grow_rate_mps: 1.5,
                        age_s: 0.0,
                        lifetime_s: if ac.state.altitude_m() > 7_000.0 {
                            4.5
                        } else {
                            0.85
                        },
                        base_rgb: [236, 240, 246],
                        base_alpha: 115,
                        additive: false,
                    });
                }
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

    fn push_puff(&mut self, puff: SmokePuff) {
        if self.puffs.len() >= 900 {
            self.puffs.remove(0);
        }
        self.puffs.push(puff);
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

            // Outer dark smoke cloud (lingers longest).
            let smoke_a = ((1.0 - t).powf(0.8) * 215.0) as u8;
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
            // Draw a ~22 ms streak tail so rounds read crisply at 60 fps.
            let tail_r = head_r - vel_r * 0.022;
            let rel_head = (head_r - camera_pos_m).as_vec3();
            let rel_tail = (tail_r - camera_pos_m).as_vec3();
            let dist = rel_head.length();
            if dist > 4_500.0 {
                continue;
            }
            let width = (0.14 + dist * 0.00055).clamp(0.14, 0.75);
            tracers.push(TracerStreak {
                start_rel_m: rel_tail,
                end_rel_m: rel_head,
                half_width_m: width,
                color: Rgba8([255, 224, 128, 255]),
            });
        }

        // 3. Active AIM-9 missile body streak + bright rocket motor plume.
        for m in &world.missiles {
            let head_r = frames::ned_to_render_pos(blend.missile(m));
            let vel_r = frames::ned_to_render_vec(m.vel_ned_mps);
            let dir = vel_r.try_normalize().unwrap_or(DVec3::NEG_Z);
            let rel_head = (head_r - camera_pos_m).as_vec3();
            let rel_tail = ((head_r - dir * 3.2) - camera_pos_m).as_vec3();
            tracers.push(TracerStreak {
                start_rel_m: rel_tail,
                end_rel_m: rel_head,
                half_width_m: 0.28,
                color: Rgba8([240, 244, 248, 255]),
            });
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

        // 5. Persistent smoke / contrail / fire puffs (lowest priority if Potato cap trims).
        for pf in &self.puffs {
            let rel = (pf.pos_render_m - camera_pos_m).as_vec3();
            let life_frac = (pf.age_s / pf.lifetime_s.max(0.01)).clamp(0.0, 1.0);
            let fade = (1.0 - life_frac).powf(1.25);
            let a = (f32::from(pf.base_alpha) * fade) as u8;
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

        EffectScene { tracers, particles }
    }
}
