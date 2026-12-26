// A picture on a menu card. Positions are in framebuffer pixels with the
// origin at the top-left corner.
in vec2 a_position;
in vec2 a_uv;

uniform vec2 u_viewport_px;

out vec2 v_uv;

void main() {
    v_uv = a_uv;
    gl_Position = vec4(a_position.x / u_viewport_px.x * 2.0 - 1.0,
                       1.0 - a_position.y / u_viewport_px.y * 2.0, 0.0, 1.0);
}
