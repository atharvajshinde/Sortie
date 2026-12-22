// Depth-only pass of the cockpit seen from the sun.

in vec3 a_position;

uniform mat4 u_model;
uniform mat4 u_light_view_proj;

void main() {
#ifdef SKINNED
    vec3 p = bone_point(a_position);
#else
    vec3 p = a_position;
#endif
    gl_Position = u_light_view_proj * (u_model * vec4(p, 1.0));
}
