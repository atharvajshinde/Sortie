//! The card that turns the player back before the map runs out.

use glam::DVec2;
use sortie_render::ui_overlay::UiBanner;

/// Distance inside the outer map edge at which the return-to-area warning shows.
pub const AREA_WARNING_MARGIN_M: f64 = 8_000.0;

/// Returns the true heading (`1..=360` deg, `360` = north / `-Z`, `90` = east / `+X`)
/// back to the middle of the map when `(x, z)` is within [`AREA_WARNING_MARGIN_M`]
/// of (or beyond) the edge of a square map of side `extent_m` around `middle`.
pub fn leaving_area_return_heading_deg(
    x: f64,
    z: f64,
    middle: DVec2,
    extent_m: f64,
) -> Option<u32> {
    let (x, z) = (x - middle.x, z - middle.y);
    let half = extent_m * 0.5;
    let warn_limit = (half - AREA_WARNING_MARGIN_M).max(0.0);
    if x.abs() < warn_limit && z.abs() < warn_limit {
        return None;
    }
    // Target vector from (x, z) to the middle is (-x east, -z south = +z north).
    let deg = (-x).atan2(z).to_degrees().rem_euclid(360.0).round() as u32 % 360;
    Some(if deg == 0 { 360 } else { deg })
}

/// Attaches the leaving-area warning to an existing mission objective banner
/// without hiding the objective, or creates a warning banner in free flight.
pub fn with_leaving_area_banner(
    objective: Option<UiBanner>,
    return_hdg_deg: Option<u32>,
) -> Option<UiBanner> {
    let Some(hdg) = return_hdg_deg else {
        return objective;
    };
    let warning = format!("Leaving the area: turn to heading {hdg:03}");
    match objective {
        Some(mut banner) => {
            banner.lines.push(warning);
            banner.accent = true;
            Some(banner)
        }
        None => Some(UiBanner {
            header: "Leaving the area".to_owned(),
            lines: vec![format!("Turn to heading {hdg:03}")],
            accent: true,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_area_triggers_8km_from_edge_and_gives_return_heading() {
        let ext = 163_840.0; // half = 81,920 m; warn >= 73,920 m
        assert_eq!(
            leaving_area_return_heading_deg(0.0, 0.0, DVec2::ZERO, ext),
            None
        );
        assert_eq!(
            leaving_area_return_heading_deg(73_900.0, 73_900.0, DVec2::ZERO, ext),
            None
        );
        // A map whose middle lies 40 km east.
        let east = DVec2::new(40_960.0, 0.0);
        assert_eq!(
            leaving_area_return_heading_deg(110_000.0, 0.0, east, ext),
            None
        );
        assert_eq!(
            leaving_area_return_heading_deg(-35_000.0, 0.0, east, ext),
            Some(90)
        );
        // North edge -> fly south (180)
        assert_eq!(
            leaving_area_return_heading_deg(0.0, -75_000.0, DVec2::ZERO, ext),
            Some(180)
        );
        // South edge -> fly north (360)
        assert_eq!(
            leaving_area_return_heading_deg(0.0, 75_000.0, DVec2::ZERO, ext),
            Some(360)
        );
        // East edge -> fly west (270)
        assert_eq!(
            leaving_area_return_heading_deg(75_000.0, 0.0, DVec2::ZERO, ext),
            Some(270)
        );
        // West edge -> fly east (090)
        assert_eq!(
            leaving_area_return_heading_deg(-75_000.0, 0.0, DVec2::ZERO, ext),
            Some(90)
        );
        // NE corner far outside -> fly SW (225)
        assert_eq!(
            leaving_area_return_heading_deg(120_000.0, -120_000.0, DVec2::ZERO, ext),
            Some(225)
        );
    }

    #[test]
    fn leaving_area_banner_preserves_mission_objective() {
        let obj = UiBanner {
            header: "Intercept Bandit 1".to_owned(),
            lines: vec!["Bearing 320, 18 km".to_owned()],
            accent: false,
        };
        let combined = with_leaving_area_banner(Some(obj), Some(270)).expect("banner");
        assert_eq!(combined.header, "Intercept Bandit 1");
        assert_eq!(combined.lines.len(), 2);
        assert!(combined.lines[1].contains("270"));
        assert!(combined.accent);

        let free = with_leaving_area_banner(None, Some(90)).expect("banner");
        assert_eq!(free.header, "Leaving the area");
        assert!(free.lines[0].contains("090"));
        assert!(free.accent);
    }
}
