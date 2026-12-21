"""Validate relative Markdown links with exact path case and document anchors."""
from functools import cache
from pathlib import Path, PurePosixPath
import re
import sys
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r"\[[^\]\n]+\]\(<?([^\s<>()]+)>?(?:\s+\"[^\"]*\")?\)")
FENCE = re.compile(r"(?ms)^\s*([\x60~]{3,})[^\n]*\n.*?^\s*\1[^\n]*$")
HEADING = re.compile(r"(?m)^#{1,6}\s+(.+?)(?:\s+#+)?\s*$")


def text(path):
    return FENCE.sub("", path.read_text(encoding="utf-8"))


@cache
def anchors(path):
    contents = text(path)
    names = set(re.findall(r'\b(?:id|name)=["\']([^"\']+)["\']', contents))
    repetitions = {}
    for heading in HEADING.findall(contents):
        heading = re.sub(r"\[([^]]+)\]\([^)]+\)", r"\1", heading)
        slug = re.sub(r"[^\w\s-]", "", heading.lower()).replace(" ", "-")
        count = repetitions.get(slug, 0)
        repetitions[slug] = count + 1
        names.add(slug if count == 0 else f"{slug}-{count}")
    return names


def exact_target(document, relative):
    current = document.parent
    for part in PurePosixPath(unquote(relative)).parts:
        if part == "..":
            current = current.parent
        elif part != ".":
            if not current.is_dir() or part not in {entry.name for entry in current.iterdir()}:
                return None
            current = current / part
    return current if current.is_relative_to(ROOT) else None


documents = [ROOT / "README.md", *sorted((ROOT / "docs").rglob("*.md"))]
errors = []
for document in documents:
    for match in LINK.finditer(text(document)):
        address = urlsplit(match[1])
        if address.scheme or address.netloc or address.path.startswith("/"):
            continue
        target = exact_target(document, address.path) if address.path else document
        anchor = unquote(address.fragment)
        if target is None or (anchor and target.suffix == ".md" and anchor not in anchors(target)):
            errors.append(f"{document.relative_to(ROOT)}: {match[1]}")
if errors:
    print("\n".join(errors), file=sys.stderr)
    raise SystemExit(1)
print(f"Verified relative links in {len(documents)} documents")
