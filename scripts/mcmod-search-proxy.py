#!/usr/bin/env python2
# -*- coding: utf-8 -*-
"""Aurora 中文名解析服务（mc.qlm.org.cn 后端）。

GET /resolve?q=背包  → JSON {"query","source","names":[...],"pairs":[...]}
GET /search?key=背包&page=1 → MC百科搜索页 HTML（兼容旧客户端，MCMOD_SEED 会话）

数据源两层：
  1. 种子库 mcmod-name-seed.json（MC百科分类目录未收录的知名模组），
     子串匹配稳定命中「旅行者背包」「精妙背包」等；
  2. MC百科搜索页（缓存 24h），「以查询词结尾优先」排序补长尾。

缓存持久化：Redis（127.0.0.1:6379，AOF+RDB 双持久化）为主层，磁盘
/var/cache/mcmod-search 为回退——Redis 挂了服务照常工作，Redis 正常
时重启/重建不丢缓存。连接失败静默回退，不构成可用性依赖。

监听 127.0.0.1:8899，nginx 反代 /resolve 与 /search。
"""
import errno
import json
import os
import re
import socket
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
REDIS_HOST, REDIS_PORT = "127.0.0.1", 6379
UA = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
MAX_PAGES = 3
MAX_NAMES = 8
ANCHOR_RE = re.compile(r"/class/(\d+)\.html\"")
CJK_RE = re.compile(u"[\u4e00-\u9fff]")


class MiniRedis(object):
    """python2 零依赖 RESP 客户端（仅本机 127.0.0.1，无鉴权）。
    连接失败一律返回 None，服务回退磁盘缓存——Redis 只做加速与持久化，
    不是可用性依赖。"""

    def __init__(self):
        self.sock = None
        self.file = None

    def _connect(self):
        try:
            s = socket.create_connection((REDIS_HOST, REDIS_PORT), timeout=2)
            self.sock = s
            self.file = s.makefile("rb")
            return s
        except Exception:
            self.sock = None
            self.file = None
            return None

    def cmd(self, *parts):
        for _attempt in (0, 1):
            if not self.sock and not self._connect():
                return None
            try:
                out = "*" + str(len(parts)) + "\r\n"
                for p in parts:
                    if isinstance(p, unicode):
                        p = p.encode("utf-8")
                    elif not isinstance(p, str):
                        p = str(p)
                    out += "$" + str(len(p)) + "\r\n" + p + "\r\n"
                self.sock.sendall(out)
                return self._read_reply()
            except Exception:
                try:
                    self.sock.close()
                except Exception:
                    pass
                self.sock = None
                self.file = None
        return None

    def _read_reply(self):
        f = self.file
        line = f.readline()
        if not line:
            raise RuntimeError("empty reply")
        t, rest = line[:1], line[1:-2]
        if t == "$":
            n = int(rest)
            if n == -1:
                return None
            data = f.read(n + 2)[:-2]
            return data.decode("utf-8", "replace")
        if t == "+":
            return rest
        if t == "-":
            raise RuntimeError(rest)
        if t == ":":
            return int(rest)
        if t == "*":
            n = int(rest)
            if n == -1:
                return []
            return [self._read_reply() for _ in range(n)]
        raise RuntimeError("bad reply %r" % t)


REDIS = MiniRedis()


def redis_get(key):
    """命中返回 unicode 值，未命中/Redis 不可用返回 None。"""
    try:
        return REDIS.cmd("GET", key)
    except Exception:
        return None


def redis_setex(key, ttl, value):
    try:
        REDIS.cmd("SET", key, value, "EX", str(ttl))
    except Exception:
        pass


def redis_set(key, value):
    try:
        REDIS.cmd("SET", key, value)
    except Exception:
        pass

try:
    os.makedirs(CACHE_DIR)
except OSError as e:
    if e.errno != errno.EEXIST:
        raise


KINDS = ("mod", "modpack", "resourcepack", "datapack", "shader")


def load_seed():
    """种子条目 [中文, 英文] 或 [中文, 英文, 类型]，类型缺省 mod。"""
    try:
        with open(SEED_FILE) as f:
            data = json.load(f)
        out = []
        for e in data.get("entries", []):
            if len(e) >= 2:
                kind = e[2] if len(e) > 2 else u"mod"
                out.append((e[0], e[1], kind))
        return out
    except Exception:
        return []


SEED = load_seed()


def cache_path(name):
    if isinstance(name, unicode):
        name = name.encode("utf-8")
    safe = "".join(c if c.isalnum() else "_%x" % ord(c) for c in name[:96])
    return os.path.join(CACHE_DIR, safe + ".json")


def seed_matches(query, kind):
    """种子库子串匹配：以查询词结尾优先，组内保持种子表顺序
    （人工按知名度排序，客户端只取前 8 个英文名做精准反查）。"""
    ends, contains = [], []
    for cn, en, entry_kind in SEED:
        if kind and entry_kind != kind:
            continue
        if query and query in cn:
            if cn.endswith(query) and cn != query:
                ends.append((cn, en, entry_kind))
            else:
                contains.append((cn, en, entry_kind))
    return ends + contains


def get_cookie():
    # Redis 优先（持久化，服务/重启后仍在），磁盘为回退
    val = redis_get("mcmseed")
    if val and val.strip():
        return val.strip()
    try:
        with open(COOKIE_FILE) as f:
            return f.read().strip()
    except IOError:
        return ""


def save_cookie(seed):
    if seed:
        redis_set("mcmseed", seed)
        try:
            with open(COOKIE_FILE, "w") as f:
                f.write(seed)
        except IOError:
            pass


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


def resolve(query, kind):
    key = "resolve:%s:%s" % (kind, query)
    path = cache_path(key)
    # 1) Redis（持久化：AOF+RDB，重启不丢）
    cached = redis_get("r:" + key)
    if cached:
        try:
            data = json.loads(cached)
            pairs = [(p[0], p[1], p[2] if len(p) > 2 else u"mod")
                     for p in data.get("pairs", [])]
            if pairs:
                return data.get("source", ""), pairs
        except ValueError:
            pass
    # 2) 磁盘缓存回退（Redis 不可用时的历史数据）
    try:
        st = os.stat(path)
        if time.time() - st.st_mtime < TTL:
            with open(path) as f:
                data = json.load(f)
            pairs = [(p[0], p[1], p[2] if len(p) > 2 else u"mod")
                     for p in data.get("pairs", [])]
            if pairs:
                return data.get("source", ""), pairs
    except (OSError, ValueError):
        pass

    seed_hits = seed_matches(query, kind)
    # 种子库已够 8 条（如「背包」）就跳过 MC百科抓取：少一次外网往返，
    # 结果也更稳定；不足时再实时搜索补长尾。搜索页只覆盖模组。
    search_hits = []
    if kind == "mod" and len(seed_hits) < MAX_NAMES:
        search_hits = [(cn, en, u"mod") for cn, en in search_names(query)]
    merged, seen = [], set()
    for cn, en, entry_kind in seed_hits + search_hits:
        if not en or en.lower() in seen:
            continue
        seen.add(en.lower())
        merged.append((cn, en, entry_kind))
    merged = merged[:MAX_NAMES]
    if seed_hits and search_hits:
        source = "both"
    elif seed_hits:
        source = "seed"
    elif search_hits:
        source = "search"
    else:
        source = "none"
    if merged:
        payload = {"source": source,
                   "pairs": [[cn, en, entry_kind] for cn, en, entry_kind in merged]}
        redis_setex("r:" + key, TTL, json.dumps(payload, ensure_ascii=False))
        try:
            with open(path, "w") as f:
                json.dump(payload, f)
        except IOError:
            pass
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
            kind = ((qs.get("kind") or ["mod"])[0] or "mod").strip().lower()
            if kind not in KINDS:
                kind = "mod"
            source, pairs = resolve(query, kind)
            self.respond_json(200, {
                "query": query,
                "kind": kind,
                "source": source,
                "names": [en for _, en, _ in pairs],
                "pairs": [{"cn": cn, "en": en, "kind": entry_kind}
                          for cn, en, entry_kind in pairs],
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
