// Textured aircraft / 3D cockpit fragment shader (Medium/High lite-PBR path).
// Uses common.frag + atmosphere.frag for identical lighting, aerial haze,
// highlight roll-off, sRGB encode and dither across the entire frame.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_base_tex;
uniform sampler2D u_orm_tex;
uniform samplerCube u_sky_cube;

uniform vec4 u_base_color_factor;
uniform float u_has_base_tex;
uniform float u_has_orm_tex;
uniform float u_metallic_factor;
uniform float u_roughness_factor;
// 1 with the picture of a livery, whose alpha is 1 - metal.
uniform float u_livery;
uniform float u_env_strength;
uniform float u_two_sided;
uniform float u_emissive_mode; // 0 = lit PBR, 1 = self-lit avionics display
uniform vec3 u_emissive_tint;

const float PI = 3.14159265;
const float BELLY_FILL = 2.2;  // stronger than on Potato, which has no baked occlusion

// Variants (High tier): SHADOW is the jet's own shadow and the High light
// balance; SKIN adds a procedural skin of panels, fasteners and grime laid
// out in metres on the airframe; NORMAL_MAP takes that detail from a texture.
#ifdef SHADOW
#if SORTIE_GLES
precision mediump sampler2DShadow;
#endif
uniform sampler2DShadow u_shadow_tex;
uniform mat4 u_shadow_matrix;  // camera-relative metres to shadow texture space
uniform float u_shadow_on;     // 1 when the map was drawn for this aircraft
#endif

#ifdef NORMAL_MAP
uniform sampler2D u_normal_tex;

// Tangent frame from screen-space derivatives, as in cockpit.frag.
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
#endif

#ifdef SKIN
in vec3 v_body;
in vec3 v_body_normal;
uniform vec4 u_glass_uv;       // atlas rectangle of the canopy, min then max
uniform vec4 u_nozzle_uv;      // atlas rectangle of the exhaust petals

float in_rect(vec2 p, vec4 r) {
    vec2 s = step(r.xy, p) * step(p, r.zw);
    return s.x * s.y;
}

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

#endif

#ifdef SHADOW
float self_shadow(vec3 n) {
    if (u_shadow_on < 0.5) {
        return 1.0;
    }
    vec3 p = (u_shadow_matrix * vec4(v_rel_pos + n * 0.035, 1.0)).xyz;
    if (any(lessThan(p, vec3(0.0))) || any(greaterThan(p, vec3(1.0)))) {
        return 1.0;
    }
    float sum = 0.0;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            sum += texture(u_shadow_tex, vec3(p.xy + vec2(float(x), float(y)) * (1.2 / 2048.0), p.z));
        }
    }
    return sum / 9.0;
}
#endif

#ifdef SKIN
// x: seam darkness, y: fasteners, z: tone of this panel -1..1, w: grime.
// `px` is the size of a pixel on the surface in metres.
vec4 panels(vec2 q, float px) {
    // q.y runs along the airframe. Frames sit at uneven stations, and each
    // bay is split across at its own spacing.
    const float BAY = 0.92;
    float row = floor(q.y / BAY);
    float lo = (row + 0.30 * hash1(vec2(row, 7.0))) * BAY;
    if (q.y < lo) {
        row -= 1.0;
        lo = (row + 0.30 * hash1(vec2(row, 7.0))) * BAY;
    }
    float hi = (row + 1.0 + 0.30 * hash1(vec2(row + 1.0, 7.0))) * BAY;
    float across = mix(0.42, 0.95, hash1(vec2(row, 3.0)));
    float shifted = q.x / across + hash1(vec2(row, 5.0));
    float col = floor(shifted);
    float dx = (0.5 - abs(shifted - col - 0.5)) * across;
    float dz = min(q.y - lo, hi - q.y);
    float d = min(dx, dz);

    const float GAP = 0.006;
    float seam = clamp((GAP + 0.5 * px - d) / px, 0.0, 1.0) * min(1.0, 2.0 * GAP / px + 0.12);
    float along = dx < dz ? q.y : q.x;
    vec2 rivet = vec2(d - 0.032, (fract(along / 0.055) - 0.5) * 0.055);
    float fastener = (1.0 - smoothstep(0.005, 0.005 + px, length(rivet))) * (1.0 - smoothstep(0.006, 0.02, px));
    float tone = hash1(vec2(col, row) + 11.0) * 2.0 - 1.0;
    // Dirt gathers at the seams and is blown aft in streaks.
    float streak = value_noise(vec2(q.x * 9.0, q.y * 0.9));
    float grime = (1.0 - smoothstep(0.0, 0.10, d)) * 0.5 * value_noise(q * 5.0)
        + smoothstep(0.55, 0.95, streak) * 0.32;
    return vec4(seam, fastener, tone, grime);
}
#endif

float distribution_ggx(float n_dot_h, float roughness) {
    float a = max(roughness * roughness, 0.04);
    float a2 = a * a;
    float d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / max(PI * d * d, 1e-5);
}

vec3 fresnel_schlick(float cos_theta, vec3 f0) {
    return f0 + (1.0 - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

void main() {
    vec4 texel = u_has_base_tex > 0.5 ? texture(u_base_tex, v_uv) : vec4(1.0);
    vec4 base = texel * u_base_color_factor;

    // Self-lit glass-cockpit display quads (MFD, RWR, DED).
    if (u_emissive_mode > 0.5) {
        vec3 disp = texel.rgb * u_emissive_tint;
        frag_color = encode_output(disp);
        return;
    }

    float dist = max(length(v_rel_pos), 1e-4);
    vec3 view_dir = v_rel_pos / dist;
    vec3 to_eye = -view_dir;

    vec3 n = normalize(v_normal);
#ifdef HINGED
    // Back faces only show through hairline cracks; light them as the skin
    // around the crack. A smooth normal leaning away at the rim stays put.
    n = gl_FrontFacing ? n : -n;
#else
    if (u_two_sided > 0.5 && dot(n, to_eye) < 0.0) {
        n = -n;
    }
#endif

    float ao = 1.0;
    float roughness = clamp(u_roughness_factor, 0.08, 1.0);
    float metallic = clamp(u_metallic_factor, 0.0, 1.0);
    if (u_has_orm_tex > 0.5) {
        vec3 orm = texture(u_orm_tex, v_uv).rgb;
#ifdef HINGED
        ao = clamp(orm.r, 0.10, 1.0);
#else
        ao = clamp(orm.r, 0.35, 1.0);
#endif
        roughness = clamp(orm.g * u_roughness_factor, 0.08, 1.0);
        metallic = clamp(orm.b, 0.0, 1.0);
        if (u_livery > 0.5) {
            metallic = max(metallic, 1.0 - texel.a);
            base.a = u_base_color_factor.a;
        }
    }

    float sun_in = 1.0;
    float key_gain = 1.0;
    float fill_gain = 1.0;
    float glass = 0.0;
#ifdef SHADOW
    sun_in = self_shadow(n);
    key_gain = 1.28;
    fill_gain = 0.74;
#endif
#ifdef NORMAL_MAP
    // A surface turned from the sun stays dark whatever its detail says.
    sun_in *= step(0.0, dot(n, u_sun_dir));
    n = mapped_normal(n);
#endif
#ifdef SKIN
    glass = in_rect(v_uv, u_glass_uv);
    float petals = in_rect(v_uv, u_nozzle_uv);
    vec3 bn = abs(normalize(v_body_normal));
    float px = max(length(fwidth(v_body)) * 0.55, 1e-4);
    vec2 q = bn.y > 0.62 ? v_body.xz : v_body.yz + vec2(17.0, 0.0);
    vec4 skin = panels(q, px);
    if (glass > 0.5) {
        // Smoked, gold-tinted polycarbonate with a dark cockpit behind.
        base.rgb = vec3(0.020, 0.017, 0.012);
        roughness = 0.08;
        metallic = 0.0;
        ao = 1.0;
    } else if (petals > 0.5) {
        // Heat-stained titanium petals; the atlas supplies their gaps.
        float gap = clamp(dot(base.rgb, vec3(0.333)) * 1.25, 0.0, 1.0);
        float stain = value_noise(v_body.xz * vec2(14.0, 3.0));
        vec3 metal = mix(vec3(0.150, 0.132, 0.118), vec3(0.105, 0.108, 0.130), stain);
        base.rgb = metal * mix(0.25, 1.0, gap * gap);
        roughness = mix(0.30, 0.46, stain);
        metallic = 0.85;
    } else {
        float blotch = value_noise(q * 1.3) * 0.6 + value_noise(q * 4.1) * 0.4 - 0.5;
        base.rgb *= 1.12;
        base.rgb *= 1.0 + 0.10 * skin.z + 0.20 * blotch;
        base.rgb *= 1.0 - 0.30 * skin.w;
        base.rgb *= 1.0 - 0.52 * skin.x;
        base.rgb *= 1.0 - 0.25 * skin.y;
        roughness = clamp(roughness + 0.10 * skin.z + 0.18 * skin.w, 0.22, 1.0);
        ao *= 1.0 - 0.5 * skin.x;
    }
#endif

    // Dielectric F0 = 0.04; conductors tint specular by albedo.
    vec3 f0 = mix(vec3(0.04), base.rgb, metallic);
    float n_dot_v = max(dot(n, to_eye), 0.001);
    float n_dot_l = max(dot(n, u_sun_dir), 0.0);

    // Direct warm sun key + lite-PBR GGX specular lobe.
    vec3 h = normalize(u_sun_dir + to_eye);
    float n_dot_h = max(dot(n, h), 0.0);
    float v_dot_h = max(dot(to_eye, h), 0.0);
    float ndf = distribution_ggx(n_dot_h, roughness);
    vec3 fres = fresnel_schlick(v_dot_h, f0);
    // Cheap constant-approx geometry term tuned for aircraft finishes.
    float geom = 1.0 / max(4.0 * max(n_dot_v, 0.2) * max(n_dot_l, 0.2), 0.16);
    vec3 spec = ndf * fres * geom * 0.28 * n_dot_l * u_sun_color * sun_in;
    // Clamp ultra-sharp sun glint energy so roll-off stays photographic.
    spec = min(spec, vec3(1.6));

    vec3 k_d = (vec3(1.0) - fres) * (1.0 - metallic);
    vec3 direct_diff = k_d * base.rgb * n_dot_l * u_sun_color * (sun_in * key_gain);

    // Cool sky above, warm ground bounce below (matches terrain & lit pass).
    vec3 hemi = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y);
#ifdef HINGED
    // Sunlit ground lights a jet from below more than the shared fill gives.
    hemi *= 1.0 + BELLY_FILL * max(-n.y, 0.0);
#endif
#ifdef SHADOW
    // Neutral grey paint should not read as navy under a clear blue sky.
    hemi = mix(hemi, vec3(dot(hemi, vec3(0.2126, 0.7152, 0.0722))), 0.5);
#endif
    // Slight lifted ambient so low-vis dark tactical grey reads crisply.
    vec3 ambient = k_d * base.rgb * hemi * ao * (1.18 * fill_gain);

    // Sky-cube environment reflection (strongest on metallic nozzle & canopy).
    vec3 env = vec3(0.0);
    if (u_env_strength > 0.001) {
        vec3 refl = reflect(view_dir, n);
        // Sample bright horizon/zenith sky cube with Fresnel + smoothness weighting.
        vec3 env_col = texture(u_sky_cube, refl).rgb;
#ifdef HINGED
        // The cube is mirror-sharp; paint blurs the dark ground straight
        // below into the ground around it.
        env_col = mix(env_col, texture(u_sky_cube, vec3(0.6, -0.5, 0.6)).rgb,
                      smoothstep(0.3, 0.7, -refl.y) * min(roughness * 2.0, 1.0));
#endif
        vec3 f_env = fresnel_schlick(n_dot_v, f0);
        float smooth_w = (1.0 - roughness) * (1.0 - roughness);
        // Slight boost for glossy canopies/metal so reflections read clearly.
        env = env_col * f_env * (0.25 + 1.15 * smooth_w) * u_env_strength * ao * (1.0 + 1.2 * glass);
        // Subtle metallic bounce fill so titanium petals never crush black.
        ambient += base.rgb * hemi * metallic * 0.45 * ao;
    }

    vec3 c = direct_diff + ambient + spec + env + u_emissive_tint * base.rgb;
    if (u_eclipse.z > 0.0) {
        // Against a sky that goes dark, dark paint would lose its shape: what
        // is left of the sun draws a thin cold line along the edges it grazes.
        float graze = pow(1.0 - n_dot_v, 4.0) * smoothstep(-0.15, 0.45, dot(n, u_sun_dir));
        float sun = dot(u_sun_color, vec3(0.2126, 0.7152, 0.0722));
        c += vec3(0.86, 0.97, 1.14) * (graze * sun * sun_in * ao * smoothstep(0.0, 0.4, u_eclipse.z));
    }
    if (u_near.x > 0.5 || u_beam_shape.x > 0.0) {
        // Seams and wells stay darker than the open skin.
        float open = mix(0.45, 1.0, ao);
        c += (1.0 - 0.7 * metallic) * base.rgb * open * (near_light(v_rel_pos, n) + lamp_light(v_rel_pos, n));
        c += f0 * open * near_shine(v_rel_pos, n, to_eye, roughness);
    }
    vec3 hazed = apply_aerial(c, view_dir, dist);
    vec3 out_srgb = encode_output(hazed).rgb;
    frag_color = vec4(out_srgb, base.a);
}
