// People as their light sees them, flattened onto the ground on the CPU
// (crates/sortie-render/src/people/shadows.rs), each in a cell of one mask.

in vec2 a_position;  // in the mask, -1 to 1

void main() {
    gl_Position = vec4(a_position, 0.0, 1.0);
}
