// Overlay fragment: vertex colour (display-encoded, straight alpha) times two
// coverage terms. The glyph term reads the distance-field atlas and spreads
// the edge over one screen pixel using the field's screen-space derivative,
// so text is sharp at any size. Rectangles and lines sample the atlas's solid
// cell (always inside). The stroke term gives lines a one-pixel soft edge.
in vec2 v_uv;
in vec4 v_color;
in vec3 v_edge;
out vec4 frag_color;

uniform sampler2D u_atlas;

void main() {
    float field = texture(u_atlas, v_uv).r;
    float px = max(fwidth(field), 1.0e-4);
    float glyph = clamp((field - v_edge.z) / px + 0.5, 0.0, 1.0);
    float stroke = clamp(v_edge.y + 0.5 - abs(v_edge.x), 0.0, 1.0);
    float a = v_color.a * glyph * stroke;
    if (a <= 0.0) {
        discard;
    }
    frag_color = vec4(v_color.rgb, a);
}
