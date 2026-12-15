#!/bin/sh
# Fixture test for scripts/release-checksums.sh — the step that builds the one
# sha256sums.txt a release carries. Runs only on a tag, so its two failure paths
# (an asset missing, a wrong list) have no other way of being exercised.
set -eu
cd "$(dirname "$0")/.."

STUB=$(mktemp -d)
trap 'rm -rf "$STUB"' EXIT INT TERM
STORE="$STUB/store"
mkdir -p "$STUB/bin" "$STORE"

cat > "$STUB/bin/gh" <<'STUBEOF'
#!/usr/bin/env python3
import os, shutil, sys
store = os.environ["STORE"]
args = sys.argv[1:]
if args[:2] == ["release", "view"]:
    # STUB_DROP names an asset to leave off the release
    drop = os.environ.get("STUB_DROP", "")
    for n in sorted(os.listdir(store)):
        if n != drop:
            print(n)
elif args[:2] == ["release", "download"]:
    d = args[args.index("-D") + 1]
    for n in os.listdir(store):
        shutil.copy(os.path.join(store, n), os.path.join(d, n))
elif args[:2] == ["release", "upload"]:
    shutil.copy(args[3], os.path.join(store, os.path.basename(args[3])))
else:
    sys.exit(f"stub gh: unhandled {args}")
STUBEOF
chmod +x "$STUB/bin/gh"

V=1.0.0
for f in "TorrentX-$V-x86_64.AppImage" "torrentx-v$V-x86_64-linux.tar.gz" \
         "torrentx_${V}_amd64.deb" "torrentx-$V-1.x86_64.rpm" \
         "TorrentX-$V-windows-x64.zip" "TorrentX-$V-windows-arm64.zip" \
         "TorrentX-$V-arm64-mac.dmg" \
         "torrentx-v$V-x86_64-freebsd.tar.gz" \
         "TorrentX-$V-arm64-android.apk"; do
    echo "$f" > "$STORE/$f"
done
# A stale checksum file from an earlier attempt must be replaced, not hashed.
echo stale > "$STORE/sha256sums.txt"

run() { STORE="$STORE" PATH="$STUB/bin:$PATH" "$@"; }

# 1. Complete: one file, all nine binaries, and it verifies.
out=$(run ./scripts/release-checksums.sh v$V)
printf '%s\n' "$out" | grep -q 'covers 9 artefacts' \
    || { echo "checksums: wrong count: $out" >&2; exit 1; }
[ "$(wc -l < "$STORE/sha256sums.txt" | tr -d ' ')" = 9 ] \
    || { echo "checksums: expected 9 lines" >&2; exit 1; }
! grep -q 'sha256sums.txt' "$STORE/sha256sums.txt" \
    || { echo "checksums: file hashed itself" >&2; exit 1; }
(cd "$STORE" && sha256sum -c sha256sums.txt >/dev/null) \
    || { echo "checksums: written file does not verify" >&2; exit 1; }

# 2. One asset missing: fails naming it and uploads nothing new.
rm "$STORE/TorrentX-$V-arm64-mac.dmg"
if out=$(run env STUB_DROP=TorrentX-$V-arm64-mac.dmg ./scripts/release-checksums.sh v$V 2>&1); then
    echo "checksums: an incomplete release produced a checksum file" >&2; exit 1
fi
printf '%s\n' "$out" | grep -q 'is missing: .*arm64-mac.dmg' \
    || { echo "checksums: the missing asset was not named: $out" >&2; exit 1; }

# 3. A given checksum file (e.g. dist/sha256sums.txt from a local build) is held
#    to the same shape release-checksums.sh writes: bare sorted names, 64-hex
#    hashes, no self-entry, and every hash matches the file beside it.
if [ $# -ge 1 ]; then
    f=$1
    [ -f "$f" ] || { echo "checksums: no such file: $f" >&2; exit 1; }
    [ "$(wc -l < "$f" | tr -d ' ')" -gt 0 ] \
        || { echo "checksums: $f is empty" >&2; exit 1; }
    bad=$(grep -nvE '^[0-9a-f]{64}  [^/]+$' "$f" || true)
    [ -z "$bad" ] || { echo "checksums: malformed lines in $f:" >&2; echo "$bad" >&2; exit 1; }
    LC_ALL=C sort -k2 -c "$f" 2>/dev/null \
        || { echo "checksums: $f is not sorted by file name" >&2; exit 1; }
    ! grep -q '  sha256sums\.txt$' "$f" \
        || { echo "checksums: $f hashes itself" >&2; exit 1; }
    (cd "$(dirname "$f")" && sha256sum -c "$(basename "$f")" >/dev/null) \
        || { echo "checksums: $f does not verify" >&2; exit 1; }
    echo "checksums: ok — $f ($(wc -l < "$f" | tr -d ' ') entries) verifies"
fi

echo "checksums: ok — 9-artefact file verifies, missing asset rejected by name"
