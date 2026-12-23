//! Where everything on an airfield lies, in one place.
//!
//! Runway space: `across` to the right of the runway heading and `along` it,
//! in metres from the runway's midpoint. The simulation asks it for hard
//! ground, the renderer puts buildings, jets and people on it, and the
//! terrain shader paints it: [`glsl`] hands the same numbers to the shader.
//! `scripts/fetch_terrain.py` paints the pavement into the far map and keeps
//! its own copy, which a test here compares.

/// Runway centreline to taxiway centreline.
pub const TAXI_OFFSET_M: f64 = 125.0;
/// Half the width of the taxiway.
pub const TAXI_HALF_M: f64 = 12.0;
/// Half the width of the links between runway and taxiway.
pub const CONNECTOR_HALF_M: f64 = 14.0;
/// The outer links lie at this share of the runway's length from its middle.
pub const CONNECTOR_AT_LENGTH: f64 = 0.48;
/// Half the length of the apron.
pub const APRON_HALF_LEN_M: f64 = 320.0;
/// Edge of the apron towards the taxiway.
pub const APRON_NEAR_M: f64 = 135.0;
/// Edge of the apron towards the buildings.
pub const APRON_FAR_M: f64 = 215.0;
/// Far side of the base's grounds.
pub const BASE_FAR_M: f64 = 446.0;
/// Centres of the parking stands from the runway centreline.
pub const STAND_ACROSS_M: f64 = 186.0;
/// Spacing of the stands; they lie at 1, 2 and 3 times it on both sides of
/// the apron's middle.
pub const STAND_M: f64 = 22.0;
/// Stands with a parked jet on them.
pub const PARKED_STANDS: [i32; 4] = [-3, -2, 1, 3];
/// The stand kept free for the player.
pub const PLAYER_STAND: i32 = -1;

/// Centre of a stand, `(across, along)`.
pub fn stand_m(stand: i32) -> (f64, f64) {
    (STAND_ACROSS_M, f64::from(stand) * STAND_M)
}

/// Whether hard ground lies at a point: runway, shoulders, taxiway, links,
/// apron, or the pads and roads behind it.
pub fn paved(across_m: f64, along_m: f64, half_length_m: f64, half_width_m: f64) -> bool {
    let along = along_m.abs();
    let runway = across_m.abs() <= half_width_m + 7.0 && along <= half_length_m + 7.0;
    let taxiway = (across_m - TAXI_OFFSET_M).abs() <= TAXI_HALF_M && along <= half_length_m;
    let apron = (APRON_NEAR_M..=400.0).contains(&across_m) && along <= APRON_HALF_LEN_M;
    let outer = 2.0 * CONNECTOR_AT_LENGTH * half_length_m;
    let connector = (0.0..=APRON_NEAR_M).contains(&across_m)
        && (along <= CONNECTOR_HALF_M || (along - outer).abs() <= CONNECTOR_HALF_M);
    runway || taxiway || apron || connector
}

/// The layout as constants for the terrain shader.
pub fn glsl() -> String {
    [
        ("TAXI_OFFSET_M", TAXI_OFFSET_M),
        ("TAXI_HALF_M", TAXI_HALF_M),
        ("CONNECTOR_HALF_M", CONNECTOR_HALF_M),
        ("CONNECTOR_AT_LENGTH", CONNECTOR_AT_LENGTH),
        ("APRON_HALF_LEN_M", APRON_HALF_LEN_M),
        ("APRON_NEAR_M", APRON_NEAR_M),
        ("APRON_FAR_M", APRON_FAR_M),
        ("BASE_FAR_M", BASE_FAR_M),
        ("STAND_ACROSS_M", STAND_ACROSS_M),
        ("STAND_M", STAND_M),
    ]
    .iter()
    .map(|(name, v)| format!("#define {name} {v:?}\n"))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_players_stand_is_free_and_paved() {
        assert!(!PARKED_STANDS.contains(&PLAYER_STAND));
        let (across, along) = stand_m(PLAYER_STAND);
        assert!(paved(across, along, 1500.0, 22.5));
    }

    #[test]
    fn shader_constants_are_floats() {
        let text = glsl();
        assert!(text.contains("#define TAXI_OFFSET_M 125.0\n"), "{text}");
        assert!(text.lines().all(|l| l.contains('.')), "{text}");
    }

    #[test]
    fn the_map_script_paints_the_same_pavement() {
        let script = include_str!("../../../scripts/fetch_terrain.py");
        for line in [
            format!("np.abs(across - {TAXI_OFFSET_M:?}) <= {TAXI_HALF_M:?}"),
            format!("np.abs(along) - length_m * {CONNECTOR_AT_LENGTH:?}) <= {CONNECTOR_HALF_M:?}"),
            format!("np.abs(along) <= {APRON_HALF_LEN_M:?}"),
            format!("(across >= {APRON_NEAR_M:?}) & (across <= {APRON_FAR_M:?})"),
        ] {
            assert!(script.contains(&line), "not in fetch_terrain.py: {line}");
        }
    }
}
