#!/bin/sh
# One sha256sums.txt for the whole release, built here from the published
# assets. Each build job used to upload its own checksum file (linux, macos,
# windows, freebsd) because it could only hash what it had just built; a user
# had to pick the right one of four. The build jobs now publish binaries only,
# and this runs once after all of them have finished.
#
#   scripts/release-checksums.sh v18.12.0
set -eu

tag="${1:-${GITHUB_REF_NAME:?usage: release-checksums.sh <tag>}}"
repo="${REPO:-${GITHUB_REPOSITORY:-chethan62/torrentx}}"
v="${tag#v}"

bins="TorrentX-$v-x86_64.AppImage
torrentx-v$v-x86_64-linux.tar.gz
torrentx_${v}_amd64.deb
torrentx-$v-1.x86_64.rpm
TorrentX-$v-windows-x64.zip
TorrentX-$v-windows-arm64.zip
TorrentX-$v-arm64-mac.dmg
torrentx-v$v-x86_64-freebsd.tar.gz
TorrentX-$v-arm64-android.apk"

have=$(gh release view "$tag" -R "$repo" --json assets -q '.assets[].name' 2>/dev/null || true)
missing=""
for a in $bins; do
    printf '%s\n' "$have" | grep -qx -- "$a" || missing="$missing $a"
done
if [ -n "$missing" ]; then
    echo "release-checksums: $tag is missing:$missing" >&2
    exit 1
fi

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT INT TERM
gh release download "$tag" -R "$repo" -D "$dir" --clobber
rm -f "$dir/sha256sums.txt"
(cd "$dir" && printf '%s\n' "$bins" | xargs sha256sum | LC_ALL=C sort -k2 > sha256sums.txt)
gh release upload "$tag" "$dir/sha256sums.txt" -R "$repo" --clobber
echo "release-checksums: sha256sums.txt covers $(wc -l < "$dir/sha256sums.txt" | tr -d ' ') artefacts"
