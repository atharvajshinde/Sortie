// Shadow of the clouds and of the mountains on trees, plants and stones, for
// the whole object at its foot, as terrain.frag has it for the ground.

uniform vec3 u_camera_m;       // the camera in the world
uniform float u_shaded;        // 0 no shadows, 1 clouds, 2 mountains as well
uniform sampler2D u_clouds;
uniform float u_clouds_depth_m;
uniform vec4 u_clouds_rect;
uniform vec3 u_clouds_ray;
uniform sampler2D u_sun_map;
uniform vec4 u_sun_map_rect;

out float v_sun; // share of the sunlight that arrives

float sun_reaching(vec3 rel) {
    if (u_shaded < 0.5) {
        return 1.0;
    }
    vec3 at = u_camera_m + rel;
    vec2 c = at.xz + u_clouds_ray.xy * max(u_clouds_ray.z - at.y, 0.0) - u_clouds_rect.xy;
    float top = textureLod(u_clouds, c * u_clouds_rect.z, 1.0).r;
    top *= top * u_clouds_depth_m;
    float dark = mix(u_clouds_rect.w, min(1.3 * u_clouds_rect.w, 1.0), smoothstep(800.0, 2500.0, top));
    float sun = 1.0 - dark * smoothstep(240.0, 660.0, top);
    if (u_shaded > 1.5) {
        vec2 uv = (at.xz - u_sun_map_rect.xy) * u_sun_map_rect.z;
        vec2 two = textureLod(u_sun_map, clamp(uv, vec2(0.0), vec2(1.0)), 0.0).rg;
        vec2 d = abs(uv - 0.5);
        sun *= mix(mix(two.r, two.g, u_sun_map_rect.w), 1.0, smoothstep(0.40, 0.50, max(d.x, d.y)));
    }
    return sun;
}
