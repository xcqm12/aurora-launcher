#!/usr/bin/env bash
# 为 bionic 交叉编译 LWJGL 3.4.3 的 core 原生层，产出随 APK 装的 liblwjgl.so。
#
# 为什么要有这个脚本：2026-12-31 的 64 位真机把「进不了游戏」读成了两条独立的栈，其中一条是
#   java.lang.UnsatisfiedLinkError: Failed to locate library: liblwjgl.so
#       at org.lwjgl.system.Library.loadSystem(Library.java:177)
#       at org.lwjgl.system.Library.<clinit>(Library.java:55)
#       at org.lwjgl.sdl.SDL.<clinit>(SDL.java:12)
# Mojang 的 lwjgl-3.4.3-mojang-natives-*.jar 里只有 glibc 版 `linux/x64/org/lwjgl/liblwjgl.so`，
# bionic 在 ELF 类别那一步就拒，所以这颗 .so 只能自己编。上游 LWJGL 是 BSD-3-Clause，
# 与 MIT 自研线兼容——取的是上游源码，不是别家启动器改过的成品。
#
# 用法：
#   NDK=/path/to/ndk bash scripts/lwjgl-core-pack.sh [输出目录]
# 需要的环境变量（没有就按 NDK 默认路径推）：
#   NDK        NDK 根目录，需含 toolchains/llvm/prebuilt/<host>/bin/clang
#   LwjglTag   上游 tag，默认 3.4.3
set -euo pipefail

LWJGL_TAG="${LwjglTag:-3.4.3}"
OUT="${1:-$(pwd)/lwjgl-out}"
WORK="${LWJGL_PACK_WORK:-/tmp/lwjgl-pack-$LWJGL_TAG}"
SRC="$WORK/lwjgl3-$LWJGL_TAG/modules/lwjgl/core/src"
TARBALL="https://codeload.github.com/lwjgl/lwjgl3/tar.gz/refs/tags/$LWJGL_TAG"

HOST="$(uname -s | tr 'A-Z' 'a-z')"
case "$HOST" in
    mingw*|msys*|windows*) HOSTBIN="windows-x86_64" ;;
    linux)                 HOSTBIN="linux-x86_64" ;;
    darwin)                HOSTBIN="darwin-x86_64" ;;
    *) echo "不认识的宿主系统 $HOST" >&2; exit 1 ;;
esac
: "${NDK:?需要先 export NDK=<ndk 根目录>}"
BIN="$NDK/toolchains/llvm/prebuilt/$HOSTBIN/bin"
CL="$BIN/clang.exe"
[ -x "$CL" ] || CL="$BIN/clang"
READELF="$BIN/llvm-readelf.exe"
[ -x "$READELF" ] || READELF="$BIN/llvm-readelf"
STRIP="$BIN/llvm-strip.exe"
[ -x "$STRIP" ] || STRIP="$BIN/llvm-strip"

if [ ! -d "$SRC" ]; then
    mkdir -p "$WORK"
    curl -fL --retry 3 -o "$WORK/src.tar.gz" "$TARBALL"
    # 解包落在自己的工作目录里，且只解这一个 tarball；产物不当可信代码看。
    tar -xzf "$WORK/src.tar.gz" -C "$WORK"
fi

# libffi 与 liburing 要额外的第三方静态库/内核头，MC 的调用链碰不到，整块去掉；
# UIO.c 也要去掉——它调的 process_vm_readv/writev 在 bionic 里根本没有。
sources() {
    ls "$SRC"/main/c/*.c
    ls "$SRC"/generated/c/*.c | grep -v "system_libffi_"
    ls "$SRC"/generated/c/linux/*.c | grep -vE "liburing|_UIO"
}

mkdir -p "$OUT"
for abi in arm64-v8a armeabi-v7a; do
    case "$abi" in
        arm64-v8a)   TRIPLE="--target=aarch64-linux-android24";  ARCHDEFINE=-DLWJGL_arm64; FFIDIR=aarch64 ;;
        armeabi-v7a) TRIPLE="--target=armv7a-linux-androideabi24"; ARCHDEFINE=-DLWJGL_arm32; FFIDIR=arm ;;
    esac
    OBJ="$OUT/obj-$abi"
    rm -rf "$OBJ"; mkdir -p "$OBJ"
    while read -r f; do
        base="$(basename "$f" .c)"
        # 编译行抄上游 config/linux/build.xml 的 core 目标，只把 gcc 换成 NDK clang。
        "$CL" $TRIPLE -std=gnu11 -O2 -fPIC -pthread -DNDEBUG -DLWJGL_LINUX "$ARCHDEFINE" \
            -I "$SRC/main/c" -I "$SRC/main/c/linux" -I "$SRC/main/c/libffi" \
            -I "$SRC/main/c/libffi/$FFIDIR" -c "$f" -o "$OBJ/$base.o"
    done < <(sources)
    "$CL" $TRIPLE -shared -o "$OUT/liblwjgl-$abi.so" "$OBJ"/*.o -ldl -llog
    "$STRIP" "$OUT/liblwjgl-$abi.so"
    rm -rf "$OBJ"
    # 符号数要当场数出来给人看：org.lwjgl.system.JNI 那一类就有 1,775 个 native 方法，
    # 少一个都会在真机上变成一条 Lazy 的 UnsatisfiedLinkError。
    n="$("$READELF" --dyn-syms "$OUT/liblwjgl-$abi.so" | grep -c 'Java_org_lwjgl_system_JNI_' || true)"
    a="$("$READELF" --dyn-syms "$OUT/liblwjgl-$abi.so" | grep -c 'Java_org_lwjgl' || true)"
    echo "liblwjgl-$abi.so JNI=$n java_total=$a"
    sha256sum "$OUT/liblwjgl-$abi.so"
done
