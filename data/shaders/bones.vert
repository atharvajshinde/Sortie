// Matrix palette for hinged aircraft (crates/sortie-render/src/rig.rs):
// every vertex belongs to one rigid part. Prepended to vertex shaders.
#define BONES 1

in float a_bone;
uniform vec4 u_bones[168]; // 56 parts, three rows each

vec3 bone_dir(vec3 d) {
    int i = int(a_bone + 0.5) * 3;
    return vec3(dot(u_bones[i].xyz, d), dot(u_bones[i + 1].xyz, d), dot(u_bones[i + 2].xyz, d));
}

vec3 bone_point(vec3 p) {
    int i = int(a_bone + 0.5) * 3;
    vec4 q = vec4(p, 1.0);
    return vec3(dot(u_bones[i], q), dot(u_bones[i + 1], q), dot(u_bones[i + 2], q));
}
