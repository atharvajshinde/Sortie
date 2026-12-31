// The people of the airbase (crates/sortie-render/src/people.rs). Positions
// are already posed and relative to the camera. Potato is lit here, like the
// jets in aircraft_potato.vert.

in vec3 a_position;
in vec4 a_normal;  // and the light of lamps on Potato
in vec2 a_uv;  // 0 to 65535

uniform mat4 u_view_proj;

out vec3 v_rel_pos;
out vec2 v_uv;

#ifdef POTATO
uniform vec3 u_sun_dir;
uniform vec3 u_sun_color;
uniform vec3 u_sky_ambient;
uniform vec3 u_ground_ambient;
uniform vec3 u_horizon;
uniform float u_haze_density_per_m;
uniform float u_haze_scale_height_m;
uniform float u_camera_y_m;
out vec3 v_light;
out vec3 v_haze_color;
out float v_haze_trans;
#else
out vec3 v_normal;
#endif

void main() {
    v_rel_pos = a_position;
    v_uv = a_uv / 65535.0;
#ifdef POTATO
    vec3 n = normalize(a_normal.xyz);
    // A little light reaches past the edge of the shade: few triangles would
    // otherwise show as facets.
    float sun = max(dot(n, u_sun_dir) + 0.12, 0.0) / 1.12;
    vec3 hemi = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y);
    v_light = u_sun_color * sun + hemi * 1.18 + vec3(1.0, 0.85, 0.66) * a_normal.w;
    float dist = max(length(a_position), 1e-4);
    float x = a_position.y / u_haze_scale_height_m;
    float g = abs(x) < 1e-3 ? 1.0 - 0.5 * x : (1.0 - exp(-x)) / x;
    v_haze_trans = exp(-u_haze_density_per_m * exp(-u_camera_y_m / u_haze_scale_height_m) * dist * g);
    v_haze_color = u_horizon * 0.9;
#else
    v_normal = a_normal.xyz;
#endif
    gl_Position = u_view_proj * vec4(a_position, 1.0);
}
