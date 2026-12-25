// A wake: the bow wave and its foam, the smooth churned lane behind the
// stern, and the feathers that spread at 19.5 degrees (Kelvin). Blended over
// the drawn sea.

in vec3 v_rel_pos;
in vec4 v_place;
in vec4 v_ship;
out vec4 frag_color;

uniform sampler2D u_waves;
uniform vec4 u_sea;        // eye x and z in the world (kept small), time

const float KELVIN = 0.3536;     // tan 19.47 degrees

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / dist;
    float side = v_place.x;
    float aft = v_place.y;                   // behind the bow
    float speed = v_ship.x;
    float beam = v_ship.y;                   // half
    float len = v_ship.z;
    float out_m = abs(side);
    vec2 xz = v_rel_pos.xz + u_sea.xy;
    // Smaller than a pixel, the pattern becomes its mean.
    vec4 a = texture(u_waves, xz / 23.0 + vec2(0.0, u_sea.z * 0.012));
    vec4 b = texture(u_waves, xz.yx / 7.3 - vec2(u_sea.z * 0.02, 0.0));
    float torn = clamp(0.5 + 1.1 * (a.r + b.g - 1.0), 0.0, 1.0);

    // The churned lane: white at the stern, grey-green and long-lived behind.
    float behind = aft - len;
    float lane_half = beam * 0.85 + 0.55 * sqrt(max(behind, 0.0) * max(beam, 1.0) * 0.12);
    float lane = (1.0 - smoothstep(0.55, 1.1, out_m / lane_half)) * smoothstep(-0.06 * len, 0.0, behind);
    float age_s = max(behind, 0.0) / max(speed, 0.5);
    float strength = clamp(speed / 7.0, 0.0, 1.3);
    float boil = lane * exp(-age_s / 9.0);
    float foam = boil * (0.35 + 0.75 * torn);
    // Two edges of foam outlive the middle.
    float edge = exp(-pow((out_m - 0.8 * lane_half) / (0.22 * lane_half), 2.0)) * step(0.0, behind);
    foam += edge * exp(-age_s / 26.0) * smoothstep(0.35, 0.8, torn) * 0.7;

    // The bow wave: thrown aside at the stem and carried along the hull.
    float from_stem = max(aft, 0.0);
    float hull = beam * (1.0 - pow(1.0 - clamp(from_stem / (0.42 * len), 0.0, 1.0), 1.9));
    float off = out_m - hull;
    float curl_at = 0.10 * from_stem * (0.6 + 0.4 * strength);
    float wide = 0.35 + 0.045 * from_stem;
    float curl = exp(-pow((off - curl_at) / wide, 2.0)) * step(0.0, aft) * exp(-from_stem / (0.40 * len));
    foam += curl * (0.55 + 0.6 * torn);
    // Foam washing along the plates.
    float wash = exp(-max(off, 0.0) / (0.10 * beam + 0.25)) * step(0.0, aft) * step(aft, len) * step(-0.6, off);
    foam += wash * (0.25 + 0.55 * torn) * 0.8;

    // The feathers. Their crests stand 54.7 degrees across the track, two
    // thirds as long as the waves that follow the ship.
    float lambda = max(0.667 * 6.2832 * speed * speed / 9.81, 1.5);
    float arm = KELVIN * aft;
    float arm_wide = 0.08 * aft + 0.35 * lambda;
    float in_arm = exp(-pow((out_m - 0.93 * arm) / arm_wide, 2.0)) * smoothstep(0.0, 2.0 * lambda, aft);
    // Nothing may be left where the strip ends (`ribs` in ships.rs).
    in_arm *= 1.0 - smoothstep(0.70, 0.98, out_m / (2.0 * beam + 0.52 * max(aft, 0.0)));
    vec2 crest_dir = vec2(sign(side) * 0.8161, -0.5779);     // to port, astern reversed
    float phase = 6.2832 * (0.5779 * aft + 0.8161 * out_m) / lambda;
    float far_px = dist * 0.0012 / max(-view_dir.y, 0.02);
    float seen = 1.0 - smoothstep(0.15, 0.6, far_px / lambda);
    float height = in_arm * strength * exp(-aft / (24.0 * lambda + 3.0 * len));
    float slope = 0.32 * height * cos(phase) * seen;
    foam += 0.45 * height * smoothstep(0.72, 0.98, sin(phase)) * smoothstep(0.45, 0.75, torn) * seen
        * exp(-aft / (1.3 * len));

    foam *= strength * v_place.w;
    vec3 day = u_sky_ambient + u_sun_color * max(u_sun_dir.y, 0.0);
    vec3 white = vec3(0.60, 0.65, 0.67) * day;

    // A face of the feather mirrors another part of the sky. The track runs
    // along the change of `side`; its direction comes from the derivatives.
    vec2 dx = vec2(dFdx(v_rel_pos.x), dFdy(v_rel_pos.x));
    vec2 dz = vec2(dFdx(v_rel_pos.z), dFdy(v_rel_pos.z));
    vec2 ds = vec2(dFdx(side), dFdy(side));
    float det = dx.x * dz.y - dx.y * dz.x;
    vec2 port = abs(det) > 1.0e-12 ? vec2(ds.x * dz.y - ds.y * dz.x, dx.x * ds.y - dx.y * ds.x) / det : vec2(1.0, 0.0);
    port /= max(length(port), 1.0e-4);
    vec2 bow = vec2(port.y, -port.x);
    vec2 tilt = (port * crest_dir.x + bow * crest_dir.y) * slope;
    // The lane is smoother than the sea around it, and so mirrors better.
    vec3 n = normalize(vec3(-tilt.x, 1.0, -tilt.y));
    float f = 0.02 + 0.98 * pow(1.0 - max(dot(n, -view_dir), 0.06), 5.0);
    vec3 r = reflect(view_dir, n);
    vec3 sky = sky_radiance(normalize(vec3(r.x, max(r.y, 0.02), r.z)));
    vec3 water = mix(vec3(0.012, 0.036, 0.042) * day, sky, clamp(f, 0.0, 1.0) * 0.8);
    float turned = clamp(abs(slope) * 3.2, 0.0, 0.55) + lane * 0.42 * exp(-age_s / 110.0);
    turned *= v_place.w;

    foam = clamp(foam, 0.0, 0.95);
    float alpha = 1.0 - (1.0 - foam) * (1.0 - turned);
    if (alpha < 0.004) {
        discard;
    }
    vec3 c = mix(water, white, foam / max(alpha, 1.0e-3));
    frag_color = vec4(encode_output(apply_aerial(c, view_dir, dist)).rgb, alpha);
}
