#!/bin/sh
# Runs this checkout's xtask, built fresh from its source first, from a
# target dir of its own.
#
# Why (Claude's call, the owner's delegation 2026-11-30): sessions that
# share a checkout ran a prebuilt xtask from their own target dir, because
# `cargo xtask` can't relink target/debug/xtask.exe while another session's
# long xtask (a game run, a relay) holds it open on Windows. A prebuilt
# binary goes stale the moment anyone edits xtask's source, and xtask then
# refuses to run ("older than its source"): on 2026-12-24 two A50 kit
# builds stopped that way while the owner waited. Building and running in
# one step keeps the stale check's protection (a stale tool never builds a
# kit) and removes the refusal: the binary is always this source's.
#
# Usage: tools/xt/xt.sh <xtask command> [args]   (XT_TARGET to pick the dir)
set -e
cd "$(dirname "$0")/../.."
dir=${XT_TARGET:-target/xt-own}
cargo build -q -p xtask --target-dir "$dir"
exe="$dir/debug/xtask"
[ -x "$exe.exe" ] && exe="$exe.exe"
exec "$exe" "$@"
