# Kaspa Epsilon architecture

A wallet presents an outpoint. Can a regular node give it the current amount, binding and full script while the output is still live? The wallet must be able to recompute the lock itself. A script discovered only at spend time receives no credit for earlier checkpoints.

## Central architectural principle — Ground truth and freedom of discovery

**The node's live UTXO set is our ground truth.** At a given view it establishes which outputs are live, their amounts, their locks and any covenant bindings.

We can use heuristics, execution analysis, pattern recognition, peer exchange and even speculative reconstruction. Every candidate faces the same inexpensive test. Does the proposed redeem script reproduce the complete versioned lock of the live output?

This separation between discovery and verification should guide the entire architecture.

- **Discovery** can be incomplete, experimental and continuously evolving.
- **Verification** must remain deterministic, independent and rigorous.
- **Interpretation** of verified information, including the distinction between contract templates and mutable state, should carry its own supporting evidence and degree of certainty.
- **Retention** should be guided by relevance to live state, economic significance and the system's resource model. Remove spent rows immediately. Once the last live reference disappears, expire retained bytes after a bounded grace period for rollback or reuse.

## Watch the state while it is live

A vault can receive a deposit without changing its script. A Kaspa Account Abstraction (KAA) account can rotate its controller without changing its balance. A wallet needs both the current ledger entry and the script behind its lock.

The opportunity comes **when a successor is created**. A spending script may build the successor's entire redeem script to check a new output. By replaying the accepted transaction with the UTXO each input spent, the indexer can see those bytes on the script engine's stack. Learning them only when the successor itself is spent is too late.

## What a client can verify

Cover every P2SH output, including those outside a covenant. A client should be able to look up a single output by its outpoint or request state alongside a page of a covenant's UTXOs. Each answer must describe one consistent view.

| Client question | What establishes the answer |
| --- | --- |
| Is it live? | The node's current UTXO view determines membership, amount, lock and optional covenant ID. During a gap in ledger updates, report that a current answer is unavailable. |
| Which bytes open the lock? | Return the exact redeem script when known. Anyone can reconstruct the complete versioned lock and compare it with the ledger entry. An unknown opening leaves the live row and its balance visible. |
| What does the script mean? | Offer a proposed split between template and encoded state, field boundaries and supporting evidence. The lock verifies the bytes. Naming a field or calling it mutable needs separate evidence. |

**What if the wallet doesn't know the outpoint?** A .k name or a public account identifier may be enough to [search live covenant state](STATE-LOOKUP.md). Look for an exact record or a live range covering the key for registration. A missing record in a partial index tells the wallet nothing about availability. An application rule defines the match. Demand and the node's budget determine whether to build a secondary index.

Repeated examples across a covenant may reveal which bytes stay fixed and which change. Clients should also be able to request evidence about the wider application, such as a launch proof for actors reachable from genesis.

## Bound what a node remembers

**If the UTXO set and recent workload stay the same size, ten more years of chain history should cost the index nothing extra.** Base the storage budget on what the node already needs for its UTXO set. An extra allowance tied to transaction volume in the latest pruning period is an open experiment.

- **Share and expire.** Store identical openings once. Keep balances and bindings per outpoint. Remove spent rows immediately. After the last live reference disappears, keep bytes only for a bounded grace period to handle rollback or reuse.
- **Prioritize useful state.** A contract holding little KAS may serve a large covenant. Weigh covenant-wide KAS and live UTXO count against the extra storage each script costs after sharing. Limit what a single oversized script can claim. Any credit from recent use or compute must decay.
- **Count the whole cost.** Include metadata, undo data, queues and peak memory during restart. Pricing, grace duration and the split between memory and disk remain open.

## Make a fresh node useful

A node joining after pruning starts with today's UTXOs. The proposed service can learn from new spends, accept openings published by clients, and ask peers for missing bytes in the background or on demand. Treat peer answers as untrusted. Check every candidate against a live lock. A late reply for a spent output can help another live output sharing its lock.

For supported vaults and KAA accounts, the target is full live state from nearly any participating node, even at low balances. Operators should be able to reserve capacity for selected locks, templates or covenants and see when that capacity falls short. No reserve can recover bytes nobody has learned. Vault designers must put enough information in live state for wallet recovery.

The proposed [Rusty Kaspa plugin](PLUGIN.md) runs in a separate process. The node would route authorized RPC calls, meter peer traffic and decide when to disconnect peers. A stalled indexer must leave consensus free to advance.

## Two sources of information

```mermaid
flowchart LR
  U[Coherent UTXO view] -->|snapshot or net delta| L[Live rows and lock references]
  A[Accepted transactions and ordered inputs] --> W[Witness extraction]
  A --> V[Local VM replay]
  V -->|executed sequencing read| Q[Bounded node lookup]
  Q -->|header field and retry| V
  W --> G[Recompute versioned lock]
  V --> G
  P[Peer, client or checkpoint] --> G
  L -->|currently referenced locks| G
  G -->|admit verified bytes| C[Shared opening cache]
  L --> R[Result at one view]
  C --> R
  R -->|optional| H[Candidate state and template spans]
```

The ledger adapter owns an identifiable, internally consistent view. Observations may arrive before or after a ledger change. Apply the ledger first when both are available. An early answer without an anchor is rejected and can be offered again. A late answer can benefit another live outpoint with the same lock. Only ledger changes create rows, change values or assign covenant IDs. A failure to discover state cannot veto an accepted transaction.

### What runs now

The [standalone observer](../src/lib.rs) uses the stock Kaspa 2.3.0 VM for the synthetic script-level exercises. The caller supplies the ledger view and the applicable execution settings. The optional [TN14 workspace](../tn14/README.md) compiles against the corresponding node sources. See the [pipeline tests](../tests/pipeline.rs) and [application controls](FIXTURES.md) for inputs and limitations.

- [LiveIndex](../src/live/mod.rs) installs a snapshot and applies checked P2SH-only net deltas. The adapter provides opaque view IDs. The test adapter supplies inverse deltas for rollback. A stale predecessor, duplicate, mismatched old value or invalid projection leaves the index unchanged. A remove and add for the same outpoint can replace a shifted DAA score. New references are counted before dropping old ones, so exact bytes survive replacement with zero grace.
- [Witness extraction](../src/witness.rs) checks a final push against a spent lock without executing the redeem script. [Replay](../src/replay.rs) also observes operands of executed hash instructions. Either supplies byte candidates. A matching operand alone does not show which output the actor authorized. For an executed sequencing dependency in a node-accepted transaction, fetch the referenced header field directly. The node already verified ancestry and depth. Use [Session](../src/sequence.rs) and the [TN14 bridge](../tn14/README.md).
- Each versioned P2SH lock owns at most one opening in the live cache. The baseline admission charge is the byte length plus 64 per distinct script. Active entries have priority over grace entries. An over-limit offer reports `Full` or `TooLarge`. Late traffic cannot refresh grace on unreferenced locks. Measured cache charges exclude ledger metadata, allocator, transient VM and transport costs.
- A [checkpoint](../src/live/checkpoint.rs) is a disposable, checksummed zstd frame. It contains known live scripts only. A single writer syncs a temporary file and replaces the previous file. Restore starts with a fresh authoritative snapshot, validates the entire frame, checks the live union will fit and verifies each script against the new view. Stale data is ignored. The bounded decoder uses a 1 MiB window limit. During replacement allow space for both files, and during restore allow additional memory for validation and deduplication. No wallet history, ledger checkpoint or chain cursor is trusted from this file.
- The separate [recognizer](../crates/script-patterns/src/lib.rs) sees script bytes and returns ranges. A fixed constant can resemble mutable state. Field names and future spending requirements need independent schema or behavioral evidence. The raw opening remains usable if the hypothesis changes.

### Client and peer proposals

The [local queries](../src/query.rs) implement view checks and page enrichment. A bounded [request book](../src/fetch.rs) models on-demand misses. The [IPC lab](../plugin-lab/README.md) runs separately. The following are proposed service semantics. No public RPC or peer transport is deployed.

| Operation | Successful answer | Incomplete or invalid case |
| --- | --- | --- |
| Get a live P2SH state by outpoint | View, ledger entry, full redeem script when known, optional candidate ranges with evidence | Distinguish a live unknown opening, absent from this projection, unsupported version and unavailable or stale view. A partial scan cannot establish global absence. |
| Enrich a covenant page | Preserve the node's row identities, amounts and paging order. Join state by exact lock against the same anchored view. | On a changed view, restart or expose the mismatch. Keep unresolved rows in the response. |
| [Find a live record by state](STATE-LOOKUP.md) | Under a versioned rule, return exact records or a covering range with the openings and outpoints a wallet can check. | Report coverage and conflicts separately. Restart paging on changes to the ledger or the relevant openings. A miss cannot establish availability. |
| Submit an opening | Rebuild the full lock locally and admit only under current references and budget. Exact repeats are idempotent. | Return unanchored, too large or capacity exhausted. Publication is optional. |
| Ask a peer for missing bytes | A bounded request by versioned lock and an answer containing bytes. Deduplicate concurrent requests and recheck live membership on arrival. | A negative reply describes that peer's knowledge only. Handle timeout, unsupported service, stale response and invalid data separately. |

For an outpoint, call `get_at` with a view token. A current row can lack a script. An absent result speaks only for this projection. `enrich` joins one page from a trusted node. It checks the exact UTXO, including DAA metadata, and preserves any non-P2SH rows as outside the projection. It rejects mixed bindings, duplicates, changed views and inconsistent entries for the whole page. The adapter must establish freshness independently and cap the encoded response size.

If remote lookup is enabled, `Fetches::start` takes a live outpoint and deduplicates by full lock. Only the versioned lock needs to be sent. The host keeps the ticket, controls the generation, deadlines, network budgets and peer correlation, and calls `finish` once. A negative reply gives no information about other peers. A late valid answer can help a different live reference to the same lock. The request book bounds outstanding slots and reply length only. Rate limiting, early frame rejection, peer selection and cancellation belong in the transport. See the [service controls](../tests/service.rs).

Keep interpretation exchange and optional genesis proofs separate from the minimum opening response. Verify the actual launch and reachable actors, charge proof storage and expose partial knowledge. A peer cannot establish completeness. Sending a lookup reveals interest in a lock, so remote fetch should be configurable. Wallets derive public lookup values locally. Keep seeds and historical maps of vault guards outside the index. Vault designers ensure the live state suffices for their wallets.

## Open engineering decisions

1. Establish an atomic snapshot and change stream with reset handling. An RPC-selected chain cursor is insufficient for the current virtual UTXO set. See [node interfaces](PLUGIN.md).
2. Measure full resident and disk cost, retention under pressure and restart after interruption. Compare compressed exact storage and selective code sharing with equal coverage. Economic weights, protected defaults and grace duration are undecided.
3. Measure whether recent activity teaches the observer about unseen instances. Score exact openings separately from span proposals and typed interpretations. Avoid recording relationships unless they improve an actual live query.
