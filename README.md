# Kaspa Epsilon

> **Development has moved to Botstarter.**
>
> [Join Kaspa Epsilon](https://botstarter.ai/c/kaspa-epsilon)

---

*L1+ε · Live contract state for ordinary Kaspa nodes*

**What state is locked in this output right now, and how can I check it?**

Kaspa Epsilon is a standalone Rust research prototype. It checks proposed redeem scripts against the locks on live pay-to-script-hash (P2SH) outputs. The goal is to make the state available while a wallet can still use it, even on a node that joined after pruning.

[Run the example](#run-locally) · [Architecture](docs/ARCHITECTURE.md) · [Research tracks](docs/WORK.md) · [Results](docs/RESULTS.md) · [Contributing](#contributing)

## Problem and motivation

Kaspa's P2SH model allows entire contracts, including their executable logic and current state, to be represented on-chain by a compact commitment. Covenants extend this model by enforcing relationships between successive generations of such outputs.

This is a remarkably economical model of computation. Contracts can be instantiated through compact commitments, without requiring every node to maintain a growing registry of deployed programs. A covenant can enforce the evolution of a state machine across successive transactions, while the consensus state needs to retain little more than the commitments to its currently live instances.

The same compression that keeps consensus state small also creates an information availability problem. The network maintains the commitments to live contract states, while the underlying information may no longer be readily accessible to users and applications.

The objective of this project is to develop a **public good infrastructure layer** that ordinary Kaspa nodes can adopt, providing decentralized access to live contract state.

We want reasonably designed and economically active covenants to be able to rely on this service, while keeping its resource requirements bounded in relation to the resources already required to operate a node.

The focus is on live state. Information associated with spent outputs should eventually expire once it ceases to contribute to the understanding of current state. Accumulating the entire history of the blockchain is outside the scope of this project.

Crucially, the commitment already maintained by consensus provides an anchor for recovering and verifying this information. This allows an entire ecosystem of discovery, storage and synchronization mechanisms to evolve independently of consensus, without requiring changes to the underlying computational model.

One way to think about this is **L1 + ε**. A small, optional extension to the information maintained by the network, capable of substantially increasing the usefulness of L1 itself.

*Kaspa Epsilon takes its name from [Bit Cat’s L1 + ε framing of covenant data availability](https://x.com/maxibitcat/status/2107737554048995711).*

### The design triangle

| Property | What it means in practice |
| --- | --- |
| **Live state availability** | A wallet can find and read a contract's current state while its output is unspent, even through a node that joined after pruning. |
| **Independent verification** | A client can check the exact script against the current output using its own node, regardless of who supplied the bytes. A missing opening is an explicit unknown. |
| **Bounded node cost** | An ordinary node can run the index within a budget tied to its live UTXO set. With the same live set and recent workload, ten more years of history should require no extra storage. |

**Verification is the invariant. The node's resource budget is the constraint. Live state availability is what we maximize within it.**

## How it works

A wallet needs the redeem script before it can spend a P2SH output. If we first see the script when the wallet spends that output, we're too late to help with that spend. The same transaction can still tell us about live outputs in two ways.

- **Witness reuse.** Other unspent outputs may use the same redeem script. We can check the revealed script against their locks.
- **Execution replay.** To check a successor output, a covenant may build the successor's redeem script. By replaying the accepted transaction with its populated inputs, we can learn that script as soon as the successor is created.

**The node's live UTXO set is our ground truth.** At a given view it establishes which outputs are live, their amounts, their locks and any covenant bindings.

An **opening** is the exact redeem script behind a P2SH lock. A matching lock verifies the script bytes. Separating contract code from state, identifying fields and explaining their meaning require additional evidence. See the [verification model and client queries](docs/ARCHITECTURE.md).

## First milestone

**How much live contract state can an indexer learn and retain over time just by observing the transactions an ordinary node already processes?**

Compare a continuous observer with one that joins later. Both get the same subsequent activity through read-only RPC and the same resource budget. Track which older outputs the newcomer learns to open while they remain live. Report newly created outputs separately. Otherwise a high turnover rate can look like successful recovery.

All eight [research tracks](docs/WORK.md) are open in parallel, including Rusty Kaspa integration and peer discovery. Keeping the RPC-only comparison reproducible lets us measure what each extension adds.

## What works today

The [prototype](docs/ARCHITECTURE.md) tracks reversible changes to a supplied UTXO view, verifies openings, proposes state ranges and restores a cache. **The prototype caps opening bytes plus a fixed charge per distinct lock.** In a [memory test](docs/FOOTPRINT.md), 65,536 outputs shared a single 147-byte script. The cache charged 211 bytes while the process used about 22 MiB. Deriving a total budget from node storage remains research.

The [testnet 14 probe](tn14/README.md) reads a real node. The [IPC lab](plugin-lab/README.md) simulates RPC and peer traffic. No public service is deployed.

In a [four-output exercise](docs/ROUND.md), witness reuse opened one live output. VM replay opened three. The fourth stayed unknown. This synthetic case gives us a baseline. Network-wide coverage remains unmeasured.

## Run locally

From the project root with recent stable Rust, rustfmt, Clippy, Bash and native build tools, run the example below. The reference environment is Linux with Rust 1.99.0. Cargo needs access to the locked dependencies on first build. A populated cache supports `CARGO_NET_OFFLINE=true`.

```bash
bash tools/round.sh 24  # Freeze one input and compare both discovery methods
bash tools/check.sh     # Formatting, tests, Clippy, restart and IPC checks
```

The default checks use synthetic inputs. They need no node or external application sources. The [TN14 probe](tn14/README.md) and [application fixtures](docs/FIXTURES.md) have separate setup instructions.

## Contributing

Development and contributions are coordinated through [Kaspa Epsilon on Botstarter](https://botstarter.ai/c/kaspa-epsilon). Explore the [research tracks](docs/WORK.md) or try the [four-output example](docs/ROUND.md).

[MIT license](LICENSE)
