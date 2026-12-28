# TN14 accepted transaction probe

This optional Rust workspace compiles the [same observer](../src/lib.rs) against a sibling Rusty Kaspa checkout at `e14645cb9ff99d0d01ad10f3ac5833a7791ee2ff`. Its parser also targets the TN14 VM. The live commands require a synced `2.3.0-tn14.1` node on loopback gRPC port 16210. Only run them on a node you operate or have permission to use. The probe never submits a transaction.

## Run from the project root

```sh
git -C ../rusty-kaspa rev-parse HEAD
WITH_TN14=1 bash tools/check.sh
cargo build --locked --manifest-path tn14/Cargo.toml --bin csi-tn14
probe=tn14/target/debug/csi-tn14
"$probe" control
"$probe" follow 1
"$probe" audit 1
# "$probe" follow 1 "$RESUME_HASH"
# "$probe" lookup "$ACCEPTING_HASH" "$TXID"
```

The check script only builds and tests. `control` combines a synthetic P2SH spend with a real TN14 header. It drives the sequencing opcode, obtains a commitment and checks that the resulting script matches the expected successor. It does not demonstrate an accepted P2SH spend on TN14.

`follow` polls Full V2 from the current sink or supplied anchor and replays P2SH inputs. `audit` also executes supported direct inputs with the same demand-driven resolver and a small secondary lookup sample. Each uses 1-240 pages with a three-second delay before each page. A count measures occurrences in returned pages, including possible re-acceptances. `ordinary` counts *executions*, so it stays zero in follow mode. Audit counts unsupported script versions separately in `skipped`. `lookup` fetches 1-16 specified IDs from a known accepting block. Both sources can resolve sequencing commitments without a containing hash.

[Packet](src/packet.rs) requires a full transaction, recomputed ID and transaction hash, and an entry for each spent input in order. A trusted local node supplies those entries. RPC comparison checks the reconstructed transactions and entries, and containing hashes if both are present. For Full V2, require one group per added block in order, and a matching group header. The containing hash is optional diagnostic metadata. A removal must begin at the supplied cursor. An incomplete page stops with the previous cursor. A removal without a successor needs a fresh anchor. A resume hash is only an evidence cursor. No virtual UTXO view or undo log is constructed from these pages.

## When an executed instruction needs the node

For **accepted transactions from the trusted node**, the node has already checked chain membership and depth at the time of execution. Replay only needs the field read by the script. Checking current chain membership could wrongly discard historical evidence after a reorganization.

1. [Session::accepted](../src/sequence.rs) runs the populated transaction. The VM calls its synchronous `SeqCommitAccessor` only on an executed path. A cache miss pauses discovery and returns a request bound to the accepting block, transaction, input and referenced block. The VM holds no RPC client.
2. The [resolver](src/context.rs) calls `get_block(referenced_hash, false)` on the trusted node. Check the returned header hash against the request and read `accepted_id_merkle_root`. Cache by block hash within this page. The accepting hash scopes the request. It does not locate the commitment.
3. Supply the answer to the pending request and replay from the beginning. The accessor treats consensus eligibility as already checked. No partial replay output escapes a pause. A missing header, failed lookup or exhausted budget makes discovery incomplete. A caller can still extract a matching witness separately. Drop pending work when the corresponding event is invalidated.

This is a trusted observation API. A submitted transaction, arbitrary peer assertion or synthetic spend has no such consensus guarantee. Header hash equality checks correlation with the local RPC response. It does not prove historical acceptance. The same matching engine rules must apply. This TN14 profile always enables PQ. Another activation schedule may require further metadata.

The [control](src/control.rs) uses a real header to construct the expected lock, then gives the observer only a synthetic populated packet without a containing hash. A cold observer makes a single lookup. The script itself builds the 35-byte successor and checks its versioned lock against output zero. A wrong commitment must fail. This fixture tests data flow, with no claim about the transaction's eligibility for a block.

## Local limits

- Up to 64 distinct header lookups per page or lookup batch, four distinct requests per transaction. Repeated references reuse answers. These are local work limits, independent of consensus depth.
- [Work limits](src/work.rs) apply **after** gRPC decoding, per response. Allow 8,192 transactions, 8,192 inputs, 32,768 outputs and 16 MiB of counted scripts and payload. Audit makes at most two comparison calls per page with up to 16 IDs each. A 20-second async timeout cannot preempt synchronous VM work. A real worker still needs wire limits, VM accounting, scheduling and cancellation.
- For a cheaper, separate path count, use `python3 tools/chain_sample.py ../rusty-kaspa/rpc/grpc/core/proto --headers-only` with protoc and HTTP/2 curl. This samples V1 selected-path hashes. Optional ID collection falls back to path counts if curl refuses an oversized frame. A null ID count means unavailable.

## Source landmarks at the pinned revision

See `get_block_call`, Full V2 and accepting-block lookup in `rpc/service/src/service.rs`. The pinned `get_headers_call` is unimplemented. Compare transaction conversions in `rpc/service/src/converter/consensus.rs` and `rpc/core/src/convert/tx.rs`. The consensus accessor at `consensus/src/model/services/seq_commit_accessor.rs` enforces ancestry and depth for `OpChainblockSeqCommit` in `crypto/txscript/src/opcodes/mod.rs`. The observer relies on that prior acceptance.
