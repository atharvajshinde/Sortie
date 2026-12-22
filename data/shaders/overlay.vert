// Screen-space overlay quads (HUD, menus, profiler). Positions are in
// framebuffer pixels with the origin at the top-left corner.
in vec2 a_position;
in vec2 a_uv;
in vec4 a_color;
// x: signed pixel distance across a stroke, y: stroke half-width in pixels,
// z: distance-field threshold.
in vec3 a_edge;

uniform vec2 u_viewport_px;

out vec2 v_uv;
out vec4 v_color;
out vec3 v_edge;

void main() {
    vec2 ndc = vec2(a_position.x / u_viewport_px.x * 2.0 - 1.0,
                    1.0 - a_position.y / u_viewport_px.y * 2.0);
    v_uv = a_uv;
    v_color = a_color;
    v_edge = a_edge;
    gl_Position = vec4(ndc, 0.0, 1.0);
}
