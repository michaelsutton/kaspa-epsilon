#!/usr/bin/env bash
# Run the application controls with a local Argent compiler and local sources.
# Usage: bash examples/controls.sh /path/to/Account.sil /path/to/Vault.sil /path/to/zk_dispatch /path/to/argentc
set -euo pipefail
account=${1:?Account.sil}
vault=${2:?Vault.sil}
src=${3:?zk_dispatch directory}
argentc=${4:?argentc path}
mkdir -p target
out=$(mktemp -d target/settlement.XXXXXXXX)
printf 'Keeping generated experiment files in %s\n' "$out"
cargo run -q --locked --example vault -- "$account" "$vault"
cp "$src"/{claim,consumer}.ag "$out/"
# Only the public settlement interface participates in this control.
{
    grep '^import' "$src/service.ag"
    sed -n '/^state ReceiptState {/,/^}/p; /^fn checked_claim(/,/^}/p; /^actor Receipt /,/^}/p' "$src/service.ag"
    echo 'app ReceiptOnly { actor Receipt; }'
} > "$out/receipt.ag"
"$argentc" build "$out/consumer.ag" --out "$out/consumer"
"$argentc" build "$out/receipt.ag" --out "$out/receipt"
cargo run -q --locked --example dispatch -- "$out/consumer/sil/OutputLog.sil" "$out/receipt/sil/Receipt.sil"
