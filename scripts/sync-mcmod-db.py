#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""同步 MC百科 中文名数据库（模组 + 整合包），供 Aurora 启动器精准搜索。

抓取（页面按 page 参数翻页，标题自带「中文名 / English Name」）：

    https://www.mcmod.cn/modlist.html?page=N   模组全库（约 1033 页 / 33051 条）
    https://www.mcmod.cn/modpack.html?page=N  整合包（约 49 页 / 1541 条）

输出 gzip JSON（原子替换，启动器 MODDB_URLS 下载）：

    {"updated": <unix>, "source": "...", "count": N,
     "entries": [[wiki_id, 中文名, 英文名|null, "mod"|"modpack"], ...]}

用法：
    python3 sync-mcmod-db.py --out build/moddb.json.gz
    python3 sync-mcmod-db.py --out ... --cache /var/cache/aurora-moddb
    python3 sync-mcmod-db.py --mod-max-pages 5 --pack-max-pages 2   # 调试

页面缓存在 --cache 目录（默认脚本同级 .syncdb），默认 20 小时有效
（配合每日定时器真正每天刷新）；加 --refresh 强制重抓。失败页超过 2%
时放弃写入，保留旧库；条目总数低于 5000 同样视为异常不写入。抓到
mcmod.cn 的封禁提示页（HTTP 200 + 「已被系统封禁」）直接退出，不空跑
剩下上千页——45 就是 2026-12-08 被 ban 后每天在日志里刷 "short response"。

同时用 `openssl dgst -sha256 -sign` 生成 `<out>.sig`（ECDSA P-256/SHA-256）。
启动器 `src-tauri/src/moddb.rs` 内置对应公钥，验签不过的源会被跳过；私钥只在
发布机（45 的 /root/moddb-sign.key，0600），仓库里没有。缺私钥或签名失败只
警告、不影响库本身发布（宁可暂时退回无签名也不要停更）。镜像
（aurora.qlm.org.cn/download、mcdles.us.ci/download）要连 `.sig` 一起同步，
镜像缺签名只是退回无签名，不会报错。
"""
import argparse
import gzip
import html as html_mod
import json
import os
import re
import subprocess
import sys
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor

BASE = "https://www.mcmod.cn"
# 不带自报家门的后缀：站方防火墙把「UA异常」列为封禁原因之一，之前那个
# "... AuroraLauncher-moddb-sync" 尾巴正好撞在枪口上（45 于 2026-12-08 被封）。
UA = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
# mcmod.cn 的封禁提示页（HTTP 200，正文几十字节）。
BAN_MARK = "已被系统封禁"
CACHE_TTL = 20 * 3600
# 全库约 1082 页，单线程 0.6s 间隔 ≈ 1 req/s，跑完约半小时。比原先的
# 2 线程 × 0.25s（≈ 4 req/s）慢，但那正是触发封禁的速率。
DELAY = 0.6
WORKERS = 1
ENTRY_RE = re.compile(
    r'<p class="name"><a href="/(?:class|modpack)/(\d+)\.html"[^>]*>(.*?)</a></p>\s*'
    r'<p class="ename"><a[^>]*>(.*?)</a></p>',
    re.S,
)
PAGES_RE = re.compile(r"当前\s*\d+\s*/\s*([\d,]+)\s*页")
TAG_RE = re.compile(r"<[^>]+>")
# 标题前缀标签：[IC2] 工业时代2 / [PJA] 宝可梦：轻快之旅 —— 匹配前去掉，
# 否则「工业时代2」这类精确查询只能拿到包含分而非完全相等分。
TAG_PREFIX_RE = re.compile(u"^\\[[^\\]]{1,16}\\]\\s*")
CJK_RE = re.compile(u"[\u3400-\u9fff]")

SOURCES = [
    ("mod", BASE + "/modlist.html"),
    ("modpack", BASE + "/modpack.html"),
]


def clean(text):
    text = TAG_RE.sub("", text)
    text = html_mod.unescape(text)
    text = text.replace(u"\xa0", " ").strip()
    return re.sub(r"\s+", " ", text)


def fetch(url, cache_path, refresh, attempts=3):
    if not refresh and os.path.exists(cache_path):
        if time.time() - os.path.getmtime(cache_path) < CACHE_TTL:
            with open(cache_path, encoding="utf-8", errors="replace") as f:
                text = f.read()
            if len(text) > 1000 and BAN_MARK not in text:
                return text
    last = None
    for attempt in range(attempts):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": UA})
            with urllib.request.urlopen(req, timeout=25) as resp:
                text = resp.read().decode("utf-8", "replace")
            if BAN_MARK in text:
                # 封禁页是 200 + 短正文。不立刻停手的话，剩下上千页每页都要
                # 重试三轮，日志里只留下一串 "short response"，看不出是被封了。
                print("本机 IP 已被 mcmod.cn 防火墙封禁（%s）；"
                      "换出口 IP 或向站方申请解封后重试。" % url, file=sys.stderr)
                sys.exit(3)
            if len(text) > 1000:
                with open(cache_path, "w", encoding="utf-8") as f:
                    f.write(text)
                time.sleep(DELAY)
                return text
            last = "short response"
        except SystemExit:
            raise
        except Exception as exc:  # noqa: BLE001 - 网络抖动重试
            last = str(exc)
            time.sleep(1.5 * (attempt + 1))
    print("  fetch failed: %s (%s)" % (url, last), file=sys.stderr)
    return None


def parse_entries(text, kind):
    out = []
    for mid, cn, en in ENTRY_RE.findall(text):
        cn = clean(cn)
        stripped = TAG_PREFIX_RE.sub("", cn).strip()
        if stripped:
            cn = stripped
        if not cn or not CJK_RE.search(cn):
            continue
        en = clean(en)
        out.append((int(mid), cn, (en or None), kind))
    return out


def crawl(kind, list_url, cache_dir, refresh, max_pages, workers):
    first_path = os.path.join(cache_dir, "%s-1.html" % kind)
    first = fetch(list_url + "?page=1", first_path, refresh)
    if first is None:
        sys.exit("无法访问 %s" % list_url)
    m = PAGES_RE.search(first)
    pages = int(m.group(1).replace(",", "")) if m else 1
    if max_pages:
        pages = min(pages, max_pages)
    print("%s: %d 页" % (kind, pages))

    entries = {}
    for e in parse_entries(first, kind):
        entries[(e[3], e[0])] = e
    failed = []

    def work(page):
        path = os.path.join(cache_dir, "%s-%d.html" % (kind, page))
        text = fetch("%s?page=%d" % (list_url, page), path, refresh)
        return page, text

    todo = range(2, pages + 1)
    with ThreadPoolExecutor(max_workers=workers) as pool:
        for i, (page, text) in enumerate(pool.map(work, todo)):
            if text is None:
                failed.append(page)
            else:
                for e in parse_entries(text, kind):
                    entries[(e[3], e[0])] = e
            if (i + 1) % 100 == 0:
                print("  %s 进度 %d/%d（失败 %d）" % (kind, i + 1, pages - 1, len(failed)))

    # 第一轮失败页串行重试（降低并发后 WAF 限流通常已恢复）
    if failed:
        print("%s: 串行重试 %d 个失败页" % (kind, len(failed)))
        still = []
        for page in failed:
            path = os.path.join(cache_dir, "%s-%d.html" % (kind, page))
            text = fetch("%s?page=%d" % (list_url, page), path, False)
            if text is None:
                still.append(page)
            else:
                for e in parse_entries(text, kind):
                    entries[(e[3], e[0])] = e
        failed = still

    if len(failed) > max(3, int(pages * 0.02)):
        sys.exit("%s 失败页 %d/%d 过多，放弃写入" % (kind, len(failed), pages))
    print("%s: 解析 %d 条（失败页 %d）" % (kind, len(entries), len(failed)))
    return list(entries.values())


def sign_db(path, key):
    """给产物附 ECDSA P-256 / SHA-256 签名（`<path>.sig`）。

    启动器 `src-tauri/src/moddb.rs` 内置对应公钥，验签不过的源会被跳过，
    所以签名挡住的是「TLS 之外」的篡改：服务端被入侵、CA 误签、镜像被人换包。
    私钥只在发布机上（45 的 /root/moddb-sign.key，0600），不进仓库。
    签名失败只警告——库本身照常发布，宁可暂时退回无签名也不要停更。
    """
    if not os.path.exists(key):
        print("警告：签名私钥 %s 不存在，本次不生成 .sig" % key, file=sys.stderr)
        return False
    tmp = path + ".sig.tmp"
    try:
        if os.path.exists(tmp):
            os.remove(tmp)
        rc = subprocess.call(["openssl", "dgst", "-sha256", "-sign", key,
                              "-out", tmp, path])
        if rc != 0 or not os.path.exists(tmp):
            raise OSError("openssl 退出码 %s" % rc)
        os.chmod(tmp, 0o644)
        os.replace(tmp, path + ".sig")
    except Exception as exc:  # noqa: BLE001 - 签名失败不该阻断发布
        print("警告：签名失败（%s），本次不生成 .sig" % exc, file=sys.stderr)
        if os.path.exists(tmp):
            os.remove(tmp)
        return False
    print("签名：%s（%d 字节）" % (path + ".sig", os.path.getsize(path + ".sig")))
    return True


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", default=os.path.join(here, "..", "build", "moddb.json.gz"))
    parser.add_argument("--cache", default=os.path.join(here, ".syncdb"))
    parser.add_argument("--refresh", action="store_true")
    parser.add_argument("--key", default="/root/moddb-sign.key",
                        help="ECDSA 私钥路径（openssl dgst -sign）")
    parser.add_argument("--no-sign", action="store_true")
    parser.add_argument("--mod-max-pages", type=int, default=0)
    parser.add_argument("--pack-max-pages", type=int, default=0)
    parser.add_argument("--workers", type=int, default=WORKERS)
    args = parser.parse_args()

    os.makedirs(args.cache, exist_ok=True)
    out = os.path.abspath(args.out)
    os.makedirs(os.path.dirname(out), exist_ok=True)

    entries = []
    limits = {"mod": args.mod_max_pages, "modpack": args.pack_max_pages}
    for kind, list_url in SOURCES:
        entries.extend(crawl(kind, list_url, args.cache, args.refresh,
                             limits[kind], args.workers))

    # 正常量级：模组 3.3 万 + 整合包 1.5 千。掉到几千以下说明页面结构变了
    # 或整批拿的是拦截页，这种库发出去会让精准搜索大面积失效，不如保留旧库。
    if len(entries) < 5000:
        sys.exit("条目数异常（%d），放弃写入" % len(entries))

    entries.sort(key=lambda e: (e[3] != "mod", e[0]))
    payload = {
        "v": 2,
        "updated": int(time.time()),
        "source": "mcmod.cn modlist + modpack list",
        "count": len(entries),
        "entries": [[e[0], e[1], e[2], e[3]] for e in entries],
    }
    raw = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    tmp = out + ".tmp"
    with open(tmp, "wb") as f:
        f.write(gzip.compress(raw, 9))
    os.chmod(tmp, 0o644)
    os.replace(tmp, out)
    print("完成：%d 条（mod %d / modpack %d）→ %s（%d 字节）" % (
        len(entries),
        sum(1 for e in entries if e[3] == "mod"),
        sum(1 for e in entries if e[3] == "modpack"),
        out, os.path.getsize(out),
    ))


if __name__ == "__main__":
    main()
