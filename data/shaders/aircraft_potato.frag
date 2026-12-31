// Potato-tier textured aircraft fragment shader: single albedo fetch times
// vertex lighting + vertex haze + shared sRGB encode/dither (common.frag).

in vec2 v_uv;
in vec3 v_light;
in vec3 v_haze_color;
in float v_haze_trans;
out vec4 frag_color;

uniform sampler2D u_base_tex;
uniform vec4 u_base_color_factor;
uniform float u_has_base_tex;
uniform float u_emissive_mode;
uniform vec3 u_emissive_tint;
uniform float u_panel_light;  // the cockpit's instrument lights; 0 for everything else
uniform float u_flood;        // and its floodlight

void main() {
    vec4 texel = u_has_base_tex > 0.5 ? texture(u_base_tex, v_uv) : vec4(1.0);
    if (u_emissive_mode > 0.5) {
        frag_color = encode_output(texel.rgb * u_emissive_tint);
        return;
    }
    vec4 base = texel * u_base_color_factor;
    vec3 c = base.rgb * v_light + u_emissive_tint * base.rgb;
    // The baked shade makes these markings darker than on the other tiers.
    c += panel_glow(base.rgb, vec2(0.07, 0.20), u_panel_light * 1.6);
    // Without the baked shade of the other tiers it takes far less.
    c += base.rgb * vec3(0.72, 1.0, 0.80) * (u_flood * 0.3);
    vec3 hazed = mix(v_haze_color, c, v_haze_trans);
    vec3 out_srgb = encode_output(hazed).rgb;
    frag_color = vec4(out_srgb, base.a);
}
