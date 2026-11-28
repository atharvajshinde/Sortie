// Full-screen triangle generated from gl_VertexID; draw 3 vertices with an
// attribute-less vertex array. Vertices: (-1,-1), (3,-1), (-1,3).
out vec2 v_ndc;

void main() {
    vec2 p = vec2(float((gl_VertexID & 1) << 2) - 1.0,
                  float((gl_VertexID & 2) << 1) - 1.0);
    v_ndc = p;
    gl_Position = vec4(p, 0.0, 1.0);
}
