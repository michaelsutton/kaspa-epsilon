use covenant_state_indexer::{observe, resolve};
use kaspa_consensus_core::{
    Hash,
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{Transaction, TransactionInput, TransactionOutpoint, TransactionOutput, UtxoEntry},
};
use kaspa_txscript::{
    opcodes::codes::{OpBlake2b, OpData2, OpDrop, OpEndIf, OpEqual, OpFalse, OpIf, OpTrue},
    pay_to_script_hash_script, pay_to_script_hash_signature_script,
};
use std::collections::HashMap;

const BYTES: &[u8] = &[OpBlake2b, OpEqual];

fn outpoint(index: u32) -> TransactionOutpoint {
    TransactionOutpoint::new(Hash::from_bytes([7; 32]), index)
}

fn probe(branch: u8, result: u8) -> (Transaction, Vec<UtxoEntry>) {
    // OpBlake2b is data at offset 1. The real hash at offset 5 is conditional.
    // Even when executed, its result is discarded, not used to authorize an output.
    let script = vec![
        OpData2, BYTES[0], BYTES[1], branch, OpIf, OpBlake2b, OpEndIf, OpDrop, result,
    ];
    let old = UtxoEntry::new(110_000, pay_to_script_hash_script(&script), 1, false, None);
    let sig = pay_to_script_hash_signature_script(script, vec![]).unwrap();
    let input = TransactionInput::new_with_compute_budget(outpoint(0), sig, 0, 5);
    let output = TransactionOutput::new(100_000, pay_to_script_hash_script(BYTES));
    let tx = Transaction::new(
        1,
        vec![input],
        vec![output],
        0,
        SUBNETWORK_ID_NATIVE,
        0,
        vec![],
    );
    (tx, vec![old])
}

#[test]
fn hash_observation_is_path_sensitive_and_does_not_require_a_covenant() {
    for flag in [OpTrue, OpFalse] {
        let (tx, spent) = probe(flag, OpTrue);
        let evidence = observe(&tx, &spent).unwrap();
        let hashes: Vec<_> = evidence
            .iter()
            .filter_map(|o| o.offset.map(|pc| (pc, o.bytes.as_slice())))
            .collect();
        if flag == OpTrue {
            assert_eq!(hashes, [(5, BYTES)]);
        } else {
            assert!(hashes.is_empty());
        }
        assert_eq!(evidence.iter().filter(|o| o.offset.is_none()).count(), 1);
    }
}

#[test]
fn missing_context_or_a_failing_script_cannot_publish_partial_evidence() {
    let (tx, spent) = probe(OpTrue, OpFalse);
    assert!(observe(&tx, &[]).is_err());
    assert!(observe(&tx, &spent).is_err());
}

#[test]
fn late_answer_uses_current_membership_and_preserves_identity() {
    let lock = pay_to_script_hash_script(BYTES);
    let a = UtxoEntry::new(11, lock.clone(), 1, false, Some(Hash::from_bytes([3; 32])));
    let b = UtxoEntry::new(17, lock, 2, false, None);
    let mut live = HashMap::from([(outpoint(0), a), (outpoint(1), b)]);
    let unresolved = resolve(&live, [&[0x42][..]]);
    assert_eq!(unresolved.len(), 2);
    assert!(unresolved.iter().all(|row| row.redeem.is_none()));

    // A late answer to a request made for A can help B. It cannot restore A.
    let a = live.remove(&outpoint(0)).unwrap();
    let rows = resolve(&live, [BYTES]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outpoint, outpoint(1));
    assert_eq!(rows[0].entry.covenant_id, None);
    assert_eq!(rows[0].entry.amount, 17);
    assert_eq!(rows[0].redeem, Some(BYTES));

    // A caller-supplied rollback snapshot and a duplicate response.
    live.insert(outpoint(0), a);
    let rows = resolve(&live, [BYTES, BYTES]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().map(|row| row.entry.amount).sum::<u64>(), 28);
    assert!(rows.iter().all(|row| row.redeem == Some(BYTES)));
}

#[test]
fn script_version_is_part_of_the_lock() {
    let mut lock = pay_to_script_hash_script(BYTES);
    lock.version = 1;
    let live = HashMap::from([(outpoint(0), UtxoEntry::new(17, lock, 1, false, None))]);
    assert!(resolve(&live, [BYTES]).is_empty());
}
#[test]
fn a_handwritten_predicate_can_look_like_a_stateful_script() {
    use kaspa_txscript::opcodes::codes::{OpFromAltStack, OpToAltStack};
    // This program compares a witness with a constant. It has no mutable state.
    let predicate = vec![OpToAltStack, OpTrue, OpFromAltStack, OpEqual];
    let (mut tx, mut spent) = probe(OpTrue, OpTrue);
    spent[0].script_public_key = pay_to_script_hash_script(&predicate);
    tx.inputs[0].signature_script =
        pay_to_script_hash_signature_script(predicate, vec![OpTrue]).unwrap();
    tx.finalize();
    let evidence = observe(&tx, &spent).unwrap();
    let spans = kaspa_script_patterns::suggest_state(&evidence[0].bytes)
        .unwrap()
        .pushes;
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0], 1..2);
}

#[test]
fn later_failure_discards_prior_matches() {
    let (mut tx, mut entries) = probe(OpTrue, OpTrue);
    let (other, other_entries) = probe(OpTrue, OpFalse);
    let mut second = other.inputs[0].clone();
    second.previous_outpoint = outpoint(1);
    tx.inputs.push(second);
    tx.finalize();
    entries.extend(other_entries);
    let err = observe(&tx, &entries).unwrap_err();
    assert!(err.contains("input 1"), "{err}");
}

#[test]
fn independent_witness_baseline_checks_the_spent_lock_without_running_the_body() {
    use covenant_state_indexer::witnesses;
    let (mut tx, mut spent) = probe(OpTrue, OpTrue);
    let revealed = witnesses(&tx, &spent).unwrap();
    assert_eq!(revealed.len(), 1);
    assert_eq!(revealed[0].offset, None);
    assert_eq!(
        pay_to_script_hash_script(&revealed[0].bytes),
        spent[0].script_public_key
    );
    assert!(witnesses(&tx, &[]).is_err());
    spent[0].script_public_key = pay_to_script_hash_script(BYTES);
    assert!(witnesses(&tx, &spent).unwrap().is_empty());
    tx.inputs[0].signature_script = vec![OpData2, OpTrue];
    assert!(witnesses(&tx, &spent).unwrap().is_empty());
}
