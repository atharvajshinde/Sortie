// Lit opaque mesh, camera-relative (PLAN.md §4.2): `u_model` places the mesh
// relative to the camera, so world-space positions near the viewer stay small
// and precise in single precision.

in vec3 a_position;
in vec3 a_normal;     // signed-normalised bytes; renormalised per fragment
in vec4 a_color;      // linear albedo in rgb, baked ambient occlusion in a

uniform mat4 u_model;         // mesh -> camera-relative world
uniform mat3 u_normal_matrix; // inverse-transpose of u_model's upper 3x3
uniform mat4 u_view_proj;     // camera-relative world -> clip

out vec3 v_rel_pos;   // camera-relative world position (camera at origin)
out vec3 v_normal;
out vec4 v_color;

void main() {
    vec4 rel = u_model * vec4(a_position, 1.0);
    v_rel_pos = rel.xyz;
    v_normal = u_normal_matrix * a_normal;
    v_color = a_color;
    gl_Position = u_view_proj * rel;
}
