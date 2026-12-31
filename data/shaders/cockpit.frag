// 3D cockpit fragment shader (Medium/High): lite-PBR with a tangent-space
// normal map, baked sky access, a sun shadow map, self-lit displays and glass.
// Uses common.frag + atmosphere.frag. No haze: everything is within 2 m.

#if SORTIE_GLES
precision highp sampler2DShadow;
#endif

in vec3 v_rel_pos;
in vec3 v_normal;
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_base_tex;
uniform sampler2D u_orm_tex;
uniform sampler2D u_normal_tex;
uniform samplerCube u_sky_cube;
uniform sampler2DShadow u_shadow_tex;

uniform vec4 u_base_color_factor;
uniform float u_has_base_tex;
uniform float u_has_orm_tex;
uniform float u_has_normal_tex;
uniform float u_metallic_factor;
uniform float u_roughness_factor;
uniform float u_mode;            // 0 = lit surface, 1 = self-lit display, 2 = glass
uniform mat4 u_shadow_matrix;    // camera-relative metres to shadow texture space
uniform float u_shadow_texel;    // 1 / shadow map size
uniform vec3 u_cockpit_up;       // aircraft up axis in world space
uniform vec3 u_marks;            // glow of the marks on panel, consoles and keys; 0 by day
uniform vec4 u_key_pad;          // the keys: middle and half size on the panel, metres
uniform vec3 u_flood;            // floodlight on panel and consoles, lamp on the lap

uniform mat3 u_to_cockpit;       // world axes to cockpit axes (+X left, +Y up, +Z forward)
uniform vec3 u_head;             // the eye's offset from the design eye point

// Canopy glass only (cockpit_glass.rs).
uniform float u_canopy;          // 1 = canopy bubble, 0 = any other pane
uniform mat4 u_pane;             // camera-relative metres to the canopy's own space
uniform vec3 u_probe_eye;        // where u_probe_tex was taken from, relative to that point
uniform vec2 u_probe_span;       // its half extents one metre below
uniform sampler2D u_probe_tex;   // the cockpit from above; alpha 0 = no cockpit there
uniform sampler2D u_wear_tex;    // rg scratch direction, b scratch strength, a dust

const float PI = 3.14159265;

// Tangent frame from screen-space derivatives, so the vertex format needs no
// tangents. glTF V runs down the image, normal-map Y runs up, hence `-b`.
vec3 mapped_normal(vec3 n) {
    vec3 dp1 = dFdx(v_rel_pos);
    vec3 dp2 = dFdy(v_rel_pos);
    vec2 duv1 = dFdx(v_uv);
    vec2 duv2 = dFdy(v_uv);
    vec3 p2 = cross(dp2, n);
    vec3 p1 = cross(n, dp1);
    vec3 t = p2 * duv1.x + p1 * duv2.x;
    vec3 b = p2 * duv1.y + p1 * duv2.y;
    float m = max(dot(t, t), dot(b, b));
    if (m <= 0.0) {
        return n;
    }
    float s = inversesqrt(m);
    vec3 q = texture(u_normal_tex, v_uv).xyz * (255.0 / 127.5) - (128.0 / 127.5);
    return normalize(t * (s * q.x) - b * (s * q.y) + n * q.z);
}

// 3x3 percentage-closer filter over hardware bilinear comparisons.
float sun_visibility(vec3 geo_n) {
    vec3 p = (u_shadow_matrix * vec4(v_rel_pos + geo_n * 0.0025, 1.0)).xyz;
    if (any(lessThan(p, vec3(0.0))) || any(greaterThan(p, vec3(1.0)))) {
        return 1.0;
    }
    float sum = 0.0;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            vec2 o = vec2(float(x), float(y)) * u_shadow_texel * 1.25;
            sum += texture(u_shadow_tex, vec3(p.xy + o, p.z));
        }
    }
    return sum / 9.0;
}

float distribution_ggx(float n_dot_h, float roughness) {
    float a = max(roughness * roughness, 0.02);
    float a2 = a * a;
    float d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 1e-5);
}

vec3 fresnel_schlick(float cos_theta, vec3 f0) {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

// Reflected light from inside the cockpit along `r`: rgb, and how much of the
// ray meets the cockpit. Everything down there counts as lying on one level,
// halfway between the glare shield and the consoles.
vec4 cockpit_seen(vec3 r) {
    vec3 rl = u_to_cockpit * r;
    float down = max(-rl.y, 0.02);
    vec3 from = u_to_cockpit * v_rel_pos + u_head;
    vec3 hit = from + rl * (max(from.y + 0.32, 0.0) / down);
    vec3 q = hit - u_probe_eye;
    vec2 ndc = vec2(-q.x, q.z) / (max(-q.y, 0.05) * u_probe_span);
    // Four samples a few texels apart: a curved pane reflects softly.
    vec2 uv = ndc * 0.5 + 0.5;
    vec2 texel = 1.0 / vec2(textureSize(u_probe_tex, 0));
    vec2 o = vec2(2.6, 1.0) * texel;
    vec2 p = vec2(-1.0, 2.6) * texel;
    vec4 c = 0.25 * (textureLod(u_probe_tex, uv + o, 0.0) + textureLod(u_probe_tex, uv - o, 0.0)
                     + textureLod(u_probe_tex, uv + p, 0.0) + textureLod(u_probe_tex, uv - p, 0.0));
    vec2 inside = smoothstep(vec2(1.0), vec2(0.9), abs(ndc));
    // Squaring is close enough to decoding sRGB for a faint reflection.
    return vec4(c.rgb * c.rgb, c.a * inside.x * inside.y * smoothstep(0.02, 0.15, -rl.y));
}

const float WEAR_TILE_M = 0.55;

// Wear and edge of the canopy: light it adds (rgb) and how much of the view it
// covers (a). `sun_off` is the angle between the view and the sun.
vec4 canopy_wear(vec3 n, vec3 view_dir, float sun_off) {
    // The canopy's own space: +X across, +Y up from the sill, -Z forward.
    vec3 p = (u_pane * vec4(v_rel_pos, 1.0)).xyz;
    vec3 ln = normalize(mat3(u_pane) * n);
    ln = dot(ln.xy, p.xy) < 0.0 ? -ln : ln;
    vec2 uv = vec2(atan(p.x, p.y + 0.05) * 0.42, p.z) / WEAR_TILE_M;
    vec4 wear = texture(u_wear_tex, uv);
    // The same dust spots eight times larger make uneven smears.
    float smear = textureLod(u_wear_tex, uv * 0.13 + 0.37, 4.0).a;

    // A scratch throws light sideways, so it shows where it runs across the
    // direction to the sun. All together they draw rings around it.
    vec3 along = normalize(vec3(0.0, 0.0, 1.0) - ln * ln.z);
    vec3 across = cross(ln, along);
    vec3 to_sun = mat3(u_pane) * (u_sun_dir - view_dir);
    vec2 o = normalize(vec2(dot(to_sun, across), dot(to_sun, along)) + 1e-5);
    vec2 o2 = vec2(o.x * o.x - o.y * o.y, 2.0 * o.x * o.y);
    vec2 dir = (wear.rg * 255.0 - 128.0) / 127.0;  // 128 is exactly "no scratch"
    float lit = max(-dot(dir, o2) - 0.8 * wear.b, 0.0) * 5.0;
    float sun_level = min(max(u_sun_color.r, u_sun_color.b), 1.5);
    float scratch = lit * (0.75 * exp(-sun_off * 6.0) + 0.11) * sun_level;

    // Dust glows towards the sun and is a faint grey speck elsewhere.
    float near_sun = exp(-sun_off * 4.0);
    float dust = wear.a * (0.17 + 0.35 * near_sun);
    float veil = (0.04 + 0.30 * smear) * exp(-sun_off * 3.0) * sun_level;
    vec3 soft = u_sky_ambient * 0.35 + u_sun_color * (0.10 + 0.8 * near_sun);

    vec4 sum = vec4(u_sun_color * (scratch + veil) + soft * dust, scratch + veil + dust);

    // Sealant where the bubble meets the frame, and the bright line of light
    // caught by the cut edge above it. The sill drops towards the nose.
    float above = p.y - 0.024 + 0.022 * clamp(-p.z - 0.82, 0.0, 1.0);
    float bright = exp(-abs(above - 0.0205) * 450.0) * 0.40;
    sum += vec4(u_sky_ambient * 1.3 + u_sun_color * 0.15, 1.0) * bright;
    // The bubble thickens towards its frame and takes on its smoke tint.
    float thick = 0.16 * exp(-max(above, 0.0) * 14.0);
    sum += vec4(vec3(0.30, 0.27, 0.20) * u_sky_ambient, 1.0) * thick;
    float seal = 1.0 - smoothstep(0.015, 0.018, above);
    return mix(sum, vec4(vec3(0.02) * u_sky_ambient, 1.0), seal);
}

// Thin coated pane: a faint tint plus a Fresnel reflection, doubled because the
// inner and outer faces both reflect. Rays that bounce down into the tub meet
// the sunlit glare shield and panels instead of sky.
vec4 shade_glass(vec3 n, vec3 view_dir) {
    n = dot(n, view_dir) > 0.0 ? -n : n;
    float f = 0.04 + 0.96 * pow(1.0 - clamp(dot(n, -view_dir), 0.0, 1.0), 5.0);
    vec3 r = reflect(view_dir, n);
    float open_sky = smoothstep(-0.30, 0.25, dot(r, u_cockpit_up));
    vec3 inside = u_sky_ambient * 0.10 + u_sun_color * 0.05 * max(dot(u_cockpit_up, u_sun_dir), 0.0);
    vec3 seen = mix(inside, texture(u_sky_cube, r).rgb, open_sky);
    float glint = pow(max(dot(r, u_sun_dir), 0.0), 500.0) * open_sky;
    float tint = u_base_color_factor.a;
    float reflect_a = clamp(2.0 * f / (1.0 + f), 0.0, 0.7);
    vec4 wear;
    if (u_canopy > 0.5) {
        vec4 cockpit = cockpit_seen(r);
        seen = mix(seen, cockpit.rgb, cockpit.a);
        // The metal film in the F-16 bubble reflects more than bare acrylic
        // (by eye, not from a measurement).
        reflect_a = min(reflect_a * 1.7, 0.7);
        wear = canopy_wear(n, view_dir, length(u_sun_dir - view_dir));
    } else {
        // Light scattered by fine scratches when looking towards the sun.
        float veil = 0.05 * pow(max(dot(view_dir, u_sun_dir), 0.0), 24.0);
        wear = vec4(u_sun_color * veil, veil);
    }
    float a = clamp(tint + reflect_a + wear.a, 0.0, 0.95);
    vec3 c = (u_base_color_factor.rgb * u_sky_ambient * tint + seen * reflect_a + wear.rgb + u_sun_color * glint) / max(a, 1e-3);
    return vec4(encode_output(c).rgb, a);
}

void main() {
    vec4 texel = u_has_base_tex > 0.5 ? texture(u_base_tex, v_uv) : vec4(1.0);
    vec3 geo_n = normalize(v_normal);
    vec3 view_dir = normalize(v_rel_pos);
    vec3 to_eye = -view_dir;

    if (u_mode > 1.5) {
        frag_color = shade_glass(geo_n, view_dir);
        return;
    }
    if (u_mode > 0.5) {
        // Display behind a cover glass that picks up a little sky.
        vec3 r = reflect(view_dir, geo_n);
        float open_sky = smoothstep(0.0, 0.5, dot(r, u_cockpit_up));
        vec3 sheen = texture(u_sky_cube, r).rgb * 0.03 * open_sky;
        frag_color = encode_output(texel.rgb * u_base_color_factor.rgb * 0.92 + sheen);
        // Tells post.frag to leave the small letters as sharp as they are.
        frag_color.a = 0.0;
        return;
    }

    vec3 n = u_has_normal_tex > 0.5 ? mapped_normal(geo_n) : geo_n;
    vec3 orm = u_has_orm_tex > 0.5 ? texture(u_orm_tex, v_uv).rgb
                                   : vec3(1.0, u_roughness_factor, u_metallic_factor);
    float ao = orm.r;
    float roughness = clamp(orm.g, 0.12, 1.0);
    float metallic = orm.b;
    vec3 base = texel.rgb * u_base_color_factor.rgb;

    vec3 f0 = mix(vec3(0.04), base, metallic);
    float n_dot_v = max(dot(n, to_eye), 0.001);
    float n_dot_l = dot(geo_n, u_sun_dir) > 0.0 ? max(dot(n, u_sun_dir), 0.0) : 0.0;
    float sun = n_dot_l > 0.0 ? sun_visibility(geo_n) : 0.0;

    vec3 h = normalize(u_sun_dir + to_eye);
    vec3 fres = fresnel_schlick(max(dot(to_eye, h), 0.0), f0);
    float geom = 1.0 / max(4.0 * max(n_dot_v, 0.2) * max(n_dot_l, 0.2), 0.16);
    vec3 spec = distribution_ggx(max(dot(n, h), 0.0), roughness) * fres * geom * n_dot_l * u_sun_color;
    spec = min(spec, vec3(1.8)) * sun;

    vec3 k_d = (1.0 - fres) * (1.0 - metallic);
    vec3 diffuse = k_d * base * n_dot_l * u_sun_color * sun;

    // Sky light, reduced by the baked share of sky each point can see. The
    // floor term is light bounced around inside the tub.
    float up = 0.5 + 0.5 * dot(n, u_cockpit_up);
    // Light that has already bounced off grey panels and sunlit skin is far less
    // blue than the open sky, more so the deeper it gets.
    float level = dot(u_sky_ambient, vec3(0.30, 0.55, 0.15));
    vec3 fill = mix(level * vec3(1.06, 1.0, 0.93), u_sky_ambient, 0.45 * ao);
    vec3 hemi = fill * mix(0.65, 1.35, up);
    vec3 ambient = base * (1.0 - metallic * 0.6) * (hemi * ao + fill * 0.16);

    vec3 r = reflect(view_dir, n);
    float gloss = (1.0 - roughness) * (1.0 - roughness);
    float open_sky = smoothstep(-0.15, 0.45, dot(r, u_cockpit_up)) * ao;
    vec3 env = texture(u_sky_cube, r).rgb * fresnel_schlick(n_dot_v, f0) * (0.20 + 0.90 * gloss) * open_sky;

    // From the design eye point. The instrument panel stands ahead of the
    // consoles.
    vec3 at = u_to_cockpit * v_rel_pos + u_head;
    float front = smoothstep(0.38, 0.48, at.z);
    float marks = mix(u_marks.y, u_marks.x, front);
    if (all(lessThan(abs(at.xy - u_key_pad.xy), u_key_pad.zw))) {
        marks = mix(marks, u_marks.z, front);
    }
    vec3 glow = panel_glow(base, vec2(0.18, 0.42), marks * (1.0 - smoothstep(0.1, 0.4, metallic)));
    if (u_flood.x + u_flood.y + u_flood.z > 0.0) {
        // Lamps under the canopy rail and the glare shield, and one that hangs
        // over the lap.
        vec3 lap = at - vec3(0.0, -0.62, 0.30);
        float papers = exp(-dot(lap, lap) * 30.0);
        float level = mix(u_flood.y, u_flood.x, front) * (0.35 + 0.65 * up) * ao;
        glow += (1.0 - 0.6 * metallic) * base
            * (vec3(0.72, 1.0, 0.80) * level + vec3(1.0, 0.92, 0.78) * (u_flood.z * 3.0 * papers * up));
    }
    vec3 lamps = vec3(0.0);
    if (u_near.x > 0.5) {
        // Deep in the tub the frame and the panels are in the way. The rim is
        // almost black, so it takes 2.2 times the light to be seen at all.
        float open = 2.2 * smoothstep(0.25, 0.85, ao);
        lamps = open * ((1.0 - 0.7 * metallic) * base * near_light(v_rel_pos, n)
            + f0 * near_shine(v_rel_pos, n, to_eye, roughness));
    }
    frag_color = encode_output(diffuse + ambient + spec + env + glow + lamps);
}
