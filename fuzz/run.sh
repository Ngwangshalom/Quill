#!/bin/sh
# Builds the fuzz targets and runs one:  fuzz/run.sh program 60
# What it finds is kept in fuzz/artifacts. macOS runs it in a sandbox.
set -e
target=${1:?"Say which target to run: program, json, numbers or web."}
seconds=${2:-60}
here=$(cd "$(dirname "$0")" && pwd)
"$here/build.sh" --bin "$target"
mkdir -p "$here/corpus/$target" "$here/artifacts/$target/work"
python3 "$here/tools/seeds.py" "$here/corpus"
python3 "$here/tools/words.py" > "$here/artifacts/quill.dict"
program=$(ls "${FUZZ_TARGET_DIR:-$here/target}"/*/release/"$target" | head -1)
work="$here/artifacts/$target/work"
cd "$work"
if [ "$(uname)" = Darwin ]; then
    set -- sandbox-exec -D "WORK=$here" -f "$here/tools/sandbox.sb" "$program"
elif [ "${QUILL_FUZZ_UNGUARDED:-}" = 1 ]; then
    set -- "$program"
else
    echo "Generated programs can write files and use the network, and only macOS has a sandbox here."
    echo "Run this in a container without a network, with QUILL_FUZZ_UNGUARDED=1."
    exit 1
fi
TMPDIR="$work" exec "$@" "$here/corpus/$target" -dict="$here/artifacts/quill.dict" \
    -artifact_prefix="$here/artifacts/$target/" -max_total_time="$seconds" \
    -timeout=10 -rss_limit_mb=2048 -max_len=4096
