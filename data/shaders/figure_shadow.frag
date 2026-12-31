// Shadow of an ejected pilot on the ground, from the same map with which they
// shade themselves. It gets softer the farther the ground is from the body.

precision mediump sampler2DShadow;

in vec3 v_rel_pos;
out vec4 frag_color;

uniform sampler2DShadow u_shadow_tex;
uniform mat4 u_shadow_matrix;  // camera-relative metres to shadow texture space
uniform vec4 u_shade;          // colour as displayed, and darkness
uniform float u_radius_m;      // half the width of the map

void main() {
    vec3 p = (u_shadow_matrix * vec4(v_rel_pos, 1.0)).xyz;
    // The map is eight radii deep, with the body in its middle.
    float behind_m = max((p.z - 0.5) * 8.0 * u_radius_m, 0.0);
    float blur = (0.010 + 0.0047 * behind_m) / (2.0 * u_radius_m);
    // Beyond the end of the map everything still lies behind the body.
    float z = min(p.z, 0.9999);
    float sum = 0.0;
    for (int y = -2; y <= 2; y++) {
        for (int x = -2; x <= 2; x++) {
            sum += texture(u_shadow_tex, vec3(p.xy + vec2(float(x), float(y)) * 0.5 * blur, z));
        }
    }
    vec2 edge = smoothstep(vec2(0.5), vec2(0.48), abs(p.xy - 0.5));
    float dark = u_shade.a * (1.0 - sum / 25.0) * edge.x * edge.y;
    if (dark < 0.004) {
        discard;
    }
    frag_color = vec4(u_shade.rgb, dark);
}
