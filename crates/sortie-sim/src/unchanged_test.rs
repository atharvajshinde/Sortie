//! The five service jets fly as they did before the XF-15 came (D-710): canards,
//! nozzles that swing sideways and its control laws must not touch them.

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

/// From commit b5c0d81.
/// If you change how one of these jets flies on purpose, take new ones.
#[rustfmt::skip]
const BEFORE: [Flown; 10] = [
    ("f16c", 95.0, [2893.25984, 1249.67292, -1957.881633], [0.990458, 1.500384, 0.237063], 1862.720038),
    ("f16c", 300.0, [4970.201936, 2371.571167, -1676.994446], [0.466238, 1.979154, 0.697441], 1857.518894),
    ("f15c", 95.0, [412.642867, 2079.317051, -3077.987635], [0.786305, 0.416707, 0.885541], 3595.269764),
    ("f15c", 300.0, [4009.037322, 2100.793463, -1915.212172], [1.220334, 0.292091, 0.377298], 3586.042244),
    ("fa18c", 95.0, [2865.116054, 1101.598132, -2810.326439], [0.816381, 0.971495, 1.06927], 2908.197444),
    ("fa18c", 300.0, [4220.014734, 2472.356719, -2173.528691], [2.105183, 1.280737, 0.553587], 2902.961803),
    ("f22a", 95.0, [1373.757041, 2154.56768, -3535.796254], [0.479602, 0.319208, 0.590002], 4802.797165),
    ("f22a", 300.0, [4038.487794, 2516.546037, -1812.273087], [-0.192668, 0.338541, 0.718938], 4780.623752),
    ("f35a", 95.0, [1874.971074, 2210.153074, -2986.670005], [1.273614, 0.895982, 1.000648], 4908.479035),
    ("f35a", 300.0, [3435.003091, 3803.92161, -3102.164463], [1.386303, 0.45078, 0.869038], 4902.352815),
];

#[test]
fn the_service_jets_fly_as_they_did_before_the_xf15() {
    let jets = test_jets();
    for (id, start_mps, pos_m, turning, fuel_kg) in BEFORE {
        let spec = jets.iter().find(|s| s.id == id).expect("jet");
        let st = sortie(spec, start_mps);
        // Other machines may round a sine in another way.
        let off_m = st.pos_ned_m.distance(DVec3::from_array(pos_m));
        assert!(off_m < 1e-3, "{id} from {start_mps} m/s: {off_m} m off");
        assert!(st.omega_body_rad_s.distance(DVec3::from_array(turning)) < 1e-5);
        assert!((st.fuel_kg - fuel_kg).abs() < 1e-5);
    }
}
