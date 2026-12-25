// What the ground is made of (D-851, D-852): eight photographed materials
// chosen by land cover, slope, height and wetness, and the slopes of the
// invented relief. Included by terrain.frag, which gives the satellite colour
// that tints it all from afar.

// r: brightness over its average, halved; g: height; ba: slope along u and v.
uniform highp sampler2DArray u_materials;
uniform sampler2D u_noise; // patches about 70 m (r) and 13 m (g) wide, repeating
uniform highp sampler2D u_relief;               // slopes of gullies and of crags

const int ROCK = 0;
const int SCREE = 1;
const int DESERT = 2;
const int GRASS = 3;
const int FOREST = 4;
const int SAND = 5;
const int SNOW = 6;
const int HEATH = 7;

// Average colours, linear.
#ifdef NORDIC
const vec3 TONE[8] = vec3[8](
    vec3(0.2086, 0.2086, 0.1946),
    vec3(0.2232, 0.2195, 0.2016),
    vec3(0.1946, 0.1559, 0.1070),
    vec3(0.0887, 0.1274, 0.0296),
    vec3(0.0482, 0.0578, 0.0212),
    vec3(0.5029, 0.4508, 0.3419),
    vec3(0.8388, 0.8714, 0.9216),
    vec3(0.1119, 0.1070, 0.0395)
);
#else
const vec3 TONE[8] = vec3[8](
    vec3(0.3140, 0.2789, 0.2307),
    vec3(0.3419, 0.3005, 0.2462),
    vec3(0.3515, 0.2705, 0.1779),
    vec3(0.1500, 0.1559, 0.0578),
    vec3(0.1022, 0.0844, 0.0452),
    vec3(0.4452, 0.3613, 0.2462),
    vec3(0.8388, 0.8714, 0.9216),
    vec3(0.2159, 0.1812, 0.1070)
);
#endif
// Side of a tile, metres.
const float TILE_M = 6.0; // TILE_M in materials.rs
#ifdef PLAIN_GROUND
const float MATERIAL_TEXELS = 256.0;
#else
const float MATERIAL_TEXELS = 512.0;
#endif
const float RELIEF_TEXELS = 512.0; // TABLE_SIDE in relief.rs
const float MATERIAL_SLOPE_MAX = 6.0; // SLOPE_MAX in materials.rs

// The invented shape of sortie_terrain::relief, as slopes. The numbers and
// the formula are those of relief.rs.
const float GULLY_TILE_M = 620.0;
const float CRAG_TILE_M = 173.0;
const float GULLY_WAYS = 8.0;
const float GULLY_M = 7.0;
const float CRAG_M = 4.2;
const float HUMMOCK_M = 0.35;
const float RELIEF_SLOPE_SCALE = 90.0;

// `fine` here and below is log2 of the metres between two pixels. A level
// taken from it reads several times faster on integrated graphics than
// gradients do, and unlike plain reads it may stand inside a branch.
vec2 gully_slope(vec2 xz, float way, float fine) {
    float a = way * (3.14159265 / GULLY_WAYS);
    vec2 run = vec2(cos(a), sin(a));
    vec2 side = vec2(-run.y, run.x);
    const float K = 1.0 / GULLY_TILE_M;
    vec2 uv = vec2(dot(xz, side), dot(xz, run)) * K + vec2(0.37, 0.61) * way;
    vec2 s = textureLod(u_relief, uv, fine + log2(RELIEF_TEXELS * K)).rg * 2.0 - 1.0;
    return s.x * side + s.y * run;
}

// Slope (dh/dx, dh/dz) of the invented shape on ground of slope `grad`.
vec2 relief_slope(vec2 xz, vec2 grad, float rock, float dist, float fine) {
    float steep = length(grad);
    float gully = smoothstep(0.06, 0.70, steep);
    float crag = smoothstep(0.45, 1.15, steep) * (0.35 + 0.65 * rock);
    vec2 s = vec2(0.0);
    if (gully > 0.0) {
        float turn = atan(grad.y, grad.x) * (GULLY_WAYS / 3.14159265);
        turn = mod(turn, GULLY_WAYS);
        float way = floor(turn);
#ifdef LIGHT_GROUND
        way = mod(floor(turn + 0.5), GULLY_WAYS);
        s = gully_slope(xz, way, fine);
#else
        float f = smoothstep(0.36, 0.64, turn - way);
        if (f < 1.0) {
            s = (1.0 - f) * gully_slope(xz, way, fine);
        }
        if (f > 0.0) {
            s += f * gully_slope(xz, mod(way + 1.0, GULLY_WAYS), fine);
        }
#endif
        s *= GULLY_M * gully * (RELIEF_SLOPE_SCALE / GULLY_TILE_M);
    }
    // Hummocks alone are not seen from afar.
    if (crag == 0.0 && dist > 500.0) {
        return s;
    }
    const float K = 1.0 / CRAG_TILE_M;
    vec2 c = textureLod(u_relief, xz * K, fine + log2(RELIEF_TEXELS * K)).ba * 2.0 - 1.0;
    return s + c * ((CRAG_M * crag + HUMMOCK_M * (1.0 - crag)) * (RELIEF_SLOPE_SCALE * K));
}

// Straight step from 0 to 1.
float ramp(float from, float to, float x) {
    return clamp((x - from) / (to - from), 0.0, 1.0);
}

// Slopes are stored as signed square roots.
vec2 bump_of(vec2 texel) {
    vec2 s = texel * 2.0 - 1.0;
    return s * abs(s) * MATERIAL_SLOPE_MAX;
}

#ifdef HD_TILE
// Broken rock alone, for ground whose larger shape is measured.
vec2 crag_slope(vec2 xz, float share, float fine) {
    if (share == 0.0) {
        return vec2(0.0);
    }
    const float K = 1.0 / CRAG_TILE_M;
    vec2 c = textureLod(u_relief, xz * K, fine + log2(RELIEF_TEXELS * K)).ba * 2.0 - 1.0;
    return c * (0.8 * share * CRAG_M * RELIEF_SLOPE_SCALE * K);
}
#endif

// One place on a material: brightness (1 = the tint), height, and the bump
// along both axes of `at`, which is in metres. Little is kept alive here, so
// that the whole program still fits the registers of 16 pixels at once.
// `bend` shifts the larger size by up to 20 m over some 70 m, so that its
// repeats do not line up; more than that would smear stones.
vec4 material(int m, vec2 at, float bend, float fine, float dist, bool second) {
    const float k = 1.0 / TILE_M;
    // Two sizes of the same material: what the eye sees near the camera, and
    // outcrops and patches that carry it to the middle distance. The second
    // material of a pixel makes do with one of them.
    const float WIDE = 0.1273;
    float near = 1.0 - ramp(350.0, 700.0, dist);
    float wide = 1.0 - ramp(2500.0, 4500.0, dist);
    if (second) {
        near = step(0.5, near);
        wide *= 1.0 - near;
    }
#ifdef LIGHT_GROUND
    else {
        // One of them fades into the other.
        wide *= 1.0 - near;
    }
#endif
    float lod = fine + log2(MATERIAL_TEXELS * k);
    vec4 r = vec4(1.0, 0.5, 0.0, 0.0);
    if (wide > 0.0) {
        vec4 w = textureLod(u_materials, vec3(at.yx * (k * WIDE) + vec2(0.42, -0.30) * bend, float(m)), lod + log2(WIDE));
        r = mix(r, vec4(0.15 + 1.7 * w.r, 0.325 + 0.35 * w.g, bump_of(w.ab) * 0.8), wide);
    }
    if (near > 0.0) {
        vec4 c = textureLod(u_materials, vec3(at * k, float(m)), lod);
        r.x *= mix(1.0, c.r * 2.0, near);
        r.yzw += near * vec3(0.65 * (c.g - 0.5), bump_of(c.ba));
    }
    return r;
}

// The strongest and the second of the materials offered so far. Each is one
// number, the weight in 1/4096 and the material in eighths below that, so
// that ranking them takes no branches and hardly any registers.
void offer(inout vec2 best, int m, float w) {
    float v = floor(max(w, 0.0) * 4096.0) + float(m) * 0.125;
    best.y = max(best.y, min(best.x, v));
    best.x = max(best.x, v);
}

// Lead over the second from which the first stands alone.
const float MIX_LEAD = 0.20;

// Both mixed where one stands higher than the other: gravel fills the cracks
// of rock, grass grows between stones.
// `k` returns the share of the second.
vec4 ground_patch(int a, int b, float lead, vec2 at, float bend, float fine, float dist, out float k) {
    vec4 p = material(a, at, bend, fine, dist, false);
    k = 0.0;
    if (lead < MIX_LEAD) {
        float far = ramp(300.0, 1200.0, dist);
        k = 0.5 - 0.5 * ramp(0.0, MIX_LEAD, lead);
        if (far < 1.0) {
            vec4 q = material(b, at, bend, fine, dist, true);
            // With distance the edge is wider than a pixel can show.
            k = mix(ramp(-0.16, 0.16, q.y - p.y - lead * 1.6), k, far);
            p = mix(p, q, k);
        }
    }
    return p;
}

// Roads and streams (sortie_terrain::ways): the way to the nearest one.
uniform highp sampler2D u_ways;
uniform vec3 u_ways_rect;

// Lays `share` of `colour` over what is there; rgb is multiplied by a already.
void lay(inout vec4 over, vec3 colour, float share) {
    over = mix(over, vec4(colour, 1.0), share);
}

// The road or stream at `xz`, to be laid over the ground: colour times
// cover, cover. `pixel` is the size of a pixel on the ground in metres.
vec4 way_at(vec2 xz, float pixel, float dist, float mottle) {
    vec4 over = vec4(0.0);
    if (u_ways_rect.z == 0.0 || dist > 9000.0) {
        return over;
    }
    vec2 uv = (xz - u_ways_rect.xy) * u_ways_rect.z;
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
        return over;
    }
    vec4 way = textureLod(u_ways, uv, 0.0) * 255.0;
    if (way.b < 30.0) {
        return over;
    }
    float d = length(way.rg - 128.0) * 0.5;
    if (d > 26.0) {
        return over;
    }
    float half_m = way.a * 0.1;
    float px = max(pixel, 0.04);
    // Thinner than a pixel it is fainter, not broken.
    #define BAND(from, to) (clamp((d - (from)) / px + 0.5, 0.0, 1.0) * clamp(((to) - d) / px + 0.5, 0.0, 1.0))
    float cover = clamp((half_m - d) / px + 0.5, 0.0, 1.0) * min(1.0, 2.4 * half_m / px);
    cover *= 1.0 - smoothstep(5000.0, 9000.0, dist);
    float shoulder = 1.0 - smoothstep(half_m, half_m + 3.0 + 2.0 * mottle, d);
    shoulder *= 1.0 - smoothstep(600.0, 2500.0, dist);
    if (way.b < 90.0) {
        // Banks wind in and out.
        half_m *= 0.35 + 0.6 * mottle;
        float bed = clamp((half_m - d) / px + 0.5, 0.0, 1.0) * min(1.0, 2.0 * half_m / px);
        cover = bed * (1.0 - smoothstep(2500.0, 6000.0, dist));
        // A stream: dark water over stones, green along it.
#ifdef NORDIC
        vec3 bank = vec3(0.060, 0.082, 0.026);
#else
        vec3 bank = vec3(0.070, 0.084, 0.030);
#endif
        float green = (1.0 - smoothstep(half_m + 2.0, half_m + 8.0 + 8.0 * mottle, d))
            * (1.0 - smoothstep(1500.0, 4000.0, dist));
        lay(over, bank * (0.6 + 0.8 * mottle), 0.5 * green * smoothstep(12.0, 24.0, way.a));
        cover *= 0.75;
        lay(over, vec3(0.045, 0.056, 0.052), cover);
        return over;
    }
    if (way.b < 150.0) {
        // A track: two pale ruts and a strip between them.
        float ruts = BAND(0.35, half_m);
        vec3 dust = mix(TONE[SAND], TONE[SCREE], 0.5) * (0.75 + 0.3 * mottle);
        lay(over, dust, cover * mix(ruts * 0.85 + 0.15, 0.7, smoothstep(0.2, 0.8, px)));
        return over;
    }
    lay(over, TONE[SCREE] * (0.65 + 0.35 * mottle), 0.6 * shoulder);
    vec3 tar = vec3(0.105, 0.104, 0.101) * (0.86 + 0.28 * mottle);
    // Worn by wheels.
    tar *= 1.0 + 0.14 * BAND(0.7, 1.4);
    float close = 1.0 - smoothstep(0.12, 0.5, px);
#ifdef NORDIC
    vec3 middle = vec3(0.62);
#else
    vec3 middle = vec3(0.60, 0.42, 0.06);
#endif
    if (way.b > 210.0) {
        tar = mix(tar, vec3(0.62), 0.85 * close * BAND(half_m - 0.55, half_m - 0.40));
        tar = mix(tar, middle, 0.85 * close * BAND(0.10, 0.24));
    }
    lay(over, tar, cover);
    return over;
    #undef BAND
}
