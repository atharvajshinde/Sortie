// Soft contact shadows of people.

in vec3 v_place;
in vec3 v_rel_pos;
out vec4 frag_color;

uniform float u_fade_end_m;

void main() {
    float k = max(1.0 - dot(v_place.xy, v_place.xy), 0.0);
    float near = 1.0 - smoothstep(0.5 * u_fade_end_m, 0.85 * u_fade_end_m, length(v_rel_pos));
    frag_color = vec4(0.03, 0.04, 0.06, v_place.z * k * k * near);
}
