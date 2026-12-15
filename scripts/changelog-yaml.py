#!/usr/bin/env python3
"""Render CHANGELOG.md as the chglog YAML nfpm reads (`changelog:` key).

    scripts/changelog-yaml.py [CHANGELOG.md] > packaging/changelog.yaml

nfpm turns this into the RPM %changelog and the Debian changelog.gz, so the
package metadata comes from the same file the release notes do. Dates come
from the `## [version] — YYYY-MM-DD` headings; `Unreleased` is skipped.
"""

import re
import sys
import textwrap
from pathlib import Path

PACKAGER = "chethan62 <chethan62@users.noreply.github.com>"
HEAD = re.compile(r"^## \[([^\]]+)\]\s*(?:—\s*(\d{4}-\d{2}-\d{2}))?")

text = Path(sys.argv[1] if len(sys.argv) > 1 else "CHANGELOG.md").read_text()

entries: list[dict] = []
for line in text.splitlines():
    m = HEAD.match(line)
    if m:
        entries.append({"version": m.group(1), "date": m.group(2), "changes": []})
        continue
    if not entries or not entries[-1]["date"] or entries[-1]["version"] == "Unreleased":
        continue
    if line.startswith("- "):
        entries[-1]["changes"].append(line[2:].strip())
    elif line.startswith("  ") and entries[-1]["changes"] and line.strip():
        entries[-1]["changes"][-1] += " " + line.strip()


def q(s: str) -> str:
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


out = []
for e in entries:
    if not e["date"] or not e["changes"]:
        continue
    # rpmlint's incoherent-version-in-changelog compares the newest entry with
    # the RPM EVR, and nfpm gives every RPM release 1 — so the semver here
    # carries that release (`18.12.0-1`), matching `torrentx-18.12.0-1.x86_64.rpm`.
    out.append(f"- semver: {e['version']}-1")
    out.append(f"  date: {e['date']}T00:00:00Z")
    out.append(f"  packager: {q(PACKAGER)}")
    # The Debian template only writes "<version> <distribution>; urgency=..."
    # when the entry has a `deb:` block — without it lintian reports
    # syntax-error-in-debian-changelog.
    out.append("  deb:")
    out.append("    urgency: medium")
    out.append("    distributions: [unstable]")
    out.append("  changes:")
    for note in e["changes"]:
        # Debian changelog lines are capped at 80 columns; wrap the note so the
        # generated changelog.Debian.gz passes lintian.
        wrapped = "\n".join(textwrap.wrap(note, width=70, break_long_words=False, break_on_hyphens=False))
        out.append(f"    - note: {q(wrapped)}")
print("\n".join(out))
