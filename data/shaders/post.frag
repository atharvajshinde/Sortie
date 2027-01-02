// Final full-screen pass from the offscreen scene image (display-encoded
// colour) to the output. Mode 0: plain copy. Mode 1: fast approximate
// anti-aliasing (blend along the local edge direction where luma contrast
// is high). Mode 3: anti-aliasing plus the High-tier grade. MOTION_BLUR adds
// blur along the path each pixel took since the last frame. CANOPY looks
// through canopy.frag, CINEMA through the lens of cinema.frag, whose grade then
// takes the place of the High one. At a reduced 3D resolution this runs at that size, then
// fsr1_easu.frag stretches the picture, and UPSCALED sharpens it at full size and
// adds the grain, which must not be stretched.

in vec2 v_ndc;
#ifdef DLSS_INPUTS
out vec4 frag_color[3];
uniform vec2 u_jitter;
uniform int u_reset;
#else
out vec4 frag_color;
#endif

uniform sampler2D u_scene;
uniform vec2 u_texel;     // 1 / scene size in pixels
uniform vec2 u_uv_scale;  // part of the scene texture that holds the image
uniform float u_mode;
#ifdef UPSCALED
uniform float u_sharpen;  // 1 is the most
#endif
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
uniform vec3 u_jet_center[MAX_JETS];
uniform vec3 u_jet_half[MAX_JETS];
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
    vec4 here = texture(u_scene, min(uv, u_uv_scale - 0.5 * u_texel));
    vec3 m = here.rgb;
    // A screen of the cockpit: its letters are finer than the edges this
    // looks for, and would run together.
    if (here.a < 0.1) {
        return m;
    }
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
        if (all(lessThan(abs(local - u_jet_center[i]), u_jet_half[i]))) {
            before = u_jet_prev[i] * vec4(local, 1.0);
            break;
        }
    }
    if (before.w <= 0.0) {
        return vec2(0.0);
    }
#ifdef DLSS_INPUTS
    return before.xy / before.w - ndc;
#else
    vec2 v = (ndc - before.xy / before.w) * u_shutter;
    float aspect = u_tan_half_fov.x / u_tan_half_fov.y;
    float len = length(v * vec2(aspect, 1.0));
    // NDC spans 2 across the height.
    return v * min(1.0, 2.0 * BLUR_MAX / max(len, 1e-6));
#endif
}

vec3 motion_blur(vec3 c, vec2 uv, vec2 ndc) {
    float z = view_distance(uv);
    vec2 v = smear(ndc, z) * 0.5 * u_uv_scale;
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
        float z_at = view_distance(at);
        // Reject taps across large depth jumps in either direction so foreground
        // aircraft neither smear onto the sky nor let distant sky bleed through wing tips.
        float keep = step(0.6 * z, z_at) * step(0.6 * z_at, z);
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

#ifdef UPSCALED
void main() {
    frag_color = vec4(with_grain(rcas(u_scene, u_sharpen)), 1.0);
}
#else
#ifdef CINEMA
// The lens is not quite sharp towards the edges: a very short blur away from
// the middle.
vec3 lens_blur(vec3 c, vec2 uv, float r2) {
    float share = smoothstep(0.30, 1.0, r2);
    // The screens of the cockpit, marked by their alpha, have to stay readable.
    if (share <= 0.0 || texture(u_scene, uv).a < 0.1) {
        return c;
    }
    vec2 way = (uv - 0.5 * u_uv_scale) * 0.0085 * share;
    vec3 sum = c * c;
    for (int i = 0; i < 4; i++) {
        vec3 s = scene_at(uv + way * (float(i) * 0.6667 - 1.0));
        sum += s * s;
    }
    return sqrt(sum * 0.2);
}
#endif

void main() {
    vec2 ndc = v_ndc;
#ifdef CINEMA
    ndc = through_lens(v_ndc);
#endif
    vec2 uv = (ndc * 0.5 + 0.5) * u_uv_scale;
#ifdef CANOPY
    float outside = step(COCKPIT_DEPTH, depth_at(uv));
    vec3 water = vec3(0.0);
    if (outside > 0.0) {
        water = canopy_drops(ndc);
        vec2 bent = clamp(uv + (canopy_shift(ndc) + water.xy) * 0.5 * u_uv_scale, vec2(0.0), u_uv_scale);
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
    } else if (u_mode > 0.5) {
        c = fxaa(uv);
    } else {
        c = scene_at(uv);
    }
#ifdef MOTION_BLUR
#ifndef DLSS_INPUTS
    c = motion_blur(c, uv, ndc);
#endif
#endif
#ifdef CINEMA
    float r2 = lens_r2(v_ndc);
    c = lens_blur(c, uv, r2);
#else
    if (abs(u_mode) > 2.5) {
        c = grade(c);
    }
#endif
#ifdef CANOPY
    c = on_drops(c, water);
    c = sun_glare(c, ndc, outside);
#endif
#ifdef CINEMA
    vec3 glow = texture(u_glow, ndc * 0.5 + 0.5).rgb;
    vec3 light = min(0.55 * glow * glow + lens_glare(ndc), vec3(0.85));
    c = 1.0 - (1.0 - c) * (1.0 - light);
    c = with_grain(cinema_grade(c, r2));
#endif
#ifdef DLSS_INPUTS
    frag_color[0] = vec4(c, 1.0);
    frag_color[1] = vec4(depth_at(uv));
    vec2 pixels = u_uv_scale / u_texel;
    vec2 unjittered = ndc - 2.0 * u_jitter / pixels;
    vec2 velocity = u_reset != 0 ? vec2(0.0) : smear(unjittered, view_distance(uv)) * (0.5 * pixels);
    frag_color[2] = vec4(velocity, 0.0, 0.0);
#else
    frag_color = vec4(c, 1.0);
#endif
}
#endif
