// AMD FidelityFX Super Resolution 1.0, first half (EASU): stretches the
// picture along its edges. Written for GLSL 1.40 and ES 3.00 from ffx_fsr1.h;
// changed: texel fetches in place of gathers, plain divisions in place of
// approximate ones, and flat places take the cheap way out. The scene must be
// anti-aliased and graded already, but without grain.
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

in vec2 v_ndc;
out vec4 frag_color;

uniform sampler2D u_scene;
uniform vec2 u_input;     // size of the picture in the texture's corner, texels
uniform vec2 u_step;      // input texels per output pixel

// Four texels this close (in luma times two) are blended without looking for
// an edge. A step of 6/255 cannot be seen as one.
const float FLAT = 12.0 / 255.0;

vec3 tap(vec2 at) {
    return texelFetch(u_scene, ivec2(clamp(at, vec2(0.0), u_input - 1.0)), 0).rgb;
}

// Luma times two.
float bright(vec3 c) {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

// Adds the direction and length of the gradient around one of the four
// nearest texels, `c`, with neighbours a above, b left, d right, e below.
void gradient(inout vec2 dir, inout float len, float w, float a, float b, float c, float d, float e) {
    float x = d - b;
    dir.x += x * w;
    float lx = clamp(abs(x) / max(max(abs(d - c), abs(c - b)), 1e-5), 0.0, 1.0);
    len += lx * lx * w;
    float y = e - a;
    dir.y += y * w;
    float ly = clamp(abs(y) / max(max(abs(e - c), abs(c - a)), 1e-5), 0.0, 1.0);
    len += ly * ly * w;
}

// Adds one texel, weighed by a stretched and turned Lanczos-like kernel.
void add(inout vec3 sum, inout float weights, vec2 off, vec2 dir, vec2 len, float lobe, float clip, vec3 c) {
    vec2 v = vec2(dot(off, dir), dot(off, vec2(-dir.y, dir.x))) * len;
    float d2 = min(dot(v, v), clip);
    float base = 0.4 * d2 - 1.0;
    float window = lobe * d2 - 1.0;
    float w = (1.5625 * base * base - 0.5625) * window * window;
    sum += c * w;
    weights += w;
}

void main() {
    vec2 pp = gl_FragCoord.xy * u_step - 0.5;
    vec2 at = floor(pp);
    pp -= at;
    //   b c
    // e f g h
    // i j k l
    //   n o
    vec3 f = tap(at);
    vec3 g = tap(at + vec2(1.0, 0.0));
    vec3 j = tap(at + vec2(0.0, 1.0));
    vec3 k = tap(at + vec2(1.0, 1.0));
    float fl = bright(f), gl = bright(g), jl = bright(j), kl = bright(k);
    vec3 lo = min(min(f, g), min(j, k));
    vec3 hi = max(max(f, g), max(j, k));
    if (max(max(fl, gl), max(jl, kl)) - min(min(fl, gl), min(jl, kl)) < FLAT) {
        frag_color = vec4(mix(mix(f, g, pp.x), mix(j, k, pp.x), pp.y), 1.0);
        return;
    }
    vec3 b = tap(at + vec2(0.0, -1.0));
    vec3 c = tap(at + vec2(1.0, -1.0));
    vec3 e = tap(at + vec2(-1.0, 0.0));
    vec3 h = tap(at + vec2(2.0, 0.0));
    vec3 i = tap(at + vec2(-1.0, 1.0));
    vec3 l = tap(at + vec2(2.0, 1.0));
    vec3 n = tap(at + vec2(0.0, 2.0));
    vec3 o = tap(at + vec2(1.0, 2.0));
    float bl = bright(b), cl = bright(c), el = bright(e), hl = bright(h);
    float il = bright(i), ll = bright(l), nl = bright(n), ol = bright(o);

    vec2 dir = vec2(0.0);
    float len = 0.0;
    gradient(dir, len, (1.0 - pp.x) * (1.0 - pp.y), bl, el, fl, gl, jl);
    gradient(dir, len, pp.x * (1.0 - pp.y), cl, fl, gl, hl, kl);
    gradient(dir, len, (1.0 - pp.x) * pp.y, fl, il, jl, kl, nl);
    gradient(dir, len, pp.x * pp.y, gl, jl, kl, ll, ol);

    float size = dot(dir, dir);
    dir = size < 1.0 / 32768.0 ? vec2(1.0, 0.0) : dir / sqrt(size);
    len *= 0.5;
    len *= len;
    // From 1 along an axis to the square root of 2 on a diagonal.
    float stretch = 1.0 / max(abs(dir.x), abs(dir.y));
    vec2 len2 = vec2(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    float lobe = 0.5 + (0.25 - 0.04 - 0.5) * len;
    float clip = 1.0 / lobe;

    vec3 sum = vec3(0.0);
    float weights = 0.0;
    add(sum, weights, vec2(0.0, -1.0) - pp, dir, len2, lobe, clip, b);
    add(sum, weights, vec2(1.0, -1.0) - pp, dir, len2, lobe, clip, c);
    add(sum, weights, vec2(-1.0, 1.0) - pp, dir, len2, lobe, clip, i);
    add(sum, weights, vec2(0.0, 1.0) - pp, dir, len2, lobe, clip, j);
    add(sum, weights, vec2(0.0, 0.0) - pp, dir, len2, lobe, clip, f);
    add(sum, weights, vec2(-1.0, 0.0) - pp, dir, len2, lobe, clip, e);
    add(sum, weights, vec2(1.0, 1.0) - pp, dir, len2, lobe, clip, k);
    add(sum, weights, vec2(2.0, 1.0) - pp, dir, len2, lobe, clip, l);
    add(sum, weights, vec2(2.0, 0.0) - pp, dir, len2, lobe, clip, h);
    add(sum, weights, vec2(1.0, 0.0) - pp, dir, len2, lobe, clip, g);
    add(sum, weights, vec2(1.0, 2.0) - pp, dir, len2, lobe, clip, o);
    add(sum, weights, vec2(0.0, 2.0) - pp, dir, len2, lobe, clip, n);
    // Never beyond the four nearest texels: no rings around edges.
    frag_color = vec4(clamp(sum / weights, lo, hi), 1.0);
}
