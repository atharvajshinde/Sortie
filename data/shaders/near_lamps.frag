// The few strongest lamps near one object at night, chosen on the CPU for
// each object (crates/sortie-render/src/near_lamps.rs). The ground, which is
// no single object, gets burning reheats here; it has the lamps of the base
// from base_lights.frag. Also prepended to Potato's vertex shaders.

uniform vec4 u_near_at[4];     // camera-relative place; w keeps close light finite, m2
uniform vec4 u_near_power[4];  // light at one metre
uniform vec2 u_near;           // how many of them burn; share of the night
uniform vec4 u_near_rim;       // the jet's up axis; w = 1 inside a cockpit

// As the eye sees it, like the ground: near light does not outshine the rest.
vec3 near_seen(vec3 sum) {
    return sum * (u_near.y / (1.0 + max(sum.r, max(sum.g, sum.b))));
}

// In a cockpit they reach what stands above its sill and no more.
float near_reach(vec3 rel) {
    return u_near_rim.w > 0.5 ? smoothstep(-0.46, -0.16, dot(rel, u_near_rim.xyz)) : 1.0;
}

// Light on a surface at `rel` with the normal `n`.
vec3 near_light(vec3 rel, vec3 n) {
    if (u_near.x < 0.5) {
        return vec3(0.0);
    }
    vec3 sum = vec3(0.0);
    for (int i = 0; i < 4; i++) {
        if (float(i) >= u_near.x) {
            break;
        }
        vec3 d = u_near_at[i].xyz - rel;
        float r2 = dot(d, d);
        sum += u_near_power[i].rgb * max(dot(n, d), 0.0) * inversesqrt(r2) / (r2 + u_near_at[i].w);
    }
    return near_seen(sum) * near_reach(rel);
}

// Their highlights towards `to_eye`, before the colour of the surface.
vec3 near_shine(vec3 rel, vec3 n, vec3 to_eye, float roughness) {
    if (u_near.x < 0.5) {
        return vec3(0.0);
    }
    float a = max(roughness * roughness, 0.04);
    float sharp = 2.0 / (a * a) - 2.0;
    sharp = clamp(sharp, 2.0, 400.0);
    vec3 sum = vec3(0.0);
    for (int i = 0; i < 4; i++) {
        if (float(i) >= u_near.x) {
            break;
        }
        vec3 d = u_near_at[i].xyz - rel;
        float r2 = dot(d, d);
        vec3 l = d * inversesqrt(r2);
        float n_dot_l = max(dot(n, l), 0.0);
        vec3 h = normalize(l + to_eye);
        vec3 e = u_near_power[i].rgb / (r2 + u_near_at[i].w);
        // Each lamp is dimmed alone, so that a lobe keeps its shape.
        e /= 1.0 + max(e.r, max(e.g, e.b));
        sum += e * n_dot_l * (sharp + 8.0) * 0.125 * pow(max(dot(n, h), 0.0), sharp);
    }
    return min(sum * u_near.y, vec3(24.0)) * near_reach(rel);
}
