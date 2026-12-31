#!/usr/bin/env bash
# 为 bionic 交叉编译 LWJGL 3.4.3 的 vma 模块，产出 `liblwjgl_vma.so`（arm64-v8a / armeabi-v7a）。
#
# 为什么要有这一颗：MC 26.4.1 的 `NativeLibrariesBootstrap.loadLibraries()` 在
# `net.minecraft.client.main.Main.main(Main.java:141)` 里就把原生层一次点齐，顺序是
#   jna → LWJGL system → tryLoadingVulkan()（唯一自带 catch(Throwable)）
#   → [SDL, OpenGL, OpenAL, STB, freetype, shaderc, spvc, vma] 经 Collections.shuffle 打乱
# （`javap -c` 读 `com/mojang/blaze3d/platform/NativeLibrariesBootstrap.class` 得到，
# 真机 test12 的崩溃报告也印证了 vma 在这一批里）。缺哪颗都是当场 crash report：
#   java.lang.UnsatisfiedLinkError: Failed to locate library: liblwjgl_vma.so
#     at org.lwjgl.system.Library.loadSystem(Library.java:177)
#     at org.lwjgl.util.vma.LibVma.<clinit>(LibVma.java:17)
#     at org.lwjgl.util.vma.Vma.<clinit>(Vma.java:24)
#     at com.mojang.blaze3d.platform.NativeLibrariesBootstrap.loadVma(…:348)
# 而 LWJGL 在 Maven Central 上没有 android 分类器，Mojang 那颗 natives-linux 又是 glibc 的，
# 所以只能自己为 bionic 编。
#
# 许可与来源（都不进仓库，脚本按上游源码现编）：
#   - LWJGL 3.4.3 的 vma 绑定：BSD-3-Clause，`modules/lwjgl/vma/src/generated/c/`。
#   - VulkanMemoryAllocator：MIT，AMD/GPUOpen-LibrariesAndSDKs。头文件由 LWJGL vendored 在
#     `modules/lwjgl/vma/src/main/c/vk_mem_alloc.h`，许可证原文就在同模块的 `vma_license.txt`。
#     也就是说这一颗不需要另外去上游取东西，抄的是 LWJGL 自己钉住的那份头，版本天然对齐。
#   - 编译宏一律沿用上游那份生成文件里的取值（`VMA_IMPLEMENTATION`、
#     `VMA_STATIC_VULKAN_FUNCTIONS 0`、`VMA_DYNAMIC_VULKAN_FUNCTIONS 0`、`VMA_VULKAN_VERSION 1004000`
#     与一串特性开关都在 `org_lwjgl_util_vma_Vma.cpp` 里定义，脚本不覆盖它们）。
#     两个 0 是关键：VMA 的 Vulkan 入口点由调用方（MC）通过 `VmaVulkanFunctions` 传进来，
#     所以这颗 `.so` 不需要 `DT_NEEDED libvulkan.so`——安卓上那颗的公开名没有 `.1`，
#     少一条依赖就少一处对不上。
#
# 用法：
#   NDK=/path/to/ndk bash scripts/vma-pack.sh [输出目录] [LWJGL 源码树根]
# 环境变量：
#   NDK              NDK 根目录（需含 toolchains/llvm/prebuilt/<host>/bin/clang++）
#   LwjglTag         上游 tag，默认 3.4.3（与 lwjgl-core-pack.sh 必须同一条）
#   LWJGL_PACK_WORK  源码树目录，默认 /tmp/lwjgl-pack-<tag>；第二个位置参数可直接指定已解好的树
#   JOBS             并行数，默认 nproc
#
# 退出码非 0 表示自检没过（导出面不足 / 混进 glibc soname / 有未解析符号），别拿产物装机。
set -euo pipefail

LWJGL_TAG="${LwjglTag:-3.4.3}"
OUT="${1:-$(pwd)/vma-out}"
WORK="${LWJGL_PACK_WORK:-/tmp/lwjgl-pack-$LWJGL_TAG}"
ROOT="${2:-$WORK/lwjgl3-$LWJGL_TAG/modules/lwjgl}"
JOBS="${JOBS:-$(nproc 2>/dev/null || echo 8)}"

HOST="$(uname -s | tr 'A-Z' 'a-z')"
case "$HOST" in
    mingw*|msys*|windows*) HOSTBIN="windows-x86_64" ;;
    linux)                 HOSTBIN="linux-x86_64" ;;
    darwin)                HOSTBIN="darwin-x86_64" ;;
    *) echo "不认识的宿主系统 $HOST" >&2; exit 1 ;;
esac
: "${NDK:?需要先 export NDK=<ndk 根目录>}"
BIN="$NDK/toolchains/llvm/prebuilt/$HOSTBIN/bin"
CX="$BIN/clang++.exe"
[ -x "$CX" ] || CX="$BIN/clang++"
CL="$BIN/clang.exe"
[ -x "$CL" ] || CL="$BIN/clang"
READELF="$BIN/llvm-readelf.exe"
[ -x "$READELF" ] || READELF="$BIN/llvm-readelf"
STRIP="$BIN/llvm-strip.exe"
[ -x "$STRIP" ] || STRIP="$BIN/llvm-strip"

CORE="$ROOT/core/src/main/c"
VMA_C="$ROOT/vma/src/generated/c"
VMA_HDR="$ROOT/vma/src/main/c"
VK_HDR="$ROOT/vulkan/src/main/c"
for need in "$CORE/common_tools.h" "$CORE/lwjgl_malloc.h" \
            "$VMA_HDR/vk_mem_alloc.h" "$VK_HDR/vulkan/vulkan.h" \
            "$VMA_C/org_lwjgl_util_vma_Vma.cpp"; do
    [ -f "$need" ] || { echo "缺 $need（源码树没解好？传第二个位置参数指定 modules/lwjgl 的父目录）" >&2; exit 1; }
done

# 绑定面：期望的 JNI 名字直接从上游生成文件里数，不写死数字，上游换版本时这里会跟着动。
# 但要跳过 `#ifdef LWJGL_WINDOWS` 圈住的块——`nvmaGetMemoryWin32Handle` / `…Handle2` 就在里面，
# 上游自己的 Linux 版 `liblwjgl_vma.so` 同样没有这两颗，而 MC 在 Linux 上跑的就是这份 jar，
# 所以「非 Windows 分支编出来的集合」才是这里该对的目标（与 SDL 那两颗
# `SDL_SDL_RegisterApp`/`UnregisterApp` 同一类事）。
EXPECT_NAMES=$(awk '
    /#ifdef[[:space:]]+LWJGL_WINDOWS/ { w++ }
    /#endif/                          { if (w > 0) w-- }
    w == 0                            { print }
' "$VMA_C"/*.cpp | grep -hoE 'Java_org_lwjgl_util_vma_[A-Za-z0-9_]+' | sort -u)
EXPECT=$(printf '%s\n' "$EXPECT_NAMES" | grep -c . || true)
echo "上游绑定面：$EXPECT 个 Java_org_lwjgl_util_vma_* 名字"
[ "$EXPECT" -ge 50 ] || { echo "绑定面只有 $EXPECT 个，不像一份完整的 vma 绑定"; exit 1; }

mkdir -p "$OUT"
fail=0
for abi in arm64-v8a armeabi-v7a; do
    case "$abi" in
        arm64-v8a)   TRIPLE="--target=aarch64-linux-android24"; ARCHDEFINE=-DLWJGL_arm64 ;;
        armeabi-v7a) TRIPLE="--target=armv7a-linux-androideabi24"; ARCHDEFINE=-DLWJGL_arm32 ;;
    esac
    # 编译行与 lwjgl-core-pack.sh 同一套口径（API 24、-O2、-fPIC、关掉 _FORTIFY_SOURCE、
    # _FILE_OFFSET_BITS=64 与 core 保持一致），只把语言换成 C++：vma 的两个 TU 都是 .cpp。
    COMMON=("$TRIPLE" -std=c++17 -O2 -fPIC -pthread -DNDEBUG -DLWJGL_LINUX "$ARCHDEFINE"
            -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0 -D_GNU_SOURCE -D_FILE_OFFSET_BITS=64
            -I "$CORE" -I "$CORE/linux" -I "$VMA_HDR" -I "$VK_HDR")
    obj="$OUT/obj-$abi"
    rm -rf "$obj"; mkdir -p "$obj"
    n=0
    for f in "$VMA_C"/*.cpp; do
        # VMA 里 `VMA_ASSERT` 之外的断言会走到 assert/abort，-fno-exceptions 与上游 Windows
        # 侧的 /EHs-c- 等价；真出问题在 vma 之外，LWJGL 的绑定层本身不抛 C++ 异常。
        "$CX" "${COMMON[@]}" -fno-exceptions -fno-rtti -c "$f" -o "$obj/$(basename "$f" .cpp).o" &
        n=$((n + 1))
        [ $((n % JOBS)) -eq 0 ] && wait
    done
    wait
    # 链接必须走 C++ 驱动并把 libc++ 静态收进来：VMA 用的是 `std::mutex` / `std::shared_mutex` /
    # `std::condition_variable` 和 `operator delete(void*, size_t)`，第一版用 C 驱动链时这些
    # `_ZNSt6__ndk1…` 全留在未解析表里——`DT_NEEDED` 只有 libdl/liblog/libm/libc，于是它们既不在
    # 这颗里、也没人提供，装机后是 `System.loadLibrary` 之后才炸（selftest10 那一类事故）。
    # `-static-libstdc++` 把 libc++_static + libc++abi 并进这颗，依赖集就停在 bionic 那四颗，
    # 不用再去赌组件包里 `libc++_shared.so` 的到位情况。
    "$CX" "$TRIPLE" -shared -Wl,-soname,liblwjgl_vma.so -o "$OUT/liblwjgl_vma-$abi.so" \
        "$obj"/*.o -static-libstdc++ -ldl -llog -lm
    "$STRIP" "$OUT/liblwjgl_vma-$abi.so"
    rm -rf "$obj"

    so="$OUT/liblwjgl_vma-$abi.so"
    got=$("$READELF" --dyn-syms "$so" | awk '$7!="UND"{print $8}' | sed 's/@.*//' \
          | grep -oE '^Java_org_lwjgl_util_vma_[A-Za-z0-9_]+' | sort -u)
    miss="$(comm -23 <(printf '%s\n' "$EXPECT_NAMES") <(printf '%s\n' "$got") | tr '\n' ' ')"
    # 多出来的一颗应当是 `…_LibVma_setupMalloc`：它由 core 的 `lwjgl_malloc.h` 里的宏生成，
    # 所以按文本 grep 上游 .cpp 是数不到的（`EXPECT_NAMES` 从源码文本推，天然少它）。
    extra="$(comm -13 <(printf '%s\n' "$EXPECT_NAMES") <(printf '%s\n' "$got") | tr '\n' ' ')"
    badextra="$(printf '%s\n' "$extra" | grep -vE '(^$|_setupMalloc$)' | tr '\n' ' ')"
    have=$(printf '%s\n' "$got" | grep -c . || true)
    # 只把「真问题」算作失败：C++ 运行时符号（`_Z…`、`__cxa_pure_virtual`）说明 libc++ 没收敛进来；
    # `vma_`/`vk` 说明 Vulkan 入口点被静态引用了（本应是 MC 传进来的）；`ffi_`/`org_lwjgl` 说明
    # 漏了 core 的符号。`__cxa_atexit`/`memfd_create`/`getauxval` 这些是 bionic 自己给的，合法。
    und=$("$READELF" --dyn-syms "$so" | awk '$7=="UND"{print $8}' | sed 's/@.*//' \
          | grep -cE '^(_Z|__cxa_pure_virtual|vma_|vk|ffi_|org_lwjgl)' || true)
    glibc=$("$READELF" -d "$so" | grep -cE 'libc\.so\.6|libdl\.so\.2|libpthread\.so\.0|libstdc\+\+' || true)
    echo "[$abi] $(stat -c %s "$so") B，JNI 导出 $have（期望 $EXPECT + setupMalloc），缺=[${miss:-无}]，额外=[${extra:-无}]，绑定外的未解析 $und，glibc soname $glibc"
    [ -z "$miss" ] || { echo "  FAIL 上面这些名字没进导出表"; fail=1; }
    [ -z "$badextra" ] || { echo "  FAIL 导出表里出现了计划外的名字：$badextra"; fail=1; }
    [ "$und" -eq 0 ] || { echo "  FAIL 有 C++ 运行时/vma_/vk/ffi_/org_lwjgl 未解析符号（见 check-native-deps 那一步的完整表）"; fail=1; }
    [ "$glibc" -eq 0 ] || { echo "  FAIL DT_NEEDED 里混进 glibc 库名，bionic 会在 ELF 类别这一步就拒"; fail=1; }
    "$READELF" -d "$so" | grep -E 'NEEDED|SONAME' | sed 's/^/  /'
done

echo "=== vma 自检结论：$([ $fail -eq 0 ] && echo 通过 || echo 未通过) ==="
exit $fail
