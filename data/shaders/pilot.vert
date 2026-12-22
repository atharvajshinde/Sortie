// Skin of the player's body (crates/sortie-render/src/pilot_body.rs): every
// vertex follows one joint or a blend of two. Prepended to vertex shaders.
#define SKINNED 1

in vec3 a_joints; // first joint, second joint, share of the second
uniform vec4 u_bones[33]; // 11 joints, three rows each

vec4 bone_row(int row) {
    int a = int(a_joints.x + 0.5) * 3 + row;
    int b = int(a_joints.y + 0.5) * 3 + row;
    return mix(u_bones[a], u_bones[b], a_joints.z);
}

vec3 bone_dir(vec3 d) {
    return vec3(dot(bone_row(0).xyz, d), dot(bone_row(1).xyz, d), dot(bone_row(2).xyz, d));
}

vec3 bone_point(vec3 p) {
    vec4 q = vec4(p, 1.0);
    return vec3(dot(bone_row(0), q), dot(bone_row(1), q), dot(bone_row(2), q));
}
