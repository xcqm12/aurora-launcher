#!/usr/bin/env bash
# 为 bionic 交叉编译 `libaurora_vk_surface.so`：一颗只挡两个查询的 Vulkan 垫片。
#
# 为什么要它（test20 真机现场，`dumpsys SurfaceFlinger --layers`）：
#   Layer [...] SurfaceView[com.aurora.launcher/...SdlMinecraftActivity](BLAST)
#     geomBufferSize=[0 0 1200 2608] geomContentCrop=[0 0 2608 1200]
#     geomLayerTransform (ROT_0) (SCALE)  toDisplayTransform={ scale x=2.1733 y=0.4601 }
#   2.1733 = 2608/1200，0.4601 = 1200/2608 —— 缓冲是**竖屏形状**的 1200×2608，却被按
#   横屏的 2608×1200 各向异性铺满，且层变换里只有缩放没有旋转。所以画面既歪又拉变形。
#
# 病根在 MC 26.4 的 Vulkan 后端：它把 `vkGetPhysicalDeviceSurfaceCapabilitiesKHR` 报的
# `currentExtent`/`currentTransform` 原样拿去建 swapchain，而这条代码路径是从桌面抄来的。
# 安卓的竖直面板在横屏 Activity 下报的是「预旋转空间」的尺寸（竖屏形状）加一个 90°/270° 的
# `currentTransform`，意思是「你自己先把内容转 90° 再画」。桌面 GL 应用不需要这一步，MC 26.4
# 也根本没有这一步（`javap` 里看不到 preTransform 的任何分支），于是它建出一整套竖屏图片，
# 画完交给合成器整幅旋转再拉伸。test19 竖屏时 `currentTransform` 是 IDENTITY、尺寸与面板
# 一致，所以看起来是对的 —— 横屏必然歪，跟转屏时机无关。
#
# 垫片的做法：让这块安卓的 Surface 在 MC 眼里长得跟桌面窗口一样 —— 驱动报 90°/270° 时，
# 把 currentExtent/min/maxImageExtent 三对宽高交换、`currentTransform` 改成 IDENTITY、
# `supportedTransforms` 只留 IDENTITY。MC 于是建出横屏形状的 swapchain，把面板旋转留给
# SurfaceFlinger，这跟所有原生安卓 Vulkan 游戏的形状一样。原始值一律打 logcat，
# 所以「驱动到底报了什么」这件事在这一轮里既是假设也是证据。
#
# 挂钩的位置只有两个：`vkGetInstanceProcAddr` 与 `vkGetDeviceProcAddr`（LWJGL 的
# `org.lwjgl.vulkan` 绑定的每条实例级/设备级函数都从这两处取地址），另外把「还没有
# VkInstance 时就拿不到的那几颗」按名字转发出去，因为 LWJGL 的 `VK` 类是直接 dlsym 它们的。
# 其余调用一律原样转给真 loader，性能与行为都不变；只在 transform 真的是旋转时才动数据。
#
# 怎么被加载：属性 `org.lwjgl.vulkan.libname=libaurora_vk_surface.so`（见 `launch.rs`），
# 按 soname 走本进程命名空间的搜索路径 —— 这条在真机上已被 `libSDL3.so` 验过：随 APK 装在
# nativeLibraryDir 的库，soname dlopen 命中的就是 `System.loadLibrary` 已经装上的那一份。
# `SdlMinecraftActivity` 还会在建页面前先 `System.loadLibrary` 一次，保证 dlopen 必然命中。
#
# 许可：这份 C 是本仓库自己写的（MIT），没有抄上游任何实现；对 Vulkan 结构的字段顺序是按
# 规范声明、再用 `_Static_assert` 把偏移钉死的，偏移错了就编不过。
#
# 用法：
#   NDK=/path/to/ndk bash scripts/vk-surface-pack.sh [输出目录]
# 环境变量：
#   NDK       NDK 根目录（需含 toolchains/llvm/prebuilt/<host>/bin/clang）
#   OUT_DIR   产物目录，默认 /c/aurora-android/lwandroid（与 flite-stub-pack.sh 同一处）
# 退出码非 0 表示自检没过（导出面不足 / 混进 glibc soname / 有未解析符号），别拿产物装机。
set -euo pipefail

OUT="${1:-${OUT_DIR:-/c/aurora-android/lwandroid}}"
NDK="${NDK:?需要设 NDK=NDK 根目录}"
BIN="$NDK/toolchains/llvm/prebuilt/windows-x86_64/bin"
CC="$BIN/clang.exe"
RE="$BIN/llvm-readelf.exe"
[ -x "$CC" ] || { echo "FAIL 找不到 NDK clang：$CC"; exit 2; }
mkdir -p "$OUT"

SRC=$(mktemp -d)
trap 'rm -rf "$SRC"' EXIT

cat > "$SRC/vk_surface_shim.c" <<'CS'
/* 只挡 vkGetPhysicalDeviceSurfaceCapabilities{,2}KHR 的 Vulkan 垫片，理由见外层脚本注释。
 * 不链 libvulkan（运行期 dlopen），所以这颗库对任何 Vulkan 头文件都没有依赖。 */
#include <dlfcn.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include <android/log.h>

#define TAG "aurora-vksurf"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, TAG, __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, TAG, __VA_ARGS__)

typedef uint32_t VkResult;
/* 可派发句柄是指针、非可派发句柄在 LP64 上是 uint64_t 而在 LP32 上是 uint32_t —— 两者都等于
 * 指针宽度，所以按位宽分支。写死 uint64_t 的话 armv7 上每个参数的字节序全错位。 */
#if defined(__LP64__) || defined(_WIN64)
typedef uint64_t VkHandle;
#else
typedef uint32_t VkHandle;
#endif

typedef struct {
    uint32_t width;
    uint32_t height;
} VkExtent2D;

/* VkSurfaceCapabilitiesKHR */
typedef struct {
    uint32_t   minImageCount;                          /* 0  */
    uint32_t   maxImageCount;                          /* 4  */
    VkExtent2D currentExtent;                          /* 8  */
    VkExtent2D minImageExtent;                         /* 16 */
    VkExtent2D maxImageExtent;                         /* 24 */
    uint32_t   maxImageArrayLayers;                    /* 32 */
    uint32_t   supportedTransforms;                    /* 36 */
    uint32_t   currentTransform;                       /* 40 */
    uint32_t   supportedCompositeAlpha;                /* 44 */
    uint32_t   supportedUsageFlags;                    /* 48 */
} SurfaceCaps;                                         /* 全 4 字节成员，总长 52 */

_Static_assert(offsetof(SurfaceCaps, minImageCount) == 0, "minImageCount");
_Static_assert(offsetof(SurfaceCaps, maxImageCount) == 4, "maxImageCount");
_Static_assert(offsetof(SurfaceCaps, currentExtent) == 8, "currentExtent");
_Static_assert(offsetof(SurfaceCaps, minImageExtent) == 16, "minImageExtent");
_Static_assert(offsetof(SurfaceCaps, maxImageExtent) == 24, "maxImageExtent");
_Static_assert(offsetof(SurfaceCaps, maxImageArrayLayers) == 32, "maxImageArrayLayers");
_Static_assert(offsetof(SurfaceCaps, supportedTransforms) == 36, "supportedTransforms");
_Static_assert(offsetof(SurfaceCaps, currentTransform) == 40, "currentTransform");
_Static_assert(offsetof(SurfaceCaps, supportedCompositeAlpha) == 44, "supportedCompositeAlpha");
_Static_assert(offsetof(SurfaceCaps, supportedUsageFlags) == 48, "supportedUsageFlags");
_Static_assert(sizeof(SurfaceCaps) == 52, "sizeof(SurfaceCaps)");

/* VkSurfaceCapabilities2KHR = { sType, pNext, surfaceCapabilities } */
typedef struct {
    uint32_t    sType;
    const void *pNext;
    SurfaceCaps surfaceCapabilities;
} SurfaceCaps2;

_Static_assert(offsetof(SurfaceCaps2, sType) == 0, "sType");
/* pNext 前面有没有填充取决于指针对齐：LP64 空 4 字节、LP32 不空。所以钉「紧随 sType/pNext」
 * 这条不变量，而不是钉死 8/16 这种只在某一边成立的数。 */
_Static_assert(offsetof(SurfaceCaps2, pNext) == (sizeof(void *) == 8 ? 8 : 4), "pNext2");
_Static_assert(offsetof(SurfaceCaps2, surfaceCapabilities) ==
                   offsetof(SurfaceCaps2, pNext) + sizeof(void *), "caps2");

/* VkSurfaceTransformFlagBitsKHR */
#define XFORM_IDENTITY    1u
#define XFORM_ROTATE_90   2u
#define XFORM_ROTATE_180  4u
#define XFORM_ROTATE_270  8u
#define VK_SUCCESS        0u
#define VK_API_VERSION_1_0 (((uint32_t)1u << 22) | 0u)

typedef VkResult (*PFN_get_caps)(VkHandle physicalDevice, VkHandle surface, SurfaceCaps *out);
typedef VkResult (*PFN_get_caps2)(VkHandle physicalDevice, const void *info, SurfaceCaps2 *out);
typedef void *(*PFN_proc_addr_by_name)(VkHandle handle, const char *name);
typedef VkResult (*PFN_create_instance)(const void *info, const void *alloc, VkHandle *out);
typedef void (*PFN_destroy_instance)(VkHandle instance, const void *alloc);
typedef VkResult (*PFN_enum_ext)(const char *layer, uint32_t *count, void *props);
typedef VkResult (*PFN_enum_layers)(uint32_t *count, void *props);
typedef VkResult (*PFN_enum_api_version)(uint32_t *version);

/* VK_ERROR_INITIALIZATION_FAILED */
#define VK_ERR_INIT_FAILED ((VkResult)(int32_t)-3)

static void *g_vk;                              /* 真 libvulkan.so 的句柄，绝不 dlsym 自己 */
static PFN_proc_addr_by_name g_real_gipa;
static PFN_proc_addr_by_name g_real_gdpa;
static PFN_get_caps g_real_caps;
static PFN_get_caps2 g_real_caps2;
static VkHandle g_instance;                     /* 记下来给 gdpa 兜底用（MC 只有一个 VkInstance） */

void *vkGetInstanceProcAddr(VkHandle instance, const char *name);
void *vkGetDeviceProcAddr(VkHandle device, const char *name);
VkResult vkGetPhysicalDeviceSurfaceCapabilitiesKHR(VkHandle physicalDevice, VkHandle surface,
                                                   SurfaceCaps *out);
VkResult vkGetPhysicalDeviceSurfaceCapabilities2KHR(VkHandle physicalDevice, const void *info,
                                                    SurfaceCaps2 *out);

/* 只在真 loader 的句柄范围里取符号：它自己定义了全部 vk* 符号，所以取回来的一定是它那份，
 * 不会被我们导出的同名符号绕回来自调用（dlsym(RTLD_DEFAULT, …) 才会踩到我们自己）。 */
static void ensure_real(void) {
    if (g_vk) { return; }
    static const char *const kCandidates[] = {
        "libvulkan.so.1", "libvulkan.so", "/system/lib64/libvulkan.so"
    };
    for (size_t i = 0; i < sizeof(kCandidates) / sizeof(kCandidates[0]); i++) {
        g_vk = dlopen(kCandidates[i], RTLD_NOW | RTLD_LOCAL);
        if (g_vk) {
            LOGI("真 loader = %s", kCandidates[i]);
            break;
        }
    }
    if (!g_vk) {
        LOGE("dlopen libvulkan 失败：%s", dlerror());
        return;
    }
    /* RTLD_LOCAL：真 loader 不进全局符号表，本进程里除了我们没人能看见它那份 vk* 定义。 */
    g_real_gipa = (PFN_proc_addr_by_name)dlsym(g_vk, "vkGetInstanceProcAddr");
    g_real_gdpa = (PFN_proc_addr_by_name)dlsym(g_vk, "vkGetDeviceProcAddr");
    g_real_caps = (PFN_get_caps)dlsym(g_vk, "vkGetPhysicalDeviceSurfaceCapabilitiesKHR");
    g_real_caps2 = (PFN_get_caps2)dlsym(g_vk, "vkGetPhysicalDeviceSurfaceCapabilities2KHR");
    if (!g_real_gipa) {
        LOGE("真 loader 里没有 vkGetInstanceProcAddr");
    }
}

static void *true_sym(const char *name) {
    ensure_real();
    if (!g_vk) { return NULL; }
    return dlsym(g_vk, name);
}

/* 把「预旋转空间」的竖屏形状改成「窗口逻辑空间」的横屏形状。返回 1 表示改过。 */
static int flatten(SurfaceCaps *caps, const char *via) {
    const uint32_t t = caps->currentTransform;
    LOGI("%s 原始：currentExtent=%ux%u min=%ux%u max=%ux%u supportedTransforms=0x%x currentTransform=0x%x",
         via, caps->currentExtent.width, caps->currentExtent.height,
         caps->minImageExtent.width, caps->minImageExtent.height,
         caps->maxImageExtent.width, caps->maxImageExtent.height,
         caps->supportedTransforms, caps->currentTransform);
    if (t != XFORM_ROTATE_90 && t != XFORM_ROTATE_270) {
        /* IDENTITY / 纯 180 / 驱动报了别的值：都不动。180 在这台机器上到不了
         * （方向已被 SdlMinecraftActivity 钉成单一 landscape），真要出现就照原样交回去。 */
        LOGI("%s 不需要改写（currentTransform 不是 90°/270°）", via);
        return 0;
    }
    const uint32_t w0 = caps->currentExtent.width, h0 = caps->currentExtent.height;
    caps->currentExtent.width = h0;
    caps->currentExtent.height = w0;
    uint32_t w = caps->minImageExtent.width;
    caps->minImageExtent.width = caps->minImageExtent.height;
    caps->minImageExtent.height = w;
    w = caps->maxImageExtent.width;
    caps->maxImageExtent.width = caps->maxImageExtent.height;
    caps->maxImageExtent.height = w;
    caps->currentTransform = XFORM_IDENTITY;
    caps->supportedTransforms = XFORM_IDENTITY;
    LOGI("%s 已改写：currentExtent=%ux%u min=%ux%u max=%ux%u supportedTransforms=0x%x currentTransform=0x%x",
         via, caps->currentExtent.width, caps->currentExtent.height,
         caps->minImageExtent.width, caps->minImageExtent.height,
         caps->maxImageExtent.width, caps->maxImageExtent.height,
         caps->supportedTransforms, caps->currentTransform);
    return 1;
}

VkResult vkGetPhysicalDeviceSurfaceCapabilitiesKHR(VkHandle physicalDevice, VkHandle surface,
                                                   SurfaceCaps *out) {
    ensure_real();
    if (!g_real_caps) {
        LOGE("真 loader 里没有 vkGetPhysicalDeviceSurfaceCapabilitiesKHR");
        return VK_ERR_INIT_FAILED;
    }
    const VkResult r = g_real_caps(physicalDevice, surface, out);
    if (r == VK_SUCCESS) { flatten(out, "KHR"); }
    return r;
}

VkResult vkGetPhysicalDeviceSurfaceCapabilities2KHR(VkHandle physicalDevice, const void *info,
                                                    SurfaceCaps2 *out) {
    ensure_real();
    if (!g_real_caps2) { return VK_ERR_INIT_FAILED; }
    const VkResult r = g_real_caps2(physicalDevice, info, out);
    if (r == VK_SUCCESS) { flatten(&out->surfaceCapabilities, "KHR2"); }
    return r;
}

static void *dispatch(VkHandle handle, const char *name, int is_device) {
    if (!name) { return NULL; }
    /* 这两颗是垫片的全部拦截面，先于任何真调用返回，所以两条取地址路径
     * （实例级 gipa、设备级 gdpa）都会命中我们这份。 */
    if (strcmp(name, "vkGetPhysicalDeviceSurfaceCapabilitiesKHR") == 0) {
        return (void *)vkGetPhysicalDeviceSurfaceCapabilitiesKHR;
    }
    if (strcmp(name, "vkGetPhysicalDeviceSurfaceCapabilities2KHR") == 0) {
        return (void *)vkGetPhysicalDeviceSurfaceCapabilities2KHR;
    }
    if (strcmp(name, "vkGetInstanceProcAddr") == 0) { return (void *)vkGetInstanceProcAddr; }
    if (strcmp(name, "vkGetDeviceProcAddr") == 0) { return (void *)vkGetDeviceProcAddr; }
    ensure_real();
    if (!g_real_gipa) { return NULL; }
    if (is_device && g_real_gdpa) {
        void *p = g_real_gdpa(handle, name);
        if (p) { return p; }
        /* gdpa 对实例级函数按规范可以返回 NULL；MC 的绑定偶尔走这条路，兜一层给它的 VkInstance，
         * 否则拿到空指针崩在调用点上，比这里报不出来难查得多。 */
        return g_real_gipa(g_instance, name);
    }
    return g_real_gipa(handle, name);
}

void *vkGetInstanceProcAddr(VkHandle instance, const char *name) {
    return dispatch(instance, name, 0);
}

void *vkGetDeviceProcAddr(VkHandle device, const char *name) {
    return dispatch(device, name, 1);
}

/* —— 下面这几颗 LWJGL 的 VK 类是在还没有 VkInstance 时直接 dlsym 的，必须在这儿就能看到 —— */

VkResult vkCreateInstance(const void *info, const void *alloc, VkHandle *out) {
    PFN_create_instance f = (PFN_create_instance)true_sym("vkCreateInstance");
    if (!f) { return VK_ERR_INIT_FAILED; }
    const VkResult r = f(info, alloc, out);
    if (r == VK_SUCCESS && out) { g_instance = *out; }
    return r;
}

void vkDestroyInstance(VkHandle instance, const void *alloc) {
    PFN_destroy_instance f = (PFN_destroy_instance)true_sym("vkDestroyInstance");
    if (f) { f(instance, alloc); }
}

VkResult vkEnumerateInstanceExtensionProperties(const char *layer, uint32_t *count, void *props) {
    PFN_enum_ext f = (PFN_enum_ext)true_sym("vkEnumerateInstanceExtensionProperties");
    return f ? f(layer, count, props) : VK_ERR_INIT_FAILED;
}

VkResult vkEnumerateInstanceLayerProperties(uint32_t *count, void *props) {
    PFN_enum_layers f = (PFN_enum_layers)true_sym("vkEnumerateInstanceLayerProperties");
    return f ? f(count, props) : VK_ERR_INIT_FAILED;
}

VkResult vkEnumerateInstanceVersion(uint32_t *version) {
    PFN_enum_api_version f = (PFN_enum_api_version)true_sym("vkEnumerateInstanceVersion");
    if (f) { return f(version); }
    /* 1.0 的驱动没有这颗；报 1.0 就是正确答案，别让 LWJGL 以为库缺符号。 */
    if (version) { *version = VK_API_VERSION_1_0; }
    return VK_SUCCESS;
}
CS

fail=0
for abi in arm64-v8a armeabi-v7a; do
  case "$abi" in
    arm64-v8a)   triple="aarch64-linux-android24" ;;
    armeabi-v7a) triple="armv7a-linux-androideabi24" ;;
  esac
  out="$OUT/libaurora_vk_surface-$abi.so"
  "$CC" "--target=$triple" -std=c11 -O2 -fPIC -Wall -Wextra -Werror -shared \
        -Wl,-soname,libaurora_vk_surface.so -o "$out" "$SRC/vk_surface_shim.c" -llog
  # 自检 1：导出面必须正好是这 9 颗 vk*（多出来的说明写歪了，缺的要命的是 LWJGL 直接 dlsym 的那几颗）。
  exp=$("$RE" --dyn-syms "$out" | awk '$7!="UND"{print $8}' | sed 's/@.*//' | grep -c '^vk' || true)
  # 自检 2：未解析符号要么带 bionic 的版本标签（`@LIBC` 那一族，NEEDED 里的 `libc.so`/`libdl.so`
  # 就提供它们），要么来自 NEEDED 里那些本来就不做符号版本化的库。`liblog.so` 就是后者：
  # `__android_log_print` 没有标签，但它的出处正在这颗库的 NEEDED 里，一样算有处解析。
  und=$("$RE" --dyn-syms "$out" | awk '$7=="UND"{print $8}' | grep -v '^$' | grep -v '^__android_log_' | grep -vc '@' || true)
  need=$("$RE" -d "$out" | awk '/NEEDED/ {print $NF}' | tr -d '[]' | tr '\n' ' ')
  glibc=$("$RE" -d "$out" | grep -cE 'NEEDED.*(libc\.so\.6|ld-linux|libpthread|librt\.so|libm\.so\.6)' || true)
  vkdep=$("$RE" -d "$out" | grep -c 'NEEDED.*libvulkan' || true)
  ok=1
  [ "${exp:-0}" -eq 9 ] || { echo "FAIL $abi 导出 vk* 符号 ${exp:-0} 个（应为 9）"; ok=0; }
  [ "${und:-0}" -eq 0 ] || { echo "FAIL $abi 有 $und 个未解析符号"; ok=0; }
  [ "${glibc:-0}" -eq 0 ] || { echo "FAIL $abi 混进 glibc 依赖"; ok=0; }
  # NEEDED 里出现 libvulkan 就是「编译期链上了系统 Vulkan」——那会让 dlopen 时机由 linker 决定，
  # 也让「真 loader 里到底有没有这颗符号」变得不可控。垫片必须只在运行期碰它。
  [ "${vkdep:-0}" -eq 0 ] || { echo "FAIL $abi 编译期就链了 libvulkan"; ok=0; }
  [ "$ok" = 1 ] || fail=1
  echo "$([ $ok = 1 ] && echo OK || echo FAIL)  libaurora_vk_surface-$abi：$(stat -c %s "$out") B，导出 vk* ${exp:-0} 颗，NEEDED=[${need:-无}]"
done

# 符号逐颗点名：拼错一个名字，LWJGL 报的是「库里没有这个函数」，比链接失败难查得多。
for abi in arm64-v8a armeabi-v7a; do
  for want in vkGetInstanceProcAddr vkGetDeviceProcAddr vkCreateInstance vkDestroyInstance \
              vkEnumerateInstanceExtensionProperties vkEnumerateInstanceLayerProperties \
              vkEnumerateInstanceVersion vkGetPhysicalDeviceSurfaceCapabilitiesKHR \
              vkGetPhysicalDeviceSurfaceCapabilities2KHR; do
    c=$("$RE" --dyn-syms "$OUT/libaurora_vk_surface-$abi.so" | awk '$7!="UND"{print $8}' | grep -c "^$want\$" || true)
    [ "${c:-0}" -ge 1 ] || { echo "FAIL libaurora_vk_surface-$abi.so 没导出 $want"; fail=1; }
  done
done
echo "符号点名：9 颗 × 2 ABI 已逐条核对"

echo "=== vk-surface 垫片自检结论：$([ $fail -eq 0 ] && echo 通过 || echo 未通过) ==="
exit $fail
