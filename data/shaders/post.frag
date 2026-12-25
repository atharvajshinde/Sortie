// Final full-screen pass from the offscreen scene image (display-encoded
// colour) to the output. Mode 0: plain copy. Mode 1: fast approximate
// anti-aliasing (blend along the local edge direction where luma contrast
// is high). Mode 2: upscale from a reduced render resolution with a
// contrast-limited sharpen, so dynamic resolution stays crisp. Mode 3:
// anti-aliasing plus the High-tier grade. Modes 1 and 3 sharpen too when
// the 3D resolution is reduced. MOTION_BLUR adds blur along the path each
// pixel took since the last frame. CANOPY looks through canopy.frag.

in vec2 v_ndc;
out vec4 frag_color;

uniform sampler2D u_scene;
uniform vec2 u_texel;     // 1 / scene size in pixels
uniform vec2 u_uv_scale;  // part of the scene texture that holds the image
uniform float u_mode;
uniform float u_sharpen;  // 0..1, 0 at full resolution
uniform highp vec2 u_film; // strength of the film look, time in seconds
#if defined(MOTION_BLUR) || defined(CANOPY)
uniform highp sampler2D u_depth;
#endif
#ifdef MOTION_BLUR
uniform vec2 u_planes;          // near and far clip distances, metres
uniform vec2 u_tan_half_fov;
uniform float u_shutter;        // part of the frame the shutter is open
uniform float u_in_cockpit;
uniform mat4 u_world_prev;      // camera space -> previous clip space
uniform int u_jet_count;
uniform mat4 u_jet_local[MAX_JETS]; // camera space -> jet axes
uniform mat4 u_jet_prev[MAX_JETS];  // jet axes -> previous clip space

const int BLUR_TAPS = 10;
// Longest blur as a part of the picture's height. More hides the view.
const float BLUR_MAX = 0.06;
// Box around the F-16C in its own axes (z ahead, y up), metres. Its floor is
// above the wheels, so the runway under a parked jet is left out.
const vec3 JET_CENTER = vec3(0.0, 1.0, 0.5);
const vec3 JET_HALF = vec3(5.4, 2.7, 9.0);
// The cockpit is nearer than this, metres.
const float COCKPIT_M = 3.5;
#endif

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

vec3 sharpened(vec3 c, vec2 uv) {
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

#if defined(MOTION_BLUR) || defined(CANOPY)
float depth_at(vec2 uv) {
    return texture(u_depth, min(uv, u_uv_scale - 0.5 * u_texel)).r;
}
#endif

#ifdef MOTION_BLUR
float view_distance(vec2 uv) {
    float d = depth_at(uv);
    return u_planes.x * u_planes.y / (u_planes.y - d * (u_planes.y - u_planes.x));
}

// How far the picture at `ndc` moved while the shutter was open, in NDC.
// `z` is its distance ahead of the camera.
vec2 smear(vec2 ndc, float z) {
    if (u_in_cockpit > 0.5 && z < COCKPIT_M) {
        return vec2(0.0);
    }
    vec4 p = vec4(ndc * u_tan_half_fov * z, -z, 1.0);
    vec4 before = u_world_prev * p;
    for (int i = 0; i < MAX_JETS; i++) {
        if (i >= u_jet_count) {
            break;
        }
        vec3 local = (u_jet_local[i] * p).xyz;
        if (all(lessThan(abs(local - JET_CENTER), JET_HALF))) {
            before = u_jet_prev[i] * vec4(local, 1.0);
            break;
        }
    }
    if (before.w <= 0.0) {
        return vec2(0.0);
    }
    vec2 v = (ndc - before.xy / before.w) * u_shutter;
    float aspect = u_tan_half_fov.x / u_tan_half_fov.y;
    float len = length(v * vec2(aspect, 1.0));
    // NDC spans 2 across the height.
    return v * min(1.0, 2.0 * BLUR_MAX / max(len, 1e-6));
}

vec3 motion_blur(vec3 c, vec2 uv) {
    float z = view_distance(uv);
    vec2 v = smear(v_ndc, z) * 0.5 * u_uv_scale;
    float pixels = length(v / u_texel);
    if (pixels < 1.0) {
        return c;
    }
    // A different start for each pixel turns banding into fine grain.
    float start = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    vec3 sum = c * c;
    float n = 1.0;
    for (int i = 0; i < BLUR_TAPS; i++) {
        vec2 at = clamp(uv + v * ((float(i) + start) / float(BLUR_TAPS) - 0.5), vec2(0.0), u_uv_scale);
        // Something much nearer moves its own way: keep the jet and the
        // cockpit from smearing over what lies behind them.
        float keep = step(0.6 * z, view_distance(at));
        vec3 s = scene_at(at);
        // Squares stand in for linear light, so highlights stay bright.
        sum += s * s * keep;
        n += keep;
    }
    return mix(c, sqrt(sum / n), smoothstep(1.0, 3.0, pixels));
}
#endif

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

// The look of the eclipse film: black blacks, cold light, the warm horizon
// kept, and a little grain that changes 24 times a second.
vec3 film_look(vec3 c) {
    float l = luma(c);
    vec3 cold = mix(vec3(l), c, 0.55 + 0.45 * smoothstep(0.02, 0.22, c.r - c.b)) * vec3(0.92, 0.99, 1.08);
    vec3 hard = clamp(cold * 1.06 - 0.05, 0.0, 1.0);
    hard = mix(hard, hard * hard * (3.0 - 2.0 * hard), 0.75);
    hard *= 1.0 - 0.22 * dot(v_ndc, v_ndc) * 0.5;
    highp vec2 at = floor(gl_FragCoord.xy * 0.6) + floor(u_film.y * 24.0) * vec2(17.0, 59.0);
    highp float n = fract(52.9829189 * fract(dot(at, vec2(0.06711056, 0.00583715))) + sin(dot(mod(at, 256.0), vec2(1.29898, 7.8233))) * 43.7585);
    hard += (n - 0.5) * 0.05 * (1.0 - 0.6 * l);
    return mix(c, clamp(hard, 0.0, 1.0), u_film.x);
}

void main() {
    vec2 uv = (v_ndc * 0.5 + 0.5) * u_uv_scale;
#ifdef CANOPY
    float outside = step(COCKPIT_DEPTH, depth_at(uv));
    vec3 water = vec3(0.0);
    if (outside > 0.0) {
        water = canopy_drops(v_ndc);
        vec2 bent = clamp(uv + (canopy_shift(v_ndc) + water.xy) * 0.5 * u_uv_scale, vec2(0.0), u_uv_scale);
        // What the cockpit hides cannot be seen beside it, and anti-aliasing
        // must not mix its edge in, so there the world is left as it is.
        vec2 o = 1.6 * u_texel;
        float nearest = min(min(depth_at(bent + o), depth_at(bent - o)),
                            min(depth_at(bent + vec2(o.x, -o.y)), depth_at(bent + vec2(-o.x, o.y))));
        if (nearest >= COCKPIT_DEPTH) {
            uv = bent;
        }
    }
#endif
    vec3 c;
    if (u_mode > 2.5) {
        c = fxaa(uv);
    } else if (u_mode > 1.5) {
        c = scene_at(uv);
    } else if (u_mode > 0.5) {
        c = fxaa(uv);
    } else {
        c = scene_at(uv);
    }
    if (u_sharpen > 0.0) {
        c = sharpened(c, uv);
    }
#ifdef MOTION_BLUR
    c = motion_blur(c, uv);
#endif
    if (u_mode > 2.5) {
        c = grade(c);
    }
#ifdef CANOPY
    c = on_drops(c, water);
    c = sun_glare(c, v_ndc, outside);
#endif
    if (u_film.x > 0.0) {
        c = film_look(c);
    }
    frag_color = vec4(c, 1.0);
}
