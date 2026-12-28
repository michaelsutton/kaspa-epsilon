# Kaspa Epsilon research board

[Kaspa Epsilon](../README.md) aims to make as much live state available as possible within an ordinary node's budget. A script must always open the corresponding live lock. For a small runnable example, try the [four-output control](ROUND.md). Read the [results and their limits](RESULTS.md) before drawing conclusions from it.

## Research and engineering tracks

These eight tracks contribute to one system. They can progress in parallel against shared examples, interfaces and measurements. Each proposal should identify the live query it improves, how the answer is checked and what the improvement costs.

| Track | Central question |
| --- | --- |
| **State discovery** | What can we learn about a live output at creation time from accepted transactions, populated inputs and script execution? How do we obtain additional execution context from the node when required? |
| **Script recognition** | What evidence lets a reusable library distinguish code from state, identify compiler patterns and explain relationships between actors? |
| **Representation and storage** | How cheaply can we retain and reconstruct exact openings as outputs change, scripts share code and old versions disappear? |
| **Economic retention** | Under pressure, how should covenant-wide locked value, live UTXO count, recent use and the marginal cost of each script influence what survives? |
| **Knowledge synchronization** | How can a new node learn useful openings from untrusted peers in the background or on demand, with bounded traffic and local verification? |
| **Client interfaces** | How can wallets request a single opening, enrich a covenant page or find a live output by a name or public account identifier? What can they conclude from partial results? |
| **Rusty Kaspa plugin architecture** | How can the node give a separate process access to a coherent ledger view, RPC and metered peer channels while retaining control of resources and peer disconnection? |
| **Simulation and evaluation** | How can we compare approaches on identical workloads, including pruning, rollback, incomplete knowledge, restarts and unhelpful peers? |

The tracks meet in the wallet's request. A storage decision on one node affects what a new peer can recover. A lookup by name depends on how we interpret a verified script. A peer reply arriving after a spend tests whether the client still gets a current answer.

## First milestone — Learning from network activity

**How much live contract state can an indexer learn and retain over time just by observing the transactions an ordinary node already processes?**

Establish a baseline that runs outside Rusty Kaspa using only the node's existing read-only RPC. The indexer can follow the V2 virtual chain or request accepted transactions by accepting block. In both cases, it needs the UTXO each input spent so it can replay the transaction locally.

**All eight tracks are open.** Contributors can start with Rusty Kaspa integration, a plugin prototype, peer discovery or any other promising direction. Keep the RPC-only baseline independently runnable so we can tell what each extension adds.

The [TN14 probe](../tn14/README.md) already reads accepted transactions. It cannot certify a complete live UTXO view. A transaction feed can teach us an opening. The ledger view establishes whether the output is still unspent.

### What does a late observer learn?

Start one indexer at the beginning of a workload. Start a second later, with no previously learned scripts. From then on, give both the same events and the same resource budget. At each checkpoint, ask both the same wallet questions.

Suppose a vault was created a year ago and remains unspent. Can the late observer learn its script from activity elsewhere? If the vault is spent and the indexer learns the successor's script, it has learned about a new output. The original vault may have remained unknown for its entire lifetime.

At each checkpoint, split the live outputs into two groups. Which were already live when the second indexer started? Which were created since then? Report coverage for each group and count older outputs that were spent before the late observer learned their scripts. This shows how much coverage improved through discovery and how much through turnover.

- **Live state availability.** We measure time to first discovery and whether each answer remains available. We report coverage over time by live outputs, distinct locks and KAS, including unknowns in every denominator.
- **Independent verification.** We check every answer against an independent UTXO view at the same checkpoint. Neither observer defines ground truth. We record stale or incorrect answers separately from unknowns.
- **Bounded node cost.** We measure peak memory, disk usage, CPU time and RPC traffic as knowledge accumulates.

For reproducible tests, replay recorded or simulated RPC responses. Keep the evaluator's reference UTXO view separate from the observer's inputs. If a run cannot establish which outputs were live at a checkpoint, report that limitation and leave total coverage unscored.

## Later milestones — Peer discovery

Later milestones will integrate peer-to-peer discovery, both in the background and on demand. Repeat the same workloads with peer assistance. Which previously unknown scripts become available, how much sooner can a wallet use them, and what extra resources does that take?

## Experiments you can pick up

The letters identify examples. Choose a question that interests you or propose one of your own. See [contributing](../CONTRIBUTING.md) for evidence and review expectations.

| ID | Question | Starting point |
| --- | --- | --- |
| A | Can a reader mistake a partial or stale view for current state? | Simulate a paged snapshot with a bounded suffix of changes, including recovery across gaps. See [node interfaces](PLUGIN.md). |
| B | Can an unfamiliar contract reveal where the observer misses a successor? | Add a mint, split or merge case to the [existing fixture format](ROUND.md). Include a foreign successor, a plain duplicate, a decoy and a skipped branch. |
| C | When does sharing code help a live store? | Compare [exact and shared representations](../STORAGE.md) under the same changes and byte budget. |
| D | Can an indexer restart while the core remains responsive? | Use the [IPC lab](../plugin-lab/README.md) to test a real worker against a simulated host or a compatible node interface. |
| E | What should a busy, low-balance actor retain? | Compare admission and eviction policies at equal cost before proposing weights. |
| F | When does an index over contract state beat a bounded scan? | Try [names and shared accounts](STATE-LOOKUP.md) with the [registry tests](../tests/registry.rs). |

### Acceptance tests

**A.** Withhold the last page, drop or duplicate a delta, change metadata at the same sink, overflow the suffix and deliver an obsolete response after reset. No current reply during any unclosed gap. After resnapshot, compare every outpoint, amount, binding and opening with the independent oracle. Check that discovery can fall behind without invalidating ledger membership. Report peak staging cost, time to readiness and reset behavior.

**B.** Give the observer only publicly available inputs for each checkpoint. A future spend may score only later checkpoints. Compare witness and replay row, lock and sompi denominators. Include a false prologue and at least one unresolved row. If a new relationship is proposed, state a client query improved by that relationship and supply a counterexample to a broader interpretation.

**C.** Include one large vault with many different live states, one-off scripts, and one surviving old version. Reverse the arrival order of ordinary and protected answers. Include a cold node and the last-reference spend. Count metadata, indexes, grace, recovery space, write volume, VM time and protected misses. A known ID does not reveal an opening. Distinguish never learned, lost and refused.

**D.** Fail a worker during snapshot, after applying a delta and during a peer lookup. Prove an independent core operation completes during a confirmed stall. Bound inbound and outbound data and abandoned work across reconnects. No real network is needed. Keep host control over session termination. Compare with the worker disabled.

**E.** Vary live sompi, proven live row count and actual marginal storage separately. Add a burst of compute followed by inactivity. Cap and decay any credit from recent activity. Test a tiny expensive script in a large covenant. Report stranded coverage per policy, including ordinary P2SH. No consensus changes or default prices.

**F.** Compare both approaches against an independent list of expected outpoints at each step. Include late openings during paging, range splits at both extremes and a singleton, a pending name, duplicate records, a lookalike in another covenant, rotation, rollback and cold restart. Require zero stale matches and zero false claims of availability. Report unknowns, latency, bytes and update work at equal budgets under repeated and one-off requests. Keep the rules fixed while varying demand.

### Evidence record template

```md
# ID and short question
Authors, reviewers and status
Starting revision or source digest and touched files
Claim, affected live query and disproof condition
Input origin, withheld information and trust boundary
Commands, environment, limits and frozen fixture digest
Comparison, numerator, denominator, unknowns and costs
Counterexample or limitation
Independent review finding and system impact
Correction, regression test and retest
Decision, rollback boundary and next discriminating test
```

A negative result that rules out an attractive approach is useful. Keep large data, logs, private inputs and future evaluation answers outside the shared project.
