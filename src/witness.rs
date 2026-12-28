//! A witness-only baseline, independent of contract execution and chain lookups.
use crate::Opening;
use kaspa_consensus_core::{
    hashing::sighash::SigHashReusedValuesUnsync,
    tx::{PopulatedTransaction, Transaction, UtxoEntry},
};
use kaspa_txscript::{
    EngineCtx, EngineFlags, TxScriptEngine, caches::Cache, parse_script, pay_to_script_hash_script,
    script_class::ScriptClass,
};

/// Extract committed P2SH witnesses from a populated, accepted transaction.
/// A matching lock proves a byte opening only. It provides no assertion about
/// transaction validity or downstream authorization. Malformed inputs abstain.
pub fn witnesses(tx: &Transaction, spent: &[UtxoEntry]) -> Result<Vec<Opening>, String> {
    if tx.inputs.len() != spent.len() {
        return Err("witness input count mismatch".into());
    }
    let cache = Cache::new(1);
    let reused = SigHashReusedValuesUnsync::new();
    let ctx = EngineCtx::new(&cache).with_reused(&reused);
    let mut out = Vec::new();
    'input: for (index, (input, entry)) in tx.inputs.iter().zip(spent).enumerate() {
        if ScriptClass::from_script(&entry.script_public_key) != ScriptClass::ScriptHash {
            continue;
        }
        let mut last = None;
        for op in parse_script::<PopulatedTransaction<'_>, SigHashReusedValuesUnsync>(
            &input.signature_script,
        ) {
            let Ok(op) = op else {
                continue 'input;
            };
            if !op.is_push_opcode() {
                continue 'input;
            }
            last = Some(op);
        }
        let Some(op) = last else {
            continue;
        };
        // Ask txscript to decode only the final push, including numeric short forms.
        let mut decoder = TxScriptEngine::new(ctx, EngineFlags::default());
        if decoder.execute_opcode(op).is_err() {
            continue;
        }
        let stack = decoder.stacks();
        let Some(bytes) = stack.dstack.last().map(|x| x.as_slice()) else {
            continue;
        };
        if pay_to_script_hash_script(bytes) == entry.script_public_key {
            out.push(Opening {
                input: index,
                offset: None,
                bytes: bytes.to_vec(),
            });
        }
    }
    Ok(out)
}
