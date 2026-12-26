// Grey-out, blackout and red-out: a veil blended over the finished picture.
// Sight goes from the edges inwards, as blood pressure at the eye falls.

in vec2 v_ndc;
out vec4 frag_color;

uniform float u_effect;  // 1 = blackout, -1 = red-out
uniform float u_aspect;  // width / height
uniform float u_fog;     // fog and ice on the glass, 0 to 1

// Lays the milky glass over what the veil has left.
vec4 fogged(vec4 veil, float r) {
    float f = u_fog * (0.55 + 0.35 * smoothstep(0.2, 1.4, r));
    float a = 1.0 - (1.0 - veil.a) * (1.0 - f);
    vec3 c = (veil.rgb * veil.a + vec3(0.62, 0.66, 0.69) * f * (1.0 - veil.a)) / max(a, 1e-3);
    return vec4(c, a);
}

void main() {
    float r = length(v_ndc * vec2(min(u_aspect, 1.6), 1.0) * vec2(0.75, 1.0));
    if (u_effect < 0.0) {
        float e = -u_effect;
        float edge = smoothstep(1.5 - 1.3 * e, 1.9 - 0.9 * e, r);
        frag_color = fogged(vec4(0.42, 0.02, 0.01, clamp(0.55 * e + 0.45 * edge * e, 0.0, 0.92)), r);
        return;
    }
    // Colour and contrast fade first, then the tunnel closes.
    float grey = 0.45 * smoothstep(0.08, 0.6, u_effect);
    float close = smoothstep(0.2, 1.0, u_effect);
    float open = mix(1.75, -0.45, close);
    float dark = smoothstep(open, open + 0.75, r);
    float a = 1.0 - (1.0 - grey) * (1.0 - dark);
    vec3 c = vec3(0.20) * grey * (1.0 - dark) / max(a, 1e-3);
    frag_color = fogged(vec4(c, a), r);
}
