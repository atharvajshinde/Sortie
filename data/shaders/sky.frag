// Sky and the plain beyond the terrain.
//
// Above the horizon: the shared sky model, plus the sun disc. Below it: the
// featureless plain at u_plain_y_m (the level the terrain's edge blends
// down to), lit and hazed exactly like terrain, so the map edge disappears
// into the distance. Far out it curves away with the Earth. Also renders the faces of the sky environment cube.

in vec2 v_ndc;
out vec4 frag_color;

uniform vec2 u_tan_half_fov;      // (tan(horizontal fov / 2), tan(vertical fov / 2))
uniform vec3 u_cam_right;         // world-space camera basis, Y up
uniform vec3 u_cam_up;
uniform vec3 u_cam_forward;
uniform vec3 u_plain_albedo;      // linear RGB
uniform float u_plain_y_m;        // altitude of the plain
uniform float u_sun_disc;         // 1 draws the sun disc, 0 leaves it out
uniform vec3 u_disc_color;        // sunlight at the camera's altitude
uniform vec2 u_plain_km;          // flat radius of the plain, Earth radius
#ifdef SEA
uniform vec2 u_sea_eye;           // camera x and z in world metres
const float OPEN_SEA_M = 1000.0;  // from any shore
#endif

// Glare around the sun as a camera or eye sees it: a bright core a few
// degrees wide and six faint spikes. Drawn only on sky pixels, so terrain,
// aircraft and the canopy frame occlude it with no extra pass or query.
vec3 sun_glare(vec3 d, float mu) {
    float a = acos(clamp(mu, -1.0, 1.0));
    float core = exp(-a * 45.0) * 0.8 + exp(-a * 10.0) * 0.10;
    // Fades to nothing where main() stops drawing it; a cut-off, however
    // faint, shows as a ring against a dark sky.
    core *= smoothstep(0.94, 0.985, mu);
    // Spikes: angle around the sun in the plane facing the viewer.
    vec3 t1 = normalize(cross(u_sun_dir, abs(u_sun_dir.y) < 0.95 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0)));
    vec3 t2 = cross(u_sun_dir, t1);
    // Offset keeps atan() defined at the sun's centre, where both are zero.
    float phi = atan(dot(d, t2), dot(d, t1) + 1.0e-6);
    float spikes = pow(abs(cos(phi * 3.0)), 140.0) * exp(-a * 30.0) * 0.12;
    // Low sun shines through more air and glares less.
    float strength = smoothstep(-0.02, 0.25, u_sun_dir.y);
    return u_disc_color * (core + spikes) * strength;
}

// The sun behind the moon: the crescent that is left, and in totality the
// corona round a black disc. `blur` is the softness of an edge, radians.
const float MOON_RATIO = 1.076;        // as in eclipse.rs
// Drawn larger than it is, as large as it feels; it grows as the moon moves in.
const float ECLIPSE_SIZE = 2.6;

vec3 eclipsed_sun(vec3 sky, vec3 d, float blur) {
    float dark = u_eclipse.z;
    float radius = SUN_ANGULAR_RADIUS_RAD * mix(1.0, ECLIPSE_SIZE, smoothstep(0.0, 0.25, dark));
    vec3 right = normalize(cross(u_sun_dir, vec3(0.0, 1.0, 0.0)));
    vec3 up = cross(right, u_sun_dir);
    // In radii of the sun.
    vec2 at = vec2(dot(d, right), dot(d, up)) / radius;
    float aa = max(blur / radius, 1e-4);
    float r = length(at);
    float from_moon = length(at - u_eclipse.yx);
    float moon = 1.0 - smoothstep(MOON_RATIO - aa, MOON_RATIO + aa, from_moon);
    float sun = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, r);

    // Long streamers along the sun's equator, short plumes at its poles.
    float phi = atan(at.y, at.x + 1e-6);
    float wide = 0.62 + 0.30 * cos(2.0 * phi - 0.5) + 0.16 * cos(5.0 * phi + 1.3) + 0.10 * cos(11.0 * phi + 0.4);
    float fine = 0.88 + 0.12 * cos(37.0 * phi + 2.0 * r) * cos(23.0 * phi);
    float out_r = max(r, 1.0);
    float corona = 1.9 * pow(out_r, -6.0) + 0.85 * wide * fine * pow(out_r, -2.0);
    // It fades out before the glare's own limit.
    corona *= 1.0 - smoothstep(8.0, 14.0, r);
    // The chromosphere: a thin red line, where the moon does not cover it.
    float rim = exp(-max(r - 1.0, 0.0) * 26.0);

    vec3 c = sky + u_eclipse.w * (corona * vec3(0.92, 0.96, 1.0) + rim * vec3(0.55, 0.08, 0.10));
    // The air in front of the moon shines a little, but beside the corona the
    // eye sees black.
    c = mix(c, sky * mix(1.0, 0.12, u_eclipse.w), moon);
    // What is left of the sun is as bright as ever: the diamond on the ring.
    float open = max((1.0 - dark - 0.03) / 0.97, 0.0);
    vec3 full = u_disc_color / max(open, 0.08);
    vec2 bead = at + normalize(u_eclipse.yx + vec2(1e-5)) * 0.98;
    float near = dot(bead, bead);
    float flash = smoothstep(0.0, 0.05, open) * (1.0 - smoothstep(0.16, 0.40, open));
    c += full * flash * (2.6 / (1.0 + 7.0 * near) + 0.25 / (1.0 + 0.25 * near)) * (1.0 - smoothstep(8.0, 14.0, r))
        * mix(1.0, 0.03, moon);
    return c + full * 6.0 * sun * (1.0 - moon);
}

// Distance to the plain along `d`, or -1 when the ray misses it. The plain
// is flat out to u_plain_km.x and then drops as (r - flat)^2 / 2R.
// Kilometres keep the squares within single precision.
float plain_distance(vec3 d, float height_m) {
    if (d.y >= 0.0 || height_m <= 0.0) {
        return -1.0;
    }
    float along = length(d.xz);
    float h = height_m * 0.001;
    if (h * along <= -d.y * u_plain_km.x) {
        return height_m / -d.y;
    }
    float b = u_plain_km.x - u_plain_km.y * d.y / along;
    float c = u_plain_km.x * u_plain_km.x + 2.0 * u_plain_km.y * h;
    float disc = b * b - c;
    return disc < 0.0 ? -1.0 : 1000.0 * c / (b + sqrt(disc)) / along;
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

#ifdef SEA
    float px = max(length(dFdx(d)), length(dFdy(d)));
#endif
    float height = u_camera_y_m - u_plain_y_m;
    float dist = plain_distance(d, height);
    vec3 c;
    if (dist < 0.0) {
        c = sky_radiance(d);
        // The environment cube is baked without the sun.
        if (u_sun_disc > 0.5 && mu > 0.94) {
            c += sun_glare(d, mu);
        }
        float disc = 1.0 - smoothstep(SUN_ANGULAR_RADIUS_RAD - sun_aa,
                                      SUN_ANGULAR_RADIUS_RAD + sun_aa, sun_angle);
        if (u_eclipse.z <= 0.0) {
            c += u_disc_color * 6.0 * disc * u_sun_disc;
        } else if (u_sun_disc > 0.5 && mu > 0.94) {
            c = eclipsed_sun(c, d, sun_aa);
        }
        c = mix(c, through_murk(c, d, 200000.0), u_murk_top.y);
    } else {
#ifdef SEA
        vec3 ground = sea_light(u_sea_eye + d.xz * dist, d, dist, px, OPEN_SEA_M, 1.0);
#else
        vec3 ground = light_matte(u_plain_albedo, vec3(0.0, 1.0, 0.0), 1.0, 1.0);
#endif
        c = through_murk(land_in_shadow(ground, d.xz * dist), d, dist);
        c = fade_into_air(c, d, dist, air_transmittance(dist, -height));
    }

    frag_color = encode_output(c);
}
