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

// Glare around the sun as a camera or eye sees it: a bright core a few
// degrees wide and six faint spikes. Drawn only on sky pixels, so terrain,
// aircraft and the canopy frame occlude it with no extra pass or query.
vec3 sun_glare(vec3 d, float mu) {
    float a = acos(clamp(mu, -1.0, 1.0));
    float core = exp(-a * 45.0) * 0.8 + exp(-a * 10.0) * 0.10;
    // Spikes: angle around the sun in the plane facing the viewer.
    vec3 t1 = normalize(cross(u_sun_dir, abs(u_sun_dir.y) < 0.95 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0)));
    vec3 t2 = cross(u_sun_dir, t1);
    // Offset keeps atan() defined at the sun's centre, where both are zero.
    float phi = atan(dot(d, t2), dot(d, t1) + 1.0e-6);
    float spikes = pow(abs(cos(phi * 3.0)), 140.0) * exp(-a * 30.0) * 0.12;
    // Low sun shines through more air and glares less.
    float strength = smoothstep(-0.02, 0.25, u_sun_dir.y);
    return u_sun_color * (core + spikes) * strength;
}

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
        // The environment cube is baked without the sun; beyond 20 degrees
        // the glare adds under 0.3% and is skipped.
        if (u_sun_disc > 0.5 && mu > 0.94) {
            c += sun_glare(d, mu);
        }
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
