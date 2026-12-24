//! Where the player's jet begins a flight on a map.

use glam::DVec3;
use sortie_sim::aircraft::{AircraftSpec, AircraftState, START_FUEL_FRACTION};
use sortie_sim::airfield::parking_spot;
use sortie_sim::frames;
use sortie_sim::gear::Pavement;
use sortie_terrain::Terrain;

/// The take-off run begins at this part of the runway's length before its
/// middle.
const RUN_FROM_PART: f64 = 0.42;
/// Throttle of a jet that starts in the air: cruise power.
pub const CRUISE_THROTTLE: f64 = 0.78;

/// In the air at the map's start of free flight.
pub fn in_the_air(spec: &AircraftSpec, terrain: &Terrain) -> AircraftState {
    let start = terrain.desc.free_flight;
    let pos = frames::render_to_ned_pos(DVec3::new(start.x_m, start.altitude_m, start.z_m));
    AircraftState::airborne(
        spec,
        pos,
        start.heading_deg.to_radians(),
        start.speed_mps,
        START_FUEL_FRACTION,
        CRUISE_THROTTLE,
    )
}

/// At the end of the runway with the engine running. `None` without an
/// airfield.
pub fn on_runway(spec: &AircraftSpec, terrain: &Terrain) -> Option<AircraftState> {
    let af = terrain.desc.airfields.first()?;
    let heading_rad = af.heading_deg.to_radians();
    let back_m = af.length_m * RUN_FROM_PART;
    Some(AircraftState::on_runway(
        spec,
        af.center_x_m - heading_rad.sin() * back_m,
        af.center_z_m + heading_rad.cos() * back_m,
        af.elevation_m,
        heading_rad,
        START_FUEL_FRACTION,
    ))
}

/// On a stand with everything switched off. `None` without an airfield, or if
/// the jet is too wide for its stands.
pub fn parked(spec: &AircraftSpec, terrain: &Terrain) -> Option<AircraftState> {
    let af = terrain.desc.airfields.first()?;
    let field = Pavement::new(
        [af.center_x_m, af.center_z_m],
        af.heading_deg,
        af.length_m,
        af.width_m,
    );
    let spot = parking_spot(&field, spec.aero.wingspan_m)?;
    Some(AircraftState::parked_cold(
        spec,
        spot.ground_m[0],
        spot.ground_m[1],
        af.elevation_m,
        spot.heading_rad,
        START_FUEL_FRACTION,
    ))
}
