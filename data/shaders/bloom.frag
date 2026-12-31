// The glow of cinema mode, at an eighth of the picture's size. BRIGHT keeps
// what is nearly white; SPREAD blurs it, once along each side.

in vec2 v_ndc;
out vec4 frag_color;

uniform sampler2D u_scene;

#ifdef BRIGHT
uniform highp vec4 u_part;  // share of the texture that holds the picture; its last texel
uniform highp vec2 u_step;  // between two taps

void main() {
    highp vec2 uv = (v_ndc * 0.5 + 0.5) * u_part.xy;
    vec3 sum = vec3(0.0);
    for (int y = 0; y < 4; y++) {
        for (int x = 0; x < 4; x++) {
            highp vec2 at = uv + (vec2(float(x), float(y)) - 1.5) * u_step;
            vec3 c = texture(u_scene, min(at, u_part.zw)).rgb;
            // The brightest channel, so that a flame counts as much as a cloud.
            sum += c * c * smoothstep(0.80, 1.0, max(c.r, max(c.g, c.b)));
        }
    }
    frag_color = vec4(sqrt(sum / 16.0), 1.0);
}
#endif

#ifdef SPREAD
uniform highp vec2 u_way;  // one texel along the side

vec3 light(highp vec2 uv) {
    vec3 c = texture(u_scene, uv).rgb;
    return c * c;
}

void main() {
    // Gauss over 13 texels; taps between two texels take both.
    highp vec2 uv = v_ndc * 0.5 + 0.5;
    vec3 sum = 0.1964 * light(uv);
    sum += 0.2969 * (light(uv + 1.4117 * u_way) + light(uv - 1.4117 * u_way));
    sum += 0.0945 * (light(uv + 3.2941 * u_way) + light(uv - 3.2941 * u_way));
    sum += 0.0104 * (light(uv + 5.1765 * u_way) + light(uv - 5.1765 * u_way));
    frag_color = vec4(sqrt(sum), 1.0);
}
#endif
