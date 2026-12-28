//! Local read model. The adapter must supply one coherent view and decide
//! when it is current enough to serve. No peer is consulted by a read.
use crate::{LiveRow, live::LiveIndex};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::script_class::ScriptClass;
use std::collections::HashSet;

#[derive(Debug, PartialEq, Eq)]
pub enum QueryError {
    ViewChanged,
    PageTooLarge,
    Duplicate,
    WrongCovenant,
    InconsistentRow,
}

/// None means absent from this P2SH projection. A present row with no
/// redeem script is an explicitly unresolved live output.
pub fn get_at(
    index: &LiveIndex,
    expected: Hash,
    point: TransactionOutpoint,
) -> Result<Option<LiveRow<'_>>, QueryError> {
    if expected != index.view() {
        return Err(QueryError::ViewChanged);
    }
    Ok(index.get(&point))
}

#[derive(Debug)]
pub enum Enriched<'a> {
    P2sh(LiveRow<'a>),
    OutsideProjection(TransactionOutpoint, &'a UtxoEntry),
}

#[derive(Debug)]
pub struct Page<'a> {
    pub view: Hash,
    pub rows: Vec<Enriched<'a>>,
}

/// Preserve the order and cardinality of a page from a trusted node.
/// The node owns paging and its continuation. This join cannot certify
/// completeness or establish membership outside the P2SH projection.
pub fn enrich<'a>(
    index: &'a LiveIndex,
    expected: Hash,
    covenant: Hash,
    entries: &'a [(TransactionOutpoint, UtxoEntry)],
    max_rows: usize,
) -> Result<Page<'a>, QueryError> {
    use QueryError::*;
    if index.view() != expected {
        return Err(ViewChanged);
    }
    if entries.len() > max_rows {
        return Err(PageTooLarge);
    }
    let mut seen = HashSet::new();
    let mut rows = Vec::with_capacity(entries.len());
    for (point, entry) in entries {
        if entry.covenant_id != Some(covenant) {
            return Err(WrongCovenant);
        }
        if !seen.insert(*point) {
            return Err(Duplicate);
        }
        rows.push(match index.get(point) {
            Some(row) if row.entry == entry => Enriched::P2sh(row),
            None if ScriptClass::from_script(&entry.script_public_key)
                != ScriptClass::ScriptHash =>
            {
                Enriched::OutsideProjection(*point, entry)
            }
            _ => return Err(InconsistentRow),
        });
    }
    Ok(Page {
        view: expected,
        rows,
    })
}
