// Trees (forest.rs), one instance each: two crossed cards, three near the
// camera. The fragment shader is scenery.frag in mode 1.

in vec2 a_place;    // place in the tile, 0 to 65535 along each side
in float a_base_y;  // foot of the trunk over the tile's origin, metres
in vec2 a_facing;   // cosine and sine of the first card's direction
in float a_height;  // metres times 1024
in vec2 a_look;     // brightness as an sRGB byte, silhouette 0 or 1

uniform mat4 u_view_proj;
uniform vec3 u_origin_rel_m;
uniform float u_tile_m;
uniform vec2 u_reach_m;    // farthest tree, farthest with three cards

out vec3 v_rel_pos;
out vec3 v_normal;
out vec4 v_color;
out vec2 v_uv;
out float v_finish;

void main() {
    vec3 base = u_origin_rel_m
              + vec3(a_place.x / 65535.0 * u_tile_m, a_base_y, a_place.y / 65535.0 * u_tile_m);
    int card = gl_VertexID / 6;
    int k = gl_VertexID % 6;
    // Corners 0 1 2, 0 2 3: left foot, right foot, right top, left top.
    bool right = k == 1 || k == 2 || k == 4;
    bool top = k == 2 || k >= 4;
    bool near = length(base) < u_reach_m.y;
    // The first card turned by a half or a third of a half turn for each.
    vec2 turn = card == 0 ? vec2(1.0, 0.0)
              : !near ? vec2(0.0, 1.0)
              : card == 1 ? vec2(0.5, 0.8660254) : vec2(-0.5, 0.8660254);
    vec2 dir = vec2(a_facing.x * turn.x - a_facing.y * turn.y,
                    a_facing.y * turn.x + a_facing.x * turn.y);
    float height = a_height / 1024.0;
    float side = right ? 0.34 : -0.34;
    v_rel_pos = base + height * vec3(dir.x * side, top ? 1.0 : 0.0, dir.y * side);
    v_normal = normalize(vec3(-dir.y, 0.35, dir.x));
    v_color = vec4(vec3(a_look.x / 255.0), 1.0);
    v_uv = vec2(0.5 * a_look.y + (right ? 0.5 : 0.0), top ? 1.0 : 0.0);
    v_finish = 0.0;
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
    if (length(base.xz) > u_reach_m.x || (card == 2 && !near)) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0); // left out
    }
}
