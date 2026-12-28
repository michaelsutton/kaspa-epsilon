use covenant_state_indexer::{
    fetch::{Fetches, Outcome, Start, Ticket},
    live::{Admission, Budget, Delta, LiveIndex},
    query::{Enriched, QueryError, enrich, get_at},
};
use kaspa_consensus_core::{
    Hash,
    tx::{ScriptPublicKey, TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::pay_to_script_hash_script;
use std::time::{Duration, Instant};

type Coin = (TransactionOutpoint, UtxoEntry);
const A: &[u8] = &[0x51];
const B: &[u8] = &[0x52];

fn id(n: u8) -> Hash {
    Hash::from_bytes([n; 32])
}
fn book() -> (LiveIndex, Vec<Coin>) {
    let mut rows = Vec::new();
    for (n, script) in [A, B, A].into_iter().enumerate() {
        rows.push((
            TransactionOutpoint::new(id(8), n as u32),
            UtxoEntry::new(
                100 + n as u64,
                pay_to_script_hash_script(script),
                77,
                false,
                Some(id(90)),
            ),
        ));
    }
    rows.push((
        TransactionOutpoint::new(id(9), 0),
        UtxoEntry::new(
            555,
            ScriptPublicKey::new(0, A.to_vec().into()),
            71,
            false,
            Some(id(90)),
        ),
    ));
    let index = LiveIndex::new(
        id(1),
        rows.iter().cloned().collect(),
        Budget {
            bytes: 1024,
            max_script: 64,
            grace_steps: 2,
        },
    );
    (index, rows)
}
fn send(start: Start) -> Ticket {
    let Start::Send(t) = start else {
        panic!("expected send, got {start:?}")
    };
    t
}

#[test]
fn paging_preserves_order_amounts_unknowns_and_unindexed_outputs() {
    let (mut idx, mut rows) = book();
    idx.offer(A);
    rows.reverse();
    let p = enrich(&idx, id(1), id(90), &rows, 4).unwrap();
    assert_eq!(p.view, id(1));
    let [
        Enriched::OutsideProjection(point, u),
        Enriched::P2sh(first),
        Enriched::P2sh(second),
        Enriched::P2sh(last),
    ] = p.rows.as_slice()
    else {
        panic!("wrong ordering")
    };
    assert_eq!((*point, u.amount), (rows[0].0, 555));
    assert_eq!((first.entry.amount, first.redeem), (102, Some(A)));
    assert_eq!((second.entry.amount, second.redeem), (101, None));
    assert_eq!((last.entry.amount, last.redeem), (100, Some(A)));
    assert_eq!(
        get_at(&idx, id(2), rows[2].0).unwrap_err(),
        QueryError::ViewChanged
    );
    assert!(get_at(&idx, id(1), rows[0].0).unwrap().is_none());
    assert!(
        get_at(&idx, id(1), rows[2].0)
            .unwrap()
            .unwrap()
            .redeem
            .is_none()
    );
}

#[test]
fn a_mixed_or_stale_page_never_returns_a_partial_join() {
    let (idx, mut rows) = book();
    assert_eq!(
        enrich(&idx, id(2), id(90), &rows, 4).unwrap_err(),
        QueryError::ViewChanged
    );
    assert_eq!(
        enrich(&idx, id(1), id(90), &rows, 3).unwrap_err(),
        QueryError::PageTooLarge
    );
    assert_eq!(
        enrich(&idx, id(1), id(91), &rows, 4).unwrap_err(),
        QueryError::WrongCovenant
    );
    rows.push(rows[0].clone());
    assert_eq!(
        enrich(&idx, id(1), id(90), &rows, 5).unwrap_err(),
        QueryError::Duplicate
    );
    rows.pop();
    rows[2].1.block_daa_score += 1;
    assert_eq!(
        enrich(&idx, id(1), id(90), &rows, 4).unwrap_err(),
        QueryError::InconsistentRow
    );
}

#[test]
fn requests_share_a_single_slot_and_only_accept_the_requested_lock() {
    let (mut idx, rows) = book();
    let now = Instant::now();
    let ttl = Duration::from_secs(1);
    let mut off = Fetches::new(0, 0, 2, ttl);
    let mut f = Fetches::new(1, 1, 2, ttl);
    assert_eq!(off.start(&idx, rows[0].0, now), Start::Disabled);
    assert_eq!(f.start(&idx, rows[3].0, now), Start::OutsideProjection);
    let t = send(f.start(&idx, rows[0].0, now));
    assert_eq!(t.lock(), &rows[0].1.script_public_key);
    assert_eq!(f.start(&idx, rows[2].0, now), Start::InFlight);
    assert_eq!(f.start(&idx, rows[1].0, now), Start::Busy);
    assert_eq!(
        f.finish(&mut idx, t.clone(), Some(B), now),
        Outcome::WrongLock
    );
    assert_eq!(f.finish(&mut idx, t, Some(A), now), Outcome::Unrequested);
    assert_eq!(idx.usage().missing_locks, 2);
    for (answer, expected) in [
        (None, Outcome::NoAnswer),
        (Some(&[0u8; 3][..]), Outcome::TooLarge),
        (Some(A), Outcome::Offered(Admission::Stored)),
    ] {
        let t = send(f.start(&idx, rows[2].0, now));
        assert_eq!(f.finish(&mut idx, t, answer, now), expected);
    }
    assert_eq!(f.start(&idx, rows[0].0, now), Start::AlreadyKnown);
    assert_eq!(idx.usage().missing_locks, 1);
}

#[test]
fn delayed_reply_can_only_help_a_still_live_lock() {
    let (mut idx, rows) = book();
    let now = Instant::now();
    let ttl = Duration::from_secs(1);
    let mut f = Fetches::new(1, 2, 64, ttl);
    let shared = send(f.start(&idx, rows[0].0, now));
    let gone = send(f.start(&idx, rows[1].0, now));
    idx.apply(&Delta {
        from: id(1),
        to: id(2),
        removed: rows[..2].to_vec(),
        added: vec![],
    })
    .unwrap();
    assert_eq!(
        f.finish(&mut idx, shared, Some(A), now),
        Outcome::Offered(Admission::Stored)
    );
    assert_eq!(
        f.finish(&mut idx, gone, Some(B), now),
        Outcome::Offered(Admission::Unanchored)
    );
    assert_eq!(idx.get(&rows[2].0).unwrap().redeem, Some(A));
    assert!(idx.get(&rows[0].0).is_none());
}

#[test]
fn expiration_and_generation_changes_cannot_complete_a_new_request() {
    let (mut idx, rows) = book();
    let point = rows[0].0;
    let now = Instant::now();
    let ttl = Duration::from_secs(1);
    let old = send(Fetches::new(1, 1, 64, ttl).start(&idx, point, now));
    let mut f = Fetches::new(2, 1, 64, ttl);
    let first = send(f.start(&idx, point, now));
    assert_eq!(f.finish(&mut idx, old, Some(A), now), Outcome::Unrequested);
    assert_eq!(
        f.finish(&mut idx, first, Some(A), now + ttl),
        Outcome::Expired
    );
    let second = send(f.start(&idx, point, now + ttl));
    let now = now + ttl + ttl;
    let third = send(f.start(&idx, point, now));
    assert_eq!(
        f.finish(&mut idx, second, Some(A), now),
        Outcome::Unrequested
    );
    assert_eq!(
        f.finish(&mut idx, third, Some(A), now),
        Outcome::Offered(Admission::Stored)
    );
}
