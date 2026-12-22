// Batched static scenery (trees, airbase buildings, their ground shadows).
// Positions are relative to the batch origin; the origin is moved to the
// camera-relative frame by one uniform.

in vec3 a_position;
in vec4 a_normal;   // xyz normal, w unused
in vec4 a_color;    // sRGB colour, alpha
in vec2 a_uv;       // tree atlas coordinates (unused for buildings)

uniform mat4 u_view_proj;
uniform vec3 u_origin_rel_m;

out vec3 v_rel_pos;
out vec3 v_normal;
out vec4 v_color;
out vec2 v_uv;

void main() {
    v_rel_pos = a_position + u_origin_rel_m;
    v_normal = a_normal.xyz;
    v_color = a_color;
    v_uv = a_uv;
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
}
