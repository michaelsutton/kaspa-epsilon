//! Two independent applications consume a single synthetic service receipt.
//! This fixture exercises only settlement. It does not construct a proof.
use kaspa_consensus_core::{
    Hash,
    constants::SOMPI_PER_KASPA as KAS,
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{
        CovenantBinding, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
        UtxoEntry,
    },
};
use kaspa_txscript::{
    pay_to_script_hash_script as lock, pay_to_script_hash_signature_script as witness,
};
use silverscript_abi::encode_contract_entry_sig_script as call;
use silverscript_lang::compiler::compile_to_sil_abi_artifact as compile;

// Method tag from the generated OutputLog and Receipt contracts, used by the builder only.
pub const METHOD: [u8; 32] = [
    0xfa, 0x53, 0x86, 0x6d, 0x95, 0x31, 0x86, 0xa8, 0x4f, 0x95, 0xef, 0x0a, 0x7a, 0xf6, 0x6c, 0x07,
    0x69, 0x33, 0x98, 0xd6, 0x19, 0x95, 0xa3, 0xea, 0xb2, 0x82, 0x97, 0xeb, 0x08, 0x2c, 0xc6, 0x26,
];

pub fn build(app: &str, receipt: &str, mismatch: bool) -> (Transaction, Vec<UtxoEntry>) {
    let service = [0x21u8; 32];
    let target = [0x22u8; 32];
    let digest = [0x23u8; 32];
    let other = [0x24u8; 32];
    let log = |d: [u8; 32]| compile(app, &[service.to_vec().into(), d.to_vec().into()]).unwrap();
    let old = log([0; 32]);
    let actor = compile(
        receipt,
        &[
            1i64.into(),
            target.to_vec().into(),
            vec![0x25u8; 32].into(),
            digest.to_vec().into(),
        ],
    )
    .unwrap();
    let frame = [&METHOD[..], b"cairo", &digest, &[1u8]].concat();

    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    let mut spent = Vec::new();
    for (i, id) in [target, service, other].into_iter().enumerate() {
        let mut claim = digest;
        if mismatch && i == 2 {
            claim[0] ^= 1;
        }
        let (artifact, name, entry, arg) = if id == service {
            (&actor, "Receipt", "verify", frame.clone())
        } else {
            let next = log(claim);
            outputs.push(TransactionOutput::with_covenant(
                KAS,
                lock(&next.contracts["OutputLog"].compiled.bytecode),
                Some(CovenantBinding::new(i as u16, Hash::from_bytes(id))),
            ));
            (&old, "OutputLog", "record", claim.to_vec())
        };
        let args = call(artifact, name, entry, &[arg.into()]).unwrap();
        let redeem = artifact.contracts[name].compiled.bytecode.clone();
        spent.push(UtxoEntry::new(
            KAS,
            lock(&redeem),
            0,
            false,
            Some(Hash::from_bytes(id)),
        ));
        inputs.push(TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(Hash::from_bytes([i as u8 + 1; 32]), 0),
            witness(redeem, args).unwrap(),
            0,
            10,
        ));
    }
    let refund = kaspa_consensus_core::tx::ScriptPublicKey::new(
        0,
        vec![kaspa_txscript::opcodes::codes::OpTrue].into(),
    );
    outputs.push(TransactionOutput::new(KAS - 100_000, refund));
    (
        Transaction::new(1, inputs, outputs, 0, SUBNETWORK_ID_NATIVE, 0, vec![]),
        spent,
    )
}
