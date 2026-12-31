// The solid boxes of one ship, for the shadows it casts on itself and on the
// water, and for its mirror image. In front of ship.frag and ship_water.frag.

uniform vec4 u_from[8];   // smallest corners in the ship's axes, metres
uniform vec4 u_to[8];     // largest
uniform int u_solids;     // how many there are

// Distance along `ray` to the first box that `at` is not in; negative if it
// meets none.
float first_solid(vec3 at, vec3 ray) {
    vec3 inv = 1.0 / (ray + vec3(equal(ray, vec3(0.0))) * 1.0e-6);
    float first = 1.0e9;
    for (int k = 0; k < 8; k++) {
        if (k >= u_solids) {
            break;
        }
        vec3 a = (u_from[k].xyz - at) * inv;
        vec3 b = (u_to[k].xyz - at) * inv;
        vec3 lo = min(a, b);
        vec3 hi = max(a, b);
        float enter = max(max(lo.x, lo.y), lo.z);
        float leave = min(min(hi.x, hi.y), hi.z);
        if (enter > 0.02 && enter < leave) {
            first = min(first, enter);
        }
    }
    return first < 1.0e8 ? first : -1.0;
}
