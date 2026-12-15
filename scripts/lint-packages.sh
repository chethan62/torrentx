#!/bin/sh
# Lint the packaged artefacts in dist/ (lintian for .deb, rpmlint for .rpm).
#
#   scripts/lint-packages.sh              # every dist/*.deb and dist/*.rpm
#   scripts/lint-packages.sh FILE...      # named packages only
#   scripts/lint-packages.sh --local      # never use a container
#   scripts/lint-packages.sh --docker     # force docker
#   scripts/lint-packages.sh --podman     # force podman
#
# With no flag the tool on PATH wins; otherwise the check runs in a container
# (debian:stable+lintian, fedora:latest+rpmlint) under docker, else podman.
set -eu
cd "$(dirname "$0")/.."

runtime=auto
files=""
for a in "$@"; do
    case "$a" in
        --docker) runtime=docker ;;
        --podman) runtime=podman ;;
        --local) runtime=local ;;
        -h|--help) sed -n '2,11p' "$0"; exit 0 ;;
        -*) echo "lint-packages: unknown option $a" >&2; exit 2 ;;
        *) files="$files $a" ;;
    esac
done
if [ -z "${files# }" ]; then
    set -- dist/*.deb dist/*.rpm
else
    set --
    for f in $files; do set -- "$@" "$f"; done
fi

have() { command -v "$1" >/dev/null 2>&1; }

pick_runtime() {
    if [ "$runtime" != auto ]; then printf '%s\n' "$runtime"; return 0; fi
    if have docker && docker info >/dev/null 2>&1; then echo docker; return 0; fi
    if have podman && podman info >/dev/null 2>&1; then echo podman; return 0; fi
    return 1
}

status=0
for pkg in "$@"; do
    [ -e "$pkg" ] || { echo "lint-packages: no such file: $pkg" >&2; exit 2; }
    dir=$(cd "$(dirname "$pkg")" && pwd)
    base=$(basename "$pkg")
    case "$pkg" in
        *.deb)
            if [ "$runtime" = local ] || { [ "$runtime" = auto ] && have lintian; }; then
                have lintian || { echo "lint-packages: lintian not on PATH" >&2; exit 2; }
                lintian -EvIL +pedantic "$pkg" || status=$?
            else
                rt=$(pick_runtime) || { echo "lint-packages: no lintian, no docker/podman" >&2; exit 2; }
                echo "lintian ($rt, debian:stable): $pkg"
                "$rt" run --rm -v "$dir:/pkg:ro" debian:stable sh -c \
                    'apt-get update -qq >/dev/null 2>&1 && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq lintian >/dev/null 2>&1 && lintian -EvIL +pedantic "/pkg/$1"' _ "$base" || status=$?
            fi
            ;;
        *.rpm)
            if [ "$runtime" = local ] || { [ "$runtime" = auto ] && have rpmlint; }; then
                have rpmlint || { echo "lint-packages: rpmlint not on PATH" >&2; exit 2; }
                rpmlint "$pkg" || status=$?
            else
                rt=$(pick_runtime) || { echo "lint-packages: no rpmlint, no docker/podman" >&2; exit 2; }
                echo "rpmlint ($rt, fedora:latest): $pkg"
                "$rt" run --rm -v "$dir:/pkg:ro" fedora:latest sh -c \
                    'dnf install -y -q rpmlint >/dev/null 2>&1 && rpmlint "/pkg/$1"' _ "$base" || status=$?
            fi
            ;;
        *) echo "lint-packages: not a .deb or .rpm: $pkg" >&2; exit 2 ;;
    esac
done
exit "$status"
