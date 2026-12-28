use std::collections::HashSet;

use kaspa_consensus_core::{
    hashing::sighash::SigHashReusedValuesUnsync,
    tx::{PopulatedTransaction, Transaction, UtxoEntry, VerifiableTransaction},
};
use kaspa_txscript::{
    EngineCtx, TxScriptEngine,
    caches::Cache,
    covenants::CovenantsContext,
    opcodes::{
        codes::{OpBlake2b, OpTxInputScriptSigSubstr},
        deserialize_next_opcode,
    },
    parse_script, pay_to_script_hash_script,
    script_class::ScriptClass,
};
use kaspa_txscript_errors::TxScriptError;

use crate::{Opening, Trace, WitnessRead};

pub(crate) fn replay<const TRACK_READS: bool>(
    tx: &Transaction,
    spent: &[UtxoEntry],
) -> Result<Trace, String> {
    run::<TRACK_READS>(tx, spent, None, Default::default(), false)
}

pub(crate) fn run<const TRACK_READS: bool>(
    tx: &Transaction,
    spent: &[UtxoEntry],
    mut lookup: Option<&mut crate::sequence::Lookup<'_>>,
    profile: crate::sequence::EngineProfile,
    audit: bool,
) -> Result<Trace, String> {
    if tx.inputs.len() != spent.len() {
        return Err(format!(
            "expected {} spent entries, got {}",
            tx.inputs.len(),
            spent.len()
        ));
    }

    let populated = PopulatedTransaction::new(tx, spent.to_vec());
    let covenants = CovenantsContext::from_tx(&populated).map_err(|err| err.to_string())?;
    let cache = Cache::new(1_024);
    let reused = SigHashReusedValuesUnsync::new();
    let ctx = EngineCtx::new(&cache)
        .with_reused(&reused)
        .with_covenants_ctx(&covenants);
    let flags = profile.flags;
    let ctx = (profile.configure)(ctx);

    let targets: HashSet<_> = tx
        .outputs
        .iter()
        .map(|output| &output.script_public_key)
        .filter(|script| ScriptClass::from_script(script) == ScriptClass::ScriptHash)
        .collect();
    let mut trace = Trace::default();

    for (index, (input, entry)) in populated.populated_inputs().enumerate() {
        let is_p2sh = ScriptClass::from_script(&entry.script_public_key) == ScriptClass::ScriptHash;
        if !is_p2sh && !audit {
            continue;
        }
        if entry.script_public_key.version() > kaspa_txscript::MAX_SCRIPT_PUBLIC_KEY_VERSION {
            trace.unsupported_versions += 1;
            continue;
        }

        let ctx = if let Some(access) = lookup.as_deref_mut() {
            access.input = index;
            ctx.with_seq_commit_accessor_opt(Some(access))
        } else {
            ctx
        };
        TxScriptEngine::from_transaction_input_with_script_units_limit(
            &populated,
            input,
            index,
            entry,
            ctx,
            flags,
            input.compute_commit.allowed_script_units(),
        )
        .execute()
        .map_err(|err| format!("input {index} failed script validation: {err}"))?;

        if !is_p2sh {
            trace.other_executed += 1;
            continue;
        }
        let replay_error =
            |err: TxScriptError| format!("input {index} failed script replay: {err}");
        let mut vm =
            TxScriptEngine::from_transaction_input(&populated, input, index, entry, ctx, flags);
        let mut pushes = parse_script(&input.signature_script).peekable();
        let redeem_script = loop {
            let opcode = pushes
                .next()
                .unwrap_or(Err(TxScriptError::EmptyStack))
                .map_err(replay_error)?;
            if !opcode.is_push_opcode() {
                return Err(replay_error(TxScriptError::SignatureScriptNotPushOnly));
            }
            if pushes.peek().is_none() {
                // Decode the final push in isolation and leave the arguments on the replay stack.
                let mut witness = TxScriptEngine::new(ctx, flags);
                witness.execute_opcode(opcode).map_err(replay_error)?;
                break witness
                    .stacks()
                    .dstack
                    .last()
                    .ok_or_else(|| replay_error(TxScriptError::EmptyStack))?
                    .as_slice()
                    .to_vec();
            }
            vm.execute_opcode(opcode).map_err(replay_error)?;
        };

        let mut offset = 0;
        let mut code = redeem_script.iter();
        while let Some(opcode) = deserialize_next_opcode(&mut code) {
            let opcode = opcode.map_err(replay_error)?;
            if TRACK_READS && opcode.value() == OpTxInputScriptSigSubstr && vm.is_executing() {
                let stacks = vm.stacks();
                let [.., idx, start, end] = stacks.dstack else {
                    return Err(replay_error(TxScriptError::EmptyStack));
                };
                let number = |item: &kaspa_txscript::StackEntry| -> Result<usize, String> {
                    let value =
                        kaspa_txscript::deserialize_i64(item.as_slice()).map_err(replay_error)?;
                    usize::try_from(value).map_err(|_| "invalid witness range".to_owned())
                };
                trace.reads.push(WitnessRead {
                    reader: index,
                    offset,
                    source: number(idx)?,
                    range: number(start)?..number(end)?,
                });
            }
            if opcode.value() == OpBlake2b && vm.is_executing() && !targets.is_empty() {
                let stacks = vm.stacks();
                let bytes = stacks
                    .dstack
                    .last()
                    .ok_or_else(|| replay_error(TxScriptError::EmptyStack))?
                    .as_slice();
                if targets.contains(&pay_to_script_hash_script(bytes)) {
                    trace.openings.push(Opening {
                        input: index,
                        offset: Some(offset),
                        bytes: bytes.to_vec(),
                    });
                }
            }

            vm.execute_opcode(opcode).map_err(replay_error)?;
            // Measure bytes consumed by the VM parser, including length prefixes.
            offset = redeem_script.len() - code.len();
        }
        trace.openings.push(Opening {
            input: index,
            offset: None,
            bytes: redeem_script,
        });
    }

    Ok(trace)
}
