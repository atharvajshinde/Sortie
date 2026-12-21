// Soft radial darkening decal for Potato-tier grounded/low-altitude aircraft.

in vec2 v_local;
out vec4 frag_color;

uniform float u_opacity;

void main() {
    float r = length(v_local);
    float mask = (1.0 - smoothstep(0.20, 0.96, r)) * u_opacity;
    if (mask <= 0.005) {
        discard;
    }
    frag_color = vec4(0.03, 0.04, 0.06, mask);
}
