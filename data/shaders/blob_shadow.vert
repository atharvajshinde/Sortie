// Soft oval contact / blob shadow decal (Potato tier, PLAN.md §5.2).

in vec2 a_pos; // local quad in [-1, 1] x [-1, 1]

uniform mat4 u_model;
uniform mat4 u_view_proj;

out vec2 v_local;

void main() {
    v_local = a_pos;
    gl_Position = u_view_proj * (u_model * vec4(a_pos.x, 0.0, a_pos.y, 1.0));
}
