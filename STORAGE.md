# How expensive is a live opening?

## Decision for the prototype

Keep one exact opening per distinct lock as the reference implementation. Test sharing identical code for large repeated scripts in the local store. Keep both representations behind the same lookup by versioned lock. A client should receive the full script and be able to check it even if the indexer misinterpreted the state boundaries.

A storage optimization does not establish that two scripts represent the same actor. Nor should it change a wallet response, require a new peer message, or entitle a covenant to more resources. Track total resident cost across all references. Budget for both versions while any old output remains live.

## What changed the decision

[The experiment](examples/storage.rs) compiled 128 KAA accounts with distinct controller references and 128 instances of the older receive vault with distinct guards. Both formats reconstruct every script byte for byte and reproduce its versioned lock. These are synthetic snapshots of known openings. They measure representation cost at identical coverage.

| 128 live outputs | Exact bytes | Shared bytes | Exact with 16 KiB chunks | Shared with 16 KiB chunks | Exact in one frame | Shared in one frame |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| KAA accounts | 19,852 | 5,894 | 4,870 | 4,705 | 4,779 | 4,705 |
| Receive vaults | 906,380 | 18,154 | 51,476 | 5,573 | 5,747 | 5,583 |
| One old vault, 127 modified | 910,698 | 25,182 | 54,181 | 6,118 | 5,836 | 5,644 |
| 128 different code suffixes | 910,732 | 910,732 | 57,031 | 57,031 | 10,166 | 10,166 |

One large Zstandard frame captures almost all the redundancy for bulk transfer. Independently compressed chunks are a rough model for a store supporting small reads. With 16 KiB chunks explicit sharing saved 89% for the vaults and 3% for the accounts. Actual database page boundaries, indexes, random access, caches and updates remain unmeasured.

**Controls.** At 128 copies of the same vault lock, exact deduplication already gets both layouts to 7,601 bytes before compression. At two distinct vault locks, explicit sharing changes 14,678 to 7,696. The turnover control adds the same 34-byte suffix to a second version of the vault bytecode. The shared snapshot with 64 of each version occupies 25,194 bytes. Removing the last old lock takes the snapshot from 25,182 to 18,188 bytes. These are rebuilt checkpoints, excluding transient writes and grace periods. The different-suffix control varies the suffix for each instance. These synthetic suffixes test storage only.

## Accounting and reproducibility

Both encodings use the same externally ordered UTXO view, a four-byte reference per live row, four-byte counts and blob lengths, and exact deduplication. The shared encoding tries the pattern library's candidate span and groups by the actual prefix and suffix bytes. It charges two lengths per dictionary entry and an extra four-byte reference per distinct shared opening. A group stays whole if splitting saves no bytes. Neither encoding stores a second ledger or an outpoint lookup index. The decoder checks trusted test output only.

From the project directory, supply the paths from the [application controls](docs/FIXTURES.md#application-controls). The optional last argument creates a fresh export directory. Replace the example paths with your input paths. Choose a new directory name for a repeat run.

```sh
cargo test --locked --example storage
cargo run --locked --example storage -- /path/to/Account.sil /path/to/Vault.sil target/storage-trial-1
```

For the chunk comparison, use Python 3 and Zstandard 1.5.5 at level 3. Each chunk is an independent frame sent through standard input. The columns after the label and mode are raw bytes, 4 KiB, 16 KiB, 64 KiB and the complete image in one frame.

```python
from pathlib import Path
import subprocess

for label in ['account-128','vault-128','old-1','unique-code']:
    for kind in ['exact','packed']:
        data = (Path('target/storage-trial-1') / f'{label}.{kind}').read_bytes()
        def compressed_size(width):
            return sum(len(subprocess.check_output(
                ['zstd','-q','-3','-c'], input=data[i:i+width]))
                for i in range(0,len(data),width))
        print(label,kind,len(data),*[compressed_size(size) for size in (4096,16384,65536,len(data))])
```

## Next decision

See the [live index memory experiment](docs/FOOTPRINT.md) for an initial resident footprint and fresh-process restore comparison. The representation experiment above concerns a separate encoding.

Run the same live workload through an incremental store with a bounded budget, including rollback, retirement of the last old reference, restart and a late peer reply. Measure peak bytes including indexes, undo data and grace retention, bytes read per lookup, write volume and verified coverage. Compare with a compressed exact store under identical limits. Only keep the extra indirection where those results justify it. The single-use case still needs admission limits even if common vaults become cheap.
