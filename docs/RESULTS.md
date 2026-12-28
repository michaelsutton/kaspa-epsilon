# What the experiments establish

Experiments beginning 26 December 2026. The [project](../README.md) is a standalone research prototype. All measurements below are development controls. Some use a real TN14 node as specified. No network-wide P2SH coverage estimate follows from them.

## What changes the design

| Question | Evidence | Decision |
| --- | --- | --- |
| Does executing the input add live knowledge? | [Frozen counter](ROUND.md) at one synthetic post-transaction checkpoint. Witness reuse answered 1 of 4 outputs. Execution answered 3 of 4. The fourth remained unresolved. | Keep the cheap witness path independent. Add replay under a separate compute budget. |
| Can a script tell us its state boundary? | 56 external artifact records, 50 distinct opened scripts, all 56 candidate spans and template hashes matched. A hand-written predicate with a fixed constant also matches the pattern. | Expose the candidate and evidence beside the verified opening. A layout match alone cannot identify mutable state. |
| Is a warm cache sufficient for a supported vault? | [Application controls](../examples/vault/reliability.rs) recovered full KAA and older receive-vault scripts after a simulated peer reply and restart. Under a budget for one target, admitting ordinary locks first prevented later admission. The separate known-ID reserve succeeded. | Measure availability separately from discovery and reserve pressure. A reserve needs matching bytes from somewhere. |
| Does observing dispatch reads help clients? | The reduced STWO settlement opened both live application outputs without read tracing. Two consumers read the same 71-byte receipt prefix. A mismatched second claim failed. | Keep reads diagnostic until they improve a live client query. The full proof service and upgrade path were outside this control. |
| Can a worker be isolated from the core path? | The [IPC lab](../plugin-lab/README.md) checked a confirmed stall, failed handshake, timeout, child exit and simulated core progress. | Continue the process experiment. The synthetic RPC and peer calls do not test real network integration or OS sandboxing. |

For the optional application and layout inputs, see [reproduction instructions](FIXTURES.md). The vault is the older deposit path. The KAA controller is a stand-in. A native TN14 PQ vault and an unfamiliar deployment still need independent tests.

## TN14 evidence and replay

The [probe](../tn14/README.md) used a synced loopback node at version 2.3.0-tn14.1. The selected-chain observations count additions and removals as returned, without deduplicating re-acceptances.

- An early V2 run completed 87 pages with 1,483 added and 10 removed chain blocks, 117,256 accepted transaction occurrences and 119,503 populated non-P2SH inputs passed to the script engine. A burst reached 21,518 inputs in one page. The run was stopped manually after exceeding 100,000 input checks. It predated the per-page guard and separate accounting for unsupported script versions. Do not assume every earlier engine call executed an opcode.
- The by-accepting-block sample agreed for 470 transactions and 483 ordered spent inputs. All 470 responses lacked the containing hash. Both paths suffice for an executed sequencing read on this profile. A trusted node already checked ancestry and depth. The observer fetches the referenced header directly without requiring a containing hash.
- A guarded audit page returned 6,774 transactions and 6,764 non-P2SH inputs. Independent review then found that direct scripts should share the same sequencing resolver and that future versions must be counted separately. After the [correction and regression test](../tests/seq_request.rs), a fresh audit page returned 4,783 transactions with 4,772 direct executions and zero skipped versions. All 16 comparisons on that page matched, including 15 spent entries.
- **No live P2SH spend appeared in those samples.** The revised synthetic control used a real TN14 header and the TN14 engine. With no containing hash, the observer paused once at `OpChainblockSeqCommit`, fetched the referenced header directly and recovered the expected 35-byte successor. The script enforces the full versioned lock. A wrong commitment failed validation. Offline tests include two requests, a skipped branch, mismatched and duplicate replies, a direct script and a budget cutoff. No live sequencing spend was established.

One page can be expensive even on a short polling interval. The current guard can reject such a page after decoding. A bounded production feed needs smaller resumable units, transport limits and VM work accounting.

### Separate V1 path sampling

All times below are UTC on 26 December. These runs overlap other probes. Keep their counts separate.

| Mode | Successful samples | Added / removed blocks | Largest received frame |
| --- | ---: | ---: | ---: |
| Include accepted IDs, 20:16:33 to 20:33:34 | 35 | 5,647 / 9 | 4,069,029 B |
| Path hashes only, 20:35:19 to 22:24:53 | 220 | 36,804 / 49 | 14,661 B |

The ID run counted 123,264 accepted ID occurrences before three consecutive 4 MiB refusals by curl. It stopped with a gap. The path-only run started from a fresh anchor and finished with zero failed samples or resets. Its largest removal had four blocks. It requested no transaction IDs. These counts describe selected-chain changes only. The current [sampler](../tools/chain_sample.py) can retry without IDs after a size refusal and records the missing counts as null. The two windows above were separate invocations.

## Bounded live state and restart

[Workload](../examples/durability.rs) with 96 synthetic live rows, rotating distinct locks, shared locks, an 8-step grace period and an 8,192-byte maximum opening. A separate evaluator can construct the expected ledger directly at any step. The index sees net deltas. Each bootstrap starts with a current snapshot, receives a wrong candidate, learns every lock except one through a simulated peer, then receives the withheld opening. Each restart launches a new process to reconstruct the ledger and read an actual checkpoint. The parent also replaces its hot cache from that file.

| Measurement per run | Original buffer copy | Current buffer transfer |
| --- | ---: | ---: |
| Paced interval and elapsed time | 250 ms, 100 min | 175 ms, 70 min |
| Forward changes | 24,000 | 24,000 |
| Rollback and reapply cycles | 1,846 | 1,846 |
| Cold bootstraps | 1,412 | 1,412 |
| Fresh-process checkpoint restores | 400 | 400 |
| Peak charged opening bytes at 128 KiB | 80,186 | 80,186 |
| Maximum missing rows at 24 KiB | 27 | 27 |
| Full responses to forward-change offers | 2,137 | 2,137 |
| Peak compressed checkpoint bytes | 1,457 | 1,450 |
| Process high-water RSS in KiB, GNU time | 4,704 | 4,968 |
| CPU seconds, user plus system | 68.04 | 67.37 |

Both runs exited successfully. All deterministic counters agreed at each of the 400 recorded checkpoints. With the 128 KiB budget every expected live opening was available at the tested hot checkpoints. With 24 KiB, refused openings left the correct ledger rows and amounts visible. We did not restart or persist the smaller cache. The workload gives the observer verified candidates. It tests retention and recovery, with no claim of automatic discovery.

Elapsed time is deliberately paced. Small timing differences give no speed comparison. The data is highly repetitive and compressed size varies with serialization order. The [larger memory controls](FOOTPRINT.md) show why resident cost and transient restore space need their own measurements. See also [representation controls](../STORAGE.md).

```bash
cargo run --locked --example durability -- 300 0
# Reproduce the paced run on the current implementation.
cargo run --locked --example durability -- 24000 175
```

## Reproduction and scope

From a clean source export with cached dependencies, `CARGO_NET_OFFLINE=true bash tools/check.sh` passed 36 root and pattern tests plus 10 IPC tests on Linux, including the three [registry exercises](../tests/registry.rs) added after the initial measurements. A separate build against the [pinned Rusty Kaspa revision](../tn14/README.md) passed 4 TN14-specific tests and the same 4 pattern tests compiled against the testnet VM. Formatting and Clippy passed for all three workspaces. The optional real-node probe and external application fixtures are separate. See the [first review record](evidence/initial.md) and [next work](WORK.md).

The [first milestone](WORK.md#first-milestone--learning-from-network-activity) asks what an observer learns over time. Measuring total coverage requires a consistent snapshot and subsequent changes despite gaps and resets. The current harness supplies that consistency by construction. The cache file contains no ledger and no durable acceptance cursor. There is no production synchronization, public RPC, deployed peer channel or general vault availability guarantee.
