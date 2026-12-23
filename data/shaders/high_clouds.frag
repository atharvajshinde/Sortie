// Cirrus and altocumulus as thin sheets (high_clouds.rs). One tiling
// texture gives the detail; slow waves decide where the sheet is thick, thin
// or missing, and bend the texture so that its repeats do not line up.
// CIRRUS picks the layer, SHADED adds light from the side and fine detail
// (Medium and High), HALO the ring and sun dogs (High).

in vec3 v_rel_pos;
out vec4 frag_color;

uniform sampler2D u_tile;     // r fibres, g cells, b patches
uniform vec4 u_frame;         // wind direction x, z; 1 / tile side; cover 0..1
uniform vec2 u_tile_at;       // tile coordinates of the camera
uniform vec3 u_wave_at;       // phases of the slow waves at the camera
uniform vec3 u_sheet_sun;     // sunlight at the sheet
uniform float u_presence;     // 0 while the camera passes through, else 1

const float FADE_FROM_M = 120000.0;
const float FADE_TO_M = 200000.0;

// Wave vectors along and across the wind, radians per metre
// (WAVES in high_clouds.rs).
const vec3 WAVE_ALONG = vec3(0.7e-4, -1.3e-4, 2.9e-4);
const vec3 WAVE_ACROSS = vec3(1.6e-4, 2.1e-4, 1.1e-4);

// How far the slow waves push the texture along and across the wind, in
// tiles. Pushed far across, fibres curl like marble.
#ifdef CIRRUS
const vec2 BEND = vec2(0.06, 0.018);
const float SKY_SHARE = 0.95; // thin ice shows the light of the whole sky
#else
const vec2 BEND = vec2(0.05, 0.05);
const float SKY_SHARE = 0.66;
#endif

vec3 texel(vec2 uv) {
    return texture(u_tile, uv).rgb;
}

// How thick the sheet is, 0..1, from the detail and the local cover.
float thickness(vec3 t, float cover) {
#ifdef CIRRUS
    // Long fibres, broken up where patches run out.
    return cover * smoothstep(0.30, 0.95, t.r + 0.45 * (t.b - 0.5));
#else
    // Cells with clear lanes between them; the lanes close as cover grows.
    float gap = mix(0.62, 0.16, cover);
    return cover * smoothstep(gap, gap + 0.50, t.g + 0.30 * (t.b - 0.5));
#endif
}

void main() {
    float dist = length(v_rel_pos);
    if (dist > FADE_TO_M) {
        discard;
    }
    vec3 d = v_rel_pos / dist;
    vec2 p = vec2(dot(v_rel_pos.xz, u_frame.xy),
                  dot(v_rel_pos.xz, vec2(-u_frame.y, u_frame.x)));

    // Each wave bends the next, so that no grid shows.
    vec3 phase = u_wave_at + WAVE_ALONG * p.x + WAVE_ACROSS * p.y;
    float w0 = sin(phase.x);
    float w1 = sin(phase.y + 1.3 * w0);
    float w2 = sin(phase.z + 1.7 * w1);
    float wave = 0.5 + 0.5 * (0.45 * w0 + 0.33 * w1 + 0.22 * w2);
    float low = 1.0 - 1.25 * u_frame.w;
    float cover = smoothstep(low, low + 0.5, wave);
    if (cover < 0.004) {
        discard;
    }

    vec2 uv = u_tile_at + p * u_frame.z + BEND * vec2(w1, w2);
    vec3 t = texel(uv);
#ifdef SHADED
#ifdef CIRRUS
    // Ripples of cirrocumulus in the thickest patches.
    float ripple = texel(uv * 3.0 + 0.37).g;
    t.r += 0.30 * (ripple - 0.45) * smoothstep(0.45, 0.70, t.b);
#else
    // Smaller lumps on the cells.
    t.g += 0.20 * (texel(uv * 3.0 + 0.61).g - 0.45);
#endif
#endif
    float thick = thickness(t, cover);

    float mu = dot(d, u_sun_dir);
    float ahead = max(mu, 0.0);
    float ahead2 = ahead * ahead;
    float ahead8 = ahead2 * ahead2 * ahead2 * ahead2;
    // A slanting look goes through more of the sheet.
    float slant = 1.0 / max(abs(d.y), 0.35);
#ifdef CIRRUS
    float tau = 0.42 * thick * slant;
    // Ice crystals throw light forwards.
    float lit = 0.62 + 0.55 * ahead8;
#else
    float tau = 2.6 * thick * slant;
    float lit = 0.70 + 0.45 * ahead8 * (1.0 - thick);
#ifdef SHADED
    // Thinner towards the sun means this is the bright side of a cell.
    vec2 to_sun = vec2(dot(u_sun_dir.xz, u_frame.xy),
                       dot(u_sun_dir.xz, vec2(-u_frame.y, u_frame.x)));
    float beside = thickness(texel(uv + to_sun * 0.012), cover);
    lit += 0.55 * clamp(thick - beside, -0.6, 0.6);
#endif
    // From below, thick cells hide the sun behind them.
    lit *= mix(1.0, d.y > 0.0 ? 0.62 : 0.95, thick);
#endif
    vec3 light = u_sheet_sun * lit + u_sky_ambient * SKY_SHARE;

#if defined(CIRRUS) && defined(HALO)
    // Ice bends light by 22 degrees at least, red the least of all.
    float angle = acos(clamp(mu, -1.0, 1.0));
    vec3 past = vec3(angle) - vec3(0.3780, 0.3815, 0.3860);
    vec3 ring = smoothstep(vec3(-0.010), vec3(0.008), past) * exp(-max(past, 0.0) * 20.0);
    // Sun dogs: beside the sun, level with it, only while it is low.
    float level = (d.y - u_sun_dir.y) / 0.022;
    float dogs = exp(-level * level) * (1.0 - smoothstep(0.45, 0.75, u_sun_dir.y));
    ring *= 0.40 + 1.4 * dogs;
    light += u_sheet_sun * ring;
    // The brighter crystals also hide more of the blue behind them.
    tau *= 1.0 + 1.8 * ring.g;
#endif

    float a = (1.0 - exp(-tau)) * u_presence
        * (1.0 - smoothstep(FADE_FROM_M, FADE_TO_M, dist));
    if (a < 0.004) {
        discard;
    }
    frag_color = vec4(encode_output(apply_aerial(light, d, dist)).rgb, a);
}
