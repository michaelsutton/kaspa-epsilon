#!/usr/bin/env bash
# Generate once. Compare both observers with the exact same frozen input.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target
out=$(mktemp -d target/round.XXXXXXXX)
printf 'Frozen exercise in %s\n' "$out"
cargo run --quiet --locked --example make_case -- "${1:-5}" > "$out/frame.json"
for mode in witness replay; do
    cargo run --quiet --locked --example predict -- "$mode" < "$out/frame.json" > "$out/$mode.json"
    printf '%s ' "$mode"
    cargo run --quiet --locked --example score -- "$out/frame.json" < "$out/$mode.json"
done
