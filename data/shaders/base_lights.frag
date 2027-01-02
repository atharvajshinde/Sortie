// Lamps of the airbase that light what is near them at night. Shared by the
// terrain and the scenery, in runway space: metres across and along from the
// runway's middle. Places agree with airbase.rs; a test there compares them.

const float FLOOD_ACROSS_M = 219.0;
const float FLOOD_HEIGHT_M = 17.0;
const vec2 FLOOD_ALONG_M = vec2(78.0, 200.0);
// Across, along, height, strength at one metre.
const int POSTS = 6;
const vec4 POST[POSTS] = vec4[POSTS](
    vec4(230.0, -120.0, 8.0, 90.0),  // open hangar
    vec4(233.0, -235.0, 5.5, 50.0),  // open shelter
    vec4(442.0, 60.0, 5.0, 110.0),    // gate
    vec4(369.0, 114.0, 9.0, 260.0),   // vehicle park
    vec4(236.0, -8.0, 4.0, 35.0),    // tower entrance
    vec4(300.0, 40.0, 6.0, 70.0));   // fire station
const vec3 POST_COLOR = vec3(1.0, 0.88, 0.70);

// How far this map's layout moved the base, across and along, and how far
// along it the open hangar and the tower. Zero on most maps.
uniform vec4 u_base;

// 1 in starlight, 0 by day, like the jet's own lamp (lamp.rs).
float night_share() {
    vec3 up = u_sun_color * max(u_sun_dir.y, 0.0) + u_sky_ambient;
    float day = dot(up, vec3(0.2126, 0.7152, 0.0722)) / 0.16;
    return 1.0 / (1.0 + day * day * day);
}

// Light at runway-space `lp`, `h` metres above the field, on a surface with
// the world normal `n`. `dir` is the runway's direction in x and z.
vec3 base_light(vec2 lp, float h, vec3 n, vec2 dir) {
    float night = night_share();
    lp -= u_base.xy;
    if (night < 0.02 || lp.x < 90.0 || lp.x > 480.0 || abs(lp.y) > 330.0) {
        return vec3(0.0);
    }
    vec3 nl = vec3(-dir.y * n.x + dir.x * n.z, n.y, dir.x * n.x + dir.y * n.z);
    float lit = 0.0;
    // Flood lights look across the apron and down.
    float side = lp.y < 0.0 ? -1.0 : 1.0;
    for (int i = 0; i < 2; i++) {
        vec3 d = vec3(FLOOD_ACROSS_M - lp.x, FLOOD_HEIGHT_M - h, side * FLOOD_ALONG_M[i] - lp.y);
        float r2 = dot(d, d);
        float inv = inversesqrt(r2);
        float beam = smoothstep(-0.15, 0.55, d.x * inv);
        lit += 1500.0 * beam * max(dot(nl, d) * inv, 0.0) / (r2 + 60.0);
    }
    for (int i = 0; i < POSTS; i++) {
        float moved = i == 0 ? u_base.z : i == 4 ? u_base.w : 0.0;
        vec3 d = vec3(POST[i].x - lp.x, POST[i].z - h, POST[i].y + moved - lp.y);
        float r2 = dot(d, d);
        lit += POST[i].w * max(dot(nl, d), 0.0) * inversesqrt(r2) / (r2 + 12.0);
    }
    return POST_COLOR * (night * lit / (1.0 + lit));
}
