# Optional external application fixtures

Run these commands from the [project root](../README.md). Supply these sources independently. They are excluded from the default checks and the source bundle.

## Layout controls

```bash
cargo run --locked --example layouts -- /path/to/first/artifact.json /path/to/second/artifact.json
```

The original Argent, KCC20 and chess fixtures yielded 56 records, 50 distinct scripts. All 56 proposals matched both the declared state span and the template hash. Every record is scored even if bytecode repeats. This tests segmentation of already opened scripts. A hand-written predicate in [the negative controls](../tests/probe.rs) also matches the prologue despite using a fixed constant.

## Application controls

```bash
bash examples/controls.sh \
  /path/to/Account.sil \
  /path/to/Vault.sil \
  /path/to/zk_dispatch \
  /path/to/argentc
```

The original runs used external sources that are not distributed here. Supply the KAA and receive-vault contracts, the STWO dispatch example directory with its Argent sources and an Argent compiler. Generated files stay under target. SilverScript 1.0.3 compiles the fixture inputs separately from observation.

| Case | What the replay recovered | What the client gains |
| --- | --- | --- |
| KAA a0732be, Account.use | Changed 147-byte script, 33-byte encoded state, amount unchanged | The span matches the known controller field. Its label requires a schema. The controller input is a stand-in. |
| kaspa-ots-chain 140884c, Vault.receive | Unchanged 7,073-byte script, 75-byte state in three pushes, balance from 1 to 2 KAS | Reuse the opening while reporting the new amount. Only the older deposit path ran. |
| STWO dispatch, two OutputLog callers | Two live application outputs sharing one lock under distinct covenant IDs. Both opened with read tracing off. | All live P2SH outputs were already open. The trace records reads for diagnostics only. |

The reserve model protects selected covenant IDs under a script-payload quota. A second instance with only the snapshot misses initially, rejects a wrong answer, accepts a verified opening and serves it through 1,024 unrelated offers. A separate test covers two references, actual exhaustion, stale replies and immediate release on last spend. A [second experiment](../examples/vault/reliability.rs) uses real cache checkpoints and 128 competing live locks. Under a tight budget normal admission depends on arrival order. The separate reserve protects a known covenant in this case. Automatic discovery of unfamiliar vaults, total resource accounting and reliable cross-node availability remain open.

For STWO the local compiler rejected a `blake2s` reference in the full service. The harness extracts the receipt actor, state and claim helper from the branch and uses a synthetic receipt. Both applications read the same 71-byte prefix that the receipt reads from itself. A mismatched second claim fails at input 2. The equality of openings checks that tracing leaves the ordinary result unchanged. No new discovery algorithm uses the reads here. A 32-byte tag in a push is only a candidate method ID. This tests settlement only. The consumed receipt cannot tell a wallet which implementation will serve a future call. A verified template could separately describe a service dependency if a transaction builder needs it.
