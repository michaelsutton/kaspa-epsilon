#!/usr/bin/env bash
# Local developer check. No RPC, listening service, credentials or private fixtures.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3}
check_workspace() {
    local manifest=$1
    printf '\nChecking %s\n' "$manifest"
    cargo fmt --manifest-path "$manifest" --all --check
    cargo test --manifest-path "$manifest" --locked --workspace --all-targets
    cargo clippy --manifest-path "$manifest" --locked --workspace --all-targets -- -D warnings
}
check_workspace Cargo.toml
cargo run --quiet --locked --example blind
bash tools/round.sh
cargo run --quiet --locked --example durability -- 300 0

check_workspace plugin-lab/Cargo.toml
cargo build --quiet --manifest-path plugin-lab/Cargo.toml --locked --bins --target-dir "$PWD/plugin-lab/target"
plugin-lab/target/debug/plugin-host "$PWD/plugin-lab/target/debug/state-worker"

if [[ ${WITH_TN14:-0} == 1 ]]; then
    pinned=e14645cb9ff99d0d01ad10f3ac5833a7791ee2ff
    if [[ $(git -C ../rusty-kaspa rev-parse HEAD) != "$pinned" ]]; then
        printf 'TN14 check requires a sibling rusty-kaspa at %s\n' "$pinned" >&2
        exit 1
    fi
    check_workspace tn14/Cargo.toml
fi
printf '\nLocal checks passed.\n'
