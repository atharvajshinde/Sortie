// A closed deck of low cloud as one sheet (cloud_deck.rs). A map says how
// thick it is, the same one that hides jets; a tiling texture gives it lumps.

in vec3 v_rel_pos;
out vec4 frag_color;

uniform sampler2D u_cover;  // r: thickness, repeating
uniform sampler2D u_lumps;  // g cells, b patches
uniform vec3 u_map;         // camera on the map, 1 / its side
uniform vec3 u_lumps_at;    // the same among the lumps
uniform float u_gloom;      // daylight left below the clouds
uniform float u_presence;   // 0 while the camera passes through, else 1

float lumps(vec2 xz) {
    vec2 uv = u_lumps_at.xy + xz * u_lumps_at.z;
    // Two sizes, turned against each other, so that no repeat shows.
    vec3 big = texture(u_lumps, uv * vec2(0.37, 0.41) + 0.13).rgb;
    vec3 small = texture(u_lumps, vec2(uv.y, -uv.x) * 1.7 + 0.2 * big.b).rgb;
    return 0.6 * (0.7 * big.g + 0.6 * big.b) + 0.4 * small.g;
}

void main() {
    float dist = length(v_rel_pos);
    if (dist > 200000.0) {
        discard;
    }
    vec3 d = v_rel_pos / dist;
    float lump = lumps(v_rel_pos.xz);
    float thick = texture(u_cover, u_map.xy + v_rel_pos.xz * u_map.z).r;
    float body = thick + 0.45 * (lump - 0.45);
    float a = smoothstep(0.26, 0.55, body) * u_presence;
    if (a < 0.004) {
        discard;
    }

    // Which side of a lump this is, seen from the sun.
    float beside = lumps(v_rel_pos.xz + u_sun_flat * 260.0);
    float relief = clamp((lump - beside) * 2.2, -0.5, 0.5);
    vec3 light;
    if (d.y > 0.0) {
        // From below: what is left of the light, more where it is thin.
        float left = mix(0.42, 0.10, smoothstep(0.35, 0.95, body));
        light = u_sun_color * left * (1.0 + 0.4 * relief)
            + sky_under_cloud(u_gloom) * mix(0.62, 0.34, smoothstep(0.35, 0.95, body))
            + u_ground_ambient * 0.35;
        light *= u_gloom;
    } else {
        light = u_sun_color * (0.52 + 0.6 * relief) * mix(0.75, 1.0, lump)
            + u_sky_ambient * 0.75;
    }
    light = with_glory(light * 0.85, d, v_rel_pos) + lamp_light(v_rel_pos);
    frag_color = vec4(encode_output(apply_aerial(light, d, dist)).rgb, a);
}
