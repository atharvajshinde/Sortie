// Textured aircraft / 3D cockpit vertex shader (Medium/High lite-PBR path).
// Camera-relative rendering (PLAN.md §4.2): `u_model` places the node
// relative to the camera eye so coordinates stay small and exact.

in vec3 a_position;
in vec3 a_normal;
in vec2 a_uv;

uniform mat4 u_model;
uniform mat3 u_normal_matrix;
uniform mat4 u_view_proj;

out vec3 v_rel_pos;
out vec3 v_normal;
out vec2 v_uv;

void main() {
    vec4 rel = u_model * vec4(a_position, 1.0);
    v_rel_pos = rel.xyz;
    v_normal = u_normal_matrix * a_normal;
    v_uv = a_uv;
    gl_Position = u_view_proj * rel;
}
