// A ship, camera-relative. The hull reaches below the water; ship.frag cuts it.

in vec3 a_position;
in vec3 a_normal;
in vec4 a_color;      // linear colour, shade of the sky in a; 0 = glass

uniform mat4 u_model;         // ship -> camera-relative world
uniform mat3 u_normal_matrix;
uniform mat4 u_view_proj;

out vec3 v_rel_pos;
out vec3 v_normal;
out vec3 v_on_ship;   // place in the ship's axes, metres
out vec4 v_color;

void main() {
    vec4 rel = u_model * vec4(a_position, 1.0);
    v_rel_pos = rel.xyz;
    v_normal = u_normal_matrix * a_normal;
    v_on_ship = a_position;
    v_color = a_color;
    gl_Position = u_view_proj * rel;
    // From far away the depth buffer cannot tell the hull from the sea it
    // stands in. A few of its steps nearer; the waterline is cut in ship.frag.
    gl_Position.z -= 1.2e-6 * gl_Position.w;
}
