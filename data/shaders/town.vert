// The houses and bridges of a map's towns (scenery/town.rs), one instance
// each: four walls, two halves of a roof and two gables. The fragment shader
// is scenery.frag.

in vec2 a_place;    // place in the cell, 0 to 65535 along each side
in float a_base_y;  // highest ground at its walls over the sea, metres
in vec4 a_shape;    // long side, short side (0.3 m), direction (1/256 of half
                    // a turn from east towards south), height (0.1 m)
in vec2 a_look;     // what it looks like (sortie_terrain::town), and how far
                    // the walls go down below the ground (0.1 m)

uniform mat4 u_view_proj;
uniform vec3 u_origin_rel_m;
uniform float u_cell_m;
uniform vec2 u_thin_m;     // all houses show up to here; none past the second
uniform float u_count;     // houses in this cell

out vec3 v_rel_pos;
out vec3 v_normal;
out vec4 v_color;
out vec2 v_uv;
out float v_finish;

const vec3 WALLS[8] = vec3[8](
    vec3(0.63, 0.42, 0.33), vec3(0.72, 0.66, 0.57), vec3(0.79, 0.76, 0.70),
    vec3(0.56, 0.47, 0.38), vec3(0.67, 0.61, 0.45), vec3(0.53, 0.56, 0.57),
    vec3(0.60, 0.58, 0.54), vec3(0.60, 0.58, 0.54));
// Tin bare, rusty, red, green, blue and brown, pale, and a concrete slab.
const vec3 ROOFS[8] = vec3[8](
    vec3(0.60, 0.62, 0.63), vec3(0.46, 0.34, 0.27), vec3(0.50, 0.24, 0.20),
    vec3(0.27, 0.40, 0.33), vec3(0.30, 0.40, 0.51), vec3(0.37, 0.31, 0.27),
    vec3(0.70, 0.68, 0.63), vec3(0.58, 0.56, 0.52));

// Part of a cell's houses that is drawn at a distance; `share` in town.rs.
float share(float away) {
    return away <= u_thin_m.x ? 1.0 : pow(u_thin_m.x / away, 1.5);
}

void main() {
    vec3 foot = u_origin_rel_m
              + vec3(a_place.x / 65536.0 * u_cell_m, a_base_y, a_place.y / 65536.0 * u_cell_m);
    float turn = a_shape.z * (3.14159265 / 256.0);
    vec3 along = vec3(cos(turn), 0.0, sin(turn));
    vec3 across = vec3(-along.z, 0.0, along.x);
    vec2 wide = a_shape.xy * 0.3;
    vec2 half_m = 0.5 * wide;
    float top = a_shape.w * 0.1;
    float low = -a_look.y * 0.1;
    int look = int(a_look.x + 0.5);
    bool deck = look == 255;
    bool pier = look == 254;
    bool is_flat = look >= 64;
    bool hall = wide.x * wide.y > 420.0;
    float rise = is_flat ? 0.0 : hall ? min(0.16 * wide.y, 3.0) : 0.30 * min(wide.y, 12.0);
    vec3 wall = WALLS[(look >> 3) & 7];
    vec3 roof = ROOFS[look & 7];
    if (deck || pier) {
        wall = vec3(0.56, 0.55, 0.52);
        roof = deck ? vec3(0.30, 0.30, 0.31) : wall;
        low = deck ? top - 1.1 : low;
    }

    // Corners 0 1 2, 0 2 3 of a quad: left foot, right foot, right top, left top.
    int k = gl_VertexID % 6;
    float right = k == 1 || k == 2 || k == 4 ? 1.0 : -1.0;
    bool high = k == 2 || k >= 4;
    int part = gl_VertexID / 6;
    vec3 p;
    vec3 n;
    v_finish = 0.0;
    if (part < 4) {
        float s = part == 0 || part == 2 ? 1.0 : -1.0;
        bool side = part < 2;
        float y = high ? top : low;
        p = side ? along * right * half_m.x + across * s * half_m.y
                 : across * right * half_m.y + along * s * half_m.x;
        p.y = y;
        n = side ? across * s : along * s;
        // Storeys are 2.9 m here and 3.6 m in the finish.
        v_uv = vec2((right * 0.5 + 0.5) * (side ? wide.x : wide.y), y * (hall ? 1.0 : 3.6 / 2.9));
        v_color = vec4(wall, 1.0);
        v_finish = deck || pier ? 0.0 : hall ? 1.0 : 3.0;
    } else if (part < 6) {
        float s = part == 4 ? 1.0 : -1.0;
        vec2 eave = half_m + (is_flat ? vec2(0.0) : vec2(0.4, 0.5));
        float drop = rise * 0.5 / half_m.y;
        p = along * right * eave.x + across * (high ? 0.0 : s * eave.y);
        p.y = high ? top + rise : top - drop;
        n = normalize(across * s * rise + vec3(0.0, half_m.y, 0.0));
        v_uv = vec2(right * eave.x + 40.0, high ? 0.0 : eave.y);
        v_color = vec4(roof, 1.0);
        v_finish = is_flat ? 0.0 : 1.0;
    } else {
        // Both gables: three corners each.
        float s = k < 3 ? 1.0 : -1.0;
        int c = k % 3;
        p = along * s * half_m.x + across * (c == 0 ? -half_m.y : c == 1 ? half_m.y : 0.0);
        p.y = c == 2 ? top + rise : top;
        n = along * s;
        v_uv = vec2(0.0);
        v_color = vec4(wall * 0.94, 1.0);
    }

    // No two alike, without a byte for it.
    float own = fract(sin(dot(a_place, vec2(0.0129898, 0.078233))) * 43758.5453);
    // Sun and dust have bleached most of the paint.
    float grey = dot(v_color.rgb, vec3(0.30, 0.59, 0.11));
    float faded = 0.35 + 0.40 * fract(own * 7.31);
    v_color.rgb = mix(v_color.rgb, grey * vec3(1.04, 1.0, 0.94), faded);
    v_color.rgb *= 0.74 + 0.24 * own;

    // Far away only the larger ones are left. Each sinks into the ground.
    float away = length(foot);
    float rank = (float(gl_InstanceID) + 0.5) / u_count;
    float grown = clamp((share(away) - rank) / 0.06 + 0.02, 0.0, 1.0);
    if (deck || pier) {
        grown = 1.0;
    }
    grown *= clamp((u_thin_m.y - away) / (0.12 * u_thin_m.y), 0.0, 1.0);
    v_rel_pos = foot + p;
    v_rel_pos.y -= (1.0 - grown) * (top + rise);
    v_normal = n;
    v_sun = sun_reaching(foot);
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
    if (grown <= 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0); // left out
    }
}
