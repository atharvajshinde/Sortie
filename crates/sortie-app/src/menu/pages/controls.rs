//! The list of controls, their bindings and calibration.

use sortie_input::{AxisAction, ButtonAction, apply_bipolar, apply_unipolar};
use sortie_render::ui_overlay::UiItem;

use super::super::{Act, BindTarget, CURVE, Calibrate, MAX_DEADZONE, Menu, MenuData, Page, Row};
use super::{action, choice, fact, heading, link, link_with, on_off, row, text};

pub(super) fn controls() -> Vec<Row> {
    vec![
        link(
            "Flight",
            Page::ControlsFlight,
            "Stick, rudder, throttle, gear and brakes.",
        ),
        link(
            "Weapons",
            Page::ControlsWeapons,
            "Gun, missiles, flares and targets.",
        ),
        link("Views", Page::ControlsViews, "Cameras and looking around."),
        link(
            "Menus and music",
            Page::ControlsOther,
            "Pause, help and the music player.",
        ),
        link(
            "Stick calibration",
            Page::Calibration,
            "Dead zone and response of each axis, with live readings.",
        ),
        action(
            "Restore defaults",
            Act::DefaultControls,
            "Put every binding and calibration back as it was.",
        ),
    ]
}

pub(super) const FLIGHT_AXES: [AxisAction; 5] = [
    AxisAction::Pitch,
    AxisAction::Roll,
    AxisAction::Yaw,
    AxisAction::Throttle,
    AxisAction::WheelBrake,
];

pub(super) const VIEW_AXES: [AxisAction; 3] =
    [AxisAction::LookYaw, AxisAction::LookPitch, AxisAction::Zoom];

pub(super) const FLIGHT_BUTTONS: [ButtonAction; 12] = [
    ButtonAction::ToggleGear,
    ButtonAction::ToggleAirbrake,
    ButtonAction::ToggleCanopy,
    ButtonAction::ToggleHook,
    ButtonAction::ToggleFbw,
    ButtonAction::Autopilot,
    ButtonAction::ParkingBrake,
    ButtonAction::LandingLight,
    ButtonAction::AutoStart,
    ButtonAction::Eject,
    ButtonAction::ResetAirborne,
    ButtonAction::ResetRunway,
];

pub(super) const WEAPON_BUTTONS: [ButtonAction; 6] = [
    ButtonAction::FireGun,
    ButtonAction::FireMissile,
    ButtonAction::CycleWeapon,
    ButtonAction::CycleTarget,
    ButtonAction::DeployFlare,
    ButtonAction::ToggleMasterArm,
];

pub(super) const VIEW_BUTTONS: [ButtonAction; 9] = [
    ButtonAction::CycleCamera,
    ButtonAction::CameraCockpit,
    ButtonAction::CameraChase,
    ButtonAction::CameraFlyby,
    ButtonAction::CameraPadlock,
    ButtonAction::Pointer,
    ButtonAction::FreeLook,
    ButtonAction::CenterView,
    ButtonAction::ToggleAutoLook,
];

pub(super) const OTHER_BUTTONS: [ButtonAction; 9] = [
    ButtonAction::Pause,
    ButtonAction::ToggleHelp,
    ButtonAction::OpenControls,
    ButtonAction::OpenMusic,
    ButtonAction::MusicPlayPause,
    ButtonAction::MusicNext,
    ButtonAction::MusicPrevious,
    ButtonAction::ShowScores,
    ButtonAction::Chat,
];

/// What pushing an axis each way does: positive, then negative.
fn axis_ends(a: AxisAction) -> (&'static str, Option<&'static str>) {
    match a {
        AxisAction::Pitch => ("Nose up", Some("Nose down")),
        AxisAction::Roll => ("Roll right", Some("Roll left")),
        AxisAction::Yaw => ("Rudder right", Some("Rudder left")),
        AxisAction::Throttle => ("More throttle", Some("Less throttle")),
        AxisAction::WheelBrake => ("Wheel brakes", None),
        AxisAction::LookYaw => ("Look right", Some("Look left")),
        AxisAction::LookPitch => ("Look up", Some("Look down")),
        AxisAction::Zoom => ("Zoom in", Some("Zoom out")),
    }
}

fn axis_name(a: AxisAction) -> &'static str {
    match a {
        AxisAction::Pitch => "Pitch axis",
        AxisAction::Roll => "Roll axis",
        AxisAction::Yaw => "Rudder axis",
        AxisAction::Throttle => "Throttle axis",
        AxisAction::WheelBrake => "Wheel brake axis",
        AxisAction::LookYaw => "Look left and right axis",
        AxisAction::LookPitch => "Look up and down axis",
        AxisAction::Zoom => "Zoom axis",
    }
}

fn button_name(b: ButtonAction) -> &'static str {
    match b {
        ButtonAction::ToggleFbw => "Flight computer: normal or direct",
        ButtonAction::ResetAirborne => "Start again in the air",
        ButtonAction::ResetRunway => "Start again on the runway",
        ButtonAction::CycleWeapon => "Next weapon",
        ButtonAction::CycleTarget => "Next target",
        ButtonAction::DeployFlare => "Release a flare and chaff",
        ButtonAction::CycleCamera => "Next view",
        ButtonAction::CameraCockpit => "Cockpit",
        ButtonAction::CameraChase => "Chase",
        ButtonAction::CameraFlyby => "Flyby",
        ButtonAction::CameraPadlock => "Watch the target",
        ButtonAction::Pointer => "Free the pointer for the cockpit",
        ButtonAction::AutoStart => "Start a cold jet by itself",
        ButtonAction::Autopilot => "Autopilot: hold height and heading",
        ButtonAction::LandingLight => "Taxi and landing light",
        ButtonAction::Eject => "Eject, held for half a second",
        ButtonAction::WingSweep => "Wing sweep",
        ButtonAction::FreeLook => "Look around; a tap looks ahead",
        ButtonAction::CenterView => "Look ahead again",
        ButtonAction::ToggleHelp => "Show flight keys",
        ButtonAction::OpenControls => "Controls",
        ButtonAction::Pause => "Pause",
        ButtonAction::ShowScores => "Online: scores, while held",
        ButtonAction::Chat => "Online: write to the others",
        other => other.label(),
    }
}

pub(super) fn bindings(
    menu: &Menu,
    d: &MenuData<'_>,
    axes: &[AxisAction],
    buttons: &[ButtonAction],
) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut bind = |label: &str, target: BindTarget| {
        let waiting = menu.capture.target() == Some(target);
        let axis = matches!(target, BindTarget::Axis(_));
        let value = match (waiting, axis) {
            (true, true) => "Move the stick or axis".to_owned(),
            (true, false) => "Press a key or button".to_owned(),
            _ => target
                .current(d.config)
                .unwrap_or_else(|| "Not set".to_owned()),
        };
        let item = UiItem::Binding {
            label: label.to_owned(),
            value,
            waiting,
        };
        let help = if axis {
            "For a stick, throttle, pedal or gamepad axis."
        } else {
            "For a key, mouse button, gamepad button or stick button."
        };
        rows.push(row(item, Act::Bind(target), help));
    };
    for &a in axes {
        let (plus, minus) = axis_ends(a);
        bind(plus, BindTarget::Plus(a));
        if let Some(minus) = minus {
            bind(minus, BindTarget::Minus(a));
        }
    }
    for &b in buttons {
        bind(button_name(b), BindTarget::Button(b));
    }
    for &a in axes {
        bind(axis_name(a), BindTarget::Axis(a));
    }
    if axes.is_empty() {
        return rows;
    }
    // Keys first, since most players start with them; sticks below.
    let keys = rows.len() - axes.len();
    rows.insert(keys, heading("Stick, throttle and gamepad"));
    rows.insert(0, heading("Keys and buttons"));
    rows
}

/// Raw and calibrated reading of an axis, if a device drives it.
fn reading(a: AxisAction, d: &MenuData<'_>) -> Option<(f32, f32)> {
    let b = d.config.axes.get(&a)?;
    let raw = b.analog.iter().find_map(|s| d.snap.read_analog_raw(s))?;
    let out = if a.is_unipolar() {
        apply_unipolar(raw, &b.calibration)
    } else {
        apply_bipolar(raw, &b.calibration)
    };
    Some((raw, out))
}

pub(super) fn calibration_list(d: &MenuData<'_>) -> Vec<Row> {
    AxisAction::ALL
        .iter()
        .enumerate()
        .map(|(i, &a)| {
            let detail = match reading(a, d) {
                Some((_, out)) => format!("{:+.0}%", out * 100.0),
                None => "No axis".to_owned(),
            };
            link_with(
                a.label(),
                detail,
                Page::CalibrationAxis(i),
                "Move the axis to see its reading change.",
            )
        })
        .collect()
}

pub(super) fn calibration(i: usize, d: &MenuData<'_>) -> Vec<Row> {
    let a = AxisAction::ALL[i];
    let Some(b) = d.config.axes.get(&a) else {
        return vec![text("This axis has no settings.")];
    };
    let c = &b.calibration;
    let permille = |v: f32| (v.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let mut rows = vec![heading("Reading now")];
    match reading(a, d) {
        Some((raw, out)) => {
            rows.push(fact("From the device", format!("{:+.0}%", raw * 100.0)));
            rows.push(fact("To the jet", format!("{:+.0}%", out * 100.0)));
        }
        None => rows.push(text(
            "No stick or gamepad axis is moving this. Set one under Controls first.",
        )),
    }
    rows.extend([
        heading("Response"),
        row(
            UiItem::Slider {
                label: "Dead zone".to_owned(),
                value: format!("{:.0}%", c.deadzone * 100.0),
                permille: permille(c.deadzone / MAX_DEADZONE),
            },
            Act::Calibrate(i, Calibrate::Deadzone),
            "Movement near the centre that is ignored. Raise it if the jet drifts.",
        ),
        row(
            UiItem::Slider {
                label: "Curve".to_owned(),
                value: format!("{:.1}", c.curve),
                permille: permille((c.curve - CURVE.0) / (CURVE.1 - CURVE.0)),
            },
            Act::Calibrate(i, Calibrate::Curve),
            "1.0 is even. Higher is gentler near the centre.",
        ),
        choice(
            "Reversed",
            on_off(c.invert),
            Act::Calibrate(i, Calibrate::Invert),
            "Swap the two directions.",
        ),
        action(
            "Restore defaults",
            Act::Calibrate(i, Calibrate::Default),
            "Put this axis back as it was.",
        ),
    ]);
    rows
}
