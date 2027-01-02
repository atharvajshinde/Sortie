//! Radar scanning, IR seeker evaluation, AIM-120 launch zones, and RWR threat detection.

use glam::{DQuat, DVec3};

use crate::aircraft::AircraftState;
use crate::missile::{
    ActiveMissile, Dlz, IrAircraftSource, MissileSpec, MissileTrack, SeekerStatus, evaluate_seeker,
};
use crate::radar_missile::{SEEKER_RANGE_M, launch_zone};
use crate::sensors::{RadarContactSim, SensorTarget, has_terrain_los, scan_radar};
use crate::ship_defence::{self, Crew, ship_id};
use crate::stores::MissileMake;
use crate::systems::{FLAME_SEEN_M, Panel, RadarHealth, RadarMode, Radios, Switch, Track};

use super::{CombatAircraft, CombatWorld, PLAYER_ID, RwrThreatSim};

/// A warning receiver hears a ship's radar from farther than it sees, metres.
const RWR_HEARS_SHIP_M: f64 = 35_000.0;

/// Share of an AIM-120's reach at which the computer fires it.
const AI_REACH_SHARE: f64 = 0.7;

impl CombatWorld {
    /// Scans real non-player aircraft inside the player's forward radar cone with terrain LOS.
    pub fn player_radar_contacts<F>(
        &self,
        locked_id: Option<u32>,
        ground_height_m: &F,
    ) -> Vec<RadarContactSim>
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        // An unarmed jet has no radar either.
        if !p.airframe.armed() || !p.radar.sees_jets() {
            return Vec::new();
        }
        let targets: Vec<SensorTarget> = self
            .aircraft
            .iter()
            .filter(|a| a.id != PLAYER_ID)
            .map(CombatAircraft::sensor_target)
            .collect();
        let st = &p.state;
        let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
        let volume = p.radar_volume(locked_id.is_some());
        let mut seen = scan_radar(pos, vel, att, &targets, locked_id, &volume, ground_height_m);
        // What it lost a moment ago stays where it should be now.
        for t in p.radar.tracks() {
            if seen.iter().any(|c| c.id == t.id) {
                continue;
            }
            let Some(ac) = self.aircraft_by_id(t.id).filter(|a| a.is_alive()) else {
                continue;
            };
            let rel = t.at(self.sim_time_s) - pos;
            let range_m = rel.length().max(1.0);
            let body = att.conjugate() * rel;
            let azimuth_rad = body.y.atan2(body.x);
            if azimuth_rad.abs() > volume.side_rad {
                continue;
            }
            seen.push(RadarContactSim {
                id: t.id,
                azimuth_rad,
                elevation_rad: (-body.z).atan2(body.x.hypot(body.y)),
                range_m,
                closure_mps: -(t.vel_ned_mps - vel).dot(rel / range_m),
                locked: locked_id == Some(t.id),
                friendly: ac.friendly,
                jammed: false,
                remembered: true,
            });
        }
        // All its energy is on one target, so it sees no other.
        if p.radar.mode == RadarMode::Single && seen.iter().any(|c| c.locked) {
            seen.retain(|c| c.locked);
        }
        seen
    }

    /// Whether the player's radar can lead an AIM-120 to this aircraft now.
    pub fn player_can_guide<F>(&self, id: u32, ground_height_m: &F) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        let target = self.aircraft_by_id(id);
        target.is_some_and(|t| Self::radar_sees(self.player(), t, ground_height_m))
    }

    /// Lets the radar of person `idx` look and its warning receiver listen, a
    /// few times a second.
    pub(super) fn sense<F>(&mut self, idx: usize, panel: &Panel, ground_height_m: &F, dt_s: f64)
    where
        F: Fn(f64, f64) -> f64,
    {
        let ac = &mut self.aircraft[idx];
        ac.radar.step(panel, &ac.state.systems.electrics, dt_s);
        if !ac.radar.looks_now(dt_s) || !ac.airframe.armed() || !ac.is_player {
            return;
        }
        let time_s = self.sim_time_s;
        let p = &self.aircraft[idx];
        let mut seen: Vec<Track> = Vec::new();
        let mut link: Vec<Track> = Vec::new();
        let linked = self.nav.radios.answers
            && !panel.on(Switch::DatalinkPower)
            && !panel.on(Switch::DatalinkMode);
        let mut grabbed = None;
        for eye in &self.aircraft {
            let own = eye.id == p.id;
            let to = p.state.att.conjugate() * (eye.state.pos_ned_m - p.state.pos_ned_m);
            let helps = own && p.radar.sees_jets()
                || !own
                    && linked
                    && eye.friendly == p.friendly
                    && eye.is_manned()
                    && Radios::antenna_reaches(panel, to);
            if !helps {
                continue;
            }
            let targets: Vec<SensorTarget> = (self.aircraft.iter())
                .filter(|a| a.id != eye.id && a.id != p.id)
                .filter(|a| own || a.friendly != p.friendly)
                .map(CombatAircraft::sensor_target)
                .collect();
            let st = &eye.state;
            let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
            let volume = eye.radar_volume(false);
            let found = scan_radar(pos, vel, att, &targets, None, &volume, ground_height_m);
            for c in found.iter().filter(|c| !c.jammed) {
                let Some(t) = targets.iter().find(|t| t.id == c.id) else {
                    continue;
                };
                let track = Track {
                    id: t.id,
                    pos_ned_m: t.pos_ned_m,
                    vel_ned_mps: t.vel_ned_mps,
                    at_s: time_s,
                };
                if own {
                    grabbed = grabbed.or((!t.friendly).then_some(t.id));
                    seen.push(track);
                } else if !link.iter().any(|l| l.id == t.id) {
                    link.push(track);
                }
            }
        }
        let threats = self.player_rwr_threats(ground_height_m);
        let heard = threats.iter().map(|t| t.level + 1).max().unwrap_or(0);
        let ac = &mut self.aircraft[idx];
        ac.radar.remember(&seen, link, grabbed, time_s);
        ac.defence.heard = heard;
    }

    /// Whether the player's sensor for flames sees this missile.
    fn sees_flame(&self, m: &ActiveMissile) -> bool {
        let p = self.player();
        let rel = p.state.pos_ned_m - m.pos_ned_m;
        p.defence.sees_flames
            && m.shooter_id != p.id
            && m.motor_burning
            && rel.length() < FLAME_SEEN_M
            && m.vel_ned_mps.dot(rel) > 0.0
    }

    /// Whether something on aircraft `idx` knows of a missile that comes.
    pub(super) fn knows_of_missile(&self, idx: usize) -> bool {
        let ac = &self.aircraft[idx];
        ac.defence.hears && self.missiles.iter().any(|m| m.is_heard_by(ac.id))
            || ac.is_player && self.missiles.iter().any(|m| self.sees_flame(m))
    }

    /// Evaluates the player's rail-mounted AIM-9 seeker against real aircraft that it can see.
    pub fn player_seeker<F>(
        &self,
        locked_id: Option<u32>,
        master_arm: bool,
        ground_height_m: &F,
    ) -> SeekerStatus
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        let sources: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();
        evaluate_seeker(
            self.infrared_spec(p),
            PLAYER_ID,
            p.state.pos_ned_m,
            p.state.vel_ned_mps,
            p.state.att,
            locked_id,
            &sources,
            master_arm && p.armament.powered && p.armament.seeker_is_cold(),
            p.aim9_count,
            &self.clouds,
            ground_height_m,
        )
    }

    /// Whether the radar of `own` sees `target` now.
    pub(super) fn radar_sees<F>(
        own: &CombatAircraft,
        target: &CombatAircraft,
        ground_height_m: &F,
    ) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        let st = &own.state;
        let one = [target.sensor_target()];
        let (pos, vel, att) = (st.pos_ned_m, st.vel_ned_mps, st.att);
        let volume = own.radar_volume(true);
        own.is_alive()
            && own.radar.sees_jets()
            && scan_radar(pos, vel, att, &one, None, &volume, ground_height_m)
                .iter()
                .any(|c| !c.jammed)
    }

    /// The infrared missile that this jet fires.
    pub fn infrared_spec(&self, own: &CombatAircraft) -> &MissileSpec {
        match own.airframe.missiles() {
            MissileMake::American => &self.aim9_spec,
            MissileMake::Indian => &self.indian_specs[0],
        }
    }

    /// The radar missile that this jet fires.
    pub fn radar_spec(&self, own: &CombatAircraft) -> &MissileSpec {
        match own.airframe.missiles() {
            MissileMake::American => &self.aim120_spec,
            MissileMake::Indian => &self.indian_specs[1],
        }
    }

    /// Launch zone of an AIM-120 from `own` against `target`, and whether the
    /// target is inside it.
    fn aim120_zone(&self, own: &CombatAircraft, target: &AircraftState) -> (Dlz, bool) {
        let (spec, own) = (self.radar_spec(own), &own.state);
        let rel = target.pos_ned_m - own.pos_ned_m;
        let range = rel.length().max(1.0);
        let closure = -(target.vel_ned_mps - own.vel_ned_mps).dot(rel / range);
        // It climbs or dives to the target, so the air halfway counts.
        let altitude_m = -0.5 * (own.pos_ned_m.z + target.pos_ned_m.z);
        let speed = own.vel_ned_mps.length();
        let zone = launch_zone(spec, altitude_m, speed, closure);
        (zone, (zone.r_min_m..=zone.r_max_m).contains(&range))
    }

    /// Whether `own` has an AIM-120 and `target` is on its radar, well inside
    /// the missile's reach.
    pub fn good_aim120_shot<F>(
        &self,
        own: &CombatAircraft,
        target: &CombatAircraft,
        ground_height_m: &F,
    ) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        if own.aim120_count == 0 {
            return false;
        }
        let (zone, _) = self.aim120_zone(own, &target.state);
        let range = (target.state.pos_ned_m - own.state.pos_ned_m).length();
        range > zone.r_min_m
            && range < AI_REACH_SHARE * zone.r_max_m
            && Self::radar_sees(own, target, ground_height_m)
    }

    /// The person whose radar follows this aircraft alone, which it hears.
    pub(super) fn follower_of(&self, aircraft_id: u32) -> Option<u32> {
        let follows = |a: &&CombatAircraft| {
            a.is_manned()
                && a.radar.health == RadarHealth::On
                && a.radar.mode == RadarMode::Single
                && a.radar.follows == Some(aircraft_id)
        };
        self.aircraft.iter().find(follows).map(|a| a.id)
    }

    /// The nearest radar missile whose seeker the warning receiver of this
    /// aircraft hears, NED metres.
    pub fn heard_missile(&self, aircraft_id: u32) -> Option<DVec3> {
        let own = self.aircraft_by_id(aircraft_id)?.state.pos_ned_m;
        let far = |p: &DVec3| (*p - own).length_squared();
        self.missiles
            .iter()
            .filter(|m| m.is_heard_by(aircraft_id))
            .map(|m| m.pos_ned_m)
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Launch zone of the player's AIM-120s against the locked target, and
    /// whether to shoot now.
    pub fn player_aim120_zone(&self, locked_id: Option<u32>, master_arm: bool) -> (Dlz, bool) {
        let p = self.player();
        let target = locked_id.and_then(|id| self.aircraft_by_id(id));
        let Some(t) = target.filter(|t| t.is_alive() && p.aim120_count > 0) else {
            return (Dlz::default(), false);
        };
        let (zone, inside) = self.aim120_zone(p, &t.state);
        (zone, inside && master_arm)
    }

    /// The player's newest AIM-120 on its way: whether its own seeker is on,
    /// and the seconds until then, or until it arrives.
    pub fn player_aim120_clock(&self) -> Option<(bool, f64)> {
        let mine = |m: &&ActiveMissile| m.shooter_id == PLAYER_ID && m.track != MissileTrack::Lost;
        let (m, g) = self
            .missiles
            .iter()
            .filter(mine)
            .filter_map(|m| Some((m, m.radar?)))
            .next_back()?;
        let rel = g.believed_pos_ned_m - m.pos_ned_m;
        let range = rel.length().max(1.0);
        let closing = (m.vel_ned_mps - g.believed_vel_ned_mps).dot(rel / range);
        let to_go = if g.active {
            range
        } else {
            range - SEEKER_RANGE_M
        };
        Some((g.active, to_go.max(0.0) / closing.max(50.0)))
    }

    /// Computes live RWR threats heard by the player from hostile radar emitters
    /// with unobstructed terrain LOS, and from the seekers of AIM-120s. Passive
    /// IR missiles (AIM-9) emit no radar and do not trigger launch warnings.
    pub fn player_rwr_threats<F>(&self, ground_height_m: &F) -> Vec<RwrThreatSim>
    where
        F: Fn(f64, f64) -> f64,
    {
        let p = self.player();
        let att_inv = p.state.att.conjugate();
        let mut out = Vec::new();
        if !p.defence.hears {
            return self.flames_seen(att_inv);
        }
        // First, because the display has room for only so many.
        let told = |m: &&ActiveMissile| p.defence.tells_launch && m.is_heard_by(PLAYER_ID);
        for m in self.missiles.iter().filter(told) {
            let rel = att_inv * (m.pos_ned_m - p.state.pos_ned_m);
            out.push(RwrThreatSim {
                azimuth_rad: rel.y.atan2(rel.x),
                strength: (1.0 - rel.length() / SEEKER_RANGE_M).clamp(0.3, 0.95),
                level: 2,
                symbol: *b"M ",
            });
        }
        out.extend(self.flames_seen(att_inv));
        let time_s = self.sim_time_s + self.wind_ahead_s;
        for (i, s) in self.ships.iter().enumerate() {
            let at = ship_defence::radar_ned_m(s, time_s);
            let rel = at - p.state.pos_ned_m;
            if !p.defence.shows_ships
                || !ship_defence::hostile(s, p.friendly)
                || rel.length() > RWR_HEARS_SHIP_M
                || !has_terrain_los(p.state.pos_ned_m, at, ground_height_m)
            {
                continue;
            }
            let body = att_inv * rel;
            let follows = self.crews.get(i).and_then(Crew::follows) == Some(PLAYER_ID);
            let fired = |m: &ActiveMissile| m.shooter_id == ship_id(i) && m.is_heard_by(PLAYER_ID);
            out.push(RwrThreatSim {
                azimuth_rad: body.y.atan2(body.x),
                strength: (1.0 - rel.length() / RWR_HEARS_SHIP_M).clamp(0.15, 0.95),
                level: u8::from(follows || self.missiles.iter().any(fired)),
                symbol: *b"S ",
            });
        }
        for a in &self.aircraft {
            if a.friendly || !a.is_alive() {
                continue;
            }
            let rel_ned = a.state.pos_ned_m - p.state.pos_ned_m;
            let dist = rel_ned.length();
            if !(1.0..=35_000.0).contains(&dist) {
                continue;
            }
            if !has_terrain_los(p.state.pos_ned_m, a.state.pos_ned_m, ground_height_m) {
                continue;
            }
            let rel_body = att_inv * rel_ned;
            let az = rel_body.y.atan2(rel_body.x);
            let strength = (1.0 - dist / 35_000.0).clamp(0.15, 0.95);
            // Enemy radar looking at player within ~35 deg inside 14 km -> Track, else Search.
            let enemy_to_player = (-rel_ned) / dist;
            let enemy_fwd = (a.state.att * DVec3::X).normalize();
            // It cannot track what it does not see.
            let echo = p.echo();
            let echoes =
                dist < a.radar_range_m() * echo.range_share(rel_ned) && !echo.hides_range(dist);
            let tracking = enemy_fwd.dot(enemy_to_player) > 0.82 && dist < 14_000.0 && echoes;
            out.push(RwrThreatSim {
                azimuth_rad: az,
                strength,
                level: if tracking { 1 } else { 0 },
                symbol: (a.airframe.spec.systems.radar.as_ref()).map_or(*b"A ", |r| r.symbol()),
            });
        }
        out
    }

    /// Missiles that the player's sensor for flames sees and nothing hears.
    fn flames_seen(&self, att_inv: DQuat) -> Vec<RwrThreatSim> {
        let own = self.player().state.pos_ned_m;
        (self.missiles.iter())
            .filter(|m| self.sees_flame(m) && !m.is_heard_by(PLAYER_ID))
            .map(|m| {
                let rel = att_inv * (m.pos_ned_m - own);
                RwrThreatSim {
                    azimuth_rad: rel.y.atan2(rel.x),
                    strength: (1.0 - rel.length() / FLAME_SEEN_M).clamp(0.3, 0.95),
                    level: 2,
                    symbol: *b"F ",
                }
            })
            .collect()
    }
}
