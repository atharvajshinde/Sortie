// Terrain surface: real satellite macro albedo and material mask, pre-baked
// high-res slope normals and horizon AO, slope/biome-blended CC0 micro-detail
// (R = rock/granite, G = grass/conifer canopy, B = desert sand/gravel,
// A = alpine snow), water with fresnel sky-cube reflection and sun glint,
// and shared exponential aerial perspective.

in vec3 v_rel_pos;
in vec2 v_uv;
in vec2 v_world_xz;
out vec4 frag_color;

uniform sampler2D u_macro;      // sRGB satellite albedo; alpha = material class
uniform sampler2D u_surface;    // normal x, normal z, horizon AO
uniform sampler2D u_detail;     // R rock, G grass/forest, B sand/gravel, A snow
uniform samplerCube u_sky_cube; // sRGB-encoded sky environment
uniform float u_surface_texels; // surface texels per side (one per height sample)
uniform float u_detail_strength;

const float DETAIL_FAR_M = 11000.0;
const float WATER_F0 = 0.02;

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / max(dist, 1e-4);

    vec4 mac = texture(u_macro, v_uv);
    // Surface texels sit on the height samples.
    vec2 suv = (v_uv * (u_surface_texels - 1.0) + 0.5) / u_surface_texels;
    vec4 surf = texture(u_surface, suv);
    vec2 nxz = surf.rg * 2.0 - 1.0;
    vec3 n = vec3(nxz.x, sqrt(max(1.0 - dot(nxz, nxz), 0.0)), nxz.y);
    float ao = surf.b;

    // Material weights from baked alpha (0=water, 0.25=rock, 0.5=valley/sand,
    // 0.78=snow, 1.0=forest) combined with real geometric slope for cliffs.
    float water = 1.0 - smoothstep(0.02, 0.14, mac.a);
    float forest = smoothstep(0.84, 0.97, mac.a);
    float snow = (1.0 - smoothstep(0.03, 0.12, abs(mac.a - 0.784))) * smoothstep(0.55, 0.92, n.y);
    float slope = clamp(1.0 - n.y, 0.0, 1.0);
    float rock_mat = 1.0 - smoothstep(0.04, 0.16, abs(mac.a - 0.25));
    float rock = clamp(max(rock_mat, smoothstep(0.045, 0.18, slope)) * (1.0 - water) * (1.0 - snow), 0.0, 1.0);
    float sand = clamp(1.0 - max(max(rock, forest), max(snow, water)), 0.0, 1.0);

    // Two-scale CC0 photographic micro-detail, smoothly faded with distance.
    float fade = 1.0 - smoothstep(500.0, DETAIL_FAR_M, dist);
    vec4 d_far = texture(u_detail, v_world_xz * (1.0 / 135.0));
    vec4 d_near = texture(u_detail, v_world_xz * (1.0 / 23.0));
    float near_mix = 1.0 - smoothstep(200.0, 2800.0, dist);
    vec4 d = mix(d_far, mix(d_far, d_near, 0.55), near_mix);

    float w_sum = max(rock + forest + sand + snow, 1e-4);
    float detail_val = (d.r * rock + d.g * forest + d.b * sand + d.a * snow) / w_sum;
    float detail = detail_val * 2.0 - 1.0;

    // Emphasise rock strata & forest crown texture more strongly than smooth sand/snow.
    float mat_amp = (1.35 * rock + 1.45 * forest + 0.85 * sand + 0.65 * snow) / w_sum;
    vec3 albedo = mac.rgb * max(1.0 + detail * u_detail_strength * fade * mat_amp, 0.0);

    // Subtle micro-normal perturbation from detail gradient on nearby rocky slopes
    // so sheer granite cliffs keep crisp grazing highlights at low altitude.
    vec3 n_lit = normalize(n + vec3(detail * 0.14 * rock * fade, 0.0, -detail * 0.14 * rock * fade));

    // Forest canopies self-shade; alpine snow catches crisp bright key & cool sky fill.
    float key_occ = mix(1.0, 0.80, forest);
    // Warm key, cool fill: a stronger sun and a lower, bluer sky term than
    // the shared matte model, so slopes facing away from the sun fall into
    // blue shade the way they do in clear mountain air.
    vec3 key = u_sun_color * 1.18 * max(dot(n_lit, u_sun_dir), 0.0) * key_occ;
    vec3 sky_fill = u_sky_ambient * vec3(0.78, 0.86, 1.02);
    vec3 fill = mix(u_ground_ambient, sky_fill, 0.5 + 0.5 * n_lit.y) * ao;
    vec3 land = albedo * (key + fill);

    // Subtle crisp sheen on sunlit alpine snowfields.
    if (snow > 0.01) {
        vec3 half_vec = normalize(u_sun_dir - view_dir);
        float snow_spec = pow(max(dot(n_lit, half_vec), 0.0), 36.0) * 0.12 * snow;
        land += u_sun_color * snow_spec;
    }

    // Water: mirror-like mountain lake / river with sky-cube fresnel reflection & sun glint.
    // Flat water is only visible when looking down onto the surface (view_dir.y < 0).
    vec3 r = reflect(view_dir, vec3(0.0, 1.0, 0.0));
    vec3 reflected = srgb_to_linear(texture(u_sky_cube, r).rgb);
    float cos_view = clamp(-view_dir.y, 0.0, 1.0);
    float fresnel = WATER_F0 + (1.0 - WATER_F0) * pow(1.0 - cos_view, 5.0);
    vec3 body = mac.rgb * (u_sky_ambient + u_sun_color * max(u_sun_dir.y, 0.0)) * 0.6;
    float glint = pow(max(dot(r, u_sun_dir), 0.0), 900.0) * 6.0;
    vec3 wet = mix(body, reflected, fresnel) + u_sun_color * glint;

    float water_vis = water * smoothstep(0.0, 0.04, -view_dir.y);
    vec3 c = mix(land, wet, water_vis);
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
