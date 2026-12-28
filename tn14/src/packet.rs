//! Normalize both RPC sources without trusting output-only or ID-only views.
use anyhow::{Context, Result, ensure};
use kaspa_consensus_core::{
    Hash,
    hashing::tx::hash,
    tx::{Transaction, UtxoEntry},
};
use kaspa_rpc_core::RpcOptionalTransaction;
use kaspa_txscript::script_class::ScriptClass;

#[derive(Debug)]
pub struct Packet {
    pub accepting: Hash,
    pub containing: Option<Hash>,
    pub tx: Transaction,
    pub spent: Vec<UtxoEntry>,
}

impl Packet {
    pub fn decode(accepting: Hash, raw: RpcOptionalTransaction) -> Result<Self> {
        let meta = raw
            .verbose_data
            .as_ref()
            .context("transaction metadata unavailable")?;
        let expected_id = meta.transaction_id.context("missing transaction id")?;
        let expected_hash = meta.hash.context("missing full transaction hash")?;
        let containing = meta.block_hash;
        let spent = raw
            .inputs
            .iter()
            .enumerate()
            .map(|(i, input)| {
                let entry = input
                    .verbose_data
                    .as_ref()
                    .and_then(|v| v.utxo_entry.as_ref())
                    .with_context(|| format!("missing populated input {i}"))?;
                Ok(UtxoEntry::try_from(entry.clone())?)
            })
            .collect::<Result<Vec<_>>>()?;
        let tx = Transaction::try_from(raw)?;
        ensure!(tx.id() == expected_id, "transaction ID mismatch");
        ensure!(hash(&tx) == expected_hash, "transaction hash mismatch");
        ensure!(tx.inputs.len() == spent.len(), "input alignment");
        Ok(Self {
            accepting,
            containing,
            tx,
            spent,
        })
    }
    pub fn p2sh_count(&self) -> usize {
        self.spent
            .iter()
            .filter(|entry| {
                ScriptClass::from_script(&entry.script_public_key) == ScriptClass::ScriptHash
            })
            .count()
    }
    pub fn check_same(&self, other: &Self) -> Result<()> {
        ensure!(
            self.accepting == other.accepting && self.tx == other.tx && self.spent == other.spent,
            "RPC transaction or spent entries differ"
        );
        if let (Some(a), Some(b)) = (self.containing, other.containing) {
            ensure!(a == b, "containing block mismatch");
        }
        Ok(())
    }
}
