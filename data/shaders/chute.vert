// What an ejection shows besides solid things: parachutes, lines, shade
// (crates/sortie-render/src/jumper/cloth.rs). Positions are relative to the
// camera and already in place.

in vec3 a_position;
in vec4 a_normal;  // and what it is, see chute.frag
in vec4 a_color;   // linear; the fourth is occlusion, or how much it covers
in vec2 a_uv;      // 0 to 65535

uniform mat4 u_view_proj;

out vec3 v_rel_pos;
out vec4 v_normal;
out vec4 v_color;
out vec2 v_uv;

void main() {
    v_rel_pos = a_position;
    v_normal = a_normal;
    v_color = a_color;
    v_uv = a_uv / 65535.0;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
}
