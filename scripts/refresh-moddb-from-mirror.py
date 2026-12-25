#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""45 侧：从 154 的公开镜像取中文名库，校验内容后用本机私钥签名发布。

为什么拆成两半：MC百科防火墙自 2026-12-08 起封了 45 的出口 IP，抓取只能在
154 上做；私钥只在 45，所以 154 产出的 .gz 是「无签名」的，必须由 45 拉回来
自己签。这样签名这道信任锚仍然只绑定 45。

代价是 45 会签署 154 提供的任意内容，所以签字前的校验要足够严：只接受符合
schema v2 的结构、逐条目检查类型和长度、时间戳必须比线上那份更新，否则宁可
保留旧库（旧库最差只是过期，坏库会直接影响精准匹配落到哪个模组）。
"""

import argparse
import gzip
import json
import os
import pwd
import grp
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request

UA = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36"
KINDS = {"mod", "modpack"}
CTRL = re.compile(r"[\x00-\x1f\x7f]")
MAX_ENTRIES = 300000


def log(msg):
    sys.stderr.write("%s\n" % msg)
    sys.stderr.flush()


def fetch(url, timeout=120):
    if not url.startswith("https://"):
        raise SystemExit("只接受 https 源：%s" % url)
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.read()


def load(raw):
    try:
        return json.loads(gzip.decompress(raw).decode("utf-8"))
    except Exception as exc:
        raise SystemExit("gzip/JSON 解析失败：%s" % exc)


def validate(db):
    if not isinstance(db, dict) or db.get("v") != 2:
        raise SystemExit("schema 版本不合规：v=%r" % (db.get("v") if isinstance(db, dict) else None))
    entries = db.get("entries")
    if not isinstance(entries, list):
        raise SystemExit("entries 不是数组")
    count = db.get("count")
    if not isinstance(count, int) or count < 5000:
        raise SystemExit("条目数异常：%r（门槛 5000）" % count)
    if count != len(entries):
        raise SystemExit("count=%d 与 entries=%d 不一致" % (count, len(entries)))
    if len(entries) > MAX_ENTRIES:
        raise SystemExit("条目数超过上限 %d" % MAX_ENTRIES)
    updated = db.get("updated")
    if not isinstance(updated, int) or updated < 1500000000 or updated > time.time() + 86400:
        raise SystemExit("updated 时间戳不合理：%r" % updated)
    seen = set()
    for i, e in enumerate(entries):
        if not isinstance(e, list) or len(e) != 4:
            raise SystemExit("第 %d 条结构不合规：%r" % (i, e))
        wid, cn, en, kind = e
        if not isinstance(wid, int) or wid <= 0:
            raise SystemExit("第 %d 条 wiki_id 非法：%r" % (i, wid))
        if kind not in KINDS:
            raise SystemExit("第 %d 条 kind 非法：%r" % (i, kind))
        if not isinstance(cn, str) or not cn or len(cn) > 300 or CTRL.search(cn):
            raise SystemExit("第 %d 条 cn 非法：%r" % (i, cn[:60] if isinstance(cn, str) else cn))
        # 百科上有约 2% 的条目没有英文名，`en` 允许为 null（启动器按缺省处理）
        if en is not None and (not isinstance(en, str) or not en or len(en) > 300 or CTRL.search(en)):
            raise SystemExit("第 %d 条 en 非法：%r" % (i, en[:60] if isinstance(en, str) else en))
        seen.add((wid, kind))
    if len(seen) < len(entries) * 0.9:
        raise SystemExit("重复条目过多：%d / %d" % (len(seen), len(entries)))
    return db


def live_updated(path):
    try:
        with gzip.open(path, "rb") as fh:
            return json.loads(fh.read().decode("utf-8")).get("updated", 0)
    except Exception:
        return 0


def run(argv, **kw):
    return subprocess.call(argv, stdout=kw.pop("stdout", subprocess.DEVNULL), **kw)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", default="https://mcdles.us.ci/download/moddb.json.gz")
    ap.add_argument("--site", default="/www/wwwroot/mc.qlm.org.cn")
    ap.add_argument("--dist", default="/www/wwwroot/aurora.qlm.org.cn/download")
    ap.add_argument("--key", default="/root/moddb-sign.key")
    ap.add_argument("--force", action="store_true", help="即使不比线上库更新也发布")
    args = ap.parse_args()

    log("拉取 %s" % args.src)
    raw = fetch(args.src)
    if len(raw) < 20000:
        raise SystemExit("响应过小：%d 字节" % len(raw))
    db = validate(load(raw))
    new_updated = db["updated"]
    old_updated = live_updated(os.path.join(args.site, "moddb.json.gz"))
    log("镜像库：count=%d updated=%d（%.1f 天前）；线上 updated=%d" % (
        db["count"], new_updated, (time.time() - new_updated) / 86400.0, old_updated))
    if new_updated <= old_updated and not args.force:
        log("镜像不比线上新，跳过发布")
        return 0

    if not os.path.exists(args.key):
        raise SystemExit("找不到签名私钥 %s" % args.key)
    gz = os.path.join(args.site, "moddb.json.gz")
    tmp = gz + ".new"
    tmpsig = tmp + ".sig"
    pubpath = tmp + ".pub"
    with open(tmp, "wb") as fh:
        fh.write(raw)
    os.chmod(tmp, 0o644)

    def cleanup():
        for p in (tmp, tmpsig, pubpath):
            try:
                os.unlink(p)
            except OSError:
                pass

    if run(["openssl", "pkey", "-in", args.key, "-pubout", "-out", pubpath]) != 0:
        cleanup()
        raise SystemExit("导出公钥失败")
    if run(["openssl", "dgst", "-sha256", "-sign", args.key, "-out", tmpsig, tmp]) != 0:
        cleanup()
        raise SystemExit("签名失败")
    if run(["openssl", "dgst", "-sha256", "-verify", pubpath, "-signature", tmpsig, tmp]) != 0:
        cleanup()
        raise SystemExit("本机复核签名失败，已放弃发布")

    pw, gr = pwd.getpwnam("www"), grp.getgrnam("www")
    stamp = time.strftime("%Y%m%d-%H%M")
    for target in (args.site, args.dist):
        base = os.path.join(target, "moddb.json.gz")
        if os.path.exists(base):
            bdir = "/root/moddb-backup"
            if not os.path.isdir(bdir):
                os.makedirs(bdir)
            run(["cp", "-a", base, os.path.join(bdir, "%s.%s" % (os.path.basename(target), stamp))])
            if os.path.exists(base + ".sig"):
                run(["cp", "-a", base + ".sig", os.path.join(bdir, "%s.sig.%s" % (os.path.basename(target), stamp))])
        for dst, src in ((base, tmp), (base + ".sig", tmpsig)):
            with open(src, "rb") as s, open(dst, "wb") as d:
                d.write(s.read())
            os.chmod(dst, 0o644)
            os.chown(dst, pw.pw_uid, gr.gr_gid)
        log("已发布 %s（%.1f KB，签名 %d 字节）" % (
            base, os.path.getsize(base) / 1024.0, os.path.getsize(base + ".sig")))
    cleanup()
    log("REFRESH-OK count=%d updated=%d" % (db["count"], new_updated))
    return 0


if __name__ == "__main__":
    sys.exit(main())
