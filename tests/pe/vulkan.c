/* Vulkan über vulkan-1.dll: Fenster mit Swapchain, jedes Bild wird mit einer Farbe gefüllt.
 * Funktionen kommen wie bei den meisten Programmen nur über vkGetInstanceProcAddr. */
#define VK_USE_PLATFORM_WIN32_KHR
#define VK_NO_PROTOTYPES
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <vulkan/vulkan.h>

static void ende(const char *was, int r) {
    printf("fehler %s %d\n", was, r);
    fflush(stdout);
    exit(1);
}
#define OK(x) do { VkResult r_ = (x); if (r_ != VK_SUCCESS) ende(#x, r_); } while (0)

static PFN_vkGetInstanceProcAddr gipa;
static VkInstance inst;
#define F(n) PFN_##n n = (PFN_##n)gipa(inst, #n); if (!n) ende(#n, 0)

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_DESTROY) PostQuitMessage(0);
    if (m == WM_LBUTTONDOWN) {
        printf("klick %d %d\n", LOWORD(l), HIWORD(l));
        fflush(stdout);
    }
    return DefWindowProcA(h, m, w, l);
}

int main(int argc, char **argv) {
    HMODULE dll = LoadLibraryA("vulkan-1.dll");
    if (!dll) {
        printf("kein vulkan\n");
        return 0;
    }
    gipa = (PFN_vkGetInstanceProcAddr)(void *)GetProcAddress(dll, "vkGetInstanceProcAddr");
    PFN_vkEnumerateInstanceExtensionProperties enumExt =
        (PFN_vkEnumerateInstanceExtensionProperties)gipa(NULL, "vkEnumerateInstanceExtensionProperties");
    VkExtensionProperties ext[64];
    uint32_t n = 64;
    int win32 = 0, wayland = 0;
    if (enumExt(NULL, &n, ext) < 0) ende("erweiterungen", 0);
    for (uint32_t i = 0; i < n; i++) {
        win32 |= !strcmp(ext[i].extensionName, "VK_KHR_win32_surface");
        wayland |= !strcmp(ext[i].extensionName, "VK_KHR_wayland_surface");
    }
    printf("erweiterungen %d %d\n", win32, wayland);

    const char *names[] = {"VK_KHR_surface", "VK_KHR_win32_surface"};
    VkApplicationInfo app = {VK_STRUCTURE_TYPE_APPLICATION_INFO, NULL, "test", 1, NULL, 0, VK_API_VERSION_1_1};
    VkInstanceCreateInfo ici = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, NULL, 0, &app, 0, NULL, 2, names};
    PFN_vkCreateInstance createInstance = (PFN_vkCreateInstance)gipa(NULL, "vkCreateInstance");
    VkResult r = createInstance(&ici, NULL, &inst);
    if (r == VK_ERROR_INCOMPATIBLE_DRIVER) {
        printf("kein vulkan\n");
        return 0;
    }
    OK(r);
    F(vkEnumeratePhysicalDevices); F(vkGetPhysicalDeviceQueueFamilyProperties); F(vkCreateDevice);
    F(vkCreateWin32SurfaceKHR); F(vkGetPhysicalDeviceSurfaceSupportKHR);
    F(vkGetPhysicalDeviceSurfaceCapabilitiesKHR); F(vkGetPhysicalDeviceWin32PresentationSupportKHR);
    F(vkGetPhysicalDeviceSurfaceFormatsKHR); F(vkGetDeviceQueue); F(vkCreateSwapchainKHR);
    F(vkGetSwapchainImagesKHR); F(vkCreateCommandPool); F(vkAllocateCommandBuffers); F(vkBeginCommandBuffer);
    F(vkCmdPipelineBarrier); F(vkCmdClearColorImage); F(vkCmdSetLineWidth); F(vkEndCommandBuffer);
    F(vkCreateFence); F(vkWaitForFences); F(vkResetFences); F(vkAcquireNextImageKHR); F(vkQueueSubmit);
    F(vkQueuePresentKHR); F(vkDeviceWaitIdle); F(vkDestroySwapchainKHR); F(vkDestroySurfaceKHR);
    F(vkDestroyDevice); F(vkDestroyInstance); F(vkDestroyFence); F(vkDestroyCommandPool);

    WNDCLASSA wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = GetModuleHandleA(NULL);
    wc.lpszClassName = "vk";
    wc.hbrBackground = (HBRUSH)GetStockObject(WHITE_BRUSH);
    RegisterClassA(&wc);
    RECT rc = {0, 0, 320, 200};
    AdjustWindowRect(&rc, WS_OVERLAPPEDWINDOW, FALSE);
    HWND h = CreateWindowA("vk", "Nocta Vulkan Test", WS_OVERLAPPEDWINDOW, 50, 50, rc.right - rc.left, rc.bottom - rc.top,
                           NULL, NULL, wc.hInstance, NULL);

    n = 1;
    VkPhysicalDevice pd;
    if (vkEnumeratePhysicalDevices(inst, &n, &pd) < 0 || !n) ende("geraet", 0);
    /* Die Fläche entsteht wie bei vielen Programmen, bevor das Fenster sichtbar ist */
    VkSurfaceKHR surf;
    VkWin32SurfaceCreateInfoKHR sci = {VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR, NULL, 0, wc.hInstance, h};
    OK(vkCreateWin32SurfaceKHR(inst, &sci, NULL, &surf));
    VkBool32 sup = 0;
    OK(vkGetPhysicalDeviceSurfaceSupportKHR(pd, 0, surf, &sup));
    VkSurfaceCapabilitiesKHR caps;
    OK(vkGetPhysicalDeviceSurfaceCapabilitiesKHR(pd, surf, &caps));
    printf("flaeche %d %d %ux%u\n", (int)sup, (int)vkGetPhysicalDeviceWin32PresentationSupportKHR(pd, 0),
           caps.currentExtent.width, caps.currentExtent.height);

    float prio = 1;
    VkDeviceQueueCreateInfo qci = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, NULL, 0, 0, 1, &prio};
    const char *dext[] = {"VK_KHR_swapchain"};
    VkDeviceCreateInfo dci = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, NULL, 0, 1, &qci, 0, NULL, 1, dext, NULL};
    VkDevice dev;
    OK(vkCreateDevice(pd, &dci, NULL, &dev));
    VkQueue q;
    vkGetDeviceQueue(dev, 0, 0, &q);
    VkSurfaceFormatKHR fmt[32];
    n = 32;
    if (vkGetPhysicalDeviceSurfaceFormatsKHR(pd, surf, &n, fmt) < 0) ende("formate", 0);
    int fi = 0;
    for (uint32_t i = 0; i < n; i++)
        if (fmt[i].format == VK_FORMAT_B8G8R8A8_UNORM) fi = (int)i;
    VkSwapchainCreateInfoKHR sw = {VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR};
    sw.surface = surf;
    sw.minImageCount = caps.minImageCount;
    sw.imageFormat = fmt[fi].format;
    sw.imageColorSpace = fmt[fi].colorSpace;
    sw.imageExtent = caps.currentExtent;
    sw.imageArrayLayers = 1;
    sw.imageUsage = VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    sw.preTransform = caps.currentTransform;
    sw.compositeAlpha = VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR;
    sw.presentMode = VK_PRESENT_MODE_FIFO_KHR;
    sw.clipped = VK_TRUE;
    VkSwapchainKHR chain;
    OK(vkCreateSwapchainKHR(dev, &sw, NULL, &chain));
    VkImage img[16];
    n = 16;
    OK(vkGetSwapchainImagesKHR(dev, chain, &n, img));
    VkCommandPoolCreateInfo pci = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, NULL,
                                   VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT, 0};
    VkCommandPool pool;
    OK(vkCreateCommandPool(dev, &pci, NULL, &pool));
    VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, NULL, pool,
                                       VK_COMMAND_BUFFER_LEVEL_PRIMARY, 1};
    VkCommandBuffer cb;
    OK(vkAllocateCommandBuffers(dev, &cai, &cb));
    VkFenceCreateInfo fci = {VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
    VkFence fence;
    OK(vkCreateFence(dev, &fci, NULL, &fence));

    MSG m;
    int frames = 0, run = 1;
    while (run) {
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            if (m.message == WM_QUIT) run = 0;
            DispatchMessageA(&m);
        }
        if (!run) break;
        uint32_t i;
        r = vkAcquireNextImageKHR(dev, chain, UINT64_MAX, VK_NULL_HANDLE, fence, &i);
        if (r < 0) ende("acquire", r);
        OK(vkWaitForFences(dev, 1, &fence, VK_TRUE, UINT64_MAX));
        OK(vkResetFences(dev, 1, &fence));
        VkCommandBufferBeginInfo bi = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
        OK(vkBeginCommandBuffer(cb, &bi));
        VkImageSubresourceRange range = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
        VkImageMemoryBarrier b = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, NULL, 0, VK_ACCESS_TRANSFER_WRITE_BIT,
                                  VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                                  VK_QUEUE_FAMILY_IGNORED, VK_QUEUE_FAMILY_IGNORED, img[i], range};
        vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, NULL, 0, NULL, 1, &b);
        VkClearColorValue c = {{1.0f, 0.0f, 1.0f, 1.0f}};
        vkCmdClearColorImage(cb, img[i], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, &c, 1, &range);
        vkCmdSetLineWidth(cb, 1.0f);
        b.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
        b.dstAccessMask = 0;
        b.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
        b.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
        vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0, NULL, 0, NULL, 1, &b);
        OK(vkEndCommandBuffer(cb));
        VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO};
        si.commandBufferCount = 1;
        si.pCommandBuffers = &cb;
        OK(vkQueueSubmit(q, 1, &si, fence));
        OK(vkWaitForFences(dev, 1, &fence, VK_TRUE, UINT64_MAX));
        OK(vkResetFences(dev, 1, &fence));
        VkPresentInfoKHR pi = {VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, NULL, 0, NULL, 1, &chain, &i, NULL};
        r = vkQueuePresentKHR(q, &pi);
        if (r < 0) ende("present", r);
        if (++frames == 1) ShowWindow(h, SW_SHOW);
        if (frames == 5) {
            printf("bilder 5\n");
            fflush(stdout);
        }
    }
    OK(vkDeviceWaitIdle(dev));
    vkDestroyFence(dev, fence, NULL);
    vkDestroyCommandPool(dev, pool, NULL);
    vkDestroySwapchainKHR(dev, chain, NULL);
    vkDestroySurfaceKHR(inst, surf, NULL);
    vkDestroyDevice(dev, NULL);
    vkDestroyInstance(inst, NULL);
    printf("ende\n");
    return 0;
}
