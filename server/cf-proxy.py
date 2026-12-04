#!/usr/bin/env python3
"""CurseForge API 代理（154，mcdles.us.ci 后端）。

监听 127.0.0.1:8898，nginx /curseforge/ 反代到此。API key 以 AES-256-CBC
加密存盘（/root/secrets/cf_api_key.enc + cf_key.pass），启动时解密进内存，
磁盘无明文；key 也不出现在 nginx conf（nginx 无法转义 key 中的 $）。
"""
import json
import os
import subprocess
import sys
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ENC_FILE = "/root/secrets/cf_api_key.enc"
PASS_FILE = "/root/secrets/cf_key.pass"
UPSTREAM = "https://api.curseforge.com"
LISTEN = ("127.0.0.1", 8898)


def load_key():
    with open(ENC_FILE, "rb") as f:
        blob = f.read()
    key = subprocess.run(
        ["openssl", "enc", "-aes-256-cbc", "-pbkdf2", "-iter", "100000", "-d",
         "-in", ENC_FILE, "-pass", "file:" + PASS_FILE],
        capture_output=True, check=True,
    ).stdout
    return key.decode("utf-8").strip()


try:
    CF_API_KEY = load_key()
except Exception as exc:  # noqa: BLE001
    print("cf-proxy: failed to load key:", exc, file=sys.stderr)
    sys.exit(1)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def _forward(self):
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length) if length > 0 else None
        req = urllib.request.Request(
            UPSTREAM + self.path,
            data=body,
            method=self.command,
        )
        for header, value in self.headers.items():
            lower = header.lower()
            if lower in ("host", "connection", "x-api-key", "accept-encoding"):
                continue
            req.add_header(header, value)
        req.add_header("x-api-key", CF_API_KEY)
        req.add_header("Accept", "application/json")
        try:
            resp = urllib.request.urlopen(req, timeout=30)
        except urllib.error.HTTPError as err:
            resp = err
        except Exception as exc:  # noqa: BLE001
            payload = json.dumps({"error": str(exc)}).encode("utf-8")
            self.send_response(502)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("Access-Control-Allow-Origin", "*")
            self.end_headers()
            self.wfile.write(payload)
            return
        payload = resp.read()
        self.send_response(resp.status)
        seen_ctype = False
        for header, value in resp.headers.items():
            lower = header.lower()
            if lower in ("transfer-encoding", "connection", "server", "date",
                         "content-length", "content-type", "keep-alive"):
                continue
            if lower == "content-type":
                seen_ctype = True
            self.send_header(header, value)
        if not seen_ctype:
            self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Connection", "close")
        self.send_header("Access-Control-Allow-Origin", "*")
        self.end_headers()
        self.wfile.write(payload)

    do_GET = _forward
    do_POST = _forward
    do_HEAD = _forward

    def log_message(self, fmt, *args):
        sys.stderr.write("cf-proxy: " + (fmt % args) + "\n")


if __name__ == "__main__":
    ThreadingHTTPServer(LISTEN, Handler).serve_forever()
