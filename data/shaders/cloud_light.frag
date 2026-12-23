// What lights or shades single places on the low clouds (cloud_light.rs): the
// glow of lamps inside them, such as lightning, and the jet's own shadow with
// the coloured rings around it. Prepended, after atmosphere.frag, to every
// shader that draws low clouds.

const int MAX_LAMPS = 4;
uniform int u_lamp_count;
uniform vec4 u_lamp_at[MAX_LAMPS];    // place from the camera, 1 / radius
uniform vec3 u_lamp_color[MAX_LAMPS];
uniform float u_glory;                // strength of the rings, 0 for none
uniform vec4 u_jet_at;                // place from the camera, strength of its shadow
uniform vec3 u_jet_ahead;             // unit vectors of the jet
uniform vec3 u_jet_left;

// Circumference of the droplets over the wavelengths of red, green and blue
// light, for a radius of 7 micrometres.
const vec3 DROPLET = vec3(67.7, 81.4, 97.7);
// Radians per metre by which the edge of a shadow softens: half the sun.
const float PENUMBRA = 0.0047;

vec3 lamp_light(vec3 rel) {
    vec3 sum = vec3(0.0);
    for (int i = 0; i < MAX_LAMPS; i++) {
        if (i >= u_lamp_count) {
            break;
        }
        vec3 v = (rel - u_lamp_at[i].xyz) * u_lamp_at[i].w;
        sum += u_lamp_color[i] * exp(-dot(v, v));
    }
    return sum;
}

vec3 bump(vec3 x, float at, float width) {
    vec3 v = (x - at) / width;
    return exp(-v * v);
}

float to_segment(vec3 p, vec3 a, vec3 b) {
    vec3 ab = b - a;
    return length(p - a - ab * clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-4), 0.0, 1.0));
}

// Share of the sunlight that the jet keeps from `rel`.
float jet_shadow(vec3 rel) {
    vec3 w = rel - u_jet_at.xyz;
    float along = -dot(w, u_sun_dir);
    if (along < 4.0) {
        return 0.0;
    }
    // Everything seen along the sunlight.
    vec3 p = w + u_sun_dir * along;
    vec3 ahead = u_jet_ahead - u_sun_dir * dot(u_jet_ahead, u_sun_dir);
    vec3 left = u_jet_left - u_sun_dir * dot(u_jet_left, u_sun_dir);
    float soft = 0.3 + along * PENUMBRA;
    // Half widths of fuselage and wing, metres. Once the penumbra is wider,
    // the shadow only gets paler.
    vec2 half_m = vec2(1.0, 1.9);
    vec2 d = vec2(to_segment(p, ahead * 7.0, ahead * -7.0),
                  to_segment(p, left * 3.8 - ahead, left * -3.8 - ahead));
    vec2 dark = (1.0 - smoothstep(half_m - soft, half_m + soft, d)) * min(half_m / soft, 1.0);
    return max(dark.x, dark.y) * u_jet_at.w;
}

// The light on a cloud at `rel`, seen along `d`, with shadow and rings.
vec3 with_glory(vec3 light, vec3 d, vec3 rel) {
    if (u_glory <= 0.0) {
        return light;
    }
    // Angle from the point opposite the sun.
    float a = length(d + u_sun_dir);
    if (a > 0.24) {
        return light;
    }
    // The backscatter of small droplets goes as the square of a Bessel
    // function (J2) of the angle; these are its first three maxima.
    vec3 x = a * DROPLET;
    vec3 rings = bump(x, 3.05, 1.15) + 0.42 * bump(x, 6.7, 1.3) + 0.18 * bump(x, 9.97, 1.5);
    // A cloud in the sun is nearly white already, so most of what makes the
    // colours is taken away from the other two.
    float grey = dot(rings, vec3(1.0 / 3.0));
    light *= 1.0 + u_glory * (1.1 * (rings - grey) + 0.35 * grey - 0.12 * smoothstep(0.24, 0.10, a));
    return light * (1.0 - 0.62 * jet_shadow(rel));
}
