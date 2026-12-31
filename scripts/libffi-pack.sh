#!/usr/bin/env bash
# 为 bionic 交叉编译 libffi 3.8.3，产出静态接进 liblwjgl.so 的一组目标文件：
#   $OUT/ffi-cfg-<abi>/{fficonfig.h,ffi.h,ffitarget.h}
#   $OUT/ffi-obj-<abi>/*.o
#
# 为什么必须有这颗：LWJGL 3.4.3 的回调机制（`org.lwjgl.system.libffi.Callback` 一系）
# 在类初始化里就直接调 native 的 `FFI_TYPE_DOUBLE()`，而 `org.lwjgl.sdl.SDL_LogOutputFunctionI`
# 的 <clinit> 无条件走这条路——test10 真机上 MC 就是死在这里
# （`NoClassDefFoundError: org.lwjgl.system.libffi.LibFFI` ← `UnsatisfiedLinkError: FFI_TYPE_DOUBLE`）。
# 当时的 liblwjgl.so 是把 `generated/c/org_lwjgl_system_libffi_*.c` 整块剔掉编的，
# 上游又只 vendored libffi 的**头**（`main/c/libffi/ffi.h` + 各架构 ffitarget.h），没有实现，
# 所以实现只能自己编。Termux 的 libffi 包只有 `libffi.so`、没有 `.a`，静态复用不成。
#
# 许可：libffi 是 MIT（`LICENSE` 见源码树），LWJGL 是 BSD-3-Clause，都进得了 MIT 自研线；
# 取的是 libffi 官方发布 tarball，不是别家启动器改过的成品。
#
# 版本对齐：LWJGL vendored 的头写着 `FFI_VERSION_STRING "3.8.0"`。我们把上游
# `include/ffi.h.in` 按 android 的取值展开后与之逐行 diff，差异只有四处纯配置：
# TARGET 保护宏被注释、`HAVE_LONG_DOUBLE 0`、`FFI_EXEC_TRAMPOLINE_TABLE` 的 macOS 分支、
# 版本号字符串——**结构体与常量布局一字不差**。所以既保持布局一致，又能用 3.8.3 的实现。
#
# 头文件用哪一份很关键：`FFICIF.c` / `FFIClosure.c` 会把 `offsetof`/`sizeof(ffi_cif)`、
# `sizeof(ffi_closure)` 算出来交给 Java 侧分配内存，再由 libffi 的原生代码往那块内存里写。
# 两边只要有一处布局不同，症状就是随机踩内存而不是报错。因此这里让 libffi 与那三个绑定
# **共用同一份头字节**：ffi.h / ffitarget.h 直接取 LWJGL vendored 的那一份。
#
# 用法：
#   NDK=/path/to/ndk bash scripts/libffi-pack.sh <输出目录> [lwjgl core src 目录]
# 环境变量：
#   NDK               NDK 根目录（必需）
#   LwjglCoreSrc      LWJGL core 的 src 目录；缺省时由第二参数或 lwjgl-core-pack.sh 传入
#   LIBFFI_PACK_WORK  源码树目录（默认 /tmp/libffi-pack-<ver>）
#   JOBS              并行编译数
set -euo pipefail

VER="${LIBFFI_VERSION:-3.8.3}"
OUT="${1:-$(pwd)/libffi-out}"
CORE_SRC="${2:-${LwjglCoreSrc:-}}"
WORK="${LIBFFI_PACK_WORK:-/tmp/libffi-pack-$VER}"
TARBALL="https://github.com/libffi/libffi/releases/download/v$VER/libffi-$VER.tar.gz"
# 上游在 release 页同步发布校验和；这里钉住 tarball 的 SHA256，避免镜像换包后静默编出别的东西。
SHA256="${LIBFFI_SHA256:-ec4eced49619165c5a18a66b00a0a501250e74eb1b0e7b6547c8beabf95a98e2}"
JOBS="${JOBS:-$(nproc 2>/dev/null || echo 8)}"
SRC="$WORK/libffi-$VER"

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
SYSROOT="$NDK/toolchains/llvm/prebuilt/$HOSTBIN/sysroot/usr/lib"

mkdir -p "$WORK"
if [ ! -f "$SRC/fficonfig.h.in" ]; then
    curl -fL --retry 3 -o "$WORK/libffi-$VER.tar.gz" "$TARBALL"
    got="$(sha256sum "$WORK/libffi-$VER.tar.gz" | cut -d' ' -f1)"
    [ "$got" = "$SHA256" ] || { echo "SHA256 不符：期望 $SHA256 实得 $got" >&2; exit 1; }
    # 只解进自己的工作目录，不从解包目录里跑任何构建工具（configure/make 都不碰）。
    tar -xzf "$WORK/libffi-$VER.tar.gz" -C "$WORK"
fi

# fficonfig.h 由上游模板生成：把命中清单的 `#undef` 换成 `#define`，其余原样留着。
# 模板尾部那段 `FFI_HIDDEN` 推导（HAVE_HIDDEN_VISIBILITY_ATTRIBUTE + LIBFFI_ASM 两支）
# 必须跟着走，自己重写会漏掉汇编侧的 `.hidden`，届时内部符号全泄进导出表。
gen_config() { # gen_config <abi: arm64|arm> <cfg 目录>
    local abi="$1" dir="$2" ld sz
    case "$abi" in
        # NDK clang 实测：aarch64 上 sizeof(long double)==16，armv7 上是 8。
        arm64) ld=16; sz=8 ;;
        arm)   ld=8;  sz=4 ;;
    esac
    mkdir -p "$dir"
    awk -v ld="$ld" -v sz="$sz" -v ver="$VER" '
    BEGIN{
      # android 上必须为真的那些：前 17 项是 bionic 具备的标准头/函数，
      # FFI_MMAP_EXEC_WRIT 直接抄上游 configure.ac 的结论——
      # `*-linux-android*` 分支里它就是 AC_DEFINE 成 1（W^X 环境下的双 mmap 路线）。
      split("STDC_HEADERS HAVE_DLFCN_H HAVE_INTTYPES_H HAVE_STDINT_H HAVE_STDIO_H \
             HAVE_STDLIB_H HAVE_STRINGS_H HAVE_STRING_H HAVE_SYS_STAT_H HAVE_SYS_TYPES_H \
             HAVE_UNISTD_H HAVE_ALLOCA_H HAVE_MEMCPY HAVE_AS_CFI_PSEUDO_OP \
             HAVE_HIDDEN_VISIBILITY_ATTRIBUTE HAVE_RO_EH_FRAME FFI_MMAP_EXEC_WRIT", one, " ")
      for (i in one) yes[one[i]] = 1
      str["PACKAGE"]="libffi"; str["PACKAGE_NAME"]="libffi"; str["PACKAGE_TARNAME"]="libffi"
      str["PACKAGE_VERSION"]=ver; str["PACKAGE_STRING"]="libffi " ver
      str["PACKAGE_BUGREPORT"]="http://github.com/libffi/libffi/issues"; str["PACKAGE_URL"]=""
      str["VERSION"]=ver; str["LT_OBJDIR"]=".libs/"
      num["SIZEOF_DOUBLE"]=8; num["SIZEOF_LONG_DOUBLE"]=ld; num["SIZEOF_SIZE_T"]=sz
      # 故意不定义的：HAVE_MEMFD_CREATE（NDK 在 API<30 不导出它，Termux 同样 --disable）、
      # HAVE_LONG_DOUBLE / FFI_EXEC_TRAMPOLINE_TABLE（取值已由共用的 ffi.h 定下，重复定义会打架）、
      # FFI_EXEC_STATIC_TRAMP（要额外的 trampoline 保留段协商，关掉走文件映射）、
      # HAVE_MKOSTEMP / HAVE_SYS_MEMFD_H / HAVE_ARM64E_PTRAUTH / SYMBOL_UNDERSCORE。
    }
    /^#undef [A-Za-z0-9_]+$/ {
      m = $2
      if (m in yes) { print "#define " m " 1"; next }
      if (m in str) { printf "#define %s \"%s\"\n", m, str[m]; next }
      if (m in num) { print "#define " m " " num[m]; next }
    }
    { print }' "$SRC/fficonfig.h.in" > "$dir/fficonfig.h"
}

for abi in arm64-v8a armeabi-v7a; do
    case "$abi" in
        arm64-v8a)   TRIPLE="--target=aarch64-linux-android24"; ARCHDEFINE=-DLWJGL_arm64; A=aarch64; TAG=arm64 ;;
        armeabi-v7a) TRIPLE="--target=armv7a-linux-androideabi24"; ARCHDEFINE=-DLWJGL_arm32; A=arm;   TAG=arm ;;
    esac
    CFG="$OUT/ffi-cfg-$abi"; OBJ="$OUT/ffi-obj-$abi"
    rm -rf "$CFG" "$OBJ"; mkdir -p "$CFG" "$OBJ"
    gen_config "$TAG" "$CFG"
    if [ -n "$CORE_SRC" ] && [ -f "$CORE_SRC/main/c/libffi/ffi.h" ]; then
        cp "$CORE_SRC/main/c/libffi/ffi.h" "$CFG/ffi.h"
        cp "$CORE_SRC/main/c/libffi/$A/ffitarget.h" "$CFG/ffitarget.h"
    else
        # 没有 LWJGL 树时就退回上游模板自己展开，产物仍自洽，只是不能单独拿去喂 liblwjgl。
        echo "WARN 没拿到 LWJGL 的 vendored ffi.h（CORE_SRC 为空或路径不对），改用上游模板展开" >&2
        case "$A" in aarch64) TGT=AARCH64 ;; arm) TGT=ARM ;; esac
        sed -e "s/@TARGET@/$TGT/" \
            -e 's/@HAVE_LONG_DOUBLE@/0/' -e "s/@FFI_VERSION_STRING@/$VER/" \
            -e "s/@FFI_VERSION_NUMBER@/$(echo "$VER" | awk -F. '{print $1*10000+$2*100+$3}')" \
            -e 's/@FFI_EXEC_TRAMPOLINE_TABLE@/0/' -e "s/@VERSION@/$VER/" \
            "$SRC/include/ffi.h.in" > "$CFG/ffi.h"
        cp "$SRC/src/$A/ffitarget.h" "$CFG/ffitarget.h"
    fi

    # 编译开关与 lwjgl-core-pack.sh 的 COMMON 逐字对齐：不一致会让同一颗 .so 里
    # 出现两种 off_t（armv7 上 `ftruncate` vs `ftruncate64` 就是不同符号）。
    CC=("$TRIPLE" -std=gnu11 -O2 -fPIC -pthread -DNDEBUG -DLWJGL_LINUX "$ARCHDEFINE"
        -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0 -D_GNU_SOURCE -D_FILE_OFFSET_BITS=64
        -I "$CFG" -I "$SRC/include" -I "$SRC/src" -I "$SRC/src/$A")
    n=0
    for f in src/prep_cif.c src/types.c src/raw_api.c src/java_raw_api.c \
             src/closures.c src/tramp.c "src/$A/ffi.c" "src/$A/sysv.S"; do
        b="$(basename "$f")"; b="${b%.c}"; b="${b%.S}"
        "$CL" "${CC[@]}" -c "$SRC/$f" -o "$OBJ/$b.o" &
        n=$((n + 1)); [ $((n % JOBS)) -eq 0 ] && wait
    done
    wait
    echo "$abi objects=$(ls -1 "$OBJ" | wc -l) bytes=$(du -sk "$OBJ" | cut -f1)KiB"
done
echo "=== libffi 目标文件就绪：$OUT/ffi-obj-<abi> ==="

# --- 自检：绑定层要的符号是否全在这里，且不会在旧机器上留下硬缺口 -------------------
# 这一环是 selftest10 那一类事故的针对性防线：链接期允许未定义符号，真机上
# dlopen 才当场报「cannot locate symbol」，而报的时候人已经在手机跟前了。
if [ -n "$CORE_SRC" ] && [ -d "$CORE_SRC/generated/c" ]; then
    for abi in arm64-v8a armeabi-v7a; do
        case "$abi" in
            arm64-v8a)   TRIPLE="--target=aarch64-linux-android24"; ARCHDEFINE=-DLWJGL_arm64; LIBDIR=aarch64-linux-android ;;
            armeabi-v7a) TRIPLE="--target=armv7a-linux-androideabi24"; ARCHDEFINE=-DLWJGL_arm32; LIBDIR=arm-linux-androideabi ;;
        esac
        CFG="$OUT/ffi-cfg-$abi"; OBJ="$OUT/ffi-obj-$abi"
        PROBE="$OUT/.probe-$abi"; rm -rf "$PROBE"; mkdir -p "$PROBE"
        for f in "$CORE_SRC"/generated/c/org_lwjgl_system_libffi_*.c; do
            "$CL" "$TRIPLE" -std=gnu11 -O2 -fPIC -DNDEBUG -DLWJGL_LINUX "$ARCHDEFINE" \
                -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0 -D_GNU_SOURCE -D_FILE_OFFSET_BITS=64 \
                -I "$CORE_SRC/main/c" -I "$CORE_SRC/main/c/linux" -I "$CFG" \
                -c "$f" -o "$PROBE/$(basename "$f" .c).o"
        done
        "$CL" "$TRIPLE" -shared -o "$PROBE/probe.so" "$OBJ"/*.o "$PROBE"/*.o -ldl -llog
        # 1) 绑定层引用的 ffi_* 必须一个不缺
        "$READELF" --syms "$PROBE"/*.o | awk '$7=="UND"{print $8}' | sed 's/@.*//' | sort -u > "$PROBE/need"
        "$READELF" --syms "$OBJ"/*.o | awk '($5=="GLOBAL"||$5=="WEAK") && $7!="UND"{print $8}' | sed 's/@.*//' | sort -u > "$PROBE/have"
        gap="$(comm -23 <(grep -E '^ffi_' "$PROBE/need" || true) "$PROBE/have" | tr '\n' ' ')"
        # 2) GLOBAL 未定义符号必须能在 NDK 的 API-24 stub 表里找到（WEAK 允许缺席，
        #    例如 NDK30 compiler-rt 的 memfd_create 就是 weak，Android 10 以下不会拦 dlopen）
        : > "$PROBE/avail"
        for lib in libc libdl liblog libm; do
            [ -f "$SYSROOT/$LIBDIR/24/$lib.so" ] && \
            "$READELF" --dyn-syms "$SYSROOT/$LIBDIR/24/$lib.so" \
                | awk '$7!~/UND/ && $8!="" {gsub(/@.*/,"",$8); print $8}' >> "$PROBE/avail"
        done
        sort "$PROBE/avail" | uniq > "$PROBE/avail-u"
        "$READELF" --dyn-syms "$PROBE/probe.so" | awk '$7=="UND" && $5=="GLOBAL"{print $8}' \
            | sed 's/@.*//' | sort -u > "$PROBE/und-g"
        "$READELF" --dyn-syms "$PROBE/probe.so" | awk '$7=="UND" && $5=="WEAK"{print $8}' \
            | sed 's/@.*//' | sort -u > "$PROBE/und-w"
        miss="$(comm -23 "$PROBE/und-g" "$PROBE/avail-u" | tr '\n' ' ')"
        echo "自检 $abi：绑定需要 $(grep -c '^ffi_' "$PROBE/need" || true) 个 ffi_* 缺口=[${gap:-无}] \
GLOBAL 未定义 $(wc -l < "$PROBE/und-g") 个 API-24 解析不到=[${miss:-无}] weak=$(tr '\n' ' ' < "$PROBE/und-w")"
        rm -rf "$PROBE"
        [ -z "$gap" ] && [ -z "$miss" ] || { echo "libffi 自检没过（$abi）" >&2; exit 1; }
    done
fi
