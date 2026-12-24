//! The five service jets fly as they did: what is added for the XF-15 (D-710)
//! or for damaged jets must not touch them.

use glam::DVec3;

use crate::SIM_DT_S;
use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft, test_jets};
use crate::fbw::FbwMode;

/// Half a minute that uses every axis: slow and hard, fast, then unaugmented.
fn sortie(spec: &AircraftSpec, start_mps: f64) -> AircraftState {
    let mut st = AircraftState::airborne(
        spec,
        DVec3::new(0.0, 0.0, -4000.0),
        0.3,
        start_mps,
        0.6,
        1.0,
    );
    for i in 0..3600 {
        let t = f64::from(i) * SIM_DT_S;
        let inputs = ControlInputs {
            pitch: 0.35 + 0.65 * (t * 0.7).sin(),
            roll: (t * 1.3).cos(),
            yaw: (t * 0.5).sin(),
            throttle: 0.6 + 0.4 * (t * 0.4).sin(),
            airbrake: if (15.0..18.0).contains(&t) { 1.0 } else { 0.0 },
            fbw_mode: if t > 26.0 {
                FbwMode::Direct
            } else {
                FbwMode::Normal
            },
            ..ControlInputs::default()
        };
        step_aircraft(
            spec,
            &mut st,
            &inputs,
            DVec3::new(5.0, -3.0, 0.0),
            &|_, _| -9000.0,
            SIM_DT_S,
        );
    }
    st
}

/// Jet, starting speed, then place, turning and fuel at the end.
type Flown = (&'static str, f64, [f64; 3], [f64; 3], f64);

/// Taken after a centred stick came to ask for 1 G at any bank (D-730). The
/// F-35A, whose law did not change, still has the figures of commit b5c0d81.
/// If you change how one of these jets flies on purpose, take new ones.
#[rustfmt::skip]
const BEFORE: [Flown; 10] = [
    ("f16c", 95.0, [2417.948338, 1127.279224, -1513.431654], [1.240480, 2.503044, 0.462576], 1862.287432),
    ("f16c", 300.0, [4731.780327, 2249.442742, -1467.467381], [0.664355, 2.456784, 0.557273], 1857.579230),
    ("f15c", 95.0, [672.590105, 2138.424415, -3634.920188], [-0.697034, 0.268934, 0.484685], 3595.880518),
    ("f15c", 300.0, [3608.874386, 2270.079328, -1843.368094], [0.557202, 0.321465, 0.294177], 3586.199853),
    ("fa18c", 95.0, [2770.878044, 805.620245, -3533.239872], [0.616669, -0.433741, 0.695566], 2909.395625),
    ("fa18c", 300.0, [4193.309366, 2210.767505, -2016.947231], [2.053098, 1.435711, 1.129426], 2902.851551),
    ("f22a", 95.0, [1272.266161, 2041.946766, -3870.567751], [-0.160981, 0.401833, 0.542563], 4803.491061),
    ("f22a", 300.0, [3209.720551, 2292.747245, -1596.062551], [0.042291, 0.338863, 0.743127], 4781.150554),
    ("f35a", 95.0, [1874.971074, 2210.153074, -2986.670005], [1.273614, 0.895982, 1.000648], 4908.479035),
    ("f35a", 300.0, [3435.003091, 3803.921610, -3102.164463], [1.386303, 0.450780, 0.869038], 4902.352815),
];

#[test]
fn the_service_jets_fly_as_they_did_before_the_xf15() {
    let jets = test_jets();
    let mut off = Vec::new();
    for (id, start_mps, pos_m, turning, fuel_kg) in BEFORE {
        let spec = jets.iter().find(|s| s.id == id).expect("jet");
        let st = sortie(spec, start_mps);
        let (p, w) = (st.pos_ned_m, st.omega_body_rad_s);
        eprintln!(
            "    ({id:?}, {start_mps:?}, [{:.6}, {:.6}, {:.6}], [{:.6}, {:.6}, {:.6}], {:.6}),",
            p.x, p.y, p.z, w.x, w.y, w.z, st.fuel_kg
        );
        // Other machines may round a sine in another way.
        let same = st.pos_ned_m.distance(DVec3::from_array(pos_m)) < 1e-3
            && st.omega_body_rad_s.distance(DVec3::from_array(turning)) < 1e-5
            && (st.fuel_kg - fuel_kg).abs() < 1e-5;
        if !same {
            off.push((id, start_mps));
        }
    }
    assert!(off.is_empty(), "flown elsewhere: {off:?}");
}
