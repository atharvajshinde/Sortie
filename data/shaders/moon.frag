// The moon: a ball lit by the sun from wherever the sun is, with its dark
// seas at their real places, and a faint glow in the air around it. Added to
// the picture as it is displayed.
in vec2 v_at;
in vec3 v_dir;
out vec4 frag_color;

uniform vec3 u_moon_dir;
uniform vec3 u_right;
uniform vec3 u_up;
uniform vec3 u_lit_from;    // towards the sun
uniform vec3 u_level;       // colour and brightness of its lit side
uniform float u_horizon_y;

const float GLOW_RADII = 14.0;

// A dark sea: x and y of its middle on the disc, size, depth.
float sea(vec2 p, vec4 s) {
    vec2 d = (p - s.xy) / s.z;
    return s.w * exp(-dot(d, d) * dot(d, d));
}

float seas(vec2 p) {
    float dark = 0.0;
    dark += sea(p, vec4(-0.24, 0.53, 0.33, 0.36));  // Imbrium
    dark += sea(p, vec4(0.27, 0.46, 0.21, 0.40));   // Serenitatis
    dark += sea(p, vec4(0.50, 0.14, 0.24, 0.42));   // Tranquillitatis
    dark += sea(p, vec4(0.80, 0.29, 0.13, 0.42));   // Crisium
    dark += sea(p, vec4(0.77, -0.10, 0.18, 0.34));  // Fecunditatis
    dark += sea(p, vec4(0.54, -0.26, 0.12, 0.34));  // Nectaris
    dark += sea(p, vec4(-0.76, 0.28, 0.32, 0.34));  // Procellarum, north
    dark += sea(p, vec4(-0.68, -0.06, 0.28, 0.32)); // Procellarum, south
    dark += sea(p, vec4(-0.26, -0.36, 0.20, 0.32)); // Nubium
    dark += sea(p, vec4(-0.57, -0.41, 0.14, 0.38)); // Humorum
    return min(dark, 0.46);
}

void main() {
    if (normalize(v_dir).y < u_horizon_y) {
        discard;
    }
    float r = length(v_at);
    float edge = fwidth(r);
    float light = 0.0;
    float disc = 1.0 - smoothstep(1.0 - edge, 1.0 + edge, r);
    vec3 toward = u_moon_dir;
    vec2 p = v_at / max(r, 1.0);
    vec3 n = u_right * p.x + u_up * p.y - toward * sqrt(max(1.0 - dot(p, p), 0.0));
    if (disc > 0.0) {
        // Its dust shines back almost evenly right up to the shadow's edge.
        float sun = dot(n, u_lit_from);
        float lit = smoothstep(-0.02, 0.16, sun) * (0.80 + 0.20 * max(sun, 0.0));
        float ray = 0.10 * exp(-12.0 * dot(p - vec2(-0.13, -0.68), p - vec2(-0.13, -0.68)));
        // The Earth lights the dark side a little.
        light = disc * (lit * (1.12 - seas(p) + ray) + 0.035 * (1.0 - lit));
    }
    // Share of the disc that is lit makes the glow.
    float share = 0.5 - 0.5 * dot(toward, u_lit_from);
    float out_r = max(r - 1.0, 0.0);
    float glow = 0.16 * exp(-out_r * 0.9) + 0.05 * exp(-out_r * 0.28);
    glow *= share * (1.0 - smoothstep(0.6 * GLOW_RADII, GLOW_RADII, r));
    frag_color = vec4(u_level * (light + glow), 1.0);
}
