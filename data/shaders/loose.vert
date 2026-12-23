// Screw and rivet heads of the cockpit that work in their holes
// (crates/sortie-render/src/fasteners.rs). Prepended to vertex shaders.
#define LOOSE 1

in float a_loose;     // 0 = fixed, else 1..255: which fastener it is
uniform vec4 u_slack; // xyz: where the load pushes them, metres; w: chatter, metres
uniform float u_chatter_s;

vec3 loose_shift() {
    if (a_loose < 0.5) {
        return vec3(0.0);
    }
    // No two sit equally tight or rattle in step.
    float play = 0.35 + 0.65 * fract(a_loose * 0.618);
    vec3 wave = sin(u_chatter_s * vec3(151.0, 173.0, 197.0) + a_loose * vec3(2.4, 4.1, 5.7));
    return (u_slack.xyz + wave * u_slack.w) * play;
}
