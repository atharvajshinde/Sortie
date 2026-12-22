// High-tier volumetric cumulus. A full-screen ray march through the cloud
// layer: a map of cloud tops (baked from the same puffs the lower tiers
// draw) gives the shape, a tiling noise volume carves billows out of it, and
// a short second march towards the sun gives self-shadowing. The depth of
// the first cloud met is written out, so terrain and aircraft in front hide
// the cloud and those behind are covered.

#if SORTIE_GLES
precision mediump sampler3D;
#endif

in vec2 v_ndc;
out vec4 frag_color;

uniform vec2 u_tan_half_fov;
uniform vec3 u_cam_right;
uniform vec3 u_cam_up;
uniform vec3 u_cam_forward;
uniform mat4 u_view_proj;
uniform vec2 u_cam_xz;         // camera world x, z
uniform vec3 u_map;            // cloud map origin x, z and side, metres
uniform vec2 u_layer_m;        // cloud base and top heights, metres MSL
uniform sampler2D u_tops;      // r cloud top over the layer depth, g distance to cloud
uniform sampler3D u_noise;     // r broad billows, g fine billows

const float MAX_DIST_M = 60000.0;
const float EXTINCTION = 0.016; // per metre at full density
const float SKIP_MAX_M = 4000.0; // distance stored as 1 in u_tops.g
const int MAX_STEPS = 200;

vec2 map_at(vec2 world_xz) {
    return textureLod(u_tops, (world_xz - u_map.xy) / u_map.z, 0.0).rg;
}

// Cloud density 0..1 at `p` (world x, height MSL, world z), given the top
// there. `lod` picks the noise mip, so far clouds do not shimmer.
float density(vec3 p, float top, float lod, bool fine) {
    float h = (p.y - u_layer_m.x) / (u_layer_m.y - u_layer_m.x);
    // Zero at the smooth outline, rising inwards: what the noise carves.
    float body = min((top - h) * 1.5, 1.0) * smoothstep(-0.02, 0.10, h);
    if (body <= 0.0 || h <= 0.0) {
        return 0.0;
    }
    float n = textureLod(u_noise, p / 2300.0, lod).r;
    if (fine) {
        // Rounded billows on top, wispier shreds towards the base.
        float f = textureLod(u_noise, p / 520.0, lod + 0.5).g;
        n -= 0.20 * mix(f, 1.0 - f, clamp(h * 5.0, 0.0, 1.0));
    } else {
        n -= 0.10;
    }
    float d = body - 1.25 * (0.72 - n);
    return smoothstep(0.0, 0.22, d) * smoothstep(0.0, 0.12, body);
}

// Optical depth from `p` towards the sun, with steps that lengthen.
float sun_depth(vec3 p, float lod) {
    float tau = 0.0;
    float s = 30.0;
    float t = 0.0;
    for (int i = 0; i < 5; i++) {
        vec3 q = p + u_sun_dir * (t + 0.5 * s);
        tau += density(q, map_at(q.xz).r, lod, i < 2) * s;
        t += s;
        s *= 1.9;
    }
    return tau * EXTINCTION;
}

void main() {
    vec3 d = normalize(u_cam_forward
                       + v_ndc.x * u_tan_half_fov.x * u_cam_right
                       + v_ndc.y * u_tan_half_fov.y * u_cam_up);
    float dy = abs(d.y) < 1e-4 ? 1e-4 : d.y;
    float ta = (u_layer_m.x - u_camera_y_m) / dy;
    float tb = (u_layer_m.y - u_camera_y_m) / dy;
    float t0 = max(min(ta, tb), 0.0);
    float t1 = min(max(ta, tb), MAX_DIST_M);
    if (t1 <= t0) {
        discard;
    }

    vec3 origin = vec3(u_cam_xz.x, u_camera_y_m, u_cam_xz.y);
    float mu = dot(d, u_sun_dir);
    float jitter = ign(gl_FragCoord.xy);
    // Strong forward peak: thin edges near the sun light up.
    float silver = pow(max(mu, 0.0), 10.0);
    float flat_len = max(length(d.xz), 0.05);

    float t = t0;
    float trans = 1.0;
    vec3 sum = vec3(0.0);
    float first = -1.0;
    float weight = 0.0;
    float mean_t = 0.0;
    float stride = 1.0;
    for (int i = 0; i < MAX_STEPS; i++) {
        if (t >= t1 || trans < 0.01) {
            break;
        }
        vec3 p = origin + d * t;
        vec2 map = map_at(p.xz);
        // Clear air: jump to the nearest possible cloud.
        float clear_m = map.g * SKIP_MAX_M;
        if (clear_m > 160.0) {
            t += (clear_m - 90.0) / flat_len;
            stride = 1.0;
            continue;
        }
        // Fine steps where light changes fast; longer once little of what
        // lies ahead can still be seen.
        float ds = max(24.0, t * 0.0024) * (1.0 + 2.0 * (1.0 - trans));
        float h = (p.y - u_layer_m.x) / (u_layer_m.y - u_layer_m.x);
        if (h > map.r + 0.02) {
            // Above the local top: no density here, so stride on.
            t += ds * 2.0;
            continue;
        }
        vec3 q = p + d * ds * jitter * stride;
        float lod = log2(max(t / 14000.0, 1.0));
        float dens = density(q, map_at(q.xz).r, lod, true);
        if (dens > 0.004 && stride > 1.6) {
            // A long stride met cloud: step back and find its edge.
            t -= ds * stride;
            stride = 1.0;
            continue;
        }
        if (dens > 0.004) {
            stride = 1.0;
            if (first < 0.0) {
                first = t;
            }
            float tau = sun_depth(q, lod);
            // Three decay rates stand in for multiple scattering; dense
            // cores also darken slightly where light has not built up yet.
            float lit = 0.52 * exp(-tau) + 0.30 * exp(-0.30 * tau) + 0.18 * exp(-0.07 * tau);
            float hc = clamp(h, 0.0, 1.0);
            vec3 light = u_sun_color * lit * (0.94 + 1.1 * silver)
                + u_sky_ambient * mix(0.40, 0.80, hc)
                + u_ground_ambient * 0.55 * (1.0 - hc);
            float step_trans = exp(-dens * EXTINCTION * ds);
            float a = trans * (1.0 - step_trans);
            sum += light * a;
            mean_t += t * a;
            weight += a;
            trans *= step_trans;
            t += ds;
        } else {
            // Gaps between billows: lengthen the stride gradually.
            stride = min(stride * 1.12, 4.0);
            t += ds * stride;
        }
    }
    if (weight < 0.004) {
        discard;
    }
    vec3 c = apply_aerial(sum / weight * 0.88, d, mean_t / weight);
    float a = weight * (1.0 - smoothstep(0.7 * MAX_DIST_M, 0.97 * MAX_DIST_M, first));
    vec4 clip = u_view_proj * vec4(d * max(first, 1.0), 1.0);
    gl_FragDepth = clamp(clip.z / clip.w * 0.5 + 0.5, 0.0, 1.0);
    frag_color = vec4(encode_output(c).rgb, a);
}
