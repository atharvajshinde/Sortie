// Analytic sky and the flat plain beyond the terrain.
//
// Above the horizon: the shared sky model, plus the sun disc. Below it: the
// featureless plain at u_plain_y_m (the level the terrain's edge blends
// down to), lit and hazed exactly like terrain, so the map edge disappears
// into the distance. Also renders the faces of the sky environment cube.

in vec2 v_ndc;
out vec4 frag_color;

uniform vec2 u_tan_half_fov;      // (tan(horizontal fov / 2), tan(vertical fov / 2))
uniform vec3 u_cam_right;         // world-space camera basis, Y up
uniform vec3 u_cam_up;
uniform vec3 u_cam_forward;
uniform vec3 u_plain_albedo;      // linear RGB
uniform float u_plain_y_m;        // altitude of the plain
uniform float u_sun_disc;         // 1 draws the sun disc, 0 leaves it out

void main() {
    vec3 d = normalize(u_cam_forward
                       + v_ndc.x * u_tan_half_fov.x * u_cam_right
                       + v_ndc.y * u_tan_half_fov.y * u_cam_up);
    float mu = dot(d, u_sun_dir);
    // Chord length is a precise small-angle distance to the sun; dot() near
    // 1.0 is not, and makes the disc edge lumpy in single precision. The
    // derivative is taken here, outside any non-uniform branch.
    float sun_angle = length(d - u_sun_dir);
    float sun_aa = 1.5 * fwidth(sun_angle);

    float height = u_camera_y_m - u_plain_y_m;
    vec3 c;
    if (d.y >= 0.0 || height <= 0.0) {
        c = sky_radiance(d, mu);
        float disc = 1.0 - smoothstep(SUN_ANGULAR_RADIUS_RAD - sun_aa,
                                      SUN_ANGULAR_RADIUS_RAD + sun_aa, sun_angle);
        c = mix(c, u_sun_color * 3.0, disc * u_sun_disc);
    } else {
        float dist = height / max(-d.y, 1e-5);
        vec3 ground = light_matte(u_plain_albedo, vec3(0.0, 1.0, 0.0), 1.0, 1.0);
        c = apply_aerial(ground, d, dist);
    }

    frag_color = encode_output(c);
}
