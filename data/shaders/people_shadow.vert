// Shadows of people on the ground: one patch for each, all in one draw.

in vec3 a_position;  // relative to the camera
in vec2 a_uv;        // place in the mask
in vec3 a_soft;      // blur across and along in the mask, darkness
in vec4 a_cell;      // this person's part of the mask, min then max
in vec3 a_color;     // as displayed

uniform mat4 u_view_proj;

out vec3 v_rel_pos;
out vec2 v_uv;
out vec3 v_soft;
flat out vec4 v_cell;
flat out vec3 v_color;

void main() {
    v_rel_pos = a_position;
    v_uv = a_uv;
    v_soft = a_soft;
    v_cell = a_cell;
    v_color = a_color;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
}
