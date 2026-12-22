// Shared fragment-stage output helpers. Prepended to every fragment shader
// that writes a lit or sky colour (see crates/sortie-render/src/shaders.rs),
// so the whole frame shares one highlight roll-off, encode and dither.

// Soft shoulder above `knee` so highlights roll off instead of clipping;
// colours below the knee (every palette colour) are untouched.
vec3 soft_clip(vec3 c) {
    const float knee = 0.8;
    float peak = max(c.r, max(c.g, c.b));
    if (peak <= knee) {
        return c;
    }
    float rolled = knee + (1.0 - knee) * (1.0 - exp((knee - peak) / (1.0 - knee)));
    // Scale all channels together, so a bright orange stays orange, and let
    // only what is far brighter than the display bleach towards white.
    return mix(c * (rolled / peak), vec3(rolled), 1.0 - exp((knee - peak) * 0.25));
}

vec3 linear_to_srgb(vec3 c) {
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), c));
}

// Instrument lights: markings are the light, colourless part of a panel's paint.
// `paint` is how light the panel and its markings are.
vec3 panel_glow(vec3 base, vec2 paint, float strength) {
    float mark = smoothstep(paint.x, paint.y, min(base.r, min(base.g, base.b)));
    return base * vec3(0.62, 1.0, 0.70) * (mark * strength);
}

// Interleaved gradient noise (Jimenez 2014) in [0, 1).
float ign(vec2 p) {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

// The look, part 1 (linear light): a little more saturation, so hazy
// daylight reads crisp instead of milky.
vec3 saturate_look(vec3 c) {
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    return max(mix(vec3(luma), c, 1.08), 0.0);
}

// The look, part 2 (display space): a gentle S-curve, 10% of the way to
// smoothstep. Polynomial on purpose: pow() per pixel costs measurable time
// on software renderers. Palette colours move by a few levels.
vec3 contrast_look(vec3 s) {
    return mix(s, s * s * (3.0 - 2.0 * s), 0.10);
}

// Linear scene colour to the display: saturation, roll-off, sRGB encode,
// contrast and a triangular-PDF dither of +-1 LSB so 8-bit gradients do not
// band.
vec4 encode_output(vec3 linear_color) {
    vec3 srgb = contrast_look(linear_to_srgb(clamp(soft_clip(saturate_look(linear_color)), 0.0, 1.0)));
    float n = ign(gl_FragCoord.xy) + ign(gl_FragCoord.xy + vec2(17.0, 59.0)) - 1.0;
    return vec4(srgb + n / 255.0, 1.0);
}
