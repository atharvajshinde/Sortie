// Afterburner plume: a short march through a glowing, round supersonic jet.
// Emission is summed along the view ray, so the flame has depth from every
// side, straight up the nozzle included. Blended additively.

in vec3 v_local;
out vec4 frag_color;

uniform vec3 u_eye;          // camera in the plume's local space
uniform float u_inside;      // 1 when the camera is inside the volume
uniform float u_length;      // plume length in nozzle radii
uniform float u_intensity;   // reheat fraction 0..1
uniform float u_time_s;
uniform float u_air_density; // ambient density ratio vs sea level (1.0 at SL -> ~0.15 at 16 km)
uniform int u_steps;

const float BOUND = 1.5;     // radius of the bounding cylinder (aircraft.rs)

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
    float s = clamp(p.z / max(u_length, 0.1), 0.0, 1.0);
    float alt_t = clamp(1.0 - u_air_density, 0.0, 1.0);

    // High-speed axial shear turbulence: tight near the nozzle, ragged in the tail.
    float t1 = value_noise(vec2(p.x * 2.5 + p.y * 1.9, p.z * 1.15 - u_time_s * 42.0)) - 0.5;
    float t2 = value_noise(vec2(p.y * 4.1 - p.x * 3.3, p.z * 2.3 - u_time_s * 68.0)) - 0.5;
    float turb = t1 * 0.72 + t2 * 0.28;
    float r_raw = length(p.xy);
    float rho = r_raw * (1.0 + turb * (0.08 + 0.70 * s * s));

    // Shock cells stretch in thinner air at altitude and shorten downstream as the jet slows.
    float cell_len = 2.05 + 0.90 * alt_t;
    float cell = (p.z / cell_len) * (1.0 + 0.22 * s);
    float wave = 0.5 + 0.5 * cos(6.2831853 * (cell - 0.58));

    // Under-expanded barrel bulge at high altitude, tight collimated lance at sea level.
    float barrel = 1.0 + 0.26 * alt_t * sin(min(s * 2.5, 1.5708));
    float width = (0.90 - 0.15 * wave) * barrel * (1.0 - 0.50 * s);
    float core = 1.0 - smoothstep(width * 0.08, width * 0.48, rho);
    float body = 1.0 - smoothstep(width * 0.35, width, rho);
    float sheath = max((1.0 - smoothstep(width * 0.75, width * 1.28, rho)) - body, 0.0);
    float fade = (1.0 - s) * (1.0 - s);

    // Sculptural conical Mach shock diamonds: pinched bright apex on axis + swept oblique shock cone.
    float cell_f = fract(cell - 0.58);
    float cone_d = abs(cell_f - 0.5 + r_raw * 0.18);
    float cone = exp(-cone_d * cone_d * 48.0) * (1.0 - smoothstep(0.18, width * 0.88, r_raw));
    float diamond = pow(wave, 11.0) * (1.0 - smoothstep(0.04, width * 0.56, r_raw));
    float shock_fade = exp(-2.0 * s) * smoothstep(0.02, 0.10, s);

    // Incandescent white-hot gas directly behind the flameholders (strongest at light-off).
    float ring = 0.90 + 0.10 * sin(p.x * 7.0 + u_time_s * 18.0) * cos(p.y * 7.0 - u_time_s * 15.0);
    float throat = exp(-p.z * 1.75) * (1.0 - smoothstep(0.22, 0.92, r_raw)) * ring;
    float flash = 3.5 * u_intensity * (1.0 - u_intensity);

    // Inner incandescent core transitions from blue-white/gold to rich orange-amber tail.
    vec3 tail_col = mix(vec3(1.05, 0.46, 0.14), vec3(1.18, 0.28, 0.02), smoothstep(0.08, 0.60, s));
    vec3 core_col = mix(vec3(1.45, 1.20, 0.88), vec3(1.35, 0.68, 0.18), smoothstep(0.05, 0.55, s));
    vec3 sheath_col = mix(vec3(0.14, 0.22, 0.62), vec3(0.24, 0.36, 0.92), alt_t);

    // Thinner air reduces orange soot slightly and highlights the blue-violet shock sheath.
    float soot = 1.0 - 0.28 * alt_t;
    vec3 e = tail_col * body * fade * soot * (0.58 + 0.84 * (turb + 0.5));
    e += core_col * core * fade * 0.72;
    e += sheath_col * sheath * exp(-2.8 * s) * (0.85 + 0.45 * alt_t);
    e += vec3(3.6, 2.35, 1.15) * diamond * shock_fade;
    e += vec3(0.55, 0.78, 1.85) * cone * shock_fade * (0.45 + 0.35 * alt_t);
    e += vec3(2.2, 1.65, 1.15) * throat * (1.0 + flash);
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
    // Multi-harmonic jet-roar flicker.
    float flicker = 0.91
        + 0.055 * sin(u_time_s * 73.0) * sin(u_time_s * 41.0)
        + 0.035 * sin(u_time_s * 127.0 + 1.4);
    sum *= dt * flicker * smoothstep(0.0, 0.35, u_intensity) * (0.55 + 0.45 * u_intensity);
    frag_color = vec4(1.0 - exp(-sum), 1.0);
}
