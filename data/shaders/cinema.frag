// Cinema mode in the final pass: a wide lens, its glare, and the grade and
// grain of a film. Put in front of post.frag by CINEMA. `cinema.rs` has the
// same lens. All strengths are set by eye.

#ifdef CINEMA
uniform vec3 u_lens;       // barrel, aspect squared, 1 / (that + 1)
uniform vec3 u_lens_sun;   // colour times strength, 0 without sun
uniform sampler2D u_glow;
#ifndef CANOPY
uniform vec2 u_glass_tan;  // tangents of half the field of view
uniform vec3 u_sun_cam;    // towards the sun, camera axes
flat in float v_sun_seen;  // part of the sun that nothing hides
#endif

// Square of the distance from the middle of the screen, 1 in the corners.
float lens_r2(vec2 p) {
    return (p.x * p.x * u_lens.y + p.y * p.y) * u_lens.z;
}

// The place in the drawn picture that the lens shows at `p`, both in NDC.
vec2 through_lens(vec2 p) {
    return p * (1.0 + u_lens.x * lens_r2(p)) / (1.0 + u_lens.x);
}

// The sun in the lens at `ndc` of the drawn picture: a halo, a flat streak as
// wide film lenses have it, and faint images of the iris.
vec3 lens_glare(vec2 ndc) {
    if (v_sun_seen <= 0.0 || u_sun_cam.z < 0.05) {
        return vec3(0.0);
    }
    vec2 aspect = vec2(u_glass_tan.x / u_glass_tan.y, 1.0);
    vec2 sun = u_sun_cam.xy / (u_sun_cam.z * u_glass_tan) * aspect;
    vec2 at = ndc * aspect;
    vec2 d = at - sun;
    float r = length(d);
#ifdef CANOPY
    // The canopy has put its own veil there.
    float halo = 0.20 * exp(-r * 5.0);
#else
    float halo = 0.55 * exp(-r * 6.0) + 0.05 * exp(-r * 1.6);
#endif
    float streak = 0.80 * exp(-abs(d.x) * 1.5) * exp(-abs(d.y) * 75.0)
                 + 0.16 * exp(-abs(d.x) * 0.9) * exp(-abs(d.y) * 22.0);
    vec3 light = halo * u_lens_sun + streak * mix(u_lens_sun, vec3(0.62, 0.80, 1.0) * u_lens_sun.g, 0.55);
    light += vec3(0.050, 0.036, 0.018) * smoothstep(0.115, 0.085, length(at + 0.45 * sun)) * u_lens_sun;
    light += vec3(0.014, 0.030, 0.036) * smoothstep(0.235, 0.205, length(at + 0.95 * sun)) * u_lens_sun;
    light += vec3(0.040, 0.030, 0.034) * smoothstep(0.050, 0.034, length(at - 0.42 * sun)) * u_lens_sun;
    return light * v_sun_seen;
}

// Dark, plain and hard, in display space. What is dark already is not made
// darker, so that a jet at night can still be found, and the sun, flames and
// their glare keep all of their light.
vec3 cinema_grade(vec3 c, float r2) {
    float l = dot(c, vec3(0.299, 0.587, 0.114));
    float glare = smoothstep(0.70, 0.95, l);
    float day = smoothstep(0.08, 0.40, l);
    c = mix(vec3(l), c, mix(0.70, 1.0, glare));
    c = mix(c, c * c * (3.0 - 2.0 * c), 0.45 * mix(0.35, 1.0, day));
    c *= 1.0 - 0.15 * day * (1.0 - glare);
    c *= mix(vec3(0.95, 1.0, 1.035), vec3(1.025, 1.0, 0.95), smoothstep(0.12, 0.70, l));
    c *= 1.0 - mix(0.18, 0.30, day) * (1.0 - glare) * r2;
    return clamp(c, 0.0, 1.0);
}
#endif

uniform highp vec2 u_grain;  // number of the picture, pixels to a grain; 0 for none

vec3 with_grain(vec3 c) {
    if (u_grain.y <= 0.0) {
        return c;
    }
    highp vec2 cell = floor(gl_FragCoord.xy / u_grain.y) + u_grain.x * vec2(7.0, 13.0);
    highp vec3 p = fract(cell.xyx * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yzx + 33.33);
    float n = fract((p.x + p.y) * p.z);
    float l = dot(c, vec3(0.299, 0.587, 0.114));
    return clamp(c + (n - 0.5) * 0.036 * (1.0 - 0.6 * l), 0.0, 1.0);
}
