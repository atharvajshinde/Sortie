// Blends the half-size picture of the shafts of light into the frame.

in vec2 v_ndc;
out vec4 frag_color;

uniform sampler2D u_shaft_picture; // r brighter, g darker
uniform vec2 u_texel;              // 1 / its size

void main() {
    vec2 uv = v_ndc * 0.5 + 0.5;
    // A tent over the grain of the march.
    vec2 shaft = vec2(0.0);
    for (int i = 0; i < 4; i++) {
        vec2 o = vec2(float(i & 1) * 2.0 - 1.0, float(i >> 1) * 2.0 - 1.0);
        shaft += 0.25 * texture(u_shaft_picture, uv + o * u_texel).rg;
    }
    float a = max(shaft.r, shaft.g);
    if (a < 0.002) {
        discard;
    }
    vec3 lit = encode_output(u_sun_color * 0.42 + u_sky_ambient * 0.35).rgb;
    frag_color = vec4(shaft.r > shaft.g ? lit : vec3(0.05, 0.06, 0.08), a);
}
