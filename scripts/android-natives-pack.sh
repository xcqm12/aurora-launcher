#!/usr/bin/env bash
# 组装安卓「原生层组件包」aurora-natives-<abi>.zip：MC 26.4.1 的 NativeLibrariesBootstrap
# 里除 core/opengl/stb（那三颗由 scripts/lwjgl-core-pack.sh 自编、随 APK 装）之外，还要
# OpenAL / FreeType / shaderc / SPIRV-Cross 四组实体库。上游 LWJGL 在 Maven Central 上没有
# android 分类器，Mojang jar 里只有 glibc 版 linux .so，所以这四组取宽松许可上游的 bionic
# 成品（Termux 仓库）重打包：openal-soft 是 LGPL-2.1、freetype 是 FTL、shaderc/glslang/
# spirv-cross/spirv-tools 是 Apache-2.0，都允许再分发；保持独立 .so 可替换并随包给出来源与
# 许可证，就是 LGPL/FTL 要求的合规形态。
#
# 组件包不进仓库、不进 APK：由启动器在启动前按 manifest 的 sha256 取到实例的 natives 目录，
# 与 JNA 那颗官方 aar 同一套做法，Mojang 的 jar 校验链因此不受影响。
#
# 用法：
#   bash scripts/android-natives-pack.sh [aarch64|arm] [输出目录]
# 需要：curl、python3（只用标准库）；NDK 的 llvm-readelf 用于符号核对（找不到就跳过该步）。
set -euo pipefail

ARCH="${1:-aarch64}"
OUT="${2:-$(pwd)/natives-out}"
BASE="${TERMUX_BASE:-https://mirrors.tuna.tsinghua.edu.cn/termux/apt/termux-main/pool/main}"
WORK="${ANDROID_NATIVES_WORK:-$(pwd)/.natives-work-$ARCH}"

case "$ARCH" in
    aarch64) ABI=arm64-v8a; PKG_ARCH=aarch64 ;;
    arm)     ABI=armeabi-v7a; PKG_ARCH=arm ;;
    *) echo "只支持 aarch64 / arm，收到 $ARCH" >&2; exit 2 ;;
esac

# 每个包都钉住「文件名 + sha256」：索引里换版本必须显式改这里，避免静默漂移。
# 两档各一张表，哈希取自 Termux 仓库里那两份不同的 `.deb`（同一个版本的 32 位与 64 位
# 产物内容不同，不能共用），下载后逐只复核。
packages() {
    case "$PKG_ARCH" in
        aarch64) cat <<'EOF'
o/openal-soft/openal-soft_1.25.2-3_aarch64.deb e7fbae1fe0b960d93b805819622ced9975f02bc4c9c9b00b26c3553f3c2a887b
f/freetype/freetype_2.15.0_aarch64.deb fe217807b22aa40029874eb1d9e01b89a01b5f1e4f0556c4de9c8e83c4db4256
s/shaderc/shaderc_2026.5-1_aarch64.deb 7e1fd15a9fd038bef24a3a5140c6865b5876bde3cc980fff51e8048802853f0f
s/spirv-cross/spirv-cross_1.4.370.0_aarch64.deb b6d954d6664cfd2ee51c3bde038a546648e8ae4f6ed0a927b5bf8053103dd91e
s/spirv-tools/spirv-tools_1.4.370.0_aarch64.deb f621e956e50480e8f40388aa1f5d6e14ed5e7d5df7dd096b0630f5150c4d710c
g/glslang/glslang_16.7.0_aarch64.deb e21e2252c118718d9d44b060fda5eefc4c9401546b8d8461927ecba1ba4dda54
libc/libc++/libc++_30_aarch64.deb 53d0b84a7ba7459024257cb94d5b136fe13ef858567f65a8064b35950799f2ca
z/zlib/zlib_1.4_aarch64.deb e3027565ae50bcd8ba5113c988b589754ae192c9cc3e6afbe3e4ed7c06b2598e
libb/libbz2/libbz2_1.0.8-8_aarch64.deb 4335d7f060650b0aabef545d1334c2f9f280223d5962e13c24a00ec934b794ba
libp/libpng/libpng_1.6.59_aarch64.deb 32d61f0b1a60cf7283aa3a80e288737493df2c6b84c8c749606b77c94a10f2b2
b/brotli/brotli_1.2.1_aarch64.deb 4fba29438b2b44f8470d52173b4548e938542dc2fc632f8699be5a284cbb9485
EOF
;;
        arm) cat <<'EOF'
o/openal-soft/openal-soft_1.25.2-3_arm.deb 51a7c0b1c416bb9d9cd704dc7c5b1c3d2a3eae5018df602c0fcd59204b9dc93d
f/freetype/freetype_2.15.0_arm.deb 47b91b055e7cd506318d61ca40b978ab6e4de7e80e3a9d0f22ea56c5fdcc1125
s/shaderc/shaderc_2026.5-1_arm.deb 7f0e8dbc9dc37ee577f921de597fdacc54bc03b0ea1b96e442771aa41791756b
s/spirv-cross/spirv-cross_1.4.370.0_arm.deb aaa98f5ea82f053e06263767af416434b35b5fdf3e429f66bdbbf81519176fb9
s/spirv-tools/spirv-tools_1.4.370.0_arm.deb 4617ac1a93b166faf78c77340475443c30b2ef29d19b55a4d7deda7b33600f24
g/glslang/glslang_16.7.0_arm.deb 08b6d38d510b2bc528771bed2cd3870cffd0cf9ef16c4fd5192154c1f1169329
libc/libc++/libc++_30_arm.deb 5d4e4dfea77402c0b3ee05b6cb4c73108bb69cc149e2d3a73d4ec6ee6919fd16
z/zlib/zlib_1.4_arm.deb a04f6ce4f36749b49a7ee0432e6fe3f235bdde95ed53f6b9f86138d58fbdc816
libb/libbz2/libbz2_1.0.8-8_arm.deb e432fbc010384ebb73c7f381e6016312870152fff01a0d413a274ba6bfe9bd4c
libp/libpng/libpng_1.6.59_arm.deb 391c55ae9dc7b8805322448e3f45732b3204688196af6b41c8ebc36ecb4b1ca5
b/brotli/brotli_1.2.1_arm.deb e10b91213cc34899fd915039ede172323e0d0fd58f5ae33bcc9e16589bd356a3
EOF
;;
    esac
}

mkdir -p "$WORK" "$OUT"
echo "== 取包（$ARCH → $ABI）"
while read -r rel want; do
    f=$(basename "$rel")
    if [ ! -f "$WORK/$f" ] || [ "$(sha256sum "$WORK/$f" | cut -d' ' -f1)" != "$want" ]; then
        curl -fL --retry 3 --max-time 600 -o "$WORK/$f.part" "$BASE/$rel"
        got=$(sha256sum "$WORK/$f.part" | cut -d' ' -f1)
        [ "$got" = "$want" ] || { rm -f "$WORK/$f.part"; echo "$f 哈希不符 want=$want got=$got" >&2; exit 3; }
        mv -f "$WORK/$f.part" "$WORK/$f"
    fi
    echo "  ok $f"
done < <(packages)

echo "== 解出 .so 并按 MC/LWJGL 期望的名字落位"
python -I - "$WORK" "$OUT" "$ABI" <<'PY'
import io, os, re, sys, tarfile, zipfile, hashlib, json

work, out, abi = sys.argv[1], sys.argv[2], sys.argv[3]
os.makedirs(out, exist_ok=True)

# 上游包里的名字 → MC/LWJGL 要找的名字（DT_NEEDED 里出现的必须同名存在）
RENAME = {
    'libz.so.1.4': 'libz.so.1',
    'libbz2.so.1.0.8': 'libbz2.so.1.0',
    'libshaderc_shared.so': 'libshaderc.so',
    'libspirv-cross-c-shared.so': 'libspirv-cross.so',
}
# 没人依赖的整块丢掉，组件包只装闭包里的东西
DROP = {'libbrotlienc.so'}

def members(deb):
    raw = open(deb, 'rb').read()
    assert raw[:8] == b'!<arch>\n', deb
    pos, data = 8, None
    while pos + 60 <= len(raw):
        name = raw[pos:pos + 16].decode('ascii', 'replace').strip()
        size = int(raw[pos + 48:pos + 58].decode('ascii', 'replace').strip() or 0)
        if name.rstrip('/').startswith('data.tar'):
            data = raw[pos + 60:pos + 60 + size]
        pos += 60 + size + (size & 1)
    if data is None:
        raise SystemExit('%s not found: data.tar' % deb)
    for mode in ('r:xz', 'r:gz', 'r:'):
        try:
            return tarfile.open(fileobj=io.BytesIO(data), mode=mode)
        except Exception:
            pass
    raise SystemExit('%s unknown data.tar compression' % deb)

files = {}
for deb in sorted(os.listdir(work)):
    if not deb.endswith('.deb'):
        continue
    tf = members(os.path.join(work, deb))
    for m in tf.getmembers():
        if not m.isfile() or not re.search(r'lib[\w.+-]+\.so(\.[\d.]+)?$', m.name):
            continue
        base = os.path.basename(m.name)
        if base in DROP:
            continue
        name = RENAME.get(base, base)
        blob = tf.extractfile(m).read()
        if name in files and files[name] != blob:
            raise SystemExit('%s same name but different content in two packages' % name)
        files[name] = blob
        open(os.path.join(out, name), 'wb').write(blob)

manifest = {'abi': abi, 'files': sorted(
    ({'name': n, 'size': len(b), 'sha256': hashlib.sha256(b).hexdigest()}
     for n, b in files.items()), key=lambda e: e['name'])}
json.dump(manifest, open(os.path.join(out, 'manifest.json'), 'w'), ensure_ascii=False, indent=1)
zip_path = os.path.join(out, 'aurora-natives-%s.zip' % abi)
with zipfile.ZipFile(zip_path, 'w', zipfile.ZIP_DEFLATED) as z:
    for n in sorted(files):
        z.write(os.path.join(out, n), n)
    z.writestr('manifest.json', json.dumps(manifest, ensure_ascii=False, indent=1))
print('  %d libs -> %s (%d B)' % (len(files), os.path.basename(zip_path), os.path.getsize(zip_path)))
for n in sorted(files):
    print('   ', n, len(files[n]))
PY

echo "== 依赖与符号核对（有 NDK 的 llvm-readelf 才做）"
READELF="${READELF:-}"
if [ -z "$READELF" ]; then
    # env.sh 里的 ANDROID_HOME 是反斜杠形式，在 Git Bash 下不能直接拼 glob，先归一化。
    for root in "${ANDROID_NDK_HOME:-}" "${ANDROID_HOME:-}" "$HOME/AppData/Local/Android/Sdk"; do
        [ -n "$root" ] || continue
        root="${root//\\//}"
        for c in "$root"/toolchains/llvm/prebuilt/*/bin/llvm-readelf.exe \
                 "$root"/ndk/*/toolchains/llvm/prebuilt/*/bin/llvm-readelf.exe; do
            [ -x "$c" ] && READELF="$c" && break 2
        done
    done
fi
if [ -n "$READELF" ]; then
    # 任何一颗带上 glibc 的 soname 都说明混进了桌面产物，bionic 当场拒载。
    for so in "$OUT"/*.so*; do
        if "$READELF" -d "$so" 2>/dev/null | grep -qE 'libc\.so\.6|libpthread|librt\.so|libstdc\+\+\.so\.6'; then
            echo "  $(basename "$so") 有 glibc 依赖，不能用" >&2; exit 4
        fi
    done
    # 闭包完整性：DT_NEEDED 里既不能是系统没有的 glibc 名字，也必须要么在 Android
    # 系统库白名单里、要么本包里就有同名文件，否则运行时 dlopen 会以 "library not found" 死。
    SYSTEM_LIBS='libc.so libm.so libdl.so liblog.so libandroid.so libjnigraphics.so libEGL.so \
libGLESv1_CM.so libGLESv2.so libGLESv3.so libOpenSLES.so libaaudio.so libmediandk.so libz.so \
libstdc++.so libbase.so libclang_rt.builtins.so'
    for so in "$OUT"/*.so*; do
        for need in $("$READELF" -d "$so" 2>/dev/null | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p'); do
            case " $SYSTEM_LIBS " in *" $need "*) continue ;; esac
            [ -f "$OUT/$need" ] && continue
            echo "  $(basename "$so") 依赖 $need，但包里没这颗" >&2; exit 6
        done
    done
    echo "  闭包完整（$(ls "$OUT"/*.so* | wc -l) 颗内部自洽 + 系统库）"
    check() { # check <lib> <symbol>
        "$READELF" --dyn-syms "$OUT/$1" | grep -q "$2" && echo "  ok $1 → $2" \
            || { echo "  $1 里找不到 $2" >&2; exit 5; }
    }
    check libopenal.so alcCreateContext
    check libfreetype.so FT_Init_FreeType
    check libshaderc.so shaderc_compiler_initialize
    check libspirv-cross.so spvc_context_create
    check 'libz.so.1' inflate
    check 'libbz2.so.1.0' BZ2_bzDecompressInit
else
    echo "  跳过（没找到 llvm-readelf；设 READELF=<path> 可启用）"
fi

echo "完成：$OUT/aurora-natives-$ABI.zip"
