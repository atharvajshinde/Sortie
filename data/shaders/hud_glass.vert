// The pane of a head-up display (crates/sortie-render/src/hud_glass.rs).

in vec3 a_position;

uniform mat4 u_model;       // to camera-relative metres, world axes
uniform mat4 u_view_proj;

out vec3 v_rel_pos;

void main() {
    vec4 p = u_model * vec4(a_position, 1.0);
    v_rel_pos = p.xyz;
    gl_Position = u_view_proj * p;
}
