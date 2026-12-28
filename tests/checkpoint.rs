use covenant_state_indexer::live::{Admission, Budget, Delta, LiveIndex};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::pay_to_script_hash_script;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const SHARED: &[u8] = &[0x51, 0x75, 0x51];
const SPENT: &[u8] = &[0x52, 0x75, 0x51];
const GRACE: &[u8] = &[0x53, 0x75, 0x51];
const UNKNOWN: &[u8] = &[0x54, 0x75, 0x51];

const BUDGET: Budget = Budget {
    bytes: 4096,
    max_script: 64,
    grace_steps: 2,
};

struct TestFile {
    dir: PathBuf,
    path: PathBuf,
}

impl TestFile {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "covenant-checkpoint-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("openings.zst");
        Self { dir, path }
    }
}

impl Drop for TestFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.dir);
    }
}

fn hash(tag: u8) -> Hash {
    Hash::from_bytes([tag; 32])
}

fn point(index: u32) -> TransactionOutpoint {
    TransactionOutpoint::new(hash(7), index)
}

fn entry(index: u32, script: &[u8]) -> UtxoEntry {
    UtxoEntry::new(
        1_000 + u64::from(index),
        pay_to_script_hash_script(script),
        0,
        false,
        None,
    )
}

fn index(cursor: u8, coins: &[(u32, &[u8])], budget: Budget) -> LiveIndex {
    LiveIndex::new(
        hash(cursor),
        coins
            .iter()
            .map(|&(i, s)| (point(i), entry(i, s)))
            .collect(),
        budget,
    )
}

#[test]
fn checkpoint_rechecks_current_ledger_and_keeps_unknowns() {
    let file = TestFile::new();
    let mut source = index(
        10,
        &[(1, SHARED), (2, SHARED), (3, SPENT), (4, GRACE)],
        BUDGET,
    );
    for script in [SHARED, SPENT, GRACE] {
        assert_eq!(source.offer(script), Admission::Stored);
    }
    source
        .apply(&Delta {
            from: hash(10),
            to: hash(11),
            removed: vec![(point(4), entry(4, GRACE))],
            added: vec![],
        })
        .unwrap();
    assert_eq!(source.usage().grace_locks, 1);
    fs::write(&file.path, b"older checkpoint").unwrap();
    let bytes = source.save_openings(&file.path).unwrap();
    assert_eq!(bytes, fs::metadata(&file.path).unwrap().len());

    let mut current = index(12, &[(5, SHARED), (6, GRACE), (7, UNKNOWN)], BUDGET);
    assert_eq!(current.load_openings(&file.path).unwrap(), 1);
    assert_eq!(current.view(), hash(12));
    assert_eq!(current.rows().count(), 3);
    assert!(current.get(&point(3)).is_none());
    assert_eq!(current.get(&point(5)).unwrap().redeem, Some(SHARED));
    assert_eq!(current.get(&point(6)).unwrap().redeem, None);
    let unknown = current.get(&point(7)).unwrap();
    assert_eq!(unknown.entry.amount, 1_007);
    assert_eq!(unknown.redeem, None);
    assert_eq!(current.load_openings(&file.path).unwrap(), 0);
}

#[test]
fn checkpoint_rejects_corruption_before_applying_any_openings() {
    let file = TestFile::new();
    let coins = [(1, SHARED), (2, SPENT)];
    let mut source = index(10, &coins, BUDGET);
    assert_eq!(source.offer(SHARED), Admission::Stored);
    assert_eq!(source.offer(SPENT), Admission::Stored);
    source.save_openings(&file.path).unwrap();
    let valid = fs::read(&file.path).unwrap();

    let mut checksum = valid.clone();
    *checksum.last_mut().unwrap() ^= 1;
    let mut trailing = valid.clone();
    trailing.push(0);
    let mut malformed = zstd::decode_all(valid.as_slice()).unwrap();
    // After the header and first record, claim an impossible second length.
    let second_length = 16 + 8 + SHARED.len();
    malformed[second_length..second_length + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    let mut encoder = zstd::Encoder::new(Vec::new(), 3).unwrap();
    encoder.include_checksum(true).unwrap();
    encoder.write_all(&malformed).unwrap();

    let mut current = index(11, &coins, BUDGET);
    let usage = current.usage();
    for invalid in [
        valid[..valid.len() - 1].to_vec(),
        checksum,
        trailing,
        encoder.finish().unwrap(),
    ] {
        fs::write(&file.path, invalid).unwrap();
        assert!(current.load_openings(&file.path).is_err());
        assert_eq!(current.usage(), usage);
        assert!(current.rows().all(|row| row.redeem.is_none()));
    }
}

#[test]
fn checkpoint_rejects_insufficient_space_without_partial_load() {
    let file = TestFile::new();
    let mut source = index(10, &[(1, SHARED), (2, SPENT)], BUDGET);
    assert_eq!(source.offer(SHARED), Admission::Stored);
    assert_eq!(source.offer(SPENT), Admission::Stored);
    source.save_openings(&file.path).unwrap();

    let exact_budget = Budget {
        bytes: source.usage().charged_bytes,
        ..BUDGET
    };
    let mut current = index(11, &[(1, SHARED), (2, SPENT), (3, UNKNOWN)], exact_budget);
    assert_eq!(current.offer(UNKNOWN), Admission::Stored);
    let usage = current.usage();
    assert_eq!(
        current.load_openings(&file.path).unwrap_err().kind(),
        ErrorKind::StorageFull
    );
    assert_eq!(current.usage(), usage);
    assert_eq!(current.get(&point(1)).unwrap().redeem, None);
    assert_eq!(current.get(&point(2)).unwrap().redeem, None);
    assert_eq!(current.get(&point(3)).unwrap().redeem, Some(UNKNOWN));
}

#[test]
fn checkpoint_bounds_allow_incompressible_openings() {
    let file = TestFile::new();
    let mut state = 0x7f6a_d134_u32;
    let script: Vec<_> = (0..140_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    let budget = Budget {
        bytes: script.len() + 64,
        max_script: script.len(),
        ..BUDGET
    };
    let coins = [(1, script.as_slice())];
    let mut source = index(10, &coins, budget);
    assert_eq!(source.offer(&script), Admission::Stored);
    assert!(source.save_openings(&file.path).unwrap() > script.len() as u64);
    let mut current = index(11, &coins, budget);
    assert_eq!(current.load_openings(&file.path).unwrap(), 1);
    assert_eq!(
        current.get(&point(1)).unwrap().redeem,
        Some(script.as_slice())
    );
}
