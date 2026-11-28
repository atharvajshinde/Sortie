// Overlay fragment: vertex colour (display-encoded, straight alpha) modulated
// by font-atlas coverage. Untextured quads sample the atlas's solid cell.
in vec2 v_uv;
in vec4 v_color;
out vec4 frag_color;

uniform sampler2D u_atlas;

void main() {
    float coverage = texture(u_atlas, v_uv).r;
    frag_color = vec4(v_color.rgb, v_color.a * coverage);
}
