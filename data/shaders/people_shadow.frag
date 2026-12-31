// Shadows of people on the ground: sharp at the feet, softer the farther the
// ground is from what throws them.

in vec3 v_rel_pos;
in vec2 v_uv;
in vec3 v_soft;
flat in vec4 v_cell;
flat in vec3 v_color;
out vec4 frag_color;

uniform sampler2D u_mask;
uniform sampler2D u_jet;     // the nearest jet seen from the sun
uniform mat4 u_jet_light;    // camera-relative metres to that picture
uniform float u_jet_on;

float covered(vec2 off) {
    return texture(u_mask, clamp(v_uv + off * v_soft.xy, v_cell.xy, v_cell.zw)).r;
}

void main() {
    // A ring of eight round the middle, turned so that no tap lines up.
    float sum = 2.0 * covered(vec2(0.0));
    sum += covered(vec2(0.92, 0.38)) + covered(vec2(-0.92, -0.38));
    sum += covered(vec2(-0.38, 0.92)) + covered(vec2(0.38, -0.92));
    sum += covered(vec2(0.46, 0.27)) + covered(vec2(-0.46, -0.27));
    sum += covered(vec2(-0.27, 0.46)) + covered(vec2(0.27, -0.46));
    float dark = v_soft.z * sum * 0.1;
    if (u_jet_on > 0.5) {
        // Under a wing there is no sun to keep off.
        vec2 at = (u_jet_light * vec4(v_rel_pos, 1.0)).xy * 0.5 + 0.5;
        if (all(greaterThan(at, vec2(0.0))) && all(lessThan(at, vec2(1.0)))) {
            dark *= 1.0 - texture(u_jet, at).r;
        }
    }
    if (dark < 0.004) {
        discard;
    }
    frag_color = vec4(v_color, dark);
}
