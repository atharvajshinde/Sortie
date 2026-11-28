// Analytic sky and distant-ground haze.
//
// Cheap stand-in for aerial perspective (PLAN.md §5.3.1): a zenith-to-horizon
// gradient, a forward-scattering glow around the sun that is strongest through
// the long light paths near the horizon, and flat distant ground seen through
// exponential haze. All maths in linear light; output is sRGB-encoded with
// triangular dither so 8-bit gradients do not band.

in vec2 v_ndc;
out vec4 frag_color;

uniform vec2 u_tan_half_fov;      // (tan(horizontal fov / 2), tan(vertical fov / 2))
uniform vec3 u_cam_right;         // world-space camera basis, Y up
uniform vec3 u_cam_up;
uniform vec3 u_cam_forward;
uniform vec3 u_sun_dir;           // unit vector towards the sun
uniform vec3 u_zenith;            // linear RGB
uniform vec3 u_horizon;           // linear RGB
uniform vec3 u_sun_color;         // linear RGB
uniform vec3 u_ground;            // linear RGB, lit albedo of distant ground
uniform float u_camera_altitude_m;
uniform float u_haze_density_per_m;

const float SUN_ANGULAR_RADIUS_RAD = 0.00465; // ~0.27 deg, the real sun
const float HORIZON_HAZE_DIMMING = 0.9;       // ground haze vs. sky just above
const float HG_G = 0.76;                      // haze forward-scattering asymmetry

// Unnormalised Henyey-Greenstein lobe.
float hg_phase(float mu) {
    float g2 = HG_G * HG_G;
    return (1.0 - g2) / pow(1.0 + g2 - 2.0 * HG_G * mu, 1.5);
}

// Sky radiance along a direction at or above the horizon.
vec3 sky(vec3 d, float mu) {
    float up = clamp(d.y, 0.0, 1.0);
    // Most of the colour change happens in the lowest ~20 degrees, where the
    // optical path through the haze is longest.
    vec3 c = mix(u_horizon, u_zenith, 1.0 - exp(-up * 4.0));
    // Warm the horizon towards the sun and cool it away from it.
    float toward = 0.5 + 0.5 * mu;
    vec3 tint = mix(vec3(0.95, 0.98, 1.04), vec3(1.05, 1.00, 0.92), toward);
    c *= mix(vec3(1.0), tint, exp(-up * 5.0));
    // Broad haze glow around the sun, stronger through the thick horizon air,
    // plus a tight aureole hugging the disc.
    float horizon_weight = exp(-up * 6.0);
    c += u_sun_color * hg_phase(mu) * (0.0035 + 0.012 * horizon_weight);
    c += u_sun_color * 0.55 * pow(max(mu, 0.0), 1800.0);
    return c;
}

// Soft shoulder above `knee` so the sun glow rolls off instead of clipping;
// colours below the knee (the whole palette) are untouched.
vec3 soft_clip(vec3 c) {
    const float knee = 0.8;
    vec3 over = max(c - knee, 0.0);
    vec3 rolled = knee + (1.0 - knee) * (1.0 - exp(-over / (1.0 - knee)));
    return mix(c, rolled, step(knee, c));
}

vec3 linear_to_srgb(vec3 c) {
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), c));
}

// Interleaved gradient noise (Jimenez 2014) in [0, 1).
float ign(vec2 p) {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

void main() {
    vec3 d = normalize(u_cam_forward
                       + v_ndc.x * u_tan_half_fov.x * u_cam_right
                       + v_ndc.y * u_tan_half_fov.y * u_cam_up);
    float mu = dot(d, u_sun_dir);
    // Chord length is a precise small-angle distance to the sun; dot() near
    // 1.0 is not, and makes the disc edge lumpy in single precision. The
    // derivative is taken here, outside any non-uniform branch.
    float sun_angle = length(d - u_sun_dir);
    float sun_aa = 1.5 * fwidth(sun_angle);

    vec3 c;
    if (d.y >= 0.0) {
        c = sky(d, mu);
        float disc = 1.0 - smoothstep(SUN_ANGULAR_RADIUS_RAD - sun_aa,
                                      SUN_ANGULAR_RADIUS_RAD + sun_aa, sun_angle);
        c = mix(c, u_sun_color * 3.0, disc);
    } else {
        // Flat ground below the camera: distance along the ray to the ground,
        // then Beer-Lambert extinction with in-scattered horizon haze.
        float dist_m = u_camera_altitude_m / max(-d.y, 1e-4);
        float transmittance = exp(-dist_m * u_haze_density_per_m);
        // In-scattered light along a path that ends at the ground is a little
        // dimmer than the sky just above the horizon, which is what makes
        // the horizon line visible in aerial photographs.
        vec3 haze = sky(normalize(vec3(d.x, 0.0, d.z)), mu) * HORIZON_HAZE_DIMMING;
        c = mix(haze, u_ground, transmittance);
    }

    c = soft_clip(c);
    vec3 srgb = linear_to_srgb(clamp(c, 0.0, 1.0));
    // Triangular-PDF dither of +-1 LSB.
    float n = ign(gl_FragCoord.xy) + ign(gl_FragCoord.xy + vec2(17.0, 59.0)) - 1.0;
    frag_color = vec4(srgb + n / 255.0, 1.0);
}
