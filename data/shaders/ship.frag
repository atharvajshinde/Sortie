// A ship: matte paint, wear (not on Potato), glass that is lit after dark,
// and soot where it burns.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec3 v_on_ship;
in vec4 v_color;
out vec4 frag_color;

uniform float u_water_y;    // the sea, camera-relative
uniform vec4 u_burnt;       // where it burns in the ship's axes, and how far round
uniform vec3 u_state;       // cabin lights 0..1, wear 0..1, ship number
uniform vec3 u_sun_on_ship; // direction of the sun in the ship's axes

float hash3(vec3 p) {
    p = fract(p * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

float grain(vec3 p) {
    vec3 i = floor(p);
    vec3 f = p - i;
    f = f * f * (3.0 - 2.0 * f);
    vec2 o = vec2(0.0, 1.0);
    return mix(
        mix(mix(hash3(i), hash3(i + o.yxx), f.x), mix(hash3(i + o.xyx), hash3(i + o.yyx), f.x), f.y),
        mix(mix(hash3(i + o.xxy), hash3(i + o.yxy), f.x), mix(hash3(i + o.xyy), hash3(i + o.yyy), f.x), f.y),
        f.z);
}

void main() {
    if (v_rel_pos.y < u_water_y) {
        discard;
    }
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / dist;
    vec3 n = normalize(v_normal);
    if (dot(n, view_dir) > 0.0) {
        n = -n;
    }
    vec3 albedo = v_color.rgb;
    float up = v_rel_pos.y - u_water_y;
    float key = 1.0;
#ifdef DETAIL
    float px_m = dist * 0.001;
    if (px_m < 1.5) {
        float near = 1.0 - smoothstep(0.5, 1.5, px_m);
        // Rust and salt run down from the deck and the scuppers.
        vec3 p = v_on_ship + u_state.z * 17.0;
        float steep = 1.0 - abs(n.y);
        float run = grain(vec3(p.x * 1.1, p.y * 0.12, p.z * 1.1)) * 0.65 + grain(vec3(p.x, p.y * 0.3, p.z) * 2.9) * 0.35;
        float patch_ = grain(p * 0.21);
        float rust = smoothstep(0.52, 0.80, run) * smoothstep(0.35, 0.75, patch_) * u_state.y * steep;
        albedo = mix(albedo, vec3(0.135, 0.052, 0.022), rust * near);
        albedo *= 1.0 + near * 0.30 * (grain(p * vec3(0.7, 0.35, 0.7)) - 0.5);
    }
    // The sun behind the superstructure.
    if (u_solids > 0 && dot(n, u_sun_dir) > 0.0) {
        key = first_solid(v_on_ship, u_sun_on_ship) > 0.0 ? 0.0 : 1.0;
    }
#endif
    // Splashes keep the plates just above the water wet and dark.
    albedo *= mix(0.62, 1.0, smoothstep(0.1, 1.1, up));
    float soot = u_burnt.w > 0.0
        ? 1.0 - smoothstep(0.35, 1.0, distance(v_on_ship * vec3(1.0, 0.6, 1.0), u_burnt.xyz * vec3(1.0, 0.6, 1.0)) / u_burnt.w)
        : 0.0;
    albedo *= 1.0 - 0.88 * soot;

    vec3 c;
    if (v_color.a < 0.01) {
        float f = 0.04 + 0.96 * pow(1.0 - max(dot(n, -view_dir), 0.0), 5.0);
        vec3 r = reflect(view_dir, n);
        c = light_matte(albedo, n, 0.7, key) + sky_radiance(normalize(vec3(r.x, abs(r.y), r.z))) * f;
        // Somebody is at home behind two panes of three.
        float home = step(0.34, hash3(floor(v_on_ship * vec3(0.43, 0.37, 0.43)) + u_state.z));
        c += vec3(1.0, 0.66, 0.32) * (0.75 * home * u_state.x * (1.0 - soot));
    } else {
        c = light_matte(albedo, n, v_color.a, key);
        vec3 h = normalize(u_sun_dir - view_dir);
        c += u_sun_color * (0.10 * pow(max(dot(n, h), 0.0), 32.0) * max(dot(n, u_sun_dir), 0.0) * key * (1.0 - soot));
    }
    frag_color = encode_output(apply_aerial(c, view_dir, dist));
}
