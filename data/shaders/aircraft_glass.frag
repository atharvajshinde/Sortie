// Canopy and HUD glass of external aircraft, blended over the finished scene
// on every tier: gold-smoked tint, sky reflection and sun glint.

in vec3 v_rel_pos;
in vec3 v_normal;
in vec2 v_uv;
out vec4 frag_color;

uniform samplerCube u_sky_cube;
uniform vec4 u_base_color_factor;

void main() {
    float dist = max(length(v_rel_pos), 1e-4);
    vec3 view_dir = v_rel_pos / dist;
    vec3 n = normalize(v_normal);
    n = dot(n, view_dir) > 0.0 ? -n : n;
    float fresnel = 0.04 + 0.96 * pow(1.0 - clamp(dot(n, -view_dir), 0.0, 1.0), 5.0);
    vec3 r = reflect(view_dir, n);
    vec3 seen = texture(u_sky_cube, r).rgb;
    // A sharp sun image inside the soft bloom of fine scratches.
    float toward_sun = max(dot(r, u_sun_dir), 0.0);
    float glint = pow(toward_sun, 400.0) + 0.10 * pow(toward_sun, 40.0);
    // In an eclipse the glass mirrors the ring of the corona.
    float from_sun = acos(min(toward_sun, 1.0));
    float ring = smoothstep(0.022, 0.034, from_sun) * exp(-max(from_sun - 0.034, 0.0) * 9.0);
    float corona = u_eclipse.w * ring;
    float tint = u_base_color_factor.a;
    float mirror = clamp(2.0 * fresnel, 0.0, 0.80);
    float a = clamp(tint + mirror + glint + 0.8 * corona, 0.0, 0.92);
    vec3 lit = u_base_color_factor.rgb * (u_sky_ambient + u_sun_color * 0.3);
    vec3 c = (lit * tint + seen * mirror + u_sun_color * glint * 1.5 + vec3(0.92, 0.96, 1.0) * corona * 0.9) / max(a, 1e-3);
    vec3 lamps = near_shine(v_rel_pos, n, -view_dir, 0.22) * (0.04 + fresnel);
    a = min(a + 0.5 * max(lamps.r, lamps.b), 0.95);
    c += lamps / max(a, 1e-3);
    frag_color = vec4(encode_output(apply_aerial(c, view_dir, dist)).rgb, a);
}
