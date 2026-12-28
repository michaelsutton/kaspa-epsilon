# Rusty Kaspa extensions · design sketch

**Prototype boundary.** The lab runs a separate worker over IPC with a narrow, metered interface owned by a host outside `kaspad`. The [runnable lab](../plugin-lab/README.md) exercises process boundaries, routing and failure handling. The [TN14 bridge](../tn14/README.md) separately exercises real read-only node RPC. No node code has changed.

## Who has authority

```mermaid
flowchart TB
  subgraph Node["Proposed node host"]
    C[Consensus and indexes] -->|committed view| B[Snapshot and delta publisher]
    R[RPC router] -->|configured method| M[Extension supervisor]
    P[Peer manager] <-->|negotiated and metered| M
    B -->|bounded queue| M
  end
  L[Local or authorized RPC client] --> R
  N[Untrusted peer] <--> P
  M <-->|framed IPC| I[Trusted operator-installed indexer process]
  I --> S[Private cache]
```

The operator selects a trusted executable, namespace, local permissions and resource policy. A separate process isolates a crash and simplifies lifecycle control. It inherits OS permissions unless the operator supplies a restricted account or wrapper. The child receives no raw node database handle, peer socket, mining authority or generic admin capability through this interface. The host enforces network limits even for an uncooperative plugin. Core traffic has independent capacity.

### Design for chain access

1. Create a projection snapshot at a declared generation and cursor, with an explicit completion marker. Retain a bounded suffix of committed net changes while the worker reads pages. If the suffix no longer covers the snapshot, start a fresh generation. Pinning a database read must have a deadline.
2. Apply deltas atomically in cursor order. Include full removed and added entries so the receiver can check its predecessor and handle changed metadata. A projection may change twice at the same selected-chain sink. Acknowledge only after the worker has a recoverable state or has explicitly chosen to rebuild from snapshot on restart.
3. A gap, invalidation, consensus reset or overrun makes a live answer unavailable until reconciled. An older answer can be returned only with its view and explicit freshness. Do no IPC and await no plugin while holding consensus locks. A synchronous reset callback can invalidate a generation and schedule work.
4. Offer accepted transactions as a separate, lower-priority source of evidence. Full V2 plus the accepting-block lookup allow off-node VM replay. For a transaction already accepted by this node, a typed request can fetch the referenced header commitment directly. The node already verified eligibility. Apply quotas to bytes, input count, header reads, VM work and time. An evidence gap leaves some live openings unknown.

### Design for RPC and peer messages

| Boundary | Prototype behavior | Before enabling in a node |
| --- | --- | --- |
| Startup | Exact handshake for `p2sh.state`, IPC version 1 and one worker | Operator manifest pins executable, versions, methods and quotas. Reject namespace collisions. Drain or cancel work on restart. |
| RPC | Only `p2sh.state.get` routes to the worker. Core names stay reserved. | An explicit extension method envelope or separate endpoint for each supported transport. Authenticate at the host, allowlist exact names, cap request and response bytes and concurrency. |
| P2P | An in-memory session negotiates `p2sh.openings/1`. The worker gets a typed query. | Explicitly negotiate a host-owned channel with compatible peers. Keep legacy peers unaffected. Bind tokens to one live connection. Limit global, plugin and peer traffic including reconnects, outbound replies and pending work. |
| Peer feedback | A worker can report an invalid outpoint. The host decides disconnection. | Tie a bounded report to a session and observed exchange. Host policy checks independent evidence. A plugin timeout, unsupported method or missing opening alone gives no reason to penalize a peer. |
| Failure | A deadline or bad frame disables the child. Tests exercise a confirmed stall and direct-child reaping. | Independent queues, watchdog, accounting for abandoned work, retry backoff, process-tree supervision and bounded shutdown. A slow worker must never stall a shared receive loop. |

Use a local service endpoint first. A wildcard fallback forwarding arbitrary unknown RPC methods could collide with future core names. A peer may advertise compatible extensions in a future negotiated capability list. Treat this only as a routing hint. Optional compatible peer discovery belongs to node policy and must preserve ordinary connection diversity.

## Candidate interface, illustrative Rust

```rust
enum FromHost {
    Reset { epoch: u64 },
    SnapshotPage { view: View, page: BoundedRows, last: bool },
    Change { previous: View, next: View, delta: NetDelta },
    Accepted { accepting: Hash, tx: PopulatedTx },
    Reply { ticket: Ticket, result: ScopedChainFact },
    Call { ticket: Ticket, method: MethodId, body: BoundedBytes },
    Inbound { ticket: Ticket, peer: Session, channel: ChannelId, body: BoundedBytes },
}
enum FromWorker {
    Applied(View),
    NeedSeqCommit { ticket: Ticket, query: Request },
    Return { ticket: Ticket, body: BoundedBytes },
    RequestOpening { channel: ChannelId, lock: VersionedLock },
    Report { ticket: Ticket, reason: EvidenceCode },
}
```

These are design types. The lab's [actual frames](../plugin-lab/src/ipc.rs) carry a synthetic single row with a 64-byte payload limit. Real scripts need different bounded framing, and possibly chunks with explicit total length and an aggregate allocation limit. Tickets should be single-use, epoch-bound and subject to a host deadline. The host selects peers and determines whether any outbound work is allowed.

One integration experiment could replace the lab worker's synthetic row with the [live index](../src/live/mod.rs) behind the same process boundary. Exercise snapshot replacement, a dropped change, an unsolicited stale reply and a worker restart. Compare the main node's responsiveness with the extension disabled. Keep miner attestations as a distinct future design problem.

## Rusty Kaspa implementation landmarks

Inspected against `e14645cb9ff99d0d01ad10f3ac5833a7791ee2ff` (TN14). Paths are relative to Rusty Kaspa.

| Source | Why it matters |
| --- | --- |
| `kaspad/src/daemon.rs`, `create_core_with_runtime` | Future optional supervisor fits beside existing async services. Existing node startup need not load Argent or SilverScript. |
| `consensus/src/pipeline/virtual_processor/processor.rs`, `resolve_virtual` | The committed virtual UTXO diff and selected-chain path are distinct. Use a sequenced post-commit publisher. |
| `indexes/processor/src/processor.rs`, `process_utxos_changed` and `indexes/utxoindex/src/index.rs`, `resync` | Existing index notifications and rebuilds show where to test races. Paging under independent read locks does not provide one frozen view. |
| `rpc/core/src/model/message.rs`, `UtxosChanged` and `VirtualChainChanged` | Public changes lack a shared atomic snapshot token. The bridge cannot manufacture one from arrival order. |
| `rpc/wrpc/server/src/router.rs` and `rpc/grpc/core/proto/messages.proto` | Both have fixed operations. Runtime namespace routing requires a designed extension point. |
| `protocol/flows/src/flow_context.rs`, `initialize_connection` and `protocol/p2p/src/core/router.rs` | Current handshakes and typed routes do not register arbitrary plugin channels. Route errors can close peers. Isolate extension overload locally. |
| `components/connectionmanager/src/lib.rs` and `protocol/p2p/src/core/hub.rs` | Keep durable peer policy and session termination in the host. They have different consequences. |
