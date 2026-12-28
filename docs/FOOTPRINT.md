# What the opening budget leaves out

[The footprint experiment](../examples/footprint.rs) builds a synthetic P2SH snapshot, measures process memory at several points and starts a fresh child to load a checksummed opening checkpoint. It verifies every returned lock and asserts the known and missing counts. The script bodies are repeated stack operations with one varying data push. These are size controls. They do not estimate real script entropy or contract usage.

## Results from one Linux debug build

All memory columns are absolute KiB for one process. Ledger is the in-memory map supplied to the constructor. Indexed includes per-lock slots before learning any openings. Loaded is the resident footprint after the initial offers. Restore peak is the high-water mark of a **fresh child** that independently constructs the ledger, validates the checkpoint and reloads it. The baseline process occupied roughly 2,400-2,600 KiB. Allocator and operating system affect these values.

| Shape | Rows | Known rows | Logical budget | Charged bytes | Ledger | Indexed | Loaded | Restore peak |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| One shared 147 B lock | 8,192 | 8,192 | 16 MiB | 211 | 5,344 | 5,344 | 5,344 | 5,516 |
| One shared 147 B lock | 65,536 | 65,536 | 16 MiB | 211 | 22,500 | 22,500 | 22,500 | 22,660 |
| Distinct 147 B | 8,192 | 8,192 | 16 MiB | 1,728,512 | 5,292 | 7,104 | 8,264 | 11,488 |
| Distinct 147 B | 65,536 | 65,536 | 16 MiB | 13,828,096 | 22,372 | 35,944 | 46,064 | 69,624 |
| Distinct 7,073 B | 8,192 | 2,350 | 16 MiB | 16,771,950 | 5,372 | 7,180 | 23,328 | 24,436 |
| Distinct 7,073 B | 8,192 | 8,192 | 64 MiB | 58,466,304 | 5,344 | 7,152 | 63,740 | 65,852 |

One shared script gets very cheap, yet the ledger still scales with the number of rows. At 65,536 distinct small openings the slot index alone added about 13 MiB to the initial ledger map. A cap on script bytes cannot stand in for a cap on RSS. The service needs separate accounting for live references, active and grace openings, temporary snapshot overlap, verification, pending requests and VM work.

The first implementation kept decoded checkpoint buffers while copying them into new allocations. The [current admission path](../src/live/mod.rs) takes ownership of each decoded buffer after whole-image validation. The 8,192 large-opening control dropped from 120,696 to 65,852 KiB of restore peak with identical coverage. Two additional paired runs gave 120,836 and 120,836 KiB before the change, then 65,860 and 65,832 KiB after it. The 65,536 small-opening case measured 69,604 and 69,624 KiB respectively. The small-script result provides no evidence of a peak improvement. Temporary tables, allocator behavior and record counts warrant separate measurement.

## Reproduce the current implementation

```bash
cargo build --locked --example footprint
for shape in shared small; do
  for rows in 8192 65536; do
    target/debug/examples/footprint "$shape" "$rows" 16
  done
done
for budget in 16 64; do
  target/debug/examples/footprint large 8192 "$budget"
done
```

The command reads Linux `/proc/self/smaps_rollup` for RSS and `/proc/self/status` for VmHWM. Each invocation creates its own temporary checkpoint. Its charge is the script size plus 64 bytes per retained distinct opening. A lookup index, the ledger, decoder workspace, validator sets and the caller's pending deltas are outside that charge. No persistent ledger or real node runs in this process. Small statistical differences are insignificant. See the [representation comparison](../STORAGE.md) for separate compression controls.
