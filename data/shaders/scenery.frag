// Scenery shading. Mode 0: buildings (vertex colour with a procedural
// finish, warm key and cool fill like the terrain) and lamps. Mode 1: trees (alpha-tested atlas, wrapped
// foliage light, darker towards the ground). Mode 2: ground shadows of
// buildings (black) and marks on the ground (sRGB), faded by haze.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec4 v_color;
in vec2 v_uv;
in float v_finish;
out vec4 frag_color;

uniform sampler2D u_trees;
uniform float u_mode;
// Things only drawn close up dissolve before this distance; 0 for the rest.
uniform float u_fade_end_m;

// Coverage of repeating lines `w` wide every `period`, averaged over the
// pixel so they fade out with distance instead of shimmering.
float lines(float x, float period, float w, float fw) {
    float h = 0.5 * fw;
    vec2 e = vec2(x + h, x - h);
    vec2 k = floor(e / period);
    vec2 i = k * w + min(e - k * period, vec2(w));
    return clamp((i.x - i.y) / fw, 0.0, 1.0);
}

float cell_hash(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

// Wall and roof finishes in metres. Changes the colour; returns how much
// of the pixel is glass.
float finish_surface(inout vec3 albedo, vec2 uv, vec2 fw) {
    int f = int(v_finish + 0.5);
    float glass = 0.0;
    if (f == 1) {
        float rib = lines(uv.x, 0.75, 0.22, fw.x);
        albedo *= 1.06 - 0.24 * rib;
        albedo *= 1.0 - 0.16 * lines(uv.y, 6.0, 0.10, fw.y);
    } else if (f == 2) {
        float joint = max(lines(uv.x, 4.0, 0.08, fw.x), lines(uv.y, 3.0, 0.08, fw.y));
        float tone = cell_hash(floor(uv / vec2(4.0, 3.0))) - 0.5;
        albedo *= (1.0 + 0.10 * tone) * (1.0 - 0.35 * joint);
        // Rain streaks.
        float streak = cell_hash(vec2(floor(uv.x / 0.35), 3.0));
        albedo *= 1.0 - 0.10 * smoothstep(0.6, 1.0, streak) * (1.0 - smoothstep(0.2, 1.5, fw.x));
    } else if (f == 3) {
        // Storeys of 3.6 m, windows 1.7 m wide every 3.2 m.
        float above = step(0.0, uv.y);
        float wx = lines(uv.x - 0.75, 3.2, 1.7, fw.x);
        float wy = lines(uv.y - 1.05, 3.6, 1.45, fw.y);
        glass = wx * wy * above;
        float frame = lines(uv.x - 0.67, 3.2, 1.86, fw.x) * lines(uv.y - 0.97, 3.6, 1.61, fw.y) * above;
        albedo = mix(albedo, albedo * 0.62, frame);
        albedo *= 1.0 - 0.18 * lines(uv.y, 3.6, 0.16, fw.y);
        albedo *= mix(0.80, 1.0, smoothstep(0.0, 0.7, uv.y));
    } else if (f == 4) {
        glass = 1.0 - max(lines(uv.x, 1.0, 0.07, fw.x), lines(uv.y, 2.75, 0.10, fw.y));
    } else if (f == 5) {
        float leaf = lines(uv.x, 5.0, 0.16, fw.x);
        float rail = lines(uv.y, 1.5, 0.12, fw.y);
        albedo *= (1.0 - 0.55 * leaf) * (1.0 - 0.22 * rail);
        albedo *= 1.0 + 0.10 * (cell_hash(vec2(floor(uv.x / 5.0), 1.0)) - 0.5);
        // Yellow and black kick strip.
        float strip = step(0.0, uv.y) * step(uv.y, 0.5) * (1.0 - smoothstep(0.1, 0.6, fw.y));
        vec3 warn = mix(vec3(0.02), vec3(0.55, 0.36, 0.03), step(0.5, fract((uv.x + uv.y) / 0.9)));
        albedo = mix(albedo, warn, 0.7 * strip);
    }
    return glass;
}

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / max(dist, 1e-4);
    if (u_fade_end_m > 0.0) {
        float gone = smoothstep(0.75 * u_fade_end_m, u_fade_end_m, dist);
        if (fract(52.9829 * fract(dot(gl_FragCoord.xy, vec2(0.06711, 0.00584)))) < gone) {
            discard;
        }
    }
    if (u_mode > 1.5) {
        float t = haze_transmittance(dist, view_dir.y * dist);
        frag_color = vec4(v_color.rgb, v_color.a * t);
        return;
    }
    vec3 albedo = srgb_to_linear(v_color.rgb);
    vec2 uv_fw = max(fwidth(v_uv), vec2(1e-4));
    if (u_mode < 0.5 && v_finish > 6.5) {
        // Lamps glow on their own.
        float r2 = dot(v_uv, v_uv);
        float facing = v_finish > 7.5 ? dot(normalize(v_normal), -view_dir) : 1.0;
        // Round when large enough to tell; whole when about a pixel.
        if ((r2 > 1.0 && max(uv_fw.x, uv_fw.y) < 0.35) || facing < 0.05) {
            discard;
        }
        if (v_finish > 8.5) {
            // Glide slope: white seen from above the unit's angle, else red.
            float angle = degrees(asin(clamp(-view_dir.y, -1.0, 1.0)));
            float set = v_color.a * 255.0 / 50.0;
            albedo = mix(vec3(1.0, 0.02, 0.01), vec3(1.0, 0.93, 0.75), smoothstep(set - 0.03, set + 0.03, angle));
        }
        vec3 glow = albedo * (1.6 - 0.9 * min(r2, 1.0));
        frag_color = encode_output(apply_aerial(glow, view_dir, dist));
        return;
    }
    float glass = 0.0;
    if (u_mode < 0.5 && v_finish > 0.5) {
        if (v_finish > 5.5) {
            // Chain link: diagonal wires and posts, gone in the distance.
            vec2 d = vec2(v_uv.x + v_uv.y, v_uv.x - v_uv.y);
            vec2 dw = max(fwidth(d), vec2(1e-4));
            float wire = max(lines(d.x, 0.14, 0.014, dw.x), lines(d.y, 0.14, 0.014, dw.y));
            float post = max(lines(v_uv.x, 3.25, 0.09, uv_fw.x), step(2.52, v_uv.y) * step(uv_fw.y, 0.2));
            // Ordered dither stands in for blending.
            float t = fract(52.9829 * fract(dot(gl_FragCoord.xy, vec2(0.06711, 0.00584))));
            // Too thin to see from afar, where the dither would only speckle.
            float near = 1.0 - smoothstep(110.0, 260.0, dist);
            if (max(wire * 0.9, post) * near <= t * 0.98 + 0.01) {
                discard;
            }
        } else {
            glass = finish_surface(albedo, v_uv, uv_fw);
        }
    }
    vec3 n = normalize(v_normal);
    vec3 key;
    float ao = 1.0;
    if (u_mode > 0.5) {
        vec4 t = texture(u_trees, v_uv);
        if (t.a < 0.5) {
            discard;
        }
        albedo *= t.rgb * 2.0;
        // Both faces of a card are lit as if facing the sun a little, and
        // crowns darken towards the trunk.
        if (!gl_FrontFacing) {
            n = -n;
        }
        float wrap = clamp((dot(n, u_sun_dir) + 0.6) / 1.6, 0.0, 1.0);
        key = u_sun_color * wrap * 0.85;
        ao = mix(0.55, 1.0, v_uv.y);
    } else {
        key = u_sun_color * 1.18 * max(dot(n, u_sun_dir), 0.0);
    }
    vec3 sky_fill = u_sky_ambient * vec3(0.78, 0.86, 1.02);
    vec3 fill = mix(u_ground_ambient, sky_fill, 0.5 + 0.5 * n.y) * ao;
    vec3 c = albedo * (key * ao + fill + lamp_light(v_rel_pos, n));
    if (u_mode < 0.5) {
        // What is not opaque glows by that much instead: marshalling wands.
        c += albedo * (1.0 - v_color.a);
    }
    if (glass > 0.0) {
        // Dark glazing with the sky in it and a sun glint.
        vec3 r = reflect(view_dir, n);
        float fres = 0.08 + 0.92 * pow(1.0 - clamp(abs(dot(view_dir, n)), 0.0, 1.0), 5.0);
        vec3 pane = vec3(0.012, 0.018, 0.022) * (key + fill)
            + u_sky_ambient * (0.35 + 0.65 * clamp(r.y + 0.2, 0.0, 1.0)) * (0.25 + 0.75 * fres)
            + u_sun_color * pow(max(dot(r, u_sun_dir), 0.0), 180.0) * 1.5;
        c = mix(c, pane, glass);
    }
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
