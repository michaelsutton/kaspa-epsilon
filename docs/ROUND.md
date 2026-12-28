# Four-output example · exact live openings

You have one accepted-transaction-shaped input and four live P2SH outputs. Which redeem scripts can you give the wallet at this checkpoint? Score every row, including the output for which you have no answer.

## Run a round

From the project root on Linux with a recent stable Rust toolchain, run `bash tools/round.sh 24`. Use `CARGO_NET_OFFLINE=true` if the Cargo cache is populated. The script prints the fresh directory and two JSON summaries. You can also run each step separately.

```bash
mkdir -p target
d=$(mktemp -d target/round.XXXXXXXX)
cargo run -q --locked --example make_case -- 24 > "$d/frame.json"
cargo run -q --locked --example predict -- witness < "$d/frame.json" > "$d/witness.json"
cargo run -q --locked --example predict -- replay < "$d/frame.json" > "$d/replay.json"
cargo run -q --locked --example score -- "$d/frame.json" < "$d/replay.json"
```

To try your own observer, replace only the prediction command. Give it the frame on stdin and capture one JSON reply on stdout. Keep diagnostics on stderr. Use the independent scorer on the **same** frame. The generator randomizes an unrelated output, so a newly generated file has a different ID even with the same initial counter. Archive the frozen input with each reproducible case if permitted.

## Format 1

The [frame type](../examples/round/frame.rs) uses the pinned Rust Kaspa transaction and UTXO JSON encodings. `version` is 1, `view` is a synthetic checkpoint identifier, `tx` is fully populated by the ordered `spent` array, and `live` contains pairs of outpoint and ledger entry. Only P2SH entries appear in this exercise. This single-transaction fixture uses the transaction ID for its view token. Actual virtual views must distinguish changes at the same selected tip.

The [prediction type](../examples/round/mod.rs) contains `version`, the same `view`, and `rows`. Each row pairs an outpoint copied from the frame with either a JSON array of byte values or `null` for unknown. Preserve every outpoint exactly once. Order is immaterial. For an all-unknown baseline, run the following inside the shell session above with jq installed.

```bash
jq '{version,view,rows:[.live[] | [.[0],null]]}' "$d/frame.json" |
  cargo run -q --locked --example score -- "$d/frame.json"
```

The [scorer](../examples/score.rs) needs no secret key or source labels. It rebuilds each claimed lock independently and rejects incorrect bytes, duplicate or omitted rows, wrong views and extra outpoints. It limits predictions to 1 MiB. It counts rows and native sompi individually and counts distinct locks separately. One exact script can serve several outpoints. The scorer gives credit for the rows actually answered. It takes membership and balances only from the organizer's frame.

| Observer | Live rows | Distinct locks | Sompi |
| --- | ---: | ---: | ---: |
| Abstain | 0 / 4 | 0 / 3 | 0 / 400,000,000 |
| Witness reuse | 1 / 4 | 1 / 3 | 100,000,000 / 400,000,000 |
| Replay | 3 / 4 | 2 / 3 | 300,000,000 / 400,000,000 |

This is a **public development case**. The [generator](../examples/make_case.rs) uses a real SilverScript compiler and a synthetic script-level transaction. Its source is visible. Local process separation makes inputs clear and does not prevent cheating. The runner assumes a trusted local frame and reviewed programs. No live node, private application source or untrusted program execution is needed.

For a new research claim, let an independent contributor hold out an entire family or version. Freeze predictions before revealing the next event. Preserve the public control and report a separate result for prior knowledge. Score field layouts or semantic claims separately. A script opening alone cannot prove either.
