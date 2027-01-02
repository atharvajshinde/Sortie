#pragma once
#include <optix.h>
struct Params {
  OptixTraversableHandle terrain;
  float3 *vertices;
  unsigned char *light;
  float3 sun;
};
