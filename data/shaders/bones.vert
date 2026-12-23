// Matrix palette for hinged aircraft (crates/sortie-render/src/rig.rs):
// every vertex belongs to one rigid part. Prepended to vertex shaders.
#define BONES 1

in float a_bone;
uniform vec4 u_bones[168]; // 56 parts, three rows each
// Bending under load, as crates/sortie-render/src/flex.rs lays it out:
// [0] wing root x, 1 / wing length, twist axis z, front of the tail
// [1] tailplane root x, 1 / length, fin root y, 1 / height
// [2] rise of the left and right wingtip, their twist
// [3] rise of the tailplanes' tips, shift of the fins' tips
// [4] least x of a fin, how far the front of the tail runs aft per metre outboard
uniform vec4 u_flex[5];

vec3 bone_dir(vec3 d) {
    int i = int(a_bone + 0.5) * 3;
    return vec3(dot(u_bones[i].xyz, d), dot(u_bones[i + 1].xyz, d), dot(u_bones[i + 2].xyz, d));
}

vec3 bone_point(vec3 p) {
    int i = int(a_bone + 0.5) * 3;
    vec4 q = vec4(p, 1.0);
    return vec3(dot(u_bones[i], q), dot(u_bones[i + 1], q), dot(u_bones[i + 2], q));
}

// Shape of an evenly loaded beam, and its slope.
vec2 cantilever(float s) {
    return vec2(s * s * (6.0 - 4.0 * s + s * s), s * (12.0 - 12.0 * s + 4.0 * s * s)) / 3.0;
}

// Bends a point of the posed jet and turns its normal with it (not
// to unit length). Keep in step
// with FlexShape::at.
void flex(inout vec3 p, inout vec3 n) {
    float port = step(0.0, p.x);
    float side = 2.0 * port - 1.0;
    float s_out = abs(p.x);
    vec2 slope = vec2(0.0); // of the surface, along x and z
    float rise = 0.0;
    if (p.z > u_flex[0].w - u_flex[4].y * max(s_out - u_flex[1].x, 0.0)) {
        float s = max((s_out - u_flex[0].x) * u_flex[0].y, 0.0);
        vec2 beam = mix(u_flex[2].y, u_flex[2].x, port) * cantilever(s);
        float twist = mix(u_flex[2].w, u_flex[2].z, port) * min(s, 1.0) * min(4.0 * s, 1.0);
        rise = beam.x + twist * (p.z - u_flex[0].z);
        slope = vec2(beam.y * u_flex[0].y * side, twist);
    } else {
        float s = max((s_out - u_flex[1].x) * u_flex[1].y, 0.0);
        vec2 beam = mix(u_flex[3].y, u_flex[3].x, port) * cantilever(s);
        rise = beam.x;
        slope.x = beam.y * u_flex[1].y * side;
    }
    float lean = 0.0;
    float shift = 0.0;
    if (p.z < 0.0 && s_out >= u_flex[4].x) {
        float s = max((p.y - u_flex[1].z) * u_flex[1].w, 0.0);
        vec2 beam = mix(u_flex[3].w, u_flex[3].z, port) * cantilever(s);
        shift = beam.x;
        lean = beam.y * u_flex[1].w;
    }
    p += vec3(shift, rise, 0.0);
    n -= vec3(slope.x * n.y, lean * n.x, slope.y * n.y);
}
