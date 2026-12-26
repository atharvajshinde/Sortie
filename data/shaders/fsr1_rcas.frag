// AMD FidelityFX Super Resolution 1.0, second half (RCAS): sharpens the
// stretched picture as far as each place allows without clipping. Written for
// GLSL 1.40 and ES 3.00 from ffx_fsr1.h, with guards against dividing by zero.
// Put in front of post.frag by UPSCALED.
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

vec3 rcas(sampler2D picture, float sharpness) {
    ivec2 at = ivec2(gl_FragCoord.xy);
    ivec2 last = textureSize(picture, 0) - 1;
    //   b
    // d e f
    //   h
    vec3 b = texelFetch(picture, ivec2(at.x, max(at.y - 1, 0)), 0).rgb;
    vec3 d = texelFetch(picture, ivec2(max(at.x - 1, 0), at.y), 0).rgb;
    vec3 e = texelFetch(picture, at, 0).rgb;
    vec3 f = texelFetch(picture, ivec2(min(at.x + 1, last.x), at.y), 0).rgb;
    vec3 h = texelFetch(picture, ivec2(at.x, min(at.y + 1, last.y)), 0).rgb;
    vec3 lo = min(min(b, d), min(f, h));
    vec3 hi = max(max(b, d), max(f, h));
    // The strongest sharpening that stays above black and below white.
    vec3 black = min(lo, e) / max(4.0 * hi, vec3(1e-4));
    vec3 white = (1.0 - max(hi, e)) / min(4.0 * lo - 4.0, vec3(-1e-4));
    vec3 lobes = max(-black, white);
    float lobe = clamp(max(lobes.r, max(lobes.g, lobes.b)), -0.1875, 0.0) * sharpness;
    return clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), 0.0, 1.0);
}
