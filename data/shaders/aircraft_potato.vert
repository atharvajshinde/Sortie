// Potato-tier textured aircraft vertex shader (PLAN.md §5.2):
// per-vertex warm key + cool-sky/warm-ground hemisphere diffuse + aerial haze
// transmittance and inscatter so the fragment shader stays ultra cheap.

in vec3 a_position;
in vec3 a_normal;
in vec2 a_uv;

uniform mat4 u_model;
uniform mat3 u_normal_matrix;
uniform mat4 u_view_proj;

uniform vec3 u_sun_dir;
uniform vec3 u_sun_color;
uniform vec3 u_sky_ambient;
uniform vec3 u_ground_ambient;
uniform vec3 u_horizon;
uniform float u_haze_density_per_m;
uniform float u_haze_scale_height_m;
uniform float u_camera_y_m;
uniform float u_two_sided;

out vec2 v_uv;
out vec3 v_light;
out vec3 v_haze_color;
out float v_haze_trans;

void main() {
#if defined(BONES) || defined(SKINNED)
    vec3 p = bone_point(a_position);
    vec3 n = bone_dir(a_normal);
#else
    vec3 p = a_position;
    vec3 n = a_normal;
#endif
#ifdef BONES
    flex(p, n);
#endif
#ifdef LOOSE
    p += loose_shift();
#endif
    vec4 rel = u_model * vec4(p, 1.0);
    n = normalize(u_normal_matrix * n);
    float dist = max(length(rel.xyz), 1e-4);
    vec3 view_dir = rel.xyz / dist;
    vec3 to_eye = -view_dir;

#ifndef BONES
    if (u_two_sided > 0.5 && dot(n, to_eye) < 0.0) {
        n = -n;
    }
#endif

    float n_dot_l = max(dot(n, u_sun_dir), 0.0);
    vec3 hemi = mix(u_ground_ambient, u_sky_ambient, 0.5 + 0.5 * n.y);
#ifdef BONES
    // Sunlit ground lights a jet from below (as in aircraft.frag).
    float below = max(-n.y, 0.0);
    hemi = mix(hemi, vec3(dot(hemi, vec3(0.2126, 0.7152, 0.0722))), 0.45 * below);
    hemi *= 1.0 + 1.1 * below;
#endif
    // Gentle grazing sheen term keeps canopy/wing silhouettes legible on Potato.
    vec3 h = normalize(u_sun_dir + to_eye);
    float spec = 0.08 * pow(max(dot(n, h), 0.0), 20.0) * n_dot_l;
    v_light = u_sun_color * (n_dot_l + spec) + hemi * 1.18;
    vec3 lamps = near_light(rel.xyz, n);
    if (u_near_rim.w > 0.5) {
        // No baked shade here tells how deep in the tub something is.
        lamps *= 2.2 * smoothstep(-0.26, -0.10, dot(rel.xyz, u_near_rim.xyz));
    }
    v_light += lamps;

    // Closed-form exponential height haze matching atmosphere.frag.
    float H = u_haze_scale_height_m;
    float dy = view_dir.y * dist;
    float x = dy / H;
    float g = abs(x) < 1e-3 ? 1.0 - 0.5 * x : (1.0 - exp(-x)) / x;
    float tau = u_haze_density_per_m * exp(-u_camera_y_m / H) * dist * g;
    v_haze_trans = exp(-tau);
    v_haze_color = u_horizon * 0.9;

    v_uv = a_uv;
    gl_Position = u_view_proj * rel;
}
