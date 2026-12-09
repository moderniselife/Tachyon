#!/usr/bin/env python3
"""Builds the Tachyon docs site: plain static HTML, no dependencies (Python 3.8+ standard library).

    python3 docs/site/build.py            # writes docs/site/public/
    python3 docs/site/build.py --check    # also fails on broken internal links

Layout of the built site (docs/site/public/): the marketing page and its assets at the root (from
docs/site/marketing/), the docs under docs/, and a redirect stub at every old docs URL (/install.html -> /docs/install.html).
Pages come from docs/site/src/*.md (written for the site) and from the reference documents in
docs/*.md (api.md, jellyfin-api.md, roadmap.md, phase0.md), which are converted as they are.
"""
import html
import posixpath
import re
import shutil
import sys
from html.parser import HTMLParser
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOCS = HERE.parent
OUT = HERE / "public"
MARKETING = HERE / "marketing"
DOCS_OUT = OUT / "docs"
SITE = "https://tachyon.mojolayers.com"
REPO = "https://github.com/moderniselife/Tachyon"

# (output name, source file, nav title, section)
PAGES = [
    ("index", HERE / "src/index.md", "Overview", "Start"),
    ("install", HERE / "src/install.md", "Install", "Start"),
    ("configuration", HERE / "src/configuration.md", "Configuration", "Set up"),
    ("sources", HERE / "src/sources.md", "Sources", "Set up"),
    ("libraries", HERE / "src/libraries.md", "Libraries", "Set up"),
    ("remote-access", HERE / "src/remote-access.md", "Remote access", "Set up"),
    ("jellyfin-clients", HERE / "src/jellyfin-clients.md", "Jellyfin clients", "Use it"),
    ("native-apps", HERE / "src/native-apps.md", "Native apps", "Use it"),
    ("ai", HERE / "src/ai.md", "AI features", "Use it"),
    ("live-tv", HERE / "src/live-tv.md", "Live TV and DVR", "Use it"),
    ("channels", HERE / "src/channels.md", "Built-in channels", "Use it"),
    ("workers", HERE / "src/workers.md", "Transcode workers", "Use it"),
    ("casting", HERE / "src/casting.md", "Casting", "Use it"),
    ("downloads", HERE / "src/downloads.md", "Offline downloads", "Use it"),
    ("copy-to-local", HERE / "src/copy-to-local.md", "Copying to local storage", "Use it"),
    ("requests", HERE / "src/requests.md", "Requests and approvals", "Use it"),
    ("languages", HERE / "src/languages.md", "Hiding other-language titles", "Use it"),
    ("plex-friends", HERE / "src/plex-friends.md", "Friends' Plex servers", "Use it"),
    ("trakt", HERE / "src/trakt.md", "Trakt", "Use it"),
    ("health", HERE / "src/health.md", "Health checks", "Help"),
    ("troubleshooting", HERE / "src/troubleshooting.md", "Troubleshooting", "Help"),
    ("api", DOCS / "api.md", "Client API", "Reference"),
    ("jellyfin-api", DOCS / "jellyfin-api.md", "Jellyfin API notes", "Reference"),
    ("roadmap", DOCS / "roadmap.md", "Roadmap", "Reference"),
    ("phase0", DOCS / "phase0.md", "Phase 0 notes", "Reference"),
]
# links in the source documents that point at files, mapped to site pages
LINKS = {
    "api.md": "api.html", "jellyfin-api.md": "jellyfin-api.html", "roadmap.md": "roadmap.html", "phase0.md": "phase0.html",
    "docs/api.md": "api.html", "docs/jellyfin-api.md": "jellyfin-api.html", "docs/roadmap.md": "roadmap.html", "docs/phase0.md": "phase0.html",
}


def slug(text):
    t = re.sub(r"<[^>]+>", "", text)
    t = html.unescape(t).lower()
    t = re.sub(r"[^\w\s-]", "", t)
    return re.sub(r"\s+", "-", t.strip())


def fix_href(href):
    base, _, frag = href.partition("#")
    if base in LINKS:
        return LINKS[base] + ("#" + frag if frag else "")
    if base.startswith(("http://", "https://", "mailto:", "#")) or not base:
        return href
    # a path in the repository: link to it on GitHub
    if base.startswith("../"):
        base = base[3:]
    return f"{REPO}/blob/main/{base.lstrip('/')}" + ("#" + frag if frag else "")


def inline(text):
    """Inline Markdown to HTML: code, bold, italic, links."""
    codes = []

    def stash(m):
        codes.append("<code>" + html.escape(m.group(1), quote=False) + "</code>")
        return f"\x00{len(codes) - 1}\x00"

    text = re.sub(r"`([^`]+)`", stash, text)
    text = html.escape(text, quote=False)
    text = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", text)
    text = re.sub(r"(?<![\w*])\*([^*\s][^*]*?)\*(?![\w*])", r"<em>\1</em>", text)
    text = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", lambda m: f'<a href="{html.escape(fix_href(html.unescape(m.group(2))), quote=True)}">{m.group(1)}</a>', text)
    text = re.sub(r"&lt;(https?://[^&\s]+)&gt;", r'<a href="\1">\1</a>', text)
    return re.sub(r"\x00(\d+)\x00", lambda m: codes[int(m.group(1))], text)


def split_row(line):
    line = line.strip()
    if line.startswith("|"):
        line = line[1:]
    if line.endswith("|"):
        line = line[:-1]
    cells, cur, esc = [], "", False
    for ch in line:
        if esc:
            cur += ch if ch == "|" else "\\" + ch
            esc = False
        elif ch == "\\":
            esc = True
        elif ch == "|":
            cells.append(cur.strip())
            cur = ""
        else:
            cur += ch
    cells.append(cur.strip())
    return cells


def render(md):
    """Markdown to (html, headings). Handles what the docs use: headings, paragraphs, lists
    (nested by indentation), tables, fenced code, block quotes, rules."""
    lines = md.replace("\r\n", "\n").split("\n")
    out, heads, i = [], [], 0
    used = {}

    def hid(text):
        s = slug(text) or "section"
        n = used.get(s, 0)
        used[s] = n + 1
        return s if n == 0 else f"{s}-{n}"

    def list_block(i):
        """A (possibly nested) list starting at lines[i]; returns (html, next i)."""
        m = re.match(r"^(\s*)([-*]|\d+\.)\s+", lines[i])
        indent = len(m.group(1))
        ordered = m.group(2)[0].isdigit()
        items = []
        while i < len(lines):
            m = re.match(r"^(\s*)([-*]|\d+\.)\s+(.*)$", lines[i])
            if m and len(m.group(1)) == indent:
                body = [m.group(3)]
                i += 1
                nested = ""
                while i < len(lines):
                    nm = re.match(r"^(\s*)([-*]|\d+\.)\s+", lines[i])
                    if nm and len(nm.group(1)) > indent:
                        nested, i = list_block(i)
                    elif lines[i].strip() and re.match(r"^\s{%d,}\S" % (indent + 2), lines[i]) and not nm:
                        body.append(lines[i].strip())
                        i += 1
                    else:
                        break
                items.append("<li>" + inline(" ".join(body)) + nested + "</li>")
            else:
                break
        tag = "ol" if ordered else "ul"
        return f"<{tag}>" + "".join(items) + f"</{tag}>", i

    while i < len(lines):
        line = lines[i]
        if not line.strip():
            i += 1
            continue
        m = re.match(r"^```(\w*)\s*$", line)
        if m:
            i += 1
            buf = []
            while i < len(lines) and not lines[i].startswith("```"):
                buf.append(lines[i])
                i += 1
            i += 1
            lang = m.group(1)
            out.append(f'<pre><code{f" class=lang-{lang}" if lang else ""}>' + html.escape("\n".join(buf), quote=False) + "</code></pre>")
            continue
        m = re.match(r"^(#{1,4})\s+(.*)$", line)
        if m:
            level, text = len(m.group(1)), m.group(2).strip()
            h = hid(text)
            heads.append((level, text, h))
            out.append(f'<h{level} id="{h}">{inline(text)}<a class="anchor" href="#{h}" aria-label="Link to this section">#</a></h{level}>')
            i += 1
            continue
        if re.match(r"^(-{3,}|\*{3,})\s*$", line):
            out.append("<hr>")
            i += 1
            continue
        if line.lstrip().startswith("|") and i + 1 < len(lines) and re.match(r"^\s*\|?\s*:?-{2,}", lines[i + 1]):
            head = split_row(line)
            i += 2
            rows = []
            while i < len(lines) and lines[i].lstrip().startswith("|"):
                rows.append(split_row(lines[i]))
                i += 1
            t = '<div class="table-wrap"><table><thead><tr>' + "".join(f"<th>{inline(c)}</th>" for c in head) + "</tr></thead><tbody>"
            for r in rows:
                r = (r + [""] * len(head))[: len(head)] if len(r) < len(head) else r
                t += "<tr>" + "".join(f"<td>{inline(c)}</td>" for c in r) + "</tr>"
            out.append(t + "</tbody></table></div>")
            continue
        if line.startswith(">"):
            buf = []
            while i < len(lines) and lines[i].startswith(">"):
                buf.append(lines[i].lstrip("> ").rstrip())
                i += 1
            out.append("<blockquote>" + inline(" ".join(buf)) + "</blockquote>")
            continue
        if re.match(r"^\s*([-*]|\d+\.)\s+", line):
            block, i = list_block(i)
            out.append(block)
            continue
        buf = [line.strip()]
        i += 1
        while i < len(lines) and lines[i].strip() and not re.match(r"^(#{1,4}\s|```|\s*([-*]|\d+\.)\s+|>|\s*\|)", lines[i]):
            buf.append(lines[i].strip())
            i += 1
        out.append("<p>" + inline(" ".join(buf)) + "</p>")
    return "\n".join(out), heads


TEMPLATE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · Tachyon docs</title>
<meta name="description" content="Tachyon is a media server for very large libraries on remote sources. {title}.">
<link rel="icon" type="image/svg+xml" href="../favicon.svg">
<meta name="theme-color" content="#05060a">
<link rel="stylesheet" href="style.css">
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<header class="top">
  <a class="brand" href="index.html">TACHYON <span>docs</span></a>
  <span class="links"><a class="gh" href="../">Home</a><a class="gh" href="{repo}">GitHub</a></span>
</header>
<div class="layout">
<nav class="side" aria-label="Documentation">
{nav}
</nav>
<main id="main">
<article>
{body}
</article>
<footer>{pager}<p>Tachyon is open source (AGPL-3.0-or-later). <a href="{repo}/edit/main/{edit}">Edit this page</a>.</p></footer>
</main>
</div>
</body>
</html>
"""


def nav_html(current):
    out, section = [], None
    for name, _, title, sec in PAGES:
        if sec != section:
            if section is not None:
                out.append("</ul>")
            out.append(f"<h2>{sec}</h2><ul>")
            section = sec
        cur = ' aria-current="page"' if name == current else ""
        out.append(f'<li><a href="{name}.html"{cur}>{html.escape(title)}</a></li>')
    out.append("</ul>")
    return "\n".join(out)


REDIRECT = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Moved to {target}</title>
<meta name="robots" content="noindex">
<link rel="canonical" href="{site}/{target}">
<meta http-equiv="refresh" content="0; url={target}">
<script>location.replace({target_js} + location.search + location.hash);</script>
</head>
<body>
<p>This page has moved to <a href="{target}">{target}</a>.</p>
</body>
</html>
"""

CREDITS = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Credits · Tachyon</title>
<meta name="description" content="Image credits for the film artwork shown in Tachyon's screenshots.">
<meta name="theme-color" content="#05060a">
<link rel="canonical" href="{site}/credits.html">
<link rel="icon" type="image/svg+xml" href="favicon.svg">
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Instrument+Sans:wght@400..700&amp;family=Inter:wght@400..700&amp;family=JetBrains+Mono:wght@400;500&amp;display=swap" rel="stylesheet">
<link rel="stylesheet" href="tokens.css">
<link rel="stylesheet" href="site.css">
</head>
<body>
<div class="page">
<div class="wrap" style="padding-top: 24px">
<header class="topnav glass">
<a class="brand" href="./"><svg width="30" height="20" viewBox="0 0 30 20" aria-hidden="true"><path d="M2 5h12M2 10h9M2 15h12" stroke="#8aa9ff" stroke-width="2.4" stroke-linecap="round"/><circle cx="21" cy="10" r="6" fill="#8aa9ff"/></svg><span>Tachyon</span></a>
<nav aria-label="Main"><a class="topnav-link" href="./">Home</a><a class="topnav-link" href="docs/">Docs</a></nav>
<a class="btn btn-sm" href="https://github.com/moderniselife/tachyon">GitHub</a>
</header>
</div>
<main class="prose">
{body}
</main>
<footer class="foot"><div class="wrap"><span class="brand">Tachyon</span><a class="muted" href="docs/">Docs</a><a class="muted" href="https://github.com/moderniselife/tachyon">GitHub</a><a class="muted" href="credits.html">Credits</a><span class="dim legal">Open source under AGPL-3.0-or-later. Film artwork: Blender Foundation open movies (CC BY).</span></div></footer>
</div>
</body>
</html>
"""


class Collect(HTMLParser):
    """Collects ids and internal references (href/src) of one HTML file."""

    def __init__(self):
        super().__init__()
        self.ids, self.refs, self.imgs = set(), [], []

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if a.get("id"):
            self.ids.add(a["id"])
        if tag == "a" and a.get("name"):
            self.ids.add(a["name"])
        for k in ("href", "src"):
            if a.get(k):
                self.refs.append((tag, k, a[k]))
        if tag == "img":
            self.imgs.append(a)


def check_site():
    """Crawls every built HTML file: internal links, fragments, images and assets must exist."""
    pages = {}
    for f in OUT.rglob("*.html"):
        c = Collect()
        c.feed(f.read_text(encoding="utf-8"))
        pages[f] = c
    bad = []
    for f, c in pages.items():
        rel = f.relative_to(OUT).as_posix()
        for tag, _, ref in c.refs:
            if re.match(r"^(https?:|mailto:|data:|javascript:|//)", ref):
                continue
            path, _, frag = ref.partition("#")
            path = path.partition("?")[0]
            if not path:
                target = f
            else:
                if path.startswith("/"):
                    target = OUT / path.lstrip("/")
                else:
                    target = (f.parent / path)
                    target = OUT / posixpath.normpath(posixpath.join(posixpath.dirname(rel), path))
                if path.endswith("/") or target.is_dir():
                    target = target / "index.html"
            if not target.exists():
                bad.append(f"{rel}: {ref} (no such {'image' if tag == 'img' else 'file'})")
            elif frag and target.suffix == ".html" and frag not in pages[target].ids:
                bad.append(f"{rel}: {ref} (no such section)")
        if not rel.startswith("docs/"):
            for im in c.imgs:
                if not (im.get("width") and im.get("height")) or im.get("alt") is None:
                    bad.append(f"{rel}: <img src={im.get('src')}> needs width, height and alt")
    return bad, len(pages)


def main():
    check = "--check" in sys.argv
    if OUT.exists():
        shutil.rmtree(OUT)
    DOCS_OUT.mkdir(parents=True)
    shutil.copy(HERE / "style.css", DOCS_OUT / "style.css")
    (OUT / ".nojekyll").write_text("")
    # marketing site at the root: index.html, credits.html (from CREDITS.md), css, js, favicon, images
    for f in MARKETING.iterdir():
        if f.suffix in (".html", ".css", ".js", ".svg"):
            shutil.copy(f, OUT / f.name)
    shutil.copytree(MARKETING / "img", OUT / "img")
    cbody, _ = render((MARKETING / "CREDITS.md").read_text(encoding="utf-8"))
    (OUT / "credits.html").write_text(CREDITS.format(body=cbody, site=SITE), encoding="utf-8")
    for n, (name, src, title, _) in enumerate(PAGES):
        body, heads = render(src.read_text(encoding="utf-8"))
        prev_l = PAGES[n - 1] if n else None
        next_l = PAGES[n + 1] if n + 1 < len(PAGES) else None
        pager = '<nav class="pager" aria-label="Previous and next page">'
        pager += f'<a href="{prev_l[0]}.html">&larr; {html.escape(prev_l[2])}</a>' if prev_l else "<span></span>"
        pager += f'<a href="{next_l[0]}.html">{html.escape(next_l[2])} &rarr;</a>' if next_l else "<span></span>"
        pager += "</nav>"
        edit = str(src.relative_to(DOCS.parent))
        page = TEMPLATE.format(title=html.escape(title), repo=REPO, nav=nav_html(name), body=body, pager=pager, edit=edit)
        (DOCS_OUT / f"{name}.html").write_text(page, encoding="utf-8")
        if name != "index":  # /index.html is the marketing page now
            target = f"docs/{name}.html"
            (OUT / f"{name}.html").write_text(REDIRECT.format(target=target, target_js=repr(target), site=SITE), encoding="utf-8")
    bad, count = check_site()
    print(f"built {len(PAGES)} docs pages, the marketing page, credits and {len(PAGES) - 1} redirects into {OUT.relative_to(DOCS.parent)} ({count} HTML files checked)")
    if bad:
        print("broken internal links:\n  " + "\n  ".join(sorted(set(bad))))
        if check:
            sys.exit(1)


if __name__ == "__main__":
    main()
