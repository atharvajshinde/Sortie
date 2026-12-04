// Shared fragment-stage output helpers. Prepended to every fragment shader
// that writes a lit or sky colour (see crates/sortie-render/src/shaders.rs),
// so the whole frame shares one highlight roll-off, encode and dither.

// Soft shoulder above `knee` so highlights roll off instead of clipping;
// colours below the knee (every palette colour) are untouched.
vec3 soft_clip(vec3 c) {
    const float knee = 0.8;
    vec3 over = max(c - knee, 0.0);
    vec3 rolled = knee + (1.0 - knee) * (1.0 - exp(-over / (1.0 - knee)));
    return mix(c, rolled, step(knee, c));
}

vec3 linear_to_srgb(vec3 c) {
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), c));
}

// Interleaved gradient noise (Jimenez 2014) in [0, 1).
float ign(vec2 p) {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

// Linear scene colour to the display: roll-off, sRGB encode and a
// triangular-PDF dither of +-1 LSB so 8-bit gradients do not band.
vec4 encode_output(vec3 linear_color) {
    vec3 srgb = linear_to_srgb(clamp(soft_clip(linear_color), 0.0, 1.0));
    float n = ign(gl_FragCoord.xy) + ign(gl_FragCoord.xy + vec2(17.0, 59.0)) - 1.0;
    return vec4(srgb + n / 255.0, 1.0);
}
