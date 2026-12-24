// Soft contact shadows of people, all in one draw.

in vec3 a_position;  // relative to the camera
in vec3 a_place;     // corner of the patch, -1 to 1, and its darkness

uniform mat4 u_view_proj;

out vec3 v_place;
out vec3 v_rel_pos;

void main() {
    v_place = a_place;
    v_rel_pos = a_position;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
}
