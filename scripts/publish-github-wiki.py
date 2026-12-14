#!/usr/bin/env python3
"""Convert docs/wiki into a flat GitHub Wiki tree.

GitHub Wiki pages live in a flat namespace, while docs/wiki uses nested
folders and URL-encoded relative .md links. This script flattens page names
(`Dir/Page` -> `Dir-Page.md`), rewrites cross-page links to the flat page
names, and points repo-file links at github.com blob/tree URLs.

Usage:
    python scripts/publish-github-wiki.py <out-dir>

Then copy the generated files into a clone of aurora-launcher.wiki.git,
commit and push.
"""

import os
import re
import sys
from urllib.parse import quote, unquote

REPO = "xcqm12/aurora-launcher"
RAW_BASE = f"https://github.com/{REPO}/blob/main"
TREE_BASE = f"https://github.com/{REPO}/tree/main"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WIKI_DIR = os.path.join(ROOT, "docs", "wiki")

LINK_RE = re.compile(r"(\]\(\s*)([^)\s]+)(\s*\))")


def sanitize(name):
    name = name.replace(" ", "-")
    return name


def page_name(rel):
    """Flatten Dir/Page.md -> Dir-Page, collapsing Dir/Dir.md -> Dir."""
    parts = rel[:-3].split("/")
    if len(parts) > 1 and parts[-1] == parts[-2]:
        parts = parts[:-1]
    return sanitize("-".join(parts))


def collect_pages():
    pages = {}
    for dirpath, _, filenames in os.walk(WIKI_DIR):
        for fn in filenames:
            if not fn.endswith(".md"):
                continue
            rel = os.path.relpath(os.path.join(dirpath, fn), WIKI_DIR)
            rel = rel.replace(os.sep, "/")
            pages[rel] = "Home" if rel == "README.md" else page_name(rel)
    return pages


def repo_url(rel_path):
    fs_path = os.path.join(ROOT, rel_path)
    base = TREE_BASE if os.path.isdir(fs_path) else RAW_BASE
    segments = [quote(seg, safe="") for seg in rel_path.split("/")]
    return f"{base}/{'/'.join(segments)}"


def rewrite_links(text, rel, pages):
    def repl(m):
        prefix, target, suffix = m.group(1), m.group(2), m.group(3)
        if target.startswith(("#", "<", "http://", "https://", "mailto:")):
            return m.group(0)
        anchor = ""
        if "#" in target:
            target, anchor = target.split("#", 1)
            anchor = "#" + anchor
        decoded = unquote(target)
        if decoded.startswith("file:"):
            repo_rel = os.path.normpath(decoded[5:]).replace(os.sep, "/")
        else:
            # Docs links are written relative to the wiki root, not the page dir.
            for base in ("", os.path.dirname(rel)):
                resolved = os.path.normpath(os.path.join(base, decoded)).replace(os.sep, "/")
                if resolved in pages:
                    return f"{prefix}<{pages[resolved]}{anchor}>{suffix}"
            repo_rel = os.path.normpath(os.path.join("docs/wiki", decoded)).replace(os.sep, "/")
        if not repo_rel.startswith("..") and os.path.exists(os.path.join(ROOT, repo_rel)):
            return f"{prefix}{repo_url(repo_rel)}{anchor}{suffix}"
        return m.group(0)

    return LINK_RE.sub(repl, text)


def build_sidebar(pages):
    groups = {}
    roots = []
    for rel, page in sorted(pages.items()):
        if "/" not in rel:
            roots.append((rel, page))
            continue
        cat = rel.split("/", 1)[0]
        groups.setdefault(cat, []).append((rel, page))

    lines = ["**Aurora Launcher Wiki**", ""]
    for rel, page in roots:
        if page == "Home":
            lines.append(f"- [{page}](Home)")
        else:
            lines.append(f"- [{rel[:-3]}](<{page}>)")
    for cat in sorted(groups):
        lines.append("")
        lines.append(f"**{cat}**")
        entries = sorted(groups[cat], key=lambda e: (e[1] != sanitize(cat), e[0]))
        for rel, page in entries:
            if page == sanitize(cat):
                lines.append(f"- [{cat}](<{page}>)")
                continue
            title = rel[:-3].split("/", 1)[1].replace("/", " · ")
            lines.append(f"  - [{title}](<{page}>)")
    return "\n".join(lines) + "\n"


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "build", "github-wiki")
    pages = collect_pages()
    os.makedirs(out, exist_ok=True)
    for rel, page in pages.items():
        with open(os.path.join(WIKI_DIR, rel), encoding="utf-8") as f:
            text = f.read()
        text = rewrite_links(text, rel, pages)
        with open(os.path.join(out, page + ".md"), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    with open(os.path.join(out, "_Sidebar.md"), "w", encoding="utf-8", newline="\n") as f:
        f.write(build_sidebar(pages))
    print(f"wrote {len(pages)} pages + sidebar to {out}")


if __name__ == "__main__":
    main()
