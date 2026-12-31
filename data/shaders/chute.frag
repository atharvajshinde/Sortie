// Parachute cloth, lines and shade. The fourth part of the normal says which:
//  0    nylon of the big parachute: u across a gore, v from the vent (0) to
//       the skirt (1)
// -1    ribbons of the drogue, with gaps between them
//  0.5  something solid
//  1    a line: u across it, v half of its width in pixels / 64
// -0.5  shade on the ground: u and v across it

in vec3 v_rel_pos;
in vec4 v_normal;
in vec4 v_color;
in vec2 v_uv;
out vec4 frag_color;

// 1 on a seam `half_width` wide at `at`, never thinner than a pixel, but
// fainter then.
float seam(float x, float at, float half_width) {
    float px = max(fwidth(x), 1e-5);
    float wide = max(half_width, 0.5 * px);
    return (1.0 - smoothstep(wide, wide + px, abs(x - at))) * min(half_width / wide, 1.0);
}

float hash1(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

void main() {
    float kind = v_normal.w;
    float dist = max(length(v_rel_pos), 1e-4);
    vec3 view_dir = v_rel_pos / dist;

    // The width of a pixel is not defined after a branch.
    float gore_seam = seam(v_uv.x, 0.0, 0.022) + seam(v_uv.x, 1.0, 0.022);
    // Each gore is sewn from four panels cut on the bias.
    float panel = v_uv.y * 4.0 + (v_uv.x - 0.5) * 0.22;
    float panel_seam = seam(fract(panel), 0.0, 0.016) + seam(fract(panel), 1.0, 0.016);
    float hems = seam(v_uv.y, 1.0, 0.012) + seam(v_uv.y, 0.0, 0.018);

    if (kind < -0.25 && kind > -0.75) {
        vec2 q = v_uv * 2.0 - 1.0;
        float k = max(1.0 - dot(q, q), 0.0);
        frag_color = vec4(vec3(0.0), v_color.a * k * k);
        return;
    }
    vec3 n = normalize(v_normal.xyz + vec3(0.0, 1e-5, 0.0));
    if (dot(n, view_dir) > 0.0) {
        n = -n;
    }
    float sun = dot(n, u_sun_dir);
    vec3 sky = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y);
    if (kind > 0.75) {
        // Its edge is soft over one pixel.
        float half_px = max(v_uv.y * 64.0, 0.5);
        float cover = clamp((1.0 - abs(v_uv.x * 2.0 - 1.0)) * half_px, 0.0, 1.0) * v_color.a;
        vec3 c = v_color.rgb * (u_sun_color * (0.25 + 0.5 * max(sun, 0.0)) + 0.5 * (u_sky_ambient + u_ground_ambient));
        frag_color = encode_output(apply_aerial(c, view_dir, dist));
        frag_color.a = cover;
        return;
    }
    vec3 base = v_color.rgb;
    float thick = 0.0;
    float through = 0.0;
    if (kind < -0.75) {
        // Rings of ribbon held by radial tapes.
        float gap = fract(v_uv.y * 9.0);
        float tape = min(v_uv.x, 1.0 - v_uv.x);
        if (dist < 90.0 && gap > 0.70 && tape > 0.07 && v_uv.y > 0.06) {
            discard;
        }
        through = 0.22;
    } else if (kind < 0.25) {
        thick = clamp(gore_seam + 0.8 * panel_seam + hems, 0.0, 1.0);
        // No two panels came from the same roll, and none stays clean.
        vec2 cell = vec2(floor(v_color.r * 97.0 + v_color.b * 31.0), floor(panel));
        base *= 0.95 + 0.10 * hash1(cell);
        base *= 1.0 - 0.10 * smoothstep(0.80, 1.0, v_uv.y);
        through = 0.52;
    }
    // Nylon lets much of the light through, in its own colour: the side in
    // the shade glows. Doubled cloth at the seams lets less through.
    float front = max(sun, 0.0);
    float back = max(-sun, 0.0) * through * (1.0 - 0.62 * thick);
    vec3 other = mix(u_ground_ambient, u_sky_ambient, 0.5 - 0.5 * n.y);
    vec3 dyed = base * (0.35 + 0.65 * base / max(max(base.r, max(base.g, base.b)), 1e-3));
    vec3 c = base * (u_sun_color * front * (1.0 - 0.35 * through) + sky * v_color.a);
    c += dyed * (u_sun_color * back + other * 0.45 * through * v_color.a);
    c *= 1.0 - 0.16 * thick;
    // A weak sheen where the sun grazes it.
    vec3 h = normalize(u_sun_dir - view_dir);
    c += u_sun_color * 0.020 * pow(max(dot(n, h), 0.0), 18.0) * step(0.0, sun);
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
