// Terrain surface: satellite colour as a tint from afar, materials close up
// (ground.frag), pre-baked slope normals and horizon AO, water with fresnel
// sky-cube reflection and sun glint, and shared aerial perspective.

in vec3 v_rel_pos;
in vec2 v_uv;
in vec2 v_world_xz;
out vec4 frag_color;

uniform sampler2D u_macro;      // sRGB satellite albedo; alpha = material class
uniform sampler2D u_surface;    // normal x, normal z, horizon AO
uniform samplerCube u_sky_cube; // sRGB-encoded sky environment
#ifdef HD_TILE
// A tile of a pack over this piece of ground (hd_tiles.rs).
uniform mediump sampler2DArray u_hd_colour;
uniform mediump sampler2DArray u_hd_slope;
uniform vec4 u_hd_rect; // corner_x, corner_z, 1 / side_m, layer
// HD_INNER: scale and offset inside the borders, colour then slopes.
// HD_COLOUR: the pack has colour as well as shape.
#endif
uniform float u_surface_texels; // surface texels per side (one per height sample)
uniform float u_camera_alt_m;   // camera altitude MSL, for height tint
#ifdef CLOUD_SHADOWS
uniform sampler2D u_clouds; // r: root of how high the clouds reach, repeating
uniform float u_clouds_depth_m; // height that the map stores as 1
uniform vec4 u_clouds_rect; // origin_x, origin_z, 1 / side_m, shadow strength
uniform vec3 u_clouds_ray;  // x and z towards the sun per metre up, height that casts the shadow
#ifdef RICH
uniform sampler2D u_sun_map; // 1 = past the mountains, now (r) and one sun step on (g)
uniform vec4 u_sun_map_rect; // origin_x, origin_z, 1 / extent_m, blend from r to g
#endif
#endif
#ifdef DUAL_MAPS
uniform sampler2D u_core_macro;      // core sRGB satellite albedo + material alpha
uniform sampler2D u_core_surface;    // core normal x, normal z, horizon AO
uniform float u_core_surface_texels; // core surface texels per side
uniform vec4 u_core_uv_rect;         // core origin_x, origin_z, 1 / core_extent_m, unused
#endif
#ifdef AIRCRAFT_SHADOW
uniform sampler2D u_ac_shadow; // aircraft silhouette seen from the sun
uniform mat4 u_ac_light;       // camera-relative metres -> mask clip space
uniform vec4 u_ac_center;      // aircraft centre (camera-relative), mask half-width
#endif
// First airfield: runway midpoint (world x, z), unit direction of its
// heading, (length, width) in metres, and the designator digits (tens,
// units) for the end landed on along the heading, then for the reciprocal
// end; tens < 0 means a single digit. Only programs with AIRFIELD draw it:
// it is half of all the code here, and with it no graphics chip we know can
// shade 16 pixels at once.
uniform vec2 u_rwy_center;
uniform vec2 u_rwy_dir;
uniform vec2 u_rwy_size;
uniform vec4 u_rwy_digits;

#ifndef SNOW_FROM_M
// Heights between which lasting snow begins, metres. Maps in the north put
// theirs in front of this file.
#define SNOW_FROM_M 2550.0
#define SNOW_FULL_M 2850.0
#endif
const float WATER_F0 = 0.02;

const float AIRFIELD_FAR_M = 5000.0;
// TAXI_OFFSET_M, APRON_NEAR_M, STAND_M and the rest of the base's layout are
// put in front of this file from crates/sortie-core/src/airfield.rs.

// Exact box filter of the band [lo, hi] over a pixel footprint fw: a
// one-pixel edge up close, and the true covered fraction when the band is
// smaller than a pixel, so markings grey out instead of shimmering.
float band(float x, float lo, float hi, float fw) {
    float h = 0.5 * fw;
    return max(min(hi, x + h) - max(lo, x - h), 0.0) / fw;
}

float rect(vec2 p, vec2 lo, vec2 hi, vec2 fw) {
    return band(p.x, lo.x, hi.x, fw.x) * band(p.y, lo.y, hi.y, fw.y);
}

// Running integral of a stripe pattern that is on for the first `duty` of
// every `period`.
float stripe_integral(float x, float period, float duty) {
    return floor(x / period) * duty + min(x - floor(x / period) * period, duty);
}

// Box-filtered periodic stripes.
float stripes(float x, float period, float duty, float fw) {
    float h = 0.5 * fw;
    return (stripe_integral(x + h, period, duty) - stripe_integral(x - h, period, duty)) / fw;
}

// Runway designator digit in a 6 m x 18 m cell (x across, y away from the
// threshold), drawn as seven 1.5 m segments, the way painted numbers are
// blocky in practice.
float digit(float d, vec2 p, vec2 fw) {
    int n = int(d + 0.5);
    const float W = 6.0;
    const float H = 18.0;
    const float S = 1.5;
    if (n == 1) {
        return rect(p, vec2(0.5 * (W - S), 0.0), vec2(0.5 * (W + S), H), fw);
    }
    // Bits: 0 top, 1 upper right, 2 lower right, 3 bottom, 4 lower left,
    // 5 upper left, 6 middle ("top" is the far end of the cell).
    int bits = 0x3F;
    if (n == 2) bits = 0x5B;
    else if (n == 3) bits = 0x4F;
    else if (n == 4) bits = 0x66;
    else if (n == 5) bits = 0x6D;
    else if (n == 6) bits = 0x7D;
    else if (n == 7) bits = 0x07;
    else if (n == 8) bits = 0x7F;
    else if (n == 9) bits = 0x6F;
    float m = 0.0;
    float mid = 0.5 * H;
    if ((bits & 1) != 0) m = max(m, rect(p, vec2(0.0, H - S), vec2(W, H), fw));
    if ((bits & 2) != 0) m = max(m, rect(p, vec2(W - S, mid), vec2(W, H), fw));
    if ((bits & 4) != 0) m = max(m, rect(p, vec2(W - S, 0.0), vec2(W, mid), fw));
    if ((bits & 8) != 0) m = max(m, rect(p, vec2(0.0, 0.0), vec2(W, S), fw));
    if ((bits & 16) != 0) m = max(m, rect(p, vec2(0.0, 0.0), vec2(S, mid), fw));
    if ((bits & 32) != 0) m = max(m, rect(p, vec2(0.0, mid), vec2(S, H), fw));
    if ((bits & 64) != 0) m = max(m, rect(p, vec2(0.0, mid - 0.5 * S), vec2(W, mid + 0.5 * S), fw));
    return m;
}

// Pavement tone in slabs of `size` metres; fades out when they are smaller
// than a pixel.
float slab_tone(vec2 p, vec2 size, vec2 fw) {
    vec2 k = fw / size;
    float fade = 1.0 - smoothstep(0.4, 1.0, max(k.x, k.y));
    return fade > 0.0 ? (cell_noise(floor(p / size)) - 0.5) * fade : 0.0;
}

// The painted lines of the taxi routes (sortie_sim::airfield): turns of 20 m
// radius from the taxiway to a stand, and between a link and what it joins.
const float TURN_M = 20.0;

// Band 2 * `half_m` wide along the quarter circle that joins the lines x = 0
// and y = 0 on the side of positive `p`.
float turn_line(vec2 p, float half_m, float fw) {
    if (p.x < -half_m || p.y < -half_m || p.x > TURN_M || p.y > TURN_M) {
        return 0.0;
    }
    return band(length(p - vec2(TURN_M)) - TURN_M, -half_m, half_m, fw);
}

#ifdef CLOUD_SHADOWS
// Wear of concrete and asphalt from a few metres away, on Medium and High.
// Every part fades out before it is smaller than a pixel.

// Wandering cracks, about one to a slab of `size` metres, in `share` of them.
float cracks(vec2 p, float size, float share, float fw) {
    vec2 c = floor(p / size);
    float pick = cell_noise(c + 3.0);
    if (pick > share || fw > 0.08) {
        return 0.0;
    }
    vec2 q = p - c * size;
    float turn = 6.2832 * cell_noise(c + 11.0);
    vec2 d = vec2(cos(turn), sin(turn));
    float along = dot(q - 0.5 * size, d);
    float off = dot(q - 0.5 * size, vec2(-d.y, d.x));
    off += 0.5 * (soft_noise(vec2(along * 0.9, pick * 90.0)) - 0.5) * 2.0
        + 0.16 * (soft_noise(vec2(along * 5.0, pick * 50.0)) - 0.5);
    float wide = 0.006 + 0.012 * soft_noise(vec2(along * 1.7, 4.0));
    float len = 1.0 - smoothstep(0.30 * size, 0.42 * size, abs(along));
    return band(off, -wide, wide, fw) * len * (1.0 - smoothstep(0.03, 0.08, fw));
}

// Sealant in the joints of slabs `size` wide: a dark strip with ragged
// edges, weeds in some of it.
vec3 joints_close(vec3 col, vec2 p, float size, float fw, float weeds) {
    float near = 1.0 - smoothstep(0.02, 0.10, fw);
    if (near <= 0.0) {
        return col;
    }
    vec2 e = abs(fract(p / size + 0.5) - 0.5) * size;
    float d = min(e.x, e.y);
    float along = e.x < e.y ? p.y : p.x;
    float rag = 0.010 * soft_noise(vec2(along * 9.0, floor(p.x / size) + floor(p.y / size)));
    float seal = band(d, -1.0, 0.012 + rag, fw);
    // Chipped and paler beside it.
    float lip = band(d, 0.0, 0.05 + 0.05 * soft_noise(p * 6.0), fw);
    col *= 1.0 + near * 0.10 * lip;
    col = mix(col, vec3(0.030, 0.030, 0.031), near * seal);
    float tuft = smoothstep(0.62, 0.85, soft_noise(vec2(along * 1.3, 7.0)) + 0.35 * soft_noise(p * 23.0) - 0.2);
    float leaf = 1.0 - smoothstep(0.02, 0.09, d + 0.05 * soft_noise(p * 31.0));
    return mix(col, vec3(0.085, 0.105, 0.040), near * weeds * tuft * leaf);
}

// Old spills and tyre marks where vehicles stop and turn.
float spots(vec2 p, float cell, float share, vec2 fw) {
    vec2 c = floor(p / cell);
    float pick = cell_noise(c + 17.0);
    if (pick > share) {
        return 0.0;
    }
    vec2 at = (c + 0.3 + 0.4 * vec2(cell_noise(c + 5.0), cell_noise(c + 9.0))) * cell;
    float r = cell * (0.05 + 0.12 * cell_noise(c + 2.0));
    float d = length((p - at) * vec2(1.0, 0.75)) + r * (soft_noise(p * 1.7) + 0.5 * soft_noise(p * 6.1) - 0.75);
    return (1.0 - smoothstep(0.25 * r, r, d)) * (0.5 + 0.5 * soft_noise(p * 9.0)) * (1.0 - smoothstep(0.3, 1.2, max(fw.x, fw.y)));
}
#endif

// Grounds east of the apron: pads, roads, the vehicle park and packed gravel.
// The base, and with it the layout of Srinagar, was moved.
bool srinagar() {
    return u_base.z != 0.0;
}

// Links between runway and taxiway at `y` along the runway: pavement in x,
// their centrelines in y.
vec2 links(float y, float fw) {
    if (srinagar()) {
        vec2 on = vec2(0.0);
        for (int i = 0; i < LINKS; i++) {
            float d = abs(y - LINK[i].x);
            on = max(on, vec2(band(d, -1.0, LINK[i].y, fw), band(d, -0.15, 0.15, fw)));
        }
        return on;
    }
    float at = CONNECTOR_AT_LENGTH * u_rwy_size.x;
    return vec2(max(band(y, -CONNECTOR_HALF_M, CONNECTOR_HALF_M, fw),
                    band(abs(y), at - CONNECTOR_HALF_M, at + CONNECTOR_HALF_M, fw)),
                max(band(y, -0.15, 0.15, fw), band(abs(y), at - 0.15, at + 0.15, fw)));
}

// How far from the runway's middle the last link of this end lies.
float end_link(float y) {
    return srinagar() ? (y < 0.0 ? -END_LINKS.x : END_LINKS.y) : CONNECTOR_AT_LENGTH * u_rwy_size.x;
}

// Returns linear albedo and coverage. `lp` is a place on the standard base.
vec4 base_grounds(vec2 lp, vec2 fw, float g) {
    const vec3 ASPHALT = vec3(0.105, 0.104, 0.102);
    const vec3 CONCRETE = vec3(0.30, 0.29, 0.27);
    const vec3 GRAVEL = vec3(0.235, 0.205, 0.165);
    const vec3 PAINT = vec3(0.60, 0.60, 0.57);
    float inside = min(min(lp.x - 213.0, BASE_FAR_M - 4.0 - lp.x), min(lp.y + 436.0, 544.0 - lp.y));
    if (inside < -14.0 && lp.x < BASE_FAR_M) {
        return vec4(0.0);
    }
    // Pads belong to buildings, which the layout may have put elsewhere.
    vec3 from = srinagar() ? block_source(lp) : vec3(lp, 1.0);
    vec2 pp = from.xy;
    float q = abs(lp.y);
    float pq = abs(pp.y);
    float pad;
    float road;
    float lot = 0.0;
    // West of the service road, along it, and east of it, so that each
    // pixel only pays for the shapes it can touch.
    if (lp.x < 282.0) {
        // Pads joining the apron to the shelters, hangars and tower.
        pad = max(band(lp.x, 215.0, 233.0, fw.x) * max(band(pq, 217.0, 308.0, fw.y), band(pq, 86.0, 160.0, fw.y)),
                  rect(pp, vec2(215.0, -26.0), vec2(266.0, 20.0), fw));
        road = band(q, 181.0, 189.0, fw.y);
    } else if (lp.x < 294.0) {
        pad = max(band(pp.y, 18.0, 62.0, fw.y), band(pp.y, 412.0, 512.0, fw.y)) * band(lp.x, 292.0, 300.0, fw.x);
        road = rect(lp, vec2(284.0, -430.0), vec2(292.0, 540.0), fw);
        road = max(road, band(lp.x, 270.0, 284.0, fw.x) * band(q, 181.0, 189.0, fw.y));
        road = max(road, band(lp.x, 292.0, 300.0, fw.x)
            * max(max(band(lp.y, 68.0, 76.0, fw.y), band(lp.y, -90.0, -82.0, fw.y)), band(lp.y, -430.0, -422.0, fw.y)));
    } else {
        // Fire station forecourt, fuel farm and magazines.
        pad = max(rect(pp, vec2(290.0, 18.0), vec2(307.0, 62.0), fw), rect(pp, vec2(290.0, 412.0), vec2(358.0, 512.0), fw));
        pad = max(pad, rect(pp, vec2(325.0, -406.0), vec2(336.0, -318.0), fw));
        road = band(lp.x, 290.0, 452.0, fw.x) * band(lp.y, 68.0, 76.0, fw.y);
        road = max(road, band(lp.x, 290.0, 399.0, fw.x) * band(lp.y, -90.0, -82.0, fw.y));
        road = max(road, rect(lp, vec2(391.0, -165.0), vec2(399.0, 226.0), fw));
        road = max(road, rect(lp, vec2(318.0, -430.0), vec2(326.0, -318.0), fw));
        road = max(road, rect(lp, vec2(290.0, -430.0), vec2(326.0, -422.0), fw));
        lot = rect(lp, vec2(346.0, 78.0), vec2(392.0, 152.0), fw);
        // Its way in, the radar's pad and the gate's forecourt.
        road = max(road, rect(lp, vec2(364.0, 75.0), vec2(374.0, 79.0), fw));
        road = max(road, rect(lp, vec2(436.0, 60.0), vec2(448.0, 84.0), fw));
        pad = max(pad, rect(lp, vec2(420.0, 132.0), vec2(436.0, 148.0), fw));
    }
    pad *= from.z;
    // Packed gravel between everything, breaking up at its edges.
    float gravel = 0.72 * smoothstep(-2.0, 10.0, inside + 7.0 * g);
    vec3 col = GRAVEL * (1.0 + 0.30 * g);
    if (pad > 0.0) {
        float tone = slab_tone(lp, vec2(6.0, 6.0), fw);
        float joints = max(stripes(lp.x, 6.0, 0.18, fw.x), stripes(lp.y, 6.0, 0.18, fw.y));
        col = mix(col, CONCRETE * (1.0 + 0.10 * g + 0.14 * tone) * (1.0 - 0.18 * joints), pad);
    }
    float tar = max(road, lot);
    col = mix(col, ASPHALT * (1.0 + 0.22 * g), tar);
    if (tar > 0.0) {
        // Dashed centre line of the service road and the bays for lorries,
        // 5 m wide in two rows.
        float paint = band(lp.x, 287.92, 288.08, fw.x) * stripes(lp.y, 9.0, 3.0, fw.y) * road;
        float bays = band(lp.x, 349.5, 358.5, fw.x) + band(lp.x, 380.5, 389.5, fw.x);
        paint = max(paint, min(bays, 1.0) * band(lp.y, 83.9, 149.1, fw.y) * stripes(lp.y - 83.94, 5.0, 0.12, fw.y) * lot);
        paint = max(paint, (band(lp.x, 363.9, 364.02, fw.x) + band(lp.x, 373.98, 374.1, fw.x)) * band(lp.y, 84.0, 149.0, fw.y) * stripes(lp.y, 3.0, 1.5, fw.y) * lot);
        // Stop line before the gate.
        paint = max(paint, band(lp.x, 429.8, 430.2, fw.x) * band(lp.y, 68.4, 71.8, fw.y) * road);
#ifdef CLOUD_SHADOWS
        col *= 1.0 - 0.45 * spots(lp, 5.0, 0.55, fw) * max(lot, 0.4);
        col *= 1.0 - 0.55 * cracks(lp, 9.0, 0.55, max(fw.x, fw.y));
        paint *= 0.65 + 0.5 * soft_noise(lp * 3.1);
#endif
        col = mix(col, PAINT, clamp(paint, 0.0, 1.0) * 0.85);
    }
#ifdef CLOUD_SHADOWS
    if (pad > 0.0) {
        float f = max(fw.x, fw.y);
        col = mix(col, joints_close(col, lp - vec2(0.09), 6.0, f, 1.0), pad);
        col *= 1.0 - pad * (0.40 * cracks(lp, 6.0, 0.22, f) + 0.30 * spots(lp, 7.0, 0.30, fw));
    }
#endif
    return vec4(col, max(gravel, max(pad, tar)));
}

// The apron of the airliners at Srinagar and its two taxiways, left of the
// runway. Returns linear albedo and coverage.
vec4 civil_surface(vec2 lp, vec2 fw, float g) {
    const vec3 CONCRETE = vec3(0.30, 0.29, 0.27);
    const vec3 YELLOW = vec3(0.60, 0.40, 0.035);
    float f = max(fw.x, fw.y);
    // Distance to the outline, negative inside.
    float d2 = 1e9;
    bool odd = false;
    vec2 a = CIVIL_APRON[CIVIL - 1];
    for (int i = 0; i < CIVIL; i++) {
        vec2 b = CIVIL_APRON[i];
        vec2 e = b - a;
        vec2 w = lp - a;
        vec2 o = w - e * clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
        d2 = min(d2, dot(o, o));
        if ((a.y > lp.y) != (b.y > lp.y) && lp.x < a.x + e.x * (lp.y - a.y) / e.y) {
            odd = !odd;
        }
        a = b;
    }
    float apron = sqrt(d2) * (odd ? -1.0 : 1.0);
    float strip = 1e9;
    float line = 0.0;
    for (int i = 0; i < 4; i += 2) {
        vec2 e = CIVIL_LINK[i + 1] - CIVIL_LINK[i];
        vec2 w = lp - CIVIL_LINK[i];
        float o = length(w - e * clamp(dot(w, e) / dot(e, e), 0.0, 1.0));
        strip = min(strip, o - CIVIL_LINK_HALF_M);
        line = max(line, 1.0 - smoothstep(0.15, 0.15 + f, o));
    }
    float cover = 1.0 - smoothstep(-0.5 * f, 0.5 * f, min(apron, strip));
    float joints = max(stripes(lp.x, 7.5, 0.25, fw.x), stripes(lp.y, 7.5, 0.25, fw.y));
    vec3 col = CONCRETE * (1.0 + 0.10 * g) * (1.0 - 0.22 * joints);
    col *= 1.0 + 0.08 * slab_tone(lp, vec2(7.5), fw);
    // Double line along the edge of the apron.
    float edge = band(apron, -1.9, -1.7, f) + band(apron, -1.5, -1.3, f);
    line = max(line, edge * step(0.0, strip));
    col = mix(col, YELLOW * (0.9 + 0.2 * g), clamp(line, 0.0, 1.0) * 0.85);
    return vec4(col, cover);
}

// Runway, shoulders, taxiway, connectors and apron drawn in runway space so
// pavement edges and markings stay sharp near the ground, where the 10 m
// macro texels are a blur. Returns linear albedo and coverage (0 outside).
// `grain` is the local detail value (0..1) for wear and aggregate.
// `lp` is (across, along) in runway space and `fw` its pixel footprint,
// both computed outside any branch because derivatives need uniform flow.
vec4 airfield_surface(vec2 lp, vec2 fw, float dist, float grain) {
    float half_len = 0.5 * u_rwy_size.x;
    float half_w = 0.5 * u_rwy_size.y;
    float shoulder = half_w + 7.5;

    const vec3 ASPHALT = vec3(0.108, 0.108, 0.107);
    const vec3 ASPHALT_OLD = vec3(0.105, 0.103, 0.098);
    const vec3 CONCRETE = vec3(0.30, 0.29, 0.27);
    const vec3 PAINT = vec3(0.62, 0.62, 0.60);
    const vec3 YELLOW = vec3(0.60, 0.40, 0.035);
    const vec3 RUBBER = vec3(0.030, 0.030, 0.032);

    float g = grain * 2.0 - 1.0;
    float q = abs(lp.x);
    // Threshold-relative coordinates, upright for an aircraft landing over
    // that end: x across from its left, y inward from the threshold.
    bool low_end = lp.y < 0.0; // the end landed on along the heading
    float e = half_len - abs(lp.y);
    vec3 col;
    float cover;
    // Aggregate in the surface close to the camera.
    float grit = 0.0;
    float stain = 0.0;
#ifdef RICH
    float close = 1.0 - smoothstep(0.02, 0.12, max(fw.x, fw.y));
    if (close > 0.0) {
        grit = (soft_noise(lp * 14.0) + soft_noise(lp * 37.0) - 1.0) * close;
    }
    stain = soft_noise(lp * vec2(0.11, 0.035)) - 0.5;
#endif
    // Each branch only evaluates the features that can reach it, which
    // keeps the cost down where the airfield fills the screen.
    if (q < shoulder + 4.0) {
        // Runway: asphalt with lighter, older shoulders and blast pads.
        float on_rwy = rect(lp, vec2(-half_w, -half_len), vec2(half_w, half_len), fw);
        col = mix(ASPHALT_OLD, ASPHALT, on_rwy) * (1.0 + 0.18 * g + 0.30 * grit + 0.22 * stain);
        // Paving lanes 7.5 m wide, laid in long pulls: each a little
        // different, with a sealed seam between them.
        col *= 1.0 + 0.16 * slab_tone(lp, vec2(7.5, 170.0), fw);
        float seam = max(stripes(lp.x + 0.06, 7.5, 0.12, fw.x), stripes(lp.y, 170.0, 0.15, fw.y));
        float crack = 0.0;
        if (max(fw.x, fw.y) < 0.5) {
            // Tar-sealed cracks wander across it.
            float crack_y = lp.y + 1.4 * sin(lp.x * 0.7) + 0.6 * sin(lp.x * 2.3 + lp.y * 0.02);
            crack = stripes(crack_y, 38.0, 0.10, fw.y) * step(0.45, cell_noise(vec2(floor(crack_y / 38.0), floor(lp.x / 7.5))));
        }
        col *= 1.0 - 0.45 * max(seam * 0.7, crack);
        // Square repairs in fresher asphalt.
        vec2 patch_cell = floor(lp / vec2(15.0, 62.0));
        if (cell_noise(patch_cell + 7.0) > 0.90) {
            vec2 in_cell = lp - patch_cell * vec2(15.0, 62.0);
            col *= 1.0 - 0.28 * rect(in_cell, vec2(3.0, 9.0), vec2(9.5, 27.0), fw);
        }
        cover = band(abs(lp.y), 0.0, half_len + 60.0, fw.y);
        float paint = 0.0;
        float yellow = 0.0;
        if (on_rwy > 0.0) {
            // Tyre rubber in the touchdown zones.
            float rubber = smoothstep(14.0, 3.0, q) * smoothstep(120.0, 300.0, e) * smoothstep(1100.0, 700.0, e);
            if (rubber > 0.0) {
                // Single skids: long, thin and dark along the runway.
                float skid = 1.0 - smoothstep(0.12, 0.5, fw.x);
                float track = cell_noise(vec2(floor(lp.x / 0.32), floor(lp.y / 95.0 + 3.0 * cell_noise(vec2(floor(lp.x / 0.32), 5.0)))));
                float streaks = mix(0.30, smoothstep(0.55, 0.95, track), skid);
                col = mix(col, RUBBER, rubber * clamp(0.30 + 0.45 * g + 0.75 * streaks, 0.0, 0.92) * on_rwy);
            }
            // Side stripes and dashed centreline.
            paint = band(q, half_w - 1.8, half_w - 0.9, fw.x);
            if (q < 1.5) {
                paint = max(paint, band(lp.x, -0.45, 0.45, fw.x) * band(e, 78.0, half_len, fw.y)
                    * stripes(lp.y + half_len, 60.0, 36.0, fw.y));
            }
            if (e < 700.0) {
                vec2 tp = vec2(low_end ? lp.x : -lp.x, e);
                // Threshold bars: six 1.8 m bars each side of the centreline.
                paint = max(paint, band(e, 6.0, 36.0, fw.y) * band(q, 1.5, 19.5, fw.x)
                    * stripes(q - 1.5, 3.0, 1.8, fw.x));
                // Designator, two digits centred on the centreline.
                vec2 dp = tp - vec2(-7.5, 48.0);
                vec2 dg = low_end ? u_rwy_digits.xy : u_rwy_digits.zw;
                if (dp.y > -2.0 && dp.y < 20.0 && abs(tp.x) < 10.0) {
                    if (dg.x < 0.0) {
                        paint = max(paint, digit(dg.y, dp - vec2(4.5, 0.0), fw));
                    } else {
                        paint = max(paint, digit(dg.x, dp, fw));
                        paint = max(paint, digit(dg.y, dp - vec2(9.0, 0.0), fw));
                    }
                }
                // Aiming point and touchdown zone bars.
                paint = max(paint, band(e, 300.0, 345.0, fw.y) * band(q, 9.0, 18.0, fw.x));
                float tdz_y = band(e, 150.0, 172.5, fw.y) + band(e, 450.0, 472.5, fw.y)
                    + band(e, 600.0, 622.5, fw.y);
                float tdz_x = band(q, 9.0, 10.8, fw.x) + band(q, 12.3, 14.1, fw.x)
                    + band(q, 15.6, 17.4, fw.x) * band(e, 150.0, 172.5, fw.y);
                paint = max(paint, min(tdz_y, 1.0) * min(tdz_x, 1.0));
            }
            // Yellow turns from the outer links onto the centreline.
            float link = end_link(lp.y);
            vec2 lead = vec2(lp.x, link - abs(lp.y));
            if (lead.x > -1.0 && lead.x < TURN_M && lead.y > -1.0 && lead.y < TURN_M) {
                yellow = turn_line(lead, 0.15, max(fw.x, fw.y));
            }
            yellow = max(yellow, band(lp.x, TURN_M, half_w + 4.0, fw.x) * band(lead.y, -0.15, 0.15, fw.y));
            // Worn paint: rubber and grain show through.
            paint *= on_rwy * clamp(0.85 + 0.35 * g - rubber * 0.5, 0.0, 1.0);
        }
        if (e < 0.0) {
            // Blast pad: yellow chevrons pointing at the threshold.
            float pad = band(e, -60.0, 0.0, fw.y) * band(q, 0.0, half_w, fw.x);
            col = mix(col, ASPHALT_OLD * (1.0 + 0.18 * g), pad);
            yellow = stripes(-e + q * 0.6, 22.0, 3.0, max(fw.x, fw.y)) * pad;
        }
        col = mix(col, PAINT, paint);
        col = mix(col, YELLOW * (0.9 + 0.2 * g), yellow * clamp(0.85 + 0.35 * g, 0.0, 1.0));
        // Natural edge: the shoulder breaks up into compacted soil over a
        // few metres instead of ending on a ruler line.
        float ragged = (q - shoulder) + 2.5 * g;
        cover *= max(on_rwy, 1.0 - smoothstep(-1.5, 1.5, ragged));
        if (lp.x > half_w) {
            // Where the connectors meet the runway edge.
            vec2 on_link = links(lp.y, fw.y);
            float conn = band(lp.x, half_w, APRON_NEAR_M, fw.x) * on_link.x;
            col = mix(col, CONCRETE * (1.0 + 0.10 * g + 0.2 * grit), conn);
            cover = max(cover, conn);
            float line = conn * band(lp.x, half_w, half_w + 13.0, fw.x) * on_link.y;
            col = mix(col, YELLOW * (0.9 + 0.2 * g), line * 0.85);
        }
    } else if (lp.x - u_base.x > APRON_FAR_M) {
        vec4 grounds = base_grounds(lp - u_base.xy, fw, g);
        col = grounds.rgb * (1.0 + 0.25 * grit);
        cover = grounds.a;
    } else {
        // Taxiway, connectors and apron in concrete with expansion joints.
        float on_y = lp.y;
        float conn_y = end_link(lp.y);
        vec2 on_link = links(lp.y, fw.y);
        float hold_x = lp.x;
        vec2 run = srinagar() ? TAXIWAY : vec2(-half_len, half_len);
        // From here on a place on the standard base.
        lp -= u_base.xy;
        float taxi = rect(vec2(lp.x, on_y), vec2(TAXI_OFFSET_M - TAXI_HALF_M, run.x), vec2(TAXI_OFFSET_M + TAXI_HALF_M, run.y), fw);
        float conn = band(hold_x, half_w, APRON_NEAR_M + u_base.x, fw.x) * on_link.x;
        float apron = rect(lp, vec2(APRON_NEAR_M, -APRON_HALF_LEN_M), vec2(APRON_FAR_M, APRON_HALF_LEN_M), fw);
        cover = max(max(taxi, conn), apron);
        float joints = max(stripes(lp.x, 7.5, 0.25, fw.x), stripes(lp.y, 7.5, 0.25, fw.y));
        col = CONCRETE * (1.0 + 0.10 * g + 0.18 * grit + 0.16 * stain) * (1.0 - 0.22 * joints);
        col *= 1.0 + 0.08 * slab_tone(lp, vec2(7.5), fw);
        // Wheel tracks down the taxiway.
        float worn = band(abs(lp.x - TAXI_OFFSET_M), 0.7, 2.6, max(fw.x, 0.8)) * taxi;
        col *= 1.0 - 0.14 * worn;
        // Yellow taxi lines: taxiway centreline and connector centrelines.
        float taxi_line = band(lp.x, TAXI_OFFSET_M - 0.15, TAXI_OFFSET_M + 0.15, fw.x) * taxi;
        // A link's line ends where its turns onto the taxiway begin.
        float conn_line = band(hold_x, half_w + 6.0, TAXI_OFFSET_M + u_base.x - TURN_M, fw.x) * on_link.y;
        float f1 = max(fw.x, fw.y);
        float west = TAXI_OFFSET_M - lp.x;
        if (west > -1.0 && west < TURN_M) {
            // Both ways from the middle link, towards the apron from the outer.
            conn_line = max(conn_line, turn_line(vec2(west, abs(lp.y)), 0.15, f1));
            conn_line = max(conn_line, turn_line(vec2(west, conn_y - abs(on_y)), 0.15, f1));
        }
        float yellow = max(taxi_line, conn_line);
        // Double edge lines, open at the connectors and along the apron.
        float edge = band(abs(lp.x - TAXI_OFFSET_M), TAXI_HALF_M - 0.9, TAXI_HALF_M - 0.75, fw.x)
            + band(abs(lp.x - TAXI_OFFSET_M), TAXI_HALF_M - 0.6, TAXI_HALF_M - 0.45, fw.x);
        float open_side = lp.x < TAXI_OFFSET_M
            ? on_link.x
            : band(lp.y, -APRON_HALF_LEN_M, APRON_HALF_LEN_M, fw.y);
        yellow = max(yellow, edge * taxi * (1.0 - open_side));
        // Runway holding position: two solid lines on the taxiway side, two
        // dashed on the runway side.
        if (hold_x > 74.0 && hold_x < 80.0) {
            float solid = band(hold_x, 78.4, 78.7, fw.x) + band(hold_x, 77.8, 78.1, fw.x);
            float dashed = band(hold_x, 77.2, 77.5, fw.x) + band(hold_x, 76.6, 76.9, fw.x);
            yellow = max(yellow, (solid + dashed * stripes(lp.y, 1.8, 0.9, fw.y)) * conn);
        }
        float white = 0.0;
        if (lp.x > TAXI_OFFSET_M - 1.0 && lp.x < TAXI_OFFSET_M + TURN_M && abs(lp.y) < 3.0 * STAND_M + TURN_M + 1.0) {
            // Turns from the taxiway to the stands on both sides of here.
            float k0 = floor(lp.y / STAND_M);
            for (float k = k0; k < k0 + 1.5; k += 1.0) {
                if (abs(k) > 0.5 && abs(k) < 3.5) {
                    yellow = max(yellow, turn_line(vec2(lp.x - TAXI_OFFSET_M, abs(lp.y - k * STAND_M)), 0.12, f1));
                }
            }
        }
        if (lp.x > TAXI_OFFSET_M && abs(lp.y) < 3.5 * STAND_M) {
            // Stands: a lead-in line, a stop bar and a clearance box, with
            // oil under where the engines stand.
            float sy = abs(lp.y);
            float k = clamp(floor(sy / STAND_M + 0.5), 1.0, 3.0);
            vec2 sp = vec2(lp.x - STAND_ACROSS_M, sy - k * STAND_M);
            yellow = max(yellow, band(lp.x, TAXI_OFFSET_M + TURN_M, STAND_ACROSS_M + 4.0, fw.x) * band(sp.y, -0.12, 0.12, fw.y));
            yellow = max(yellow, band(sp.x, 3.7, 4.0, fw.x) * band(sp.y, -1.6, 1.6, fw.y));
            float outer = rect(sp, vec2(-10.5, -9.0), vec2(12.0, 9.0), fw);
            float inner = rect(sp, vec2(-10.35, -8.85), vec2(11.85, 8.85), fw);
            white = (outer - inner) * stripes(sp.x + sp.y, 2.0, 1.4, max(fw.x, fw.y));
            float oil = exp(-dot((sp - vec2(1.5, 0.0)) * vec2(0.28, 0.7), (sp - vec2(1.5, 0.0)) * vec2(0.28, 0.7)));
            col *= 1.0 - 0.45 * oil * (0.6 + 0.8 * stain + 0.4 * g);
        }
#ifdef CLOUD_SHADOWS
        // Close wear: sealant, cracks, patches, spills and tyre marks.
        col = joints_close(col, lp - vec2(0.125), 7.5, f1, 1.0 - 0.8 * smoothstep(0.0, 30.0, lp.x - APRON_NEAR_M) * apron);
        col *= 1.0 - 0.42 * cracks(lp, 7.5, 0.20, f1);
        col *= 1.0 - 0.32 * spots(lp, 6.0, 0.22, fw) * apron;
        vec2 cell = floor(lp / 7.5);
        if (cell_noise(cell + 31.0) > 0.94) {
            // A corner of the slab cast anew.
            vec2 q2 = lp - cell * 7.5;
            float anew = rect(q2, vec2(0.25), vec2(2.2, 2.9), fw);
            col = mix(col, col * 1.16 + 0.012, anew * (1.0 - smoothstep(0.1, 0.5, f1)));
            float cut = rect(q2, vec2(0.25), vec2(2.24, 2.94), fw) - anew;
            col *= 1.0 - 0.6 * max(cut, 0.0);
        }
        if (apron > 0.0 || taxi > 0.0) {
            // Dark arcs left by wheels on the way to the stands.
            float skid = 0.0;
            float ks = clamp(floor(lp.y / STAND_M + 0.5), -3.0, 3.0);
            float dy = lp.y - ks * STAND_M;
            float roll = max(band(abs(dy), 0.9, 1.35, max(fw.y, 0.05)), 0.6 * band(abs(dy), -0.2, 0.2, max(fw.y, 0.05)));
            skid = roll * smoothstep(TAXI_OFFSET_M + TURN_M - 3.0, TAXI_OFFSET_M + TURN_M + 3.0, lp.x)
                * (1.0 - smoothstep(STAND_ACROSS_M + 1.0, STAND_ACROSS_M + 4.0, lp.x)) * step(0.5, abs(ks));
            col *= 1.0 - 0.20 * skid * (0.4 + soft_noise(vec2(lp.x * 0.3, ks)));
        }
        // Slot drain along the back of the apron, with grates 1 m long.
        float drain = band(lp.x, APRON_FAR_M - 2.6, APRON_FAR_M - 2.2, fw.x) * apron;
        float grate = 1.0 - 0.75 * stripes(lp.y, 0.06, 0.035, fw.y);
        grate = mix(0.55, grate, 1.0 - smoothstep(0.02, 0.06, fw.y)) * (1.0 - 0.5 * stripes(lp.y, 1.0, 0.02, fw.y));
        col = mix(col, vec3(0.10) * grate, drain);
        // Old lines show under the new ones, half a metre off.
        float old = band(lp.x, TAXI_OFFSET_M + 0.45, TAXI_OFFSET_M + 0.72, fw.x) * taxi * step(0.45, soft_noise(vec2(3.0, lp.y * 0.05)));
        col = mix(col, YELLOW * 0.7, 0.22 * old * soft_noise(lp * 4.0));
        float wear = 0.55 + 0.75 * soft_noise(lp * vec2(2.1, 2.3)) * soft_noise(lp * 0.35 + 40.0) + 0.20 * soft_noise(lp * 11.0);
        yellow *= clamp(wear + 0.15, 0.0, 1.0);
        white *= clamp(wear, 0.0, 1.0);
#endif
        col = mix(col, PAINT, white * apron * 0.8);
        col = mix(col, YELLOW * (0.9 + 0.2 * g), min(yellow, 1.0) * clamp(0.85 + 0.35 * g, 0.0, 1.0));
    }
    return vec4(col, cover * (1.0 - smoothstep(0.6 * AIRFIELD_FAR_M, AIRFIELD_FAR_M, dist)));
}

#ifdef AIRCRAFT_SHADOW
// Sunlight left after the aircraft: 0 in the umbra. The blur widens with
// the distance d behind the aircraft by the sun's angular radius
// (0.00465 rad); past about 100 wingspans' worth the umbra is gone.
float aircraft_sun(vec3 rel) {
    float t = dot(rel - u_ac_center.xyz, u_sun_dir);
    if (t > u_ac_center.w) {
        return 1.0;
    }
    vec4 c = u_ac_light * vec4(rel, 1.0);
    vec2 uv = c.xy * 0.5 + 0.5;
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
        return 1.0;
    }
    float d = max(-t, 0.0);
    float r = 0.00465 * d / (2.0 * u_ac_center.w) + 1.0 / 256.0;
    float m = 0.2 * (texture(u_ac_shadow, uv).r
        + texture(u_ac_shadow, uv + vec2(r, r * 0.4)).r
        + texture(u_ac_shadow, uv + vec2(-r * 0.4, r)).r
        + texture(u_ac_shadow, uv + vec2(-r, -r * 0.4)).r
        + texture(u_ac_shadow, uv + vec2(r * 0.4, -r)).r);
    return 1.0 - m * (1.0 - smoothstep(150.0, 700.0, d));
}
#endif

#ifdef SEA
// Metres out from the shore, negative on land: undoes shore_byte() in sea.rs.
float off_shore_m(float a) {
    float level = a * 255.0 - 128.0;
    return level + 7.0 * sign(level) * max(abs(level) - 80.0, 0.0);
}

// Sunlight that reaches the water through the clouds, past the mountains and
// the aircraft.
float sun_on_water(vec2 cloud_dx, vec2 cloud_dy) {
    float sun = 1.0;
#ifdef CLOUD_SHADOWS
    vec2 at = v_world_xz + u_clouds_ray.xy * u_clouds_ray.z - u_clouds_rect.xy;
    float top = textureGrad(u_clouds, at * u_clouds_rect.z, cloud_dx, cloud_dy).r;
    top *= top * u_clouds_depth_m;
    float dark = mix(u_clouds_rect.w, min(1.3 * u_clouds_rect.w, 1.0), smoothstep(800.0, 2500.0, top));
    sun *= 1.0 - dark * smoothstep(240.0, 660.0, top);
#ifdef RICH
    vec2 uv = (v_world_xz - u_sun_map_rect.xy) * u_sun_map_rect.z;
    vec2 d = abs(uv - vec2(0.5));
    vec2 two = textureLod(u_sun_map, clamp(uv, vec2(0.0), vec2(1.0)), 0.0).rg;
    sun *= mix(mix(two.r, two.g, u_sun_map_rect.w), 1.0, smoothstep(0.40, 0.50, max(d.x, d.y)));
#endif
#endif
#ifdef AIRCRAFT_SHADOW
    sun *= aircraft_sun(v_rel_pos);
#endif
    return sun;
}
#endif

// Two ways to the same colour. Which of them fits 16 pixels into the registers
// of the Iris Xe differs from program to program, and was tried out.
#if defined(HD_TILE) && defined(DRY)
#define LATE_TONES 1
#endif

void main() {
    float dist = length(v_rel_pos);
#ifdef SEA
    vec3 view_dir = v_rel_pos / max(dist, 1e-4);
#endif

#ifdef DUAL_MAPS
    vec2 outer_suv = (v_uv * (u_surface_texels - 1.0) + 0.5) / u_surface_texels;
    vec2 core_uv = (v_world_xz - u_core_uv_rect.xy) * u_core_uv_rect.z;
    vec2 core_suv = (core_uv * (u_core_surface_texels - 1.0) + 0.5) / u_core_surface_texels;
    // Gradients must be taken outside any per-pixel branch.
    vec2 o_dx = dFdx(v_uv);
    vec2 o_dy = dFdy(v_uv);
    vec2 os_dx = dFdx(outer_suv);
    vec2 os_dy = dFdy(outer_suv);
    vec2 c_dx = dFdx(core_uv);
    vec2 c_dy = dFdy(core_uv);
    vec2 cs_dx = dFdx(core_suv);
    vec2 cs_dy = dFdy(core_suv);
    vec4 mac;
    vec4 surf;
    bool in_core = core_uv.x >= 0.0 && core_uv.x <= 1.0 && core_uv.y >= 0.0 && core_uv.y <= 1.0;
    if (in_core) {
        mac = textureGrad(u_core_macro, core_uv, c_dx, c_dy);
        surf = textureGrad(u_core_surface, core_suv, cs_dx, cs_dy);
    } else {
        mac = textureGrad(u_macro, v_uv, o_dx, o_dy);
        surf = textureGrad(u_surface, outer_suv, os_dx, os_dy);
    }
#else
#ifdef SEA
    vec4 mac = texture(u_macro, v_uv);
    // Surface texels sit on the height samples.
    vec2 suv = (v_uv * (u_surface_texels - 1.0) + 0.5) / u_surface_texels;
    vec4 surf = texture(u_surface, suv);
#endif
#endif
#ifdef SEA
    vec2 world_dx = dFdx(v_world_xz);
    vec2 world_dy = dFdy(v_world_xz);
    vec3 facet = cross(dFdx(v_rel_pos), dFdy(v_rel_pos));
    float px = max(length(dFdx(view_dir)), length(dFdy(view_dir)));
#ifdef CLOUD_SHADOWS
    vec2 cloud_dx = world_dx * u_clouds_rect.z;
    vec2 cloud_dy = world_dy * u_clouds_rect.z;
#else
    vec2 cloud_dx = vec2(0.0);
    vec2 cloud_dy = vec2(0.0);
#endif
    // Pixels are long towards the horizon: half their mean size on the sea.
    float reach_m = 0.5 * px * dist / sqrt(max(-view_dir.y, 0.004));
    // Coves and spits smaller than the 20 m the distance is known at.
    float off_m = off_shore_m(surf.a);
    if (abs(off_m) < 30.0) {
        off_m += 7.0 * (soft_noise(v_world_xz * (1.0 / 17.0)) - 0.5) + 3.0 * (soft_noise(v_world_xz * (1.0 / 4.7)) - 0.5);
    }
    float edge_m = max(reach_m, 0.7);
#ifndef OPEN_SEA
    if (off_m > 3.0 * edge_m + 20.0)
#endif
    {
        // Out at sea nothing below is needed. Next to the pixels that go on
        // from here all is water too, so their derivatives do not matter.
        vec3 open_sea = sea_light(v_world_xz, view_dir, dist, px, off_m, sun_on_water(cloud_dx, cloud_dy));
        frag_color = encode_output(apply_aerial(open_sea, view_dir, dist));
        return;
    }
#endif
#ifndef OPEN_SEA
    // What is needed only for a moment comes first, before the many values of
    // the ground: graphics chips shade twice as many pixels at once while all
    // that is alive fits their registers.
    float sun_share = 1.0;
#ifdef CLOUD_SHADOWS
    // Where the sunlight to this spot comes through the cloud layer.
    float cs_up = max(u_clouds_ray.z - (v_rel_pos.y + u_camera_alt_m), 0.0);
    vec2 cs_at = v_world_xz + u_clouds_ray.xy * cs_up - u_clouds_rect.xy;
    float cs_top = texture(u_clouds, cs_at * u_clouds_rect.z).r;
    cs_top *= cs_top * u_clouds_depth_m;
    // Hardly anything comes through a towering cloud.
    float cs_dark = mix(u_clouds_rect.w, min(1.3 * u_clouds_rect.w, 1.0), smoothstep(800.0, 2500.0, cs_top));
    sun_share *= 1.0 - cs_dark * smoothstep(240.0, 660.0, cs_top);
#ifdef RICH
    vec2 sm_uv = (v_world_xz - u_sun_map_rect.xy) * u_sun_map_rect.z;
    vec2 sm_d = abs(sm_uv - vec2(0.5));
    vec2 sm_two = texture(u_sun_map, clamp(sm_uv, vec2(0.0), vec2(1.0))).rg;
    sun_share *= mix(mix(sm_two.r, sm_two.g, u_sun_map_rect.w), 1.0,
                   smoothstep(0.40, 0.50, max(sm_d.x, sm_d.y)));
#endif
#endif
#ifdef AIRCRAFT_SHADOW
    sun_share *= aircraft_sun(v_rel_pos);
#endif
    // Log2 of the metres between two pixels, between the long and the short
    // side: sharp enough at a flat angle, and calm enough.
    float fine;
    {
        vec3 dx = dFdx(v_rel_pos);
        vec3 dy = dFdy(v_rel_pos);
        fine = 0.25 * log2(max(dot(dx, dx) * dot(dy, dy), 1.0e-16)) + 0.35;
    }
    // Patches a few and a few dozen metres wide, that no texture repeats.
    vec2 patches = texture(u_noise, v_world_xz * (1.0 / 1024.0)).rg;
    float broad_n = patches.r;
    float patch_n = patches.g;
    float mottle = 0.6 * broad_n + 0.4 * patch_n;

    vec4 way = way_at(v_world_xz, exp2(fine), dist, mottle);

#if !defined(SEA) && !defined(DUAL_MAPS)
    vec4 mac = texture(u_macro, v_uv);
    // Surface texels sit on the height samples.
    vec2 suv = (v_uv * (u_surface_texels - 1.0) + 0.5) / u_surface_texels;
    vec4 surf = texture(u_surface, suv);
#endif
    vec2 nxz = surf.rg * 2.0 - 1.0;
    vec3 n = vec3(nxz.x, sqrt(max(1.0 - dot(nxz, nxz), 0.0)), nxz.y);
    float ao = surf.b;

    // Material weights from baked alpha (0=water, 0.25=rock, 0.5=valley/sand,
    // 0.78=snow, 1.0=forest) combined with real geometric slope for cliffs.
    // Gate snow by alpine altitude so bilinear blending between forest (1.0)
    // and scrub (0.5) never triggers snow rings around low-elevation trees.
    float h_m = v_rel_pos.y + u_camera_alt_m;
#ifdef SEA
    // Coarse ground climbs out of the sea before the shore: that is rock.
    float level = mix(1.0, smoothstep(0.93, 0.985, abs(facet.y) / max(length(facet), 1.0e-9)),
                      1.0 - smoothstep(3000.0, 6000.0, dist));
    float water = smoothstep(-edge_m, edge_m, off_m) * level;
    float washed = smoothstep(-4.0 - edge_m, 2.0, off_m);
#elif defined(DRY)
    // No shore within DRY_FROM_M (sea.rs): the rest of a map with sea.
    const float water = 0.0;
    const float washed = 0.0;
#else
    float water = 1.0 - smoothstep(0.02, 0.14, mac.a);
#endif
    float forest = smoothstep(0.84, 0.97, mac.a);
    float snow = (1.0 - smoothstep(0.03, 0.12, abs(mac.a - 0.784)))
        * smoothstep(0.55, 0.92, n.y)
        * smoothstep(SNOW_FROM_M, SNOW_FULL_M, h_m);
    float rock_mat = (1.0 - smoothstep(0.04, 0.16, abs(mac.a - 0.25))) * (1.0 - water);

    // The shape below the height samples, seen from any distance.
#ifdef HD_TILE
    // The real shape instead of the map's and the invented one.
    vec2 s = texture(u_hd_slope, vec3((v_world_xz - u_hd_rect.xy) * (u_hd_rect.z * HD_INNER.z) + HD_INNER.w, u_hd_rect.w)).rg * 2.0 - 1.0;
    s /= max(1.0 - abs(s), 0.05);
    // Crags are smaller than the samples of the pack.
    s += crag_slope(v_world_xz, ramp(0.45, 1.15, length(s)), fine);
#ifdef HD_COLOUR
    // As good as the line below, and here it fits 16 pixels.
    vec2 grad = -n.xz / max(n.y, 0.05);
    vec2 cut = (s - grad) * (1.0 - water);
    vec2 grade = grad + cut;
#else
    vec2 grade = s * (1.0 - water);
#endif
#else
    vec2 grad = -n.xz / max(n.y, 0.05);
    vec2 cut = relief_slope(v_world_xz, grad, rock_mat, dist, fine) * (1.0 - water);
    vec2 grade = grad + cut;
#endif
    float steep = length(grade);

    const vec3 LUM = vec3(0.2126, 0.7152, 0.0722);
    float photo_l = max(dot(mac.rgb, LUM), 1.0e-3);
#if defined(FINE_SNOW) && !defined(HD_TILE)
    // The photograph only knows how much of a wide patch is white. Within it
    // snow lies where the ground is gentle and rock stands out where it is
    // steep.
    float high = smoothstep(SNOW_FROM_M, SNOW_FULL_M, h_m) * (1.0 - water);
    if (high > 0.0) {
        float white = ramp(0.15, 0.58, photo_l);
        float hold = 0.50 + 0.55 * (steep - length(grad)) + 0.9 * (mottle - 0.5) + 0.60 * ramp(0.8, 1.7, steep);
        float cover = smoothstep(hold - 0.10, hold + 0.10, white);
        // Nothing white appears where the photograph has none.
        cover *= ramp(0.0, 0.12, white);
        vec3 stone = mix(mac.rgb * (min(photo_l, 0.17) / photo_l), vec3(0.150, 0.138, 0.128), 0.6 * white);
        // Steep rock is grey, and its ribs and clefts show from afar.
        float face = high * ramp(0.45, 1.0, steep);
        stone = mix(stone, vec3(0.158, 0.146, 0.136) * (0.55 + 0.9 * mottle), 0.6 * face);
        vec3 snowy = vec3(0.70, 0.745, 0.80) * (0.88 + 0.24 * broad_n);
        float sure = high * max(ramp(0.0, 0.10, white), face);
        mac.rgb = mix(mac.rgb, mix(stone, snowy, cover), sure);
        photo_l = max(dot(mac.rgb, LUM), 1.0e-3);
        snow = mix(snow, cover, sure);
        rock_mat = mix(rock_mat, 1.0 - cover, sure);
        // Snow fills the gullies.
        grade = grad + cut * (1.0 - 0.6 * cover * high);
        steep = length(grade);
    }
#endif
    float green = (mac.g - 0.5 * (mac.r + mac.b)) / photo_l;
    float alpine = smoothstep(SNOW_FROM_M - 700.0, SNOW_FROM_M + 300.0, h_m);

    vec2 pick = vec2(0.0);
    float dry = 1.0 - water;
#ifdef FINE_SNOW
    // Where it holds is decided above.
    offer(pick, SNOW, snow * 2.0);
#else
    offer(pick, SNOW, snow * 1.4 * (1.0 - ramp(0.8, 1.2, steep)));
#endif
    // Bare rock on what is too steep to hold soil, scree below it.
    float cliff = ramp(0.62, 0.98, steep + 0.25 * (mottle - 0.5));
#ifdef FINE_SNOW
    cliff *= 1.0 - snow;
#endif
    float bare = max(cliff * 1.35, rock_mat * (0.35 + 0.75 * mottle));
    offer(pick, SCREE, max(rock_mat, 0.8 * alpine) * ramp(0.30, 0.52, steep) * (1.0 - ramp(0.72, 0.95, steep)) * 1.1);
    offer(pick, FOREST, forest * 1.2);
    float open = (1.0 - forest) * (1.0 - 0.8 * rock_mat);
#ifdef NORDIC
    float lush = ramp(0.04, 0.16, green) * (1.0 - ramp(120.0, 380.0, h_m + 160.0 * mottle));
    offer(pick, GRASS, open * lush * (0.55 + 0.5 * patch_n));
    offer(pick, HEATH, max(open, 0.5 * rock_mat) * (0.45 + 0.5 * broad_n));
    offer(pick, DESERT, open * 0.25 * patch_n);
#else
    float lush = ramp(0.02, 0.13, green);
    offer(pick, GRASS, open * lush * (0.6 + 0.5 * patch_n));
    offer(pick, HEATH, open * (0.35 * broad_n + 0.60 * patch_n) * (0.8 + 0.2 * ramp(1250.0, 1700.0, h_m)));
    offer(pick, DESERT, open * 0.62);
    // Pale washes and flats.
    offer(pick, SAND, open * ramp(0.30, 0.42, photo_l) * (1.0 - ramp(0.05, 0.16, steep)) * 0.9);
#endif
#ifdef SEA
    // Beaches in the bays, bare rock on the points.
    float beach = ramp(-34.0, -10.0, off_m) * (1.0 - ramp(0.06, 0.20, steep));
    float bay = ramp(0.45, 0.62, soft_noise(v_world_xz * (1.0 / 260.0)));
    offer(pick, SAND, beach * bay * 1.6);
    bare = max(bare, ramp(-22.0, -5.0, off_m) * 1.3);
#endif
    offer(pick, ROCK, bare);
    int first = int(fract(pick.x) * 8.0);
    int next = int(fract(pick.y) * 8.0);
    float lead = pick.y < 80.0 ? 1.0 : (pick.x - pick.y) * (1.0 / 4096.0);

#ifdef HD_COLOUR
    // Only now: the kinds of ground stay those of the map, since single pixels
    // of the finer photograph would make spots of grass.
    mac.rgb = texture(u_hd_colour, vec3((v_world_xz - u_hd_rect.xy) * (u_hd_rect.z * HD_INNER.x) + HD_INNER.y, u_hd_rect.w)).rgb;
    photo_l = max(dot(mac.rgb, LUM), 1.0e-3);
#endif

    // From afar the photograph gives the colour, close up the materials; a
    // wide average of the photograph keeps the two together. All of it is a
    // colour both materials share plus a multiple of each one's own, and only
    // that is kept while their textures are read.
    float far = smoothstep(200.0, 2400.0, dist);
#ifdef HD_COLOUR
    // The colour of a pack holds much closer up.
    far = smoothstep(150.0, 2.5 / u_hd_rect.z, dist);
    // Shadows of trees in the photograph would lie on the ground as black
    // stains close up.
    float lift = mix(max(0.075 / photo_l, 1.0), 1.0, far);
    mac.rgb *= lift;
    photo_l *= lift;
#endif
#ifndef SEA
    // Lakes have only the colour of the photograph.
    far = max(far, water);
#endif
    // Rock faces keep their grey under the blur of the photograph.
    float grey = 0.55 * cliff * (1.0 - 0.6 * far) * dry;
    float photo = (0.18 + 0.82 * far) * (1.0 - grey);
    float close = (1.0 - grey) - photo;
    float level_of = 0.74 + 0.52 * mottle;
#ifdef SEA
    // Near the shore a wide average is half sea.
    float coast = smoothstep(-250.0, -120.0, off_m);
#else
    const float coast = 0.0;
#endif
#if defined(SEA) || defined(DRY)
    // Texels of water that the shoreline leaves on land, and rock kept wet
    // and dark by the waves.
    float wet_texel = 1.0 - smoothstep(0.02, 0.22, mac.a);
    level_of *= 1.0 - 0.45 * washed;
#else
    const float wet_texel = 0.0;
#endif
    float broad_l = photo_l;
#if defined(HD_COLOUR) && !defined(AIRFIELD)
    // The fine colour of the pack does for both: one read and three registers
    // less, which decides whether 16 pixels fit.
    vec3 shared_tint = mac.rgb * (photo + 0.25 * close * (1.0 - coast));
#else
    vec3 shared_tint = mac.rgb * photo;
    if (far < 1.0) {
#ifdef DUAL_MAPS
        vec3 broad = in_core ? textureLod(u_core_macro, core_uv, 4.0).rgb : textureLod(u_macro, v_uv, 4.0).rgb;
#else
        vec3 broad = textureLod(u_macro, v_uv, 4.0).rgb;
#endif
        broad_l = max(dot(broad, LUM), 1.0e-3);
        shared_tint += broad * (0.25 * close * (1.0 - coast));
    }
#endif
    shared_tint *= level_of * (1.0 - wet_texel);
    // Snow lies over all but the ploughed middle.
    way *= 1.0 - 0.8 * snow;
    shared_tint = shared_tint * (1.0 - way.a) + way.rgb;
    float bared = dry * (1.0 - way.a);
#ifdef LATE_TONES
    // Only how much of its own colour each of the two materials shows; the
    // colours are looked up after the textures.
    vec2 own;
#else
    vec3 tint[2];
#endif
    for (int i = 0; i < 2; i++) {
        vec3 tone = TONE[i == 0 ? first : next];
        float tone_l = dot(tone, LUM);
        float near_part = 0.75 * pow(mix(broad_l, tone_l, coast) / tone_l, 0.45) + 0.25 * coast;
        float s = close * near_part + grey * mix(1.0, photo_l / tone_l, 0.4);
        s = level_of * mix(s, 0.85, wet_texel) * (1.0 - way.a);
#ifdef LATE_TONES
        own[i] = s;
#else
        tint[i] = shared_tint + tone * s;
#endif
    }
    float key_occ = mix(1.0, 0.80, forest) * sun_share;
    float hollow = 1.0 - far;

    // Steep ground is seen from the side: a texture from above would smear.
    bool side = steep > 1.0;
    bool along_z = abs(grade.x) > abs(grade.y);
    vec2 at_m = !side ? v_world_xz : vec2(along_z ? v_world_xz.y : v_world_xz.x, h_m);
    float second;
    vec4 ground = ground_patch(first, next, lead, at_m, broad_n, fine, dist, second);
    ground = mix(vec4(1.0, 0.7, 0.0, 0.0), ground, bared);
    // Hollows are cooler than tops.
#ifdef LATE_TONES
    vec3 albedo = shared_tint + TONE[first] * (own.x * (1.0 - second)) + TONE[next] * (own.y * second);
#else
    vec3 albedo = mix(tint[0], tint[1], second);
#endif
    albedo *= (ground.x * (1.0 + (ground.x - 1.0) * vec3(0.05, 0.0, -0.08)));

    vec3 n_lit = normalize(vec3(-grade.x, 1.0, -grade.y));
#ifndef PLAIN_GROUND
    vec3 bump = !side ? vec3(ground.z, 0.0, ground.w)
        : along_z ? vec3(0.0, ground.w, ground.z) : vec3(ground.zw, 0.0);
    n_lit = normalize(n_lit - bump);
#endif
    // Stones and tufts shade the gaps between them.
    ao *= mix(1.0, 0.62 + 0.55 * ground.y, hollow);


#ifdef AIRFIELD
    float paved = 0.0;
    // Airfield pavement and markings near the ground.
    vec2 rwy_rel = v_world_xz - u_rwy_center;
    vec2 rwy_lp = vec2(dot(rwy_rel, vec2(-u_rwy_dir.y, u_rwy_dir.x)), dot(rwy_rel, u_rwy_dir));
    vec2 rwy_fw = max(fwidth(rwy_lp), vec2(1e-3));
    if (dist < AIRFIELD_FAR_M
        && abs(rwy_lp.y) < (srinagar() ? 2090.0 : 0.5 * u_rwy_size.x + 80.0)
        && rwy_lp.x > (srinagar() && rwy_lp.y < -1540.0 ? -450.0 : -0.5 * u_rwy_size.y - 16.0) && rwy_lp.x < BASE_FAR_M + 8.0) {
        float grain = textureGrad(u_materials, vec3(v_world_xz * (1.0 / 23.0), float(SAND)), dFdx(v_world_xz) * (1.0 / 23.0), dFdy(v_world_xz) * (1.0 / 23.0)).r;
        vec4 af = rwy_lp.x > -0.5 * u_rwy_size.y - 16.0 ? airfield_surface(rwy_lp, rwy_fw, dist, grain) : vec4(0.0);
        if (srinagar() && rwy_lp.x < -0.5 * u_rwy_size.y && rwy_lp.y < -1540.0) {
            vec4 civil = civil_surface(rwy_lp, rwy_fw, grain * 2.0 - 1.0);
            af = vec4(mix(af.rgb, civil.rgb, civil.a), max(af.a, civil.a));
        }
        albedo = mix(albedo, af.rgb, af.a);
        paved = af.a;
    }
#endif

#ifdef AIRFIELD
    // Pavement has its own surface.
    n_lit = normalize(mix(n_lit, n, paved));
#endif

    // Forest canopies shade themselves. Warm key, cool fill: a stronger sun and
    // a lower, bluer sky term than the shared matte model, so slopes facing away
    // from the sun fall into blue shade the way they do in clear mountain air.
    vec3 key = u_sun_color * 1.18 * max(dot(n_lit, u_sun_dir), 0.0) * key_occ;
    vec3 sky_fill = u_sky_ambient * vec3(0.78, 0.86, 1.02);
    vec3 fill = mix(u_ground_ambient, sky_fill, 0.5 + 0.5 * n_lit.y) * ao;
#ifdef RICH
    key *= 1.14;
    fill *= 0.86;
#endif
    // Ground below a reheat is drawn with this program too, wherever it is:
    // the lamps would keep the others from running 16 pixels wide.
    vec3 posts = vec3(0.0);
#ifdef AIRFIELD
    if (dist < AIRFIELD_FAR_M) {
        posts = base_light(rwy_lp, 0.0, n_lit, u_rwy_dir);
        // Blue pools round the taxiway's lamps, one every 60 m.
        float off = abs(rwy_lp.x - u_base.x - TAXI_OFFSET_M) - 13.5;
        float edge_y = abs(rwy_lp.y);
        float apron_y = abs(rwy_lp.y - u_base.y);
        if (abs(off) < 3.5 && edge_y > 15.0 && edge_y < 0.5 * u_rwy_size.x + 3.0
            && (rwy_lp.x - u_base.x < TAXI_OFFSET_M || apron_y > APRON_HALF_LEN_M)) {
            float gap = u_rwy_size.x / floor(u_rwy_size.x / 60.0);
            float y = rwy_lp.y + 0.5 * u_rwy_size.x;
            y -= gap * floor(y / gap + 0.5);
            float conn_y = CONNECTOR_AT_LENGTH * u_rwy_size.x;
            float lit = step(18.0, abs(abs(rwy_lp.y - y) - conn_y)) * step(20.0, abs(rwy_lp.y - y));
            float r2 = off * off + y * y;
            posts += lit * night_share() * vec3(0.03, 0.09, 0.42) * smoothstep(12.0, 2.0, r2) / (1.0 + 3.0 * r2);
        }
    }
    posts += near_light(v_rel_pos, n_lit);
#endif
    vec3 land = albedo * (key + fill + lamp_light(v_rel_pos, n_lit) + posts);

#ifndef SEA
    vec3 view_dir = v_rel_pos / max(dist, 1e-4);
#endif
    // Subtle crisp sheen on sunlit alpine snowfields.
    if (snow > 0.01) {
        vec3 half_vec = normalize(u_sun_dir - view_dir);
        float snow_spec = pow(max(dot(n_lit, half_vec), 0.0), 36.0) * 0.12 * snow
            * key_occ * smoothstep(0.0, 0.1, dot(n_lit, u_sun_dir));
        land += u_sun_color * snow_spec;
    }

#ifdef SEA
    vec3 c = land;
    if (water > 0.0) {
        float sun = sun_on_water(cloud_dx, cloud_dy);
        vec3 wet = sea_light(v_world_xz, view_dir, dist, px, off_m, sun);
        // Swash: a thin broken line that comes and goes along the shore.
        float beat = sin(0.55 * u_sea_time_s + 5.0 * soft_noise(v_world_xz * (1.0 / 60.0)));
        float lace = soft_noise(v_world_xz * 0.9 + 0.12 * u_sea_time_s);
        float swash = (1.0 - smoothstep(0.0, 2.6 + 1.0 * beat + 0.5 * reach_m, off_m))
            * smoothstep(0.40, 0.80, lace) * smoothstep(0.30, 0.62, soft_noise(v_world_xz * (1.0 / 85.0)));
        swash *= 1.0 - smoothstep(1.5, 9.0, reach_m);
        wet = mix(wet, vec3(0.62, 0.66, 0.68) * (u_sky_ambient + u_sun_color * (max(u_sun_dir.y, 0.0) * sun)), 0.55 * swash);
        c = water >= 1.0 ? wet : mix(land, wet, water);
    }
#else
    // Water: mirror-like mountain lake / river with sky-cube fresnel reflection & sun glint.
    // Flat water is only visible when looking down onto the surface (view_dir.y < 0).
    // Only water pixels pay for the reflection; the sky cube is smooth, so
    // its top level is sampled directly.
    float water_vis = water * smoothstep(0.0, 0.04, -view_dir.y);
    vec3 c = land;
    if (water_vis > 0.0) {
        vec3 r = reflect(view_dir, vec3(0.0, 1.0, 0.0));
        vec3 reflected = srgb_to_linear(textureLod(u_sky_cube, r, 0.0).rgb);
        float cos_view = clamp(-view_dir.y, 0.0, 1.0);
        float fresnel = WATER_F0 + (1.0 - WATER_F0) * pow(1.0 - cos_view, 5.0);
        vec3 body = albedo * (u_sky_ambient + u_sun_color * max(u_sun_dir.y, 0.0)) * 0.6;
        float glint = pow(max(dot(r, u_sun_dir), 0.0), 900.0) * 6.0;
        vec3 wet = mix(body, reflected, fresnel) + u_sun_color * glint;
        c = mix(land, wet, water_vis);
    }
#endif
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
#endif
}
