use kaspa_consensus_core::{
    Hash,
    constants::SOMPI_PER_KASPA,
    subnets::SUBNETWORK_ID_NATIVE,
    tx::{
        CovenantBinding, ScriptPublicKey, Transaction, TransactionInput, TransactionOutpoint,
        TransactionOutput, UtxoEntry,
    },
};
use kaspa_txscript::{
    opcodes::codes::OpTrue, pay_to_script_hash_script, pay_to_script_hash_signature_script,
};
use silverscript_abi::encode_contract_entry_sig_script;
use silverscript_lang::compiler::compile_to_sil_abi_artifact;

use super::fixture::Rotation;

pub fn receive(source: &str) -> Rotation {
    let deposit = SOMPI_PER_KASPA;
    let vault = compile_to_sil_abi_artifact(
        source,
        &[
            vec![0x31u8; 32].into(),
            vec![0x32u8; 32].into(),
            (deposit as i64).into(),
        ],
    )
    .expect("compile receive Vault fixture");
    let compiled = &vault.contracts["Vault"].compiled;
    let old_script = compiled.bytecode.clone();
    let span = &compiled.state_span;
    let state = old_script[span.offset..span.offset + span.len].to_vec();
    let entry = encode_contract_entry_sig_script(&vault, "Vault", "receive", &[])
        .expect("encode Vault.receive invocation");
    let signature_script = pay_to_script_hash_signature_script(old_script.clone(), entry)
        .expect("push spent Vault script");

    let vault_id = Hash::from_bytes([0xa2; 32]);
    let vault_spk = pay_to_script_hash_script(&old_script);
    let funding_spk = ScriptPublicKey::new(0, vec![OpTrue].into());
    let inputs = vec![
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(Hash::from_bytes([3; 32]), 0),
            signature_script,
            0,
            5,
        ),
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(Hash::from_bytes([4; 32]), 0),
            vec![],
            0,
            5,
        ),
    ];
    let outputs = vec![
        TransactionOutput::new(SOMPI_PER_KASPA, funding_spk.clone()),
        TransactionOutput::with_covenant(
            SOMPI_PER_KASPA + deposit,
            vault_spk.clone(),
            Some(CovenantBinding::new(0, vault_id)),
        ),
    ];
    let spent = vec![
        UtxoEntry::new(SOMPI_PER_KASPA, vault_spk, 0, false, Some(vault_id)),
        UtxoEntry::new(
            SOMPI_PER_KASPA + deposit + 100_000,
            funding_spk,
            0,
            false,
            None,
        ),
    ];

    Rotation {
        tx: Transaction::new(1, inputs, outputs, 0, SUBNETWORK_ID_NATIVE, 0, vec![]),
        spent,
        new_script: old_script.clone(),
        old_script,
        state,
    }
}
