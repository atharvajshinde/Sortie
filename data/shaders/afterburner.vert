// Additive afterburner plume cone (local -Z aft from nozzle, length 0..1).

in vec3 a_position;
in vec2 a_uv; // x = azimuth 0..1, y = axial 0 (nozzle) .. 1 (tip)

uniform mat4 u_model;
uniform mat4 u_view_proj;

out vec2 v_uv;
out float v_facing;

void main() {
    vec4 rel = u_model * vec4(a_position, 1.0);
    vec3 radial = normalize((u_model * vec4(a_position.x, a_position.y, 0.0, 0.0)).xyz + vec3(1e-6));
    vec3 to_eye = normalize(-rel.xyz);
    v_facing = abs(dot(radial, to_eye));
    v_uv = a_uv;
    gl_Position = u_view_proj * rel;
}
