#!/usr/bin/env python3
"""【已弃用】构建 Aurora 模组中文名数据库（旧版：仅分类 24 一个子类）。

新流程用 `scripts/sync-mcmod-db.py`（模组全库 modlist + 整合包 + kind 字段，
服务端每日定时同步）。本脚本保留作历史参考，不再更新。

原始说明：构建 Aurora 模组中文名数据库（自建，来源 MC百科公开分类目录）。

抓取 https://www.mcmod.cn/class/category/24-{page}.html（模组分类，每页约
115 条，标题自带「中文名 (English Name)」），生成压缩 JSON：

    build/moddb.json.gz  {"updated": <unix>, "count": N, "entries": [[id, cn, en], ...]}

事实性元数据（名称与 id 映射）仅作搜索索引用途，数据版权归 MC百科所有；
运行约 10-25 分钟，可随时中断重跑（进度缓存在 .dbcache/）。
"""

import gzip
import json
import re
import sys
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BASE = Path(__file__).resolve().parent.parent
CACHE = BASE / "scripts" / ".dbcache"
OUT = BASE / "build" / "moddb.json.gz"
UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AuroraLauncher-moddb-builder"
DELAY = 0.18
TITLE_RE = re.compile(
    r'class/(\d+)\.html"[^>]*>([^<]+)</a>', re.S
)
CJK = re.compile(r"[\u3400-\u9fff\u4e00-\u9fff]")


def fetch(page: int) -> str | None:
    url = f"https://www.mcmod.cn/class/category/24-{page}.html"
    for attempt in range(3):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": UA})
            with urllib.request.urlopen(req, timeout=25) as resp:
                return resp.read().decode("utf-8", "replace")
        except Exception as exc:  # noqa: BLE001 - 网络抖动重试
            time.sleep(1.5 * (attempt + 1))
            last = exc
    print(f"page {page} failed: {last}", file=sys.stderr)
    return None


def parse_titles(html: str):
    out = []
    for mid, title in TITLE_RE.findall(html):
        title = re.sub(r"\s+", " ", title).strip()
        if not CJK.search(title):
            continue  # 没有中文名的条目对中文精准匹配无价值
        out.append((int(mid), title))
    return out


def split_title(title: str) -> tuple[str, str | None]:
    """`[标签] 中文名 (English Name)` → (中文名, 英文名)。"""
    en = None
    m = re.search(r"\(([^()]+)\)\s*$", title)
    if m:
        en = m.group(1).strip() or None
        title = title[: m.start()].strip()
    title = re.sub(r"^\[[^\]]*\]\s*", "", title).strip()  # 去掉 [缩写] 前缀
    return title, en


def main() -> None:
    CACHE.mkdir(exist_ok=True)
    OUT.parent.mkdir(exist_ok=True)

    first = fetch(1)
    if first is None:
        sys.exit("无法访问 MC百科分类页")
    pages = sorted(int(p) for p in set(re.findall(r"category/24-(\d+)\.html", first)))
    max_page = pages[-1] if pages else 1
    print(f"分类共 {max_page} 页")

    entries: dict[int, tuple[str, str | None]] = {}
    todo = []
    for page in range(1, max_page + 1):
        cached = CACHE / f"p{page}.html"
        if cached.exists() and cached.stat().st_size > 1000:
            continue
        todo.append(page)

    print(f"待抓取 {len(todo)} 页（其余命中缓存）")
    lock_write = __import__("threading").Lock()

    def work(page: int):
        html = fetch(page)
        if html is None:
            return
        (CACHE / f"p{page}.html").write_text(html, encoding="utf-8")
        time.sleep(DELAY)

    with ThreadPoolExecutor(max_workers=3) as pool:
        for i, _ in enumerate(pool.map(work, todo)):
            if (i + 1) % 50 == 0:
                print(f"进度 {i + 1}/{len(todo)}")

    for cached in CACHE.glob("p*.html"):
        for mid, title in parse_titles(cached.read_text(encoding="utf-8", errors="replace")):
            cn, en = split_title(title)
            if cn:
                entries[mid] = (cn, en)

    payload = {
        "updated": int(time.time()),
        "source": "mcmod.cn class directory (category 24)",
        "count": len(entries),
        "entries": sorted(
            ([mid, cn, en] for mid, (cn, en) in entries.items()), key=lambda x: x[0]
        ),
    }
    raw = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    OUT.write_bytes(gzip.compress(raw, 9))
    print(f"完成：{len(entries)} 条 → {OUT}（{OUT.stat().st_size} 字节）")


if __name__ == "__main__":
    main()
