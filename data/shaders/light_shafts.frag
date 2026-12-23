// Shafts of sunlight below broken cloud (light_shafts.rs). The haze of the
// shared air model is lit as if the sun shone everywhere; this walks along the
// line of sight below the clouds and finds where it shines more or less than
// on average there. Drawn at half size; light_shafts_join.frag puts it in.

in vec2 v_ndc;
out vec4 frag_color;

uniform vec2 u_tan_half_fov;
uniform vec3 u_cam_right;
uniform vec3 u_cam_up;
uniform vec3 u_cam_forward;
uniform vec2 u_cam_xz;            // camera in the clouds' frame
uniform vec3 u_map;               // cloud map origin x, z and side, metres
uniform vec3 u_shafts;            // cloud base MSL, mean share in the sun, strength
uniform sampler2D u_tops;         // r: root of the cloud top over the layer depth
uniform highp sampler2D u_depth;  // of the finished opaque scene
uniform vec2 u_uv_scale;          // part of the depth picture that is used
uniform vec2 u_planes;            // near and far clip distances, metres

const int STEPS = 28;
const float REACH_M = 26000.0;

float in_the_sun(vec3 p) {
    vec2 at = p.xz + u_sun_dir.xz * ((u_shafts.x - p.y) / u_sun_dir.y);
    float top = textureLod(u_tops, (at - u_map.xy) / u_map.z, 0.0).r;
    return 1.0 - smoothstep(0.18, 0.50, top);
}

void main() {
    vec3 ray = u_cam_forward
             + v_ndc.x * u_tan_half_fov.x * u_cam_right
             + v_ndc.y * u_tan_half_fov.y * u_cam_up;
    float per_ahead = length(ray);
    vec3 d = ray / per_ahead;
    float depth = textureLod(u_depth, (v_ndc * 0.5 + 0.5) * u_uv_scale, 0.0).r;
    float ahead = u_planes.x * u_planes.y / (u_planes.y - depth * (u_planes.y - u_planes.x));
    float t0 = 0.0;
    float t1 = min(ahead * per_ahead, REACH_M);
    // Only what lies below the clouds.
    float to_base = u_shafts.x - u_camera_y_m;
    float cross_m = to_base / (abs(d.y) < 1e-4 ? 1e-4 : d.y);
    if (to_base > 0.0) {
        t1 = cross_m > 0.0 ? min(t1, cross_m) : t1;
    } else {
        t0 = cross_m > 0.0 ? cross_m : REACH_M;
    }
    if (t1 <= t0) {
        discard;
    }
    float ds = (t1 - t0) / float(STEPS);
    float jitter = ign(gl_FragCoord.xy);
    float sum = 0.0;
    for (int i = 0; i < STEPS; i++) {
        float t = t0 + (float(i) + jitter) * ds;
        vec3 p = vec3(u_cam_xz.x, u_camera_y_m, u_cam_xz.y) + d * t;
        float haze = u_haze_per_m * exp(-(p.y - u_camera_y_m) * u_inv_scale_height.y);
        sum += (in_the_sun(p) - u_shafts.y) * haze * haze_transmittance(t, p.y - u_camera_y_m)
             * (1.0 - smoothstep(0.6 * REACH_M, REACH_M, t));
    }
    // Haze throws most light forward, so shafts show towards the sun.
    float mu = max(dot(d, u_sun_dir), 0.0);
    float forward = 0.30 + 1.10 * mu * mu * mu * mu;
    float shaft = clamp(sum * ds * forward * u_shafts.z, -0.35, 0.45);
    // Brighter and darker apart, so that both survive an 8-bit picture.
    frag_color = vec4(max(shaft, 0.0), max(-shaft, 0.0), 0.0, 1.0);
}
