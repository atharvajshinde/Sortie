// Aircraft silhouette seen from the sun, for the High-tier ground shadow.
in vec3 a_position;

uniform mat4 u_light; // camera-relative metres -> sun-space clip
uniform mat4 u_model; // model -> camera-relative metres

void main() {
    gl_Position = u_light * (u_model * vec4(a_position, 1.0));
}
