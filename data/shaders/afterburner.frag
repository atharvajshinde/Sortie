// Afterburner plume: a short march through a glowing, round supersonic jet.
// Emission is summed along the view ray, so the flame has depth from every
// side, straight up the nozzle included. Blended additively.

in vec3 v_local;
out vec4 frag_color;

uniform vec3 u_eye;         // camera in the plume's local space
uniform float u_inside;     // 1 when the camera is inside the volume
uniform float u_length;     // plume length in nozzle radii
uniform float u_intensity;  // reheat fraction 0..1
uniform float u_time_s;
uniform int u_steps;

const float BOUND = 1.5;    // radius of the bounding cylinder (aircraft.rs)

float hash1(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

float value_noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = p - i;
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash1(i), hash1(i + vec2(1.0, 0.0)), f.x),
               mix(hash1(i + vec2(0.0, 1.0)), hash1(i + vec2(1.0, 1.0)), f.x), f.y);
}

// Light given off per nozzle radius at `p` (radii, z aft).
vec3 emission(vec3 p) {
    float s = p.z / u_length;
    float turb = value_noise(vec2(p.x * 2.3 + p.y * 1.7, p.z * 0.9 - u_time_s * 34.0)) - 0.5;
    float rho = length(p.xy) * (1.0 + turb * (0.15 + 0.9 * s));

    // Shock cells shorten as the jet slows; the jet narrows at each of them.
    float cell = p.z / 2.5 * (1.0 + 0.25 * s);
    float wave = 0.5 + 0.5 * cos(6.2831853 * (cell - 0.62));
    float width = (0.94 - 0.16 * wave) * (1.0 - 0.45 * s);
    float body = 1.0 - smoothstep(width * 0.45, width, rho);
    float sheath = (1.0 - smoothstep(width * 0.8, width * 1.35, rho)) - body;
    float fade = (1.0 - s) * (1.0 - s);

    // Diamonds: thin bright lenses on the axis, fading downstream.
    float lens = pow(wave, 7.0) * (1.0 - smoothstep(0.05, 0.62, rho)) * exp(-2.6 * s);
    // White-hot gas just behind the flameholders, strongest at light-off.
    float throat = exp(-p.z * 1.5) * (1.0 - smoothstep(0.3, 0.95, rho));
    float flash = 4.0 * u_intensity * (1.0 - u_intensity);

    vec3 flame = mix(vec3(0.80, 0.34, 0.12), vec3(1.10, 0.30, 0.02), smoothstep(0.05, 0.5, s));
    vec3 e = flame * body * fade * (0.55 + 0.9 * (turb + 0.5));
    e += vec3(0.07, 0.12, 0.34) * max(sheath, 0.0) * exp(-3.5 * s);
    e += vec3(2.6, 1.65, 0.75) * lens;
    e += vec3(1.3, 0.85, 0.60) * throat * (1.0 + flash);
    return e;
}

void main() {
    vec3 scale = vec3(1.0, 1.0, -u_length);
    vec3 eye = u_eye * scale;
    vec3 surface = v_local * scale;
    vec3 dir = normalize(surface - eye);
    vec3 from = u_inside > 0.5 ? eye : surface;

    // Distance to where the ray leaves the cylinder.
    float a = max(dot(dir.xy, dir.xy), 1e-6);
    float b = dot(from.xy, dir.xy);
    float c = dot(from.xy, from.xy) - BOUND * BOUND;
    float leave = (-b + sqrt(max(b * b - a * c, 0.0))) / a;
    float dz = abs(dir.z) < 1e-5 ? 1e-5 : dir.z;
    leave = min(leave, ((dz > 0.0 ? u_length : 0.0) - from.z) / dz);
    leave = max(leave, 0.0);

    float dt = leave / float(u_steps);
    float jitter = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    vec3 sum = vec3(0.0);
    for (int i = 0; i < u_steps; i++) {
        sum += emission(from + dir * ((float(i) + jitter) * dt));
    }
    float flicker = 0.93 + 0.07 * sin(u_time_s * 71.0) * sin(u_time_s * 43.0);
    sum *= dt * flicker * smoothstep(0.0, 0.35, u_intensity) * (0.55 + 0.45 * u_intensity);
    frag_color = vec4(1.0 - exp(-sum), 1.0);
}
