// Light of one star, added to the picture as it is displayed.
in vec2 v_corner;
in vec3 v_color;
out vec4 frag_color;

void main() {
    float r2 = dot(v_corner, v_corner);
    float light = max(exp(-4.0 * r2) - 0.018, 0.0);
    frag_color = vec4(v_color, light);
}
