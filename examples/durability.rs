//! Reversible ledger workload with a separate, snapshot-only restart process.
//! cargo run --locked --example durability -- [steps] [interval_ms]
use covenant_state_indexer::live::{Admission, Budget, ChangeError, Delta, LiveIndex};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::{
    opcodes::codes::{OpData32, OpDrop, OpTrue},
    pay_to_script_hash_script as lock,
};
use std::{
    env, fs, io,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

const ROWS: u64 = 96;
const NORMAL: Budget = Budget {
    bytes: 128 * 1024,
    max_script: 8192,
    grace_steps: 8,
};
const TIGHT: Budget = Budget {
    bytes: 24 * 1024,
    ..NORMAL
};

fn id(x: u64) -> Hash {
    let mut array = [0; 32];
    array[..8].copy_from_slice(&x.to_le_bytes());
    Hash::from_bytes(array)
}

struct Coin {
    key: TransactionOutpoint,
    entry: UtxoEntry,
    script: Vec<u8>,
}
impl Coin {
    // The evaluator can materialize any checkpoint directly, without applying
    // deltas. The observer gets the commitment and ledger fields first.
    fn at(slot: u64, t: u64) -> Self {
        let generation = (t + ROWS - 1 - slot) / ROWS;
        let serial = generation * ROWS + slot;
        let tag = if slot < 24 { slot % 6 } else { serial };
        let mut script = Vec::new();
        let copies = if tag.is_multiple_of(11) {
            208
        } else {
            1 + (tag % 7)
        };
        for i in 0..copies {
            script.push(OpData32);
            script.extend(id(if i == 0 { tag } else { i }).as_bytes());
            script.push(OpDrop);
        }
        script.push(OpTrue);
        let key = TransactionOutpoint::new(id(1_000_000 + serial), slot as u32);
        let covenant = (!slot.is_multiple_of(3)).then(|| id(500 + slot));
        let entry = UtxoEntry::new(50_000 + serial, lock(&script), generation, false, covenant);
        Self { key, entry, script }
    }
    fn row(&self) -> (TransactionOutpoint, UtxoEntry) {
        (self.key, self.entry.clone())
    }
}

fn book(t: u64) -> Vec<Coin> {
    (0..ROWS).map(|s| Coin::at(s, t)).collect()
}
fn snapshot(t: u64, coins: &[Coin], budget: Budget) -> LiveIndex {
    LiveIndex::new(id(t), coins.iter().map(Coin::row).collect(), budget)
}

fn check(index: &LiveIndex, coins: &[Coin], t: u64, budget: Budget) -> usize {
    assert_eq!(index.view(), id(t));
    let usage = index.usage();
    assert!(usage.charged_bytes <= budget.bytes);
    assert_eq!(usage.live_rows, coins.len());
    assert_eq!(index.rows().count(), coins.len());
    let mut missing = 0;
    for coin in coins {
        let row = index.get(&coin.key).expect("lost live row");
        assert_eq!(row.entry, &coin.entry);
        match row.redeem {
            Some(bytes) => assert_eq!(bytes, coin.script),
            None => missing += 1,
        }
    }
    missing
}

fn bootstrap(hot: &LiveIndex, coins: &[Coin], t: u64) {
    let mut cold = snapshot(t, coins, NORMAL);
    let hidden = &coins[(t % ROWS) as usize];
    let mut wrong = hidden.script.clone();
    wrong.push(0x42);
    assert_eq!(cold.offer(&wrong), Admission::Unanchored);
    for row in hot.rows() {
        if row.entry.script_public_key != hidden.entry.script_public_key {
            assert!(matches!(
                cold.offer(row.redeem.unwrap()),
                Admission::Stored | Admission::Known
            ));
        }
    }
    assert!(check(&cold, coins, t, NORMAL) >= 1);
    assert_eq!(cold.usage().missing_locks, 1);
    let reveal = hot.get(&hidden.key).unwrap().redeem.unwrap();
    assert_eq!(cold.offer(reveal), Admission::Stored);
    assert_eq!(cold.offer(reveal), Admission::Known);
    assert_eq!(check(&cold, coins, t, NORMAL), 0);
}

fn restore(t: u64, path: &Path) -> io::Result<LiveIndex> {
    let coins = book(t);
    let mut fresh = snapshot(t, &coins, NORMAL);
    let count = fresh.load_openings(path)?;
    assert_eq!(count, fresh.usage().live_locks);
    assert_eq!(check(&fresh, &coins, t, NORMAL), 0);
    Ok(fresh)
}

fn main() -> io::Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|s| s == "--restore") {
        restore(args[1].parse().unwrap(), Path::new(&args[2]))?;
        return Ok(());
    }
    let rounds = args.first().map_or(256, |x| x.parse::<u64>().unwrap());
    let interval = args.get(1).map_or(0, |x| x.parse::<u64>().unwrap());
    assert!((1..=100_000).contains(&rounds) && interval <= 1000 && args.len() <= 2);
    let dir = env::temp_dir().join(format!("csi-durability-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("openings.zst");
    let start = Instant::now();
    let mut coins = book(0);
    let mut hot = snapshot(0, &coins, NORMAL);
    let mut tight = snapshot(0, &coins, TIGHT);
    for c in &coins {
        hot.offer(&c.script);
        tight.offer(&c.script);
    }
    assert_eq!(check(&hot, &coins, 0, NORMAL), 0);
    let mut peak_shortfall = check(&tight, &coins, 0, TIGHT);
    assert!(peak_shortfall > 0);
    let mut peak_charged = hot.usage().charged_bytes;
    let (mut restarts, mut forks, mut fills, mut peak_disk, mut rejected) = (0, 0, 0, 0, 0);
    for t in 1..=rounds {
        thread::sleep(Duration::from_millis(t * interval).saturating_sub(start.elapsed()));
        let slot = (t - 1) % ROWS;
        let i = slot as usize;
        let new = Coin::at(slot, t);
        let change = Delta {
            from: id(t - 1),
            to: id(t),
            removed: vec![coins[i].row()],
            added: vec![new.row()],
        };
        for index in [&mut hot, &mut tight] {
            index.apply(&change).unwrap();
            assert_eq!(index.apply(&change), Err(ChangeError::WrongView));
            if index.offer(&new.script) == Admission::Full {
                rejected += 1;
            }
        }
        if t % 13 == 0 {
            let undo = change.reverse();
            hot.apply(&undo).unwrap();
            tight.apply(&undo).unwrap();
            assert_eq!(check(&hot, &coins, t - 1, NORMAL), 0);
            check(&tight, &coins, t - 1, TIGHT);
            hot.apply(&change).unwrap();
            tight.apply(&change).unwrap();
            forks += 1;
        }
        let spent = std::mem::replace(&mut coins[i], new);
        let expected = if slot < 24 {
            Admission::Known
        } else {
            Admission::Unanchored
        };
        assert_eq!(hot.offer(&spent.script), expected);
        assert!(hot.get(&spent.key).is_none());
        assert_eq!(check(&hot, &coins, t, NORMAL), 0);
        peak_charged = peak_charged.max(hot.usage().charged_bytes);
        peak_shortfall = peak_shortfall.max(check(&tight, &coins, t, TIGHT));
        if t % 17 == 0 || t == rounds {
            bootstrap(&hot, &coins, t);
            fills += 1;
        }
        if t % 60 == 0 || t == rounds {
            peak_disk = peak_disk.max(hot.save_openings(&path)?);
            let result = Command::new(env::current_exe()?)
                .arg("--restore")
                .arg(t.to_string())
                .arg(&path)
                .status()?;
            assert!(result.success(), "fresh process could not restore");
            hot = restore(t, &path)?;
            restarts += 1;
            println!(
                "steps={t} reorgs={forks} peer_bootstraps={fills} restarts={restarts} peak_charged={peak_charged} peak_file={peak_disk} tight_max_missing_rows={peak_shortfall} full={rejected} elapsed_ms={}",
                start.elapsed().as_millis()
            );
        }
    }
    fs::remove_file(&path)?;
    fs::remove_dir(&dir)
}
