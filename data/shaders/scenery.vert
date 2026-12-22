// Batched static scenery (trees, airbase buildings, their ground shadows).
// Positions are relative to the batch origin; the origin is moved to the
// camera-relative frame by one uniform.

in vec3 a_position;
in vec4 a_normal;   // xyz normal, w finish (Finish in scenery.rs)
in vec4 a_color;    // sRGB colour, alpha
in vec2 a_uv;       // tree atlas coordinates, metres on a wall, or lamp corner

uniform mat4 u_view_proj;
uniform vec3 u_origin_rel_m;

out vec3 v_rel_pos;
out vec3 v_normal;
out vec4 v_color;
out vec2 v_uv;
out float v_finish;

void main() {
    v_rel_pos = a_position + u_origin_rel_m;
    v_normal = a_normal.xyz;
    v_color = a_color;
    v_uv = a_uv;
    // Drivers scale signed bytes in two ways; 126 rounds right for both.
    v_finish = floor(a_normal.w * 126.0 + 0.5);
    if (v_finish > 6.5) {
        // Lamps face the camera and stay about a pixel wide far away.
        float d = length(v_rel_pos);
        vec3 dir = v_rel_pos / max(d, 1e-3);
        vec3 right = normalize(cross(dir, vec3(0.0, 1.0, 0.0)) + vec3(1e-5, 0.0, 0.0));
        float r = v_finish > 7.5 ? max(0.16, min(d, 9000.0) * 0.0011)
                                 : max(0.13, min(d, 4000.0) * 0.0006);
        // Grow upwards, not into the ground.
        v_rel_pos += right * a_uv.x * r + cross(right, dir) * a_uv.y * r;
        v_rel_pos.y += r - 0.13;
    }
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
}
