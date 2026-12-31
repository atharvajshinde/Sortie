// The ground on which the shadow of an ejected pilot falls.

in vec3 a_position;  // relative to the camera

uniform mat4 u_view_proj;

out vec3 v_rel_pos;

void main() {
    v_rel_pos = a_position;
    // A little towards the eye, so that the ground does not poke through.
    gl_Position = u_view_proj * vec4(a_position * 0.997, 1.0);
}
