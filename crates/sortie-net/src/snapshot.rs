//! The fast state the server sends 30 times a second: one exact record of
//! the receiver's own aircraft, and a compact one for everything else.

use glam::{DQuat, DVec3};
use sortie_core::breakup::Sections;
use sortie_sim::aircraft::AircraftState;
use sortie_sim::bombs::Bomb;
use sortie_sim::combat::CombatAircraft;
use sortie_sim::ejection::{Ejection, Verdict};
use sortie_sim::fbw::FbwMode;
use sortie_sim::missile::{ActiveMissile, MissileTrack};
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{KNOB_FULL, Panel, Switch};

use crate::cockpit::SystemsRecord;
use crate::protocol::POS;
use crate::wire::WireError;
use crate::wire::bits::{BitReader, BitWriter};
use crate::wire::quant::{Signed, read_att, read_unit, write_att, write_unit};

/// Largest deflection the surface fields can hold, radians.
const SURFACE_MAX_RAD: f64 = 0.7;
const VEL: Signed = Signed {
    bits: 16,
    per_unit: 32.0,
};
/// Missiles pass Mach 2.5 at launch speed plus their own.
const MISSILE_VEL: Signed = Signed {
    bits: 17,
    per_unit: 32.0,
};
const OMEGA: Signed = Signed {
    bits: 13,
    per_unit: 400.0,
};
/// The nosewheel turns up to 1.55 radians.
const STEER: Signed = Signed {
    bits: 6,
    per_unit: 20.0,
};
const SURFACE: Signed = Signed {
    bits: 6,
    per_unit: 31.0 / SURFACE_MAX_RAD,
};

/// What others need to draw, hear and aim at an aircraft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RemoteRecord {
    /// Entity.
    pub id: u16,
    /// NED metres.
    pub pos_ned_m: DVec3,
    /// NED m/s.
    pub vel_ned_mps: DVec3,
    /// Body to NED.
    pub att: DQuat,
    /// Body rates, rad/s.
    pub omega_body_rad_s: DVec3,
    /// Stabilator, aileron and rudder, radians.
    pub surfaces_rad: DVec3,
    /// Flaps, airbrake, gear, canopy, nozzle, and the side and main weapon
    /// bays, 0 to 1.
    pub parts: [f64; 7],
    /// Nosewheel, radians.
    pub steer_rad: f64,
    /// Core speed, 0 to 1.
    pub n2: f64,
    /// Afterburner, 0 to 1.
    pub afterburner: f64,
    /// Airframe left, 0 to 1.
    pub hp: f64,
    /// Cannon trigger.
    pub firing: bool,
    /// Damage smoke.
    pub smoking: bool,
    /// Burning.
    pub on_fire: bool,
    /// Shot down.
    pub destroyed: bool,
    /// Weight on the wheels.
    pub on_ground: bool,
    /// Legs of the gear that have folded.
    pub broken: [bool; 3],
    /// Its pilot has left it.
    pub empty: bool,
    /// Parts that have broken off.
    pub torn: Sections,
    /// Bit mask of store slots already spent.
    pub stores_gone: u16,
    /// Just put on the runway: nothing harms it yet.
    pub safe: bool,
    /// It answers when it is asked who it is.
    pub answers: bool,
    /// It hides in the noise of its jammer.
    pub jams: bool,
    /// How its lamps are switched, in the order of [`LAMPS`].
    pub lamps: [u8; LAMPS.len()],
}

/// Switches of the lamps that others see, and the bits for each. A knob is
/// sent in eighths.
pub const LAMPS: [(Switch, u32); 10] = [
    (Switch::ExteriorLights, 1),
    (Switch::LightFlash, 1),
    (Switch::LightStrobe, 2),
    (Switch::LightTail, 1),
    (Switch::LightIdentification, 1),
    (Switch::LightNose, 2),
    (Switch::LandingLight, 2),
    (Switch::LightMaster, 3),
    (Switch::LightFormation, 3),
    (Switch::LightRefuel, 3),
];
/// Bits of all of them.
const LAMP_BITS: usize = 19;

/// How the lamps of a jet are switched; all off without power.
fn lamps_of(ac: &CombatAircraft) -> [u8; LAMPS.len()] {
    let lit = ac.state.systems.electrics.powers(Device::ExteriorLights);
    LAMPS.map(|(s, bits)| {
        let at = ac.last_inputs.panel.at(s);
        let knob = s.is_knob();
        match (lit, knob) {
            (false, _) if s == Switch::LightNose => 2,
            (false, _) => 0,
            (_, true) => (f32::from(at) / f32::from(KNOB_FULL) * 7.0).ceil() as u8,
            _ => at.min((1 << bits) - 1),
        }
    })
}

impl RemoteRecord {
    /// Bits of one record.
    pub const BITS: usize =
        16 + 72 + 48 + 41 + 39 + 18 + 28 + 7 + 5 + 5 + 5 + 4 + 7 + 16 + 6 + 1 + 2 + LAMP_BITS;

    /// Describes an aircraft of the server's world.
    pub fn of(ac: &CombatAircraft, firing: bool) -> Self {
        let s = &ac.state;
        let f = &s.fbw.surfaces;
        Self {
            id: ac.id as u16,
            pos_ned_m: s.pos_ned_m,
            vel_ned_mps: s.vel_ned_mps,
            att: s.att,
            omega_body_rad_s: s.omega_body_rad_s,
            surfaces_rad: DVec3::new(f.stabilator_rad, f.aileron_rad, f.rudder_rad),
            parts: [
                f.flap_frac,
                f.airbrake_frac,
                s.gear.deploy,
                s.canopy_open,
                s.engine.nozzle_open,
                s.bays.open[0],
                s.bays.open[1],
            ],
            steer_rad: s.gear.steer_rad,
            n2: s.engine.n2,
            afterburner: s.engine.afterburner,
            hp: ac.damage.airframe_hp,
            firing,
            smoking: ac.damage.smoking,
            on_fire: ac.damage.on_fire,
            destroyed: ac.damage.destroyed,
            on_ground: s.gear.weight_on_wheels,
            broken: s.gear.broken,
            empty: s.ejection.is_some(),
            torn: s.torn,
            stores_gone: ac.stores.gone_mask() as u16,
            safe: ac.safe,
            answers: ac.answers,
            jams: ac.jams || ac.defence.noise > 0.5,
            lamps: lamps_of(ac),
        }
    }

    fn write(&self, w: &mut BitWriter) {
        w.uint(u64::from(self.id), 16);
        POS.write3(w, self.pos_ned_m);
        VEL.write3(w, self.vel_ned_mps);
        write_att(w, self.att);
        OMEGA.write3(w, self.omega_body_rad_s);
        SURFACE.write3(w, self.surfaces_rad);
        for p in self.parts {
            write_unit(w, p, 4);
        }
        STEER.write(w, self.steer_rad);
        write_unit(w, self.n2, 7);
        write_unit(w, self.afterburner, 5);
        write_unit(w, self.hp, 5);
        for b in [
            self.firing,
            self.smoking,
            self.on_fire,
            self.destroyed,
            self.on_ground,
            self.broken[0],
            self.broken[1],
            self.broken[2],
            self.empty,
        ] {
            w.flag(b);
        }
        w.uint(u64::from(self.torn.bits()), 7);
        w.uint(u64::from(self.stores_gone), 16);
        w.flag(self.safe);
        w.flag(self.answers);
        w.flag(self.jams);
        for (at, (_, bits)) in self.lamps.iter().zip(LAMPS) {
            w.uint(u64::from(*at), bits);
        }
    }

    fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let id = r.u16(16)?;
        let pos_ned_m = POS.read3(r)?;
        let vel_ned_mps = VEL.read3(r)?;
        let att = read_att(r)?;
        let omega_body_rad_s = OMEGA.read3(r)?;
        let surfaces_rad = SURFACE.read3(r)?;
        let mut parts = [0.0; 7];
        for p in &mut parts {
            *p = read_unit(r, 4)?;
        }
        Ok(Self {
            id,
            pos_ned_m,
            vel_ned_mps,
            att,
            omega_body_rad_s,
            surfaces_rad,
            parts,
            steer_rad: STEER.read(r)?,
            n2: read_unit(r, 7)?,
            afterburner: read_unit(r, 5)?,
            hp: read_unit(r, 5)?,
            firing: r.flag()?,
            smoking: r.flag()?,
            on_fire: r.flag()?,
            destroyed: r.flag()?,
            on_ground: r.flag()?,
            broken: [r.flag()?, r.flag()?, r.flag()?],
            empty: r.flag()?,
            torn: Sections::from_bits(r.u8(7)?),
            stores_gone: r.u16(16)?,
            safe: r.flag()?,
            answers: r.flag()?,
            jams: r.flag()?,
            lamps: {
                let mut lamps = [0; LAMPS.len()];
                for (at, (_, bits)) in lamps.iter_mut().zip(LAMPS) {
                    *at = r.u8(bits)?;
                }
                lamps
            },
        })
    }

    /// Puts the switches of its lamps where they stand.
    pub fn put_lamps(&self, panel: &mut Panel) {
        for (at, (s, _)) in self.lamps.iter().zip(LAMPS) {
            let knob = f32::from(*at) / 7.0 * f32::from(KNOB_FULL);
            panel.set(s, if s.is_knob() { knob.round() as u8 } else { *at });
        }
    }

    /// Puts this record into an aircraft's state, for drawing and sensors.
    pub fn apply(&self, s: &mut AircraftState) {
        s.pos_ned_m = self.pos_ned_m;
        s.vel_ned_mps = self.vel_ned_mps;
        s.att = self.att;
        s.omega_body_rad_s = self.omega_body_rad_s;
        let f = &mut s.fbw.surfaces;
        [f.stabilator_rad, f.aileron_rad, f.rudder_rad] = self.surfaces_rad.to_array();
        [
            f.flap_frac,
            f.airbrake_frac,
            s.gear.deploy,
            s.canopy_open,
            s.engine.nozzle_open,
            s.bays.open[0],
            s.bays.open[1],
        ] = self.parts;
        f.gear_frac = s.gear.deploy;
        s.gear.weight_on_wheels = self.on_ground;
        s.gear.steer_rad = self.steer_rad;
        s.gear.broken = self.broken;
        s.torn = self.torn;
        s.ejection = self.empty.then(|| left(s, false));
        s.engine.n2 = self.n2;
        s.engine.afterburner = self.afterburner;
        // A dead engine coasts below idle for a while.
        s.engine.running = self.n2 > 0.5;
    }
}

/// The ejection of a jet that somebody else saw empty: its controls stay as
/// they are known here.
fn left(s: &AircraftState, running: bool) -> Ejection {
    s.ejection.unwrap_or(Ejection {
        verdict: Verdict::Lived,
        throttle: if running { 0.7 } else { 0.0 },
        gear_down: s.gear.deploy > 0.5,
        fbw_mode: FbwMode::Normal,
    })
}

/// A missile in the air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MissileRecord {
    /// Number of the missile.
    pub id: u16,
    /// Aircraft that launched it.
    pub shooter: u16,
    /// Aircraft it follows, 0 for none.
    pub target: u16,
    /// NED metres.
    pub pos_ned_m: DVec3,
    /// NED m/s.
    pub vel_ned_mps: DVec3,
    /// Motor burning.
    pub burning: bool,
    /// True for an active-radar AIM-120C, false for an IR AIM-9M.
    pub radar: bool,
    /// True once a radar missile's own seeker is active (pitbull).
    pub active: bool,
}

impl MissileRecord {
    /// Bits of one record.
    pub const BITS: usize = 48 + 72 + 51 + 3;

    /// Describes a missile of the server's world.
    pub fn of(m: &ActiveMissile) -> Self {
        Self {
            id: m.id as u16,
            shooter: m.shooter_id as u16,
            target: match m.track {
                MissileTrack::Aircraft(id) => id as u16,
                _ => 0,
            },
            pos_ned_m: m.pos_ned_m,
            vel_ned_mps: m.vel_ned_mps,
            burning: m.motor_burning,
            radar: m.radar.is_some(),
            active: m.radar.is_some_and(|g| g.active),
        }
    }

    fn write(&self, w: &mut BitWriter) {
        for v in [self.id, self.shooter, self.target] {
            w.uint(u64::from(v), 16);
        }
        POS.write3(w, self.pos_ned_m);
        MISSILE_VEL.write3(w, self.vel_ned_mps);
        w.flag(self.burning);
        w.flag(self.radar);
        w.flag(self.active);
    }

    fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.u16(16)?,
            shooter: r.u16(16)?,
            target: r.u16(16)?,
            pos_ned_m: POS.read3(r)?,
            vel_ned_mps: MISSILE_VEL.read3(r)?,
            burning: r.flag()?,
            radar: r.flag()?,
            active: r.flag()?,
        })
    }
}

/// A free-fall bomb in the air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BombRecord {
    /// Number of the bomb.
    pub id: u16,
    /// Aircraft that dropped it.
    pub shooter: u16,
    /// NED metres.
    pub pos_ned_m: DVec3,
    /// NED m/s.
    pub vel_ned_mps: DVec3,
    /// Body to NED.
    pub att: DQuat,
}

impl BombRecord {
    /// Bits of one record.
    pub const BITS: usize = 32 + 72 + 48 + 41;

    /// Describes a bomb of the server's world.
    pub fn of(b: &Bomb) -> Self {
        Self {
            id: b.id as u16,
            shooter: b.shooter_id as u16,
            pos_ned_m: b.pos_ned_m,
            vel_ned_mps: b.vel_ned_mps,
            att: b.att,
        }
    }

    fn write(&self, w: &mut BitWriter) {
        w.uint(u64::from(self.id), 16);
        w.uint(u64::from(self.shooter), 16);
        POS.write3(w, self.pos_ned_m);
        VEL.write3(w, self.vel_ned_mps);
        write_att(w, self.att);
    }

    fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        Ok(Self {
            id: r.u16(16)?,
            shooter: r.u16(16)?,
            pos_ned_m: POS.read3(r)?,
            vel_ned_mps: VEL.read3(r)?,
            att: read_att(r)?,
        })
    }
}

/// Everything that decides how the receiver's own aircraft flies on, exact
/// enough to continue from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnerRecord {
    /// Entity.
    pub id: u16,
    /// NED metres.
    pub pos_ned_m: DVec3,
    /// Everything else, in the order of [`OwnerRecord::of`].
    values: [f32; OWNER_VALUES],
    /// Rounds left.
    pub rounds: u16,
    /// AIM-9Ms left.
    pub missiles: u8,
    /// AIM-120Cs left.
    pub aim120s: u8,
    /// Mk 82 bombs left.
    pub bombs: u8,
    /// Flares left.
    pub flares: u8,
    /// Bit mask of store slots already spent.
    pub stores_gone: u16,
    /// Hits taken.
    pub hits_taken: u16,
    /// Parts that have broken off.
    torn: Sections,
    /// How far the ground crew has come, in fifteenths; 0 while none works.
    pub service: u8,
    flags: u16,
    /// Struts and tyres, see [`sortie_sim::gear::GearState::contact`]. It is
    /// sent only with weight on the wheels: a standing jet hangs on its bent
    /// tyres, and would creep away from the server's without them.
    contact: [f32; CONTACT_VALUES],
}

const OWNER_VALUES: usize = 41;
const CONTACT_VALUES: usize = 9;

impl OwnerRecord {
    /// Most bits of one record: those of a jet on its wheels.
    pub const BITS: usize = 16
        + 192
        + OWNER_VALUES * 32
        + 16
        + 8
        + 4
        + 4
        + 8
        + 16
        + 16
        + 7
        + 4
        + 16
        + CONTACT_VALUES * 32;

    /// Bits of this record.
    pub fn bits(&self) -> usize {
        let contact = if self.flag(0) { 0 } else { CONTACT_VALUES * 32 };
        Self::BITS - contact
    }

    /// Describes an aircraft for its own pilot.
    pub fn of(ac: &CombatAircraft) -> Self {
        let s = &ac.state;
        let f = &s.fbw.surfaces;
        let (v, q, o) = (s.vel_ned_mps, s.att, s.omega_body_rad_s);
        let values = [
            v.x,
            v.y,
            v.z,
            q.x,
            q.y,
            q.z,
            q.w,
            o.x,
            o.y,
            o.z,
            s.fuel_kg,
            s.engine.n2,
            s.engine.afterburner,
            s.engine.nozzle_open,
            s.engine.health,
            s.fbw.pitch_integrator_rad,
            f.stabilator_rad,
            f.aileron_rad,
            f.rudder_rad,
            f.lef_rad,
            f.flap_frac,
            f.airbrake_frac,
            f.gear_frac,
            s.gear.deploy,
            s.gear.steer_rad,
            s.health.wing_l,
            s.health.wing_r,
            s.health.tail_l,
            s.health.fin,
            s.nz_g,
            s.pilot_g_effect,
            s.stores_mass_kg,
            ac.damage.airframe_hp,
            ac.damage.fuel_leak_kg_s,
            s.pilot_tired,
            s.stores_drag_area_m2,
            s.bays.open[0],
            s.bays.open[1],
            s.health.tail_r,
            s.health.hydraulics,
            s.engine.starved,
        ]
        .map(|v| v as f32);
        let d = &ac.damage;
        let flags = [
            s.gear.weight_on_wheels,
            s.gear.crashed,
            d.smoking,
            d.on_fire,
            d.flcs_degraded,
            d.destroyed,
            d.exploded,
            s.engine.running,
            s.gear.broken[0],
            s.gear.broken[1],
            s.gear.broken[2],
            s.ejection.is_some(),
            s.ejection.is_some_and(|e| e.verdict == Verdict::Lived),
            s.ejection.is_some_and(|e| e.verdict == Verdict::TooFast),
            ac.safe,
        ];
        Self {
            id: ac.id as u16,
            pos_ned_m: s.pos_ned_m,
            values,
            rounds: ac.gun.rounds_left,
            missiles: ac.aim9_count,
            aim120s: ac.aim120_count.min(15),
            bombs: ac.stores.count(StoreKind::Mk82).min(15),
            flares: ac.flares_left.min(255) as u8,
            stores_gone: ac.stores.gone_mask() as u16,
            hits_taken: d.hits_taken.min(65_535) as u16,
            torn: s.torn,
            service: 0,
            contact: if s.gear.weight_on_wheels {
                s.gear.contact().map(|v| v as f32)
            } else {
                [0.0; CONTACT_VALUES]
            },
            flags: flags
                .iter()
                .enumerate()
                .fold(0, |acc, (i, b)| acc | u16::from(*b) << i),
        }
    }

    /// Adds how far the ground crew has come, in fifteenths.
    pub fn with_service(self, service: u8) -> Self {
        Self { service, ..self }
    }

    /// Velocity, NED m/s.
    pub fn vel_ned_mps(&self) -> DVec3 {
        DVec3::new(self.value(0), self.value(1), self.value(2))
    }

    /// Attitude, body to NED.
    pub fn att(&self) -> DQuat {
        let q = DQuat::from_xyzw(self.value(3), self.value(4), self.value(5), self.value(6));
        if q.length_squared() > 0.5 {
            q.normalize()
        } else {
            DQuat::IDENTITY
        }
    }

    fn value(&self, i: usize) -> f64 {
        f64::from(self.values[i])
    }

    fn flag(&self, i: u32) -> bool {
        self.flags >> i & 1 == 1
    }

    /// How the pilot's ejection ends, if there was one.
    fn verdict(&self) -> Option<Verdict> {
        self.flag(11).then(|| match (self.flag(12), self.flag(13)) {
            (true, _) => Verdict::Lived,
            (_, true) => Verdict::TooFast,
            _ => Verdict::TooLow,
        })
    }

    /// True once the server has counted the aircraft as lost.
    pub fn destroyed(&self) -> bool {
        self.flag(5)
    }

    /// True if a client that worked out `s` for the same tick was right.
    /// The limits are far below what can be seen or felt.
    pub fn agrees_with(&self, s: &AircraftState) -> bool {
        let near = |i: usize, v: f64, by: f64| (self.value(i) - v).abs() <= by;
        (self.pos_ned_m - s.pos_ned_m).length() <= 0.05
            && (self.vel_ned_mps() - s.vel_ned_mps).length() <= 0.05
            && 1.0 - self.att().dot(s.att).abs() <= 5e-7
            && near(7, s.omega_body_rad_s.x, 0.01)
            && near(8, s.omega_body_rad_s.y, 0.01)
            && near(9, s.omega_body_rad_s.z, 0.01)
            && near(10, s.fuel_kg, 0.5)
            && near(14, s.engine.health, 0.001)
            && near(25, s.health.wing_l, 0.001)
            && near(26, s.health.wing_r, 0.001)
            && near(27, s.health.tail_l, 0.001)
            && near(38, s.health.tail_r, 0.001)
            && near(39, s.health.hydraulics, 0.001)
            && near(28, s.health.fin, 0.001)
            && near(31, s.stores_mass_kg, 0.5)
            && near(35, s.stores_drag_area_m2, 0.001)
            && self.stands_like(s)
            && self.flag(1) == s.gear.crashed
            && [8, 9, 10].map(|i| self.flag(i)) == s.gear.broken
            && self.torn == s.torn
            && self.verdict() == s.ejection.map(|e| e.verdict)
    }

    /// Whether struts and tyres carry the jet as they do in `s`.
    fn stands_like(&self, s: &AircraftState) -> bool {
        let wheels = self.flag(0);
        wheels == s.gear.weight_on_wheels
            && (!wheels
                || (self.contact.iter().zip(s.gear.contact()))
                    .all(|(sent, own)| (f64::from(*sent) - own).abs() <= 0.005))
    }

    /// Overwrites `s` with the server's truth. Values the record does not
    /// carry keep what the client worked out.
    pub fn apply(&self, s: &mut AircraftState) {
        let v = |i| self.value(i);
        s.pos_ned_m = self.pos_ned_m;
        s.vel_ned_mps = self.vel_ned_mps();
        s.att = self.att();
        s.omega_body_rad_s = DVec3::new(v(7), v(8), v(9));
        s.fuel_kg = v(10);
        s.engine.n2 = v(11);
        s.engine.afterburner = v(12);
        s.engine.nozzle_open = v(13);
        s.engine.health = v(14);
        s.engine.running = self.flag(7);
        s.fbw.pitch_integrator_rad = v(15);
        let f = &mut s.fbw.surfaces;
        f.stabilator_rad = v(16);
        f.aileron_rad = v(17);
        f.rudder_rad = v(18);
        f.lef_rad = v(19);
        f.flap_frac = v(20);
        f.airbrake_frac = v(21);
        f.gear_frac = v(22);
        s.gear.deploy = v(23);
        s.gear.steer_rad = v(24);
        s.gear.weight_on_wheels = self.flag(0);
        if self.flag(0) {
            s.gear.set_contact(self.contact.map(f64::from));
        }
        s.gear.crashed = self.flag(1);
        s.gear.broken = [8, 9, 10].map(|i| self.flag(i));
        s.torn = self.torn;
        s.ejection = self.verdict().map(|verdict| Ejection {
            verdict,
            ..left(s, self.flag(7))
        });
        s.health.wing_l = v(25);
        s.health.wing_r = v(26);
        s.health.tail_l = v(27);
        s.health.tail_r = v(38);
        s.health.hydraulics = v(39);
        s.engine.starved = v(40);
        s.health.fin = v(28);
        s.nz_g = v(29);
        s.pilot_g_effect = v(30);
        s.stores_mass_kg = v(31);
        s.pilot_tired = v(34);
        s.stores_drag_area_m2 = v(35);
        s.bays.open[0] = v(36);
        s.bays.open[1] = v(37);
    }

    /// Damage, ammunition and stores, which the client never works out.
    pub fn apply_combat(&self, ac: &mut CombatAircraft) {
        ac.gun.rounds_left = self.rounds;
        ac.aim9_count = self.missiles;
        ac.aim120_count = self.aim120s;
        ac.flares_left = u16::from(self.flares);
        ac.stores.set_gone_mask(u32::from(self.stores_gone));
        ac.state.bays.open[0] = self.value(36);
        ac.state.bays.open[1] = self.value(37);
        ac.safe = self.flag(14);
        let d = &mut ac.damage;
        d.airframe_hp = self.value(32);
        d.fuel_leak_kg_s = self.value(33);
        d.hits_taken = u32::from(self.hits_taken);
        d.smoking = self.flag(2);
        d.on_fire = self.flag(3);
        d.flcs_degraded = self.flag(4);
        d.destroyed = self.flag(5);
        d.exploded = self.flag(6);
    }

    fn write(&self, w: &mut BitWriter) {
        w.uint(u64::from(self.id), 16);
        for v in self.pos_ned_m.to_array() {
            w.f64(v);
        }
        for v in self.values {
            w.f32(v);
        }
        w.uint(u64::from(self.rounds), 16);
        w.uint(u64::from(self.missiles), 8);
        w.uint(u64::from(self.aim120s & 0x0f), 4);
        w.uint(u64::from(self.bombs & 0x0f), 4);
        w.uint(u64::from(self.flares), 8);
        w.uint(u64::from(self.stores_gone), 16);
        w.uint(u64::from(self.hits_taken), 16);
        w.uint(u64::from(self.torn.bits()), 7);
        w.uint(u64::from(self.service & 0x0f), 4);
        w.uint(u64::from(self.flags), 16);
        if self.flag(0) {
            for v in self.contact {
                w.f32(v);
            }
        }
    }

    fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let id = r.u16(16)?;
        let pos_ned_m = DVec3::new(r.f64()?, r.f64()?, r.f64()?);
        let mut values = [0.0; OWNER_VALUES];
        for v in &mut values {
            *v = r.f32()?;
        }
        let mut record = Self {
            id,
            pos_ned_m,
            values,
            rounds: r.u16(16)?,
            missiles: r.u8(8)?,
            aim120s: r.u8(4)?,
            bombs: r.u8(4)?,
            flares: r.u8(8)?,
            stores_gone: r.u16(16)?,
            hits_taken: r.u16(16)?,
            torn: Sections::from_bits(r.u8(7)?),
            service: r.u8(4)?,
            flags: r.u16(16)?,
            contact: [0.0; CONTACT_VALUES],
        };
        if record.flag(0) {
            for v in &mut record.contact {
                *v = r.f32()?;
            }
        }
        Ok(record)
    }
}

/// One snapshot.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    /// Server tick it describes.
    pub tick: u32,
    /// How many ticks early the client's newest command is; negative if late.
    pub lead: i16,
    /// The receiver's own aircraft.
    pub own: Option<OwnerRecord>,
    /// How its systems are, if that is due.
    pub systems: Option<SystemsRecord>,
    /// Other aircraft: those that were due and fitted.
    pub others: Vec<RemoteRecord>,
    /// Missiles in the air.
    pub missiles: Vec<MissileRecord>,
    /// Free-fall bombs in the air.
    pub bombs: Vec<BombRecord>,
}

impl Snapshot {
    /// Bits before the lists.
    pub const FIXED_BITS: usize = 32 + 16 + 2 + 6 + 5 + 5;
    /// Most other aircraft in one snapshot.
    pub const MAX_OTHERS: usize = 63;
    /// Most missiles in one snapshot.
    pub const MAX_MISSILES: usize = 31;
    /// Most bombs in one snapshot.
    pub const MAX_BOMBS: usize = 31;

    /// Appends the snapshot.
    pub fn write(&self, w: &mut BitWriter) {
        w.uint(u64::from(self.tick), 32);
        w.uint(u64::from(self.lead as u16), 16);
        w.flag(self.own.is_some());
        if let Some(o) = &self.own {
            o.write(w);
        }
        w.flag(self.systems.is_some());
        if let Some(s) = &self.systems {
            s.write(w);
        }
        let others = &self.others[..self.others.len().min(Self::MAX_OTHERS)];
        w.uint(others.len() as u64, 6);
        for o in others {
            o.write(w);
        }
        let missiles = &self.missiles[..self.missiles.len().min(Self::MAX_MISSILES)];
        w.uint(missiles.len() as u64, 5);
        for m in missiles {
            m.write(w);
        }
        let bombs = &self.bombs[..self.bombs.len().min(Self::MAX_BOMBS)];
        w.uint(bombs.len() as u64, 5);
        for b in bombs {
            b.write(w);
        }
    }

    /// Reads a snapshot.
    pub fn read(r: &mut BitReader<'_>) -> Result<Self, WireError> {
        let tick = r.u32(32)?;
        let lead = r.u16(16)? as i16;
        let own = if r.flag()? {
            Some(OwnerRecord::read(r)?)
        } else {
            None
        };
        let systems = if r.flag()? {
            Some(SystemsRecord::read(r)?)
        } else {
            None
        };
        let n = r.u8(6)?;
        let others = (0..n)
            .map(|_| RemoteRecord::read(r))
            .collect::<Result<_, _>>()?;
        let n = r.u8(5)?;
        let missiles = (0..n)
            .map(|_| MissileRecord::read(r))
            .collect::<Result<_, _>>()?;
        let n = r.u8(5)?;
        let bombs = (0..n)
            .map(|_| BombRecord::read(r))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            tick,
            lead,
            own,
            systems,
            others,
            missiles,
            bombs,
        })
    }
}
