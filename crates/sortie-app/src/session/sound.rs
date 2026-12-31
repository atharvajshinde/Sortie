//! What a flight sounds like.

use sortie_audio::{
    AudioFrameInput, EngineSound, FilmControls, FrameControls, PilotControls, SeekerAudioMode,
    StartControls,
};
use sortie_sim::missile::SeekerTone;
use sortie_sim::systems::Switch;
use sortie_sim::systems::spec::Device;
use sortie_sim::twin::{LEFT, RIGHT};

use super::FlightSession;
use crate::cameras::CameraMode;
use crate::flexing::Flexing;

/// Slower contacts are sliding, not a bump, m/s.
const BUMP_MPS: f64 = 2.5;

impl FlightSession {
    /// Builds per-frame audio telemetry from the latest simulation state and events.
    pub fn audio_frame(&self, paused: bool) -> AudioFrameInput {
        let player = self.world.player();
        let st = &player.state;
        // Without the canopy the wind and the engine are right there.
        let in_cockpit = matches!(self.camera.mode, CameraMode::Cockpit | CameraMode::Padlock)
            && !self.ending.is_leaving()
            && !self.is_filmed();
        let heard_film = self.film_sound();
        let sounds = self.powers(Device::Warnings) && !self.is_filmed();
        let knob = |s| self.inputs.panel.knob(s);
        let helmet = self.helmet_volume();
        // The ground is near: its own knob is for that.
        let ground = st.systems.flight.recovers;
        let alarm = if ground {
            Switch::TerrainVolume
        } else {
            Switch::WarningVolume
        };
        let quiet = self.inputs.panel.on(Switch::VoiceWarning) && !self.ending.is_falling();
        let warning_active = sounds
            && !quiet
            && (self.ending.is_falling()
                || player.damage.on_fire
                || (!st.all_engines_run() && !st.gear.weight_on_wheels)
                || st.worst_engine_health() < 0.35
                || self.horn_sounds()
                || ground
                || (st.alpha_rad.to_degrees() > 21.0 && !st.gear.weight_on_wheels)
                || st.is_fuel_low(&self.world.airframe.spec));
        let seeker_mode = match self.seeker_tone {
            SeekerTone::Silent => SeekerAudioMode::Silent,
            SeekerTone::Growl => SeekerAudioMode::Growl,
            SeekerTone::Lock => SeekerAudioMode::Lock,
        };
        let heard = |side| {
            let e = st.engine_on(side);
            EngineSound {
                running: e.running,
                n2: e.n2 as f32,
                afterburner: e.afterburner as f32,
            }
        };
        let left = heard(LEFT);
        let started = st.systems.starter.crank;
        let fastest = st.engines().iter().fold(0.0, |n: f64, e| n.max(e.n2)) as f32;
        AudioFrameInput {
            paused,
            in_cockpit,
            rpm_frac: left.n2,
            engine_running: left.running,
            afterburner: left.afterburner,
            right_engine: (st.banks().1 > 1).then(|| heard(RIGHT)),
            cas_mps: st.cas_mps as f32,
            firing_gun: self.frame_events.player_gun_fired,
            seeker_mode,
            warning_active,
            seeker_down: 1.0 - helmet * knob(Switch::MissileVolume),
            warning_down: 1.0 - helmet * knob(alarm),
            trigger_threat: if self.threat_rose && sounds {
                helmet * knob(Switch::ThreatVolume)
            } else {
                0.0
            },
            hot_mic: if self.inputs.panel.on(Switch::HotMic) && sounds {
                helmet
            } else {
                0.0
            },
            beacon: if sounds && in_cockpit {
                helmet * self.beacon_loudness()
            } else {
                0.0
            },
            trigger_missile: self.frame_events.player_missile_launched,
            others_launch: self.din.launch,
            others_gun: self.din.gun,
            trigger_flare: self.frame_events.player_flare_deployed,
            trigger_explosion: !self.frame_events.explosions.is_empty(),
            trigger_release: self.frame_events.player_bomb_dropped
                || self.frame_events.player_jettisoned > 0,
            trigger_eject: self.seat_fired,
            // Heard by who sees it.
            trigger_chute: self.chute_fired && self.ending.on,
            alarm_hurries: self.ending.is_falling(),
            film: heard_film.map(|(time_s, f)| FilmControls {
                time_s,
                roar: f.roar,
                wind: f.wind,
                breath: f.breath,
            }),
            silent: self.ending.is_dark() && !paused,
            trigger_hit: self.player_hit_something(),
            sonic_boom: self.boom,
            engine_unheard: self.outruns_sound,
            rush: self.rush,
            wheels: self.shaking.wheels,
            soft_ground: st.gear.soft_ground,
            slab_joint: self.shaking.joint,
            touchdown: self.shaking.touchdown,
            engine_faded: self.engine_way.0,
            engine_shift: self.engine_way.1,
            frame: if self.rides && player.is_alive() {
                self.flex_of(player.id, |f| f.heard(self.shaking.wheels))
            } else {
                FrameControls::default()
            },
            boom_far: self.air.realistic && self.boom < FAR_BOOM,
            pilot: if let Some((_, f)) = heard_film {
                PilotControls {
                    airflow: f.airflow,
                    ..PilotControls::default()
                }
            } else if player.is_alive() {
                let mut body = self.body.sounds(st.pilot_g_effect as f32);
                if self.inputs.panel.on(Switch::SuitTest) && st.systems.air.suit {
                    // The test fills the suit.
                    body.suit = 1.0;
                }
                body
            } else {
                PilotControls::default()
            },
            head_yaw_rad: self.camera.head.yaw_rad(),
            thunder: self.thunder_now,
            start: StartControls {
                core_rpm: started.map_or(fastest, |c| st.engine_on(c.side).n2 as f32),
                starter: st.systems.cranking(),
                // Each engine of a twin is heard to light.
                burning: started.map_or(st.all_engines_run(), |c| st.engine_on(c.side).running),
                avionics: self.powers(Device::Displays),
                hydraulics: st.systems.pressure as f32,
                unit: if st.systems.electrics.emergency {
                    1.0
                } else {
                    st.systems.starter.speed as f32
                },
                pumps: self.powers(Device::FuelPumps),
                cabin_air: st.systems.air.suit && self.powers(Device::CabinAir),
                hydraulic_flow: self.inputs.pitch.abs().max(self.inputs.roll.abs()) as f32,
            },
            switch: None,
        }
    }

    /// The pilot's own body is in the picture.
    pub(super) fn shows_body(&self) -> bool {
        self.show_body && !self.ending.is_leaving()
    }

    /// Something about the bending of jet `id`; nothing if it is new.
    pub(super) fn flex_of<T: Default>(&self, id: u32, what: impl Fn(&Flexing) -> T) -> T {
        self.flexing.get(&id).map(what).unwrap_or_default()
    }

    /// Whether the player's jet slides along on its skin.
    pub(super) fn scrapes(&self) -> bool {
        let me = self.world.player().id;
        (self.frame_events.impacts.iter()).any(|(id, hit)| *id == me && hit.rubbed_j_per_kg > 0.0)
    }

    /// Speed at which the player's jet ran into something this frame, m/s,
    /// if it was more than a scratch.
    pub(super) fn ran_into(&self) -> Option<f64> {
        let me = self.world.player().id;
        (self.frame_events.impacts.iter())
            .filter(|(id, hit)| *id == me && hit.hurts() && hit.speed_mps > BUMP_MPS)
            .map(|(_, hit)| hit.speed_mps)
            .max_by(f64::total_cmp)
    }
}

/// A boom quieter than this has come far enough to lose its edges.
const FAR_BOOM: f32 = 0.35;
