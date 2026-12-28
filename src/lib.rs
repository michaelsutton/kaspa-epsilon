//! Offline P2SH state discovery. The caller supplies ledger truth, not the extractor.
//! The observer sees only the transaction and its ordered spent entries.
pub mod fetch;
pub mod live;
pub mod query;
mod replay;
pub mod sequence;
mod witness;
pub use witness::witnesses;

use kaspa_consensus_core::tx::{ScriptPublicKey, Transaction, TransactionOutpoint, UtxoEntry};
use kaspa_txscript::{pay_to_script_hash_script, script_class::ScriptClass};
use std::collections::HashMap;

/// Where a script was seen in a single populated transaction.
/// A hash operand is evidence of bytes, not of a particular output authorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    pub input: usize,
    /// Byte offset of an executed OpBlake2b in the redeem script.
    /// None denotes the spent P2SH input's own revealed redeem script.
    pub offset: Option<usize>,
    pub bytes: Vec<u8>,
}

/// Offline replay is deliberately all-or-nothing. An error means discovery
/// was inconclusive. Never use it to decide whether to apply a ledger update.
pub fn observe(tx: &Transaction, spent: &[UtxoEntry]) -> Result<Vec<Opening>, String> {
    replay::replay::<false>(tx, spent).map(|t| t.openings)
}

/// An executed read in a P2SH script. This alone says nothing about why
/// the bytes were read or how they affected authorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WitnessRead {
    pub reader: usize,
    pub offset: usize,
    pub source: usize,
    pub range: std::ops::Range<usize>,
}

#[derive(Debug, Default)]
pub struct Trace {
    pub openings: Vec<Opening>,
    pub reads: Vec<WitnessRead>,
    /// Only populated when the caller opts into a full input audit.
    pub other_executed: usize,
    pub unsupported_versions: usize,
}

/// Like observe, also retain executed signature-script slice reads.
pub fn trace(tx: &Transaction, spent: &[UtxoEntry]) -> Result<Trace, String> {
    replay::replay::<true>(tx, spent)
}

/// A row borrows identity and amount from the caller's current ledger snapshot.
/// Several outpoints may share the same script bytes.
#[derive(Debug)]
pub struct LiveRow<'a> {
    pub outpoint: TransactionOutpoint,
    pub entry: &'a UtxoEntry,
    pub redeem: Option<&'a [u8]>,
}

impl LiveRow<'_> {
    /// An optional structural hint. The verified script remains independently available.
    pub fn state_candidate(&self) -> Option<kaspa_script_patterns::StateCandidate> {
        kaspa_script_patterns::suggest_state(self.redeem?)
    }
}

/// Join a batch of proposed scripts against a snapshot, regardless of their
/// source. Never use a source's claimed outpoint, value, or covenant binding.
/// This scan is an experimental reference for a later incremental index.
pub fn resolve<'a>(
    live: &'a HashMap<TransactionOutpoint, UtxoEntry>,
    candidates: impl IntoIterator<Item = &'a [u8]>,
) -> Vec<LiveRow<'a>> {
    let by_lock: HashMap<ScriptPublicKey, _> = candidates
        .into_iter()
        .map(|bytes| (pay_to_script_hash_script(bytes), bytes))
        .collect();

    live.iter()
        .filter(|(_, entry)| {
            ScriptClass::from_script(&entry.script_public_key) == ScriptClass::ScriptHash
        })
        .map(|(&outpoint, entry)| LiveRow {
            outpoint,
            entry,
            redeem: by_lock.get(&entry.script_public_key).copied(),
        })
        .collect()
}
