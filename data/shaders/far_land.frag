// Coarse land behind the edge of the map, lit like the ground of terrain.frag.

in vec3 v_rel_pos;
in vec2 v_uv;
in vec2 v_xz;
out vec4 frag_color;

uniform sampler2D u_colour;
uniform sampler2D u_slopes;
uniform sampler2D u_noise;
uniform float u_rich;
uniform float u_end_m;

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / max(dist, 1.0);
    vec3 albedo = texture(u_colour, v_uv).rgb;
    vec3 n = texture(u_slopes, v_uv).rbg * 2.0 - 1.0;
    // A pixel of the picture is half a kilometre: spurs and patches between.
    vec2 broken = texture(u_noise, v_xz * (1.0 / 9000.0)).rg - 0.5;
    vec2 small = texture(u_noise, v_xz * (1.0 / 2300.0)).rg - 0.5;
    float wild = clamp(length(n.xz) * 3.0, 0.0, 1.0);
    // Close by, the texels of the small ones would show.
    small *= smoothstep(6000.0, 20000.0, dist);
    n.xz += wild * (0.8 * broken + 0.5 * small);
    n = normalize(n);
    albedo *= 1.0 + 0.35 * (broken.x + small.y);
    vec3 key = u_sun_color * 1.18 * max(dot(n, u_sun_dir), 0.0) * mix(1.0, 1.14, u_rich);
    vec3 fill = mix(u_ground_ambient, u_sky_ambient * vec3(0.78, 0.86, 1.02), 0.5 + 0.5 * n.y) * mix(1.0, 0.86, u_rich);
    vec3 c = through_murk(land_in_shadow(albedo * (key + fill), v_rel_pos.xz), view_dir, dist);
    // Nothing is drawn past the far plane: gone into the air before it.
    vec3 t = air_transmittance(dist, v_rel_pos.y) * (1.0 - smoothstep(0.62 * u_end_m, 0.97 * u_end_m, dist));
    frag_color = encode_output(fade_into_air(c, view_dir, dist, t));
}
