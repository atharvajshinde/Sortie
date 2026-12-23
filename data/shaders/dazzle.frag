// The sun's veil on Potato, which has no offscreen picture: blended over the
// frame, and without the glass.

in vec2 v_ndc;
out vec4 frag_color;

uniform vec2 u_glass_tan;
uniform vec3 u_sun_cam;  // towards the sun, camera axes (right, up, ahead)
uniform vec3 u_glare;

void main() {
    float a = length(normalize(vec3(v_ndc * u_glass_tan, 1.0)) - u_sun_cam);
    float veil = 0.40 * exp(-a * 5.5) + 0.14 * exp(-a * 1.5);
    float level = max(u_glare.r, max(u_glare.g, u_glare.b));
    frag_color = vec4(u_glare / max(level, 1e-3), min(level * veil, 0.6));
}
