// One triangle at the far plane around the moon and its glow.
uniform mat4 u_view_proj;
uniform vec3 u_moon_dir;
uniform vec3 u_right;
uniform vec3 u_up;

// 1.6 times its true size, as large as it feels.
const float MOON_RADIUS_RAD = 0.0072;
const float GLOW_RADII = 14.0;         // as in moon.frag

out vec2 v_at;  // from the moon's centre, in its radii
out vec3 v_dir;

void main() {
    // An equilateral triangle around the unit circle.
    float turn = float(gl_VertexID) * 2.0943951;
    v_at = vec2(sin(turn), cos(turn)) * 2.0 * GLOW_RADII;
    v_dir = u_moon_dir + (u_right * v_at.x + u_up * v_at.y) * MOON_RADIUS_RAD;
    vec4 at = u_view_proj * vec4(v_dir, 0.0);
    gl_Position = vec4(at.xy, at.w, at.w);
}
