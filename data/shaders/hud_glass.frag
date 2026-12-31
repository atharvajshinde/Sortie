// The pane of a head-up display: a thick plate with a coating that mirrors the
// green light of the projector. It leans forward, so the pilot sees the sky
// behind the jet in it, and the own helmet before that sky.
// Uses common.frag + atmosphere.frag.
//
// ESTIMATED: all but the reflectance of the coating (hud_glass.rs).

in vec3 v_rel_pos;
out vec4 frag_color;

uniform samplerCube u_sky_cube;
uniform float u_rich;        // 1 = Medium and High, which have the sky with its clouds
uniform mat3 u_to_cockpit;   // world axes to cockpit axes (+X left, +Y up, +Z forward)
uniform vec3 u_head;         // the eye's offset from the design eye point
uniform vec3 u_centre;       // middle of the pane, cockpit axes from that point
uniform vec2 u_half;         // half width and half height along the pane, metres
uniform vec3 u_film;         // share of the light that the coating mirrors
uniform float u_through;     // share of the light that comes through
uniform float u_smears;      // 1 = wiped by hand, 0 = spotless
uniform float u_glow;        // light of the projector, 0 = off

// The pane's own axes; it leans forward by 0.18 (tools/blender/cockpit_f16c.py).
const vec3 PANE_UP = vec3(0.0, 0.98419, 0.17715);
const vec3 PANE_OUT = vec3(0.0, 0.17715, -0.98419);
const float THICK_M = 0.006;
const float BEVEL_M = 0.0011;

// 1 below `edge`, 0 above it, soft over `soft` to either side.
float below(float edge, float soft, float x) {
    return 1.0 - smoothstep(edge - soft, edge + soft, x);
}

// What stands behind the pane's mirror image along `r`: the helmet, and the
// head rest behind it. rgb and cover.
vec4 pilot_seen(vec3 from, vec3 r) {
    // The seat: a dark block with a rounded top.
    vec3 s = from + r * ((-0.30 - from.z) / min(r.z, -0.05));
    float top = 0.115 - 1.6 * s.x * s.x;
    float seat = below(top, 0.03, s.y) * below(0.17, 0.025, abs(s.x));
    float tub = below(-0.07, 0.02, s.y);
    vec3 c = 0.05 * u_sky_ambient;
    float cover = max(seat, tub);

    vec3 to = u_head + vec3(0.0, 0.015, -0.09) - from;
    float t = dot(to, r);
    vec3 off = r * t - to;
    float helmet = below(0.128, 0.022, length(off)) * step(0.0, t);
    float up = clamp(0.5 + off.y * 3.6, 0.0, 1.0);
    vec3 shell = 0.34 * (u_sky_ambient * (0.25 + 0.75 * up) + u_sun_color * 0.14 * up);
    float visor = below(0.037, 0.014, off.y) * smoothstep(-0.075, -0.060, off.y)
        * below(0.095, 0.018, abs(off.x));
    shell *= mix(1.0, 0.22, visor);
    return vec4(mix(c, shell, helmet), max(cover, helmet));
}

vec3 mirrored(vec3 from, vec3 r) {
    vec3 world = r * u_to_cockpit;  // the transpose turns back
    vec3 sky = u_rich > 0.5 ? texture(u_sky_cube, world).rgb : sky_radiance(world);
    sky = mix(0.30 * (u_ground_ambient + u_sky_ambient), sky, smoothstep(-0.06, 0.02, world.y));
    // The sun behind the jet stands in the pane as a small disc in a glow.
    float sun = dot(world, u_sun_dir);
    sky += u_sun_color * (6.0 * smoothstep(0.99997, 0.99999, sun) + 1.2 * pow(max(sun, 0.0), 2600.0) + 0.20 * pow(max(sun, 0.0), 160.0));
    vec4 pilot = pilot_seen(from, r);
    return mix(sky, pilot.rgb, pilot.a);
}

// Seen through the front face: how much of a pixel `d` metres from an edge
// shows the cut side of the plate (x), and the shade beside it (y).
vec2 cut_edge(float d, float slope, float px) {
    float wide = BEVEL_M + THICK_M * max(slope, 0.0);
    float side = 1.0 - smoothstep(wide - px, wide + px, d);
    float shade = 1.0 - smoothstep(wide, wide + 0.0035, d);
    return vec2(side, shade * (1.0 - side));
}

void main() {
    vec3 view = normalize(v_rel_pos);
    vec3 v = u_to_cockpit * view;
    vec3 at = u_to_cockpit * v_rel_pos + u_head;
    vec2 q = vec2(at.x - u_centre.x, dot(at - u_centre, PANE_UP));
    float facing = max(-dot(v, PANE_OUT), 0.05);
    vec2 slope = vec2(v.x, dot(v, PANE_UP)) / facing;

    // Bare glass mirrors more at a flat angle; the far face gives a second,
    // fainter image beside the first.
    vec3 r = reflect(v, PANE_OUT);
    float graze = pow(1.0 - min(facing, 1.0), 5.0);
    vec3 mirror = u_film + (1.0 - u_film) * graze;
    vec3 shift = (vec3(slope.x, 0.0, 0.0) + PANE_UP * slope.y) * (1.3 * THICK_M);
    vec3 light = mirror * mirrored(at, r) + (0.035 + graze) * mirrored(at + shift + PANE_UP * 0.004, r);

    // Wiping leaves streaks that show against the sun.
    float streaks = 0.5 + 0.5 * sin(q.x * 900.0 + 9.0 * sin(q.y * 21.0 + 1.0)) * sin(q.y * 48.0 - q.x * 210.0);
    float near_sun = max(dot(view, u_sun_dir), 0.0);
    light += u_sun_color * (u_smears * (0.85 + 0.12 * streaks) * (0.03 * pow(near_sun, 9.0) + 0.09 * pow(near_sun, 70.0)));
    // By eye: at night the estimate of what is behind is too dark, and the
    // same share of light would stand out as a pale plate.
    light *= mix(0.35, 1.0, smoothstep(0.01, 0.12, dot(u_sky_ambient, vec3(0.3, 0.55, 0.15))));
    // Stray light of the projector below.
    light += vec3(0.10, 1.0, 0.36) * (u_glow * 0.004 * exp(-(q.y + u_half.y) * 22.0));

    // The picture behind is stored as the display shows it, so light cannot be
    // added to it as such. Find the cover and colour that come out right over
    // what most likely is behind.
    vec3 ground = 0.25 * (u_sky_ambient + u_sun_color * max(u_sun_dir.y, 0.0));
    vec3 behind = mix(ground, sky_radiance(view), smoothstep(-0.02, 0.04, view.y));
    vec3 bare = encode_output(behind).rgb;
    vec3 want = encode_output(behind * u_through + light).rgb;
    vec3 need = (want - bare) / max(1.0 - bare, 0.02);
    float a = clamp(max(1.0 - pow(u_through, 0.4545), max(need.r, max(need.g, need.b))), 0.0, 0.95);
    vec3 c = clamp((want - (1.0 - a) * bare) / max(a, 1e-3), 0.0, 1.0);

    // Light runs inside the plate and leaves at its cut sides.
    float px = 0.75 * max(length(dFdx(q)), length(dFdy(q)));
    vec2 right = cut_edge(u_half.x - q.x, slope.x, px);
    vec2 left = cut_edge(u_half.x + q.x, -slope.x, px);
    vec2 top = cut_edge(u_half.y - q.y, slope.y, px);
    vec2 foot = cut_edge(u_half.y + q.y, -slope.y, px);
    vec2 edge = max(max(right, left), max(top, foot));
    vec3 rim = encode_output((u_sky_ambient * 0.62 + u_sun_color * 0.06) * vec3(0.60, 0.92, 0.80)
        + vec3(0.003, 0.022, 0.008) * u_glow).rgb;
    float shade = 0.22 * edge.y;
    float both = shade + a * (1.0 - shade);
    c = c * (a * (1.0 - shade)) / max(both, 1e-3);
    float side = 0.72 * edge.x;
    float cover = side + both * (1.0 - side);
    frag_color = vec4((rim * side + c * (both * (1.0 - side))) / max(cover, 1e-3), cover);
}
