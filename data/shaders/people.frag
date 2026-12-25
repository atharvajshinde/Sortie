// The people of the airbase: one picture for everybody. Alpha 0 marks what
// glows by itself. Medium and High add a second picture: normal in red and
// green, roughness in blue, occlusion in alpha.

in vec3 v_rel_pos;
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_color_tex;
uniform float u_fade_end_m;

#ifdef POTATO
in vec3 v_light;
in vec3 v_haze_color;
in float v_haze_trans;
#else
in vec3 v_normal;
uniform sampler2D u_detail_tex;

// Frame along the directions in which the picture's u and v grow, as
// tools/blender/people.py used it to store the normals.
vec3 detailed(vec3 n, vec2 q) {
    vec3 dx = dFdx(v_rel_pos);
    vec3 dy = dFdy(v_rel_pos);
    vec2 ux = dFdx(v_uv);
    vec2 uy = dFdy(v_uv);
    vec3 p2 = cross(dy, n);
    vec3 p1 = cross(n, dx);
    vec3 t = p2 * ux.x + p1 * uy.x;
    vec3 b = p2 * ux.y + p1 * uy.y;
    float m = max(dot(t, t), dot(b, b));
    if (m <= 0.0) {
        return n;
    }
    float s = inversesqrt(m) * sign(dot(p2, dx));
    return normalize((t * q.x + b * q.y) * s + n * sqrt(max(1.0 - dot(q, q), 0.05)));
}
#endif

void main() {
    float dist = max(length(v_rel_pos), 1e-4);
    vec3 view_dir = v_rel_pos / dist;
    // The same dissolve as the base's close detail (scenery.frag).
    float gone = smoothstep(0.75 * u_fade_end_m, u_fade_end_m, dist);
    if (ign(gl_FragCoord.xy) < gone) {
        discard;
    }
    vec4 base = texture(u_color_tex, v_uv);
    vec3 glow = base.rgb * (1.0 - base.a) * 1.9;
#ifdef POTATO
    vec3 c = base.rgb * v_light * base.a + glow;
    frag_color = encode_output(mix(v_haze_color, c, v_haze_trans));
#else
    vec4 detail = texture(u_detail_tex, v_uv);
    vec3 to_eye = -view_dir;
    vec3 n = normalize(v_normal);
    if (!gl_FrontFacing) {
        n = -n;
    }
    float facing = dot(n, u_sun_dir);
    n = detailed(n, detail.rg * 2.0 - 1.0);
    float rough = detail.b;
    float ao = detail.a;
    float n_dot_l = max(dot(n, u_sun_dir), 0.0) * smoothstep(-0.15, 0.10, facing);
    // Folds and the space under a peak or an arm keep the sun out too.
    n_dot_l *= smoothstep(0.08, 0.62, ao);
    vec3 key = u_sun_color * n_dot_l * 1.12;
    vec3 hemi = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y);
    // Under a clear sky the shade would turn everybody blue.
    hemi = mix(hemi, vec3(dot(hemi, vec3(0.2126, 0.7152, 0.0722))), 0.35);
    vec3 c = base.rgb * (key + hemi * ao * 1.06);

    // Highlights: weak on cloth, sharp on eyes, lenses and leather.
    vec3 h = normalize(u_sun_dir + to_eye);
    float a = max(rough * rough, 0.012);
    float n_dot_h = max(dot(n, h), 0.0);
    float d = n_dot_h * n_dot_h * (a * a - 1.0) + 1.0;
    float lobe = a * a / max(3.14159 * d * d, 1e-5);
    float fres = 0.04 + 0.96 * pow(1.0 - max(dot(n, to_eye), 0.0), 5.0);
    c += u_sun_color * min(lobe * 0.012 / max(a, 0.05), 1.4) * n_dot_l;
    float shine = (1.0 - rough) * (1.0 - rough);
    c += u_sky_ambient * fres * (0.10 + 0.9 * shine) * ao * (0.4 + 0.6 * smoothstep(-0.3, 0.6, reflect(view_dir, n).y));
    if (u_near.x > 0.5 || u_beam_shape.x > 0.0) {
        c += base.rgb * mix(0.35, 1.0, ao) * (near_light(v_rel_pos, n) + lamp_light(v_rel_pos, n));
        c += 0.04 * ao * near_shine(v_rel_pos, n, to_eye, max(rough, 0.25));
    }
    c = c * base.a + glow;
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
#endif
}
