// Noise from the position alone, for the ground and what is painted on it.

float cell_noise(vec2 p) {
    vec3 q = fract(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Smooth value noise, 0..1.
float soft_noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = p - i;
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(cell_noise(i), cell_noise(i + vec2(1.0, 0.0)), f.x),
               mix(cell_noise(i + vec2(0.0, 1.0)), cell_noise(i + vec2(1.0, 1.0)), f.x), f.y);
}
