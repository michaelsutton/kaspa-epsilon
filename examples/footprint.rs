//! Linux-only runtime measurements for disposable synthetic snapshots.
//! Each invocation measures a single shape, with restore in a fresh process.
use covenant_state_indexer::live::{Admission, Budget, LiveIndex};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::{
    opcodes::codes::{Op0, OpData8, OpDrop, OpTrue},
    pay_to_script_hash_script as lock,
};
use std::{collections::HashMap, env, fs, path::Path, process::Command};

fn kib(path: &str, field: &str) -> usize {
    let text = fs::read_to_string(path).expect("Linux procfs required");
    text.lines()
        .find_map(|line| line.strip_prefix(field))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}
fn rss() -> usize {
    kib("/proc/self/smaps_rollup", "Rss:")
}
fn peak() -> usize {
    kib("/proc/self/status", "VmHWM:")
}

// Only one data push varies. Shapes approximate lengths, without any
// claim to actual account or vault behavior or representative entropy.
fn bytes(i: usize, width: usize) -> Vec<u8> {
    let mut result = Vec::with_capacity(width);
    result.push(OpData8);
    result.extend((i as u64).to_le_bytes());
    result.push(OpDrop);
    for _ in 0..(width - 11) / 2 {
        result.extend([Op0, OpDrop]);
    }
    result.push(OpTrue);
    assert_eq!(result.len(), width);
    result
}

fn sample(shape: &str, rows: usize, mib: usize, path: &Path, restore: bool) {
    let (locks, width) = match shape {
        "shared" => (1, 147),
        "small" => (rows, 147),
        "large" => (rows, 7073),
        _ => panic!("expected shared, small or large"),
    };
    let budget = Budget {
        bytes: mib * 1024 * 1024,
        max_script: 8192,
        grace_steps: 8,
    };
    let tag = |n| Hash::from_bytes([n; 32]);
    let start = rss();
    let mut snapshot = HashMap::with_capacity(rows);
    for i in 0..rows {
        let key = TransactionOutpoint::new(tag(7), i as u32);
        let u = UtxoEntry::new(
            100_000 + i as u64,
            lock(&bytes(i % locks, width)),
            1,
            false,
            Some(tag(12)),
        );
        snapshot.insert(key, u);
    }
    let ledger = rss();
    let mut index = LiveIndex::new(tag(50), snapshot, budget);
    let projection = rss();
    if restore {
        index.load_openings(path).unwrap();
    } else {
        for i in 0..locks {
            assert!(matches!(
                index.offer(&bytes(i, width)),
                Admission::Stored | Admission::Full
            ));
        }
    }
    let loaded = rss();
    let usage = index.usage();
    let expected = locks.min(budget.bytes / (width + 64));
    assert_eq!(
        (usage.live_locks, usage.missing_locks),
        (locks, locks - expected)
    );
    let mut known = 0;
    for row in index.rows() {
        if let Some(b) = row.redeem {
            assert_eq!(lock(b), row.entry.script_public_key);
            known += 1;
        }
    }
    assert_eq!(known, if locks == 1 { rows } else { expected });
    if !restore {
        index.save_openings(path).unwrap();
    }
    let disk = fs::metadata(path).unwrap().len();
    let stage = if restore { "restore" } else { "initial" };
    let peak = peak();
    println!(
        "mode={stage} shape={shape} rows={rows} locks={locks} budget_mib={mib} known={known} charged={} file={disk} base_kib={start} ledger_kib={ledger} indexed_kib={projection} loaded_kib={loaded} peak_kib={peak}",
        usage.charged_bytes
    );
    std::hint::black_box(index);
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    assert!(matches!(args.len(), 3 | 4), "shape rows budget_mib");
    let rows = args[1].parse().unwrap();
    let mib = args[2].parse().unwrap();
    assert!((1..=65536).contains(&rows) && (1..=64).contains(&mib));
    if let Some(path) = args.get(3) {
        sample(&args[0], rows, mib, Path::new(path), true);
        return;
    }
    let dir = env::temp_dir().join(format!("csi-size-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("openings.zst");
    sample(&args[0], rows, mib, &file, false);
    let child = Command::new(env::current_exe().unwrap())
        .args(&args)
        .arg(&file)
        .status()
        .unwrap();
    assert!(child.success());
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}
