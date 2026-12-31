// Aircraft silhouette seen from the sun, for the High-tier ground shadow.
in vec3 a_position;

uniform mat4 u_light; // camera-relative metres -> sun-space clip
uniform mat4 u_model; // model -> camera-relative metres

void main() {
#ifdef BONES
    vec3 p = bone_point(a_position);
    vec3 n = vec3(0.0);
    flex(p, n);
#else
    vec3 p = a_position;
#endif
    gl_Position = u_light * (u_model * vec4(p, 1.0));
}
