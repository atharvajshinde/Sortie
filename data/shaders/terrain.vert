// Terrain chunk: one node of the LOD quadtree (sortie_terrain::lod).
//
// The shared grid supplies each vertex's (i, j) position in the node and a
// skirt flag; the node's own vertex stream supplies its quantised height and
// morph target. The height blends towards the coarser level's surface by
// camera distance (computed from the unmorphed position, exactly as
// LodTree::rendered_height does on the CPU), and skirt vertices hang below
// the surface to hide sub-centimetre rounding gaps. Camera-relative: the
// camera is at the origin.

in vec4 a_grid;     // i, j (0..32), skirt flag, unused
in vec2 a_height;   // own height and morph target, quantised

uniform mat4 u_view_proj;
uniform vec2 u_node_origin_rel_m;  // node north-west corner minus camera (x, z)
uniform vec2 u_node_origin_uv;     // the same corner in map texture space
uniform vec2 u_node_origin_world_m;// the same corner in world metres
uniform float u_cell_m;            // cell size at this level
uniform float u_cell_uv;           // cell size in map texture space
uniform vec2 u_morph_m;            // morph zone start and end distance
uniform float u_skirt_m;           // skirt depth
uniform float u_height_base_rel_m; // height of quantum 0 minus camera altitude
uniform float u_height_quantum_m;

out vec3 v_rel_pos;
out vec2 v_uv;
out vec2 v_world_xz;

void main() {
    vec2 g = a_grid.xy;
    vec2 xz = u_node_origin_rel_m + g * u_cell_m;
    float h0 = u_height_base_rel_m + a_height.x * u_height_quantum_m;
    float hm = u_height_base_rel_m + a_height.y * u_height_quantum_m;
    float d = length(vec3(xz.x, h0, xz.y));
    float m = clamp((d - u_morph_m.x) / max(u_morph_m.y - u_morph_m.x, 1e-3), 0.0, 1.0);
    float y = mix(h0, hm, m) - a_grid.z * u_skirt_m;
    v_rel_pos = vec3(xz.x, y, xz.y);
    v_uv = u_node_origin_uv + g * u_cell_uv;
    v_world_xz = u_node_origin_world_m + g * u_cell_m;
    gl_Position = u_view_proj * vec4(v_rel_pos, 1.0);
}
