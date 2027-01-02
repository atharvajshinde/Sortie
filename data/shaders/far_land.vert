// Coarse land behind the edge of the map (far_land.rs). Positions are metres
// from the middle of the map, y over sea level.

in vec3 a_position;

uniform mat4 u_view_proj;
uniform vec3 u_origin_rel_m;
uniform vec4 u_far_m;   // 1 / side of the whole square, half the side of the
                        // map, flat radius of the plain, 1 / twice the Earth's radius

out vec3 v_rel_pos;
out vec2 v_uv;
out vec2 v_xz;

void main() {
    v_rel_pos = a_position + u_origin_rel_m;
    v_uv = a_position.xz * u_far_m.x + 0.5;
    v_xz = a_position.xz;
    // Falls away like the plain of the sky. The map itself is flat, so this
    // begins gently at its edge.
    float past = max(length(v_rel_pos.xz) - u_far_m.z, 0.0);
    float out_m = max(max(abs(a_position.x), abs(a_position.z)) - u_far_m.y, 0.0);
    v_rel_pos.y -= past * past * u_far_m.w * smoothstep(0.0, 80000.0, out_m);
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
}
