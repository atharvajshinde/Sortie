// Scenery shading. Mode 0: buildings (vertex colour with a procedural
// finish, warm key and cool fill like the terrain) and lamps. Mode 1: trees (alpha-tested atlas, wrapped
// foliage light, darker towards the ground). Mode 2: what is blended: ground
// shadows, marks and paint on the ground, and clear panes, faded by haze.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec4 v_color;
in vec2 v_uv;
in float v_finish;
out vec4 frag_color;

#ifdef TREES
// Only for trees. A sampler in the other programs would make the driver build
// them anew whenever something else is left bound to its unit.
uniform sampler2D u_trees;
in float v_sun;
#endif
#ifdef TOWN
in float v_sun;
#endif
uniform float u_mode;
// Things only drawn close up dissolve before this distance; 0 for the rest.
// Below zero the simple shapes that they replace dissolve the other way.
uniform float u_fade_end_m;
uniform vec3 u_base_rel_m; // middle of the first runway, camera-relative
uniform vec2 u_rwy_dir;    // its direction in x and z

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
float finish_surface(int f, inout vec3 albedo, vec2 uv, vec2 fw) {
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
    } else if (f == 11) {
        // Sandbags 0.5 m long in courses of 0.16 m, every other one shifted.
        float row = floor(uv.y / 0.16);
        vec2 bag = vec2(uv.x / 0.5 + 0.35 + 0.3 * cell_hash(vec2(row, 2.0)) + 0.5 * mod(row, 2.0), uv.y / 0.16);
        vec2 q = abs(fract(bag) - 0.5) * 2.0;
        float near = 1.0 - smoothstep(0.05, 0.2, max(fw.x, fw.y));
        // Filled bags bulge, so they meet in a thin dark line.
        float edge = smoothstep(0.72, 1.12, length(vec2(pow(q.x, 5.0), q.y * q.y * 0.9)));
        float light = 0.30 * (fract(bag.y) - 0.5);
        albedo *= mix(0.84, (1.0 + 0.24 * (cell_hash(floor(bag)) - 0.5) + light) * (1.0 - 0.55 * edge), near);
    } else if (f == 12) {
        // Wire baskets 1 m wide with cloth and earth behind the mesh.
        float frame = max(lines(uv.x + 0.02, 1.0, 0.05, fw.x), lines(uv.y + 0.02, 1.0, 0.05, fw.y));
        float mesh = max(lines(uv.x, 0.1, 0.008, fw.x), lines(uv.y, 0.1, 0.008, fw.y));
        vec2 c = fract(uv) - 0.5;
        albedo *= (1.08 - 0.5 * dot(c, c)) * (1.0 + 0.12 * (cell_hash(floor(uv)) - 0.5));
        albedo *= (1.0 - 0.45 * frame) * (1.0 - 0.35 * mesh);
    } else if (f == 15) {
        float slat = lines(uv.y, 0.09, 0.03, fw.y);
        albedo *= 1.05 - 0.55 * slat;
    } else if (f == 16) {
        // Canvas sags between its bows.
        float sag = 0.5 + 0.5 * cos(6.2832 * uv.x);
        albedo *= 0.88 + 0.16 * sag * (1.0 - smoothstep(0.3, 1.0, fw.x));
        albedo *= 1.0 - 0.18 * lines(uv.y + 0.02, 0.9, 0.03, fw.y);
    } else if (f == 17) {
        float d = uv.x + uv.y;
        float on = lines(d, 0.4, 0.2, max(fw.x, fw.y));
        albedo = mix(vec3(0.02), vec3(0.58, 0.38, 0.03), on);
    }
    return glass;
}

float dither() {
    return fract(52.9829 * fract(dot(gl_FragCoord.xy, vec2(0.06711, 0.00584))));
}

// Leaf-shaped scraps on a camouflage net: colour, and whether it is a hole.
bool net_hole(inout vec3 albedo, vec2 uv, float fw) {
    vec2 c = floor(uv / 0.22);
    vec2 q = uv / 0.22 - c - 0.5;
    float h = cell_hash(c);
    vec3 other = h > 0.66 ? albedo * vec3(1.25, 1.15, 0.95) : albedo * vec3(0.62, 0.68, 0.60);
    albedo = mix(albedo, other, step(0.33, h) * (1.0 - smoothstep(0.1, 0.5, fw)));
    float gap = length(q + 0.25 * vec2(h - 0.5, cell_hash(c + 9.0) - 0.5));
    float near = 1.0 - smoothstep(0.05, 0.16, fw);
    return near > 0.0 && gap * near > 0.40 + 0.12 * h;
}

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / max(dist, 1e-4);
    vec3 albedo = srgb_to_linear(v_color.rgb);
    vec2 uv_fw = max(fwidth(v_uv), vec2(1e-4));
    int f = int(v_finish + 0.5);
    bool indoor = f >= 64;
    f -= indoor ? 64 : 0;
    bool stand_in = f >= 32;
    f -= stand_in ? 32 : 0;
    if (u_fade_end_m > 0.0 || (u_fade_end_m < 0.0 && stand_in)) {
        float end = abs(u_fade_end_m);
        float gone = smoothstep(0.75 * end, end, dist);
        if ((dither() < gone) != stand_in) {
            discard;
        }
    }
    vec3 base_rel = v_rel_pos - u_base_rel_m;
    vec2 lp = vec2(dot(base_rel.xz, vec2(-u_rwy_dir.y, u_rwy_dir.x)), dot(base_rel.xz, u_rwy_dir));
    if (u_mode > 1.5) {
        float t = haze_transmittance(dist, view_dir.y * dist);
        if (f == 20) {
            // Contact shadow: soft towards the edges of its quad.
            vec2 soft = max(v_normal.xz, vec2(0.02));
            vec2 k = clamp((1.0 - abs(v_uv)) / soft, 0.0, 1.0);
            k *= k * (3.0 - 2.0 * k);
            frag_color = vec4(0.0, 0.0, 0.0, v_color.a * k.x * k.y * t);
        } else if (f == 21) {
            vec3 up = vec3(0.0, 1.0, 0.0);
            vec3 light = u_sun_color * 1.18 * max(u_sun_dir.y, 0.0) + u_sky_ambient * vec3(0.78, 0.86, 1.02)
                + lamp_light(v_rel_pos, up) + near_light(v_rel_pos, up) + base_light(lp, 0.0, up, u_rwy_dir);
            // Worn in places.
            float worn = 0.75 + 0.25 * cell_hash(floor(lp * 9.0));
            frag_color = vec4(encode_output(apply_aerial(albedo * light, view_dir, dist)).rgb, v_color.a * worn);
        } else if (f == 22) {
            vec3 pn = normalize(v_normal);
            float edge = pow(1.0 - clamp(abs(dot(view_dir, pn)), 0.0, 1.0), 5.0);
            vec3 r = reflect(view_dir, pn);
            vec3 c = u_sky_ambient * vec3(0.55, 0.72, 0.74) * (0.6 + 0.4 * clamp(r.y, 0.0, 1.0));
            frag_color = vec4(encode_output(apply_aerial(c, view_dir, dist)).rgb, min(v_color.a + 0.6 * edge
                // A room is not made out from afar: the glass shows the sky.
                + 0.55 * smoothstep(15.0, 60.0, dist), 1.0) * t);
        } else {
            frag_color = vec4(v_color.rgb, v_color.a * t);
        }
        return;
    }
    if (u_mode < 0.5 && f >= 7 && f <= 9) {
        // Lamps glow on their own.
        float r2 = dot(v_uv, v_uv);
        float facing = f >= 8 ? dot(normalize(v_normal), -view_dir) : 1.0;
        // Round when large enough to tell; whole when about a pixel.
        if ((r2 > 1.0 && max(uv_fw.x, uv_fw.y) < 0.35) || facing < 0.05) {
            discard;
        }
        if (f == 9) {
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
    if (u_mode < 0.5 && f > 0) {
        if (f == 13) {
            if (net_hole(albedo, v_uv, max(uv_fw.x, uv_fw.y))) {
                discard;
            }
        } else if (f == 14) {
            // Loops of wire every 0.3 m, leaning over each other.
            float a = 2.0 * v_uv.y - 1.0;
            float bow = sqrt(max(1.0 - a * a, 0.0)) * 0.16;
            float x = mod(v_uv.x, 0.3) - 0.15;
            float w = 0.012 + 0.5 * uv_fw.x;
            float wire = min(abs(abs(x) - bow), abs(abs(x) + bow - 0.3));
            float cover = min(0.024 / w, 1.0) * (1.0 - smoothstep(60.0, 130.0, dist));
            if (wire > w || cover < dither()) {
                discard;
            }
        } else if (f == 6) {
            // Chain link: diagonal wires and posts, gone in the distance.
            vec2 d = vec2(v_uv.x + v_uv.y, v_uv.x - v_uv.y);
            vec2 dw = max(fwidth(d), vec2(1e-4));
            float wire = max(lines(d.x, 0.14, 0.014, dw.x), lines(d.y, 0.14, 0.014, dw.y));
            float post = max(lines(v_uv.x, 3.25, 0.09, uv_fw.x), step(2.52, v_uv.y) * step(uv_fw.y, 0.2));
            // Ordered dither stands in for blending.
            float t = dither();
            // Too thin to see from afar, where the dither would only speckle.
            float near = 1.0 - smoothstep(110.0, 260.0, dist);
            if (max(wire * 0.9, post) * near <= t * 0.98 + 0.01) {
                discard;
            }
        } else {
            glass = finish_surface(f, albedo, v_uv, uv_fw);
        }
    }
    vec3 n = normalize(v_normal);
    vec3 key;
    float ao = 1.0;
#ifdef TREES
    vec4 t = texture(u_trees, v_uv);
    // Small pictures of a tree are mostly half-covered texels.
    if (t.a < mix(0.5, 0.22, smoothstep(150.0, 1500.0, dist))) {
        discard;
    }
    albedo *= t.rgb * 2.0;
    // A crown lets light through and scatters it: seen against the sun it
    // glows at the edge, seen from the sun it is evenly lit.
    float wrap = clamp((dot(n, u_sun_dir) + 0.45) / 1.45, 0.0, 1.0);
    float through = pow(max(dot(view_dir, u_sun_dir), 0.0), 3.0) * 0.35;
    key = u_sun_color * (wrap + through) * 0.95 * v_sun;
    ao = mix(0.55, 1.0, v_uv.y);
#else
    key = u_sun_color * 1.18 * max(dot(n, u_sun_dir), 0.0);
#ifdef TOWN
    key *= v_sun;
#endif
#endif
    vec3 sky_fill = u_sky_ambient * vec3(0.78, 0.86, 1.02);
    vec3 fill = mix(u_ground_ambient, sky_fill, 0.5 + 0.5 * n.y) * ao;
    vec3 light = key * ao + fill + base_light(lp, base_rel.y, n, u_rwy_dir);
    if (indoor) {
        // Daylight from the door and lamps under the roof, day and night.
        light = 0.45 * fill + vec3(0.30, 0.28, 0.24) * (0.80 + 0.40 * n.y);
    }
    vec3 c = albedo * (light + lamp_light(v_rel_pos, n) + near_light(v_rel_pos, n));
    if (f == 10) {
        c += albedo * 0.85 * night_share();
    }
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
        if (f == 3 && night_share() > 0.02) {
            // Some rooms have their lights on.
            float room = cell_hash(floor(v_uv / vec2(3.2, 3.6)) + floor(n.xz * 3.0));
            pane += step(0.62, room) * night_share() * vec3(0.42, 0.33, 0.20);
        }
        c = mix(c, pane, glass);
    }
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
