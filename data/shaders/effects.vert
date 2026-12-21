// Camera-relative batched 3D effects (tracers, smoke, flares, explosions, contrails).

in vec3 a_position;
in vec2 a_uv;
in vec4 a_color;

uniform mat4 u_view_proj;

out vec2 v_uv;
out vec4 v_color;

void main() {
    v_uv = a_uv;
    v_color = a_color;
    gl_Position = u_view_proj * vec4(a_position, 1.0);
}
