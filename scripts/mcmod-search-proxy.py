#!/usr/bin/env python3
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
时重启/重建不丢缓存。连接失败静默回退，不构成可用性依赖。Redis 需要
鉴权时把密码写进 /etc/mcmod-search/redis.pass（root:mcmod 0640）或
MCMOD_REDIS_PASS；没有该文件时按无密码老行为连本机。

监听 127.0.0.1:8899（MCMOD_LISTEN/MCMOD_PORT 可覆盖），nginx 反代
/resolve 与 /search。同一份代码兼容 python2.7 与 python3（服务端以
python3 运行，回滚时仍能用 python2 起）。
"""
import errno
import json
import os
import re
import socket
import sys
import time

try:
    from BaseHTTPServer import HTTPServer, BaseHTTPRequestHandler
    from urlparse import urlparse, parse_qs
    from urllib import urlencode
    from urllib2 import Request, urlopen
except ImportError:
    from http.server import HTTPServer, BaseHTTPRequestHandler
    from urllib.parse import urlparse, parse_qs, urlencode
    from urllib.request import Request, urlopen

PY3 = sys.version_info[0] >= 3
try:
    _STR = unicode  # noqa: F821  python2 的文本类型
except NameError:
    _STR = str

if PY3:
    try:
        # 服务里 LANG 常是 POSIX/C，中文日志会直接把进程写崩
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    except Exception:
        pass


def _b(v):
    """文本/数字 → UTF-8 字节串（RESP 的 $ 长度必须按字节算）。"""
    if isinstance(v, bytes):
        return v
    return _STR(v).encode("utf-8")


def _t(v):
    """字节串/数字 → 文本（进程内部一律用文本比较与拼接）。"""
    if isinstance(v, bytes):
        return v.decode("utf-8", "replace")
    return v if isinstance(v, _STR) else _STR(v)


def _wire(v):
    """表单参数形态：python2 要 UTF-8 字节串，python3 要文本。"""
    return _t(v) if PY3 else _b(v)


CACHE_DIR = os.environ.get("MCMOD_CACHE_DIR") or "/var/cache/mcmod-search"
SEED_FILE = os.environ.get("MCMOD_SEED_FILE") or "/usr/local/bin/mcmod-name-seed.json"
TTL = 24 * 3600
COOKIE_FILE = os.path.join(CACHE_DIR, "MCMOD_SEED")
LISTEN_ADDR = os.environ.get("MCMOD_LISTEN") or "127.0.0.1"
LISTEN_PORT = int(os.environ.get("MCMOD_PORT") or "8899")
REDIS_HOST = os.environ.get("MCMOD_REDIS_HOST") or "127.0.0.1"
REDIS_PORT = int(os.environ.get("MCMOD_REDIS_PORT") or "6379")
# Redis 只听回环不等于安全：本机任意进程都能连上写键，一旦被别的被攻破的
# 服务利用，缓存和 MCMOD_SEED 就是免费的横向移动入口，所以要求 AUTH。
REDIS_PASS_FILE = os.environ.get("MCMOD_REDIS_PASS_FILE") or "/etc/mcmod-search/redis.pass"
UA = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
MAX_PAGES = 3
MAX_NAMES = 8
MAX_QUERY_CHARS = 80
ANCHOR_RE = re.compile(r"/class/(\d+)\.html\"")
CJK_RE = re.compile(u"[\u4e00-\u9fff]")


def load_redis_pass():
    val = (os.environ.get("MCMOD_REDIS_PASS") or "").strip()
    if val:
        return val
    try:
        with open(REDIS_PASS_FILE) as f:
            return f.read().strip()
    except (IOError, OSError):
        return ""


REDIS_PASS = load_redis_pass()


def _frame(*parts):
    out = [b"*" + _b(len(parts)) + b"\r\n"]
    for p in parts:
        body = _b(p)
        out.append(b"$" + _b(len(body)) + b"\r\n" + body + b"\r\n")
    return b"".join(out)


class MiniRedis(object):
    """零依赖 RESP 客户端（仅本机 127.0.0.1，可选 AUTH）。
    连接失败一律返回 None，服务回退磁盘缓存——Redis 只做加速与持久化，
    不是可用性依赖。密码错误属配置故障，首次即熔断不再重连刷屏。"""

    def __init__(self):
        self.sock = None
        self.file = None
        self.dead = False

    def _reset(self):
        if self.sock:
            try:
                self.sock.close()
            except Exception:
                pass
        self.sock = None
        self.file = None

    def _connect(self):
        try:
            s = socket.create_connection((REDIS_HOST, REDIS_PORT), timeout=2)
        except Exception:
            # redis 没起来属可恢复故障，留给下次请求重试
            self._reset()
            return None
        self.sock = s
        self.file = s.makefile("rb")
        if REDIS_PASS:
            try:
                s.sendall(_frame("AUTH", REDIS_PASS))
                ok = _t(self._read_reply()) == "OK"
            except Exception:
                ok = False
            if not ok:
                # 密码不对是配置错误，重连只会刷屏，直接熔断走磁盘缓存
                self._reset()
                self.dead = True
                sys.stderr.write("mcmod-proxy: redis AUTH 被拒，改用磁盘缓存\n")
                return None
        return s

    def cmd(self, *parts):
        if self.dead:
            return None
        for _attempt in (0, 1):
            if not self.sock and not self._connect():
                return None
            try:
                self.sock.sendall(_frame(*parts))
                return self._read_reply()
            except Exception:
                self._reset()
        return None

    def _read_reply(self):
        f = self.file
        line = f.readline()
        if not line:
            raise RuntimeError("empty reply")
        t, rest = line[:1], line[1:-2]
        if t == b"$":
            n = int(_t(rest))
            if n == -1:
                return None
            return _t(f.read(n + 2)[:-2])
        if t == b"+":
            return _t(rest)
        if t == b"-":
            raise RuntimeError(_t(rest))
        if t == b":":
            return int(_t(rest))
        if t == b"*":
            n = int(_t(rest))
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
    """种子条目 [中文, 英文] 或 [中文, 英文, 类型]，类型缺省 mod。
    一律按 UTF-8 读字节：python3 在 C/GBK locale 下用默认编码打开会崩。"""
    try:
        with open(SEED_FILE, "rb") as f:
            data = json.loads(_t(f.read()))
        out = []
        for e in data.get("entries", []):
            if len(e) >= 2:
                kind = e[2] if len(e) > 2 else u"mod"
                out.append((_t(e[0]), _t(e[1]), _t(kind)))
        return out
    except Exception:
        return []


SEED = load_seed()


def cache_path(name):
    """缓存键 → 文件名：按 UTF-8 字节把非「字母数字下划线」转义成 _<hex>，
    两种解释器下得到同一路径（python3 直接迭代 str 会把 CJK 当成字母）。"""
    out = []
    for c in bytearray(_b(name))[:96]:
        if 48 <= c <= 57 or 65 <= c <= 90 or 97 <= c <= 122 or c == 95:
            out.append(chr(c))
        else:
            out.append("_%x" % c)
    return os.path.join(CACHE_DIR, "".join(out) + ".json")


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
        with open(COOKIE_FILE, "rb") as f:
            return _t(f.read()).strip()
    except (IOError, OSError):
        return ""


def save_cookie(seed):
    if seed:
        redis_set("mcmseed", seed)
        try:
            with open(COOKIE_FILE, "wb") as f:
                f.write(_b(seed))
        except (IOError, OSError):
            pass


def fetch_search(key, page, seed):
    url = "https://search.mcmod.cn/s?" + urlencode(
        {"key": _wire(key), "site": "all", "filter": "0", "page": _wire(page)})
    headers = {"User-Agent": UA, "Referer": "https://www.mcmod.cn/"}
    if seed:
        headers["Cookie"] = "MCMOD_SEED=" + _wire(seed)
    try:
        resp = urlopen(Request(url, headers=headers), timeout=15)
    except Exception:
        return "", seed
    body = _t(resp.read())
    new_seed = seed
    try:
        cookies = resp.headers.get_all("Set-Cookie") or []
    except Exception:
        cookies = getattr(resp.headers, "headers", None) or []
    for line in cookies:
        line = _t(line)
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
            with open(path, "rb") as f:
                data = json.loads(_t(f.read()))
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
            with open(path, "wb") as f:
                f.write(_b(json.dumps(payload)))
        except (IOError, OSError):
            pass
    return source, merged


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        parsed = urlparse(self.path)
        qs = parse_qs(parsed.query)
        if parsed.path.startswith("/resolve"):
            query = _t((qs.get("q") or [""])[0]).strip()
            if not query:
                self.respond_json(400, {"error": "missing q"})
                return
            if len(query) > MAX_QUERY_CHARS:
                # 每个新词都会落一份缓存并可能触发外网抓取，超长串只会用来灌盘
                self.respond_json(400, {"error": "query too long"})
                return
            kind = _t((qs.get("kind") or ["mod"])[0] or "mod").strip().lower()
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
        key = _t((qs.get("key") or [""])[0])
        page = _t((qs.get("page") or ["1"])[0] or "1")
        if not key or len(key) > MAX_QUERY_CHARS:
            self.send_response(400)
            self.end_headers()
            self.wfile.write(b"bad key")
            return
        if not page.isdigit():
            page = "1"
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
    sys.stderr.write(
        "mcmod-proxy: py%d 监听 %s:%d，redis %s:%d%s，种子 %d 条\n" % (
            3 if PY3 else 2, LISTEN_ADDR, LISTEN_PORT, REDIS_HOST, REDIS_PORT,
            "（已鉴权）" if REDIS_PASS else "（无密码）", len(SEED)))
    sys.stderr.flush()
    HTTPServer((LISTEN_ADDR, LISTEN_PORT), Handler).serve_forever()
