// What the ground is made of (D-851, D-852): eight photographed materials
// chosen by land cover, slope, height and wetness, and the slopes of the
// invented relief. Included by terrain.frag, which gives the satellite colour
// that tints it all from afar.

uniform highp sampler2DArray u_materials;       // colour over its average, halved; a: height
uniform highp sampler2DArray u_material_slopes; // slope along u and v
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
// Side of a tile and height of its relief, metres.
const vec2 TILE[8] = vec2[8](
    vec2(9.0, 0.95), vec2(4.6, 0.26), vec2(5.6, 0.10), vec2(4.2, 0.12),
    vec2(5.0, 0.14), vec2(5.0, 0.05), vec2(12.0, 0.10), vec2(6.0, 0.24)
);
const float MATERIAL_SLOPE_SCALE = 56.0; // SLOPE_SCALE in materials.rs

// The invented shape of sortie_terrain::relief, as slopes. The numbers and
// the formula are those of relief.rs.
const float GULLY_TILE_M = 620.0;
const float CRAG_TILE_M = 173.0;
const float GULLY_WAYS = 8.0;
const float GULLY_M = 7.0;
const float CRAG_M = 4.2;
const float HUMMOCK_M = 0.35;
const float RELIEF_SLOPE_SCALE = 90.0;

vec2 gully_slope(vec2 xz, float way, vec2 gx, vec2 gy) {
    float a = way * (3.14159265 / GULLY_WAYS);
    vec2 run = vec2(cos(a), sin(a));
    vec2 side = vec2(-run.y, run.x);
    const float K = 1.0 / GULLY_TILE_M;
    vec2 uv = vec2(dot(xz, side), dot(xz, run)) * K + vec2(0.37, 0.61) * way;
    vec2 s = textureGrad(u_relief, uv, vec2(dot(gx, side), dot(gx, run)) * K,
                         vec2(dot(gy, side), dot(gy, run)) * K).rg * 2.0 - 1.0;
    return s.x * side + s.y * run;
}

// Slope (dh/dx, dh/dz) of the invented shape on ground of slope `grad`.
vec2 relief_slope(vec2 xz, vec2 grad, float rock, vec2 gx, vec2 gy) {
    float steep = length(grad);
    float gully = smoothstep(0.06, 0.70, steep);
    float crag = smoothstep(0.45, 1.15, steep) * (0.35 + 0.65 * rock);
    vec2 s = vec2(0.0);
    if (gully > 0.0) {
        float turn = atan(grad.y, grad.x) * (GULLY_WAYS / 3.14159265);
        turn = mod(turn, GULLY_WAYS);
        float way = floor(turn);
#ifdef PLAIN_GROUND
        way = mod(floor(turn + 0.5), GULLY_WAYS);
        s = gully_slope(xz, way, gx, gy);
#else
        float f = smoothstep(0.25, 0.75, turn - way);
        s = mix(gully_slope(xz, way, gx, gy), gully_slope(xz, mod(way + 1.0, GULLY_WAYS), gx, gy), f);
#endif
        s *= GULLY_M * gully * (RELIEF_SLOPE_SCALE / GULLY_TILE_M);
    }
    const float K = 1.0 / CRAG_TILE_M;
    vec2 c = textureGrad(u_relief, xz * K, gx * K, gy * K).ba * 2.0 - 1.0;
    return s + c * ((CRAG_M * crag + HUMMOCK_M * (1.0 - crag)) * (RELIEF_SLOPE_SCALE * K));
}

// One place on a material: colour factor (1 = the tint), height, and the
// bump to take off the normal.
struct Patch {
    vec3 colour;
    float height;
    vec3 bump;
};

#ifdef PLAIN_GROUND
Patch material(int m, vec3 at, vec3 n, float steep, vec3 dx, vec3 dy, float dist) {
    float k = 1.0 / TILE[m].x;
    vec4 a = textureGrad(u_materials, vec3(at.xz * k, float(m)), dx.xz * k, dy.xz * k);
    vec4 b = textureGrad(u_materials, vec3(at.zx * (k * 0.0931) + 0.31, float(m)), dx.zx * (k * 0.0931), dy.zx * (k * 0.0931));
    Patch p;
    p.colour = a.rgb * 2.0 * mix(vec3(1.0), b.rgb * 2.0, 0.75);
    p.height = a.a;
    p.bump = vec3(0.0);
    return p;
}
#else
// `uv` in tiles, in the plane spanned by `u_axis` and `v_axis`.
void add_layer(int m, vec2 uv, vec2 gx, vec2 gy, float slope_gain, float share, vec3 u_axis, vec3 v_axis, inout Patch p) {
    vec3 at = vec3(uv, float(m));
    vec4 c = textureGrad(u_materials, at, gx, gy);
    vec2 s = textureGrad(u_material_slopes, at, gx, gy).rg * 2.0 - 1.0;
#ifdef RICH
    // The same material from another place, in soft patches: no row of equal
    // stones shows.
    vec3 other = vec3(uv + vec2(0.443, 0.217), float(m));
    float swap = smoothstep(0.38, 0.62, soft_noise(uv * 0.61 + float(m) * 7.0));
    if (swap > 0.0) {
        c = mix(c, textureGrad(u_materials, other, gx, gy), swap);
        s = mix(s, textureGrad(u_material_slopes, other, gx, gy).rg * 2.0 - 1.0, swap);
    }
#endif
    p.colour += share * c.rgb * 2.0;
    p.height += share * c.a;
    p.bump += share * slope_gain * (s.x * u_axis + s.y * v_axis);
}

Patch material(int m, vec3 at, vec3 n, float steep, vec3 dx, vec3 dy, float dist) {
    float k = 1.0 / TILE[m].x;
    float gain = TILE[m].y * k * MATERIAL_SLOPE_SCALE;
    // Steep rock is seen from the side: textures from above would smear.
    float side = m <= SCREE ? smoothstep(0.75, 1.25, steep) : 0.0;
    const vec3 X = vec3(1.0, 0.0, 0.0);
    const vec3 Y = vec3(0.0, 1.0, 0.0);
    const vec3 Z = vec3(0.0, 0.0, 1.0);
    bool along_z = abs(n.x) > abs(n.z);
    vec3 across = along_z ? Z : X;
    // Two sizes of the same material: what the eye sees near the camera,
    // and outcrops and patches that carry it to the middle distance.
    Patch p = Patch(vec3(0.0), 0.0, vec3(0.0));
    Patch q = p;
    const mat2 TURN = mat2(0.809, 0.588, -0.588, 0.809);
    const float WIDE = 0.1273;
    if (side < 1.0) {
        if (dist < 900.0) {
            add_layer(m, at.xz * k, dx.xz * k, dy.xz * k, gain, 1.0 - side, X, Z, p);
        }
        float w = k * WIDE;
        add_layer(m, TURN * at.xz * w, TURN * dx.xz * w, TURN * dy.xz * w, gain, 1.0 - side,
                  vec3(0.809, 0.0, -0.588), vec3(0.588, 0.0, 0.809), q);
    }
    if (side > 0.0) {
        vec2 a = along_z ? at.zy : at.xy;
        vec2 ax = along_z ? dx.zy : dx.xy;
        vec2 ay = along_z ? dy.zy : dy.xy;
        if (dist < 900.0) {
            add_layer(m, a * k, ax * k, ay * k, gain, side, across, Y, p);
        }
        float w = k * WIDE;
        add_layer(m, a * w + 0.37, ax * w, ay * w, gain, side, across, Y, q);
    }
    float near = 1.0 - smoothstep(450.0, 900.0, dist);
    p.colour = mix(vec3(1.0), p.colour, near) * mix(vec3(1.0), q.colour, 0.85);
    p.height = mix(0.5, p.height, near) * 0.65 + 0.35 * q.height;
    p.bump = p.bump * near + q.bump * 0.8;
    return p;
}
#endif

// The two strongest of the weights `w`, mixed where one stands higher than
// the other: gravel fills the cracks of rock, grass grows between stones.
Patch ground_patch(float w[8], vec3 tint_near, vec3 at, vec3 n, float steep, vec3 dx, vec3 dy, float dist, out vec3 tone) {
    int a = 0;
    int b = 1;
    if (w[1] > w[0]) {
        a = 1;
        b = 0;
    }
    for (int i = 2; i < 8; i++) {
        if (w[i] > w[a]) {
            b = a;
            a = i;
        } else if (w[i] > w[b]) {
            b = i;
        }
    }
    Patch p = material(a, at, n, steep, dx, dy, dist);
    tone = TONE[a];
    float lead = w[a] - w[b];
    if (lead < 0.55 && w[b] > 0.02) {
        Patch q = material(b, at, n, steep, dx, dy, dist);
        float k = smoothstep(-0.16, 0.16, q.height - p.height - lead * 1.6);
        // With distance the edge is wider than a pixel can show.
        k = mix(k, w[b] / (w[a] + w[b]), smoothstep(300.0, 1500.0, dist));
        tone = mix(tone, TONE[b], k);
        p.colour = mix(p.colour, q.colour, k);
        p.bump = mix(p.bump, q.bump, k);
        p.height = mix(p.height, q.height, k);
    }
    return p;
}

// Roads and streams (sortie_terrain::ways): the way to the nearest one.
uniform highp sampler2D u_ways;
uniform vec3 u_ways_rect;

// Lays the road or stream at `xz` over the ground. `pixel` is the size of a
// pixel on the ground in metres. Returns how much of it is covered.
float lay_way(vec2 xz, float pixel, float dist, float mottle, inout vec3 albedo) {
    if (u_ways_rect.z == 0.0 || dist > 9000.0) {
        return 0.0;
    }
    vec2 uv = (xz - u_ways_rect.xy) * u_ways_rect.z;
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
        return 0.0;
    }
    vec4 way = textureLod(u_ways, uv, 0.0) * 255.0;
    if (way.b < 30.0) {
        return 0.0;
    }
    float d = length(way.rg - 128.0) * 0.5;
    if (d > 26.0) {
        return 0.0;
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
        // A stream: dark water over stones, green along it.
#ifdef NORDIC
        vec3 bank = vec3(0.060, 0.082, 0.026);
#else
        vec3 bank = vec3(0.070, 0.084, 0.030);
#endif
        float green = (1.0 - smoothstep(half_m + 2.0, half_m + 8.0 + 8.0 * mottle, d))
            * (1.0 - smoothstep(1500.0, 4000.0, dist));
        albedo = mix(albedo, bank * (0.6 + 0.8 * mottle), 0.65 * green * smoothstep(1.5, 2.4, half_m));
        cover *= 0.85;
        albedo = mix(albedo, vec3(0.030, 0.040, 0.040), cover);
        return cover;
    }
    if (way.b < 150.0) {
        // A track: two pale ruts and a strip between them.
        float ruts = BAND(0.35, half_m);
        vec3 dust = mix(TONE[SAND], TONE[SCREE], 0.5) * (0.75 + 0.3 * mottle);
        albedo = mix(albedo, dust, cover * mix(ruts * 0.85 + 0.15, 0.7, smoothstep(0.2, 0.8, px)));
        return cover * 0.6;
    }
    albedo = mix(albedo, TONE[SCREE] * (0.65 + 0.35 * mottle), 0.6 * shoulder);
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
    albedo = mix(albedo, tar, cover);
    return cover;
    #undef BAND
}
