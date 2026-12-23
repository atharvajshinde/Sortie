// High-tier volumetric low clouds. A full-screen ray march through the cloud
// layer: a map of cloud tops, the same that tells the simulation what a cloud
// hides, gives the shape, a tiling noise volume carves billows out of it, and
// a short second march towards the sun gives self-shadowing. Drawn at half
// size and put into the frame by cloud_join.frag, which needs to know how far
// away the cloud is: that is written as depth.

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
uniform float u_gloom;         // daylight left below the clouds
uniform vec3 u_roll;           // how far broad billows have moved, in their noise
uniform vec3 u_fine_roll;      // the same for fine ones
uniform vec3 u_shred;          // and for the shreds under the base
uniform sampler2D u_tops;      // r root of cloud top over the layer depth, g distance to cloud, b anvil, a base
uniform sampler3D u_noise;     // r broad billows, g fine billows
uniform highp sampler2D u_hide; // farthest solid thing in each tile, as depth
uniform vec4 u_hide_size;      // pixels of the frame, then 1 / size of this picture
uniform vec2 u_planes;         // near and far clip distances, metres; 0 without u_hide

const float MAX_DIST_M = 60000.0;
const float EXTINCTION = 0.016; // per metre at full density; as in clouds.rs
const float SKIP_MAX_M = 4000.0; // distance stored as 1 in u_tops.g
const float RIM_M = 730.0;       // depth over which a cloud closes up; clouds.rs
const float ANVIL_M = 1300.0;    // depth of the anvils; clouds.rs
const float BASE_RISE_M = 600.0; // stored as 1 in u_tops.a; clouds.rs
const int MAX_STEPS = 200;
// Pixels around a ray that may use it, and the texels their other rays are
// away, each with one to spare. Half a tile, so that two tiles span it.
const float REACH_PX = 0.5 * float(TILE);
const float REACH_TEXELS = 4.0;

// Cloud top above the base in metres, distance to the nearest cloud over
// SKIP_MAX_M, thickness of the anvil, start of the cloud above the base.
vec4 map_at(vec2 world_xz) {
    vec4 m = textureLod(u_tops, (world_xz - u_map.xy) / u_map.z, 0.0);
    m.r *= m.r * (u_layer_m.y - u_layer_m.x);
    m.a *= BASE_RISE_M;
    return m;
}

// Cloud density 0..1 at `p` (world x, height MSL, world z). `lod` picks the noise mip, so far clouds do not shimmer.
float density(vec3 p, float lod, bool fine) {
    vec4 map = map_at(p.xz);
    float y = p.y - u_layer_m.x;
    // Zero at the smooth outline, rising inwards: what the noise carves.
    float body = min((map.r - y) / RIM_M, 1.0);
    float over = y - map.a;
    // The flat ice on top of a storm, combed by the wind.
    float below_top = u_layer_m.y - p.y;
    float ice = 0.0;
    if (map.b > 0.0 && below_top < ANVIL_M) {
        // Thick in the middle, a wedge towards the rim, uneven on both sides.
        vec3 wide = vec3(p.x / 11000.0, 0.37, p.z / 7000.0);
        float swell = textureLod(u_noise, wide, lod).r;
        float lid = 520.0 * (1.0 - smoothstep(0.25, 0.75, swell)) * (1.0 - 0.6 * map.b);
        float deep = ANVIL_M * sqrt(map.b) * (0.45 + 0.75 * swell);
        ice = clamp(min(below_top - lid, deep - below_top) / 420.0, 0.0, 1.0);
    }
    if ((body <= 0.0 || over <= -130.0) && ice <= 0.0 || below_top <= 0.0) {
        return 0.0;
    }
    // Drawn out of line by the bulges of the base, or its repeats would show.
    float n = textureLod(u_noise, p / 2300.0 + vec3(map.a, 0.0, -map.a) / 520.0 - u_roll, lod).r;
    // The underside sags and frays instead of ending on a level.
    body *= smoothstep(-40.0, 230.0, over + 260.0 * (n - 0.55));
    float slab = 0.0;
    if (ice > 0.0) {
        float comb = textureLod(u_noise, p / vec3(9000.0, 5000.0, 4000.0), lod).r;
        slab = 0.22 * smoothstep(0.15, 0.60, ice - 0.8 * (0.62 - comb));
    }
    if (body <= 0.0) {
        return slab;
    }
    // The fine billows take 0 to 0.20 off n. Where neither would change the
    // result, they are not read.
    float bare = body - 1.25 * (0.72 - n);
    if (bare < -0.001) {
        return slab;
    }
    if (fine && bare < 0.22 + 1.25 * 0.20 + 0.001) {
        // Rounded billows on top, wispier shreds towards the base.
        float f = textureLod(u_noise, p / 520.0 - u_fine_roll, lod + 0.5).g;
        if (over < 260.0) {
            float torn = textureLod(u_noise, p / 520.0 - u_shred, lod + 0.5).g;
            f = mix(torn, f, clamp(over / 260.0, 0.0, 1.0));
        }
        n -= 0.20 * mix(f, 1.0 - f, clamp(over / 260.0, 0.0, 1.0));
    } else {
        n -= 0.10;
    }
    float d = body - 1.25 * (0.72 - n);
    return max(slab, smoothstep(0.0, 0.22, d) * smoothstep(0.0, 0.12, body));
}

// Optical depth from `p` towards the sun, with steps that lengthen.
float sun_depth(vec3 p, float lod) {
    float tau = 0.0;
    float s = 30.0;
    float t = 0.0;
    for (int i = 0; i < 5; i++) {
        if (tau * EXTINCTION > 12.0) {
            break; // dark already
        }
        vec3 q = p + u_sun_dir * (t + 0.5 * s);
        tau += density(q, lod, i < 2) * s;
        t += s;
        s *= 1.9;
    }
    return tau * EXTINCTION;
}

// True if no pixel that uses this ray can show a cloud. cloud_join.frag looks
// 1.5 texels of the half-size picture around a pixel, so a ray reaches the
// pixels up to 1.5 texels, or 3 pixels, away. Such a pixel shows any cloud
// among its rays that is nearer than its solid thing, so what counts is
// where the nearest of those rays enters the layer, not only this one.
bool is_hidden() {
    if (u_planes.y <= 0.0) {
        return false;
    }
    vec2 at = gl_FragCoord.xy * u_hide_size.zw * u_hide_size.xy;
    ivec2 last = ivec2(u_hide_size.xy) - 1;
    ivec2 a = clamp(ivec2(floor(at - REACH_PX)), ivec2(0), last) / TILE;
    ivec2 b = clamp(ivec2(floor(at + REACH_PX)), ivec2(0), last) / TILE;
    float far = max(max(texelFetch(u_hide, a, 0).r, texelFetch(u_hide, b, 0).r),
                    max(texelFetch(u_hide, ivec2(a.x, b.y), 0).r,
                        texelFetch(u_hide, ivec2(b.x, a.y), 0).r));
    // Clouds beyond are drawn as if they were here; see gl_FragDepth below.
    if (far >= 0.999985) {
        return false;
    }
    float solid_m = u_planes.x * u_planes.y / (u_planes.y - far * (u_planes.y - u_planes.x));
    // Along the view axis, like the depth. The slope of a ray changes evenly
    // over the picture.
    float up = u_cam_forward.y + v_ndc.x * u_tan_half_fov.x * u_cam_right.y
             + v_ndc.y * u_tan_half_fov.y * u_cam_up.y;
    vec2 near_ndc = 2.0 * REACH_TEXELS * u_hide_size.zw * u_tan_half_fov;
    float steepest = abs(up) + dot(near_ndc, abs(vec2(u_cam_right.y, u_cam_up.y)));
    float to_layer = max(max(u_layer_m.x - u_camera_y_m, u_camera_y_m - u_layer_m.y), 0.0);
    return solid_m * 1.05 * steepest < to_layer;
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
    if (t1 <= t0 || is_hidden()) {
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
    float careful = 0.0; // no long jumps before this distance
    float weight = 0.0;
    float mean_t = 0.0;
    float stride = 1.0;
    for (int i = 0; i < MAX_STEPS; i++) {
        if (t >= t1 || trans < 0.03) {
            break;
        }
        vec3 p = origin + d * t;
        vec4 map = map_at(p.xz);
        // Clear air: jump to the nearest possible cloud.
        float clear_m = map.g * SKIP_MAX_M;
        if (clear_m > 160.0) {
            t += (clear_m - 90.0) / flat_len;
            stride = 1.0;
            continue;
        }
        // Fine steps where light changes fast; longer once little of what
        // lies ahead can still be seen.
        float ds = max(24.0, t * 0.0030) * (1.0 + 2.0 * (1.0 - trans));
        float y = p.y - u_layer_m.x;
        bool in_ice = map.b > 0.0 && u_layer_m.y - p.y < ANVIL_M;
        if (in_ice && y > map.r + 22.0) {
            ds *= 4.0; // thin and even
        }
        if (y > map.r + 22.0 && !in_ice) {
            // Above the local top: no density here, so stride on, the longer
            // the higher. If that ends inside a cloud, go back and look for
            // its edge.
            float leap = max(ds * 2.0, 0.6 * (y - map.r));
            if (t < careful) {
                leap = ds * 2.0;
            }
            if (leap > ds * 4.0) {
                vec3 to = p + d * leap;
                vec4 there = map_at(to.xz);
                if (to.y - u_layer_m.x < there.r + 22.0 || there.b > 0.0) {
                    careful = t + leap;
                    leap = ds * 2.0;
                }
            }
            t += leap;
            continue;
        }
        if (y < map.a - 200.0) {
            // Below the local base, which changes gently.
            t += max(ds * 2.0, 0.5 * (map.a - y - 150.0));
            continue;
        }
        vec3 q = p + d * ds * jitter * stride;
        float lod = log2(max(t / 14000.0, 1.0));
        float dens = density(q, lod, true);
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
            // Little light from the sky reaches deep under a tall cloud.
            float hc = clamp((y - map.a) / 1100.0, 0.0, 1.0);
            float gloom = 1.0 - 0.55 * smoothstep(900.0, 3000.0, map.r - y);
            vec3 light = u_sun_color * lit * (0.94 + 1.1 * silver)
                + sky_under_cloud(u_gloom) * mix(0.40, 0.80, hc) * gloom
                + u_ground_ambient * 0.55 * (1.0 - hc);
            light *= mix(u_gloom, 1.0, smoothstep(250.0, 1500.0, y));
            light += lamp_light(q - origin);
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
    float dist = mean_t / weight;
    vec3 c = apply_aerial(with_glory(sum / weight * 0.88, d, d * dist), d, dist);
    float a = weight * (1.0 - smoothstep(0.7 * MAX_DIST_M, 0.97 * MAX_DIST_M, first));
    // Its middle rather than its first shred: from inside a cloud, what is
    // near enough to be seen stays in front.
    vec4 clip = u_view_proj * vec4(d * max(dist, 1.0), 1.0);
    gl_FragDepth = clamp(clip.z / clip.w * 0.5 + 0.5, 0.0, 0.99999);
    frag_color = vec4(encode_output(c).rgb * a, a);
}
