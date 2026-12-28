//! Incremental view of P2SH outputs. The adapter supplies a coherent, trusted
//! snapshot and net changes for exactly this projection. Peers supply only bytes.
mod checkpoint;
use crate::LiveRow;
use kaspa_consensus_core::{
    Hash,
    tx::{ScriptPublicKey, TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::{pay_to_script_hash_script, script_class::ScriptClass};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Accounting limit on unique retained openings. Each record costs its
/// script length plus a fixed charge. Ledger rows are accounted separately.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    pub bytes: usize,
    pub max_script: usize,
    /// Count successful transitions including rollbacks, independent of wall time.
    pub grace_steps: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Stored,
    Known,
    Unanchored,
    TooLarge,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeError {
    WrongView,
    UnchangedView,
    MissingOrDifferentEntry,
    DuplicateRemoval,
    DuplicateAddition,
    Occupied,
    OutsideProjection,
    Exhausted,
}

/// A trusted net delta between two adapter-defined views. Identifiers must
/// describe the complete view. A selected-chain sink alone may be ambiguous.
#[derive(Debug, Clone)]
pub struct Delta {
    pub from: Hash,
    pub to: Hash,
    pub removed: Vec<(TransactionOutpoint, UtxoEntry)>,
    pub added: Vec<(TransactionOutpoint, UtxoEntry)>,
}

impl Delta {
    pub fn reverse(&self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            removed: self.added.clone(),
            added: self.removed.clone(),
        }
    }
}

#[derive(Default)]
struct Slot {
    refs: usize,
    opening: Option<Box<[u8]>>,
    expiry: Option<(u64, u64)>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Usage {
    pub live_rows: usize,
    pub live_locks: usize,
    pub missing_locks: usize,
    pub grace_locks: usize,
    pub charged_bytes: usize,
    pub script_bytes: usize,
}

/// An experiment parameter, not a claim about allocator or database overhead.
/// A nonzero charge also bounds the number of grace records for tiny scripts.
const RECORD_CHARGE: usize = 64;

pub struct LiveIndex {
    view: Hash,
    step: u64,
    sequence: u64,
    budget: Budget,
    charged: usize,
    rows: HashMap<TransactionOutpoint, UtxoEntry>,
    slots: HashMap<ScriptPublicKey, Slot>,
    expiry: BTreeMap<(u64, u64), ScriptPublicKey>,
}

fn in_projection(entry: &UtxoEntry) -> bool {
    ScriptClass::from_script(&entry.script_public_key) == ScriptClass::ScriptHash
}

impl LiveIndex {
    /// Non-P2SH entries in a full snapshot are ignored. Subsequent deltas
    /// must already be projected so an adapter mistake is immediately visible.
    pub fn new(
        view: Hash,
        mut live: HashMap<TransactionOutpoint, UtxoEntry>,
        budget: Budget,
    ) -> Self {
        live.retain(|_, u| in_projection(u));
        live.shrink_to_fit();
        let mut slots = HashMap::<_, Slot>::new();
        for u in live.values() {
            slots.entry(u.script_public_key.clone()).or_default().refs += 1;
        }
        Self {
            view,
            step: 0,
            sequence: 0,
            budget,
            charged: 0,
            rows: live,
            slots,
            expiry: BTreeMap::new(),
        }
    }

    pub fn view(&self) -> Hash {
        self.view
    }

    fn row<'a>(&'a self, point: TransactionOutpoint, entry: &'a UtxoEntry) -> LiveRow<'a> {
        LiveRow {
            outpoint: point,
            entry,
            redeem: self.slots[&entry.script_public_key].opening.as_deref(),
        }
    }

    pub fn get(&self, point: &TransactionOutpoint) -> Option<LiveRow<'_>> {
        self.rows.get(point).map(|entry| self.row(*point, entry))
    }

    pub fn rows(&self) -> impl Iterator<Item = LiveRow<'_>> {
        self.rows
            .iter()
            .map(|(&point, entry)| self.row(point, entry))
    }

    pub fn usage(&self) -> Usage {
        Usage {
            live_rows: self.rows.len(),
            live_locks: self.slots.len() - self.expiry.len(),
            missing_locks: self.slots.values().filter(|s| s.opening.is_none()).count(),
            grace_locks: self.expiry.len(),
            charged_bytes: self.charged,
            script_bytes: self
                .slots
                .values()
                .filter_map(|s| s.opening.as_ref())
                .map(|b| b.len())
                .sum(),
        }
    }

    fn check(&self, d: &Delta) -> Result<(), ChangeError> {
        use ChangeError::*;
        if d.from != self.view {
            return Err(WrongView);
        }
        if d.to == d.from {
            return Err(UnchangedView);
        }
        self.step.checked_add(1).ok_or(Exhausted)?;
        self.sequence
            .checked_add(d.removed.len() as u64)
            .ok_or(Exhausted)?;
        let mut removed = HashSet::new();
        for (key, old) in &d.removed {
            if !removed.insert(*key) {
                return Err(DuplicateRemoval);
            }
            if self.rows.get(key) != Some(old) {
                return Err(MissingOrDifferentEntry);
            }
        }
        let mut added = HashSet::new();
        for (key, new) in &d.added {
            if !in_projection(new) {
                return Err(OutsideProjection);
            }
            if !added.insert(*key) {
                return Err(DuplicateAddition);
            }
            if self.rows.contains_key(key) && !removed.contains(key) {
                return Err(Occupied);
            }
        }
        Ok(())
    }
    /// Validate the complete batch before changing any state. A caller
    /// providing a rollback sends the inverse ledger change, never cache data.
    pub fn apply(&mut self, d: &Delta) -> Result<(), ChangeError> {
        self.check(d)?;
        self.step += 1;
        // Account for new references first. An unchanged lock survives an
        // outpoint replacement even if the grace period is zero.
        for (_, new) in &d.added {
            let slot = self.slots.entry(new.script_public_key.clone()).or_default();
            if let Some(deadline) = slot.expiry.take() {
                self.expiry.remove(&deadline);
            }
            slot.refs += 1;
        }
        for (point, old) in &d.removed {
            self.rows.remove(point);
            let key = &old.script_public_key;
            let slot = self.slots.get_mut(key).expect("checked row has slot");
            slot.refs -= 1;
            if slot.refs == 0 {
                if slot.opening.is_some() && self.budget.grace_steps > 0 {
                    self.sequence += 1;
                    let deadline = (
                        self.step.saturating_add(self.budget.grace_steps),
                        self.sequence,
                    );
                    slot.expiry = Some(deadline);
                    self.expiry.insert(deadline, key.clone());
                } else {
                    self.discard(key);
                }
            }
        }
        for (point, new) in &d.added {
            self.rows.insert(*point, new.clone());
        }
        while self
            .expiry
            .first_key_value()
            .is_some_and(|((at, _), _)| *at <= self.step)
        {
            self.discard_first();
        }
        self.view = d.to;
        // Do not let map capacity track the largest historical UTXO set.
        if self.rows.capacity() / 4 > self.rows.len().max(16) {
            self.rows.shrink_to_fit();
        }
        if self.slots.capacity() / 4 > self.slots.len().max(16) {
            self.slots.shrink_to_fit();
        }
        Ok(())
    }

    fn discard(&mut self, key: &ScriptPublicKey) {
        let slot = self.slots.remove(key).expect("retiring slot exists");
        debug_assert_eq!(slot.refs, 0);
        if let Some(data) = slot.opening {
            self.charged -= RECORD_CHARGE + data.len();
        }
    }

    fn discard_first(&mut self) {
        let (_, key) = self.expiry.pop_first().expect("grace entry");
        self.discard(&key);
    }

    /// All opening sources use this verification path. A candidate can
    /// satisfy other live rows sharing the same lock, but cannot create one.
    /// Live data wins over grace. This baseline keeps the first live answers
    /// admitted and makes exhaustion visible. It implements no economic ranking.
    pub fn offer(&mut self, bytes: &[u8]) -> Admission {
        self.admit(bytes)
    }

    // Borrowed candidates copy only on admission. A decoded checkpoint
    // already owns its buffers and can transfer each one without a second
    // full image of the cache during restore.
    fn admit(&mut self, bytes: impl AsRef<[u8]> + Into<Box<[u8]>>) -> Admission {
        use Admission::*;
        let len = bytes.as_ref().len();
        if len > self.budget.max_script {
            return TooLarge;
        }
        let key = pay_to_script_hash_script(bytes.as_ref());
        let Some(slot) = self.slots.get(&key).filter(|s| s.refs != 0) else {
            return Unanchored;
        };
        if slot.opening.is_some() {
            return Known;
        }
        let cost = RECORD_CHARGE + len;
        if cost > self.budget.bytes {
            return Full;
        }
        let mut need = cost.saturating_sub(self.budget.bytes - self.charged);
        if need > 0 {
            // Avoid destroying a grace record for an offer we cannot fit.
            for k in self.expiry.values() {
                need = need
                    .saturating_sub(RECORD_CHARGE + self.slots[k].opening.as_ref().unwrap().len());
                if need == 0 {
                    break;
                }
            }
            if need != 0 {
                return Full;
            }
            while cost > self.budget.bytes - self.charged {
                self.discard_first();
            }
        }
        self.slots.get_mut(&key).unwrap().opening = Some(bytes.into());
        self.charged += cost;
        Stored
    }
}
