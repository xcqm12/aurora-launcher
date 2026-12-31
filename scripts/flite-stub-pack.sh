#!/usr/bin/env bash
# 为 bionic 交叉编译 flite 的两颗**桩库**：`libflite.so` 与 `libflite_cmu_us_kal16.so`。
#
# 为什么要有这两颗（test13 真机现场）：MC 26.4.1 的原生层全点齐之后，进程并没有活到主循环，
# 而是 `Process com.aurora.launcher (pid 26990) has died` / `exited due to signal 11
# (Segmentation fault)`，而它之前最后一行 Java 输出是
#   Dec 31, 2026 12:25:53 PM com.sun.jna.NativeLibrary loadLibrary
#   INFO: Looking for library 'flite'
# 之后 `Looking for library 'flite_cmu_us_kal16'` 没出现，`Error while loading the narrator`
# 和 `ERROR : Couldn't load Narrator library` 也一行都没有（整份 log 里 `Narrator|text2speech`
# 命中 0 行）——也就是说 `NarratorLinux` 的构造根本没返回，死在 JNA 找 `libflite.so` 这一步里。
#
# 调用链（`javap -c` 读 `com.mojang:text2speech:1.19.12`，这是 26.4.1 版本 JSON 里钉的那一版）：
#   net.minecraft.client.GameNarrator.<init>        → 无条件 Narrator.getNarrator()
#   Narrator.getNarrator()                          → os.name 含 "linux" → new NarratorLinux()
#                                                     （整段包在 catch(Throwable) 里）
#   NarratorLinux.<init>                            → FliteLibrary.loadNative()
#                                                     → CmuUsKal16.loadNative()
#                                                     → flite_init() 非 0 抛 InitializeException
#                                                     → register_cmu_us_kal16(null) 为 NULL 同样抛
#   FliteLibrary.loadNative()                       → Native.register(cls, NativeLibrary.getInstance("flite"))
#                                                     （catch(Throwable) → InitializeException）
# 问题就在最后这条：Termux 那颗 JVM 报的 `os.name` 是 "Linux"，所以安卓上必走 flite 这条路；
# 而机上没有 `libflite.so`，JNA 在「按名字 dlopen 失败」之后的兜底搜索里（`ldconfig -p` 那条
# 子进程，真机日志里 forkAndExec 的栈就在它上面）把宿主进程撞死了。Java 侧的 catch 拦不住 SIGSEGV。
#
# 所以这两颗桩的作用不是「实现语音合成」，而是**让第一次 dlopen 就成功**，把这条路径交回
# MC 自己写好的 Java 兜底：`register_cmu_us_kal16` 故意返回 NULL，MC 于是抛
# `InitializeException("flite_cmu_us_kal16 failed to register")` → `getNarrator()` 捕获 →
# 用 `NarratorDummy`，并在日志里留下 `Error while loading the narrator`。这句话在下一轮里
# 既是「桩生效」的证据，也是「崩溃点已经从原生挪回 Java」的证据。
# 不做真 flite 的理由：flite 的放音走 OSS/ALSA（`play_wave`），bionic 上两条都没有，真编一份
# 也只是把崩溃点往后挪；朗读在安卓上本来就该交给系统的无障碍服务。
#
# 许可：这两份 C 文件是本仓库自己写的（MIT），没有抄上游 CMU Flite 的任何源码或符号表。
#
# 用法：
#   NDK=/path/to/ndk bash scripts/flite-stub-pack.sh [输出目录]
# 环境变量：
#   NDK       NDK 根目录（需含 toolchains/llvm/prebuilt/<host>/bin/clang）
#   OUT_DIR   产物目录，默认 /c/aurora-android/lwandroid（与 lwjgl-core-pack.sh 同一处）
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

cat > "$SRC/flite_stub.c" <<'CS'
/* MC 26.4.1 的 com.mojang:text2speech:1.19.12 用 JNA 直接绑定这几个符号
 * （`javap -p` 读 NarratorLinux$FliteLibrary 得到的 native 方法表）。
 * 全部按「库里没有这个能力」返回：指针一律 NULL，flite_init 返回 0 让 MC 继续走到
 * register_cmu_us_kal16，好让日志把原因落在 kal16 上而不是含糊的 init 失败。 */
int flite_init(void) { return 0; }
void *flite_synth_text(const char *text, void *voice) { (void)text; (void)voice; return 0; }
void *utt_wave(void *utt) { (void)utt; return 0; }
void play_wave(void *wave) { (void)wave; }
void cst_wave_rescale(void *wave, int scale) { (void)wave; (void)scale; }
void delete_utterance(void *utt) { (void)utt; }
CS

cat > "$SRC/kal16_stub.c" <<'CS'
/* 返回 NULL 是刻意的：MC 看到 NULL 就抛 InitializeException，
 * Narrator.getNarrator() 捕获后换 NarratorDummy，朗读功能干净地关掉。 */
void *register_cmu_us_kal16(const char *name) { (void)name; return 0; }
CS

fail=0
for abi in arm64-v8a armeabi-v7a; do
  case "$abi" in
    arm64-v8a)   triple="aarch64-linux-android24"; api="24" ;;
    armeabi-v7a) triple="armv7a-linux-androideabi24"; api="24" ;;
  esac
  for pair in "libflite.so:flite_stub.c" "libflite_cmu_us_kal16.so:kal16_stub.c"; do
    stem="${pair%%.so:*}"; file="${pair#*:}"
    out="$OUT/$stem-$abi.so"
    "$CC" "--target=$triple" -std=c11 -O2 -fPIC -Wall -Werror -shared \
          -Wl,-soname,"$stem.so" -o "$out" "$SRC/$file"
    # 自检 1：导出面。桩就该只有这几个符号，多出来的是抄错了上游。
    exp=$("$RE" --dyn-syms "$out" | awk '$7!="UND"{print $8}' | sed 's/@.*//' | grep -c '^cst_\|^flite_\|^utt_wave\|^play_wave\|^delete_utterance\|^register_cmu_us_kal16' || true)
    # 自检 2：未解析符号必须全部带 bionic 的版本标签（`@LIBC` 那一族，NEEDED 里的
    # `libc.so` 就提供它们）。不带版本标签的 UND 才是真没处解析——selftest10 变砖那一类。
    und=$("$RE" --dyn-syms "$out" | awk '$7=="UND"{print $8}' | grep -v '^$' | grep -vc '@' || true)
    need=$("$RE" -d "$out" | awk '/NEEDED/ {print $NF}' | tr -d '[]' | tr '\n' ' ')
    # 注意 `libc.so` 在安卓上就是 bionic 的本名，不能当 glibc 证据；glibc 的特征是
    # `libc.so.6` / `ld-linux` / `libpthread` / `librt` 这些 bionic 里根本不存在的名字。
    glibc=$("$RE" -d "$out" | grep -cE 'NEEDED.*(libc\.so\.6|ld-linux|libpthread|librt\.so|libm\.so\.6)' || true)
    size=$(stat -c %s "$out")
    ok=1
    [ "$exp" -ge 1 ] || { echo "FAIL $stem-$abi 导出符号为 0"; ok=0; }
    [ "${und:-0}" -eq 0 ] || { echo "FAIL $stem-$abi 有 $und 个未解析符号"; ok=0; }
    [ "${glibc:-0}" -eq 0 ] || { echo "FAIL $stem-$abi 混进 glibc 依赖"; ok=0; }
    [ "$ok" = 1 ] || fail=1
    echo "$([ $ok = 1 ] && echo OK || echo FAIL)  $stem-$abi：$size B，导出 $exp 个，NEEDED=[${need:-无}]"
  done
done

# 具体符号名逐条点名，防「编出来了但名字拼错」——JNA 是按 Java 方法名原样 dlsym 的。
for abi in arm64-v8a armeabi-v7a; do
  for want in flite_init flite_synth_text utt_wave play_wave cst_wave_rescale delete_utterance; do
    c=$("$RE" --dyn-syms "$OUT/libflite-$abi.so" | awk '$7!="UND"{print $8}' | grep -c "^$want\$" || true)
    [ "${c:-0}" -ge 1 ] || { echo "FAIL libflite-$abi.so 没导出 $want"; fail=1; }
  done
  c=$("$RE" --dyn-syms "$OUT/libflite_cmu_us_kal16-$abi.so" | awk '$7!="UND"{print $8}' | grep -c '^register_cmu_us_kal16$' || true)
  [ "${c:-0}" -ge 1 ] || { echo "FAIL libflite_cmu_us_kal16-$abi.so 没导出 register_cmu_us_kal16"; fail=1; }
done
echo "符号点名：libflite 6 颗 × 2 ABI + kal16 1 颗 × 2 ABI 已逐条核对"

echo "=== flite 桩自检结论：$([ $fail -eq 0 ] && echo 通过 || echo 未通过) ==="
exit $fail
