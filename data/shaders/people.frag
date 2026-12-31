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

#ifdef SUN_SHADOW
// Who ejects shades themselves and the seat (jumper/shadow.rs).
precision mediump sampler2DShadow;
uniform sampler2DShadow u_shadow_tex;
uniform mat4 u_shadow_matrix;  // camera-relative metres to shadow texture space
uniform float u_shadow_on;

float open_to_sun(vec3 n) {
    vec3 p = (u_shadow_matrix * vec4(v_rel_pos + n * 0.014, 1.0)).xyz;
    if (u_shadow_on < 0.5 || any(lessThan(p, vec3(0.0))) || any(greaterThan(p, vec3(1.0)))) {
        return 1.0;
    }
    float step_uv = 1.1 / float(textureSize(u_shadow_tex, 0).x);
    float sum = 0.0;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            sum += texture(u_shadow_tex, vec3(p.xy + vec2(float(x), float(y)) * step_uv, p.z));
        }
    }
    return sum / 9.0;
}
#endif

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

#ifdef ABOARD
// The pilot before a camera on the jet: the visor mirrors the sky, and in it
// the sun as the moon covers it (as eclipsed_sun in sky.frag).
uniform mat4 u_head;  // camera-relative metres to the head as it is modelled
// The visor is this ellipsoid, to 1.5 mm (median). A formula has no facets.
const vec3 VISOR_MIDDLE = vec3(0.0, 1.7118, 0.1012);
const vec3 VISOR_RADII = vec3(0.1020, 0.0950, 0.0945);
// A visor makes the sun so small that no ring would show. So it is drawn
// larger than it is, by some 14 times (set by eye).
const float VISOR_SUN_RAD = 0.066;

vec3 visor_sees(vec3 r, float in_head_y, float blur) {
    vec3 c = r.y > u_horizon_y ? sky_radiance(r)
        : mix(sky_radiance(vec3(r.x, u_horizon_y, r.z)), u_ground_ambient * 0.35, smoothstep(0.0, 0.12, u_horizon_y - r.y));
    vec3 right = normalize(cross(u_sun_dir, vec3(0.0, 1.0, 0.0)));
    vec3 up = cross(right, u_sun_dir);
    float dark = u_eclipse.z;
    float ahead = step(0.0, dot(r, u_sun_dir));
    vec2 at = vec2(dot(r, right), dot(r, up)) / VISOR_SUN_RAD + (1.0 - ahead) * 99.0;
    float aa = clamp(blur / VISOR_SUN_RAD, 0.02, 0.6);
    float from_sun = length(at);
    float moon = 1.0 - smoothstep(1.03 - aa, 1.03 + aa, length(at - u_eclipse.yx));
    float open = dark > 0.0 ? max((0.97 - dark) / 0.97, 0.0) : 1.0;
    // Glare hides the shape of a sun that is still bright, and goes with it.
    float glare = 3.2 * open * exp(-from_sun * 1.1) + 0.55 * sqrt(open) * exp(-from_sun * 0.32);
    float disc = (1.0 - smoothstep(1.0 - aa, 1.0 + aa, from_sun)) * (1.0 - moon * smoothstep(0.0, 0.1, dark));
    vec3 light = vec3(1.0, 0.97, 0.91) * (glare * mix(1.0, 0.12, moon * (1.0 - open)) + 5.0 * disc * step(0.001, open));
    float out_r = max(from_sun, 1.0);
    float ring = 1.5 * exp(-abs(out_r - 1.0) * 5.0) + 0.5 * pow(out_r, -2.2);
    light += u_eclipse.w * ring * vec3(0.92, 0.96, 1.0) * (1.0 - moon);
    c = mix(c, c * 0.1, moon * u_eclipse.w) + light;
    // The panel and the sills are dark below.
    return mix(c, vec3(0.012, 0.013, 0.015), smoothstep(-0.12, -0.42, in_head_y));
}

// `c` is the light of the visor's own surface.
vec3 through_visor(vec3 c, vec3 view_dir, float gloss) {
    vec3 q = (u_head * vec4(v_rel_pos, 1.0)).xyz;
    vec3 m = normalize(((q - VISOR_MIDDLE) / (VISOR_RADII * VISOR_RADII)) * mat3(u_head));
    vec3 r = reflect(view_dir, m);
    float blur = length(fwidth(r));
    float on = gloss * step(1.676, q.y) * step(0.085, q.z);
    if (on < 0.5) {
        return c;
    }
    float mirror = 0.34 + 0.66 * pow(1.0 - clamp(dot(m, -view_dir), 0.0, 1.0), 5.0);
    return c * 0.35 + visor_sees(r, (mat3(u_head) * r).y, blur) * mirror;
}

// In the dark of an eclipse: the glow of the instruments on whoever sits
// behind them, and the ring of twilight along the edges.
vec3 in_cockpit(vec3 base, vec3 n, vec3 to_eye, float ao) {
    vec3 panel = vec3(0.0, -0.45, 0.89) * mat3(u_head);
    float lit = pow(0.5 + 0.5 * dot(n, panel), 2.0);
    float edge = pow(1.0 - clamp(dot(n, to_eye), 0.0, 1.0), 3.0);
    return ao * ((base + 0.03) * lit * vec3(0.30, 0.38, 0.42) + edge * vec3(0.085, 0.062, 0.062)) * u_eclipse.z * u_eclipse.z;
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
#ifdef ABOARD
    c += in_cockpit(base.rgb, normalize(cross(dFdx(v_rel_pos), dFdy(v_rel_pos))), -view_dir, 1.0);
    // There is no picture of the gloss here: what is black up there is visor.
    c = through_visor(c, view_dir, step(dot(base.rgb, vec3(0.333)), 0.03));
#endif
    frag_color = encode_output(mix(v_haze_color, c, v_haze_trans));
#else
    vec4 detail = texture(u_detail_tex, v_uv);
    vec3 to_eye = -view_dir;
    vec3 n = normalize(v_normal);
    if (!gl_FrontFacing) {
        n = -n;
    }
    float facing = dot(n, u_sun_dir);
#ifdef SUN_SHADOW
    float sun_in = open_to_sun(n);
#endif
    n = detailed(n, detail.rg * 2.0 - 1.0);
    float rough = detail.b;
    float ao = detail.a;
    float n_dot_l = max(dot(n, u_sun_dir), 0.0) * smoothstep(-0.15, 0.10, facing);
    // Folds and the space under a peak or an arm keep the sun out too.
    n_dot_l *= smoothstep(0.08, 0.62, ao);
#ifdef SUN_SHADOW
    n_dot_l *= sun_in;
#endif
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
#ifdef ABOARD
    c += in_cockpit(base.rgb, n, to_eye, ao);
    c = through_visor(c, view_dir, step(rough, 0.24));
#endif
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
#endif
}
