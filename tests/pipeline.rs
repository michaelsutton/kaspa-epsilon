//! Cross-component tests. The trusted ledger and transaction evidence can arrive separately.
#[path = "../examples/blind/fixture.rs"]
mod fixture;

use covenant_state_indexer::{
    live::{Admission, Budget, ChangeError, Delta, LiveIndex},
    observe, witnesses,
};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint, UtxoEntry},
};
use std::collections::HashMap;

fn budget(grace_steps: u64) -> Budget {
    Budget {
        bytes: 8192,
        max_script: 4096,
        grace_steps,
    }
}

#[test]
fn live_before_first_spend_then_undo_and_reaccept() {
    let fixture::Case {
        tx,
        spent,
        expected,
    } = fixture::build(19);
    let old = tx.inputs[1].previous_outpoint;
    let mut hot = LiveIndex::new(
        Hash::from_bytes([1; 32]),
        HashMap::from([(old, spent[1].clone())]),
        budget(0),
    );
    let delta = Delta {
        from: hot.view(),
        to: Hash::from_bytes([2; 32]),
        removed: vec![(old, spent[1].clone())],
        added: tx
            .outputs
            .iter()
            .enumerate()
            .map(|(i, o)| {
                (
                    TransactionOutpoint::new(tx.id(), i as u32),
                    UtxoEntry::new(
                        o.value,
                        o.script_public_key.clone(),
                        42,
                        false,
                        o.covenant.as_ref().map(|c| c.covenant_id),
                    ),
                )
            })
            .collect(),
    };
    // The evaluator now supplies a current UTXO change. Even an incomplete
    // transaction body cannot hide the resulting amounts or undo the spend.
    hot.apply(&delta).unwrap();
    assert!(observe(&tx, &[]).is_err());
    assert_eq!(hot.rows().count(), 4);
    assert_eq!(hot.rows().filter(|r| r.redeem.is_some()).count(), 0);
    assert!(hot.get(&old).is_none());
    for o in witnesses(&tx, &spent).unwrap() {
        hot.offer(&o.bytes);
    }
    assert_eq!(hot.rows().filter(|r| r.redeem.is_some()).count(), 1);
    let observed = observe(&tx, &spent).unwrap();
    for o in &observed {
        hot.offer(&o.bytes);
    }
    assert_eq!(hot.rows().filter(|r| r.redeem.is_some()).count(), 3);
    for row in hot.rows() {
        let i = row.outpoint.index as usize;
        assert_eq!(row.redeem, (i != 3).then_some(expected[i].as_slice()));
        assert_eq!(row.entry.amount, tx.outputs[i].value);
        assert_eq!(row.entry.covenant_id.is_some(), i == 0);
    }
    // The lock reused by output 1 survives replacement even with zero grace.
    hot.apply(&delta.reverse()).unwrap();
    assert_eq!(hot.get(&old).unwrap().redeem, Some(expected[1].as_slice()));
    assert_eq!(hot.offer(&expected[0]), Admission::Unanchored);
    assert_eq!(hot.rows().count(), 1);
    hot.apply(&delta).unwrap();
    assert_eq!(hot.usage().missing_locks, 2);
    assert_eq!(hot.offer(&expected[0]), Admission::Stored);
    assert_eq!(hot.usage().missing_locks, 1);
}

#[test]
fn bad_batch_is_atomic_and_daa_replacement_works() {
    let fixture::Case { tx, spent, .. } = fixture::build(7);
    let point = tx.inputs[1].previous_outpoint;
    let old = spent[1].clone();
    let mut index = LiveIndex::new(
        Hash::from_bytes([3; 32]),
        HashMap::from([(point, old.clone())]),
        budget(1),
    );
    let bytes = witnesses(&tx, &spent).unwrap().pop().unwrap().bytes;
    assert_eq!(index.offer(&bytes), Admission::Stored);
    let mut replacement = old.clone();
    replacement.block_daa_score += 13;
    let mut d = Delta {
        from: index.view(),
        to: Hash::from_bytes([4; 32]),
        removed: vec![(point, old.clone())],
        added: vec![(point, replacement.clone()), (point, replacement.clone())],
    };
    let before = index.usage();
    assert_eq!(index.apply(&d), Err(ChangeError::DuplicateAddition));
    assert_eq!(index.view(), d.from);
    assert_eq!(index.usage(), before);
    assert_eq!(index.get(&point).unwrap().entry, &old);
    d.added.pop();
    index.apply(&d).unwrap();
    assert_eq!(index.get(&point).unwrap().entry, &replacement);
    assert_eq!(index.get(&point).unwrap().redeem, Some(bytes.as_slice()));
    d = Delta {
        from: index.view(),
        to: Hash::from_bytes([5; 32]),
        removed: d.added,
        added: vec![],
    };
    index.apply(&d).unwrap();
    assert_eq!(index.usage().grace_locks, 1);
    assert!(index.get(&point).is_none());
    assert_eq!(index.offer(&bytes), Admission::Unanchored);
    index
        .apply(&Delta {
            from: d.to,
            to: d.from,
            removed: vec![],
            added: vec![],
        })
        .unwrap();
    assert_eq!(index.usage().charged_bytes, 0);
}
