//! What the clouds hide.
//!
//! Eyes and heat seekers do not see through cloud: droplets stop visible
//! light and the infrared that an AIM-9 looks at about equally. Radar does,
//! so radars, warning receivers and AIM-120s take no notice of clouds.

use std::sync::Arc;

use glam::{DVec2, DVec3};
use sortie_core::clouds::{CloudField, CloudMap, CloudSettings, HIDING_DEPTH};
use sortie_core::sky_state::{Weather, Wind};
use sortie_core::storms::Storms;

use crate::sensors::has_terrain_los;

/// The low clouds of one flight, drifting with the wind.
#[derive(Debug, Clone, Default)]
pub struct Clouds {
    /// Without a map the sky is empty.
    map: Option<Arc<CloudMap>>,
    /// Drift over the ground, metres per second in render x and z.
    drift_mps: DVec2,
    /// How far they have drifted, metres in x and z.
    drift_m: DVec2,
    /// Time on their clock, seconds.
    time_s: f64,
}

impl Clouds {
    /// The clouds of `weather` over the square map with its north-west corner
    /// at `origin_m`, `extent_m` wide, whose highest point is `highest_m`.
    /// The renderer lays out the same ones.
    pub fn over(
        origin_m: DVec2,
        extent_m: f64,
        highest_m: f64,
        weather: Weather,
        wind: Wind,
    ) -> Self {
        let settings = CloudSettings::of(weather);
        let field = CloudField::generate(origin_m, extent_m, highest_m, &settings);
        Self {
            map: Some(Arc::new(CloudMap::new(&field, CloudMap::SIZE))),
            drift_mps: DVec2::from_array(wind.towards()) * wind.speed_mps,
            drift_m: DVec2::ZERO,
            time_s: 0.0,
        }
    }

    /// Moves them to where they are `time_s` into the game.
    pub fn drift_to(&mut self, time_s: f64) {
        self.drift_m = self.drift_mps * time_s;
        self.time_s = time_s;
    }

    /// Time on their clock, by which lightning strikes, seconds.
    pub fn time_s(&self) -> f64 {
        self.time_s
    }

    /// The thunderclouds, in the frame that drifts by [`Self::drift_m`].
    pub fn storms(&self) -> Option<&Storms> {
        self.map.as_deref().map(|m| &m.storms)
    }

    /// How far they have drifted, metres in render x and z.
    pub fn drift_m(&self) -> DVec2 {
        self.drift_m
    }

    /// The map, and a place in NED metres as the map counts.
    fn at(&self, ned: DVec3) -> DVec3 {
        DVec3::new(ned.y - self.drift_m.x, -ned.z, -ned.x - self.drift_m.y)
    }

    /// Lowest base and highest top, m above the sea, if there are any.
    pub fn heights_m(&self) -> Option<(f64, f64)> {
        self.map.as_ref().map(|m| (m.base_m, m.top_m))
    }

    /// Whether a place, NED metres, is inside one.
    pub fn are_at(&self, ned: DVec3) -> bool {
        (self.map.as_ref()).is_some_and(|m| m.density(self.at(ned)) > 0.1)
    }

    /// Whether they hide two places, NED metres, from each other.
    pub fn hide(&self, a_ned: DVec3, b_ned: DVec3) -> bool {
        self.map.as_ref().is_some_and(|m| {
            m.depth_between(self.at(a_ned), self.at(b_ned), HIDING_DEPTH) >= HIDING_DEPTH
        })
    }

    /// Whether an eye or a heat seeker at `a_ned` can see `b_ned`: neither
    /// ground nor cloud is in the way.
    pub fn let_see<F>(&self, a_ned: DVec3, b_ned: DVec3, ground_height_m: &F) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        has_terrain_los(a_ned, b_ned, ground_height_m) && !self.hide(a_ned, b_ned)
    }

    /// A closed layer from `base_m` to `top_m` over the whole world, for tests.
    #[cfg(test)]
    pub(crate) fn blanket(base_m: f64, top_m: f64) -> Self {
        let size = 4;
        let field = CloudField::generate(
            DVec2::ZERO,
            1_000.0,
            0.0,
            &CloudSettings::of(Weather::Overcast),
        );
        let mut map = CloudMap::new(&field, size);
        map.tops_m.fill((top_m - base_m) as f32 + 300.0);
        map.floors_m.fill(0.0);
        (map.base_m, map.top_m) = (base_m, top_m);
        Self {
            map: Some(Arc::new(map)),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_sky_hides_nothing() {
        let c = Clouds::default();
        assert!(!c.hide(DVec3::ZERO, DVec3::new(9_000.0, 0.0, -9_000.0)));
    }

    #[test]
    fn clouds_hide_with_the_drift_taken_into_account() {
        let sky = |w| Clouds::over(DVec2::splat(-20_000.0), 40_000.0, 1_500.0, w, w.wind());
        let mut c = sky(Weather::Broken);
        // Straight looks up along a line: some are hidden, some are not.
        let up = |c: &Clouds, east: f64, north: f64| {
            let from = DVec3::new(north, east, -500.0);
            c.hide(from, from - DVec3::Z * 9_000.0)
        };
        let spots: Vec<(f64, f64)> = (0..200)
            .map(|k| (f64::from(k % 20) * 1_500.0, f64::from(k / 20) * 1_700.0))
            .collect();
        let before: Vec<bool> = spots.iter().map(|s| up(&c, s.0, s.1)).collect();
        assert!(before.iter().any(|h| *h) && before.iter().any(|h| !*h));
        // The wind carries every cloud from its place to one downwind.
        c.drift_to(300.0);
        let d = c.drift_m();
        assert!((d.length() - 300.0 * Weather::Broken.wind().speed_mps).abs() < 1e-6);
        let after: Vec<bool> = spots.iter().map(|s| up(&c, s.0 + d.x, s.1 - d.y)).collect();
        assert_eq!(before, after);
    }
}
