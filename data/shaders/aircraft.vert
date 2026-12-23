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
#ifdef SKIN
uniform mat4 u_body;   // node to aircraft body: +X port, +Y up, +Z forward
out vec3 v_body;
out vec3 v_body_normal;
#endif

void main() {
#if defined(BONES) || defined(SKINNED)
    vec3 p = bone_point(a_position);
    vec3 n = bone_dir(a_normal);
#else
    vec3 p = a_position;
    vec3 n = a_normal;
#endif
#ifdef BONES
    flex(p, n);
#endif
#ifdef LOOSE
    p += loose_shift();
#endif
    vec4 rel = u_model * vec4(p, 1.0);
    v_rel_pos = rel.xyz;
    v_normal = u_normal_matrix * n;
    v_uv = a_uv;
#ifdef SKIN
    v_body = (u_body * vec4(a_position, 1.0)).xyz;
    v_body_normal = mat3(u_body) * a_normal;
#endif
    gl_Position = u_view_proj * rel;
}
