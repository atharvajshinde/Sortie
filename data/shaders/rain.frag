// A curtain of rain under a thundercloud (rain.rs): streaks that hang from the
// cloud base, drawn on upright quads by cloud.vert.

in vec3 v_rel_pos;
in vec2 v_corner; // across, and from the ground (-1) to the cloud (1)
in vec2 v_tile;   // x: which curtain this is
in float v_fade;
flat in float v_near;
out vec4 frag_color;

uniform float u_gloom; // daylight left below the clouds

float streaks(float x) {
    float cell = floor(x);
    float t = x - cell;
    // Rounded: interpolation leaves it a hair off, which the hash would blow up.
    float curtain = floor(v_tile.x + 0.5);
    vec2 ends = fract(sin(vec2(cell, cell + 1.0) * 12.9898 + curtain * 4.137) * 43758.5453);
    return mix(ends.x, ends.y, t * t * (3.0 - 2.0 * t));
}

void main() {
    float x = v_corner.x;
    float up = 0.5 + 0.5 * v_corner.y;
    float fall = 0.42 * streaks(x * 5.0 + 0.3 * up) + 0.33 * streaks(x * 14.0) + 0.25 * streaks(x * 39.0);
    float edge = 1.0 - x * x;
    float a = v_fade * edge * edge * smoothstep(0.22, 0.80, fall + 0.15 * edge);
    // It comes out of the cloud gradually.
    a *= 1.0 - smoothstep(0.86, 1.0, up);
    if (a < 0.004) {
        discard;
    }
    float dist = length(v_rel_pos);
    vec3 light = (u_sky_ambient * 0.60 + u_sun_color * 0.12) * u_gloom + u_ground_ambient * 0.1;
    vec3 c = apply_aerial(light, v_rel_pos / dist, dist);
    frag_color = vec4(encode_output(c).rgb, a);
}
