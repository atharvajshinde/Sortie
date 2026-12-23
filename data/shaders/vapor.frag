// Turbulent vapour: the soft puffs of effects.frag, torn by noise that streams
// with the air and glowing when the sun is behind it (GL 3.1 / GLES 3.0).

in vec2 v_uv;
in vec4 v_color;
in vec4 v_flow;     // place in the noise, and how much it tears
in vec3 v_rel_pos;

uniform vec3 u_sun_dir;
uniform vec3 u_glow;
uniform float u_fine;     // 1 for small swirls too, 0 on the slowest computers

out vec4 frag_color;

// The noise repeats after this many cells; the CPU wraps places by it too.
const float PERIOD = 32.0;

float hash(vec3 p) {
    p = fract(p * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

float value_noise(vec3 p, float period) {
    vec3 cell = floor(p);
    vec3 f = p - cell;
    f = f * f * (3.0 - 2.0 * f);
    vec3 a = mod(cell, period);
    vec3 b = mod(cell + 1.0, period);
    return mix(
        mix(mix(hash(a), hash(vec3(b.x, a.yz)), f.x),
            mix(hash(vec3(a.x, b.y, a.z)), hash(vec3(b.xy, a.z)), f.x), f.y),
        mix(mix(hash(vec3(a.xy, b.z)), hash(vec3(b.x, a.y, b.z)), f.x),
            mix(hash(vec3(a.x, b.yz)), hash(b), f.x), f.y),
        f.z);
}

void main() {
    float r2 = dot(v_uv, v_uv);
    if (r2 > 1.0) {
        discard;
    }
    float falloff = 1.0 - r2;
    float alpha = v_color.a * falloff * falloff;
    if (alpha < 0.004) {
        discard;
    }
    float noise = value_noise(v_flow.xyz, PERIOD);
    if (u_fine > 0.5) {
        noise = 0.55 * noise
            + 0.29 * value_noise(v_flow.xyz * 2.0, PERIOD * 2.0)
            + 0.16 * value_noise(v_flow.xyz * 4.0, PERIOD * 4.0);
    } else {
        // One layer swings further than three together.
        noise = 0.2 + 0.6 * noise;
    }
    // Thin vapour tears first; its thick middle holds together.
    float dense = smoothstep(0.24, 0.76, noise + 0.25 * alpha);
    alpha *= mix(1.0, 1.75 * dense, v_flow.w);
    if (alpha < 0.004) {
        discard;
    }
    // Billows shade each other, and droplets throw most light forwards.
    vec3 color = v_color.rgb * mix(1.0, 0.80 + 0.30 * noise, v_flow.w);
    float ahead = max(dot(normalize(v_rel_pos), u_sun_dir), 0.0);
    ahead *= ahead;
    color += u_glow * (ahead * ahead * ahead * (1.0 - 0.5 * dense));
    frag_color = vec4(min(color, vec3(0.97)), min(alpha, 0.96));
}
