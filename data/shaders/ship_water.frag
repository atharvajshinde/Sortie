// The dark side of a ship in the mirror of the sea, and its shadow.

in vec3 v_rel_pos;
out vec4 frag_color;

uniform sampler2D u_waves;
uniform vec4 u_sea;        // eye x and z in the world (kept small), time
uniform mat4 u_to_ship;    // camera-relative world -> the ship's axes
uniform vec4 u_look;       // its mean colour, linear; largest distance

void main() {
    float dist = length(v_rel_pos);
    vec3 view_dir = v_rel_pos / dist;
    vec2 xz = v_rel_pos.xz + u_sea.xy;
    vec2 s = texture(u_waves, xz / 17.3 + vec2(0.0, u_sea.z * 0.05)).rg
        + texture(u_waves, xz.yx / 61.0 - vec2(u_sea.z * 0.03, 0.0)).rg - 1.0;
    vec3 n = normalize(vec3(-0.11 * s.x, 1.0, -0.11 * s.y));
    vec3 at = (u_to_ship * vec4(v_rel_pos, 1.0)).xyz;
    vec3 r = reflect(view_dir, n);
    r.y = max(r.y, 0.01);
    float away = first_solid(at, mat3(u_to_ship) * r);
    float f = 0.02 + 0.98 * pow(1.0 - max(dot(n, -view_dir), 0.05), 5.0);
    // Waves break the image up with the distance from the plates.
    float image = away > 0.0 ? f * exp(-away / 45.0) : 0.0;
    float shadow = first_solid(at, normalize(mat3(u_to_ship) * (u_sun_dir + vec3(0.05 * s.x, 0.0, 0.05 * s.y))));
    float dark = shadow > 0.0 ? 0.42 * smoothstep(0.02, 0.12, u_sun_dir.y) * (1.0 - u_murk_top.y) : 0.0;
    float fade = 1.0 - smoothstep(0.6, 1.0, dist / u_look.w);
    image *= fade;
    dark *= fade;
    float alpha = 1.0 - (1.0 - image) * (1.0 - dark);
    if (alpha < 0.004) {
        discard;
    }
    vec3 side = light_matte(u_look.rgb, normalize(vec3(view_dir.x, 0.15, view_dir.z) * vec3(-1.0, 1.0, -1.0)), 0.8, 0.5);
    vec3 below = vec3(0.007, 0.021, 0.028) * u_sky_ambient;
    vec3 c = mix(below, side, image / alpha);
    frag_color = vec4(encode_output(apply_aerial(c, view_dir, dist)).rgb, alpha);
}
