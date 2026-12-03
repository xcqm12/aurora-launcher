#!/usr/bin/env python2
# -*- coding: utf-8 -*-
"""MC百科搜索缓存代理：启动器请求本机 CGI，这里带 MCMOD_SEED 会话
cookie 访问 search.mcmod.cn（雷池 WAF 会话要求），响应缓存到磁盘。
监听 127.0.0.1:8899，nginx /search2/ 反代到这里。
部署：scp 到服务器 /usr/local/bin/，systemd unit 见 mcmod-search.service。
"""
import os
import sys
import time
import errno
import urllib
import urllib2
import json

try:
    from BaseHTTPServer import HTTPServer, BaseHTTPRequestHandler
except ImportError:
    from http.server import HTTPServer, BaseHTTPRequestHandler

CACHE_DIR = "/var/cache/mcmod-search"
TTL = 24 * 3600
SEED_FILE = os.path.join(CACHE_DIR, "MCMOD_SEED")
UA = ("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")

try:
    os.makedirs(CACHE_DIR)
except OSError as e:
    if e.errno != errno.EEXIST:
        raise


def cache_path(key):
    safe = "".join(c if c.isalnum() else "_%x" % ord(c) for c in key[:64])
    return os.path.join(CACHE_DIR, safe + ".html")


def get_seed():
    try:
        with open(SEED_FILE) as f:
            return f.read().strip()
    except IOError:
        return ""


def save_seed(seed):
    if seed:
        with open(SEED_FILE, "w") as f:
            f.write(seed)


def fetch(key, seed):
    """请求上游。返回 (body, new_seed)。"""
    url = "https://search.mcmod.cn/s?" + urllib.urlencode(
        {"key": key, "site": "all", "filter": "0"})
    headers = {"User-Agent": UA, "Referer": "https://www.mcmod.cn/"}
    if seed:
        headers["Cookie"] = "MCMOD_SEED=" + seed
    req = urllib2.Request(url, headers=headers)
    resp = urllib2.urlopen(req, timeout=15)
    body = resp.read().decode("utf-8", "replace")
    new_seed = seed
    for line in resp.headers.headers:
        if "MCMOD_SEED=" in line:
            new_seed = line.split("MCMOD_SEED=")[1].split(";")[0].strip()
            break
    return body, new_seed


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        parsed = urlparse_module.urlparse(self.path)
        qs = urlparse_module.parse_qs(parsed.query)
        key = (qs.get("key") or [""])[0]
        if not key:
            self.send_response(400)
            self.end_headers()
            self.wfile.write(b"missing key")
            return
        path = cache_path(key)
        try:
            st = os.stat(path)
            if time.time() - st.st_mtime < TTL and st.st_size > 1000:
                with open(path) as f:
                    body = f.read().decode("utf-8", "replace")
                self.respond(200, body, "HIT")
                return
        except OSError:
            pass
        seed = get_seed()
        body, new_seed = fetch(key, seed)
        save_seed(new_seed)
        if not (body and "class/" in body):
            # seed 可能过期，刷新重试一次
            seed = refresh_seed()
            body, new_seed = fetch(key, seed)
            save_seed(new_seed)
        if body and "class/" in body:
            with open(path, "w") as f:
                f.write(body.encode("utf-8"))
            self.respond(200, body, "MISS")
            return
        else:
            self.respond(502, "upstream failed", "FAIL")

    def respond(self, code, body, cache_status):
        payload = body.encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("X-Cache", cache_status)
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, fmt, *args):
        sys.stderr.write("mcmod-proxy: " + (fmt % args) + "\n")


def refresh_seed():
    seed = ""
    try:
        req = urllib2.Request("https://search.mcmod.cn/s?key=test",
                              headers={"User-Agent": UA})
        resp = urllib2.urlopen(req, timeout=15)
        for line in resp.headers.headers:
            if "MCMOD_SEED=" in line:
                seed = line.split("MCMOD_SEED=")[1].split(";")[0].strip()
                break
    except Exception:
        pass
    save_seed(seed)
    return seed


# urlparse 在 py2 里是独立模块，重命名避免遮蔽
import urlparse as urlparse_module

if __name__ == "__main__":
    HTTPServer(("127.0.0.1", 8899), Handler).serve_forever()
