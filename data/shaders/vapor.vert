// Turbulent vapour, camera-relative (crates/sortie-render/src/vapor.rs).

in vec3 a_position;
in vec2 a_uv;
in vec4 a_color;
in vec4 a_flow;

uniform mat4 u_view_proj;

out vec2 v_uv;
out vec4 v_color;
out vec4 v_flow;
out vec3 v_rel_pos;

void main() {
    v_uv = a_uv;
    v_color = a_color;
    v_flow = a_flow;
    v_rel_pos = a_position;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
}
