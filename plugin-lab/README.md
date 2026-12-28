# Kaspa plugin lab

This standalone Rust experiment starts an operator-selected state worker as a child process and uses its stdin and stdout for IPC. The host owns the simulated local RPC and peer entry points. A one-entry in-memory fixture carries a synthetic outpoint and amount. A query distinguishes a live output with unknown opening bytes from an absent output.

## Run

Use Rust 1.85 or later and run these commands from this directory on Linux.

```sh
cargo build --locked --offline -j 3 --bins
./target/debug/plugin-host "$PWD/target/debug/state-worker"
cargo test --locked --offline -j 3
cargo fmt --all --check
cargo clippy --locked --offline -j 3 --all-targets -- -D warnings
```

The demo publishes outpoint 7 with amount 500. Its query returns `LiveUnknown` and a query for outpoint 8 returns `Absent`. The host rejects the core RPC name `getInfo` at the plugin fallback. An unnegotiated peer is denied. A negotiated peer can query the fixture until its budget runs out. A worker report leaves the disconnect decision with the host. The simulated core advances on its own lane during the stall and exit exercises.

## Transport and host checks

Each frame carries a four-byte little-endian payload length followed by a one-byte tag and its typed fields. Both readers validate the length against 1-64 bytes before reading into a fixed-size stack buffer. All integers use little-endian encoding. One exchange is outstanding per worker. A dedicated I/O thread uses capacity-one channels for the request and reply, and the service thread applies one timeout across both the write and the read.

| Tag | Direction | Fields after the tag |
| --- | --- | --- |
| 1 | Host to worker | IPC version as u16 |
| 2 | Host to worker | Synthetic outpoint and amount as two u64s |
| 3 | Host to worker | Local query outpoint as u64 |
| 4 | Host to worker | Peer query outpoint as u64 |
| 5 | Worker to host | IPC version and openings channel version as two u16s, then ten namespace bytes |
| 6 | Worker to host | Empty body acknowledging the replacement snapshot |
| 7 | Worker to host | Empty body reporting an absent outpoint |
| 8 | Worker to host | Amount as u64 for a live outpoint with unknown opening |
| 9 | Worker to host | Empty body reporting a zero outpoint in a peer query |

The host pins the `p2sh.state` namespace and IPC version 1 during startup. Channel version 0 denotes an unavailable capability. The local fallback allowlist contains exactly `p2sh.state.get`. The host admits the `p2sh.openings` subchannel only when the worker and peer both support version 1. The negotiated connection belongs to that host instance. A peer supplies one eight-byte outpoint through the host's peer handler.

For each negotiated connection the host charges accepted input bytes before parsing and charges one work unit before each dispatch. Invalid shapes consume admitted bytes. An over-budget payload is rejected without debit. A valid payload can spend its byte allowance and still be denied for lack of dispatch credits. A dispatch produces at most one bounded reply. The worker can return an invalid-outpoint report. Only the host owns the connection and can call disconnect.

A timeout, broken stream or malformed reply disables the worker. The host attempts to kill and reap its direct child. Callers run exchanges on the service lane, with the demo's core lane making progress independently. The exchange deadline covers IPC waits. Process launch and OS cleanup take their own time.

## Before node integration

- Connect a dedicated service lane to a bounded, sequenced ledger feed with gap recovery and restart handling. Derive membership and amounts from the selected ledger view and verify opening bytes against the full versioned lock.
- Define authenticated RPC exposure, live peer negotiation and disconnect policy. Charge wire bytes and bound aggregate ingress, egress, dispatch concurrency and per-peer work across reconnects. The lab exercises lifetime per-connection application payload and dispatch limits with simulated peers.
- Define plugin installation, lifecycle supervision, health reporting and cleanup of child process trees. The worker inherits the spawning account's permissions and environment. Operators are responsible for choosing trusted executables and controlling CPU, memory and other resources, optionally with an OS wrapper.
