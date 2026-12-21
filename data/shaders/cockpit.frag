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
    // Light scattered by fine scratches when looking towards the sun.
    float veil = 0.05 * pow(max(dot(view_dir, u_sun_dir), 0.0), 24.0);
    float tint = u_base_color_factor.a;
    float reflect_a = clamp(2.0 * f / (1.0 + f), 0.0, 0.7);
    float a = clamp(tint + reflect_a + veil, 0.0, 0.85);
    vec3 c = (u_base_color_factor.rgb * u_sky_ambient * tint + seen * reflect_a + u_sun_color * (veil + glint)) / max(a, 1e-3);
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
        frag_color = encode_output(texel.rgb * 0.92 + sheen);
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
    vec3 ambient = base * (1.0 - metallic * 0.6) * (hemi * ao + fill * 0.06);

    vec3 r = reflect(view_dir, n);
    float gloss = (1.0 - roughness) * (1.0 - roughness);
    float open_sky = smoothstep(-0.15, 0.45, dot(r, u_cockpit_up)) * ao;
    vec3 env = texture(u_sky_cube, r).rgb * fresnel_schlick(n_dot_v, f0) * (0.20 + 0.90 * gloss) * open_sky;

    frag_color = encode_output(diffuse + ambient + spec + env);
}
