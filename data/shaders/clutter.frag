// Plants (alpha-tested cards, wrapped foliage light, dark at the foot) and
// stones (matte, mottled), lit like the terrain they stand on.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec4 v_color;
in vec2 v_uv;
in float v_sun;
out vec4 frag_color;

uniform sampler2D u_bushes;

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / max(dist, 1e-4);
    vec3 albedo = srgb_to_linear(v_color.rgb);
    vec3 n = normalize(v_normal);
    vec4 leaf = texture(u_bushes, v_uv);
    vec3 key;
    float ao;
    if (v_color.a > 0.5) {
        if (leaf.a < 0.4) {
            discard;
        }
        albedo *= leaf.rgb * 2.0;
        if (!gl_FrontFacing) {
            n = -n;
        }
        // Light also comes through the leaves, most of it against the sun.
        float through = 0.45 * pow(max(dot(view_dir, u_sun_dir), 0.0), 2.0);
        key = u_sun_color * (clamp((dot(n, u_sun_dir) + 0.7) / 1.7, 0.0, 1.0) + through);
        // The last third of the atlas holds crowns seen from above.
        ao = v_uv.x > 0.6667 ? 1.0 : mix(0.55, 1.0, smoothstep(0.0, 0.6, v_uv.y));
    } else {
        key = u_sun_color * 1.18 * max(dot(n, u_sun_dir), 0.0);
        ao = 1.0;
        // Mottled along its own faces; `v_uv` runs over them in metres.
        float grain = 0.6 * soft_noise(v_uv * 5.0) + 0.4 * soft_noise(v_uv * 17.0);
        albedo *= mix(0.62 + 0.76 * grain, 1.0, smoothstep(40.0, 160.0, dist));
    }
    vec3 sky_fill = u_sky_ambient * vec3(0.78, 0.86, 1.02);
    vec3 fill = mix(u_ground_ambient, sky_fill, 0.5 + 0.5 * n.y);
    vec3 c = albedo * (key * v_sun + fill + lamp_light(v_rel_pos, n) + near_light(v_rel_pos, n)) * ao;
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
