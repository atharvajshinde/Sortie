//! Where every switch and knob of the cockpit stands.
//!
//! [`Switch`] names the controls that do something, for all jets together, and
//! [`Panel`] holds one byte for each. A position is the same number in every
//! jet: the stops of a control are matched by their names, because jets
//! arrange and label them differently.

use sortie_core::ramp::LandingLight;

use super::{CHOCKS_HOLD_BELOW_MPS, StarterOrder};

/// Position of a knob that is turned up all the way. Tenths of it are whole.
pub const KNOB_FULL: u8 = 250;

/// What the stops of a control are called, one list for each position. The
/// first name is the one that is shown.
type Stops = &'static [&'static [&'static str]];

/// Off, then on.
const OFF_ON: Stops = &[&["off"], &["on"]];

/// How a control moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motion {
    /// From stop to stop.
    Stops(Stops),
    /// Freely, from 0 to [`KNOB_FULL`].
    Knob,
}

/// What there is to know about a switch.
struct Row {
    id: &'static str,
    motion: Motion,
    /// Position in flight, with everything set right.
    flight: u8,
    /// Position in a jet that the ground crew has left.
    parked: u8,
    /// Who sets it when the pilot does not.
    care: Care,
}

/// Who looks after a switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Care {
    /// The pilot always does.
    Pilot,
    /// The helper does until the pilot touches it.
    Helped,
    /// Like `Helped`, and it goes back to its first stop when let go.
    Spring,
    /// The pilot, and it springs back.
    PilotSpring,
}
use Care::{Helped, Pilot, PilotSpring, Spring};

macro_rules! switches {
    ($($(#[$doc:meta])* $name:ident: $id:literal, $motion:expr, $flight:expr, $parked:expr, $care:expr;)+) => {
        /// A control of the cockpit that does something in the simulation.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u16)]
        pub enum Switch {
            $($(#[$doc])* $name,)+
        }

        impl Switch {
            /// All of them, in the order of [`Switch::index`].
            pub const ALL: &'static [Self] = &[$(Self::$name,)+];

            const fn row(self) -> Row {
                match self {
                    $(Self::$name => Row {
                        id: $id,
                        motion: $motion,
                        flight: $flight,
                        parked: $parked,
                        care: $care,
                    },)+
                }
            }
        }
    };
}

// Name: id in `cockpit_controls.ron`, motion, position in flight, parked, and
// who looks after it.
switches! {
    /// Battery.
    Battery: "battery", STOPS_OFF_ON, 1, 0, Pilot;
    /// Generator of the left or only engine.
    Generator: "generator", STOPS_OFF_ON, 1, 0, Pilot;
    /// Generator of the right engine.
    Generator2: "generator_2", STOPS_OFF_ON, 1, 0, Helped;
    /// Ties the buses of the two generators together, or not.
    BusTie: "bus_tie", GUARDED, 0, 0, Helped;
    /// Takes generators back that a fault threw off the bus.
    ElectricReset: "electric_reset", BUTTON, 0, 0, Spring;
    /// Lets the power of the ground crew's cart in.
    ExternalPower: "external_power", Motion::Stops(&[&["norm"], &["reset"]]), 0, 0, Helped;
    /// Runs the emergency power unit whatever happens.
    EmergencyPowerOn: "emergency_power_on", GUARDED, 0, 0, Helped;
    /// Stops it.
    EmergencyPowerOff: "emergency_power_off", GUARDED, 0, 0, Helped;
    /// Tries it on the ground.
    EmergencyPowerTest: "emergency_power_test", Motion::Stops(&[&["off"], &["test"]]), 0, 0, Helped;
    /// Emergency generator: by itself, or running all the time.
    EmergencyGenerator: "emergency_generator", Motion::Stops(&[&["auto"], &["man"]]), 0, 0, Helped;
    /// Cuts the mission computer off, and with it the head-up display.
    PowerMissionComputer: "power_mission_computer", POWER, 1, 0, Helped;
    /// Cuts the stores off.
    PowerStores: "power_stores", POWER, 1, 0, Helped;
    /// Cuts the screens off.
    PowerDisplays: "power_displays", POWER, 1, 0, Helped;
    /// Cuts the up-front panel off.
    PowerUpFront: "power_up_front", POWER, 1, 0, Helped;
    /// The machine that turns the engines: starter, auxiliary power unit or
    /// integrated power package.
    Apu: "apu", Motion::Stops(&[&["off"], &["on", "run", "auto"]]), 1, 0, Helped;
    /// Lets fuel and starter work for the left or only engine.
    EngineMaster: "engine_master", MASTER, 1, 1, Helped;
    /// The same for the right engine.
    EngineMaster2: "engine_master_2", MASTER, 1, 1, Helped;
    /// Spring-loaded switch of the starter, for the left or only engine.
    Starter: "starter", STARTER, 0, 0, PilotSpring;
    /// The same for the right engine.
    Starter2: "starter_2", STARTER, 0, 0, PilotSpring;
    /// Fuel to the left or only engine; off is the throttle's cut-off.
    Fuel: "fuel_cutoff", FUEL, 1, 0, Pilot;
    /// Fuel to the right engine.
    Fuel2: "fuel_cutoff_2", FUEL, 1, 0, Pilot;
    /// Tanks in or under the wings: empty as planned, or keep what they hold.
    FuelWingTanks: "fuel_wing_tanks", TANK_VALVE, 0, 0, Helped;
    /// The same for the tank in the middle.
    FuelCentreTank: "fuel_centre_tank", TANK_VALVE, 0, 0, Helped;
    /// Order in which all tanks empty: as planned, those under the wings
    /// first, or none.
    FuelTransfer: "fuel_transfer", Motion::Stops(&[&["norm", "auto"], &["wing"], &["stop"]]), 0, 0, Helped;
    /// Lets fuel out of the jet.
    FuelDump: "fuel_dump", Motion::Stops(&[&["norm", "off"], &["dump", "on"]]), 0, 0, Helped;
    /// Which tanks the fuel gauge shows.
    FuelGauge: "fuel_gauge", Motion::Stops(&[&["norm", "int"], &["test"], &["feed"], &["ext"]]), 0, 0, Pilot;
    /// Door or probe for refuelling in flight.
    AirRefuel: "air_refuel", Motion::Stops(&[&["close", "ret"], &["open", "ext"]]), 0, 0, Helped;
    /// Which of two channels the brake pedals work through.
    BrakeChannel: "brake_channel", Motion::Stops(&[&["ch 1"], &["ch 2"]]), 0, 0, Helped;
    /// Keeps the wheels from locking, or not.
    AntiSkid: "anti_skid", Motion::Stops(&[&["anti", "on"], &["off"]]), 0, 0, Helped;
    /// Lets the wheels fall without pressure.
    GearRelease: "gear_release", BUTTON, 0, 0, Spring;
    /// Silences the horn that warns of a landing with the wheels up.
    GearHorn: "gear_horn", BUTTON, 0, 0, PilotSpring;
    /// Bar on the nose gear for a ship's catapult.
    LaunchBar: "launch_bar", Motion::Stops(&[&["ret"], &["ext"]]), 0, 0, Helped;
    /// Landing on a field, or on a ship, where the angle-of-attack lamps
    /// flash while the hook is still up.
    HookBypass: "hook_bypass", Motion::Stops(&[&["field"], &["cv"]]), 0, 0, Pilot;
    /// Air for cabin and cooling. A knob without names is normal or off.
    AirSource: "air_source", Motion::Stops(&[&["off", "max"], &["norm", "min"], &["dump"], &["ram"]]), 1, 1, Helped;
    /// Flow by itself, or by its knob.
    AirMode: "air_mode", Motion::Stops(&[&["auto", "min"], &["man", "max"]]), 0, 0, Helped;
    /// Warmth of the cabin.
    AirTemperature: "air_temperature", Motion::Knob, KNOB_FULL / 2, KNOB_FULL / 2, Pilot;
    /// Flow into the cabin.
    AirFlow: "air_flow", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Lets the cabin pressure out.
    CabinPressure: "cabin_pressure", Motion::Stops(&[&["norm"], &["dump"]]), 0, 0, Helped;
    /// Warm air over the canopy.
    CanopyDefog: "canopy_defog", Motion::Knob, KNOB_FULL / 2, KNOB_FULL / 2, Pilot;
    /// Air for the suit against G.
    SuitSupply: "suit_supply", CUT, 0, 0, Helped;
    /// Fills the suit to try it.
    SuitTest: "suit_test", BUTTON, 0, 0, PilotSpring;
    /// Oxygen from the emergency bottle.
    OxygenEmergency: "oxygen_emergency", Motion::Stops(&[&["emer", "emergency"], &["norm", "normal"]]), 1, 1, Helped;
    /// Pure oxygen, or mixed with the cabin's air.
    OxygenDiluter: "oxygen_diluter", Motion::Stops(&[&["100%"], &["norm", "normal"]]), 1, 1, Helped;
    /// Oxygen to the mask.
    OxygenSupply: "oxygen_supply", CUT, 0, 0, Helped;
    /// The machine that makes oxygen.
    OxygenGenerator: "oxygen_generator", CUT, 0, 0, Helped;
    /// Everything that has to do with oxygen.
    OxygenMaster: "oxygen_master", CUT, 0, 0, Helped;
    /// How much of it comes.
    OxygenFlow: "oxygen_flow", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Tries the gauge of the oxygen.
    OxygenTest: "oxygen_test", Motion::Stops(&[&["norm"], &["test"]]), 0, 0, Helped;
    /// Digital control of the left or only engine, or its backup.
    EngineControl: "engine_control", Motion::Stops(&[&["on", "up"], &["off", "down"]]), 0, 0, Helped;
    /// The same for the right engine.
    EngineControl2: "engine_control_2", CUT, 0, 0, Helped;
    /// Lets the afterburner light again after a stall.
    AfterburnerReset: "afterburner_reset", Motion::Stops(&[&["norm"], &["reset"]]), 0, 0, Helped;
    /// More thrust than the engine is meant to give.
    EngineMaxPower: "engine_max_power", STOPS_OFF_ON, 0, 0, Helped;
    /// Cuts the fuel to every engine.
    EngineFuel: "engine_fuel", CUT, 0, 0, Helped;
    /// Warm air for the inlet of the left or only engine: when there is ice,
    /// always or never.
    AntiIce: "anti_ice_engine", ANTI_ICE, 1, 1, Helped;
    /// The same for the right engine.
    AntiIce2: "anti_ice_engine_2", ANTI_ICE, 1, 1, Helped;
    /// Keeps the probes for the airspeed warm.
    ProbeHeat: "probe_heat", Motion::Stops(&[&["on", "heat"], &["off", "middle"], &["test"], &["auto"]]), 0, 0, Helped;
    /// Keeps the windscreen warm.
    WindshieldHeat: "windshield_heat", STOPS_OFF_ON, 1, 1, Helped;
    /// Smothers a fire beside an engine, or tries the lamps for it.
    FireExtinguisher: "fire_extinguisher", Motion::Stops(&[&["middle"], &["disch"], &["test"]]), 0, 0, PilotSpring;
    /// Tries the fire warning.
    FireTest: "fire_test", BUTTON, 0, 0, PilotSpring;
    /// How hard the throttle moves.
    ThrottleFriction: "throttle_friction", Motion::Knob, 0, 0, Pilot;
    /// Autopilot up and down: off, height, or the nose where it is.
    AutopilotPitch: "autopilot_pitch", Motion::Stops(&[&["middle"], &["alt hold"], &["att hold"]]), 0, 0, Pilot;
    /// Autopilot to the sides: as it is, a heading, or a steerpoint.
    AutopilotRoll: "autopilot_roll", Motion::Stops(&[&["middle"], &["hdg sel"], &["strg sel"]]), 0, 0, Pilot;
    /// Holds height and heading, and the speed with the wheels down.
    Autopilot: "ufc_autopilot", BUTTON, 0, 0, PilotSpring;
    /// Warns low over the ground.
    TerrainFollow: "terrain_follow", Motion::Stops(&[&["norm"], &["tf"]]), 0, 0, Pilot;
    /// The same while it is held.
    TerrainAdvanced: "terrain_advanced", BUTTON, 0, 0, PilotSpring;
    /// Height over the ground by radar.
    RadarAltimeter: "radar_altimeter", CUT, 0, 0, Helped;
    /// Pulls up before the autopilot flies into the ground.
    FlyUp: "fly_up", Motion::Stops(&[&["enbl", "on"], &["dsbl", "off"]]), 0, 0, Helped;
    /// Brings the jet upright and away from the ground.
    AutoRecover: "auto_recover", BUTTON, 0, 0, PilotSpring;
    /// Trim of the nose.
    TrimPitch: "trim_pitch", Motion::Knob, KNOB_FULL / 2, KNOB_FULL / 2, Pilot;
    /// Trim of the wings.
    TrimRoll: "trim_roll", TRIM, 0, 0, Pilot;
    /// Trim of the rudders.
    TrimYaw: "trim_yaw", TRIM, 0, 0, Pilot;
    /// Sets the trim for a take-off.
    TrimTakeoff: "trim_takeoff", BUTTON, 0, 0, PilotSpring;
    /// Cuts trim and autopilot off.
    TrimDisconnect: "trim_disconnect", Motion::Stops(&[&["norm"], &["disc"]]), 0, 0, Helped;
    /// Limits for a clean jet, or for one with heavy stores.
    StoresCategory: "stores_category", Motion::Stops(&[&["i"], &["iii"]]), 0, 0, Helped;
    /// Opens the limits of the flight computer while it is held.
    LimiterOverride: "limiter_override", BUTTON, 0, 0, PilotSpring;
    /// Landing flaps by themselves, or out.
    Flaps: "flaps", Motion::Stops(&[&["norm", "auto"], &["ext", "full"]]), 0, 0, Helped;
    /// Leading edge by itself, or locked.
    FlapsLeadingEdge: "flaps_leading_edge", Motion::Stops(&[&["auto"], &["lock"]]), 0, 0, Helped;
    /// Help of the computer in pitch, roll and yaw.
    CasPitch: "cas_pitch", CAS, 0, 0, Helped;
    /// See [`Switch::CasPitch`].
    CasRoll: "cas_roll", CAS, 0, 0, Helped;
    /// See [`Switch::CasPitch`].
    CasYaw: "cas_yaw", CAS, 0, 0, Helped;
    /// Ratio of stick to tail by itself, or fixed.
    RatioPitch: "ratio_pitch", RATIO, 0, 0, Helped;
    /// Ratio of stick to ailerons.
    RatioRoll: "ratio_roll", RATIO, 0, 0, Helped;
    /// Takes the flight computer back after a fault.
    ControlReset: "fcs_reset", Motion::Stops(&[&["out", "middle"], &["in", "reset"], &["off"]]), 0, 0, Spring;
    /// Self-test of the flight controls, on the ground.
    ControlTest: "fcs_test", BUTTON, 0, 0, PilotSpring;
    /// Tries the power of the flight computer.
    ControlPowerTest: "fcs_power_test", Motion::Stops(&[&["norm"], &["test"]]), 0, 0, Helped;
    /// How hard the stick is.
    StickForce: "stick_force", Motion::Knob, 0, 0, Pilot;
    /// Nozzles that turn the jet, or stand still.
    ThrustVectoring: "thrust_vectoring", Motion::Stops(&[&["auto"], &["off"]]), 0, 0, Helped;
    /// Inertial platform.
    InertialMode: "ins_mode", Motion::Stops(&[&["nav", "min"], &["off", "max"], &["algn"], &["cal"], &["att"]]), 0, 1, Helped;
    /// Satellite navigation; down is off.
    Satellites: "power_gps", GUARDED, 0, 0, Helped;
    /// Satellites correct the platform, or it is left alone.
    NavigationUpdate: "nav_update", TWO, 0, 0, Helped;
    /// What the needles follow.
    NavigationSource: "nav_source", Motion::Stops(&[&["nav"], &["tcn"], &["ils"]]), 0, 0, Pilot;
    /// The station whose letters are heard.
    NavigationBeacon: "nav_beacon", Motion::Stops(&[&["ils"], &["tcn"]]), 0, 0, Pilot;
    /// Receiver of the landing system.
    LandingPower: "ils_power", CUT, 0, 0, Helped;
    /// Heading for the autopilot. It turns without an end.
    HeadingSet: "heading_set", Motion::Knob, 0, 0, Pilot;
    /// Course to a station. It turns without an end.
    CourseSet: "course_set", Motion::Knob, 0, 0, Pilot;
    /// Steerpoint. It turns without an end.
    SteerpointKnob: "nav_steerpoint", Motion::Knob, 0, 0, Pilot;
    /// Moves the ball of the attitude indicator.
    AttitudeTrim: "attitude_trim", Motion::Knob, KNOB_FULL / 2, KNOB_FULL / 2, Pilot;
    /// Channel of the first radio. It turns without an end.
    Channel1: "radio_1_channel", Motion::Knob, 0, 0, Pilot;
    /// Channel of the second radio.
    Channel2: "radio_2_channel", Motion::Knob, 0, 0, Pilot;
    /// Loudness of the first radio.
    Volume1: "radio_1_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of the second radio.
    Volume2: "radio_2_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of secure speech.
    SecureVolume: "secure_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of the tower.
    TowerVolume: "tower_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of the jet that flies along.
    ChaseVolume: "chase_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of all that is heard in the helmet.
    IntercomVolume: "intercom_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of the seeker of a missile.
    MissileVolume: "missile_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of the threat warning.
    ThreatVolume: "rwr_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of voices.
    VoiceVolume: "voice_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of the alarm.
    WarningVolume: "warning_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of the letters of a TACAN station.
    TacanVolume: "tacan_volume", Motion::Knob, 0, 0, Pilot;
    /// Loudness of the letters of a landing system.
    LandingVolume: "ils_volume", Motion::Knob, 0, 0, Pilot;
    /// Warnings by sound.
    VoiceWarning: "voice_warning", Motion::Stops(&[&["on"], &["inhib"]]), 0, 0, Helped;
    /// Both radios.
    RadioPower: "radio_transmit", CUT, 0, 0, Helped;
    /// Sends what one radio hears to the other.
    RadioRelay: "radio_relay", STOPS_OFF_ON, 0, 0, Helped;
    /// Antenna of the radios: by itself, above, below.
    RadioAntenna: "radio_antenna", Motion::Stops(&[&["middle"], &["upper"], &["lower"]]), 0, 0, Helped;
    /// Listens on the emergency frequency.
    GuardReceiver: "guard_receiver", CUT, 0, 0, Helped;
    /// Sets the first radio to the emergency frequency.
    GuardTransmit: "guard_transmit", STOPS_OFF_ON, 0, 0, Helped;
    /// Speech in the clear, or in code.
    SecureMode: "secure_mode", Motion::Stops(&[&["norm", "off", "min"], &["crad", "on", "max"]]), 0, 0, Helped;
    /// The code of today, or another.
    SecureKey: "secure_key", TWO, 0, 0, Helped;
    /// Where the code comes from; the second place is empty.
    SecureFill: "secure_fill", TWO, 0, 0, Helped;
    /// Answers to the question who is there, or silence.
    IdentMaster: "iff_master", TWO, 0, 0, Helped;
    /// Answers to radars, or not.
    IdentReply: "iff_reply", TWO, 0, 0, Helped;
    /// Answer in mode 1.
    IdentMode1: "iff_mode_1", CUT, 0, 0, Helped;
    /// Answer in mode 3.
    IdentMode3: "iff_mode_3", CUT, 0, 0, Helped;
    /// Answer in mode 4, which is in code.
    IdentMode4: "iff_mode_4", Motion::Stops(&[&["middle"], &["on"], &["off"]]), 0, 0, Helped;
    /// Data link to the flight.
    DatalinkPower: "power_datalink", DATALINK, 0, 0, Helped;
    /// Sends and receives, or keeps silent.
    DatalinkMode: "datalink_mode", TWO, 0, 0, Helped;
    /// Erases codes and steerpoints.
    Zeroize: "zeroize", GUARDED, 0, 0, Pilot;
    /// Marks the answer for twenty seconds.
    IdentFlash: "iff_ident", BUTTON, 0, 0, PilotSpring;
    /// The same.
    IdentPosition: "iff_position", BUTTON, 0, 0, PilotSpring;
    /// Loads the mission and its codes again.
    DataLoad: "data_load", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key0: "key_0", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key1: "key_1", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key2: "key_2", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key3: "key_3", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key4: "key_4", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key5: "key_5", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key6: "key_6", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key7: "key_7", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key8: "key_8", BUTTON, 0, 0, PilotSpring;
    /// Digit.
    Key9: "key_9", BUTTON, 0, 0, PilotSpring;
    /// Takes an entry back, or closes the page.
    KeyClear: "key_clear", BUTTON, 0, 0, PilotSpring;
    /// Takes over what was typed.
    KeyEnter: "key_enter", BUTTON, 0, 0, PilotSpring;
    /// Next page.
    KeyMenu: "key_menu", BUTTON, 0, 0, PilotSpring;
    /// Takes an entry back.
    KeyRecall: "key_recall", BUTTON, 0, 0, PilotSpring;
    /// The next digit opens a page.
    KeyShift: "key_shift", BUTTON, 0, 0, PilotSpring;
    /// Takes over what was typed.
    NavigationEnter: "nav_enter", BUTTON, 0, 0, PilotSpring;
    /// Page of the steerpoint.
    PageNavigation: "ufc_nav", BUTTON, 0, 0, PilotSpring;
    /// Page of TACAN.
    PageTacan: "ufc_tacan", BUTTON, 0, 0, PilotSpring;
    /// Page of the landing system.
    PageLanding: "ufc_ils", BUTTON, 0, 0, PilotSpring;
    /// Page of the course to a station.
    PageBeacon: "ufc_beacon", BUTTON, 0, 0, PilotSpring;
    /// Page of the flight.
    PageDatalink: "ufc_datalink", BUTTON, 0, 0, PilotSpring;
    /// Page of the first radio.
    PageRadio1: "ufc_com_1", BUTTON, 0, 0, PilotSpring;
    /// Page of the second radio.
    PageRadio2: "ufc_com_2", BUTTON, 0, 0, PilotSpring;
    /// Page of the identification.
    PageIdentity: "ufc_iff", BUTTON, 0, 0, PilotSpring;
    /// List of steerpoints.
    PageList: "ufc_list", BUTTON, 0, 0, PilotSpring;
    /// Steerpoint.
    SideLeft1: "ufc_left_1", BUTTON, 0, 0, PilotSpring;
    /// TACAN.
    SideLeft2: "ufc_left_2", BUTTON, 0, 0, PilotSpring;
    /// Landing system.
    SideLeft3: "ufc_left_3", BUTTON, 0, 0, PilotSpring;
    /// First radio.
    SideRight1: "ufc_right_1", BUTTON, 0, 0, PilotSpring;
    /// Second radio.
    SideRight2: "ufc_right_2", BUTTON, 0, 0, PilotSpring;
    /// Identification.
    SideRight3: "ufc_right_3", BUTTON, 0, 0, PilotSpring;
    /// Marks a field, or opens a page.
    Option1: "ufc_option_1", BUTTON, 0, 0, PilotSpring;
    /// Marks a field, or opens a page.
    Option2: "ufc_option_2", BUTTON, 0, 0, PilotSpring;
    /// Marks a field, or opens a page.
    Option3: "ufc_option_3", BUTTON, 0, 0, PilotSpring;
    /// Marks a field, or opens a page.
    Option4: "ufc_option_4", BUTTON, 0, 0, PilotSpring;
    /// Marks a field, or opens a page.
    Option5: "ufc_option_5", BUTTON, 0, 0, PilotSpring;
    /// List of faults.
    FaultAcknowledge: "fault_ack", BUTTON, 0, 0, PilotSpring;
    /// Emergency frequency and code.
    EmergencyKey: "ufc_emergency", BUTTON, 0, 0, PilotSpring;
    /// Next field, or back to the flight data.
    DataControl: "ufc_data_control", Motion::Stops(&[&["middle"], &["up"], &["down"]]), 0, 0, PilotSpring;
    /// Parking brake.
    ParkingBrake: "parking_brake", Motion::Stops(&[&["off"], &["set"]]), 0, 1, Pilot;
    /// Chocks under the wheels. No control: the ground crew pulls them.
    Chocks: "chocks", STOPS_OFF_ON, 0, 1, Pilot;
    /// Position lights at the wingtips and the tail.
    ExteriorLights: "lights_exterior", STOPS_OFF_ON, 1, 0, Pilot;
    /// Lamp on the nose gear.
    LandingLight: "lights_landing", Motion::Stops(&[&["off"], &["taxi"], &["landing"]]), 2, 0, Pilot;
    /// Dims all lamps outside together.
    LightMaster: "lights_master", Motion::Knob, KNOB_FULL, KNOB_FULL, Helped;
    /// Anti-collision light: off, or a pattern of up to four flashes.
    LightStrobe: "lights_strobe", STROBE, 1, 0, Helped;
    /// Position lights steady or flashing.
    LightFlash: "lights_flash", Motion::Stops(&[&["steady"], &["flash"]]), 0, 0, Helped;
    /// Strips of dim light for pilots in formation.
    LightFormation: "lights_formation", Motion::Knob, 0, 0, Helped;
    /// Floodlights on the fins.
    LightTail: "lights_tail", STOPS_OFF_ON, 0, 0, Helped;
    /// White light that says who this is.
    LightIdentification: "lights_identification", STOPS_OFF_ON, 0, 0, Helped;
    /// Light on the refuelling door.
    LightRefuel: "lights_refuel", Motion::Knob, 0, 0, Helped;
    /// Lamp on the nose gear: as its own switch says, always, or never.
    LightNose: "lights_nose", Motion::Stops(&[&["middle"], &["on"], &["off"]]), 0, 0, Helped;
    /// Brightness of the console lights, or of all panels.
    PanelLight: "lights_panel", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Brightness of the consoles where `PanelLight` is the front panel.
    LightConsole: "lights_console", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Brightness of the instrument lights.
    LightInstruments: "lights_instruments", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Brightness of the data display.
    LightData: "lights_data", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Brightness of all screens.
    LightDisplays: "lights_displays", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Brightness of the up-front keys.
    LightKeys: "lights_keys", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Brightness of the warning lamps by night.
    LightWarning: "lights_warning", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Brightness of the angle-of-attack lamps.
    LightIndexer: "lights_indexer", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Floodlight over the consoles or the whole cockpit.
    LightFlood: "lights_flood", Motion::Knob, 0, 0, Pilot;
    /// Floodlight over the instruments.
    LightFloodInstruments: "lights_flood_instruments", Motion::Knob, 0, 0, Pilot;
    /// Lamp over the pilot's papers.
    LightChart: "lights_chart", Motion::Knob, 0, 0, Pilot;
    /// Lights every warning lamp while it is held.
    LampTest: "lamp_test", BUTTON, 0, 0, PilotSpring;
    /// Brightness of the head-up display.
    HudBrightness: "hud_brightness", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Radar.
    RadarPower: "radar_power", Motion::Stops(&[&["max", "on"], &["min", "off"]]), 0, 1, Helped;
    /// It sends, or keeps silent.
    RadarTransmit: "radar_transmit", CUT, 0, 0, Helped;
    /// What it does, as [`super::RadarMode`].
    RadarMode: "radar_mode", Motion::Stops(&[&["min", "search"], &["single target"], &["combat in the HUD"], &["combat, vertical"], &["combat, straight ahead"], &["ground map"], &["max", "moving targets"]]), 0, 0, Pilot;
    /// How far it looks to the sides. No control but keys of its page.
    RadarWidth: "radar_width", Motion::Stops(&[&["wide"], &["medium"], &["narrow"]]), 0, 0, Pilot;
    /// How high it looks; the middle is level.
    RadarElevation: "radar_elevation", Motion::Knob, KNOB_FULL / 2, KNOB_FULL / 2, Pilot;
    /// All that sends keeps silent.
    EmissionSilent: "emission_silent", Motion::Stops(&[&["norm"], &["silent"]]), 0, 0, Helped;
    /// How strongly the radar sends.
    EmissionLevel: "emission_level", Motion::Knob, KNOB_FULL, KNOB_FULL, Helped;
    /// Warning receiver.
    RwrPower: "rwr_power", CUT, 0, 1, Helped;
    /// Moves symbols of the warning receiver apart, or back.
    RwrSeparate: "rwr_separate", BUTTON, 0, 0, PilotSpring;
    /// Shows ships on it, or not.
    RwrShip: "rwr_ship", BUTTON, 0, 0, PilotSpring;
    /// Sensor for the flames of missiles.
    MissileWarning: "missile_warning", CUT, 0, 1, Helped;
    /// Tells of launches, or not.
    LaunchWarning: "ew_warning", CUT, 0, 0, Helped;
    /// Dispenser of flares and chaff.
    DispenserPower: "dispenser_power", CUT, 0, 1, Helped;
    /// What it does, as [`super::DispenserMode`].
    DispenserMode: "dispenser_mode", Motion::Stops(&[&["min", "off"], &["stby"], &["man"], &["semi"], &["max", "auto"]]), 2, 0, Helped;
    /// Flares and chaff, flares, or chaff.
    DispenserLoad: "dispenser_select", Motion::Stops(&[&["min", "flares and chaff"], &["flares"], &["max", "chaff"]]), 0, 0, Helped;
    /// Bundles for one press: 1, 2 or 4. No control but a key of a page.
    DispenserProgram: "dispenser_program", Motion::Stops(&[&["1"], &["2"], &["4"]]), 0, 0, Pilot;
    /// Jammer.
    JammerPower: "jammer_power", MASTER, 0, 0, Helped;
    /// It sends all the time.
    JammerEnable: "jammer_enable", GUARDED, 0, 0, Helped;
    /// Off, standby, by itself, all the time.
    JammerMode: "jammer_mode", Motion::Stops(&[&["min", "off"], &["stby"], &["auto"], &["max", "always"]]), 0, 0, Helped;
    /// It answers, or sends all the time.
    JammerSet: "jammer_set", TWO, 0, 0, Helped;
    /// Strength of its noise.
    JammerTransmit: "jammer_transmit", Motion::Knob, KNOB_FULL, KNOB_FULL, Helped;
    /// How closely it listens.
    JammerReceive: "jammer_receive", Motion::Knob, KNOB_FULL, KNOB_FULL, Helped;
    /// Keeps it warm while it is silent, or not.
    JammerStandby: "jammer_standby", Motion::Stops(&[&["max", "kept warm"], &["min", "cools"]]), 0, 0, Helped;
    /// Camera for targets on the ground.
    SensorPower: "sensor_power", Motion::Stops(&[&["on"], &["middle"], &["off"]]), 0, 2, Helped;
    /// Station with the camera that looks ahead for the HUD.
    SensorLeft: "sensor_station_left", CUT, 0, 1, Helped;
    /// Station with the camera for targets.
    SensorRight: "sensor_station_right", CUT, 0, 1, Helped;
    /// Laser that measures how far the target is.
    LaserArm: "laser_arm", Motion::Stops(&[&["off"], &["arm", "on"]]), 0, 0, Pilot;
    /// Antenna of the set that answers who the jet is.
    IdentAntenna: "iff_antenna", Motion::Stops(&[&["upper"], &["lower"]]), 0, 0, Helped;
    /// The pilot's own microphone is always heard.
    HotMic: "intercom_hot_mic", STOPS_OFF_ON, 0, 0, Helped;
    /// Loudness of the warning that the ground is near.
    TerrainVolume: "terrain_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Loudness of everything in the helmet.
    MasterVolume: "master_volume", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Page with wind and clouds.
    PageWeather: "ufc_weather", Motion::Stops(&[&["middle"], &["up"], &["down"]]), 0, 0, PilotSpring;
    /// Doors of the main bay: by themselves, or kept shut.
    BayMain: "bay_main", DOORS, 0, 0, Helped;
    /// Doors of the side bays.
    BaySide: "bay_side", DOORS, 0, 0, Helped;
    /// Throws everything off but the first pair of AIM-9s.
    JettisonEmergency: "jettison_emergency", BUTTON, 0, 0, PilotSpring;
    /// Lets a jettison work on the wheels too.
    JettisonGround: "jettison_ground", Motion::Stops(&[&["up"], &["down"]]), 0, 0, Helped;
    /// Throws off what is chosen. The F/A-18C has a knob for it.
    JettisonSelect: "jettison_select", Motion::Stops(&[&["out", "min"], &["in", "max"]]), 0, 0, PilotSpring;
    /// What that is, besides the stations. No control but a key of a page.
    JettisonLoad: "jettison_load", Motion::Stops(&[&["off"], &["tanks"], &["bombs"], &["AIM-120"], &["AIM-9"]]), 0, 0, Pilot;
    /// Station under the body, chosen or not.
    StationCentre: "station_centre", BUTTON, 0, 0, PilotSpring;
    /// Inner station of the left wing.
    StationLeftInner: "station_left_inner", BUTTON, 0, 0, PilotSpring;
    /// Outer station of the left wing.
    StationLeftOuter: "station_left_outer", BUTTON, 0, 0, PilotSpring;
    /// Inner station of the right wing.
    StationRightInner: "station_right_inner", BUTTON, 0, 0, PilotSpring;
    /// Outer station of the right wing.
    StationRightOuter: "station_right_outer", BUTTON, 0, 0, PilotSpring;
    /// Second release button, which also opens a hook that hangs.
    AlternateRelease: "weapon_alt_release", BUTTON, 0, 0, PilotSpring;
    /// Lets stores fall that hang, by their own weight.
    AuxiliaryRelease: "weapon_aux_release", Motion::Stops(&[&["up"], &["down"]]), 0, 0, Helped;
    /// Bombs for one press, as [`super::BOMB_COUNT`]. A key of a page.
    BombCount: "bomb_count", Motion::Stops(&[&["1"], &["2"]]), 0, 0, Pilot;
    /// How far apart they fall, as [`super::BOMB_SPACING_M`]. A key of a page.
    BombSpacing: "bomb_spacing", Motion::Stops(&[&["10 m"], &["25 m"], &["50 m"]]), 0, 0, Pilot;
    /// When the fuse is live, as [`super::BOMB_FUSE_S`]. A key of a page.
    BombFuse: "bomb_fuse", Motion::Stops(&[&["2 s"], &["5 s"], &["safe"]]), 0, 0, Pilot;
    /// By hand, or by the computer as the mark meets the target. A key.
    BombRelease: "bomb_release", Motion::Stops(&[&["hand"], &["computer"]]), 0, 0, Pilot;
    /// Motor of the seat.
    SeatHeight: "seat_height", Motion::Stops(&[&["middle"], &["up"], &["dn"]]), 0, 0, Pilot;
    /// Warmth of the pilot's suit.
    SuitTemperature: "suit_temperature", Motion::Knob, KNOB_FULL / 2, KNOB_FULL / 2, Pilot;
    /// How well the rest holds the hand on the stick.
    HandRest: "hand_rest", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Camera that films the canards.
    CameraCanard: "camera_canard", CUT, 0, 0, Pilot;
    /// Camera that films the nozzles.
    CameraNozzle: "camera_nozzle", CUT, 1, 1, Pilot;
    /// Camera that films the tail.
    CameraTail: "camera_tail", CUT, 1, 1, Pilot;
    /// Pictures a second.
    CameraRate: "camera_rate", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Recorder of the test flight.
    RecorderRun: "recorder_run", STOPS_OFF_ON, 0, 0, Pilot;
    /// Sets a mark in the recording.
    RecorderEvent: "recorder_event", BUTTON, 0, 0, PilotSpring;
    /// What the recorder shows.
    RecorderChannel: "recorder_channel", Motion::Knob, 0, 0, Pilot;
    /// How often it writes.
    RecorderRate: "recorder_rate", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// Sends the measurements to the ground.
    TelemetryPower: "telemetry_power", CUT, 0, 0, Pilot;
    /// How strongly.
    TelemetryLevel: "telemetry_level", Motion::Knob, KNOB_FULL, KNOB_FULL, Pilot;
    /// The ground listens on one channel.
    TelemetryChannel: "telemetry_channel", Motion::Knob, 0, 0, Pilot;
    /// Strain gauges in wings and canards.
    TelemetryStrain: "telemetry_strain", CUT, 0, 0, Pilot;
}

const STOPS_OFF_ON: Motion = Motion::Stops(OFF_ON);
/// First stop on, second off.
const CUT: Motion = Motion::Stops(&[&["on"], &["off"]]);
const DOORS: Motion = Motion::Stops(&[&["auto"], &["shut"]]);
const TWO: Motion = Motion::Stops(&[&["min"], &["max"]]);
const DATALINK: Motion = Motion::Stops(&[&["on", "up"], &["off", "down"]]);
const TRIM: Motion = Motion::Stops(&[&["centre"], &["left"], &["right"]]);
const CAS: Motion = Motion::Stops(&[&["on"], &["reset"]]);
const RATIO: Motion = Motion::Stops(&[&["auto"], &["emer"]]);
const ANTI_ICE: Motion = Motion::Stops(&[&["middle"], &["on"], &["off"]]);
const TANK_VALVE: Motion = Motion::Stops(&[&["norm"], &["stop", "inhib"]]);
/// Under a cover, up when all is well.
const GUARDED: Motion = Motion::Stops(&[&["up"], &["down"]]);
/// Up feeds a device, down cuts it off.
const POWER: Motion = Motion::Stops(&[&["down"], &["up"]]);
const MASTER: Motion = Motion::Stops(&[&["off", "down"], &["on", "up"]]);
const BUTTON: Motion = Motion::Stops(&[&["out"], &["in"]]);
const STROBE: Motion = Motion::Stops(&[&["off"], &["on", "1"], &["2"], &["3"], &["4"]]);
/// The starter's switch has a third position that no jet labels: a second
/// click stops the starter.
const STARTER: Motion = Motion::Stops(&[&["off"], &["start"], &["stop"]]);
const FUEL: Motion = Motion::Stops(&[&["cut off"], &["idle"]]);

impl Switch {
    /// How many there are.
    pub const COUNT: usize = Self::ALL.len();

    /// The control with this id.
    pub fn by_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|s| s.id() == id)
    }

    /// Its id in `cockpit_controls.ron`.
    pub const fn id(self) -> &'static str {
        self.row().id
    }

    /// Its place in [`Switch::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Position in flight, with everything set right.
    pub const fn flight(self) -> u8 {
        self.row().flight
    }

    /// Whether it turns freely.
    pub const fn is_knob(self) -> bool {
        matches!(self.row().motion, Motion::Knob)
    }

    /// Whether it is only on or off.
    pub const fn is_on_off(self) -> bool {
        matches!(self.row().motion, Motion::Stops(s) if s.len() == 2)
    }

    /// How many places it has, if it does not turn freely.
    pub const fn stops(self) -> Option<usize> {
        match self.row().motion {
            Motion::Stops(s) => Some(s.len()),
            Motion::Knob => None,
        }
    }

    /// What its place `at` is called.
    pub fn stop_name(self, at: u8) -> &'static str {
        match self.row().motion {
            Motion::Stops(s) => s
                .get(usize::from(at))
                .and_then(|n| n.last())
                .map_or("", |n| *n),
            Motion::Knob => "",
        }
    }

    /// Whether it can stand at `at`.
    pub const fn can_be(self, at: u8) -> bool {
        let last = match self.row().motion {
            Motion::Stops(s) => s.len() - 1,
            Motion::Knob => KNOB_FULL as usize,
        };
        at as usize <= last
    }

    /// The position that a stop with this name means.
    pub fn at_stop(self, name: &str) -> Option<u8> {
        let Motion::Stops(stops) = self.row().motion else {
            return None;
        };
        let is_named = |names: &&[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(name));
        (stops.iter().position(is_named)).and_then(|i| u8::try_from(i).ok())
    }

    /// Whether the helper may set it.
    pub const fn is_helped(self) -> bool {
        matches!(self.row().care, Helped | Spring)
    }

    /// Whether it changes nothing but lights and brakes, so that a pilot can
    /// work it while a server runs the systems.
    pub const fn is_own_affair(self) -> bool {
        self.is_knob()
            || self.is_for_navigation()
            || matches!(
                self,
                Self::ParkingBrake
                    | Self::ExteriorLights
                    | Self::LandingLight
                    | Self::LightStrobe
                    | Self::LightFlash
                    | Self::LightTail
                    | Self::LightIdentification
                    | Self::LightNose
                    | Self::LampTest
                    | Self::FuelGauge
                    | Self::GearHorn
                    | Self::HookBypass
                    | Self::RadarPower
                    | Self::RadarTransmit
                    | Self::RadarMode
                    | Self::RadarWidth
                    | Self::RwrPower
                    | Self::RwrSeparate
                    | Self::RwrShip
                    | Self::MissileWarning
                    | Self::LaunchWarning
                    | Self::SensorPower
                    | Self::SensorLeft
                    | Self::SensorRight
                    | Self::LaserArm
                    | Self::IdentAntenna
                    | Self::HotMic
                    | Self::PageWeather
                    | Self::SeatHeight
                    | Self::CameraCanard
                    | Self::CameraNozzle
                    | Self::CameraTail
                    | Self::RecorderRun
                    | Self::RecorderEvent
                    | Self::TelemetryPower
                    | Self::TelemetryStrain
            )
    }

    /// Whether no engine can be started while it stands wrong.
    pub const fn stops_a_start(self) -> bool {
        matches!(
            self,
            Self::Apu | Self::EngineMaster | Self::EngineMaster2 | Self::ExternalPower
        )
    }

    /// Whether a knob turns on past its last place. The navigation looks only
    /// at how far it was moved.
    pub const fn is_endless(self) -> bool {
        matches!(
            self,
            Self::HeadingSet
                | Self::CourseSet
                | Self::SteerpointKnob
                | Self::Channel1
                | Self::Channel2
        )
    }

    /// Whether it changes only what the pilot sees and hears of navigation and
    /// radios. A server has no part in that.
    const fn is_for_navigation(self) -> bool {
        let i = self.index();
        i >= Self::InertialMode.index() && i <= Self::DataControl.index()
    }

    /// Whether it goes back to its first stop when let go.
    pub const fn springs(self) -> bool {
        matches!(self.row().care, Spring | PilotSpring)
    }

    /// The switch for the digital control of this engine.
    pub const fn engine_control(side: usize) -> Self {
        if side == 0 {
            Self::EngineControl
        } else {
            Self::EngineControl2
        }
    }

    /// The anti-ice switch for this engine.
    pub const fn anti_ice(side: usize) -> Self {
        if side == 0 {
            Self::AntiIce
        } else {
            Self::AntiIce2
        }
    }

    /// The generator's switch for this engine, as in [`Panel::fuel`].
    pub const fn generator(side: usize) -> Self {
        if side == 0 {
            Self::Generator
        } else {
            Self::Generator2
        }
    }

    /// The master switch of this engine.
    pub const fn engine_master(side: usize) -> Self {
        if side == 0 {
            Self::EngineMaster
        } else {
            Self::EngineMaster2
        }
    }

    /// The starter's switch for this engine, as in [`Panel::fuel`].
    pub const fn starter(side: usize) -> Self {
        if side == 0 {
            Self::Starter
        } else {
            Self::Starter2
        }
    }

    /// The fuel lever of this engine.
    pub const fn fuel(side: usize) -> Self {
        if side == 0 { Self::Fuel } else { Self::Fuel2 }
    }
}

/// The position of every control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panel {
    at: [u8; Switch::COUNT],
}

impl Default for Panel {
    /// Ready to fly.
    fn default() -> Self {
        Self::FLIGHT
    }
}

impl Panel {
    /// Every switch in its flight position.
    const FLIGHT: Self = {
        let (mut at, mut i) = ([0; Switch::COUNT], 0);
        while i < Switch::COUNT {
            at[i] = Switch::ALL[i].row().flight;
            i += 1;
        }
        Self { at }
    };

    /// As the ground crew leaves a parked jet.
    const PARKED: Self = {
        let (mut at, mut i) = ([0; Switch::COUNT], 0);
        while i < Switch::COUNT {
            at[i] = Switch::ALL[i].row().parked;
            i += 1;
        }
        Self { at }
    };

    /// As the ground crew leaves a parked jet.
    pub const fn parked() -> Self {
        Self::PARKED
    }

    /// Where a control stands.
    pub const fn at(&self, s: Switch) -> u8 {
        self.at[s.index()]
    }

    /// Moves a control. A position that it does not have changes nothing.
    pub const fn set(&mut self, s: Switch, at: u8) {
        if s.can_be(at) {
            self.at[s.index()] = at;
        }
    }

    /// Whether a control is on: anywhere but at its first stop.
    pub const fn on(&self, s: Switch) -> bool {
        self.at(s) != 0
    }

    /// Switches a control on or off.
    pub const fn turn(&mut self, s: Switch, on: bool) {
        self.set(s, on as u8);
    }

    /// How far a knob is turned up, `0.0..=1.0`.
    pub fn knob(&self, s: Switch) -> f32 {
        f32::from(self.at(s)) / f32::from(KNOB_FULL)
    }

    /// Fuel to the left or only engine (0) or the right one (1).
    pub const fn fuel(&self, side: usize) -> bool {
        self.on(Switch::fuel(side))
    }

    /// Fuel on or off for every engine.
    pub const fn set_fuel(&mut self, on: bool) {
        self.turn(Switch::Fuel, on);
        self.turn(Switch::Fuel2, on);
    }

    /// What is asked of the starter for this engine.
    pub const fn starter(&self, side: usize) -> StarterOrder {
        match self.at(Switch::starter(side)) {
            1 => StarterOrder::Start,
            2 => StarterOrder::Stop,
            _ => StarterOrder::None,
        }
    }

    /// Holds the starter's switch for this engine.
    pub const fn set_starter(&mut self, side: usize, order: StarterOrder) {
        self.set(Switch::starter(side), order as u8);
    }

    /// Lets go of everything that springs back.
    pub fn release(&mut self) {
        for &s in Switch::ALL.iter().filter(|s| s.springs()) {
            self.at[s.index()] = 0;
        }
    }

    /// Lamp on the nose gear.
    pub const fn landing_light(&self) -> LandingLight {
        match self.at(Switch::LandingLight) {
            0 => LandingLight::Off,
            1 => LandingLight::Taxi,
            _ => LandingLight::Landing,
        }
    }

    /// Switches the lamp on the nose gear.
    pub const fn set_landing_light(&mut self, light: LandingLight) {
        let at = match light {
            LandingLight::Off => 0,
            LandingLight::Taxi => 1,
            LandingLight::Landing => 2,
        };
        self.set(Switch::LandingLight, at);
    }

    /// Puts the switches that a jet has not got where they belong in flight,
    /// so that nothing waits for them. The pilot's oldest ones stay: every jet
    /// has them, or a part of another that does their work.
    pub fn forget(&mut self, has: impl Fn(Switch) -> bool) {
        for &s in Switch::ALL.iter().filter(|&&s| s.is_helped() && !has(s)) {
            self.at[s.index()] = s.flight();
        }
    }

    /// Whether brake or chocks hold the main wheels at this ground speed.
    pub fn holds_wheels(&self, ground_speed_mps: f64) -> bool {
        self.on(Switch::ParkingBrake)
            || (self.on(Switch::Chocks) && ground_speed_mps < CHOCKS_HOLD_BELOW_MPS)
    }

    /// The controls that stand elsewhere than in `before`.
    pub fn moved_since(&self, before: &Self) -> impl Iterator<Item = (Switch, u8)> {
        let (now, before) = (*self, *before);
        (Switch::ALL.iter())
            .map(move |&s| (s, now.at(s), before.at(s)))
            .filter_map(|(s, now, was)| (now != was).then_some((s, now)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_switch_is_found_by_its_id_and_starts_where_it_can_stand() {
        for (i, &s) in Switch::ALL.iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(Switch::by_id(s.id()), Some(s), "{s:?} shares its id");
            for panel in [Panel::default(), Panel::parked()] {
                assert!(s.can_be(panel.at(s)), "{s:?}");
            }
        }
        assert_eq!(Switch::by_id("weapon_mode"), None);
    }

    #[test]
    fn a_control_cannot_stand_where_it_has_no_stop() {
        let mut p = Panel::default();
        p.set(Switch::Battery, 2);
        assert!(p == Panel::default());
        p.set(Switch::PanelLight, KNOB_FULL + 1);
        assert_eq!(p.knob(Switch::PanelLight), 1.0);
        for (name, at) in [("off", 0), ("Taxi", 1), ("landing", 2)] {
            assert_eq!(Switch::LandingLight.at_stop(name), Some(at));
        }
        assert_eq!(Switch::LandingLight.at_stop("on"), None);
    }

    #[test]
    fn only_what_moved_is_told() {
        let (from, to) = (Panel::parked(), Panel::default());
        let mut p = from;
        let mut count = 0;
        for (s, at) in to.moved_since(&from) {
            p.set(s, at);
            count += 1;
        }
        assert!(p == to && count > 5);
        assert_eq!(to.moved_since(&to).count(), 0);
    }

    #[test]
    fn a_spring_lets_go() {
        let mut p = Panel::parked();
        p.set_starter(1, StarterOrder::Stop);
        assert_eq!(p.starter(1), StarterOrder::Stop);
        assert_eq!(p.starter(0), StarterOrder::None);
        p.release();
        assert!(p == Panel::parked());
    }
}
