// Bounding cylinder of the afterburner plume. Local space: x and y in nozzle
// radii, z = 0 at the exit plane to -1 at the end of the plume.

in vec3 a_position;

uniform mat4 u_model;
uniform mat4 u_view_proj;

out vec3 v_local;

void main() {
    v_local = a_position;
    gl_Position = u_view_proj * (u_model * vec4(a_position, 1.0));
}
