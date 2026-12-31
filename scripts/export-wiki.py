#!/usr/bin/env python3
"""从 RepoWiki 源导出启动器 Wiki。

- Markdown 副本 -> docs/wiki/（提交到 GitHub，file:// 引用改写为仓库相对链接）
- 静态站点    -> server/distribution-site/wiki/（部署到 aurora.qlm.org.cn/wiki/）

依赖：python3 + `pip install markdown`（`extensions` 白名单内的官方扩展）。
用法：python scripts/export-wiki.py
"""

from __future__ import annotations

import html
import os
import re
import shutil
import sys
from pathlib import Path
from urllib.parse import quote

import markdown
from markdown.extensions.toc import slugify_unicode

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / ".qoder" / "repowiki" / "zh" / "content"
MD_OUT = ROOT / "docs" / "wiki"
SITE_OUT = ROOT / "server" / "distribution-site" / "wiki"
ASSETS = ROOT / "server" / "distribution-site" / "wiki-assets"

REPO = "xcqm12/aurora-launcher"
# 站内 blob 链接指向的分支。安卓线（`android_renderer.rs` 等）只在
# `aurora-launcher-android` 上存在，从那条分支发布时要 AURORA_WIKI_BRANCH 指过去，
# 否则页脚的源码链接会 404。
BRANCH = os.environ.get("AURORA_WIKI_BRANCH", "main")
SITE = "https://aurora.qlm.org.cn"

ROOT_ORDER = ["项目总览", "快速上手", "联机（实验）", "故障排查与已知限制", "贡献指南与开发规范"]

FILE_LINK = re.compile(r"\]\(file://([^)#\s]+)(#[^)]*)?\)")
LIST_LINE = re.compile(r"^([-*+] |\d+\. )")


def rewrite_md(text: str) -> str:
    text = text.replace(".git ignore", ".gitignore")
    text = FILE_LINK.sub(
        lambda m: f"](../../{m.group(1).lstrip('/')}{m.group(2) or ''})", text
    )
    # RepoWiki 用 <cite> 包「本文引用的文件」清单；HTML 块里的 Markdown 不会被
    # 解析（GitHub 也一样），去掉标签让它变成普通段落 + 列表。
    text = re.sub(r"<cite>\s*", "\n", text).replace("</cite>", "\n")
    return normalize_blocks(text)


def normalize_blocks(text: str) -> str:
    """Python-Markdown 要求列表/表格前有空行；RepoWiki 常在加粗小标题后直接
    接 `- ` 列表，这里按行补空行（跳过围栏代码块与缩进续行）。"""
    out: list[str] = []
    fence = False
    prev = ""
    for line in text.split("\n"):
        stripped = line.strip()
        if stripped.startswith("```"):
            fence = not fence
        elif not fence and prev.strip():
            starts_item = bool(LIST_LINE.match(line)) or line.startswith("|")
            prev_plain = not (
                LIST_LINE.match(prev)
                or prev.startswith(("|", "#", ">", " ", "\t"))
            )
            if starts_item and prev_plain:
                out.append("")
        out.append(line)
        prev = line
    return "\n".join(out)


def page_title(path: Path) -> str:
    return path.stem


def nav_tree(pages: list[Path]) -> tuple[list[Path], dict[str, list[Path]]]:
    roots, groups = [], {}
    for path in pages:
        rel = path.relative_to(SRC)
        if len(rel.parts) == 1:
            roots.append(path)
        else:
            groups.setdefault(rel.parts[0], []).append(path)
    roots.sort(key=lambda p: ROOT_ORDER.index(p.stem) if p.stem in ROOT_ORDER else len(ROOT_ORDER))
    for key in groups:
        groups[key].sort(key=lambda p: (p.stem != key, p.stem))
    return roots, groups


def url_for(path: Path, prefix: str = "/wiki") -> str:
    rel = path.relative_to(SRC).with_suffix(".html").as_posix()
    return prefix + "/" + quote(rel)


def github_for(path: Path) -> str:
    return f"https://github.com/{REPO}/blob/{BRANCH}/{path.relative_to(SRC).as_posix()}"


CSS = """
:root{
  --bg:#070a14;--panel:rgba(148,163,204,.06);--border:rgba(148,163,204,.16);
  --text:#e6ebff;--muted:#9aa7c7;--accent:#7dd3fc;--accent2:#a78bfa;
}
*{box-sizing:border-box}
html{scroll-behavior:smooth}
body{margin:0;background:radial-gradient(1200px 600px at 20% -10%,rgba(125,211,252,.12),transparent 60%),
radial-gradient(1000px 500px at 90% 0%,rgba(167,139,250,.12),transparent 55%),var(--bg);
color:var(--text);font:15px/1.75 "Segoe UI","Microsoft YaHei",system-ui,sans-serif}
a{color:var(--accent);text-decoration:none}
a:hover{text-decoration:underline}
.topbar{position:sticky;top:0;z-index:20;display:flex;align-items:center;gap:10px;padding:12px 22px;
backdrop-filter:blur(10px);background:rgba(7,10,20,.72);border-bottom:1px solid var(--border)}
.topbar .brand{font-weight:700;letter-spacing:.4px;color:var(--text)}
.topbar .sep{color:var(--muted)}
.topbar .back{margin-left:auto;font-size:13px;border:1px solid var(--border);border-radius:999px;padding:4px 12px}
.layout{display:grid;grid-template-columns:290px minmax(0,1fr);max-width:1500px;margin:0 auto}
.sidebar{position:sticky;top:53px;align-self:start;max-height:calc(100vh - 53px);overflow:auto;
padding:18px 14px 40px;border-right:1px solid var(--border);font-size:14px}
.sidebar a{display:block;padding:4px 10px;border-radius:8px;color:var(--muted)}
.sidebar a:hover{background:var(--panel);color:var(--text);text-decoration:none}
.sidebar a.active{background:linear-gradient(90deg,rgba(125,211,252,.16),rgba(167,139,250,.10));
color:var(--text);box-shadow:inset 2px 0 0 var(--accent)}
.sidebar details{margin-top:6px}
.sidebar summary{cursor:pointer;padding:6px 10px;color:var(--text);font-weight:600;border-radius:8px}
.sidebar summary:hover{background:var(--panel)}
.sidebar .group-links{padding-left:6px;border-left:1px solid var(--border);margin-left:10px}
.content{padding:34px 44px 80px;min-width:0}
.markdown h1{font-size:30px;line-height:1.35;margin:0 0 18px;
background:linear-gradient(90deg,#e6ebff,#7dd3fc 45%,#a78bfa);-webkit-background-clip:text;background-clip:text;color:transparent}
.markdown h2{font-size:22px;margin:36px 0 12px;padding-bottom:6px;border-bottom:1px solid var(--border)}
.markdown h3{font-size:18px;margin:26px 0 10px}
.markdown h4{font-size:16px;margin:20px 0 8px;color:var(--muted)}
.markdown p{margin:10px 0}
.markdown ul,.markdown ol{padding-left:24px}
.markdown li{margin:4px 0}
.markdown code{background:rgba(148,163,204,.14);padding:2px 6px;border-radius:6px;
font:13px/1.6 "Cascadia Code",Consolas,monospace}
.markdown pre{background:#0b1020;border:1px solid var(--border);border-radius:12px;padding:14px 16px;overflow:auto}
.markdown pre code{background:none;padding:0;font-size:12.5px;display:block;white-space:pre}
.markdown blockquote{margin:12px 0;padding:8px 16px;border-left:3px solid var(--accent);background:var(--panel);
border-radius:0 10px 10px 0;color:var(--muted)}
.markdown table{border-collapse:collapse;width:100%;margin:14px 0;font-size:13.5px;display:block;overflow:auto}
.markdown th,.markdown td{border:1px solid var(--border);padding:7px 11px;text-align:left;vertical-align:top}
.markdown th{background:var(--panel)}
.markdown cite{display:block;background:var(--panel);border:1px solid var(--border);border-radius:10px;
padding:6px 14px;margin:10px 0;font-style:normal;font-size:13px;color:var(--muted)}
.markdown cite p{margin:4px 0}
.markdown .mermaid{background:#0b1020;border:1px solid var(--border);border-radius:12px;
padding:14px;margin:14px 0;overflow:auto;text-align:center}
.page-foot{margin-top:56px;padding-top:16px;border-top:1px solid var(--border);color:var(--muted);font-size:12.5px}
@media (max-width:980px){.layout{grid-template-columns:1fr}.sidebar{position:static;max-height:none;border-right:0;border-bottom:1px solid var(--border)}
.content{padding:22px 18px 60px}}
"""

MERMAID_SCRIPT = """
<script src="/wiki/assets/mermaid.min.js"></script>
<script>
if (window.mermaid) {
  mermaid.initialize({ startOnLoad: false, theme: 'dark', securityLevel: 'strict' });
  document.querySelectorAll('pre > code.language-mermaid').forEach(function (code) {
    var div = document.createElement('div');
    div.className = 'mermaid';
    div.textContent = code.textContent;
    code.parentElement.replaceWith(div);
  });
  mermaid.run({ querySelector: '.mermaid' }).catch(function () {});
}
</script>
"""


def render_nav(roots: list[Path], groups: dict[str, list[Path]], current: Path) -> str:
    parts = []
    for path in roots:
        cls = ' class="active"' if path == current else ""
        parts.append(f'<a{cls} href="{url_for(path)}">{html.escape(path.stem)}</a>')
    for group in sorted(groups):
        open_attr = " open" if current.relative_to(SRC).parts[0] == group else ""
        links = []
        for path in groups[group]:
            cls = ' class="active"' if path == current else ""
            links.append(f'<a{cls} href="{url_for(path)}">{html.escape(path.stem)}</a>')
        parts.append(
            f'<details{open_attr}><summary>{html.escape(group)}</summary>'
            f'<div class="group-links">{"".join(links)}</div></details>'
        )
    return "".join(parts)


def page_html(body: str, nav: str, title: str, uses_mermaid: bool, canonical: str) -> str:
    return f"""<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)} · Aurora Launcher Wiki</title>
<meta name="description" content="Aurora Launcher 源码 Wiki：{html.escape(title)}">
<link rel="canonical" href="{SITE}{canonical}">
<link rel="stylesheet" href="/wiki/assets/wiki.css">
</head>
<body>
<header class="topbar">
  <a class="brand" href="/">Aurora Launcher</a>
  <span class="sep">/</span>
  <span>源码 Wiki</span>
  <a class="back" href="/">返回下载页</a>
</header>
<div class="layout">
  <nav class="sidebar">{nav}</nav>
  <main class="content">
    <article class="markdown">
{body}
    </article>
    <footer class="page-foot">由 RepoWiki 生成 · 源仓库 <a href="https://github.com/{REPO}">github.com/{REPO}</a> · Markdown 副本见 docs/wiki/</footer>
  </main>
</div>
{MERMAID_SCRIPT if uses_mermaid else ""}
</body>
</html>
"""


def fix_anchors(body: str) -> str:
    """RepoWiki 的目录偶尔把锚点写成「项目-结构」而非标题 id「项目结构」，
    这里按去连字符后的等价标题回填，避免站内死链。"""
    ids = set(re.findall(r'<h[1-6] id="([^"]+)"', body))

    def repl(match: re.Match[str]) -> str:
        anchor = match.group(2)
        if anchor in ids or anchor.startswith("L") or anchor == "":
            return match.group(0)
        flat = anchor.replace("-", "")
        for candidate in ids:
            if candidate.replace("-", "") == flat:
                return f'{match.group(1)}="#{candidate}"'
        return match.group(0)

    return re.sub(r'(href)="#([^"]*)"', repl, body)


def md_link(path: Path) -> str:
    return quote(path.relative_to(SRC).as_posix(), safe="/")


def md_index(roots: list[Path], groups: dict[str, list[Path]]) -> str:
    lines = ["# Aurora Launcher 源码 Wiki", "", "由 RepoWiki 生成，从 `.qoder/repowiki/zh/content` 同步；对应在线站点 https://aurora.qlm.org.cn/wiki/ 。", ""]
    lines.append("## 快速入口")
    lines.append("")
    for path in roots:
        lines.append(f"- [{path.stem}]({md_link(path)})")
    lines.append("")
    lines.append("## 专题")
    lines.append("")
    for group in sorted(groups):
        index = groups[group][0]
        lines.append(f"- **{group}**（[总览]({md_link(index)})）")
        for path in groups[group][1:]:
            lines.append(f"  - [{path.stem}]({md_link(path)})")
    lines.append("")
    lines.append("> 本文档为只读副本；改动请修改 `.qoder/repowiki/zh/content` 后运行 `python scripts/export-wiki.py`。")
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    if not SRC.is_dir():
        print(f"找不到 RepoWiki 源目录：{SRC}", file=sys.stderr)
        return 1
    pages = sorted(SRC.rglob("*.md"))
    if not pages:
        print("源目录没有 Markdown 文件", file=sys.stderr)
        return 1
    roots, groups = nav_tree(pages)

    if MD_OUT.exists():
        shutil.rmtree(MD_OUT)
    # 只清空输出根目录：Windows 下若终端当前目录停在 wiki/ 里，根目录句柄
    # 被占用时 rmtree 会失败，但子项仍可删除。
    if SITE_OUT.exists():
        for child in SITE_OUT.iterdir():
            if child.is_dir():
                shutil.rmtree(child)
            else:
                child.unlink()
    (SITE_OUT / "assets").mkdir(parents=True)

    converter = markdown.Markdown(
        extensions=["tables", "fenced_code", "toc", "sane_lists", "attr_list"],
        extension_configs={"toc": {"permalink": False, "slugify": slugify_unicode}},
        output_format="html5",
    )

    for path in pages:
        source = rewrite_md(path.read_text(encoding="utf-8"))
        md_target = MD_OUT / path.relative_to(SRC)
        md_target.parent.mkdir(parents=True, exist_ok=True)
        md_target.write_text(source, encoding="utf-8")

        converter.reset()
        body = converter.convert(source)
        # 站内无法提供仓库源码，引用改为 GitHub blob 链接。
        blob = f"https://github.com/{REPO}/blob/{BRANCH}/"
        body = body.replace('href="../../', f'href="{blob}').replace('src="../../', f'src="{blob}')
        body = fix_anchors(body)
        title = page_title(path)
        out = SITE_OUT / path.relative_to(SRC).with_suffix(".html")
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(
            page_html(
                body,
                render_nav(roots, groups, path),
                title,
                "language-mermaid" in body,
                url_for(path),
            ),
            encoding="utf-8",
        )

    (MD_OUT / "README.md").write_text(md_index(roots, groups), encoding="utf-8")
    (SITE_OUT / "assets" / "wiki.css").write_text(CSS, encoding="utf-8")
    mermaid = ASSETS / "mermaid.min.js"
    if mermaid.is_file():
        shutil.copyfile(mermaid, SITE_OUT / "assets" / "mermaid.min.js")
    else:
        print(f"警告：缺少 {mermaid}，在线图表将无法渲染", file=sys.stderr)

    # RepoWiki 会把「项目总览」升级成同名目录，总览页随之变成子文件。
    overview_source = SRC / "项目总览" / "项目总览.md"
    if not overview_source.is_file():
        overview_source = SRC / "项目总览.md"
    overview = SITE_OUT / overview_source.relative_to(SRC).with_suffix(".html")
    if overview.is_file():
        overview_url = url_for(overview_source)
        text = overview.read_text(encoding="utf-8").replace(
            f'rel="canonical" href="{SITE}{overview_url}"',
            f'rel="canonical" href="{SITE}/wiki/"',
        )
        (SITE_OUT / "index.html").write_text(text, encoding="utf-8")

    print(f"已导出 {len(pages)} 页 -> {MD_OUT.relative_to(ROOT)} 与 {SITE_OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
