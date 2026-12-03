#!/usr/bin/env python2
# -*- coding: utf-8 -*-
"""Aurora 中文名解析服务（mc.qlm.org.cn 后端）。

GET /resolve?q=背包  → JSON {"query","source","names":[...],"pairs":[...]}
GET /search?key=背包&page=1 → MC百科搜索页 HTML（兼容旧客户端，MCMOD_SEED 会话）

数据源两层：
  1. 种子库 mcmod-name-seed.json（MC百科分类目录未收录的知名模组），
     子串匹配稳定命中「旅行者背包」「精妙背包」等；
  2. MC百科搜索页（磁盘缓存 24h），「以查询词结尾优先」排序补长尾。

监听 127.0.0.1:8899，nginx 反代 /resolve 与 /search。
"""
import errno
import json
import os
import re
import sys
import time
import urllib
import urllib2

try:
    from BaseHTTPServer import HTTPServer, BaseHTTPRequestHandler
    from urlparse import urlparse, parse_qs
except ImportError:
    from http.server import HTTPServer, BaseHTTPRequestHandler
    from urllib.parse import urlparse, parse_qs

CACHE_DIR = "/var/cache/mcmod-search"
SEED_FILE = "/usr/local/bin/mcmod-name-seed.json"
TTL = 24 * 3600
COOKIE_FILE = os.path.join(CACHE_DIR, "MCMOD_SEED")
UA = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
MAX_PAGES = 3
MAX_NAMES = 8
ANCHOR_RE = re.compile(r"/class/(\d+)\.html\"")
CJK_RE = re.compile(u"[\u4e00-\u9fff]")

try:
    os.makedirs(CACHE_DIR)
except OSError as e:
    if e.errno != errno.EEXIST:
        raise


def load_seed():
    try:
        with open(SEED_FILE) as f:
            data = json.load(f)
        return [(e[0], e[1]) for e in data.get("entries", [])]
    except Exception:
        return []


SEED = load_seed()


def cache_path(name):
    if isinstance(name, unicode):
        name = name.encode("utf-8")
    safe = "".join(c if c.isalnum() else "_%x" % ord(c) for c in name[:96])
    return os.path.join(CACHE_DIR, safe + ".json")


def seed_matches(query):
    """种子库子串匹配：以查询词结尾优先，组内保持种子表顺序
    （人工按知名度排序，客户端只取前 8 个英文名做精准反查）。"""
    ends, contains = [], []
    for cn, en in SEED:
        if query and query in cn:
            if cn.endswith(query) and cn != query:
                ends.append((cn, en))
            else:
                contains.append((cn, en))
    return ends + contains


def get_cookie():
    try:
        with open(COOKIE_FILE) as f:
            return f.read().strip()
    except IOError:
        return ""


def save_cookie(seed):
    if seed:
        with open(COOKIE_FILE, "w") as f:
            f.write(seed)


def fetch_search(key, page, seed):
    # key 可能是 unicode，urlencode 需要 utf-8 字节串
    if isinstance(key, unicode):
        key = key.encode("utf-8")
    url = "https://search.mcmod.cn/s?" + urllib.urlencode(
        {"key": key, "site": "all", "filter": "0", "page": page})
    headers = {"User-Agent": UA, "Referer": "https://www.mcmod.cn/"}
    if seed:
        headers["Cookie"] = "MCMOD_SEED=" + seed
    try:
        resp = urllib2.urlopen(urllib2.Request(url, headers=headers), timeout=15)
    except Exception:
        return "", seed
    body = resp.read().decode("utf-8", "replace")
    new_seed = seed
    for line in resp.headers.headers:
        if "MCMOD_SEED=" in line:
            new_seed = line.split("MCMOD_SEED=")[1].split(";")[0].strip()
    return body, new_seed


def strip_tags(text):
    return re.sub(r"<[^>]+>", "", text)


def parse_names(html):
    """解析搜索结果：[(id, 中文名, 英文名)]，标题形如
    `[SBP] 精妙背包 (Sophisticated Backpacks)`（可能含 <em> 高亮）。"""
    out = []
    seen = set()
    for m in ANCHOR_RE.finditer(html):
        cid = int(m.group(1))
        end = html.find("</a>", m.end())
        if end < 0:
            continue
        seg = html[m.end():end]
        gt = seg.find(">")
        if gt < 0:
            continue
        title = strip_tags(seg[gt + 1:]).strip()
        if not title or not CJK_RE.search(title):
            continue
        cn, en = title, None
        lpar = title.rfind(u"(")
        if lpar > 0 and title.endswith(u")"):
            inner = title[lpar + 1:-1].strip()
            if inner and all(ord(c) < 128 for c in inner):
                cn, en = title[:lpar].strip(), inner
        if cn.startswith(u"[") and u"]" in cn:
            cn = cn.split(u"]", 1)[1].strip()
        if not cn or cid in seen:
            continue
        seen.add(cid)
        out.append((cid, cn, en))
    return out


def search_names(query):
    seed = get_cookie()
    entries = []
    seen = set()
    for page in range(1, MAX_PAGES + 1):
        html, seed = fetch_search(query, str(page), seed)
        save_cookie(seed)
        if "class/" not in html:
            continue
        for cid, cn, en in parse_names(html):
            if cid in seen:
                continue
            seen.add(cid)
            entries.append((cn, en))
    ranked = []
    for cn, en in entries:
        if cn.endswith(query) and cn != query:
            r = 0
        elif cn.startswith(query):
            r = 1
        else:
            r = 2
        ranked.append((r, len(cn), cn, en))
    ranked.sort()
    return [(cn, en) for _, _, cn, en in ranked]


def resolve(query):
    key = "resolve:" + query
    path = cache_path(key)
    try:
        st = os.stat(path)
        if time.time() - st.st_mtime < TTL:
            with open(path) as f:
                data = json.load(f)
            return data.get("source", ""), [(e[0], e[1]) for e in data.get("pairs", [])]
    except (OSError, ValueError):
        pass

    seed_hits = seed_matches(query)
    # 种子库已够 8 条（如「背包」）就跳过 MC百科抓取：少一次外网往返，
    # 结果也更稳定；不足时再实时搜索补长尾。
    search_hits = [] if len(seed_hits) >= MAX_NAMES else search_names(query)
    merged, seen = [], set()
    for cn, en in seed_hits + search_hits:
        if not en or en.lower() in seen:
            continue
        seen.add(en.lower())
        merged.append((cn, en))
    merged = merged[:MAX_NAMES]
    if seed_hits and search_hits:
        source = "both"
    elif seed_hits:
        source = "seed"
    else:
        source = "search"
    if merged:
        with open(path, "w") as f:
            json.dump({"source": source, "pairs": merged}, f)
    return source, merged


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        parsed = urlparse(self.path)
        qs = parse_qs(parsed.query)
        if parsed.path.startswith("/resolve"):
            query = (qs.get("q") or [""])[0].strip()
            if isinstance(query, str):
                query = query.decode("utf-8", "replace")
            if not query:
                self.respond_json(400, {"error": "missing q"})
                return
            source, pairs = resolve(query)
            self.respond_json(200, {
                "query": query,
                "source": source,
                "names": [en for _, en in pairs],
                "pairs": [{"cn": cn, "en": en} for cn, en in pairs],
            })
            return
        key = (qs.get("key") or [""])[0]
        page = (qs.get("page") or ["1"])[0] or "1"
        if not key:
            self.send_response(400)
            self.end_headers()
            self.wfile.write(b"missing key")
            return
        html, seed = fetch_search(key, page, get_cookie())
        save_cookie(seed)
        if "class/" in html:
            self.respond_html(html)
        else:
            self.respond_html(u"<html><body>upstream failed</body></html>")

    def respond_json(self, code, payload):
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def respond_html(self, html):
        body = html.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, fmt, *args):
        sys.stderr.write("mcmod-proxy: " + (fmt % args) + "\n")


if __name__ == "__main__":
    HTTPServer(("127.0.0.1", 8899), Handler).serve_forever()
