#!/bin/sh
# Builds the fuzz targets with stable Rust, using the flags `cargo fuzz` uses.
set -e
cd "$(dirname "$0")"
host=$(rustc -vV | sed -n 's/^host: //p')
export RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 \
-Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table \
-Cllvm-args=-sanitizer-coverage-trace-compares --cfg fuzzing -Cforce-frame-pointers=yes"
case "$host" in *apple*) RUSTFLAGS="$RUSTFLAGS -Clink-arg=-Wl,-undefined,dynamic_lookup" ;; esac
cargo build --release --target "$host" --target-dir "${FUZZ_TARGET_DIR:-target}" "$@"
