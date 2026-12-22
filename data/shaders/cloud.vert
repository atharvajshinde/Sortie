// Cloud puff billboard. Corners are expanded on the CPU (camera-facing,
// camera-relative), so this only projects and forwards.

in vec3 a_position; // camera-relative metres
in vec2 a_corner;   // -1..1 across the puff
in vec4 a_params;   // atlas tile x, tile y, fade, unused

uniform mat4 u_view_proj;

out vec3 v_rel_pos;
out vec2 v_corner;
out vec2 v_tile;
out float v_fade;

void main() {
    v_rel_pos = a_position;
    v_corner = a_corner;
    v_tile = a_params.xy;
    v_fade = a_params.z;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
}
