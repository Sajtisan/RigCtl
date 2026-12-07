#!/usr/bin/env python3
"""Repository-wide local Markdown link and heading-anchor check.

Checks tracked and non-ignored untracked Markdown files. Ignores fenced code and
inline code for extraction, resolves inline and reference-style links, and
computes GitHub-style heading slugs (including duplicate-heading suffixes) plus
explicit HTML anchors. External URLs are counted and reported as not fetched.

Exit status is nonzero when any local link or anchor is broken, so this script is
usable directly in continuous integration.
"""
import re
import subprocess
import sys
import unicodedata
import urllib.parse
from pathlib import Path

ROOT = Path(subprocess.run(
    ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
).stdout.strip())

def markdown_files():
    tracked = subprocess.run(
        ["git", "ls-files", "-z", "*.md"], cwd=ROOT, capture_output=True, check=True
    ).stdout.split(b"\0")
    untracked = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard", "-z", "*.md"],
        cwd=ROOT, capture_output=True, check=True,
    ).stdout.split(b"\0")
    return sorted({Path(p.decode()) for p in tracked + untracked if p})

def strip_code(text):
    lines = text.splitlines()
    out = []
    fence = None
    for line in lines:
        stripped = line.strip()
        if fence:
            if stripped.startswith(fence):
                fence = None
            continue
        match = re.match(r"^(`{3,}|~{3,})", stripped)
        if match:
            fence = match.group(1)
            continue
        out.append(line)
    without_fences = "\n".join(out)
    for pattern in (r"`[^`]*`", r"``[^`]*``"):
        without_fences = re.sub(pattern, "", without_fences)
    return without_fences

def slug(text):
    text = re.sub(r"!\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"\[([^\]]*)\]\[[^\]]*\]", r"\1", text)
    text = re.sub(r"<[^>]+>", "", text)
    text = text.replace("`", "")
    text = re.sub(r"[*_~]", "", text)
    text = text.strip().lower()
    kept = []
    for char in text:
        if char.isalnum() or char in "-_ ":
            kept.append(char)
    return "".join(kept).replace(" ", "-")

def anchors(path):
    text = path.read_text(encoding="utf-8")
    result = set()
    fence = None
    counts = {}
    for line in text.splitlines():
        stripped = line.strip()
        if fence:
            if stripped.startswith(fence):
                fence = None
            continue
        match = re.match(r"^(`{3,}|~{3,})", stripped)
        if match:
            fence = match.group(1)
            continue
        for explicit in re.findall(r"""(?:id|name)=["']([^"']+)["']""", line):
            result.add(explicit)
        heading = re.match(r"^#{1,6}\s+(.*?)\s*#*\s*$", line)
        if not heading:
            continue
        base = slug(heading.group(1))
        count = counts.get(base, 0)
        counts[base] = count + 1
        result.add(base if count == 0 else f"{base}-{count}")
    return result

LINK = re.compile(r"!?\[[^\]]*\]\(\s*([^)\s]+)(?:\s+[\"'][^\"']*[\"'])?\s*\)")
REF_DEF = re.compile(r"^\s{0,3}\[([^\]]+)\]:\s*(\S+)", re.MULTILINE)
REF_USE = re.compile(r"!?\[([^\]]*)\]\[([^\]]*)\]")
EXTERNAL = re.compile(r"^[a-zA-Z][a-zA-Z0-9+.-]*:")

files = markdown_files()
anchors_cache = {}
checked = 0
external = 0
failures = []

for relative in files:
    path = ROOT / relative
    text = strip_code(path.read_text(encoding="utf-8"))
    links = [(m.group(1), m.start()) for m in LINK.finditer(text)]
    definitions = {m.group(1).strip().lower(): m.group(2) for m in REF_DEF.finditer(text)}
    for match in REF_USE.finditer(text):
        label = (match.group(2) or match.group(1)).strip().lower()
        if label in definitions:
            links.append((definitions[label], match.start()))
    for target, offset in links:
        target = target.strip("<>")
        if not target or target.startswith("#"):
            location = path
            fragment = target[1:] if target.startswith("#") else ""
        elif EXTERNAL.match(target):
            external += 1
            continue
        else:
            raw_path, _, fragment = target.partition("#")
            raw_path = urllib.parse.unquote(raw_path)
            location = (path.parent / raw_path).resolve()
            if not location.exists():
                line = text.count("\n", 0, offset) + 1
                failures.append(f"{relative}:{line}: missing target {target}")
                continue
        checked += 1
        if fragment:
            if not location.is_file() or location.suffix.lower() != ".md":
                line = text.count("\n", 0, offset) + 1
                failures.append(f"{relative}:{line}: fragment on non-Markdown target {target}")
                continue
            if location not in anchors_cache:
                anchors_cache[location] = anchors(location)
            if fragment not in anchors_cache[location]:
                line = text.count("\n", 0, offset) + 1
                failures.append(f"{relative}:{line}: missing anchor {target}")

for failure in failures:
    print(failure)
print(f"markdown files: {len(files)}; local links checked: {checked}; "
      f"external links not fetched: {external}; failures: {len(failures)}")
sys.exit(1 if failures else 0)
