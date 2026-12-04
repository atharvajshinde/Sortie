// Lit opaque mesh: warm directional key, cool sky / warm ground hemisphere
// ambient, a restrained specular for semi-matte painted metal, and the same
// exponential aerial perspective as the sky pass (docs/art-bible.md).
// Encoding comes from common.frag.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec4 v_color;
out vec4 frag_color;

uniform vec3 u_sun_dir;           // unit vector towards the sun, Y up
uniform vec3 u_sun_color;         // linear RGB key-light radiance scale
uniform vec3 u_sky_ambient;       // linear RGB, light from the upper hemisphere
uniform vec3 u_ground_ambient;    // linear RGB, light bounced from the ground
uniform vec3 u_haze_color;        // linear RGB in-scatter colour along the view
uniform float u_haze_density_per_m;

// Blinn-Phong for semi-matte paint: broad, weak highlights. The normalisation
// keeps the energy roughly constant as the exponent changes.
const float SPEC_EXPONENT = 48.0;
const float SPEC_STRENGTH = 0.06;

void main() {
    vec3 n = normalize(v_normal);
    vec3 to_eye = normalize(-v_rel_pos);
    // Lighting is two-sided: a back face seen through a gap is lit as if it
    // faced the viewer instead of going black.
    if (dot(n, to_eye) < 0.0) {
        n = -n;
    }
    vec3 albedo = v_color.rgb;
    float ao = v_color.a;

    float n_dot_l = max(dot(n, u_sun_dir), 0.0);
    vec3 key = u_sun_color * n_dot_l;

    // Hemisphere ambient: cool sky overhead, warm bounce from below.
    vec3 ambient = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y) * ao;

    vec3 h = normalize(u_sun_dir + to_eye);
    float spec = SPEC_STRENGTH * (SPEC_EXPONENT + 8.0) / 25.13274
                 * pow(max(dot(n, h), 0.0), SPEC_EXPONENT) * n_dot_l;

    vec3 c = albedo * (key + ambient) + u_sun_color * spec;

    // Aerial perspective: Beer-Lambert extinction towards the haze colour.
    float transmittance = exp(-length(v_rel_pos) * u_haze_density_per_m);
    c = mix(u_haze_color, c, transmittance);

    frag_color = encode_output(c);
}
