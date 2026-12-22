// Soft procedural particle & glowing tracer fragment shader (GL 3.1 / GLES 3.0).

in vec2 v_uv;
in vec4 v_color;

out vec4 frag_color;

void main() {
    // v_uv lies in [-1, 1]^2; soft circular falloff avoids harsh billboard edges.
    float r2 = dot(v_uv, v_uv);
    if (r2 > 1.0) {
        discard;
    }
    float falloff = 1.0 - r2;
    float alpha = v_color.a * falloff * falloff;
    if (alpha < 0.004) {
        discard;
    }
    // Slight hot-center lift for incandescent cores while preserving smoke shading.
    vec3 col = v_color.rgb * (0.92 + 0.18 * falloff);
    frag_color = vec4(col, alpha);
}
