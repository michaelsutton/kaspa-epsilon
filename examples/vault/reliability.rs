//! Known live contracts under *anchored* competition. No new pinning policy is
//! built into LiveIndex. The separate Reserve is a policy control.
use super::reserve::{Admission as Reserved, Reserve, Snapshot};
use covenant_state_indexer::{
    Opening,
    fetch::{Fetches, Outcome, Start},
    live::{Admission, Budget, Delta, LiveIndex},
    query::{Enriched, enrich},
};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::pay_to_script_hash_script;
use std::{
    fs,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn check(
    label: &str,
    old: &Snapshot,
    after: &Snapshot,
    observed: &[Opening],
    old_bytes: &[u8],
    new_bytes: &[u8],
    state: &[u8],
) {
    let tag = |b| Hash::from_bytes([b; 32]);
    let (&before, old_coin) = old.iter().next().unwrap();
    let (&now, live_coin) = after.iter().next().unwrap();
    let id = live_coin.covenant_id.unwrap();
    let limit = old_bytes.len().max(new_bytes.len());
    let budget = Budget {
        bytes: limit + 64,
        max_script: limit,
        grace_steps: 8,
    };
    let mut funding = old.clone();
    // Each competitor opens a distinct, live plain P2SH output.
    let competitors: Vec<_> = (0..128u32)
        .map(|i| {
            let mut script = vec![4];
            script.extend(i.to_le_bytes());
            script.extend([0x75, 0x51]);
            funding.insert(
                TransactionOutpoint::new(tag(80), i),
                UtxoEntry::new(100_000, pay_to_script_hash_script(&script), 1, false, None),
            );
            script
        })
        .collect();
    let delta = Delta {
        from: tag(1),
        to: tag(2),
        removed: vec![(before, old_coin.clone())],
        added: vec![(now, live_coin.clone())],
    };
    let mut latest = funding.clone();
    latest.remove(&before);
    latest.insert(now, live_coin.clone());

    // A fresh instance has only hashes, even if the covenant ID is known.
    let mut hot = LiveIndex::new(tag(1), funding.clone(), budget);
    assert!(hot.get(&before).unwrap().redeem.is_none());
    assert_eq!(hot.offer(old_bytes), Admission::Stored); // optional publication
    hot.apply(&delta).unwrap();
    for opening in observed {
        hot.offer(&opening.bytes);
    }
    assert_eq!(hot.get(&now).unwrap().redeem, Some(new_bytes));
    assert!(hot.get(&before).is_none());
    for script in &competitors {
        assert_eq!(hot.offer(script), Admission::Full);
    }

    let mut cold = LiveIndex::new(tag(2), latest.clone(), budget);
    let at = Instant::now();
    let mut fetches = Fetches::new(1, 1, limit, Duration::from_secs(1));
    let Start::Send(t) = fetches.start(&cold, now, at) else {
        panic!("expected a request")
    };
    assert_eq!(
        fetches.finish(&mut cold, t, Some(&competitors[0]), at),
        Outcome::WrongLock
    );
    let Start::Send(t) = fetches.start(&cold, now, at) else {
        panic!("expected a retry")
    };
    assert_eq!(
        fetches.finish(&mut cold, t, hot.get(&now).unwrap().redeem, at),
        Outcome::Offered(Admission::Stored)
    );

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::path::PathBuf::from(format!("target/vault-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("cache");
    cold.save_openings(&file).unwrap();
    let mut restarted = LiveIndex::new(tag(2), latest.clone(), budget);
    assert_eq!(restarted.load_openings(&file).unwrap(), 1);
    let page = [(now, live_coin.clone())];
    let reply = enrich(&restarted, tag(2), id, &page, 1).unwrap();
    let [Enriched::P2sh(row)] = reply.rows.as_slice() else {
        panic!("expected P2SH")
    };
    assert_eq!(row.redeem, Some(new_bytes));
    assert_eq!(&new_bytes[row.state_candidate().unwrap().encoded], state);

    // Roll back before accepting another response. An unchanged vault lock
    // remains useful under its old outpoint. A rotated lock has no anchor.
    restarted.apply(&delta.reverse()).unwrap();
    assert!(restarted.get(&now).is_none());
    if old_bytes == new_bytes {
        assert_eq!(restarted.offer(new_bytes), Admission::Known);
    } else {
        assert_eq!(restarted.offer(new_bytes), Admission::Unanchored);
        assert!(restarted.get(&before).unwrap().redeem.is_none());
        assert_eq!(restarted.offer(old_bytes), Admission::Stored);
    }
    assert_eq!(restarted.get(&before).unwrap().redeem, Some(old_bytes));

    // Equal useful script capacity, reverse the admission order.
    let mut busy = LiveIndex::new(tag(2), latest.clone(), budget);
    let mut reserved = Reserve::new(limit, [id]);
    for script in &competitors {
        busy.offer(script);
        assert_eq!(reserved.offer(&latest, script), Reserved::Unrelated);
    }
    assert_eq!(busy.offer(new_bytes), Admission::Full);
    assert!(busy.get(&now).unwrap().redeem.is_none());
    assert_eq!(reserved.offer(&latest, new_bytes), Reserved::Present);
    assert_eq!(reserved.get(&latest, now), Some(new_bytes));
    println!(
        "{label} live checks passed. 128 competing locks. First-arrival cache refused a late opening. Known-ID reserve accepted it."
    );
}
