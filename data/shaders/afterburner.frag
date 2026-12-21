// Incandescent jet afterburner plume with Mach shock diamonds.
// Rendered with BlendMode::Additive (SRC_ALPHA, ONE) over scene colour.

in vec2 v_uv;
in float v_facing;
out vec4 frag_color;

uniform float u_intensity; // 0..1 reheat thrust fraction
uniform float u_time_s;

void main() {
    float t = clamp(v_uv.y, 0.0, 1.0); // 0 = nozzle throat, 1 = plume tip
    // Soft volumetric radial falloff so shell edges never read as hard cones.
    float core_edge = pow(clamp(v_facing, 0.0, 1.0), 1.8);
    float flicker = 0.92 + 0.08 * sin(u_time_s * 55.0 + t * 14.0);

    // Standing Mach shock diamonds spaced cleanly along the supersonic core.
    float diamonds = pow(max(sin(t * 28.0 - 0.6), 0.0), 8.0) * (1.0 - t * 0.82);

    // Colour ramp: white-blue throat -> crisp amber body -> transparent deep orange tip.
    vec3 throat = vec3(0.72, 0.88, 1.0);
    vec3 body = vec3(1.0, 0.50, 0.11);
    vec3 tip = vec3(0.78, 0.18, 0.02);
    vec3 col = mix(throat, body, smoothstep(0.0, 0.24, t));
    col = mix(col, tip, smoothstep(0.40, 0.95, t));
    col += vec3(0.95, 0.86, 0.72) * diamonds * 0.95;

    float axial_fade = pow(1.0 - t, 1.85) * smoothstep(0.0, 0.08, t);
    float alpha = clamp(
        u_intensity * axial_fade * (0.35 + 0.95 * core_edge + 0.65 * diamonds) * flicker,
        0.0,
        1.0
    );
    frag_color = vec4(col, alpha);
}
