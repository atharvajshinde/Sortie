// Stars as small squares of light of a fixed size on the screen, at the far
// plane. The brighter, the larger: a display cannot show their true range.

in vec4 a_star; // direction in the catalogue's axes, magnitude; as u16
in vec4 a_look; // colour, corner; as u8

uniform mat4 u_view_proj;
uniform mat4 u_sky;         // catalogue to world
uniform float u_limit;      // magnitude of the faintest star that shows
uniform vec3 u_depth;       // optical depth of the air straight up
uniform float u_horizon_y;
uniform vec2 u_pixel;       // size of a pixel in clip space
uniform float u_time_s;
uniform float u_gain;       // makes up for what anti-aliasing takes

out vec2 v_corner;
out vec3 v_color;

void main() {
    vec3 d = mat3(u_sky) * (a_star.xyz / 65535.0 * 2.0 - 1.0);
    float magnitude = a_star.w * 0.001 - 2.0;
    // Low stars shine through more air, which reddens and dims them.
    float height = d.y - u_horizon_y;
    float air = 1.0 / (max(height, 0.0) + 0.025);
    vec3 through = exp(-u_depth * air);
    // Light against that of the faintest star that shows.
    float flux = pow(10.0, 0.4 * (u_limit - magnitude)) * through.g;
    // It also makes them flicker.
    float beat = u_time_s * (5.0 + fract(a_star.x * 0.37) * 6.0) + a_star.y;
    flux *= 1.0 + 0.22 * min(air * 0.12, 1.0) * sin(beat) * sin(beat * 0.37 + a_star.z);
    float level = 0.14 * pow(max(flux, 0.0), 0.42) * smoothstep(0.9, 2.2, flux);
    vec4 at = u_view_proj * vec4(d, 0.0);
    if (level < 0.012 || height < 0.0 || at.w <= 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        v_corner = vec2(0.0);
        v_color = vec3(0.0);
        return;
    }
    vec2 corner = vec2(mod(a_look.w, 2.0), floor(a_look.w * 0.5)) * 2.0 - 1.0;
    float radius = 1.7 + 0.9 * min(level, 2.5);
    v_corner = corner;
    v_color = a_look.rgb / 255.0 * sqrt(through / max(through.g, 1e-4)) * min(level * 1.6 * u_gain, 1.0);
    gl_Position = vec4(at.xy + corner * radius * u_pixel * at.w, at.w, at.w);
}
