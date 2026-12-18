#!/bin/sh
# Fails when a production thread::spawn is added or removed without the audit in
# docs/background-threads.md being revisited. Deliberately textual: it counts
# spawn sites before each file's first #[cfg(test)], so test modules (which spawn
# mock servers freely) are excluded by position, and no Rust is parsed.
set -eu
cd "$(dirname "$0")/.."

# Bump this together with the table in docs/background-threads.md.
expected=14

actual=$(
    for f in $(git ls-files 'src/*.rs'); do
        awk '/#\[cfg\(test\)\]/{exit} /thread::spawn/{c++} END{print c+0}' "$f"
    done | awk '{s+=$1} END{print s+0}'
)

if [ "$actual" -ne "$expected" ]; then
    echo "FAIL: $actual production thread::spawn sites, expected $expected"
    echo "  A worker was added or removed. Audit it against docs/background-threads.md"
    echo "  (does it set a flag before spawning? is that flag cleared on a panic?),"
    echo "  then bump 'expected' here to match."
    exit 1
fi
echo "thread-audit: ok ($actual sites)"
