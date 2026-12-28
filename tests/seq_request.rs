use covenant_state_indexer::sequence::{Failure, Request, Session};
use kaspa_consensus_core::{
    Hash,
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{Transaction, TransactionInput, TransactionOutpoint, TransactionOutput, UtxoEntry},
};
use kaspa_txscript::{
    opcodes::codes::{
        OpBlake2b, OpChainblockSeqCommit, OpData29, OpData32, OpDrop, OpEndIf, OpFalse, OpIf,
        OpTrue,
    },
    pay_to_script_hash_script, pay_to_script_hash_signature_script,
};

const BLOCKS: [u8; 2] = [31, 32];
const COMMITMENTS: [[u8; 32]; 2] = [successor(61), successor(62)];

const fn successor(tag: u8) -> [u8; 32] {
    let mut redeem = [tag; 32];
    redeem[0] = OpData29;
    redeem[30] = OpDrop;
    redeem[31] = OpTrue;
    redeem
}

fn hash(tag: u8) -> Hash {
    Hash::from_bytes([tag; 32])
}

fn probe(flag: u8) -> (Transaction, Vec<UtxoEntry>) {
    let mut script = vec![flag, OpIf];
    for block in BLOCKS {
        script.push(OpData32);
        script.extend([block; 32]);
        script.extend([OpChainblockSeqCommit, OpBlake2b, OpDrop]);
    }
    script.extend([OpEndIf, OpTrue]);

    // An ordinary first input exercises input attribution for the second input.
    let scripts = [vec![OpTrue], script];
    let inputs = scripts.iter().enumerate().map(|(index, redeem)| {
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(hash(7), index as u32),
            pay_to_script_hash_signature_script(redeem.clone(), vec![]).unwrap(),
            0,
            100,
        )
    });
    let spent = scripts
        .iter()
        .map(|redeem| UtxoEntry::new(110_000, pay_to_script_hash_script(redeem), 1, false, None));
    let outputs = COMMITMENTS
        .iter()
        .map(|redeem| TransactionOutput::new(100_000, pay_to_script_hash_script(redeem)));
    let tx = Transaction::new(
        1,
        inputs.collect(),
        outputs.collect(),
        0,
        SUBNETWORK_ID_NATIVE,
        0,
        vec![],
    );
    (tx, spent.collect())
}

#[test]
fn sequence_replay_waits_for_each_receipt_and_recovers_output_openings() {
    let (tx, spent) = probe(OpTrue);
    let accepting = hash(81);
    let mut session = Session::accepted(&tx, &spent, accepting, 2);
    let first_pending = session.run();
    let Err(Failure::Need(first)) = first_pending else {
        panic!("expected first sequence request, got {first_pending:?}");
    };
    let first = *first;
    assert_eq!(
        first,
        Request {
            accepting,
            transaction: tx.id(),
            input: 1,
            block: hash(BLOCKS[0]),
        }
    );

    let commitment = Hash::from_bytes(COMMITMENTS[0]);
    for wrong in [
        Request {
            accepting: hash(90),
            ..first
        },
        Request {
            transaction: hash(90),
            ..first
        },
        Request { input: 0, ..first },
        Request {
            block: hash(90),
            ..first
        },
    ] {
        assert_eq!(
            session.supply(wrong, commitment),
            Err(Failure::UnexpectedReply)
        );
    }
    assert!(matches!(session.run(), Err(Failure::Need(request)) if *request == first));
    session.supply(first, commitment).unwrap();

    let second_pending = session.run();
    let Err(Failure::Need(second)) = second_pending else {
        panic!("expected second sequence request, got {second_pending:?}");
    };
    let second = *second;
    assert_eq!(
        second,
        Request {
            block: hash(BLOCKS[1]),
            ..first
        }
    );
    assert_eq!(
        session.supply(first, commitment),
        Err(Failure::UnexpectedReply)
    );
    session
        .supply(second, Hash::from_bytes(COMMITMENTS[1]))
        .unwrap();

    let trace = session.run().unwrap();
    let openings: Vec<_> = trace
        .openings
        .iter()
        .filter_map(|opening| {
            opening
                .offset
                .map(|offset| (opening.input, offset, opening.bytes.as_slice()))
        })
        .collect();
    assert_eq!(
        openings,
        [
            (1, 36, COMMITMENTS[0].as_slice()),
            (1, 72, COMMITMENTS[1].as_slice())
        ]
    );
    for ((_, _, redeem), output) in openings.into_iter().zip(&tx.outputs) {
        assert_eq!(pay_to_script_hash_script(redeem), output.script_public_key);
    }
}

#[test]
fn sequence_replay_skips_unexecuted_lookups() {
    let (tx, spent) = probe(OpFalse);
    let trace = Session::accepted(&tx, &spent, hash(81), 0).run().unwrap();
    assert_eq!(trace.openings.len(), 2);
    assert!(
        trace
            .openings
            .iter()
            .all(|opening| opening.offset.is_none())
    );
}

#[test]
fn sequence_replay_limits_distinct_lookups() {
    let (tx, spent) = probe(OpTrue);
    let mut session = Session::accepted(&tx, &spent, hash(81), 1);
    let pending = session.run();
    let Err(Failure::Need(request)) = pending else {
        panic!("expected sequence request before reaching limit, got {pending:?}");
    };
    assert_eq!(request.block, hash(BLOCKS[0]));
    session
        .supply(*request, Hash::from_bytes(COMMITMENTS[0]))
        .unwrap();
    assert!(matches!(session.run(), Err(Failure::Limit)));
}

#[test]
fn paused_replay_does_not_block_an_independent_witness_or_publish_partial_vm_data() {
    use covenant_state_indexer::{
        live::{Admission, Budget, LiveIndex},
        witnesses,
    };
    let (tx, spent) = probe(OpTrue);
    // A second live instance reuses the revealed lock. The two successors
    // depend on facts that a UTXO-only observer cannot supply.
    let shared = TransactionOutpoint::new(hash(88), 0);
    let next = TransactionOutpoint::new(tx.id(), 0);
    let out = &tx.outputs[0];
    let mut live = LiveIndex::new(
        hash(83),
        [
            (shared, spent[1].clone()),
            (
                next,
                UtxoEntry::new(out.value, out.script_public_key.clone(), 2, false, None),
            ),
        ]
        .into(),
        Budget {
            bytes: 4096,
            max_script: 1024,
            grace_steps: 0,
        },
    );
    let mut session = Session::accepted(&tx, &spent, hash(81), 1);
    let Err(Failure::Need(req)) = session.run() else {
        panic!("expected a lookup")
    };
    let seen = witnesses(&tx, &spent).unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(live.offer(&seen[1].bytes), Admission::Stored);
    assert_eq!(
        live.get(&shared).unwrap().redeem,
        Some(seen[1].bytes.as_slice())
    );
    assert!(live.get(&next).unwrap().redeem.is_none());
    session
        .supply(*req, Hash::from_bytes(COMMITMENTS[0]))
        .unwrap();
    assert!(matches!(session.run(), Err(Failure::Limit)));
    assert!(live.get(&next).unwrap().redeem.is_none());
    assert_eq!(live.usage().missing_locks, 1);
}

#[test]
fn direct_script_audit_shares_the_resolver_and_skips_future_versions() {
    use kaspa_consensus_core::tx::ScriptPublicKey;
    let mut sig = vec![OpData32];
    sig.extend([31; 32]);
    let input = |i, args| {
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(hash(11), i),
            args,
            0,
            100,
        )
    };
    let tx = Transaction::new(
        1,
        vec![input(0, sig), input(1, vec![])],
        vec![TransactionOutput::new(
            20_000,
            pay_to_script_hash_script(&[OpTrue]),
        )],
        0,
        SUBNETWORK_ID_NATIVE,
        0,
        vec![],
    );
    let spent = [
        UtxoEntry::new(
            25_000,
            ScriptPublicKey::new(0, vec![OpChainblockSeqCommit, OpDrop, OpTrue].into()),
            1,
            false,
            None,
        ),
        UtxoEntry::new(
            25_000,
            ScriptPublicKey::new(
                kaspa_txscript::MAX_SCRIPT_PUBLIC_KEY_VERSION + 1,
                vec![OpFalse].into(),
            ),
            1,
            false,
            None,
        ),
    ];
    let base = Session::accepted(&tx, &spent, hash(81), 1).run().unwrap();
    assert_eq!((base.other_executed, base.unsupported_versions), (0, 0));
    let mut audit = Session::accepted(&tx, &spent, hash(81), 1).audit_inputs();
    let Err(Failure::Need(req)) = audit.run() else {
        panic!("expected direct lookup")
    };
    assert_eq!((req.input, req.block), (0, hash(31)));
    audit.supply(*req, hash(6)).unwrap();
    let trace = audit.run().unwrap();
    assert!(trace.openings.is_empty());
    assert_eq!((trace.other_executed, trace.unsupported_versions), (1, 1));
}
