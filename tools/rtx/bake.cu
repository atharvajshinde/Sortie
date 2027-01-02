// One process owns one terrain and its CUDA context until the map unloads.
#include "params.h"
#include "ptx.h"
#include <cstdio>
#include <cuda_runtime.h>
#include <optix_function_table_definition.h>
#include <optix_stubs.h>
#include <vector>

#define CHECK(call)                                                            \
  do {                                                                         \
    auto error = (call);                                                       \
    if (error != 0) {                                                          \
      fprintf(stderr, "Sortie RTX: %s failed (%d)\n", #call, int(error));      \
      return 1;                                                                \
    }                                                                          \
  } while (0)

__global__ void mesh(unsigned n, float spacing, const float *height,
                     float3 *vertices, uint3 *faces) {
  unsigned i = blockIdx.x * blockDim.x + threadIdx.x;
  if (i >= n * n)
    return;
  const unsigned x = i % n, z = i / n;
  vertices[i] = make_float3(x * spacing, height[i], z * spacing);
  if (x + 1 < n && z + 1 < n) {
    unsigned j = 2 * (z * (n - 1) + x);
    faces[j] = make_uint3(i, i + 1, i + n + 1);
    faces[j + 1] = make_uint3(i, i + n, i + n + 1);
  }
}

int main() {
  unsigned n;
  float spacing;
  if (!fread(&n, 4, 1, stdin) || n < 2 || n > 4097 ||
      !fread(&spacing, 4, 1, stdin) || !(spacing > 0))
    return 1;
  unsigned count = n * n;
  std::vector<float> heights(count);
  if (fread(heights.data(), 4, count, stdin) != count)
    return 1;
  CHECK(cudaFree(nullptr));
  CHECK(optixInit());
  OptixDeviceContext ctx;
  CHECK(optixDeviceContextCreate(nullptr, nullptr, &ctx));
  Params params{};
  float *deviceHeights;
  uint3 *faces;
  unsigned triangles = 2 * (n - 1) * (n - 1);
  CHECK(cudaMalloc(&deviceHeights, count * sizeof(float)));
  CHECK(cudaMalloc(&params.vertices, count * sizeof(float3)));
  CHECK(cudaMalloc(&faces, triangles * sizeof(uint3)));
  CHECK(cudaMemcpy(deviceHeights, heights.data(), count * sizeof(float),
                   cudaMemcpyHostToDevice));
  mesh<<<(count + 255) / 256, 256>>>(n, spacing, deviceHeights, params.vertices,
                                     faces);
  CHECK(cudaGetLastError());
  CHECK(cudaFree(deviceHeights));

  OptixBuildInput input{};
  input.type = OPTIX_BUILD_INPUT_TYPE_TRIANGLES;
  auto &t = input.triangleArray;
  CUdeviceptr vertices = (CUdeviceptr)params.vertices;
  unsigned flags = OPTIX_GEOMETRY_FLAG_DISABLE_ANYHIT;
  t.vertexBuffers = &vertices;
  t.numVertices = count;
  t.vertexFormat = OPTIX_VERTEX_FORMAT_FLOAT3;
  t.indexBuffer = (CUdeviceptr)faces;
  t.numIndexTriplets = triangles;
  t.indexFormat = OPTIX_INDICES_FORMAT_UNSIGNED_INT3;
  t.flags = &flags;
  t.numSbtRecords = 1;
  OptixAccelBuildOptions build{};
  build.operation = OPTIX_BUILD_OPERATION_BUILD;
  build.buildFlags = OPTIX_BUILD_FLAG_PREFER_FAST_TRACE;
  OptixAccelBufferSizes sizes{};
  CHECK(optixAccelComputeMemoryUsage(ctx, &build, &input, 1, &sizes));
  void *temp, *gas;
  CHECK(cudaMalloc(&temp, sizes.tempSizeInBytes));
  CHECK(cudaMalloc(&gas, sizes.outputSizeInBytes));
  CHECK(optixAccelBuild(ctx, nullptr, &build, &input, 1, (CUdeviceptr)temp,
                        sizes.tempSizeInBytes, (CUdeviceptr)gas,
                        sizes.outputSizeInBytes, &params.terrain, nullptr, 0));
  CHECK(cudaFree(temp));
  CHECK(cudaFree(faces));

  OptixPipelineCompileOptions compile{};
  compile.traversableGraphFlags = OPTIX_TRAVERSABLE_GRAPH_FLAG_ALLOW_SINGLE_GAS;
  compile.numPayloadValues = 1;
  compile.numAttributeValues = 2;
  compile.pipelineLaunchParamsVariableName = "params";
  compile.usesPrimitiveTypeFlags = static_cast<unsigned>(OPTIX_PRIMITIVE_TYPE_FLAGS_TRIANGLE);
  OptixModuleCompileOptions options{};
  OptixModule module;
  CHECK(optixModuleCreate(ctx, &options, &compile, ptx, sizeof(ptx) - 1,
                          nullptr, nullptr, &module));
  OptixProgramGroupDesc programs[3]{};
  programs[0].kind = OPTIX_PROGRAM_GROUP_KIND_RAYGEN;
  programs[0].raygen = {module, "__raygen__sun"};
  programs[1].kind = OPTIX_PROGRAM_GROUP_KIND_MISS;
  programs[1].miss = {module, "__miss__sun"};
  programs[2].kind = OPTIX_PROGRAM_GROUP_KIND_HITGROUP;
  OptixProgramGroup groups[3];
  OptixProgramGroupOptions pg{};
  CHECK(
      optixProgramGroupCreate(ctx, programs, 3, &pg, nullptr, nullptr, groups));
  OptixPipelineLinkOptions link{};
  link.maxTraceDepth = 1;
  OptixPipeline pipeline;
  CHECK(optixPipelineCreate(ctx, &compile, &link, groups, 3, nullptr, nullptr,
                            &pipeline));
  CHECK(optixPipelineSetStackSize(pipeline, 0, 0, 2048, 1));
  constexpr unsigned stride = OPTIX_SBT_RECORD_HEADER_SIZE;
  alignas(OPTIX_SBT_RECORD_ALIGNMENT) char records[3][stride];
  for (int i = 0; i < 3; i++)
    CHECK(optixSbtRecordPackHeader(groups[i], records[i]));
  void *table;
  CHECK(cudaMalloc(&table, sizeof(records)));
  CHECK(cudaMemcpy(table, records, sizeof(records), cudaMemcpyHostToDevice));
  OptixShaderBindingTable sbt{};
  sbt.raygenRecord = (CUdeviceptr)table;
  sbt.missRecordBase = sbt.raygenRecord + stride;
  sbt.hitgroupRecordBase = sbt.missRecordBase + stride;
  sbt.missRecordCount = sbt.hitgroupRecordCount = 1;
  sbt.missRecordStrideInBytes = sbt.hitgroupRecordStrideInBytes = stride;
  Params *device;
  CHECK(cudaMalloc(&device, sizeof(params)));
  CHECK(cudaMalloc(&params.light, count));
  std::vector<unsigned char> light(count);
  while (fread(&params.sun, sizeof(float3), 1, stdin) == 1) {
    CHECK(cudaMemcpy(device, &params, sizeof(params), cudaMemcpyHostToDevice));
    CHECK(optixLaunch(pipeline, nullptr, (CUdeviceptr)device, sizeof(params),
                      &sbt, n, n, 1));
    CHECK(
        cudaMemcpy(light.data(), params.light, count, cudaMemcpyDeviceToHost));
    if (fwrite(light.data(), 1, count, stdout) != count || fflush(stdout))
      return 1;
  }
}
