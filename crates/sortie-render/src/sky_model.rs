//! Physically based clear sky, computed on the CPU (docs/sky-plan.md, S1).
//!
//! Sunlight is scattered by air molecules (Rayleigh) and haze (Mie), and
//! absorbed by haze and ozone, in a spherical shell around the Earth. The
//! result is a table of sky radiance over azimuth from the sun, view
//! elevation and camera altitude, which the shaders only have to look up.
//!
//! Written from the papers, not from their code:
//! * E. Bruneton and F. Neyret, "Precomputed Atmospheric Scattering", 2008:
//!   the single-scattering integrals and the Rayleigh and haze profiles.
//! * S. Hillaire, "A Scalable and Production Ready Sky and Atmosphere
//!   Rendering Technique", 2020: the ozone profile, the coefficients, and
//!   the isotropic closed form for all higher scattering orders.
//!
//! Radiance is relative to a solar irradiance of 1 above the atmosphere.

use std::f32::consts::PI;

/// Linear RGB, or one value per colour band.
pub type Rgb = [f32; 3];

/// Mean Earth radius in metres, as used by both papers.
pub const EARTH_RADIUS_M: f32 = 6_360_000.0;
/// Height of the top of the modelled atmosphere in metres.
pub const ATMOSPHERE_HEIGHT_M: f32 = 100_000.0;
const TOP_RADIUS_M: f32 = EARTH_RADIUS_M + ATMOSPHERE_HEIGHT_M;

/// Rayleigh scattering at sea level, 1/m: the papers' 13.558e-6 at 550 nm,
/// scaled by wavelength^-4 to 640, 550 and 450 nm, which stand for a
/// display's red, green and blue. The papers' own 680 and 440 nm are deeper
/// colours than a display has, and turn dusk magenta.
pub const RAYLEIGH_PER_M: Rgb = [7.39e-6, 13.558e-6, 30.25e-6];
/// Rayleigh scale height in metres (Bruneton and Neyret 2008).
pub const RAYLEIGH_SCALE_HEIGHT_M: f32 = 8_000.0;
/// Peak ozone absorption, 1/m. Green is Hillaire 2020, table 1. Red and blue
/// are estimates: green scaled by the ozone cross-section (Chappuis band,
/// strongest near 600 nm) at 640 and 450 nm relative to 550 nm.
const OZONE_PER_M: Rgb = [1.65e-6, 1.881e-6, 0.10e-6];
/// Ozone sits in a triangular layer: peak height and half width in metres.
const OZONE_PEAK_M: f32 = 25_000.0;
const OZONE_HALF_WIDTH_M: f32 = 15_000.0;
/// Haze scattering asymmetry (Hillaire 2020, table 1).
const HAZE_G: f32 = 0.8;

/// Highest camera altitude in the sky table, in metres. Above it the top
/// slice is used.
pub const TABLE_TOP_M: f32 = 20_000.0;

/// What varies between one day and another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Air {
    /// Haze scattering at sea level, 1/m.
    pub haze_scattering_per_m: f32,
    /// Haze absorption at sea level, 1/m.
    pub haze_absorption_per_m: f32,
    /// Haze scale height in metres.
    pub haze_scale_height_m: f32,
    /// Mean ground albedo, for light bounced back into the air.
    pub ground_albedo: Rgb,
}

impl Air {
    /// Clean reference air (Hillaire 2020, table 1) over average land.
    pub const CLEAN: Self = Self {
        haze_scattering_per_m: 3.996e-6,
        haze_absorption_per_m: 4.4e-6,
        haze_scale_height_m: 1_200.0,
        ground_albedo: [0.3; 3],
    };

    /// Rayleigh scattering, haze scattering and total extinction at
    /// altitude `h` metres.
    fn at(&self, h: f32) -> (Rgb, f32, Rgb) {
        let h = h.max(0.0);
        let thin = (-h / RAYLEIGH_SCALE_HEIGHT_M).exp();
        let haze = (-h / self.haze_scale_height_m).exp();
        let ozone = (1.0 - (h - OZONE_PEAK_M).abs() / OZONE_HALF_WIDTH_M).max(0.0);
        let rayleigh = RAYLEIGH_PER_M.map(|b| b * thin);
        let haze_scatter = self.haze_scattering_per_m * haze;
        let haze_total = haze_scatter + self.haze_absorption_per_m * haze;
        let extinction = std::array::from_fn(|i| rayleigh[i] + haze_total + OZONE_PER_M[i] * ozone);
        (rayleigh, haze_scatter, extinction)
    }
}

/// Distance along a ray to a sphere of radius `r_m` about the Earth's
/// centre. The ray starts at radius `start` with zenith cosine `mu`.
/// `far` picks the exit point, otherwise the entry point.
fn hit_sphere(start: f32, mu: f32, r_m: f32, far: bool) -> Option<f32> {
    // f64: the difference of squared radii loses metres in f32.
    let (start, mu, r_m) = (f64::from(start), f64::from(mu), f64::from(r_m));
    let b = start * mu;
    let disc = b * b - (start - r_m) * (start + r_m);
    if disc < 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let t = if far { -b + root } else { -b - root };
    (t > 0.0).then_some(t as f32)
}

/// Length of a ray through the air, and whether it ends on the ground.
fn ray_length(r: f32, mu: f32) -> (f32, bool) {
    if mu < 0.0
        && let Some(t) = hit_sphere(r.max(EARTH_RADIUS_M + 0.5), mu, EARTH_RADIUS_M, false)
    {
        return (t, true);
    }
    (hit_sphere(r, mu, TOP_RADIUS_M, true).unwrap_or(0.0), false)
}

/// Radius after `t` metres along a ray from radius `r`.
fn radius_along(r: f32, mu: f32, t: f32) -> f32 {
    let h = f64::from(r - EARTH_RADIUS_M);
    let (r, mu, t) = (f64::from(r), f64::from(mu), f64::from(t));
    // (r_t - r)(r_t + r) = t^2 + 2 r mu t, solved for the change in height.
    let gain = t * t + 2.0 * r * mu * t;
    let r_t = (r * r + gain).max(0.0).sqrt();
    EARTH_RADIUS_M + (h + gain / (r_t + r)) as f32
}

/// Sample `i` of `n` along a ray: position and step length, both as
/// fractions. Squared spacing puts most samples near the camera.
fn sample(i: usize, n: usize) -> (f32, f32) {
    let at = |k: f32| (k / n as f32).powi(2);
    let (a, b) = (at(i as f32), at(i as f32 + 1.0));
    (0.5 * (a + b), b - a)
}

/// Transmittance from radius `r` to space along zenith cosine `mu`; black
/// when the ground is in the way.
fn integrate_transmittance(air: &Air, r: f32, mu: f32) -> Rgb {
    const STEPS: usize = 64;
    let (len, ground) = ray_length(r, mu);
    if ground {
        return [0.0; 3];
    }
    let mut depth = [0.0; 3];
    for i in 0..STEPS {
        let (at, step) = sample(i, STEPS);
        let h = radius_along(r, mu, at * len) - EARTH_RADIUS_M;
        let (_, _, ext) = air.at(h);
        for c in 0..3 {
            depth[c] += ext[c] * step * len;
        }
    }
    depth.map(|d| (-d).exp())
}

/// A small RGB table with bilinear lookup on [0, 1]².
#[derive(Debug, Clone)]
struct Table2 {
    w: usize,
    h: usize,
    texels: Vec<Rgb>,
}

impl Table2 {
    fn build(w: usize, h: usize, mut f: impl FnMut(f32, f32) -> Rgb) -> Self {
        let mut texels = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                texels.push(f(x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32));
            }
        }
        Self { w, h, texels }
    }

    fn get(&self, u: f32, v: f32) -> Rgb {
        let x = u.clamp(0.0, 1.0) * (self.w - 1) as f32;
        let y = v.clamp(0.0, 1.0) * (self.h - 1) as f32;
        let (x0, y0) = ((x as usize).min(self.w - 2), (y as usize).min(self.h - 2));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let t = |dx: usize, dy: usize| self.texels[(y0 + dy) * self.w + x0 + dx];
        let (a, b, c, d) = (t(0, 0), t(1, 0), t(0, 1), t(1, 1));
        std::array::from_fn(|i| {
            (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy
        })
    }
}

/// Zenith cosine of the geometric horizon seen from altitude `h`.
pub fn horizon_mu(h: f32) -> f32 {
    let q = EARTH_RADIUS_M / (EARTH_RADIUS_M + h.max(0.0));
    -(1.0 - q * q).max(0.0).sqrt()
}

/// Altitude as a table coordinate; square root gives the dense low air
/// most of the rows.
fn altitude_coord(h: f32) -> f32 {
    (h.max(0.0) / ATMOSPHERE_HEIGHT_M).sqrt()
}

fn altitude_from_coord(v: f32) -> f32 {
    v * v * ATMOSPHERE_HEIGHT_M
}

/// Sun zenith cosine as a table coordinate, dense around the horizon: light
/// falls tenfold in a few degrees of dusk, and coarse columns there show as
/// steps in the fading.
fn sun_mu_coord(mu: f32) -> f32 {
    0.5 + 0.5 * mu.signum() * mu.abs().sqrt()
}

fn sun_mu_from_coord(u: f32) -> f32 {
    let s = u * 2.0 - 1.0;
    s * s.abs()
}

/// The Henyey-Greenstein haze lobe, normalised over the sphere.
fn haze_phase(mu: f32) -> f32 {
    let g2 = HAZE_G * HAZE_G;
    (1.0 - g2) / (4.0 * PI * (1.0 + g2 - 2.0 * HAZE_G * mu).powf(1.5))
}

fn rayleigh_phase(mu: f32) -> f32 {
    3.0 / (16.0 * PI) * (1.0 + mu * mu)
}

/// The solved atmosphere for one kind of air, valid for every sun height.
#[derive(Debug, Clone)]
pub struct SkyModel {
    air: Air,
    transmittance: Table2,
    multiple: Table2,
}

impl SkyModel {
    /// Solves the atmosphere. Takes tens of milliseconds.
    pub fn new(air: Air) -> Self {
        // Above the horizon only, spaced densely towards it.
        let transmittance = Table2::build(128, 64, |u, v| {
            let h = altitude_from_coord(v);
            let floor = horizon_mu(h);
            // A hair above grazing, so rounding cannot make the ray hit.
            let mu = (floor + (1.0 - floor) * u * u).max(floor + 1e-6);
            integrate_transmittance(&air, EARTH_RADIUS_M + h, mu)
        });
        let mut model = Self {
            air,
            transmittance,
            multiple: Table2::build(2, 2, |_, _| [0.0; 3]),
        };
        model.multiple = Table2::build(64, 32, |u, v| {
            model.solve_multiple(altitude_from_coord(v), sun_mu_from_coord(u))
        });
        model
    }

    /// Fraction of sunlight that reaches altitude `h_m` when the sun stands
    /// at zenith cosine `mu`. The disc sets gradually, over its own width.
    pub fn sun_transmittance(&self, h_m: f32, mu: f32) -> Rgb {
        const SUN_RADIUS_RAD: f32 = 0.004_65;
        let floor = horizon_mu(h_m);
        let up = ((mu - floor) / SUN_RADIUS_RAD * 0.5 + 0.5).clamp(0.0, 1.0);
        if up <= 0.0 {
            return [0.0; 3];
        }
        let u = ((mu - floor).max(0.0) / (1.0 - floor)).sqrt();
        self.transmittance
            .get(u, altitude_coord(h_m))
            .map(|t| t * up)
    }

    /// Light scattered two or more times, per unit of scattering, at
    /// altitude `h` with the sun at zenith cosine `mu_sun`.
    fn solve_multiple(&self, h: f32, mu_sun: f32) -> Rgb {
        const RINGS: usize = 8;
        const SPOKES: usize = 8;
        const STEPS: usize = 20;
        let r = EARTH_RADIUS_M + h.clamp(1.0, ATMOSPHERE_HEIGHT_M - 1.0);
        let sun_flat = (1.0 - mu_sun * mu_sun).max(0.0).sqrt();
        let (mut second, mut again) = ([0.0f32; 3], [0.0f32; 3]);
        for ring in 0..RINGS {
            let mu = 1.0 - 2.0 * (ring as f32 + 0.5) / RINGS as f32;
            let flat = (1.0 - mu * mu).sqrt();
            for spoke in 0..SPOKES {
                let phi = 2.0 * PI * (spoke as f32 + 0.5) / SPOKES as f32;
                let to_sun = flat * sun_flat * phi.cos() + mu * mu_sun;
                let (len, ground) = ray_length(r, mu);
                let mut through = [1.0f32; 3];
                for i in 0..STEPS {
                    let (at, step) = sample(i, STEPS);
                    let (t, dt) = (at * len, step * len);
                    let r_t = radius_along(r, mu, t);
                    let h_t = r_t - EARTH_RADIUS_M;
                    let mu_sun_t = ((r * mu_sun + t * to_sun) / r_t).clamp(-1.0, 1.0);
                    let sun = self.sun_transmittance(h_t, mu_sun_t);
                    let (ray, haze, ext) = self.air.at(h_t);
                    for c in 0..3 {
                        let scatter = ray[c] + haze;
                        let pass = (-ext[c] * dt).exp();
                        // Integral of the decaying light over the step.
                        let gain = through[c] * scatter * (1.0 - pass) / ext[c].max(1e-12);
                        second[c] += gain * sun[c] / (4.0 * PI);
                        again[c] += gain;
                        through[c] *= pass;
                    }
                }
                if ground {
                    let mu_sun_t = ((r * mu_sun + len * to_sun) / EARTH_RADIUS_M).clamp(-1.0, 1.0);
                    let sun = self.sun_transmittance(0.0, mu_sun_t);
                    for c in 0..3 {
                        second[c] +=
                            through[c] * sun[c] * mu_sun_t.max(0.0) * self.air.ground_albedo[c]
                                / PI;
                    }
                }
            }
        }
        // Every further order repeats the same average transfer: a
        // geometric series.
        let n = (RINGS * SPOKES) as f32;
        std::array::from_fn(|c| second[c] / n / (1.0 - (again[c] / n).min(0.99)))
    }

    /// Sky radiance seen from altitude `h_m` along a view with zenith cosine
    /// `mu`, `azimuth_rad` away from the sun, whose zenith cosine is
    /// `mu_sun`. Rays below the horizon return the light of the air alone.
    pub fn radiance(&self, h_m: f32, mu: f32, azimuth_rad: f32, mu_sun: f32) -> Rgb {
        self.look(h_m, mu, azimuth_rad.cos(), mu_sun).radiance
    }

    /// One view ray: the sky's radiance and the colour of haze along it.
    fn look(&self, h_m: f32, mu: f32, cos_azimuth: f32, mu_sun: f32) -> SkyTexel {
        const STEPS: usize = 40;
        let r = EARTH_RADIUS_M + h_m.clamp(1.0, ATMOSPHERE_HEIGHT_M - 1.0);
        let to_sun =
            (1.0 - mu * mu).max(0.0).sqrt() * (1.0 - mu_sun * mu_sun).max(0.0).sqrt() * cos_azimuth
                + mu * mu_sun;
        let (p_ray, p_haze) = (rayleigh_phase(to_sun), haze_phase(to_sun));
        let (len, _) = ray_length(r, mu);
        let mut through = [1.0f32; 3];
        let mut out = [0.0f32; 3];
        for i in 0..STEPS {
            let (at, step) = sample(i, STEPS);
            let (t, dt) = (at * len, step * len);
            let r_t = radius_along(r, mu, t);
            let h_t = r_t - EARTH_RADIUS_M;
            let mu_sun_t = ((r * mu_sun + t * to_sun) / r_t).clamp(-1.0, 1.0);
            let sun = self.sun_transmittance(h_t, mu_sun_t);
            let more = self
                .multiple
                .get(sun_mu_coord(mu_sun_t), altitude_coord(h_t));
            let (ray, haze, ext) = self.air.at(h_t);
            for c in 0..3 {
                let source = sun[c] * (ray[c] * p_ray + haze * p_haze) + more[c] * (ray[c] + haze);
                let pass = (-ext[c] * dt).exp();
                out[c] += through[c] * source * (1.0 - pass) / ext[c].max(1e-12);
                through[c] *= pass;
            }
        }
        SkyTexel {
            radiance: out,
            // Radiance = haze x (1 - transmittance): what a thicker layer of
            // the same air would tend to. Unlike the radiance it has no step
            // at the horizon, so shaders can apply it at any distance.
            haze: std::array::from_fn(|c| out[c] / (1.0 - through[c]).max(1e-4)),
        }
    }

    /// Appends one altitude's rows of azimuth, in order of elevation.
    pub fn fill_slice(&self, size: TableSize, h_m: f32, mu_sun: f32, out: &mut Vec<SkyTexel>) {
        for e in 0..size.elevation {
            let mu = table_view_mu(e as f32 / (size.elevation - 1) as f32, horizon_mu(h_m));
            for z in 0..size.azimuth {
                let cos_azimuth = table_cos_azimuth(z as f32 / (size.azimuth - 1) as f32);
                out.push(self.look(h_m, mu, cos_azimuth, mu_sun));
            }
        }
    }

    /// Fills the lookup table for the sun at zenith cosine `mu_sun`, one
    /// slice per altitude, on `threads` threads.
    pub fn table(&self, size: TableSize, mu_sun: f32, threads: usize) -> Vec<SkyTexel> {
        let threads = threads.max(1);
        let mut slices: Vec<Vec<SkyTexel>> = vec![Vec::new(); size.altitude];
        std::thread::scope(|scope| {
            let mut lanes: Vec<Vec<(usize, &mut Vec<SkyTexel>)>> =
                (0..threads).map(|_| Vec::new()).collect();
            for (a, slice) in slices.iter_mut().enumerate() {
                lanes[a % threads].push((a, slice));
            }
            for lane in lanes {
                scope.spawn(move || {
                    for (a, slice) in lane {
                        let h = table_altitude_m(a as f32 / (size.altitude - 1) as f32);
                        self.fill_slice(size, h, mu_sun, slice);
                    }
                });
            }
        });
        slices.concat()
    }
}

/// One texel of the sky table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyTexel {
    /// Light arriving along the whole view ray.
    pub radiance: Rgb,
    /// Colour that a surface fades towards along the ray.
    pub haze: Rgb,
}

/// Blends the two altitude slices around `h_m` of each table, then the
/// tables by their weights, into `out`.
pub fn blend_slice(
    size: TableSize,
    tables: [(&[SkyTexel], f32); 2],
    h_m: f32,
    out: &mut Vec<SkyTexel>,
) {
    let at = (h_m / TABLE_TOP_M).clamp(0.0, 1.0).sqrt() * (size.altitude - 1) as f32;
    let low = (at as usize).min(size.altitude - 2);
    let f = at - low as f32;
    let n = size.azimuth * size.elevation;
    out.clear();
    out.resize(
        n,
        SkyTexel {
            radiance: [0.0; 3],
            haze: [0.0; 3],
        },
    );
    for (table, weight) in tables {
        for (slice, share) in [(low, (1.0 - f) * weight), (low + 1, f * weight)] {
            if share == 0.0 {
                continue;
            }
            for (sum, px) in out.iter_mut().zip(&table[slice * n..][..n]) {
                for c in 0..3 {
                    sum.radiance[c] += px.radiance[c] * share;
                    sum.haze[c] += px.haze[c] * share;
                }
            }
        }
    }
}

/// Texel counts of the sky table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableSize {
    /// Azimuth from the sun, 0 to 180 degrees.
    pub azimuth: usize,
    /// View elevation, straight down to straight up.
    pub elevation: usize,
    /// Camera altitude, sea level to [`TABLE_TOP_M`].
    pub altitude: usize,
}

impl TableSize {
    /// The starting size in docs/sky-plan.md: 1 MB as RGBA16F.
    pub const DEFAULT: Self = Self {
        azimuth: 64,
        elevation: 128,
        altitude: 16,
    };
}

/// Altitude of table coordinate `w` in [0, 1].
pub fn table_altitude_m(w: f32) -> f32 {
    w * w * TABLE_TOP_M
}

/// Zenith cosine of table coordinate `v` in [0, 1] when the horizon is at
/// zenith cosine `horizon`: 0 is straight down, 0.5 the horizon, 1 straight
/// up, and rows crowd together towards the horizon. `atmosphere.frag` holds
/// the inverse.
pub fn table_view_mu(v: f32, horizon: f32) -> f32 {
    let s = v * 2.0 - 1.0;
    if s < 0.0 {
        horizon - s * s * (1.0 + horizon)
    } else {
        horizon + s * s * (1.0 - horizon)
    }
}

/// Cosine of the azimuth from the sun at table coordinate `u`, which is the
/// sine of half the azimuth.
fn table_cos_azimuth(u: f32) -> f32 {
    1.0 - 2.0 * u * u
}

/// Share of the full circle that azimuth column `z` of `n` stands for.
pub fn azimuth_share(z: usize, n: usize) -> f32 {
    let edge = |x: f32| table_cos_azimuth((x / (n - 1) as f32).clamp(0.0, 1.0)).acos() / PI;
    edge(z as f32 + 0.5) - edge(z as f32 - 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deg(d: f32) -> f32 {
        d.to_radians().sin()
    }

    #[test]
    fn vertical_transmittance_matches_the_closed_form() {
        // Straight up, an exponential layer has depth b H (1 - e^(-T/H))
        // and the ozone triangle has depth b x half width.
        let air = Air::CLEAN;
        let got = integrate_transmittance(&air, EARTH_RADIUS_M, 1.0);
        let layer = |b: f32, h: f32| b * h * (1.0 - (-ATMOSPHERE_HEIGHT_M / h).exp());
        for c in 0..3 {
            let depth = layer(RAYLEIGH_PER_M[c], RAYLEIGH_SCALE_HEIGHT_M)
                + layer(
                    air.haze_scattering_per_m + air.haze_absorption_per_m,
                    air.haze_scale_height_m,
                )
                + OZONE_PER_M[c] * OZONE_HALF_WIDTH_M;
            let want = (-depth).exp();
            assert!((got[c] - want).abs() < 0.002, "{c}: {} {want}", got[c]);
        }
    }

    #[test]
    fn transmittance_table_agrees_with_the_integral() {
        let m = SkyModel::new(Air::CLEAN);
        for h in [0.0, 1_500.0, 9_500.0, 15_000.0] {
            for e in [2.0, 5.0, 10.0, 30.0, 60.0, 90.0] {
                let want = integrate_transmittance(&m.air, EARTH_RADIUS_M + h, deg(e));
                let got = m.sun_transmittance(h, deg(e));
                for c in 0..3 {
                    assert!(
                        (got[c] - want[c]).abs() < 0.01,
                        "h {h} e {e} c {c}: {} {}",
                        got[c],
                        want[c]
                    );
                }
            }
        }
    }

    #[test]
    fn radiance_is_finite_and_never_negative() {
        let m = SkyModel::new(Air::CLEAN);
        let size = TableSize {
            azimuth: 9,
            elevation: 24,
            altitude: 5,
        };
        for sun in [90.0, 30.0, 2.0, 0.0, -4.0, -12.0, -90.0] {
            for px in m.table(size, deg(sun), 4) {
                let px = [px.radiance, px.haze].concat();
                assert!(
                    px.iter().all(|v| v.is_finite() && *v >= 0.0),
                    "{sun}: {px:?}"
                );
            }
        }
    }

    #[test]
    fn zenith_gets_darker_and_bluer_with_altitude() {
        let m = SkyModel::new(Air::CLEAN);
        let mut last = m.radiance(0.0, 1.0, 0.0, deg(30.0));
        for h in [3_000.0, 9_500.0, 15_000.0] {
            let now = m.radiance(h, 1.0, 0.0, deg(30.0));
            assert!(now[2] < last[2], "darker at {h}");
            assert!(now[2] / now[0] > last[2] / last[0], "bluer at {h}");
            last = now;
        }
    }

    #[test]
    fn the_sun_reddens_as_it_sets() {
        let m = SkyModel::new(Air::CLEAN);
        let mut last = 0.0;
        for e in [60.0, 30.0, 10.0, 2.0] {
            let t = m.sun_transmittance(0.0, deg(e));
            assert!(t[0] / t[2] > last, "at {e}");
            last = t[0] / t[2];
        }
        assert_eq!(m.sun_transmittance(0.0, deg(-4.0)), [0.0; 3]);
    }

    #[test]
    fn dusk_fades_smoothly() {
        let m = SkyModel::new(Air::CLEAN);
        let at = |e: f32| m.radiance(1_500.0, deg(20.0), 1.0, deg(e))[2];
        let mut e = 6.0;
        while e > -8.0 {
            assert!(at(e - 0.5) < at(e), "still fading at {e}");
            assert!(at(e - 0.5) > 0.5 * at(e), "no jump at {e}");
            e -= 0.5;
        }
    }

    #[test]
    fn table_rows_cover_the_sphere_and_meet_the_horizon() {
        for h in [0.0, 3_000.0, 15_000.0] {
            assert!((table_view_mu(0.0, horizon_mu(h)) + 1.0).abs() < 1e-4);
            assert!((table_view_mu(1.0, horizon_mu(h)) - 1.0).abs() < 1e-4);
            assert!((table_view_mu(0.5, horizon_mu(h)) - horizon_mu(h)).abs() < 1e-4);
        }
        // The dip at 9.5 km that docs/sky-plan.md quotes.
        let dip = -horizon_mu(9_500.0).asin().to_degrees();
        assert!((dip - 3.1).abs() < 0.05, "{dip}");
    }
}
