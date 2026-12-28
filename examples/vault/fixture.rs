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
use silverscript_abi::{SilAbiArtifact, encode_contract_entry_sig_script};
use silverscript_lang::compiler::compile_to_sil_abi_artifact;

pub struct Rotation {
    pub tx: Transaction,
    pub spent: Vec<UtxoEntry>,
    pub old_script: Vec<u8>,
    pub new_script: Vec<u8>,
    pub state: Vec<u8>,
}

fn compile_account(source: &str, controller: [u8; 32]) -> SilAbiArtifact {
    compile_to_sil_abi_artifact(source, &[controller.to_vec().into()])
        .expect("compile Account fixture")
}

pub fn rotate(source: &str, next_id: [u8; 32]) -> Rotation {
    let account_id = Hash::from_bytes([0xa1; 32]);
    let controller_id = [0xc1; 32];
    assert_ne!(next_id, [0; 32], "next controller must be nonzero");
    assert_ne!(
        next_id, controller_id,
        "rotation must change the controller"
    );

    let old_account = compile_account(source, controller_id);
    let new_account = compile_account(source, next_id);
    let entry = encode_contract_entry_sig_script(
        &old_account,
        "Account",
        "use",
        &[next_id.to_vec().into()],
    )
    .expect("encode Account.use invocation");
    let old_script = old_account.contracts["Account"].compiled.bytecode.clone();
    let new_compiled = &new_account.contracts["Account"].compiled;
    let new_script = new_compiled.bytecode.clone();
    let span = &new_compiled.state_span;
    let state = new_script[span.offset..span.offset + span.len].to_vec();
    let signature_script = pay_to_script_hash_signature_script(old_script.clone(), entry)
        .expect("push spent Account script");

    // The controller input stands in for the controller covenant in this Account script test.
    let anyone_can_spend = ScriptPublicKey::new(0, vec![OpTrue].into());
    let inputs = vec![
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(Hash::from_bytes([1; 32]), 0),
            signature_script,
            0,
            5,
        ),
        TransactionInput::new_with_compute_budget(
            TransactionOutpoint::new(Hash::from_bytes([2; 32]), 0),
            vec![],
            0,
            5,
        ),
    ];
    let outputs = vec![
        TransactionOutput::new(SOMPI_PER_KASPA, anyone_can_spend.clone()),
        TransactionOutput::with_covenant(
            SOMPI_PER_KASPA,
            pay_to_script_hash_script(&new_script),
            Some(CovenantBinding::new(0, account_id)),
        ),
    ];
    let spent = vec![
        UtxoEntry::new(
            SOMPI_PER_KASPA,
            pay_to_script_hash_script(&old_script),
            0,
            false,
            Some(account_id),
        ),
        UtxoEntry::new(
            SOMPI_PER_KASPA + 100_000,
            anyone_can_spend,
            0,
            false,
            Some(Hash::from_bytes(controller_id)),
        ),
    ];

    Rotation {
        tx: Transaction::new(1, inputs, outputs, 0, SUBNETWORK_ID_NATIVE, 0, vec![]),
        spent,
        old_script,
        new_script,
        state,
    }
}
