// Cumulus puff: a noise-shaped disc lit as if it were a sphere, so each
// puff has a bright sun side and a cool shaded side. The cloud base is a
// world-height plane, which gives the flat bottoms of fair-weather cumulus,
// and the underside is darker than the tops. Haze comes from the shared
// aerial perspective.

in vec3 v_rel_pos;
in vec2 v_corner;
in vec2 v_tile;
in float v_fade;
flat in float v_near;
out vec4 frag_color;

uniform sampler2D u_puffs;  // 4x2 atlas: density, density gradient x and y
uniform float u_gloom;      // daylight left below the clouds
uniform float u_near_sun;   // share of the sunlight that reaches the camera
uniform vec3 u_cam_right;
uniform vec3 u_cam_up;
uniform vec2 u_layer_m;     // cloud base and top heights, metres MSL

void main() {
    if (v_near > 0.5) {
        // The even cloud round the camera glows from all sides.
        vec3 inside = u_sun_color * 0.55 * u_near_sun + u_sky_ambient * 0.60;
        frag_color = vec4(encode_output(inside * u_gloom + lamp_light(vec3(0.0))).rgb, v_fade);
        return;
    }
    float r2 = dot(v_corner, v_corner);
    if (r2 >= 1.0) {
        discard;
    }
    vec4 puff = texture(u_puffs, (v_corner * 0.5 + 0.5 + v_tile) / vec2(4.0, 2.0));
    float dens = puff.r;
    float y = v_rel_pos.y + u_camera_y_m;
    // Lumpy and frayed, not cut off on a level.
    float base = smoothstep(-90.0, 260.0, y - u_layer_m.x + 420.0 * (dens - 0.5));
    float a = smoothstep(0.12, 0.62, dens) * base * v_fade;
    if (a < 0.004) {
        discard;
    }

    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / dist;
    // Sphere normal, tilted away from rising density so each billow is lit
    // on its own sun side.
    vec2 grad = puff.gb * 2.0 - 1.0;
    vec3 n = normalize((v_corner.x - 0.9 * grad.x) * u_cam_right
        + (v_corner.y - 0.9 * grad.y) * u_cam_up - sqrt(1.0 - r2) * view_dir);
    float h = clamp((y - u_layer_m.x) / clamp(u_layer_m.y - u_layer_m.x, 500.0, 1100.0), 0.0, 1.0);

    // Wrapped diffuse for the sun side, self-shadowing that deepens towards
    // the base, and a thin silver edge when looking towards the sun.
    float wrap = clamp((dot(n, u_sun_dir) + 0.25) / 1.25, 0.0, 1.0);
    // Light bounced about inside reaches the shaded side too, and the flat
    // underside shows no lit flanks.
    wrap = mix(0.22 + 0.78 * wrap, 0.45, smoothstep(0.15, 0.55, view_dir.y));
    float self_shadow = mix(0.60, 1.0, h) * mix(0.75, 1.0, dens);
    float mu = max(dot(view_dir, u_sun_dir), 0.0);
    float mu2 = mu * mu;
    float mu8 = mu2 * mu2 * mu2 * mu2;
    float silver = mu8 * mu8 * (1.0 - smoothstep(0.2, 0.8, dens)) * 0.45;
    vec3 light = u_sun_color * (wrap * self_shadow + silver)
        + mix(sky_under_cloud(u_gloom), u_sky_ambient, h) * mix(0.55, 0.9, h)
        + u_ground_ambient * 0.3 * (1.0 - h);
    light *= mix(u_gloom, 1.0, smoothstep(250.0, 1500.0, y - u_layer_m.x));
    light = with_glory(light * 0.82, view_dir, v_rel_pos) + lamp_light(v_rel_pos);
    vec3 c = apply_aerial(light, view_dir, dist);
    frag_color = vec4(encode_output(c).rgb, a);
}
