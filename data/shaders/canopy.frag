// The canopy between the pilot's eye and the world: its curve and slight
// waviness bend what is outside, and the sun glares in it. Put in front of
// post.frag by CANOPY. Lengths in metres, in cockpit axes (+X left, +Y up,
// +Z forward) from the design eye point; `canopy.rs` has the same shape.

uniform mat3 u_to_cockpit;     // camera axes (right, up, ahead) to cockpit axes
uniform vec3 u_eye;            // the eye's offset from the design eye point
uniform vec2 u_glass_tan;      // tangents of half the field of view
uniform vec4 u_hud_rect;       // HUD glass on screen: centre and half size, NDC
uniform vec3 u_bend;           // most shift as a part of the height, waviness, bow
uniform vec3 u_sun_cam;        // towards the sun, camera axes
uniform vec2 u_sun_glass;      // where the sun's light meets the glass
uniform vec3 u_glare;          // colour times strength, 0 without sun
uniform vec3 u_drops;          // water: amount, how fast it streams, way it ran

flat in float v_sun_seen;      // part of the sun that nothing hides

const vec3 CANOPY_CENTRE = vec3(0.0, -0.284, 0.0);
const vec3 CANOPY_AXES = vec3(0.418, 0.519, 1.32);
// Depth below this is the cockpit (its far end maps to 0.85).
const float COCKPIT_DEPTH = 0.852;
// How strongly the curve bends light, by eye: real canopies bend far less.
const float CURVE = 0.010;

vec3 canopy_hit(vec3 d) {
    vec3 o = (u_eye - CANOPY_CENTRE) / CANOPY_AXES;
    vec3 v = d / CANOPY_AXES;
    float a = dot(v, v);
    float b = dot(o, v);
    float c = min(dot(o, o) - 1.0, 0.0);
    return u_eye + d * ((-b + sqrt(b * b - a * c)) / a);
}

// Place on the glass: along the arc from side to side, and forward.
vec2 on_glass(vec3 p) {
    return vec2(atan(p.x, p.y - CANOPY_CENTRE.y) * 0.45, p.z);
}

// Share of the bending at `ndc`: none within the HUD glass, whose symbols are
// not bent with the world, and all of it some way outside.
float away_from_hud(vec2 ndc) {
    vec2 aspect = vec2(u_glass_tan.x / u_glass_tan.y, 1.0);
    vec2 out_by = max(abs(ndc - u_hud_rect.xy) - u_hud_rect.zw, 0.0) * aspect;
    return smoothstep(0.0, 0.45, length(out_by));
}

// Shift of the outside picture at `ndc`, in NDC.
vec2 canopy_shift(vec2 ndc) {
    float share = away_from_hud(ndc);
    if (share <= 0.0) {
        return vec2(0.0);
    }
    vec3 ray = vec3(ndc * u_glass_tan, 1.0);
    vec3 d = normalize(u_to_cockpit * ray);
    vec3 p = canopy_hit(d);
    vec3 n = normalize((p - CANOPY_CENTRE) / (CANOPY_AXES * CANOPY_AXES));
    float cos_i = max(dot(d, n), 0.22);
    vec3 slope = (d - n * dot(d, n)) / cos_i;
    slope /= 1.0 + 0.4 * length(slope);

    vec2 q = on_glass(p);
    // The windscreen ahead of the bow is another pane, flatter and bent on
    // its own, so the picture jumps a little at the bow.
    float bow = u_bend.z - 0.20 * clamp((p.y - CANOPY_CENTRE.y) / CANOPY_AXES.y, 0.0, 1.0);
    float ahead = step(bow, p.z);
    q += ahead * vec2(0.31, 0.17);
    float curve = CURVE * (1.0 - 0.45 * ahead);

    vec2 wave = vec2(sin(q.x * 21.0 + 1.9 * sin(q.y * 8.0 + 1.0)),
                     sin(q.y * 17.0 + 1.6 * sin(q.x * 12.0 + 0.5)));
    vec3 along = normalize(vec3(0.0, 0.0, 1.0) - n * n.z + vec3(1e-4, 0.0, 0.0));
    vec3 across = cross(n, along);
    vec3 bent = d + curve * slope
              + u_bend.y * (across * wave.x + along * wave.y) / sqrt(cos_i);

    vec3 cam = bent * u_to_cockpit;  // the transpose turns back
    vec2 shift = cam.xy / (max(cam.z, 0.05) * u_glass_tan) - ndc;
    // Never more than the limit, reached softly. NDC spans 2 over the height.
    vec2 heights = shift * 0.5 * vec2(u_glass_tan.x / u_glass_tan.y, 1.0);
    return share * shift / (1.0 + length(heights) / u_bend.x);
}

vec3 drop_noise(vec2 cell) {
    vec3 p = fract(vec3(cell.xyx) * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.xxy + p.yzz) * p.zyx);
}

// Drops in a lattice of `cell` metres that has crept `run` metres aft: xy how
// they tilt the glass, z how much of the pixel they cover.
vec3 drops_in(vec2 q, vec2 cell, float run, float share) {
    vec2 g = vec2(q.x, q.y + run) / cell;
    vec2 id = floor(g);
    // The pattern has to repeat with the way the water ran (canopy.rs).
    id.y = mod(id.y, floor(5.76 / cell.y + 0.5));
    vec3 n = drop_noise(id);
    if (n.z > share) {
        return vec3(0.0);
    }
    float size = 0.45 + 0.55 * n.z / max(share, 1e-3);
    vec2 v = (fract(g) - 0.5 - 0.22 * (n.xy - 0.5)) / (0.36 * size);
    // A tail towards the front, where the drop came from.
    v.x *= 1.0 + 0.5 * max(v.y, 0.0);
    float r2 = dot(v, v);
    return r2 >= 1.0 ? vec3(0.0) : vec3(v, 1.0) * smoothstep(1.0, 0.55, r2);
}

// All water at `ndc`: xy shift of the picture in NDC, z cover.
vec3 canopy_drops(vec2 ndc) {
    if (u_drops.x <= 0.01) {
        return vec3(0.0);
    }
    vec2 q = on_glass(canopy_hit(normalize(u_to_cockpit * vec3(ndc * u_glass_tan, 1.0))));
    // Wind draws the drops out into short streaks.
    float drawn = floor(1.0 + 3.0 * u_drops.y + 0.5);
    float share = 0.55 * u_drops.x;
    vec3 a = drops_in(q, vec2(0.0100, 0.0120 * drawn), u_drops.z, share);
    vec3 b = drops_in(q + 0.37, vec2(0.0055, 0.0064 * drawn), 0.0, 0.8 * share);
    vec3 water = a.z > 0.0 ? a : b;
    // A drop is a small lens: it shows the world turned over.
    return vec3(-0.050 * water.xy, water.z);
}

// Drops have a dark rim at the bottom and a glint of the sky at the top.
vec3 on_drops(vec3 c, vec3 water) {
    float up = -water.y * 20.0;
    return c * (1.0 + water.z * 0.16 * clamp(up, -1.0, 1.0)) + 0.035 * water.z;
}

// Glare of the sun over `c`: a veil in the eye, over everything, and a streak
// and two ghost images on the glass.
vec3 sun_glare(vec3 c, vec2 ndc, float outside) {
    float seen = v_sun_seen;
    if (seen <= 0.0) {
        return c;
    }
    vec3 ray = normalize(vec3(ndc * u_glass_tan, 1.0));
    float a = length(ray - u_sun_cam);
    float veil = 0.50 * exp(-a * 5.5) + 0.20 * exp(-a * 1.5);
    veil *= mix(0.55, 1.0, outside);

    float on_pane = 0.0;
    if (outside > 0.0) {
        vec2 g = on_glass(canopy_hit(normalize(u_to_cockpit * ray)));
        vec2 off = g - u_sun_glass;
        // Wiping leaves fine scratches along the canopy, so light spreads
        // across it. The streak is widest where it starts.
        float streak = exp(-abs(off.x) * 4.5) * exp(-off.y * off.y * 1800.0)
                     + 0.35 * exp(-abs(off.x) * 2.2) * exp(-off.y * off.y * 160.0);
        // Light caught between the faces leaves lower and farther aft.
        vec2 first = g - vec2(u_sun_glass.x * 0.80, u_sun_glass.y - 0.11);
        vec2 second = g - vec2(u_sun_glass.x * 0.55, u_sun_glass.y - 0.25);
        float ghosts = 0.24 * smoothstep(0.026, 0.004, length(first))
                     + 0.09 * smoothstep(0.050, 0.015, length(second));
        on_pane = 0.42 * streak + ghosts;
    }
    vec3 light = u_glare * seen * (veil + on_pane);
    light = min(light, vec3(0.78));
    return 1.0 - (1.0 - c) * (1.0 - light);
}
