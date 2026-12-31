// The Milky Way: a band along the galaxy's plane, broadest and brightest at
// its centre, split by dark dust. High only; added to the displayed picture.
in vec2 v_ndc;
out vec4 frag_color;

uniform vec2 u_tan_half_fov;
uniform vec3 u_cam_right;
uniform vec3 u_cam_up;
uniform vec3 u_cam_forward;
uniform mat4 u_galaxy;      // world to galactic axes
uniform float u_level;
uniform float u_horizon_y;

float hash(vec3 p) {
    p = fract(p * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.x + p.y) * p.z);
}

float noise(vec3 p) {
    vec3 i = floor(p);
    vec3 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    vec4 a = vec4(hash(i), hash(i + vec3(1.0, 0.0, 0.0)), hash(i + vec3(0.0, 1.0, 0.0)), hash(i + vec3(1.0, 1.0, 0.0)));
    i.z += 1.0;
    vec4 b = vec4(hash(i), hash(i + vec3(1.0, 0.0, 0.0)), hash(i + vec3(0.0, 1.0, 0.0)), hash(i + vec3(1.0, 1.0, 0.0)));
    a = mix(a, b, f.z);
    vec2 c = mix(a.xz, a.yw, f.x);
    return mix(c.x, c.y, f.y);
}

float clumps(vec3 p) {
    return 0.5 * noise(p) + 0.25 * noise(p * 2.1 + 7.0) + 0.15 * noise(p * 4.3 + 19.0) + 0.10 * noise(p * 8.9 + 31.0);
}

void main() {
    vec3 d = normalize(u_cam_forward
                       + v_ndc.x * u_tan_half_fov.x * u_cam_right
                       + v_ndc.y * u_tan_half_fov.y * u_cam_up);
    float height = d.y - u_horizon_y;
    vec3 g = mat3(u_galaxy) * d;
    if (height <= 0.0 || abs(g.z) > 0.6) {
        discard;
    }
    float centre = 0.5 + 0.5 * g.x / max(length(g.xy), 1e-4);
    float cloud = clumps(g * 9.0 + 40.0);
    float width = mix(0.10, 0.19, centre * centre);
    float x = (g.z + 0.05 * (cloud - 0.5)) / width;
    float band = exp(-x * x) * mix(0.38, 1.0, centre * centre) * (0.45 + 1.1 * cloud);
    // Dust in the plane itself, thickest towards the centre.
    float dust = clumps(g * vec3(13.0, 13.0, 21.0) + 80.0);
    float lane = exp(-pow((g.z - 0.02 * sin(g.y * 9.0)) / 0.055, 2.0));
    band *= 1.0 - 0.85 * lane * smoothstep(0.42, 0.62, dust) * mix(0.5, 1.0, centre);
    // The air near the horizon swallows it.
    band *= smoothstep(0.02, 0.35, height);
    vec3 color = mix(vec3(0.72, 0.82, 1.0), vec3(1.0, 0.90, 0.78), centre * centre);
    float dither = (fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5) / 255.0;
    frag_color = vec4(max(color * band * u_level + dither, 0.0), 1.0);
}
