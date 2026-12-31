// The farthest solid thing in each tile of the finished scene, as depth.
// cloud_volume.frag leaves out the rays that end behind it (cloud_volume.rs).

out vec4 frag_color;

uniform highp sampler2D u_depth; // of the finished opaque scene
uniform vec2 u_last;             // last pixel of it that is used

void main() {
    ivec2 corner = ivec2(gl_FragCoord.xy) * TILE;
    ivec2 last = ivec2(u_last);
    float far = 0.0;
    for (int y = 0; y < TILE; y++) {
        for (int x = 0; x < TILE; x++) {
            far = max(far, texelFetch(u_depth, min(corner + ivec2(x, y), last), 0).r);
        }
    }
    gl_FragDepth = far;
    frag_color = vec4(0.0);
}
