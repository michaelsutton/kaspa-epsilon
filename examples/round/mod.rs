mod frame;
pub use frame::Frame;
use kaspa_consensus_core::{Hash, tx::TransactionOutpoint};
use serde::{Deserialize, Serialize};
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prediction {
    pub version: u32,
    pub view: Hash,
    /// One row per outpoint. None is explicit abstention.
    pub rows: Vec<(TransactionOutpoint, Option<Vec<u8>>)>,
}
