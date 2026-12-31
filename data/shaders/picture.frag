// The picture as it was saved: display-encoded, like the rest of the menus.
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_picture;
uniform float u_opacity;

void main() {
    frag_color = vec4(texture(u_picture, v_uv).rgb, u_opacity);
}
