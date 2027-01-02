#include "params.h"
extern "C" { __constant__ Params params; }
extern "C" __global__ void __miss__sun() { optixSetPayload_0(1); }

extern "C" __global__ void __raygen__sun() {
  const auto xy = optixGetLaunchIndex();
  const unsigned i = xy.y * optixGetLaunchDimensions().x + xy.x;
  auto origin = params.vertices[i];
  origin.y += 0.5f;
  // Keep rays on the outer boundary inside the last triangle.
  const auto dims = optixGetLaunchDimensions();
  origin.x += xy.x == 0 ? .025f : xy.x + 1 == dims.x ? -.025f : 0.f;
  origin.z += xy.y == 0 ? .025f : xy.y + 1 == dims.y ? -.025f : 0.f;
  // Four samples across the sun's half-degree disc.
  unsigned light = 0;
  for (int k = 0; k < 4; ++k) {
    float3 dir = params.sun;
    dir.y += (k - 1.5f) * 0.0024f;
    unsigned visible = 0;
    optixTrace(params.terrain, origin, dir, 0.f, 1.e6f, 0.f, 255,
               OPTIX_RAY_FLAG_TERMINATE_ON_FIRST_HIT |
                   OPTIX_RAY_FLAG_DISABLE_ANYHIT |
                   OPTIX_RAY_FLAG_DISABLE_CLOSESTHIT,
               0, 1, 0, visible);
    light += visible;
  }
  params.light[i] = (255 * light + 2) / 4;
}
