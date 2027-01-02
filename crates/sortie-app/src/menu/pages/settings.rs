//! The pages of the settings, the pilot and the music.

use sortie_audio::{MusicSettings, PlayState, RepeatMode};
use sortie_core::sky_effects::SkyEffect;
use sortie_render::ui_overlay::UiItem;
use sortie_sim::systems::{Failures, Handling};
use sortie_sim::wind::WindLevel;

use super::super::{Act, Field, MenuData, MusicRow, Page, Row};
use super::{
    action, choice, fact, heading, link, link_with, on_off, percent_slider, row, text, warning,
};
use crate::settings::{PilotSettings, Quality, Settings, Units, tier_label};

pub(super) fn settings() -> Vec<Row> {
    vec![
        link(
            "Graphics",
            Page::Graphics,
            "Quality, resolution, fullscreen and frame rate.",
        ),
        link("Sound", Page::Sound, "Volumes, and your own music."),
        link(
            "Controls",
            Page::Controls,
            "Keys, gamepad, stick and throttle.",
        ),
        link(
            "Interface",
            Page::Interface,
            "Units, HUD brightness, night cards and hints.",
        ),
        link(
            "Pilot",
            Page::Pilot,
            "Auto look, head movement, G effects and body.",
        ),
        link(
            "Packs",
            Page::Packs,
            "Finer ground for the maps. Free, and the game is complete without.",
        ),
        link(
            "Updates",
            Page::Updates,
            "Check for newer versions of Sortie and download only changed files.",
        ),
        link("Credits", Page::Credits, "Who made the parts of Sortie."),
    ]
}

pub(super) fn graphics(d: &MenuData<'_>) -> Vec<Row> {
    let s = &*d.settings;
    let quality = match s.quality {
        Quality::Automatic => "Automatic",
        Quality::Low => "Low",
        Quality::Medium => "Medium",
        Quality::High => "High",
    };
    let resolution = s
        .resolution_percent
        .map_or_else(|| "Automatic".to_owned(), |p| format!("{p}%"));
    let mut rows = vec![
        choice(
            "Quality",
            quality,
            Act::Set(Field::Quality),
            "Detail of the world and the jet. Takes effect the next time Sortie starts.",
        ),
        fact("Quality in use now", tier_label(d.tier)),
        choice(
            "3D resolution",
            resolution,
            Act::Set(Field::Resolution),
            "Lower is faster and softer; FSR 1 keeps edges clean. Automatic is full, but adapts on Low quality.",
        ),
        choice(
            "Cinema mode",
            on_off(s.cinema),
            Act::Set(Field::Cinema),
            "As if filmed: a wide lens, stronger glare, dark plain colours and a little grain. Costs a little speed, most on Low quality.",
        ),
        choice(
            "Motion blur",
            s.motion_blur.label(),
            Act::Set(Field::MotionBlur),
            "Streaks the ground at speed; jets always stay sharp. Medium and High quality only.",
        ),
        choice(
            "Air effects",
            s.air_effects.label(),
            Act::Set(Field::AirEffects),
            "Vapour, booms and wind. Realistic follows the moisture of the air and the speed of sound.",
        ),
        choice(
            "Canopy glass",
            s.canopy_glass.label(),
            Act::Set(Field::CanopyGlass),
            "The curved glass bends the world and glares in the sun. On Low quality it only glares.",
        ),
        choice(
            "HUD glass",
            s.hud_glass.label(),
            Act::Set(Field::HudGlass),
            "The pane before you. Real mirrors the sky behind you, Clear hardly does, Off takes it away. The symbols stay.",
        ),
        link(
            "Sky effects",
            Page::SkyEffects,
            "Lightning, rain, contrails and other touches, each on its own.",
        ),
        choice(
            "Fullscreen",
            on_off(s.fullscreen),
            Act::Set(Field::Fullscreen),
            "Fill the screen without a window border.",
        ),
        choice(
            "Wait for the display",
            on_off(s.vsync),
            Act::Set(Field::Vsync),
            "Vsync: stops the picture tearing. Turn it off for the lowest delay.",
        ),
        choice(
            "Frame rate limit",
            s.fps_limit
                .map_or_else(|| "None".to_owned(), |l| format!("{l} per second")),
            Act::Set(Field::FpsLimit),
            "Saves power and heat, and evens out the pace. Above the display's own rate it has no effect while waiting for the display.",
        ),
        choice(
            "Show frame rate",
            on_off(s.show_fps),
            Act::Set(Field::ShowFps),
            "Frames per second at the bottom of the screen.",
        ),
    ];
    if s.quality.tier().is_some_and(|t| t != d.tier) {
        rows.insert(2, warning("Restart needed", "To change quality"));
    }
    rows.push(defaults(Field::DefaultGraphics));
    rows
}

pub(super) fn sky_effects(d: &MenuData<'_>) -> Vec<Row> {
    let on = &d.settings.sky_effects;
    let entry = |e: SkyEffect| {
        let (label, help) = match e {
            SkyEffect::Shafts => (
                "Shafts of light",
                "Sunbeams under broken cloud. High quality only.",
            ),
            SkyEffect::Glory => (
                "Glory",
                "Your jet's shadow on a cloud below, ringed with colour. Medium and High quality only.",
            ),
            SkyEffect::Contrails => (
                "Contrails",
                "White trails in cold air, longest near ice clouds.",
            ),
            SkyEffect::Lightning => (
                "Lightning and thunder",
                "Flashes in storm clouds. Turn it off if flashing light troubles you.",
            ),
            SkyEffect::Rain => ("Rain", "Grey curtains of rain under storm clouds."),
            SkyEffect::Drops => (
                "Drops on the canopy",
                "Water on the glass in rain and cloud. Medium and High quality only.",
            ),
        };
        choice(
            label,
            on_off(on.has(e)),
            Act::Set(Field::SkyEffect(e)),
            help,
        )
    };
    let mut rows: Vec<Row> = SkyEffect::ALL.into_iter().map(entry).collect();
    rows.push(defaults(Field::DefaultSkyEffects));
    rows
}

pub(super) fn defaults(field: Field) -> Row {
    action(
        "Restore defaults",
        Act::Set(field),
        "Put everything on this page back as it was.",
    )
}

pub(super) fn sound(d: &MenuData<'_>) -> Vec<Row> {
    let s = &*d.settings;
    let volume = |label, v, f, help| percent_slider(label, v, 0, 100, Act::Set(f), help);
    vec![
        volume(
            "Everything",
            s.master_percent,
            Field::Master,
            "All sound, including music.",
        ),
        volume(
            "Engine and air",
            s.engine_percent,
            Field::Engine,
            "The jet and the wind.",
        ),
        volume(
            "Weapons",
            s.weapons_percent,
            Field::Weapons,
            "Gun, missiles, flares and explosions.",
        ),
        volume(
            "Warnings",
            s.warnings_percent,
            Field::Warnings,
            "Cockpit alarms and the missile's seeker tone.",
        ),
        volume(
            "Pilot",
            s.pilot_percent,
            Field::PilotSounds,
            "Your breath, heartbeat and G-suit, heard in the cockpit.",
        ),
        choice(
            "Radio calls",
            on_off(s.radio_calls),
            Act::Set(Field::RadioCalls),
            "Your wingman, the controller and the instructor speak to you.",
        ),
        volume(
            "Radio volume",
            s.radio_percent,
            Field::RadioVolume,
            "How loud the calls are. At 0% you still read them.",
        ),
        link_with(
            "Music",
            d.music
                .current_name()
                .unwrap_or("Your own tracks")
                .to_owned(),
            Page::Music,
            "Play WAV and MP3 files from your music folder.",
        ),
        defaults(Field::DefaultSound),
    ]
}

pub(super) fn state_label(state: PlayState) -> &'static str {
    match state {
        PlayState::Stopped => "Stopped",
        PlayState::Loading => "Loading",
        PlayState::Playing => "Playing",
        PlayState::Paused => "Paused",
    }
}

fn clock(s: f64) -> String {
    let t = s.max(0.0) as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

pub(super) fn music(d: &MenuData<'_>) -> Vec<Row> {
    let p = &*d.music;
    let s = &p.settings;
    let act = |r| Act::Music(r);
    let mut rows = Vec::new();
    if p.tracks().is_empty() {
        rows.push(text(format!(
            "No tracks yet. Drop WAV or MP3 files on the window, or put them in {}.",
            p.dir().display()
        )));
    } else {
        let status = p.status();
        let time = if status.duration_s > 0.0 {
            format!(
                "{} of {}",
                clock(status.position_s),
                clock(status.duration_s)
            )
        } else {
            String::new()
        };
        rows.push(fact(p.current_name().unwrap_or("Nothing playing"), time));
        let playing = p.state() == PlayState::Playing;
        rows.push(action(
            if playing { "Pause" } else { "Play" },
            act(MusicRow::PlayPause),
            "Also P on this page.",
        ));
        rows.push(action(
            "Next track",
            act(MusicRow::Next),
            "Also . on this page.",
        ));
        rows.push(action(
            "Previous track",
            act(MusicRow::Previous),
            "Also , on this page.",
        ));
    }
    let (lo, hi) = MusicSettings::SPEED_RANGE;
    rows.extend([
        percent_slider(
            "Volume",
            s.volume_percent,
            0,
            100,
            act(MusicRow::Volume),
            "Music only.",
        ),
        percent_slider(
            "Speed",
            s.speed_percent,
            lo,
            hi,
            act(MusicRow::Speed),
            "Changes the pitch too, like a tape.",
        ),
        choice(
            "Shuffle",
            on_off(s.shuffle),
            act(MusicRow::Shuffle),
            "Play tracks in a random order.",
        ),
        choice(
            "Repeat",
            match s.repeat {
                RepeatMode::Off => "Off",
                RepeatMode::All => "All tracks",
                RepeatMode::One => "This track",
            },
            act(MusicRow::Repeat),
            "What happens when a track ends.",
        ),
        choice(
            "Play when Sortie starts",
            on_off(s.play_at_launch),
            act(MusicRow::PlayAtLaunch),
            "",
        ),
        action(
            "Look for new files",
            act(MusicRow::Rescan),
            "Read the music folder again.",
        ),
    ]);
    if !p.tracks().is_empty() {
        rows.push(heading("Tracks"));
    }
    for (i, t) in p.tracks().iter().enumerate() {
        let item = UiItem::Action {
            label: match p.failure(i) {
                Some(_) => format!("{} (cannot be played)", t.name),
                None => t.name.clone(),
            },
            primary: false,
        };
        rows.push(row(
            item,
            act(MusicRow::Track(i)),
            p.failure(i).unwrap_or("Play this track."),
        ));
    }
    rows
}

pub(super) fn interface(d: &MenuData<'_>) -> Vec<Row> {
    let s = &*d.settings;
    vec![
        choice(
            "Units",
            match s.units {
                Units::Metric => "Metres, km, kg",
                Units::Aviation => "Feet, nm, lb",
            },
            Act::Set(Field::Units),
            "For the HUD and these pages. Airspeed is always in knots.",
        ),
        percent_slider(
            "HUD brightness",
            s.hud_brightness_percent,
            Settings::MIN_HUD,
            100,
            Act::Set(Field::HudBrightness),
            "The green symbols in flight.",
        ),
        choice(
            "Gun sight",
            s.gun_sight.label(),
            Act::Set(Field::GunSight),
            "Lead pipper shows where to aim ahead of the target. Real LCOS places the ring on the target.",
        ),
        choice(
            "HUD style",
            s.hud_style.label(),
            Act::Set(Field::HudStyle),
            "Simple shows a few figures and what you aim with. Tactical adds scales, radar contacts and cues. Minimal real matches an F-16 HUD.",
        ),
        choice(
            "Require missile lock",
            on_off(s.require_missile_lock),
            Act::Set(Field::RequireMissileLock),
            "Stops an AIM-9 from launching without an IR lock and says why.",
        ),
        choice(
            "Cards",
            if s.night_cards { "Night" } else { "Day" },
            Act::Set(Field::NightCards),
            "Night cards are dark, for playing in a dark room.",
        ),
        choice(
            "Flight hints",
            on_off(s.flight_hints),
            Act::Set(Field::FlightHints),
            "Which key to press, under the objective and in the corner.",
        ),
        choice(
            "Film in a mission",
            on_off(s.mission_film),
            Act::Set(Field::MissionFilm),
            "Racing the moon shows a film of half a minute as the sun goes out. The computer flies meanwhile, and any key but Esc skips it.",
        ),
        choice(
            "Taxi line",
            on_off(s.taxi_line),
            Act::Set(Field::TaxiLine),
            "A line on the ground from your jet to the runway.",
        ),
        choice(
            "Cockpit systems",
            match s.cockpit_systems {
                Handling::Assisted => "Assisted",
                Handling::Full => "Full",
            },
            Act::Set(Field::CockpitSystems),
            if d.flight.as_ref().is_some_and(|f| f.lesson.is_some()) {
                "This lesson decides for itself who works the switches. Your choice counts for every other flight."
            } else {
                "Assisted works the switches that you leave alone. Full leaves them all to you, and wrong handling breaks parts."
            },
        ),
        choice(
            "Random failures",
            match s.random_failures {
                Failures::Off => "Off",
                Failures::Rare => "Rare",
                Failures::Often => "Often",
            },
            Act::Set(Field::RandomFailures),
            "Parts of your jet break by themselves. Rare is about every 20 minutes, Often every 3.",
        ),
        percent_slider(
            "Camera shake",
            s.camera_shake_percent,
            0,
            100,
            Act::Set(Field::CameraShake),
            "How much the view reacts to speed and G. At 0% it is rigid.",
        ),
        defaults(Field::DefaultInterface),
    ]
}

pub(super) fn pilot(d: &MenuData<'_>) -> Vec<Row> {
    let p = &d.settings.pilot;
    let slider = |label: &str, value: String, v: u8, (lo, hi): (u8, u8), f, help: &str| {
        let part = u32::from(v.saturating_sub(lo)) * 1000 / u32::from(hi - lo);
        let item = UiItem::Slider {
            label: label.to_owned(),
            value,
            permille: part as u16,
        };
        row(item, Act::Set(f), help)
    };
    vec![
        heading("Mouse steering"),
        choice(
            "The mouse moves",
            p.mouse_steering.label(),
            Act::Set(Field::MouseSteering),
            "Turn ring: sideways banks, up pulls. Or the stick itself. Keys fly the jet while you look round.",
        ),
        slider(
            "Steering speed",
            format!("{}%", p.mouse_steer_percent),
            p.mouse_steer_percent,
            PilotSettings::MOUSE_LOOK,
            Field::MouseSteer,
            "How far the ring or stick goes when you move the mouse.",
        ),
        choice(
            "Self-centring",
            on_off(p.mouse_self_centre),
            Act::Set(Field::MouseSelfCentre),
            "When the mouse rests the pull ends, and the stick goes to the middle. The bank stays.",
        ),
        choice(
            "Invert steering",
            on_off(p.mouse_steer_inverted),
            Act::Set(Field::MouseSteerInverted),
            "Swap up and down when the mouse steers.",
        ),
        heading("Weather"),
        choice(
            "Wind",
            match p.wind {
                WindLevel::Calm => "Calm",
                WindLevel::Light => "Light, 8 knots",
                WindLevel::Strong => "Strong, 23 knots",
            },
            Act::Set(Field::Wind),
            "Moves jets, shells and missiles. Gusts are roughest near the ground.",
        ),
        heading("Auto look"),
        choice(
            "Look round by itself",
            p.auto_look.label(),
            Act::Set(Field::AutoLook),
            "Off: the view moves only when you move it. Else the pilot looks at what matters.",
        ),
        link_with(
            "Looks at",
            looks_at(p),
            Page::PilotLook,
            "Choose what is worth a look.",
        ),
        percent_slider(
            "Strength",
            p.strength_percent,
            0,
            100,
            Act::Set(Field::LookStrength),
            "At 100% the target comes to the middle. Lower turns only part of the way.",
        ),
        slider(
            "Turn speed",
            format!("{}%", p.turn_speed_percent),
            p.turn_speed_percent,
            PilotSettings::TURN_SPEED,
            Field::TurnSpeed,
            "How fast the head turns to a target.",
        ),
        slider(
            "Widest angle",
            format!("{} deg", p.widest_deg),
            p.widest_deg,
            PilotSettings::WIDEST_DEG,
            Field::WidestLook,
            "Farthest auto look turns to either side.",
        ),
        slider(
            "Return delay",
            format!("{:.1} s", f32::from(p.return_ds) / 10.0),
            p.return_ds,
            PilotSettings::RETURN_DS,
            Field::LookReturn,
            "Time after a look with the numpad or stick before auto look goes on.",
        ),
        heading("Free look"),
        slider(
            "Mouse speed",
            format!("{}%", p.mouse_look_percent),
            p.mouse_look_percent,
            PilotSettings::MOUSE_LOOK,
            Field::MouseLook,
            "How far the view turns when you move the mouse.",
        ),
        choice(
            "Invert up and down",
            on_off(p.mouse_look_inverted),
            Act::Set(Field::MouseLookInverted),
            "Mouse forward looks down.",
        ),
        heading("Head and body"),
        percent_slider(
            "Head movement",
            p.head_movement_percent,
            0,
            100,
            Act::Set(Field::HeadMovement),
            "How much the eyes move with the neck, and the lean when looking behind.",
        ),
        percent_slider(
            "Horizon tilt",
            p.horizon_tilt_percent,
            0,
            100,
            Act::Set(Field::HorizonTilt),
            "The head tilts towards the horizon in turns.",
        ),
        choice(
            "G vision",
            on_off(p.g_vision),
            Act::Set(Field::GVision),
            "Grey-out and blackout in hard turns, red-out in hard pushes.",
        ),
        choice(
            "Last seconds",
            on_off(p.last_seconds),
            Act::Set(Field::LastSeconds),
            "Before a crash nobody can prevent you are in the cockpit. Then all goes dark.",
        ),
        choice(
            "Body",
            on_off(p.show_body),
            Act::Set(Field::ShowBody),
            "Your own arms, legs and chest in the cockpit.",
        ),
        defaults(Field::DefaultPilot),
    ]
}

/// Sum of the switches on the "Looks at" page.
fn looks_at(p: &PilotSettings) -> String {
    let on = [
        p.at_missiles,
        p.at_bandits,
        p.at_warnings,
        p.at_turns,
        p.at_runway,
        p.at_instruments,
    ];
    format!("{} of {}", on.iter().filter(|b| **b).count(), on.len())
}

pub(super) fn pilot_look(d: &MenuData<'_>) -> Vec<Row> {
    let p = &d.settings.pilot;
    let switch = |label: &str, on, f, help: &str| choice(label, on_off(on), Act::Set(f), help);
    vec![
        heading("In a fight"),
        switch(
            "Missiles",
            p.at_missiles,
            Field::AtMissiles,
            "Missiles that home on you, if you could see them.",
        ),
        switch(
            "Bandits",
            p.at_bandits,
            Field::AtBandits,
            "Attackers first, then your locked target, then the nearest.",
        ),
        switch(
            "Radar warnings",
            p.at_warnings,
            Field::AtWarnings,
            "A short look towards a radar that tracks you.",
        ),
        heading("Only with auto look set to Always"),
        switch(
            "Turns",
            p.at_turns,
            Field::AtTurns,
            "Up and into a hard turn.",
        ),
        switch(
            "Runway",
            p.at_runway,
            Field::AtRunway,
            "The touchdown point, with the gear down.",
        ),
        switch(
            "Instruments",
            p.at_instruments,
            Field::AtInstruments,
            "A short look down now and then.",
        ),
    ]
}
