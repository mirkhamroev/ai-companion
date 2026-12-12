#!/bin/sh
set -eu

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
runtime="$root/.runtime/queue"
mkdir -p "$runtime"
(
    # Cargo builds an isolated copy, even if a lockfile or build setting changes later.
    src=$(mktemp -d)
    trap 'rm -rf "$src"' EXIT
    cp -R "$root/job-queue/src" "$root/job-queue/Cargo.toml" "$root/job-queue/Cargo.lock" "$src/"
    cargo build --locked --offline --manifest-path "$src/Cargo.toml" --target-dir "$runtime/build"
)
cd "$runtime"
exec ./build/debug/job-queue
