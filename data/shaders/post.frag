// Final full-screen pass from the offscreen scene image (display-encoded
// colour) to the output. Mode 0: plain copy. Mode 1: fast approximate
// anti-aliasing (blend along the local edge direction where luma contrast
// is high). Mode 2: upscale from a reduced render resolution with a
// contrast-limited sharpen, so dynamic resolution stays crisp. Mode 3:
// anti-aliasing plus the High-tier grade.

in vec2 v_ndc;
out vec4 frag_color;

uniform sampler2D u_scene;
uniform vec2 u_texel;     // 1 / scene size in pixels
uniform vec2 u_uv_scale;  // part of the scene texture that holds the image
uniform float u_mode;
uniform float u_sharpen;  // 0..1

float luma(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

vec3 scene_at(vec2 uv) {
    // At reduced scale the image fills only a corner of the texture; keep
    // the filter from reading the stale texels beyond it.
    return texture(u_scene, min(uv, u_uv_scale - 0.5 * u_texel)).rgb;
}

vec3 fxaa(vec2 uv) {
    vec3 m = scene_at(uv);
    float lm = luma(m);
    float lnw = luma(scene_at(uv + vec2(-1.0, 1.0) * u_texel));
    float lne = luma(scene_at(uv + vec2(1.0, 1.0) * u_texel));
    float lsw = luma(scene_at(uv + vec2(-1.0, -1.0) * u_texel));
    float lse = luma(scene_at(uv + vec2(1.0, -1.0) * u_texel));
    float lo = min(lm, min(min(lnw, lne), min(lsw, lse)));
    float hi = max(lm, max(max(lnw, lne), max(lsw, lse)));
    // Flat areas and faint edges are left alone.
    if (hi - lo < max(0.04, hi * 0.15)) {
        return m;
    }
    // The gradient across the edge; blending runs along it.
    vec2 dir = vec2(-((lnw + lne) - (lsw + lse)), (lnw + lsw) - (lne + lse));
    float reduce = max((lnw + lne + lsw + lse) * 0.03125, 1.0 / 128.0);
    float scale = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * scale, vec2(-8.0), vec2(8.0)) * u_texel;
    vec3 near = 0.5 * (scene_at(uv - dir * (1.0 / 6.0)) + scene_at(uv + dir * (1.0 / 6.0)));
    vec3 wide = near * 0.5 + 0.25 * (scene_at(uv - dir * 0.5) + scene_at(uv + dir * 0.5));
    float lw = luma(wide);
    // The wide blend can cross into another edge; fall back to the near one.
    return (lw < lo || lw > hi) ? near : wide;
}

vec3 sharpen_upscale(vec2 uv) {
    vec3 c = scene_at(uv);
    vec3 n = scene_at(uv + vec2(0.0, u_texel.y));
    vec3 s = scene_at(uv - vec2(0.0, u_texel.y));
    vec3 e = scene_at(uv + vec2(u_texel.x, 0.0));
    vec3 w = scene_at(uv - vec2(u_texel.x, 0.0));
    vec3 lo = min(c, min(min(n, s), min(e, w)));
    vec3 hi = max(c, max(max(n, s), max(e, w)));
    vec3 sharp = c + u_sharpen * (4.0 * c - n - s - e - w) * 0.25;
    // Never overshoot the neighbourhood: no halos on the horizon or HUD.
    return clamp(sharp, lo, hi);
}

// Photographic finish in display space: deeper shadows and richer colour,
// with skies and highlights held back, and slightly darker corners.
vec3 grade(vec3 c) {
    vec3 s = c * c * (3.0 - 2.0 * c);
    c = mix(c, s, 0.42);
    float l = luma(c);
    float chroma = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
    c = mix(vec3(l), c, 1.20 - 0.25 * smoothstep(0.15, 0.55, chroma));
    // Warm lights, cool shadows.
    c *= mix(vec3(1.0, 1.0, 1.01), vec3(1.025, 1.0, 0.965), smoothstep(0.15, 0.75, l));
    c *= 1.0 - 0.16 * dot(v_ndc, v_ndc) * 0.5;
    return clamp(c, 0.0, 1.0);
}

void main() {
    vec2 uv = (v_ndc * 0.5 + 0.5) * u_uv_scale;
    vec3 c;
    if (u_mode > 2.5) {
        c = grade(fxaa(uv));
    } else if (u_mode > 1.5) {
        c = sharpen_upscale(uv);
    } else if (u_mode > 0.5) {
        c = fxaa(uv);
    } else {
        c = scene_at(uv);
    }
    frag_color = vec4(c, 1.0);
}
