// Lit opaque mesh: warm directional key, cool sky / warm ground hemisphere
// ambient, a restrained specular for semi-matte painted metal, and the
// shared aerial perspective (atmosphere.frag). Encoding from common.frag.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec4 v_color;
out vec4 frag_color;

// Blinn-Phong for semi-matte paint: broad, weak highlights. The normalisation
// keeps the energy roughly constant as the exponent changes.
const float SPEC_EXPONENT = 48.0;
const float SPEC_STRENGTH = 0.06;

void main() {
    vec3 n = normalize(v_normal);
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / dist;
    vec3 to_eye = -view_dir;
    // Lighting is two-sided: a back face seen through a gap is lit as if it
    // faced the viewer instead of going black.
    if (dot(n, to_eye) < 0.0) {
        n = -n;
    }
    float n_dot_l = max(dot(n, u_sun_dir), 0.0);
    vec3 c = light_matte(v_color.rgb, n, v_color.a, 1.0);
    vec3 h = normalize(u_sun_dir + to_eye);
    float spec = SPEC_STRENGTH * (SPEC_EXPONENT + 8.0) / 25.13274
                 * pow(max(dot(n, h), 0.0), SPEC_EXPONENT) * n_dot_l;
    c += u_sun_color * spec;

    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
