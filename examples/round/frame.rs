//! Local checkpoint format for the public, script-level exercise.
//! One frame contains exactly one frozen view. No source, labels, or future spend.
use kaspa_consensus_core::{
    Hash,
    tx::{Transaction, TransactionOutpoint, UtxoEntry},
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub version: u32,
    pub view: Hash,
    pub tx: Transaction,
    pub spent: Vec<UtxoEntry>,
    pub live: Vec<(TransactionOutpoint, UtxoEntry)>,
}
