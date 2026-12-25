// What ships leave on the water: one strip along the track of each.

in vec3 a_position;   // camera-relative
in vec4 a_place;      // metres to port of the track, metres behind the bow, seconds since the ship was here, fade
in vec4 a_ship;       // speed, half its width, its length, number

uniform mat4 u_view_proj;

out vec3 v_rel_pos;
out vec4 v_place;
out vec4 v_ship;

void main() {
    v_rel_pos = a_position;
    v_place = a_place;
    v_ship = a_ship;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
    // Ahead of the sea it lies on, behind the hull (see ship.vert).
    gl_Position.z -= 0.6e-6 * gl_Position.w;
}
