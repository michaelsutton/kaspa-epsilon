//! Constructed transaction, never submitted. The commitment comes from TN14.
use crate::{context::Commitments, packet::Packet};
use anyhow::{Result, ensure};
use kaspa_consensus_core::{
    Hash,
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{
        SignableTransaction, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
        UtxoEntry,
    },
};
use kaspa_grpc_client::GrpcClient;
use kaspa_rpc_core::{RpcOptionalTransaction, api::rpc::RpcApi};
use kaspa_txscript::{
    opcodes::codes::{
        OpBlake2b, OpCat, OpChainblockSeqCommit, OpData1, OpData2, OpData4, OpData32, OpDrop,
        OpEqual, OpFalse, OpTrue, OpTxOutputSpk,
    },
    pay_to_script_hash_script as lock, pay_to_script_hash_signature_script as witness,
};

pub(crate) fn fixture(target: Hash, root: Hash) -> Result<(RpcOptionalTransaction, Vec<u8>)> {
    // Build the complete version-0 P2SH lock, including the version prefix.
    // Its digest commits to a script constructed from the queried header.
    let mut code = vec![
        OpData4, 0, 0, OpBlake2b, OpData32, OpData1, OpData32, OpData32,
    ];
    code.extend(target.as_bytes());
    code.extend([
        OpChainblockSeqCommit,
        OpCat,
        OpData2,
        OpDrop,
        OpTrue,
        OpCat,
        OpBlake2b,
        OpCat,
        OpData1,
        OpEqual,
        OpCat,
        OpFalse,
        OpTxOutputSpk,
        OpEqual,
    ]);
    let mut expected = vec![OpData32];
    expected.extend(root.as_bytes());
    expected.extend([OpDrop, OpTrue]);
    let spent = UtxoEntry::new(120_000, lock(&code), 1, false, None);
    let input = TransactionInput::new_with_compute_budget(
        TransactionOutpoint::new(Hash::from_bytes([0x7e; 32]), 0),
        witness(code, vec![])?,
        0,
        100,
    );
    let tx = Transaction::new(
        1,
        vec![input],
        vec![TransactionOutput::new(110_000, lock(&expected))],
        0,
        SUBNETWORK_ID_NATIVE,
        0,
        vec![],
    );
    Ok((
        RpcOptionalTransaction::from(&SignableTransaction::with_entries(tx, vec![spent])),
        expected,
    ))
}

pub async fn run(client: &GrpcClient, target: Hash) -> Result<()> {
    // Use the current sink only to choose a real header for a synthetic input.
    // No claim of consensus acceptance. No containing block is supplied.
    let header = client.get_block(target, false).await?.header;
    ensure!(header.hash == target, "fixture header mismatch");
    let (raw, expected) = fixture(target, header.accepted_id_merkle_root)?;
    let packet = Packet::decode(Hash::from_bytes([0xab; 32]), raw)?;
    ensure!(packet.containing.is_none(), "fixture unexpectedly located");
    let (trace, requests) = Commitments::new(client).trace(&packet, false).await?;
    ensure!(
        requests == 1
            && trace
                .openings
                .iter()
                .any(|o| o.input == 0 && o.offset.is_some() && o.bytes == expected),
        "wrong recovered opening"
    );
    println!(
        "synthetic P2SH control, real TN14 header: no containing hash, one direct lookup, resumed, {}-byte successor verified",
        expected.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use covenant_state_indexer::sequence::{Failure, Session};
    #[test]
    fn by_block_needs_only_the_referenced_header_and_populated_entries() {
        let id = Hash::from_bytes([12; 32]);
        let (mut raw, _) = fixture(id, id).unwrap();
        let p = Packet::decode(Hash::from_bytes([44; 32]), raw.clone()).unwrap();
        assert!(p.containing.is_none());
        let mut s = Session::accepted(&p.tx, &p.spent, p.accepting, 1);
        let Err(Failure::Need(req)) = s.run() else {
            panic!("expected lookup")
        };
        assert_eq!((req.input, req.block), (0, id));
        s.supply(*req, id).unwrap();
        assert_eq!(s.run().unwrap().openings.len(), 2);
        raw.inputs[0].verbose_data = None;
        assert!(Packet::decode(id, raw).is_err());
    }
    #[test]
    fn successor_lock_is_enforced_by_the_script() {
        let id = |n| Hash::from_bytes([n; 32]);
        let (raw, expected) = fixture(id(3), id(4)).unwrap();
        let p = Packet::decode(id(1), raw).unwrap();
        let run = |root| {
            let mut probe = Session::accepted(&p.tx, &p.spent, p.accepting, 1);
            let Err(Failure::Need(req)) = probe.run() else {
                panic!("no lookup")
            };
            assert_eq!(req.block, id(3));
            probe.supply(*req, root).unwrap();
            probe.run()
        };
        let ok = run(id(4)).unwrap();
        assert!(
            ok.openings
                .iter()
                .any(|o| o.offset.is_some() && o.bytes == expected)
        );
        assert!(matches!(run(id(5)), Err(Failure::Invalid(_))));
    }
    #[test]
    fn witness_body_must_also_match() {
        let id = Hash::from_bytes([12; 32]);
        let (mut raw, _) = fixture(id, id).unwrap();
        raw.inputs[0].signature_script.as_mut().unwrap()[1] ^= 1;
        assert!(Packet::decode(id, raw).is_err());
    }
}
