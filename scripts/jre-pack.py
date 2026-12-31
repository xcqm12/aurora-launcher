#!/usr/bin/env python3
# 把 Termux 的 openjdk deb 重打包成 Aurora 安卓运行层能直接下载解包的 zip。
# 只依赖标准库：Packages.gz -> deb(ar) -> data.tar.xz(tarfile/lzma) -> zip。
# 产物布局刻意保持 JDK 原样的目录形状（bin/java 留作 JLI 推导 java.home 的占位文件），
# 并把依赖库单独收进 libs/，方便 App 侧只挂两条 dlopen 搜索路径。
import gzip
import hashlib
import io
import json
import lzma
import os
import re
import struct
import sys
import tarfile
import urllib.request
import zipfile

BASE = "https://mirrors.tuna.tsinghua.edu.cn/termux/apt/termux-main/"
WORK = os.environ.get("AURORA_JRE_WORK", r"C:\aurora-android\jre")
OUT = os.path.join(WORK, "out")
# Termux 的包名带大版本号（openjdk-17 / openjdk-21 / openjdk-25 同时在仓库里），
# 换版本只改这里：AURORA_JDK=openjdk-25 python scripts/jre-pack.py aarch64
JDK = os.environ.get("AURORA_JDK", "openjdk-21")
JAVA_MAJOR = int(re.search(r"openjdk-(\d+)", JDK).group(1))
DEPS = [
    "libiconv",
    "libjpeg-turbo",
    "zlib",
    "littlecms",
    "libandroid-shmem",
    "libandroid-spawn",
    "libandroid-sysv-semaphore",
    "alsa-lib",
    "libc++",
]
# 解包目录 -> 改写后的 DT_RUNPATH。必须是 $ORIGIN 开头的相对形式，且总长度（含分隔符）
# 不能超过原 Termux 字符串的字节数，因为只能在 .dynstr 原位覆盖，不能挪动表。
RUNPATH_VALUES = {
    "libs": "$ORIGIN",
    "java/lib": "$ORIGIN:$ORIGIN/../../libs:$ORIGIN/server",
    "java/lib/server": "$ORIGIN:$ORIGIN/../../../libs:$ORIGIN/..",
}
# 运行层用不到的东西，直接不进 zip。
DROP_PARTS = re.compile(
    r"/(jmods|demo|man|include|static)/|/(src\.zip|ct\.sym|.*\.diz|.*\.h)$", re.I
)


def log(msg):
    print(msg, flush=True)


def index_for(arch):
    path = os.path.join(WORK, f"pk-{arch}.gz")
    if not os.path.exists(path):
        urllib.request.urlretrieve(
            f"{BASE}dists/stable/main/binary-{arch}/Packages.gz", path
        )
    text = gzip.decompress(open(path, "rb").read()).decode("utf-8", "replace")
    out = {}
    for block in text.split("\n\n"):
        fields = dict(
            re.findall(
                r"^(Package|Version|Filename|SHA256|Size|Depends):\s*(.+)$", block, re.M
            )
        )
        name = fields.get("Package")
        if name:
            out.setdefault(name, fields)
    return out


def fetch(url, dest, want_sha):
    if os.path.exists(dest):
        digest = sha256_file(dest)
        if digest == want_sha:
            log(f"  cached {os.path.basename(dest)}")
            return
        log(f"  stale {os.path.basename(dest)}, redownload")
    tmp = dest + ".part"
    with urllib.request.urlopen(url, timeout=600) as resp, open(tmp, "wb") as fh:
        while True:
            chunk = resp.read(1 << 20)
            if not chunk:
                break
            fh.write(chunk)
    digest = sha256_file(tmp)
    if digest != want_sha:
        os.remove(tmp)
        raise SystemExit(f"SHA256 mismatch for {url}: {digest} != {want_sha}")
    os.replace(tmp, dest)
    log(f"  ok {os.path.basename(dest)} ({os.path.getsize(dest) / 1048576:.1f} MiB)")


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def ar_entries(blob):
    """ar 归档：`!<arch>` + 一串 60 字节头 + 内容（2 字节对齐）。"""
    if blob[:8] != b"!<arch>\n":
        raise SystemExit("not a debian ar archive")
    pos = 8
    while pos + 60 <= len(blob):
        header = blob[pos : pos + 60]
        pos += 60
        name = header[0:16].decode("ascii", "replace").rstrip()
        size = int(header[48:58].decode("ascii").strip())
        data = blob[pos : pos + size]
        pos += size + (size & 1)
        yield name, data


def data_tar(deb_path):
    with open(deb_path, "rb") as fh:
        blob = fh.read()
    for name, payload in ar_entries(blob):
        if name.startswith("data.tar"):
            if name.endswith(".xz"):
                payload = lzma.decompress(payload)
            elif name.endswith(".gz"):
                payload = gzip.decompress(payload)
            return io.BytesIO(payload)
    raise SystemExit(f"{deb_path}: no data.tar.*")


def vaddr_to_offset(phdrs, vaddr):
    for p_off, p_vaddr, p_filesz in phdrs:
        if p_vaddr <= vaddr < p_vaddr + p_filesz:
            return p_off + (vaddr - p_vaddr)
    return None


def runpath_pos(blob):
    """返回 (DT_RUNPATH 字符串的文件偏移, 原串长度)，没有 RUNPATH 时返回 None。"""
    if blob[:4] != b"\x7fELF":
        return None
    is64 = blob[4] == 2
    if is64:
        e_phoff = struct.unpack_from("<Q", blob, 0x20)[0]
        e_phentsize, e_phnum = struct.unpack_from("<HH", blob, 0x36)
        fmt, o_off, o_vaddr, o_filesz = "<Q", 8, 16, 32
        esz, tag_fmt = 16, "<qQ"
    else:
        e_phoff = struct.unpack_from("<I", blob, 0x1C)[0]
        e_phentsize, e_phnum = struct.unpack_from("<HH", blob, 0x2A)
        fmt, o_off, o_vaddr, o_filesz = "<I", 4, 8, 16
        esz, tag_fmt = 8, "<iI"
    phdrs = []
    dyn = None
    for i in range(e_phnum):
        off = e_phoff + i * e_phentsize
        p_type = struct.unpack_from("<I", blob, off)[0]
        p_off = struct.unpack_from(fmt, blob, off + o_off)[0]
        p_vaddr = struct.unpack_from(fmt, blob, off + o_vaddr)[0]
        p_filesz = struct.unpack_from(fmt, blob, off + o_filesz)[0]
        if p_type == 2:
            dyn = p_off  # PT_DYNAMIC 的 p_offset 就是动态表在文件里的位置
        elif p_type == 1:
            phdrs.append((p_off, p_vaddr, p_filesz))
    if dyn is None:
        return None
    strtab = None
    runpath = None
    for k in range(256):
        tag, val = struct.unpack_from(tag_fmt, blob, dyn + k * esz)
        if tag == 0:
            break
        if tag == 5:  # DT_STRTAB：下面的字符串值都是相对它+offset，不是绝对地址
            strtab = val
        elif tag in (29, 15):  # DT_RUNPATH / DT_RPATH
            runpath = val
    if runpath is None or strtab is None:
        return None
    base = vaddr_to_offset(phdrs, strtab)
    if base is None:
        return None
    pos = base + runpath
    end = blob.find(b"\0", pos)
    if end < 0 or end - pos > 512:
        return None
    return pos, end - pos


def patch_runpath(members):
    """把写死的 Termux 绝对路径换成 $ORIGIN 相对路径。

    App 进程里 LD_LIBRARY_PATH 是启动时就固定的，运行期 setenv 基本无效；让每个 .so 自带
    正确的搜索路径，比在 Rust 侧猜 linker 行为可靠得多，也省掉 FCL 改 /proc/self/environ 那套。
    """
    rewritten = 0
    bare = []
    unexpected = set()
    for path in list(members):
        if ".so" not in path:
            continue
        blob = bytearray(members[path])
        found = runpath_pos(blob)
        if not found:
            if b"\x7fELF" == blob[:4]:
                bare.append(path)
            continue
        pos, budget = found
        old = bytes(blob[pos : pos + budget])
        if not old.startswith((b"/", b"$", b".")):
            log(f"  ?? {path} RUNPATH 看起来不是路径，跳过：{old[:40]!r}")
            continue
        bucket = os.path.dirname(path)
        # 依赖实体都收在 zip 根的 libs/，JDK 自己的库按 JDK 原样分目录，所以逐目录给
        # 一组 $ORIGIN 相对路径；server/ 里的 libjvm 要能看到 java/lib，反之亦然。
        value = RUNPATH_VALUES.get(bucket)
        if value is None:
            value = "$ORIGIN:" + "../" * (bucket.count("/") + 1) + "libs"
            unexpected.append(bucket)
        if len(value) > budget:
            log(f"  !! {path} RUNPATH 余量不足（{budget}<{len(value)}），保持原值")
            continue
        patch = value.encode() + b"\0" * (budget + 1 - len(value))
        blob[pos : pos + budget + 1] = patch
        members[path] = bytes(blob)
        rewritten += 1
    if unexpected:
        log(f"  注意：未预期的库目录 {sorted(unexpected)}，用通用回退值")
    if bare:
        log(f"  注意：{len(bare)} 个 ELF 没有 RUNPATH，需靠绝对路径预加载：{bare[:6]}")
    return rewritten


def collect(arch, out_name):
    os.makedirs(os.path.join(WORK, "dl", arch), exist_ok=True)
    os.makedirs(OUT, exist_ok=True)
    index = index_for(arch)
    wanted = [(JDK, "java")] + [(dep, "libs") for dep in DEPS if dep in index]
    # javaVersion 用 deb 版本号去掉 debian revision（21 那条就是这么标的：21.0.13.1）。
    jdk_version = re.sub(r"-[^-]+$", "", index.get(JDK, {}).get("Version", ""))
    members = {}  # zip 内路径 -> bytes
    links = {}  # soname 别名 -> 实体文件名（跨包，最后统一解析）
    for pkg, bucket in wanted:
        fields = index.get(pkg)
        if not fields:
            log(f"  !! {pkg} 不在 {arch} 仓库里，跳过")
            continue
        rel = fields["Filename"].lstrip("./")
        deb = os.path.join(WORK, "dl", arch, os.path.basename(rel))
        log(f"[{arch}] {pkg}")
        fetch(BASE + rel, deb, fields["SHA256"])
        tf = tarfile.open(fileobj=data_tar(deb))
        for member in tf.getmembers():
            path = member.name
            if DROP_PARTS.search(path):
                continue
            if member.issym():
                # deb 里的 soname 别名（libz.so.1 -> libz.so.1.4）是 lnk 条目。zip 解出来
                # 不指望软链接还在，所以先记下，等所有真实文件收完再复制成同目录的同名成员。
                alias = os.path.basename(path)
                if not (alias.endswith(".so") or ".so." in alias):
                    continue
                if bucket == "java":
                    match = re.search(r"/usr/lib/jvm/[^/]+/(.*)$", path)
                else:
                    match = re.search(r"/usr/lib/(.*\.so.*)$", path)
                if match:
                    links[os.path.basename(match.group(1))] = os.path.basename(
                        member.linkname
                    )
                continue
            if not member.isfile():
                continue
            if bucket == "java":
                match = re.search(r"/usr/lib/jvm/[^/]+/(.*)$", path)
                if not match:
                    continue
                target = f"java/{match.group(1)}"
            else:
                match = re.search(r"/usr/lib/(.*\.so.*)$", path)
                if not match:
                    continue
                target = f"libs/{match.group(1)}"
            handle = tf.extractfile(member)
            members[target] = handle.read()
    # 软链接目标（soname）在 tar 里是 lnk，上面只收了 regular file，
    # Termux 的库文件名本身带完整 soname，这里不需要额外补链。
    by_base = {}
    for member_path in members:
        by_base.setdefault(os.path.basename(member_path), member_path)
    for _ in range(4):
        resolved = False
        for alias, target in links.items():
            if alias in by_base:
                continue
            src = by_base.get(target)
            if src is None:
                continue
            alias_path = f"{os.path.dirname(src)}/{alias}"
            members[alias_path] = members[src]
            by_base[alias] = alias_path
            resolved = True
        if not resolved:
            break
    patched = patch_runpath(members)
    dangling = sorted(a for a in links if a not in by_base)
    if dangling:
        log(f"[{arch}] !! 别名找不到实体，可能 dlopen 失败：{dangling}")
    out_path = os.path.join(OUT, out_name)
    with zipfile.ZipFile(out_path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for name in sorted(members):
            info = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
            info.external_attr = 0o755 << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            zf.writestr(info, members[name])
    size = os.path.getsize(out_path)
    digest = sha256_file(out_path)
    log(f"[{arch}] RUNPATH 改写 {patched} 个库")
    log(f"[{arch}] -> {out_path}  {size / 1048576:.1f} MiB  sha256={digest}  files={len(members)}")
    return {
        "abi": arch,
        "java": JAVA_MAJOR,
        "javaVersion": jdk_version,
        "zip": out_name,
        "bytes": size,
        "sha256": digest,
        "files": len(members),
    }


def main():
    os.makedirs(WORK, exist_ok=True)
    records = []
    for arch in sys.argv[1:] or ["aarch64", "arm"]:
        records.append(collect(arch, f"aurora-android-jre-{JAVA_MAJOR}-{arch}.zip"))
    with open(os.path.join(OUT, "index-part.json"), "w", encoding="utf-8") as fh:
        json.dump(records, fh, ensure_ascii=False, indent=2)
    log(json.dumps(records, ensure_ascii=False))


if __name__ == "__main__":
    main()
