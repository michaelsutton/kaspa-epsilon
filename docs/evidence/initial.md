# Initial review record

## Question

Can a fresh observer recover the same independently verifiable state as a following observer, and which assumptions break that claim?

This is an experimental baseline. The measurements span earlier development builds and identify the differences in [Results](../RESULTS.md). The current [work board](../WORK.md) keeps the unresolved integration problem open.

## Evidence and independent checks

| Claim or risk | Independent feedback or control | Change and retest |
| --- | --- | --- |
| Witness reuse can be scored by filtering a replay trace | Both methods would then depend on successful execution and the same context. | Run a separate [witness reader](../../src/witness.rs) and [scorer](../../examples/score.rs). The witness path still opens a shared live lock when a second sequencing request exceeds its budget. |
| The plugin stall test proves core progress | A reviewer found the original readiness signal preceded receipt of the worker request. A returned timeout alone did not prove process cleanup. | [IPC tests](../../plugin-lab/tests/plugin_host.rs) wait for the worker's receipt marker, check a core operation before timeout and verify direct-child reaping on Linux after timeout, failed handshake and normal drop. |
| All input counts denote executed scripts | An independent review of the pinned VM found that a direct script could itself query a sequencing commitment and a future script version could bypass evaluation. | [Audit](../../tests/seq_request.rs) shares the demand resolver and counts unsupported versions separately. Tests and a fresh TN14 audit page passed. |
| The observer must recreate historical eligibility | The maintainer pointed out that the local node has accepted the exact populated spend. Replaying it requires the referenced field. | [Direct resolution](../../tn14/src/context.rs) works without a containing hash. A synthetic spend using a real header recovers and enforces the full successor lock. A wrong commitment fails. The assumption is restricted to accepted inputs. |
| A script budget predicts memory | A separate Linux child measured almost double the loaded process footprint when restoring large openings. | Transfer owned buffers after whole-file validation. Three paired large-script runs showed lower peaks. Many small scripts still require significant temporary metadata. |
| First-arrival admission protects supported vaults | Reversing arrival order with genuinely anchored competitors caused late admission to fail for both known controls. | The separate reserve accepted the protected opening. Keep policy experimental. Test protected exhaustion and an uninformed replica next. |

## Decision

Keep ledger membership, verified opening bytes and interpretation separate. Keep replay outside the node, make lookup demand-driven, and give the host authority over any future plugin traffic. The tests cover particular controls only. No independent release or security audit is implied. If an experiment fails, preserve the counterexample and fall back to current ledger facts with an explicitly unknown opening. A stale or incomplete ledger cannot answer as current.

One way to test [snapshot consistency](../WORK.md#acceptance-tests) is to build a frozen independent ledger at each query point and force a snapshot gap while multiple changes share the same selected tip.
