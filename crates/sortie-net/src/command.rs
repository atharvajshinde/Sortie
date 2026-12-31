//! One tick of a player's controls, rounded to the wire's grid. The client
//! flies its own aircraft with the rounded values too, so both sides work
//! with exactly the same input.

use sortie_sim::aircraft::ControlInputs;
use sortie_sim::combat::PlayerCombatCommands;
use sortie_sim::fbw::FbwMode;
use sortie_sim::systems::{Panel, Switch};

use crate::wire::WireError;
use crate::wire::bits::{BitReader, BitWriter};
use crate::wire::quant::{Signed, read_unit, write_unit};

/// Ticks repeated in each packet, so that three lost packets lose nothing.
pub const TICKS_PER_PACKET: usize = 8;
/// Finest step of [`Command::view_lag`], ticks.
const LAG_STEP: f64 = 1.0 / 8.0;
/// Farthest back in time a shot may look, ticks (0.25 s).
pub const MAX_VIEW_LAG_TICKS: f64 = 30.0;

const STICK: Signed = Signed {
    bits: 12,
    per_unit: 2_047.0,
};

/// Controls for one tick, as they cross the network.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Command {
    /// Bits of the packed controls.
    packed: u64,
    /// Bits of the packed switches.
    switches: u64,
    /// Aircraft selected with the radar, 0 for none.
    pub lock: u16,
    /// AIM-9Ms launched so far (mod 16), counted by the client. A lost packet
    /// cannot lose or repeat a launch.
    pub missiles: u8,
    /// AIM-120Cs launched so far (mod 16).
    pub aim120s: u8,
    /// Bombs dropped so far (mod 16).
    pub bombs: u8,
    /// Flares dropped so far (mod 16).
    pub flares: u8,
    /// How far in the past the client drew the other aircraft, eighths of a
    /// tick.
    view_lag: u8,
    /// Which aircraft it is for, see [`life_of`]. 0 is none.
    life: u8,
}

/// Short mark of an aircraft: 1 to 31. A new aircraft on the runway must not
/// get the stick and throttle that its pilot held in the last one.
pub fn life_of(aircraft: u32) -> u8 {
    (aircraft % 31) as u8 + 1
}

impl Default for Command {
    /// Hands off the stick.
    fn default() -> Self {
        let cmds = PlayerCombatCommands::default();
        Self::new(&ControlInputs::default(), &cmds, [0; 4], 0.0)
    }
}

const PACKED_BITS: u32 = 12 * 3 + 10 + 6 + 6;
const SWITCH_BITS: u32 = 9;
const LIFE_BITS: u32 = 5;

impl Command {
    /// Rounds the controls. The one-shot counts (`[aim9, aim120, bomb, flare]`,
    /// mod 16) are kept by the caller.
    pub fn new(
        inputs: &ControlInputs,
        cmds: &PlayerCombatCommands,
        counts: [u8; 4],
        view_lag_ticks: f64,
    ) -> Self {
        let mut w = BitWriter::new();
        STICK.write(&mut w, inputs.pitch);
        STICK.write(&mut w, inputs.roll);
        STICK.write(&mut w, inputs.yaw);
        write_unit(&mut w, inputs.throttle, 10);
        write_unit(&mut w, inputs.brake_l, 6);
        write_unit(&mut w, inputs.brake_r, 6);
        let packed = word(w);
        let mut w = BitWriter::new();
        for b in [
            inputs.gear_down,
            inputs.canopy_open,
            inputs.tailhook_down,
            inputs.fbw_mode == FbwMode::Direct,
            inputs.airbrake > 0.5,
            cmds.master_arm,
            cmds.master_arm && cmds.fire_gun,
            inputs.eject,
            inputs.panel.on(Switch::ParkingBrake),
        ] {
            w.flag(b);
        }
        Self {
            packed,
            switches: word(w),
            lock: cmds
                .locked_target_id
                .and_then(|id| u16::try_from(id).ok())
                .unwrap_or(0),
            missiles: counts[0] & 0x0f,
            aim120s: counts[1] & 0x0f,
            bombs: counts[2] & 0x0f,
            flares: counts[3] & 0x0f,
            view_lag: (view_lag_ticks.clamp(0.0, MAX_VIEW_LAG_TICKS) / LAG_STEP).round() as u8,
            life: 0,
        }
    }

    /// Marks it as meant for this aircraft.
    pub fn meant_for(self, aircraft: Option<u32>) -> Self {
        let life = aircraft.map_or(0, life_of);
        Self { life, ..self }
    }

    /// What an aircraft that began on the runway does with this command: one
    /// that was given for an earlier aircraft only holds it with the brakes.
    /// Server and client both ask this, so they agree on the first ticks.
    pub fn on_runway(self, aircraft: u32) -> Self {
        if self.life == life_of(aircraft) {
            return self;
        }
        let standing = Self::new(&hold_still(), &PlayerCombatCommands::default(), [0; 4], 0.0);
        Self {
            packed: standing.packed,
            switches: standing.switches,
            lock: 0,
            ..self
        }
    }

    /// The controls the simulation gets.
    pub fn inputs(&self) -> ControlInputs {
        let bytes = self.packed.to_le_bytes();
        let r = &mut BitReader::new(&bytes);
        // The word always holds every field, so nothing can be missing.
        let mut stick = || STICK.read(r).unwrap_or(0.0).clamp(-1.0, 1.0);
        let (pitch, roll, yaw) = (stick(), stick(), stick());
        let throttle = read_unit(r, 10).unwrap_or(0.0);
        let brake_l = read_unit(r, 6).unwrap_or(0.0);
        let brake_r = read_unit(r, 6).unwrap_or(0.0);
        ControlInputs {
            pitch,
            roll,
            yaw,
            throttle,
            airbrake: if self.switch(4) { 1.0 } else { 0.0 },
            gear_down: self.switch(0),
            brake_l,
            brake_r,
            canopy_open: self.switch(1),
            tailhook_down: self.switch(2),
            fbw_mode: if self.switch(3) {
                FbwMode::Direct
            } else {
                FbwMode::Normal
            },
            // Online every jet comes with its systems running.
            panel: {
                let mut panel = Panel::default();
                panel.turn(Switch::ParkingBrake, self.switch(8));
                // Nobody can reach these two yet: the lever lets the wheels
                // fall, and the brakes use the bus that lives longest.
                panel.turn(Switch::GearRelease, true);
                panel.turn(Switch::BrakeChannel, true);
                panel
            },
            eject: self.switch(7),
            // The server decides what the flight forgives.
            rules: Default::default(),
            wing_sweep: None,
        }
    }

    fn switch(&self, i: u32) -> bool {
        self.switches >> i & 1 == 1
    }

    /// Master arm switch.
    pub fn master_arm(&self) -> bool {
        self.switch(5)
    }

    /// Cannon trigger.
    pub fn gun(&self) -> bool {
        self.switch(6)
    }

    /// Age of the picture the player aimed at, ticks.
    pub fn view_lag_ticks(&self) -> f64 {
        (f64::from(self.view_lag) * LAG_STEP).min(MAX_VIEW_LAG_TICKS)
    }

    fn write(&self, w: &mut BitWriter, last: Option<&Self>) {
        w.flag(last == Some(self));
        if last == Some(self) {
            return;
        }
        w.uint(self.packed, PACKED_BITS);
        w.uint(self.switches, SWITCH_BITS);
        w.uint(u64::from(self.lock), 16);
        w.uint(u64::from(self.missiles & 0x0f), 4);
        w.uint(u64::from(self.aim120s & 0x0f), 4);
        w.uint(u64::from(self.bombs & 0x0f), 4);
        w.uint(u64::from(self.flares & 0x0f), 4);
        w.uint(u64::from(self.view_lag), 8);
        w.uint(u64::from(self.life), LIFE_BITS);
    }

    fn read(r: &mut BitReader<'_>, last: Option<Self>) -> Result<Self, WireError> {
        if r.flag()? {
            return last.ok_or(WireError::Invalid("repeated command"));
        }
        Ok(Self {
            packed: r.uint(PACKED_BITS)?,
            switches: r.uint(SWITCH_BITS)?,
            lock: r.u16(16)?,
            missiles: r.u8(4)?,
            aim120s: r.u8(4)?,
            bombs: r.u8(4)?,
            flares: r.u8(4)?,
            view_lag: r.u8(8)?,
            life: r.u8(LIFE_BITS)?,
        })
    }
}

/// Idle, wheels down and brakes on.
pub(crate) fn hold_still() -> ControlInputs {
    ControlInputs {
        throttle: 0.0,
        gear_down: true,
        brake_l: 1.0,
        brake_r: 1.0,
        ..ControlInputs::default()
    }
}

fn word(w: BitWriter) -> u64 {
    let mut bytes = [0u8; 8];
    for (to, from) in bytes.iter_mut().zip(w.finish()) {
        *to = from;
    }
    u64::from_le_bytes(bytes)
}

/// Writes the newest commands; `last_tick` is the tick of the last one.
pub fn write_commands(w: &mut BitWriter, last_tick: u32, commands: &[Command]) {
    let n = commands.len().min(TICKS_PER_PACKET);
    w.uint(n as u64, 4);
    w.uint(u64::from(last_tick), 32);
    let mut last = None;
    for c in &commands[commands.len() - n..] {
        c.write(w, last);
        last = Some(c);
    }
}

/// Reads commands with their ticks, oldest first.
pub fn read_commands(r: &mut BitReader<'_>) -> Result<Vec<(u32, Command)>, WireError> {
    let n = r.u32(4)?;
    if n as usize > TICKS_PER_PACKET {
        return Err(WireError::Invalid("command count"));
    }
    let last_tick = r.u32(32)?;
    let mut out = Vec::with_capacity(n as usize);
    let mut last = None;
    for i in 0..n {
        let c = Command::read(r, last)?;
        last = Some(c);
        if let Some(tick) = last_tick.checked_sub(n - 1 - i) {
            out.push((tick, c));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_come_back_rounded_once() {
        let inputs = ControlInputs {
            pitch: 0.333,
            roll: -1.0,
            yaw: 0.02,
            throttle: 1.0,
            airbrake: 1.0,
            gear_down: false,
            brake_l: 0.5,
            ..ControlInputs::default()
        };
        let cmds = PlayerCombatCommands {
            master_arm: true,
            fire_gun: true,
            locked_target_id: Some(12),
            ..PlayerCombatCommands::default()
        };
        let c = Command::new(&inputs, &cmds, [1, 3, 2, 4], 13.4);
        let back = c.inputs();
        assert!((back.pitch - 0.333).abs() < 3e-4);
        assert_eq!((back.roll, back.throttle, back.airbrake), (-1.0, 1.0, 1.0));
        assert!(c.gun() && c.master_arm() && !back.gear_down);
        assert_eq!((c.missiles, c.aim120s, c.bombs, c.flares), (1, 3, 2, 4));
        // Rounding what was rounded changes nothing.
        assert_eq!(
            Command::new(&back, &cmds, [1, 3, 2, 4], c.view_lag_ticks()),
            c
        );
    }

    #[test]
    fn a_packet_holds_the_last_ticks_and_repeats_cost_one_bit() {
        let c = |p| {
            let i = ControlInputs {
                pitch: p,
                ..ControlInputs::default()
            };
            Command::new(&i, &PlayerCombatCommands::default(), [0; 4], 0.0)
        };
        let all: Vec<Command> = (0..10).map(|i| c(f64::from(i / 4) * 0.1)).collect();
        let mut w = BitWriter::new();
        write_commands(&mut w, 109, &all);
        let size = w.byte_len();
        let bytes = w.finish();
        let back = read_commands(&mut BitReader::new(&bytes)).expect("reads");
        assert_eq!(back.len(), TICKS_PER_PACKET);
        assert_eq!(back[0], (102, all[2]));
        assert_eq!(back[7], (109, all[9]));
        assert!(size <= 48, "{size} bytes");
    }

    #[test]
    fn a_jet_on_the_runway_ignores_commands_for_the_one_before() {
        let full = ControlInputs {
            throttle: 1.0,
            eject: true,
            ..ControlInputs::default()
        };
        let cmds = PlayerCombatCommands {
            master_arm: true,
            fire_gun: true,
            ..PlayerCombatCommands::default()
        };
        let c = Command::new(&full, &cmds, [1, 2, 3, 4], 5.0).meant_for(Some(7));
        assert_eq!(c.on_runway(7), c);
        let held = c.on_runway(8);
        let i = held.inputs();
        assert_eq!((i.throttle, i.brake_l, i.brake_r), (0.0, 1.0, 1.0));
        assert!(i.gear_down && !i.eject && !held.gun());
        // The counters go on, or a launch would be repeated.
        assert_eq!((held.missiles, held.flares), (1, 4));
        // Before the first aircraft there was none.
        let none = Command::default().meant_for(None);
        assert!((0..100).all(|id| none.on_runway(id).inputs().brake_l == 1.0));
    }

    #[test]
    fn the_parking_brake_reaches_the_server() {
        let mut inputs = ControlInputs::default();
        inputs.panel.turn(Switch::ParkingBrake, true);
        let c = Command::new(&inputs, &PlayerCombatCommands::default(), [0; 4], 0.0);
        let mut w = BitWriter::new();
        write_commands(&mut w, 9, &[c]);
        let bytes = w.finish();
        let back = read_commands(&mut BitReader::new(&bytes)).expect("reads");
        assert_eq!(back, [(9, c)]);
        assert!(back[0].1.inputs().panel.on(Switch::ParkingBrake));
    }

    #[test]
    fn the_last_tick_of_all_does_not_overflow() {
        let mut w = BitWriter::new();
        write_commands(&mut w, u32::MAX, &[Command::default(); 2]);
        let bytes = w.finish();
        let list = read_commands(&mut BitReader::new(&bytes)).expect("reads");
        assert_eq!((list[0].0, list[1].0), (u32::MAX - 1, u32::MAX));
    }

    #[test]
    fn nonsense_is_refused() {
        let mut w = BitWriter::new();
        w.uint(1, 4);
        w.uint(5, 32);
        w.flag(true);
        let bytes = w.finish();
        assert!(read_commands(&mut BitReader::new(&bytes)).is_err());
    }
}
