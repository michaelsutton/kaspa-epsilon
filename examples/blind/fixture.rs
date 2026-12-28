use std::hash::{BuildHasher, RandomState};

use kaspa_consensus_core::Hash;
use kaspa_consensus_core::constants::SOMPI_PER_KASPA;
use kaspa_consensus_core::subnets::SUBNETWORK_ID_NATIVE;
use kaspa_consensus_core::tx::{
    CovenantBinding, ScriptPublicKey, Transaction, TransactionInput, TransactionOutpoint,
    TransactionOutput, UtxoEntry,
};
use kaspa_txscript::opcodes::codes::{OpDrop, OpTrue};
use kaspa_txscript::script_builder::ScriptBuilder;
use kaspa_txscript::{pay_to_script_hash_script, pay_to_script_hash_signature_script};
use silverscript_abi::{SilAbiArtifact, encode_contract_entry_sig_script};
use silverscript_lang::compiler::compile_to_sil_abi_artifact;

const COUNTER: &str = r#"
    contract Counter(int initX, byte[2] initY) {
        int x = initX;
        byte[2] y = initY;

        entry main() {
            validateOutputState(0, State {x: x + 1, y: byte[_](0x3412)});
        }
    }
"#;

pub struct Case {
    pub tx: Transaction,
    pub spent: Vec<UtxoEntry>,
    pub expected: Vec<Vec<u8>>,
}

fn compile_counter(value: i64, tag: [u8; 2]) -> SilAbiArtifact {
    compile_to_sil_abi_artifact(COUNTER, &[value.into(), tag.to_vec().into()])
        .expect("compile counter fixture")
}

pub fn build(value: i64) -> Case {
    assert!(
        (1..=1000).contains(&value),
        "counter value outside fixture range"
    );
    let old_counter = compile_counter(value, [0x01, 0x02]);
    let entry = encode_contract_entry_sig_script(&old_counter, "Counter", "main", &[])
        .expect("encode counter invocation");
    let old_script = old_counter.contracts["Counter"].compiled.bytecode.clone();
    let new_counter = compile_counter(value + 1, [0x34, 0x12]);
    let new_script = new_counter.contracts["Counter"].compiled.bytecode.clone();
    let signature_script = pay_to_script_hash_signature_script(old_script.clone(), entry)
        .expect("push spent counter script");

    let nonce = RandomState::new().hash_one(value).to_le_bytes();
    let opaque_script = ScriptBuilder::new()
        .add_data(&nonce)
        .expect("push unrelated output nonce")
        .add_op(OpDrop)
        .expect("drop unrelated output nonce")
        .add_op(OpTrue)
        .expect("finish unrelated redeem script")
        .drain();

    let old_spk = pay_to_script_hash_script(&old_script);
    let new_spk = pay_to_script_hash_script(&new_script);
    let covenant_id = Hash::from_bytes([0xc1; 32]);
    let outputs = vec![
        TransactionOutput::with_covenant(
            SOMPI_PER_KASPA,
            new_spk.clone(),
            Some(CovenantBinding::new(1, covenant_id)),
        ),
        TransactionOutput::new(SOMPI_PER_KASPA, old_spk.clone()),
        TransactionOutput::new(SOMPI_PER_KASPA, new_spk),
        TransactionOutput::new(SOMPI_PER_KASPA, pay_to_script_hash_script(&opaque_script)),
    ];
    let inputs = vec![
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(Hash::from_bytes([1; 32]), 0),
            vec![],
            0,
            5,
        ),
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(Hash::from_bytes([2; 32]), 0),
            signature_script,
            0,
            5,
        ),
    ];
    let spent = vec![
        UtxoEntry::new(
            3 * SOMPI_PER_KASPA + 100_000,
            ScriptPublicKey::new(0, vec![OpTrue].into()),
            0,
            false,
            None,
        ),
        UtxoEntry::new(SOMPI_PER_KASPA, old_spk, 0, false, Some(covenant_id)),
    ];
    Case {
        tx: Transaction::new(1, inputs, outputs, 0, SUBNETWORK_ID_NATIVE, 0, vec![]),
        spent,
        expected: vec![new_script.clone(), old_script, new_script, opaque_script],
    }
}
