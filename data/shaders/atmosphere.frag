// Shared sky, haze and lighting model (docs/art-bible.md).
// Prepended (after common.frag) to every fragment shader that shades the
// world, so the sky, the terrain and every lit object see exactly the same
// air and light. Linear light throughout. The physics is solved on the CPU
// (sky_model.rs); shaders look it up and apply it over a distance.

uniform vec3 u_sun_dir;            // unit vector towards the sun, Y up
uniform vec3 u_sun_color;          // light on a surface facing the sun
uniform vec2 u_sun_flat;           // sun azimuth: unit vector in x, z
uniform vec3 u_sky_ambient;        // light from the upper hemisphere
uniform vec3 u_ground_ambient;     // light bounced from the ground
uniform vec3 u_rayleigh_per_m;     // extinction by clean air at the camera
uniform float u_haze_per_m;        // extinction by haze at the camera
uniform vec2 u_inv_scale_height;   // 1 / e-folding height: clean air, haze
uniform float u_horizon_y;         // sine of the visible horizon's elevation
uniform float u_camera_y_m;        // camera altitude above sea level
uniform vec4 u_murk;               // under bad-weather clouds: colour, extinction per metre
uniform vec2 u_murk_top;           // height of its ceiling; 1 = camera below that, 0 above
uniform sampler2D u_sky_table;     // left half: sky radiance, right: haze colour
uniform vec3 u_beam_at;            // the player's landing or taxi light, camera-relative
uniform vec3 u_beam_dir;           // unit vectors along its beam and to the right
uniform vec3 u_beam_right;
uniform vec4 u_beam_shape;         // strength at 1 m (0 = off), 1 / half width, 1 / half height, stray part
uniform vec3 u_beam_color;         // what the brightest place gets
uniform vec4 u_eclipse;            // moon from the sun in sun radii: up, right; darkening; corona
uniform vec4 u_shadow;             // its shadow: middle from the camera (x, z), radius, 1 / width of the half shadow
uniform float u_land;              // 1 for land in an eclipse, which is lit by the open day

const float SUN_ANGULAR_RADIUS_RAD = 0.00465; // ~0.27 deg, the real sun
const vec2 SKY_TABLE = vec2(64.0, 128.0);     // TableSize::DEFAULT in sky_model.rs

// Table coordinates of direction `d`: sine of half the azimuth from the sun,
// and elevation with rows crowded towards the horizon (table_view_mu).
vec2 sky_coord(vec3 d) {
    float len = length(d.xz);
    float cos_az = len > 1e-5 ? dot(d.xz, u_sun_flat) / len : 0.0;
    float above = d.y - u_horizon_y;
    float s = sqrt(abs(above) / (above < 0.0 ? 1.0 + u_horizon_y : 1.0 - u_horizon_y));
    return vec2(sqrt(clamp(0.5 - 0.5 * cos_az, 0.0, 1.0)), 0.5 + (above < 0.0 ? -0.5 : 0.5) * min(s, 1.0));
}

vec3 sky_fetch(vec2 coord, float half_index) {
    vec2 texel = coord * (SKY_TABLE - 1.0) + 0.5;
    texel.x += half_index * SKY_TABLE.x;
    return textureLod(u_sky_table, texel / vec2(SKY_TABLE.x * 2.0, SKY_TABLE.y), 0.0).rgb;
}

// The open part of the sun at a place `at` metres east and south of the camera,
// 0 in the full shadow to 1, to within 2%.
float open_sun(vec2 at) {
    float x = clamp((length(at - u_shadow.xy) - u_shadow.z) * u_shadow.w, 0.0, 1.0);
    return x * (1.273 - 0.273 * x * x);
}

// The daylight an eye sees there: it makes up for much of the loss (as in air.rs).
float day_left(vec2 at) {
    return pow(open_sun(at), 0.40);
}

// Light of a sun of which `left` shows: colder, and with less colour.
vec3 silver(vec3 c, float left) {
    float grey = dot(c, vec3(0.2126, 0.7152, 0.0722));
    return mix(c, grey * vec3(0.90, 0.98, 1.12), 0.50 * smoothstep(0.0, 0.12, 1.0 - left) + 0.50 * (1.0 - left));
}

// The air along `d` as far as `far` metres, in and round the moon's shadow.
// Twelve places on the way tell how much of it the sun still lights, so from
// outside the shadow stands in the sky like a wall.
vec3 in_shadow(vec3 c, vec3 d, float far) {
    if (u_eclipse.z <= 0.0) {
        return c;
    }
    float sum = 0.0;
    float all = 0.0;
    float at = 700.0;
    for (int i = 0; i < 12; i++) {
        float s = min(at, far);
        // Each stands for a stretch as long as its distance; thinner air
        // counts for less.
        float w = at * exp(-s * max(d.y, 0.0) / 7000.0);
        sum += w * open_sun(d.xz * s);
        all += w;
        at *= 1.42;
    }
    // The eye comes after the sum: before it, each place would draw a line.
    // The small part added keeps the first light from being one, too.
    float lit = max((pow(sum / all + 0.008, 0.40) - 0.145) / 0.858, 0.0);
    // The air right here counts twice: its light goes as the jet's own does.
    float here = day_left(vec2(0.0));
    vec3 day = silver(c, lit) * (0.03 + 0.97 * lit) * (0.05 + 0.95 * here * sqrt(here))
        + (1.0 - lit) * vec3(0.007, 0.011, 0.026);
    // Inside: steel blue low down, violet above, and where the shadow ends a
    // narrow band of twilight, brighter on the side of the nearer edge.
    float above = abs(d.y - u_horizon_y);
    vec3 band = vec3(0.40, 0.235, 0.165) * exp(-above * 42.0) + vec3(0.060, 0.064, 0.105) * exp(-above * 12.0);
    vec3 night = band * (0.45 + 0.75 * day_left(d.xz * min(19000.0, far))) + mix(vec3(0.016, 0.013, 0.036), vec3(0.018, 0.028, 0.058), exp(-above * 2.5));
    return mix(day, night, u_eclipse.w);
}

// Land lit by the open day, as dark as the shadow makes the place `at`.
vec3 land_in_shadow(vec3 c, vec2 at) {
    if (u_land < 0.5) {
        return c;
    }
    // Day beyond the shadow comes through so much dark air that it would show
    // as a brown stripe: it is left out.
    vec2 way = at / max(length(at), 1.0);
    vec2 past = at - u_shadow.xy;
    float beyond = smoothstep(0.0, 0.5, dot(way, u_shadow.xy) / u_shadow.z)
        * smoothstep(-0.2, 0.4, dot(way, past) / u_shadow.z)
        * (1.0 - smoothstep(0.9, 1.3, abs(way.x * past.y - way.y * past.x) / u_shadow.z));
    float left = day_left(at) * (1.0 - beyond);
    float grey = dot(c, vec3(0.2126, 0.7152, 0.0722));
    // An eye used to the dark would be blinded by the day outside, so that
    // day steps back as the camera goes into the shadow.
    return silver(c, left) * left * sqrt(left) * mix(1.0, 0.30, 1.0 - day_left(vec2(0.0))) + grey * vec3(0.030, 0.043, 0.078);
}

// Sky radiance along `d`, which is treated as at or above the horizon.
vec3 sky_radiance(vec3 d) {
    vec2 c = sky_coord(d);
    // The first row above the horizon: the one below it ends on the ground.
    c.y = max(c.y, 0.5 * SKY_TABLE.y / (SKY_TABLE.y - 1.0));
    return in_shadow(sky_fetch(c, 0.0), d, 40000.0);
}

// Transmittance along a straight segment of length `dist` from the camera
// that rises by `dy` metres, through two exponential layers of air. Closed
// form of the optical-depth integral.
vec3 air_transmittance(float dist, float dy) {
    vec2 x = dy * u_inv_scale_height;
    x = mix(x, vec2(1e-3), lessThan(abs(x), vec2(1e-3)));
    vec2 g = (1.0 - exp(-x)) / x;
    return exp(-dist * (u_rayleigh_per_m * g.x + u_haze_per_m * g.y));
}

float haze_transmittance(float dist, float dy) {
    return air_transmittance(dist, dy).g;
}

// A surface seen through air that lets `t` of its light pass.
vec3 fade_into_air(vec3 surface, vec3 view_dir, float dist, vec3 t) {
    // Under a closed ceiling no sun shines on the haze.
    vec3 haze = mix(in_shadow(sky_fetch(sky_coord(view_dir), 1.0), view_dir, dist), u_murk.rgb, u_murk_top.y);
    return mix(haze, surface, t);
}

// Optical depth of murk from sea level to height `y`, straight up. The last
// stretch below the ceiling and the first above it is mist, so hillsides
// fade into the cloud.
float murk_column(float y) {
    return u_murk.w * (min(y, u_murk_top.x)
        + 9.0 * clamp(y - u_murk_top.x + 300.0, 0.0, 700.0));
}

// What the murk under a closed sky leaves of colour `c`, seen over `dist`.
vec3 through_murk(vec3 c, vec3 view_dir, float dist) {
    if (u_murk.w <= 0.0) {
        return c;
    }
    float dy = view_dir.y * dist;
    dy = abs(dy) < 1.0 ? 1.0 : dy;
    float tau = dist * (murk_column(u_camera_y_m + dy) - murk_column(u_camera_y_m)) / dy;
    return mix(u_murk.rgb, c, exp(-tau));
}

// Light from the sky under clouds that let `left` of it through: greyer.
vec3 sky_under_cloud(float left) {
    float grey = dot(u_sky_ambient, vec3(0.2126, 0.7152, 0.0722));
    return mix(vec3(0.88, 1.0, 1.12) * grey, u_sky_ambient, left);
}

// Aerial perspective for a surface `dist` metres away along `view_dir`.
vec3 apply_aerial(vec3 surface, vec3 view_dir, float dist) {
    // Seen from above, the murk lies at the far end of the way.
    vec3 c = through_murk(land_in_shadow(surface, view_dir.xz * dist), view_dir, dist);
    return fade_into_air(c, view_dir, dist, air_transmittance(dist, view_dir.y * dist));
}

// Matte surface under the warm key and the cool-sky / warm-ground ambient.
vec3 light_matte(vec3 albedo, vec3 n, float ao, float key_occlusion) {
    vec3 key = u_sun_color * max(dot(n, u_sun_dir), 0.0) * key_occlusion;
    vec3 ambient = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y) * ao;
    return albedo * (key + ambient);
}

float srgb_to_linear1(float c) {
    return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}

vec3 srgb_to_linear(vec3 c) {
    return vec3(srgb_to_linear1(c.r), srgb_to_linear1(c.g), srgb_to_linear1(c.b));
}

// Light of that lamp on a surface at `rel` with the normal `n`.
vec3 lamp_light(vec3 rel, vec3 n) {
    if (u_beam_shape.x <= 0.0) {
        return vec3(0.0);
    }
    vec3 d = rel - u_beam_at;
    float ahead = dot(d, u_beam_dir);
    if (ahead < 0.05) {
        return vec3(0.0);
    }
    // A tenth is left at the edge of the beam, as lamp makers count it.
    vec2 off = vec2(dot(d, u_beam_right), dot(d, cross(u_beam_right, u_beam_dir)))
        * u_beam_shape.yz / ahead;
    float r2 = dot(d, d);
    float lit = u_beam_shape.x * max(dot(n, -d), 0.0) / (sqrt(r2) * r2)
        * (exp(-2.3 * dot(off, off)) + u_beam_shape.w * smoothstep(0.0, 0.7, ahead / sqrt(r2)));
    // As the eye sees it: near ground does not outshine the far.
    return u_beam_color * (lit / (1.0 + lit));
}
