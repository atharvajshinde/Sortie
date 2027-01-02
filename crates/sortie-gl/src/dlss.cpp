// Linux GL/Vulkan interop. Only the four DLSS images cross the API boundary.
#define GL_GLEXT_PROTOTYPES
#include <GL/gl.h>
#include <GL/glext.h>
#include <cstdio>
#include <cstring>
#include <dlfcn.h>
#include <filesystem>
#include <memory>
#include <vulkan/vulkan.h>
#include <nvsdk_ngx_helpers_vk.h>
#include <vector>

#define VK(call)                                                               \
  do {                                                                         \
    auto r = (call);                                                           \
    if (r != VK_SUCCESS) {                                                     \
      fprintf(stderr, "DLSS: %s (%d)\n", #call, int(r));                       \
      return false;                                                            \
    }                                                                          \
  } while (0)
#define NGX(call)                                                              \
  do {                                                                         \
    auto r = (call);                                                           \
    if (NVSDK_NGX_FAILED(r)) {                                                 \
      fprintf(stderr, "DLSS: %s (%x)\n", #call, unsigned(r));                  \
      return false;                                                            \
    }                                                                          \
  } while (0)

namespace {
constexpr VkImageSubresourceRange range{VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
// NVX device creation can crash in the driver when CUDA masks the GL adapter.
// Resolve the driver at runtime so the binary can also run without NVIDIA.
bool cudaVisible(const GLubyte *uuid) {
  auto lib = dlopen("libcuda.so.1", RTLD_NOW | RTLD_LOCAL);
  if (!lib)
    return false;
  auto init = reinterpret_cast<int (*)(unsigned)>(dlsym(lib, "cuInit"));
  auto count = reinterpret_cast<int (*)(int *)>(dlsym(lib, "cuDeviceGetCount"));
  auto device =
      reinterpret_cast<int (*)(int *, int)>(dlsym(lib, "cuDeviceGet"));
  struct Uuid {
    char bytes[16];
  };
  auto id =
      reinterpret_cast<int (*)(Uuid *, int)>(dlsym(lib, "cuDeviceGetUuid"));
  int n = 0;
  bool visible = false;
  if (init && count && device && id && !init(0) && !count(&n)) {
    for (int i = 0; i < n && !visible; i++) {
      Uuid value{};
      int dev;
      visible = !device(&dev, i) && !id(&value, dev) &&
                !memcmp(value.bytes, uuid, sizeof value.bytes);
    }
  }
  dlclose(lib);
  return visible;
}

struct Image {
  VkImage image{};
  VkDeviceMemory memory{};
  VkImageView view{};
  GLuint texture{};
  NVSDK_NGX_Resource_VK resource{};
};
struct Dlss {
  VkInstance instance{};
  VkPhysicalDevice gpu{};
  VkDevice device{};
  VkQueue queue{};
  unsigned family = 0;
  VkCommandPool pool{};
  VkCommandBuffer cmd{};
  NVSDK_NGX_Parameter *params{};
  NVSDK_NGX_Handle *feature{};
  bool initialized = false;
  unsigned w, h, W, H;
  Image images[4]{};
  GLuint fbo[2]{}, vao{};
  VkSemaphore sem[2]{};
  GLuint sync[2]{};

  ~Dlss() {
    if (fbo[0])
      glFinish();
    if (device)
      vkDeviceWaitIdle(device);
    if (feature)
      NVSDK_NGX_VULKAN_ReleaseFeature(feature);
    if (params)
      NVSDK_NGX_VULKAN_DestroyParameters(params);
    if (initialized)
      NVSDK_NGX_VULKAN_Shutdown1(device);
    glDeleteFramebuffers(2, fbo);
    glDeleteVertexArrays(1, &vao);
    for (int i = 0; i < 2; i++) {
      if (sync[i])
        glDeleteSemaphoresEXT(1, &sync[i]);
      if (sem[i])
        vkDestroySemaphore(device, sem[i], nullptr);
    }
    for (auto &im : images) {
      glDeleteTextures(1, &im.texture);
      if (im.view)
        vkDestroyImageView(device, im.view, nullptr);
      if (im.image)
        vkDestroyImage(device, im.image, nullptr);
      if (im.memory)
        vkFreeMemory(device, im.memory, nullptr);
    }
    if (pool)
      vkDestroyCommandPool(device, pool, nullptr);
    if (device)
      vkDestroyDevice(device, nullptr);
    if (instance)
      vkDestroyInstance(instance, nullptr);
  }

  bool image(int i, VkFormat fmt, GLenum format) {
    auto &im = images[i];
    unsigned x = i == 3 ? W : w, y = i == 3 ? H : h;
    VkExternalMemoryImageCreateInfo ext{
        VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO};
    ext.handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT;
    VkImageCreateInfo info{VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, &ext};
    info.imageType = VK_IMAGE_TYPE_2D;
    info.format = fmt;
    info.extent = {x, y, 1};
    info.mipLevels = info.arrayLayers = 1;
    info.samples = VK_SAMPLE_COUNT_1_BIT;
    info.usage = VK_IMAGE_USAGE_STORAGE_BIT | VK_IMAGE_USAGE_SAMPLED_BIT |
                 VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT;
    VK(vkCreateImage(device, &info, nullptr, &im.image));
    VkMemoryRequirements req;
    vkGetImageMemoryRequirements(device, im.image, &req);
    VkPhysicalDeviceMemoryProperties props;
    vkGetPhysicalDeviceMemoryProperties(gpu, &props);
    VkMemoryDedicatedAllocateInfo dedicated{
        VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, nullptr, im.image};
    VkExportMemoryAllocateInfo exportInfo{
        VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO, &dedicated,
        ext.handleTypes};
    VkMemoryAllocateInfo alloc{VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,
                               &exportInfo, req.size};
    while (alloc.memoryTypeIndex < props.memoryTypeCount &&
           (!(req.memoryTypeBits & (1u << alloc.memoryTypeIndex)) ||
            !(props.memoryTypes[alloc.memoryTypeIndex].propertyFlags &
              VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)))
      ++alloc.memoryTypeIndex;
    if (alloc.memoryTypeIndex == props.memoryTypeCount)
      return false;
    VK(vkAllocateMemory(device, &alloc, nullptr, &im.memory));
    VK(vkBindImageMemory(device, im.image, im.memory, 0));
    VkImageViewCreateInfo vi{VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO};
    vi.image = im.image;
    vi.viewType = VK_IMAGE_VIEW_TYPE_2D;
    vi.format = fmt;
    vi.subresourceRange = range;
    VK(vkCreateImageView(device, &vi, nullptr, &im.view));
    im.resource = NVSDK_NGX_Create_ImageView_Resource_VK(
        im.view, im.image, range, fmt, x, y, i == 3);
    auto get =
        (PFN_vkGetMemoryFdKHR)vkGetDeviceProcAddr(device, "vkGetMemoryFdKHR");
    if (!get)
      return false;
    VkMemoryGetFdInfoKHR fdInfo{VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR,
                                nullptr, im.memory,
                                VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT};
    int fd;
    VK(get(device, &fdInfo, &fd));
    GLuint mem;
    glCreateMemoryObjectsEXT(1, &mem);
    GLint yes = GL_TRUE;
    glMemoryObjectParameterivEXT(mem, GL_DEDICATED_MEMORY_OBJECT_EXT, &yes);
    glImportMemoryFdEXT(mem, req.size, GL_HANDLE_TYPE_OPAQUE_FD_EXT, fd);
    glCreateTextures(GL_TEXTURE_2D, 1, &im.texture);
    glTextureStorageMem2DEXT(im.texture, 1, format, x, y, mem, 0);
    glDeleteMemoryObjectsEXT(1, &mem);
    glNamedFramebufferTexture(
        fbo[i == 3], GL_COLOR_ATTACHMENT0 + (i == 3 ? 0 : i), im.texture, 0);
    return glGetError() == GL_NO_ERROR;
  }

  // The GL semaphore operations release/acquire the same four images in
  // GENERAL.
  void transfer(bool acquire) {
    VkImageMemoryBarrier barriers[4]{};
    for (unsigned i = 0; i < 4; ++i) {
      auto &b = barriers[i];
      b.sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER;
      b.image = images[i].image;
      b.subresourceRange = range;
      auto access =
          i == 3 ? VK_ACCESS_SHADER_WRITE_BIT : VK_ACCESS_SHADER_READ_BIT;
      auto layout = i == 3 ? VK_IMAGE_LAYOUT_GENERAL
                           : VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
      b.srcAccessMask = acquire ? 0 : access;
      b.dstAccessMask = acquire ? access : 0;
      b.oldLayout = acquire ? VK_IMAGE_LAYOUT_GENERAL : layout;
      b.newLayout = acquire ? layout : VK_IMAGE_LAYOUT_GENERAL;
      b.srcQueueFamilyIndex = acquire ? VK_QUEUE_FAMILY_EXTERNAL : family;
      b.dstQueueFamilyIndex = acquire ? family : VK_QUEUE_FAMILY_EXTERNAL;
    }
    vkCmdPipelineBarrier(cmd, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                         VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 0, nullptr, 0,
                         nullptr, 4, barriers);
  }

  bool init() {
    auto folder = std::filesystem::read_symlink("/proc/self/exe").parent_path();
    if (!std::filesystem::is_regular_file(folder / "libnvidia-ngx-dlss.so"))
      return false;
    VkApplicationInfo app{VK_STRUCTURE_TYPE_APPLICATION_INFO,
                          nullptr,
                          "Sortie",
                          1,
                          "Sortie",
                          1,
                          VK_API_VERSION_1_2};
    VkInstanceCreateInfo ci{VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, nullptr, 0,
                            &app};
    VK(vkCreateInstance(&ci, nullptr, &instance));
    unsigned n = 0;
    VK(vkEnumeratePhysicalDevices(instance, &n, nullptr));
    std::vector<VkPhysicalDevice> devices(n);
    VK(vkEnumeratePhysicalDevices(instance, &n, devices.data()));
    GLubyte uuid[VK_UUID_SIZE]{};
    glGetUnsignedBytei_vEXT(GL_DEVICE_UUID_EXT, 0, uuid);
    for (auto d : devices) {
      VkPhysicalDeviceIDProperties id{
          VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES};
      VkPhysicalDeviceProperties2 prop{
          VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2, &id};
      vkGetPhysicalDeviceProperties2(d, &prop);
      if (prop.properties.vendorID == 0x10de &&
          !memcmp(id.deviceUUID, uuid, sizeof uuid))
        gpu = d;
    }
    if (!gpu || !cudaVisible(uuid))
      return false;
    vkGetPhysicalDeviceQueueFamilyProperties(gpu, &n, nullptr);
    std::vector<VkQueueFamilyProperties> queues(n);
    vkGetPhysicalDeviceQueueFamilyProperties(gpu, &n, queues.data());
    while (family < n && !(queues[family].queueFlags & VK_QUEUE_COMPUTE_BIT))
      ++family;
    if (family == n)
      return false;
    float priority = 1;
    VkDeviceQueueCreateInfo q{VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,
                              nullptr,
                              0,
                              family,
                              1,
                              &priority};
    const char *exts[] = {"VK_KHR_external_memory_fd",
                          "VK_KHR_external_semaphore_fd",
                          "VK_KHR_push_descriptor", "VK_NVX_binary_import",
                          "VK_NVX_image_view_handle"};
    VkDeviceCreateInfo dc{VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO};
    dc.queueCreateInfoCount = 1;
    dc.pQueueCreateInfos = &q;
    dc.enabledExtensionCount = std::size(exts);
    dc.ppEnabledExtensionNames = exts;
    VK(vkCreateDevice(gpu, &dc, nullptr, &device));
    vkGetDeviceQueue(device, family, 0, &queue);
    VkCommandPoolCreateInfo pc{
        VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, nullptr,
        VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, family};
    VK(vkCreateCommandPool(device, &pc, nullptr, &pool));
    VkCommandBufferAllocateInfo ac{
        VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, nullptr, pool,
        VK_COMMAND_BUFFER_LEVEL_PRIMARY, 1};
    VK(vkAllocateCommandBuffers(device, &ac, &cmd));
    auto path = folder.wstring();
    NGX(NVSDK_NGX_VULKAN_Init_with_ProjectID(
        "2674910f-96bf-4b25-8523-8e17b807f6f8", NVSDK_NGX_ENGINE_TYPE_CUSTOM,
        "1.0", path.c_str(), instance, gpu, device, vkGetInstanceProcAddr,
        vkGetDeviceProcAddr));
    initialized = true;
    NGX(NVSDK_NGX_VULKAN_GetCapabilityParameters(&params));
    int available = 0;
    NGX(params->Get(NVSDK_NGX_Parameter_SuperSampling_Available, &available));
    if (!available) {
      fprintf(stderr, "DLSS Super Resolution unavailable\n");
      return false;
    }
    glCreateFramebuffers(2, fbo);
    glGenVertexArrays(1, &vao);
    if (!image(0, VK_FORMAT_R16G16B16A16_SFLOAT, GL_RGBA16F) ||
        !image(1, VK_FORMAT_R32_SFLOAT, GL_R32F) ||
        !image(2, VK_FORMAT_R16G16_SFLOAT, GL_RG16F) ||
        !image(3, VK_FORMAT_R16G16B16A16_SFLOAT, GL_RGBA16F))
      return false;
    GLenum outputs[] = {GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT1,
                        GL_COLOR_ATTACHMENT2};
    glNamedFramebufferDrawBuffers(fbo[0], 3, outputs);
    for (auto f : fbo)
      if (glCheckNamedFramebufferStatus(f, GL_FRAMEBUFFER) !=
          GL_FRAMEBUFFER_COMPLETE)
        return false;
    auto get = (PFN_vkGetSemaphoreFdKHR)vkGetDeviceProcAddr(
        device, "vkGetSemaphoreFdKHR");
    if (!get)
      return false;
    glGenSemaphoresEXT(2, sync);
    for (int i = 0; i < 2; i++) {
      VkExportSemaphoreCreateInfo ex{
          VK_STRUCTURE_TYPE_EXPORT_SEMAPHORE_CREATE_INFO, nullptr,
          VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_OPAQUE_FD_BIT};
      VkSemaphoreCreateInfo sc{VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO, &ex};
      VK(vkCreateSemaphore(device, &sc, nullptr, &sem[i]));
      VkSemaphoreGetFdInfoKHR fdInfo{
          VK_STRUCTURE_TYPE_SEMAPHORE_GET_FD_INFO_KHR, nullptr, sem[i],
          VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_OPAQUE_FD_BIT};
      int fd;
      VK(get(device, &fdInfo, &fd));
      glImportSemaphoreFdEXT(sync[i], GL_HANDLE_TYPE_OPAQUE_FD_EXT, fd);
    }
    if (glGetError() != GL_NO_ERROR)
      return false;
    VkCommandBufferBeginInfo begin{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
    VK(vkBeginCommandBuffer(cmd, &begin));
    NVSDK_NGX_DLSS_Create_Params create{};
    create.Feature = {w, h, W, H, NVSDK_NGX_PerfQuality_Value_MaxQuality};
    create.InFeatureCreateFlags = NVSDK_NGX_DLSS_Feature_Flags_MVLowRes |
                                  NVSDK_NGX_DLSS_Feature_Flags_AutoExposure;
    NGX(NGX_VULKAN_CREATE_DLSS_EXT1(device, cmd, 1, 1, &feature, params,
                                    &create));
    VK(vkEndCommandBuffer(cmd));
    VkSubmitInfo submit{VK_STRUCTURE_TYPE_SUBMIT_INFO};
    submit.commandBufferCount = 1;
    submit.pCommandBuffers = &cmd;
    VK(vkQueueSubmit(queue, 1, &submit, VK_NULL_HANDLE));
    VK(vkQueueWaitIdle(queue));
    return true;
  }
};
} // namespace
extern "C" void *sortie_dlss_create(unsigned w, unsigned h, unsigned W,
                                    unsigned H) noexcept {
  try {
    auto d = std::make_unique<Dlss>();
    d->w = w;
    d->h = h;
    d->W = W;
    d->H = H;
    if (d->init())
      return d.release();
  } catch (...) {
  }
  return nullptr;
}
extern "C" void sortie_dlss_destroy(Dlss *d) { delete d; }

// The caller binds a full-screen program that writes colour, depth and
// velocity. The GL draw framebuffer is the destination for the reconstructed
// image.
extern "C" bool sortie_dlss_eval(Dlss *d, float x, float y, bool reset) {
  auto &im = d->images;
  GLuint textures[] = {im[0].texture, im[1].texture, im[2].texture,
                       im[3].texture};
  GLenum layouts[] = {GL_LAYOUT_GENERAL_EXT, GL_LAYOUT_GENERAL_EXT,
                      GL_LAYOUT_GENERAL_EXT, GL_LAYOUT_GENERAL_EXT};
  GLint output, vao;
  glGetIntegerv(GL_DRAW_FRAMEBUFFER_BINDING, &output);
  glGetIntegerv(GL_VERTEX_ARRAY_BINDING, &vao);
  glBindFramebuffer(GL_DRAW_FRAMEBUFFER, d->fbo[0]);
  glBindVertexArray(d->vao);
  glDrawArrays(GL_TRIANGLES, 0, 3);
  glBindVertexArray(vao);
  glBindFramebuffer(GL_DRAW_FRAMEBUFFER, output);
  if (glGetError() != GL_NO_ERROR)
    return false;

  VK(vkQueueWaitIdle(d->queue));
  VkCommandBufferBeginInfo begin{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
  VK(vkBeginCommandBuffer(d->cmd, &begin));
  NVSDK_NGX_VK_DLSS_Eval_Params eval{};
  eval.Feature.pInColor = &im[0].resource;
  eval.Feature.pInOutput = &im[3].resource;
  eval.pInDepth = &im[1].resource;
  eval.pInMotionVectors = &im[2].resource;
  eval.InRenderSubrectDimensions = {d->w, d->h};
  eval.InJitterOffsetX = x;
  eval.InJitterOffsetY = y;
  eval.InReset = reset;
  eval.InPreExposure = 1;
  d->transfer(true);
  NGX(NGX_VULKAN_EVALUATE_DLSS_EXT(d->cmd, d->feature, d->params, &eval));
  d->transfer(false);
  VK(vkEndCommandBuffer(d->cmd));
  glSignalSemaphoreEXT(d->sync[0], 0, nullptr, 4, textures, layouts);
  glFlush();
  if (glGetError() != GL_NO_ERROR)
    return false;
  VkPipelineStageFlags stage = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
  VkSubmitInfo submit{VK_STRUCTURE_TYPE_SUBMIT_INFO,
                      nullptr,
                      1,
                      d->sem,
                      &stage,
                      1,
                      &d->cmd,
                      1,
                      d->sem + 1};
  VK(vkQueueSubmit(d->queue, 1, &submit, VK_NULL_HANDLE));
  glWaitSemaphoreEXT(d->sync[1], 0, nullptr, 4, textures, layouts);
  glBlitNamedFramebuffer(d->fbo[1], output, 0, 0, d->W, d->H, 0, 0, d->W, d->H,
                         GL_COLOR_BUFFER_BIT, GL_NEAREST);
  return glGetError() == GL_NO_ERROR;
}
