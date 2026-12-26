// Plants and stones in tiles around the camera. Positions are relative
// to the tile origin.

in vec3 a_position;
in vec4 a_normal;   // xyz normal, w rank of the object in its tile (0..1)
in vec4 a_color;    // sRGB tint; alpha 1 for plants, 0 for rock
in vec2 a_uv;       // plant atlas coordinates (unused for rock)

uniform mat4 u_view_proj;
uniform vec3 u_origin_rel_m;
uniform float u_range_m;

out vec3 v_rel_pos;
out vec3 v_normal;
out vec4 v_color;
out vec2 v_uv;

void main() {
    v_rel_pos = a_position + u_origin_rel_m;
    // Objects thin out with distance, lowest rank last (`shown_fraction` in
    // scenery/clutter.rs). Each rises out of the ground instead of popping.
    float t = clamp(1.0 - length(v_rel_pos) / u_range_m, 0.0, 1.0);
    float grown = clamp((1.6 * t * t - max(a_normal.w, 0.0)) / 0.08, 0.0, 1.0);
    if (grown <= 0.0) {
        // Nothing of it is out of the ground yet.
        v_sun = 0.0;
        v_normal = vec3(0.0);
        v_color = vec4(0.0);
        v_uv = vec2(0.0);
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    v_rel_pos.y -= (1.0 - grown) * min(3.0, 0.012 * u_range_m);
    v_sun = sun_reaching(v_rel_pos);
    v_normal = a_normal.xyz;
    v_color = a_color;
    v_uv = a_uv;
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
}
