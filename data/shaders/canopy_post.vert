// Full-screen triangle of the final pass seen through the canopy. How much of
// the sun shows is found here, three times a frame, not for every pixel.

// Precisions as in the fragment shader, which shares them.
uniform highp sampler2D u_depth;
uniform mediump sampler2D u_scene;
uniform vec2 u_uv_scale;
uniform vec2 u_glass_tan;
uniform vec3 u_sun_cam;

out vec2 v_ndc;
flat out float v_sun_seen;

const int TAPS = 24;
// Radius of the taps, radians: wider than the sun, so that it fades behind
// an edge rather than going out.
const float REACH = 0.016;

float sun_seen() {
    if (u_sun_cam.z < 0.05) {
        return 0.0;
    }
    vec2 at = u_sun_cam.xy / (u_sun_cam.z * u_glass_tan);
    float past_edge = max(abs(at.x), abs(at.y)) - 1.0;
    float near_view = 1.0 - smoothstep(0.0, 0.30, past_edge);
    if (near_view <= 0.0) {
        return 0.0;
    }
    float sum = 0.0;
    for (int i = 0; i < TAPS; i++) {
        float r = REACH * sqrt((float(i) + 0.5) / float(TAPS));
        float t = float(i) * 2.399963;
        vec2 ndc = at + r * vec2(cos(t), sin(t)) / u_glass_tan;
        vec2 uv = (clamp(ndc, -0.998, 0.998) * 0.5 + 0.5) * u_uv_scale;
        float sky = step(0.999999, textureLod(u_depth, uv, 0.0).r);
        // Clouds have no depth, but they dim the sun.
        vec3 c = textureLod(u_scene, uv, 0.0).rgb;
        float bright = smoothstep(0.55, 0.92, max(c.r, max(c.g, c.b)));
        sum += sky * mix(bright, 1.0, step(0.0, past_edge));
    }
    return near_view * sum / float(TAPS);
}

void main() {
    vec2 p = vec2(float((gl_VertexID & 1) << 2) - 1.0,
                  float((gl_VertexID & 2) << 1) - 1.0);
    v_ndc = p;
    v_sun_seen = sun_seen();
    gl_Position = vec4(p, 1.0, 1.0);
}
