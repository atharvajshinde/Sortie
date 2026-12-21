// Scenery shading. Mode 0: buildings (vertex colour, matte, warm key and
// cool fill like the terrain). Mode 1: trees (alpha-tested atlas, wrapped
// foliage light, darker towards the ground). Mode 2: ground shadows of
// buildings (black, faded by haze).

in vec3 v_rel_pos;
in vec3 v_normal;
in vec4 v_color;
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_trees;
uniform float u_mode;

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / max(dist, 1e-4);
    if (u_mode > 1.5) {
        float t = haze_transmittance(dist, view_dir.y * dist);
        frag_color = vec4(0.0, 0.0, 0.0, v_color.a * t);
        return;
    }
    vec3 albedo = srgb_to_linear(v_color.rgb);
    vec3 n = normalize(v_normal);
    vec3 key;
    float ao = 1.0;
    if (u_mode > 0.5) {
        vec4 t = texture(u_trees, v_uv);
        if (t.a < 0.5) {
            discard;
        }
        albedo *= t.rgb * 2.0;
        // Both faces of a card are lit as if facing the sun a little, and
        // crowns darken towards the trunk.
        if (!gl_FrontFacing) {
            n = -n;
        }
        float wrap = clamp((dot(n, u_sun_dir) + 0.6) / 1.6, 0.0, 1.0);
        key = u_sun_color * wrap * 0.85;
        ao = mix(0.55, 1.0, v_uv.y);
    } else {
        key = u_sun_color * 1.18 * max(dot(n, u_sun_dir), 0.0);
    }
    vec3 sky_fill = u_sky_ambient * vec3(0.78, 0.86, 1.02);
    vec3 fill = mix(u_ground_ambient, sky_fill, 0.5 + 0.5 * n.y) * ao;
    vec3 c = albedo * (key * ao + fill);
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
