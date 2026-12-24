#!/usr/bin/env bash
# Run a tui-do binary on an emulated x86-64 processor with no AVX, and fail if it crashes
# (BUG-39). Needs qemu-user. Uses a scratch config and store, and contacts nothing.
#
#   scripts/check-baseline-cpu.sh target/x86_64-unknown-linux-musl/release/tui-do
set -euo pipefail

binary=$1
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
printf 'server:\n  url: http://127.0.0.1:9\n' > "$scratch/config.yaml"

said=$(TUI_DO_CONFIG="$scratch/config.yaml" TUI_DO_DB="$scratch/tui-do.db" \
    TUI_DO_API_TOKEN=unused \
    qemu-x86_64 -cpu qemu64 "$binary" add --offline 'baseline check' 2>&1) || true
echo "$said"
grep -q 'no project to add to' <<< "$said" \
    || { echo "did not run on a baseline x86-64 processor" >&2; exit 1; }
