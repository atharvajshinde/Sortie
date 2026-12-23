// A thin cloud sheet: a disc around the camera that curves down with the
// Earth, so it meets the horizon and works from below and from above.

in vec2 a_position; // metres from the camera in x and z

uniform mat4 u_view_proj;
uniform float u_height_rel_m; // height of the sheet above the camera

const float EARTH_RADIUS_M = 6360000.0;

out vec3 v_rel_pos;

void main() {
    float drop = dot(a_position, a_position) / (2.0 * EARTH_RADIUS_M);
    v_rel_pos = vec3(a_position.x, u_height_rel_m - drop, a_position.y);
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
}
