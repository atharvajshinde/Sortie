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
uniform float u_env_strength;
uniform float u_two_sided;
uniform float u_emissive_mode; // 0 = lit PBR, 1 = self-lit avionics display
uniform vec3 u_emissive_tint;

const float PI = 3.14159265;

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
    if (u_two_sided > 0.5 && dot(n, to_eye) < 0.0) {
        n = -n;
    }

    float ao = 1.0;
    float roughness = clamp(u_roughness_factor, 0.08, 1.0);
    float metallic = clamp(u_metallic_factor, 0.0, 1.0);
    if (u_has_orm_tex > 0.5) {
        vec3 orm = texture(u_orm_tex, v_uv).rgb;
        ao = clamp(orm.r, 0.35, 1.0);
        roughness = clamp(orm.g, 0.08, 1.0);
        metallic = clamp(orm.b, 0.0, 1.0);
    }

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
    vec3 spec = ndf * fres * geom * 0.28 * n_dot_l * u_sun_color;
    // Clamp ultra-sharp sun glint energy so roll-off stays photographic.
    spec = min(spec, vec3(1.6));

    vec3 k_d = (vec3(1.0) - fres) * (1.0 - metallic);
    vec3 direct_diff = k_d * base.rgb * n_dot_l * u_sun_color;

    // Cool sky above, warm ground bounce below (matches terrain & lit pass).
    vec3 hemi = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y);
    // Slight lifted ambient so low-vis dark tactical grey reads crisply.
    vec3 ambient = k_d * base.rgb * hemi * ao * 1.18;

    // Sky-cube environment reflection (strongest on metallic nozzle & canopy).
    vec3 env = vec3(0.0);
    if (u_env_strength > 0.001) {
        vec3 refl = reflect(view_dir, n);
        // Sample bright horizon/zenith sky cube with Fresnel + smoothness weighting.
        vec3 env_col = texture(u_sky_cube, refl).rgb;
        vec3 f_env = fresnel_schlick(n_dot_v, f0);
        float smooth_w = (1.0 - roughness) * (1.0 - roughness);
        // Slight boost for glossy canopies/metal so reflections read clearly.
        env = env_col * f_env * (0.25 + 1.15 * smooth_w) * u_env_strength * ao;
        // Subtle metallic bounce fill so titanium petals never crush black.
        ambient += base.rgb * hemi * metallic * 0.45 * ao;
    }

    vec3 c = direct_diff + ambient + spec + env + u_emissive_tint * base.rgb;
    vec3 hazed = apply_aerial(c, view_dir, dist);
    vec3 out_srgb = encode_output(hazed).rgb;
    frag_color = vec4(out_srgb, base.a);
}
