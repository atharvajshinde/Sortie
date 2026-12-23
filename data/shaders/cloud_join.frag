// Puts the half-size picture of the clouds (cloud_volume.rs) into the frame.
// Clouds are soft, so smoothing them up costs nothing; the depth written here
// lets terrain and jets in front of them keep their full-size edges.

in vec2 v_ndc;
out vec4 frag_color;

uniform sampler2D u_clouds;      // colour times cover, cover
uniform highp sampler2D u_depth; // distance of the cloud, as depth
uniform vec2 u_texel;            // 1 / size of the half-size picture

void main() {
    vec2 uv = v_ndc * 0.5 + 0.5;
    // Four smoothed looks half a texel out: a small tent, which also takes
    // away the grain of the march.
    vec2 o = 0.5 * u_texel;
    vec4 a = texture(u_clouds, uv + vec2(-o.x, -o.y));
    vec4 b = texture(u_clouds, uv + vec2(o.x, -o.y));
    vec4 c = texture(u_clouds, uv + vec2(-o.x, o.y));
    vec4 d = texture(u_clouds, uv + vec2(o.x, o.y));
    vec4 sum = 0.25 * (a + b + c + d);
    if (sum.a < 0.004) {
        discard;
    }
    // Clear sky is stored as the farthest depth, so the nearest of the four
    // is that of a cloud.
    float near = min(min(texture(u_depth, uv + vec2(-o.x, -o.y)).r,
                         texture(u_depth, uv + vec2(o.x, -o.y)).r),
                     min(texture(u_depth, uv + vec2(-o.x, o.y)).r,
                         texture(u_depth, uv + vec2(o.x, o.y)).r));
    gl_FragDepth = near;
    frag_color = vec4(sum.rgb / sum.a, sum.a);
}
