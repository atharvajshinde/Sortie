// Shared sky, haze and lighting model (docs/art-bible.md, PLAN.md §5.3.1).
// Prepended (after common.frag) to every fragment shader that shades the
// world, so the sky, the terrain and every lit object see exactly the same
// air and light. Linear light throughout.

uniform vec3 u_sun_dir;               // unit vector towards the sun, Y up
uniform vec3 u_sun_color;             // linear RGB key-light radiance
uniform vec3 u_zenith;                // linear RGB sky straight up
uniform vec3 u_horizon;               // linear RGB sky at the horizon
uniform vec3 u_sky_ambient;           // linear RGB light from the upper hemisphere
uniform vec3 u_ground_ambient;        // linear RGB light bounced from the ground
uniform float u_haze_density_per_m;   // haze extinction at sea level
uniform float u_haze_scale_height_m;  // e-folding height of the haze layer
uniform float u_camera_y_m;           // camera altitude above sea level
uniform float u_horizon_blend;        // 1 = far haze meets the sky exactly

const float SUN_ANGULAR_RADIUS_RAD = 0.00465; // ~0.27 deg, the real sun
const float HORIZON_HAZE_DIMMING = 0.9;       // ground haze vs. sky just above
const float HG_G = 0.76;                      // haze forward-scattering asymmetry

// Unnormalised Henyey-Greenstein lobe.
float hg_phase(float mu) {
    float g2 = HG_G * HG_G;
    return (1.0 - g2) / pow(1.0 + g2 - 2.0 * HG_G * mu, 1.5);
}

// Sky radiance along direction `d` (treated as at or above the horizon),
// with `mu` the cosine of the angle between the view and the sun.
vec3 sky_radiance(vec3 d, float mu) {
    float up = clamp(d.y, 0.0, 1.0);
    // Most of the colour change happens in the lowest ~20 degrees, where the
    // optical path through the haze is longest.
    vec3 c = mix(u_horizon, u_zenith, 1.0 - exp(-up * 4.0));
    // Warm the horizon towards the sun and cool it away from it.
    float toward = 0.5 + 0.5 * mu;
    vec3 tint = mix(vec3(0.95, 0.98, 1.04), vec3(1.05, 1.00, 0.92), toward);
    c *= mix(vec3(1.0), tint, exp(-up * 5.0));
    // Broad haze glow around the sun, stronger through the thick horizon
    // air, plus a tight aureole hugging the disc.
    float horizon_weight = exp(-up * 6.0);
    c += u_sun_color * hg_phase(mu) * (0.0035 + 0.012 * horizon_weight);
    c += u_sun_color * 0.55 * pow(max(mu, 0.0), 1800.0);
    return c;
}

// Light scattered into a view ray that ends on the ground: the sky just
// above the horizon in the same azimuth, a little dimmer.
vec3 haze_inscatter(vec3 view_dir) {
    vec2 h = view_dir.xz;
    float len = length(h);
    vec3 horizontal = len > 1e-5 ? vec3(h.x / len, 0.0, h.y / len) : vec3(1.0, 0.0, 0.0);
    return sky_radiance(horizontal, dot(view_dir, u_sun_dir)) * HORIZON_HAZE_DIMMING;
}

// Transmittance of exponential height haze, density
// u_haze_density_per_m * exp(-y / H), along a straight segment of length
// `dist` from the camera that rises by `dy` metres. Closed form of the
// optical-depth integral.
float haze_transmittance(float dist, float dy) {
    float H = u_haze_scale_height_m;
    float x = dy / H;
    float g = abs(x) < 1e-3 ? 1.0 - 0.5 * x : (1.0 - exp(-x)) / x;
    float tau = u_haze_density_per_m * exp(-u_camera_y_m / H) * dist * g;
    return exp(-tau);
}

// Aerial perspective for a surface `dist` metres away along `view_dir`.
vec3 apply_aerial(vec3 surface, vec3 view_dir, float dist) {
    float t = haze_transmittance(dist, view_dir.y * dist);
    vec3 haze = haze_inscatter(view_dir);
    haze *= mix(1.0, 1.0 / HORIZON_HAZE_DIMMING, u_horizon_blend * (1.0 - t) * (1.0 - t));
    // From high up the thin air lets the far plain show through; fade the
    // last tens of kilometres into the sky so there is no seam.
    float far = u_horizon_blend * smoothstep(18000.0, 75000.0, dist);
    return mix(haze, surface, t * (1.0 - far));
}

// Matte surface under the warm key and the cool-sky / warm-ground ambient.
vec3 light_matte(vec3 albedo, vec3 n, float ao, float key_occlusion) {
    vec3 key = u_sun_color * max(dot(n, u_sun_dir), 0.0) * key_occlusion;
    vec3 ambient = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y) * ao;
    return albedo * (key + ambient);
}

float srgb_to_linear1(float c) {
    return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}

vec3 srgb_to_linear(vec3 c) {
    return vec3(srgb_to_linear1(c.r), srgb_to_linear1(c.g), srgb_to_linear1(c.b));
}
