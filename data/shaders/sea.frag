// Open sea, shared by the terrain (water on the map) and the sky pass (water
// beyond it), so that both draw the same waves and no line shows between
// them. Only compiled for maps with a sea. Linear light.
//
// The surface stays flat; waves are slopes from a tiling patch. Whatever is
// smaller than a pixel turns into roughness, which widens the glitter and
// dulls the mirror, so the far sea neither shimmers nor turns to glass.

uniform sampler2D u_waves;     // slopes x and z, their squares, breaking crests
uniform float u_sea_time_s;

// Mean square slope of the sea at 7 m/s of wind: Cox & Munk (1954),
// 0.003 + 0.00512 U. Half of it is in ripples shorter than any layer.
const float SEA_RIPPLES = 0.016;
// The layers: size of a patch in metres and root mean square slope.
const vec2 SEA_SWELL = vec2(660.0, 0.070);
const vec2 SEA_WAVE = vec2(103.0, 0.110);
const vec2 SEA_CHOP = vec2(17.3, 0.100);
const float SEA_PATCH_RMS = 0.3; // WAVE_RMS_SLOPE in sea.rs
const vec3 SEA_DEEP = vec3(0.0085, 0.0260, 0.0350);
const vec3 SEA_SHALLOW = vec3(0.045, 0.125, 0.115);

// Waves of one layer that run along `run`: adds slope and lost roughness.
// Returns the breaking crests.
float sea_layer(vec2 xz, vec2 run, vec2 size_rms, float speed_mps, float amp, vec2 gx, vec2 gy,
                inout vec2 slope, inout float rough) {
    vec2 side = vec2(-run.y, run.x);
    float k = 1.0 / size_rms.x;
    vec2 uv = vec2(dot(xz, run) - speed_mps * u_sea_time_s, dot(xz, side)) * k;
    vec4 w = textureGrad(u_waves, uv, vec2(dot(gx, run), dot(gx, side)) * k,
                         vec2(dot(gy, run), dot(gy, side)) * k);
    vec2 s = w.rg * 2.0 - 1.0;
    float a = amp * size_rms.y / SEA_PATCH_RMS;
    slope += a * (s.x * run + s.y * side);
    rough += a * a * max(w.b - dot(s, s), 0.0);
    return w.a;
}

// Light from the sea at `xz` (world metres) towards the camera, before the
// air in between. `px` is the angle of a pixel, `off_m` the distance from the
// shore, `sun` the share of sunlight that gets here.
vec3 sea_light(vec2 xz, vec3 view_dir, float dist, float px, float off_m, float sun) {
    // No sun below a closed ceiling.
    float closed = u_murk_top.y * step(1.0e-9, u_murk.w);
    sun *= 1.0 - closed;
    float down = max(-view_dir.y, 1.0e-4);
    vec2 ahead = view_dir.xz / max(length(view_dir.xz), 1.0e-4);
    float across_m = px * dist;
    vec2 gx = vec2(-ahead.y, ahead.x) * across_m;
    vec2 gy = ahead * across_m / max(down, 0.004);

    // Gusts and lanes, kilometres wide: they show how large the sea is from
    // high up, and hide that the patches repeat.
    vec2 broad = textureLod(u_waves, xz * (1.0 / 9100.0) + vec2(0.0, u_sea_time_s * 0.0006), 2.0).rg
        + textureLod(u_waves, (xz.yx * vec2(1.0, -1.0) + 0.31 * xz) * (1.0 / 27000.0), 1.0).gr - 1.0;
    float gust = clamp(1.0 + 0.75 * broad.x + 0.35 * broad.y, 0.6, 1.4);
    // Short fetch near land: the water behind the skerries is calmer.
    float amp = gust * mix(0.45, 1.0, smoothstep(0.0, 420.0, off_m));

    vec2 slope = vec2(0.0);
    float rough = SEA_RIPPLES * amp * amp;
    // Speeds of deep-water waves, sqrt(g L / 2 pi), of the longest in each.
    float crest = sea_layer(xz, vec2(0.80, -0.60), SEA_SWELL, 11.0, amp, gx, gy, slope, rough);
    float foam = sea_layer(xz, vec2(0.921, -0.390), SEA_WAVE, 5.5, amp, gx, gy, slope, rough);
#ifdef SEA_CHEAP
    rough += SEA_CHOP.y * SEA_CHOP.y * amp * amp;
#else
    if (across_m < 4.0) {
        sea_layer(xz, vec2(0.574, -0.819), SEA_CHOP, 2.4, amp, gx, gy, slope, rough);
    } else {
        rough += SEA_CHOP.y * SEA_CHOP.y * amp * amp;
    }
#endif
    // At a glance only the sides that face the camera are seen.
    vec3 n = normalize(vec3(-slope.x, 1.0, -slope.y));
    float facing = max(dot(n, -view_dir), 0.0);
    float sigma = sqrt(0.5 * rough); // in one direction
    float mirror = 0.02 + 0.98 * pow(1.0 - max(facing, 0.5 * sigma * (1.0 - facing)), 5.0 * exp(-2.69 * sigma))
        / (1.0 + 22.7 * pow(sigma, 1.5)); // Bruneton et al. (2010), eq. 26

    // The rough mirror shows sky from higher up than a flat one.
    vec3 up = reflect(view_dir, n);
    up.y = sqrt(up.y * up.y + 1.5 * rough);
    vec3 sky = sky_radiance(normalize(up));
    sky = mix(sky, u_murk.rgb, closed);

    // Sunlight and what the water sends back up.
    float sun_up = max(u_sun_dir.y, 0.0);
    vec3 day = u_sky_ambient + u_sun_color * (sun_up * sun);
    vec3 body = mix(SEA_DEEP, SEA_SHALLOW, 0.65 * exp(-max(off_m, 0.0) / 20.0));
    vec3 c = mix(body * day, sky, mirror);

    // Glitter: the share of wave faces tilted to mirror the sun.
    if (sun_up > 0.0) {
        vec3 h = normalize(u_sun_dir - view_dir);
        vec2 off = -h.xz / max(h.y, 0.05) - slope;
        float hy2 = h.y * h.y;
        float faces = exp(-dot(off, off) / rough) / (rough * max(hy2 * hy2, 1.0e-3));
        float f = 0.02 + 0.98 * pow(1.0 - max(dot(h, -view_dir), 0.0), 5.0);
        float seen = 1.0 / (4.0 * (down + 0.5 * sigma));
        float glitter = f * faces * seen;
        // As the eye takes it in: the middle of the path does not burn out
        // the waves. Waves hide each other from a sun on the horizon.
        glitter /= 1.0 + 0.55 * glitter;
        c += u_sun_color * (glitter * sun * smoothstep(0.0, 0.10, sun_up));
    }

    // White horses where two kinds of wave break together, near 1%.
    float white = foam * smoothstep(0.02, 0.30, crest) * smoothstep(0.75, 1.15, amp);
    return mix(c, vec3(0.62, 0.66, 0.68) * day, 0.8 * white);
}
