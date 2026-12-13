#!/usr/bin/env python3
"""Fail when a markdown link points at a heading that does not exist.

`[Filters & sorting](#filters--sorting)` silently does nothing once the heading
is renamed, and nothing else in CI reads the docs. This is the machine check
for that.

Only intra-document links (`](#anchor)`) are checked: the repo has no
cross-file anchors today, and resolving relative paths would buy nothing.

A link whose anchor matches more than one heading is reported as a warning, not
a failure: GitHub numbers the second one `#foo-1`, so the link reaches only the
first. Only *linked* duplicates are reported — CHANGELOG repeats `### Added`
under every release by convention, and nothing links to it, so warning on the
headings alone would be noise nobody reads.
"""
import re
import subprocess
import sys


def slug(heading: str) -> str:
    """GitHub's anchor for a heading: lowercase, drop punctuation, spaces -> hyphens."""
    s = heading.strip().lower()
    s = re.sub(r"[^\w\s-]", "", s)
    return s.replace(" ", "-")


def blank(m: re.Match) -> str:
    """Replace a span with spaces, keeping newlines so line numbers stay true."""
    return re.sub(r"[^\n]", " ", m.group(0))


def scan(text: str) -> tuple[list[str], list[str], int]:
    """Check one document. Returns (broken, warnings, links_checked)."""
    heads: dict[str, list[int]] = {}
    for m in re.finditer(r"^#{1,6}\s+(.+)$", text, re.M):
        heads.setdefault(slug(m.group(1)), []).append(text[: m.start()].count("\n") + 1)
    # A link inside a fence or a code span is an example, not a link.
    body = re.sub(r"```.*?```", blank, text, flags=re.S)
    body = re.sub(r"`[^`\n]*`", blank, body)
    broken: list[str] = []
    warnings: list[str] = []
    warned: set[str] = set()
    checked = 0
    for m in re.finditer(r"\]\(#([^)]+)\)", body):
        checked += 1
        target = m.group(1)
        line = text[: m.start()].count("\n") + 1
        if target not in heads:
            broken.append(f"{line} -> #{target}")
        elif len(heads[target]) > 1 and target not in warned:
            warned.add(target)
            where = ", ".join(str(n) for n in heads[target])
            warnings.append(
                f"{line} -> #{target} is ambiguous (headings at {where}); "
                "the link reaches only the first"
            )
    return broken, warnings, checked


def main() -> int:
    files = subprocess.run(
        ["git", "ls-files", "*.md"], capture_output=True, text=True, check=True
    ).stdout.split()
    broken: list[str] = []
    warnings: list[str] = []
    checked = 0
    for path in files:
        with open(path, encoding="utf-8") as f:
            b, w, n = scan(f.read())
        broken += [f"{path}:{m}" for m in b]
        warnings += [f"{path}:{m}" for m in w]
        checked += n
    for w in warnings:
        print(f"WARN: {w}")
    if broken:
        print(f"FAIL: {len(broken)} of {checked} intra-doc anchors point at no heading")
        for b in broken:
            print(f"  {b}")
        return 1
    print(f"doc-anchors: ok ({checked} links)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
