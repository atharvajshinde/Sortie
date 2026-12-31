// The water round a near ship, for its shadow and its mirror image.

in vec3 a_position;   // camera-relative

uniform mat4 u_view_proj;

out vec3 v_rel_pos;

void main() {
    v_rel_pos = a_position;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
    gl_Position.z -= 0.4e-6 * gl_Position.w;
}
