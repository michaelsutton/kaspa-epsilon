//! Small model of a separate reserve for operator-selected live covenants.
//! The byte limit only counts the script payloads. No production eviction policy.
use kaspa_consensus_core::{
    Hash,
    tx::{ScriptPublicKey, TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::pay_to_script_hash_script;
use std::collections::{HashMap, HashSet};

pub type Snapshot = HashMap<TransactionOutpoint, UtxoEntry>;

#[derive(Debug, PartialEq, Eq)]
pub enum Admission {
    Unrelated,
    Full,
    Present,
}

pub struct Reserve {
    limit: usize,
    protected: HashSet<Hash>,
    scripts: HashMap<ScriptPublicKey, Vec<u8>>,
}

impl Reserve {
    pub fn new(limit: usize, protected: impl IntoIterator<Item = Hash>) -> Self {
        Self {
            limit,
            protected: protected.into_iter().collect(),
            scripts: HashMap::new(),
        }
    }

    /// The ledger supplies the entire view. An arriving peer answer cannot add a row.
    /// Drop the last reference immediately here to exercise the tightest budget.
    pub fn reconcile(&mut self, live: &Snapshot) {
        let keys: HashSet<_> = live
            .values()
            .filter(|u| u.covenant_id.is_some_and(|id| self.protected.contains(&id)))
            .map(|u| &u.script_public_key)
            .collect();
        self.scripts.retain(|spk, _| keys.contains(spk));
    }

    pub fn offer(&mut self, live: &Snapshot, bytes: &[u8]) -> Admission {
        let key = pay_to_script_hash_script(bytes);
        if !live.values().any(|u| {
            u.script_public_key == key
                && u.covenant_id.is_some_and(|id| self.protected.contains(&id))
        }) {
            return Admission::Unrelated;
        }
        if self.scripts.contains_key(&key) {
            return Admission::Present;
        }
        if bytes.len() > self.limit - self.used() {
            return Admission::Full;
        }
        self.scripts.insert(key, bytes.to_vec());
        Admission::Present
    }

    pub fn get(&self, live: &Snapshot, point: TransactionOutpoint) -> Option<&[u8]> {
        let entry = live.get(&point)?;
        self.scripts
            .get(&entry.script_public_key)
            .map(Vec::as_slice)
    }

    pub fn used(&self) -> usize {
        self.scripts.values().map(Vec::len).sum()
    }
}

#[test]
fn protected_locks_share_bytes_and_exhaustion_is_visible() {
    use Admission::*;
    use kaspa_consensus_core::Hash;
    let id = Hash::from_bytes([1; 32]);
    let point = |n| TransactionOutpoint::new(id, n);
    let entry = |bytes: &[u8], covenant| {
        UtxoEntry::new(1, pay_to_script_hash_script(bytes), 1, false, covenant)
    };
    let mut live = Snapshot::from([
        (point(0), entry(b"a", Some(id))),
        (point(1), entry(b"a", Some(id))),
        (point(2), entry(b"b", Some(id))),
        (point(3), entry(b"c", None)),
    ]);
    let mut store = Reserve::new(1, [id]);
    assert_eq!(store.offer(&live, b"a"), Present);
    assert_eq!(store.offer(&live, b"b"), Full);
    assert_eq!(store.offer(&live, b"c"), Unrelated);
    live.remove(&point(0));
    store.reconcile(&live);
    assert_eq!(store.get(&live, point(0)), None);
    assert_eq!(store.get(&live, point(1)), Some(&b"a"[..]));
    live.remove(&point(1));
    store.reconcile(&live);
    assert_eq!(store.used(), 0);
    assert_eq!(store.offer(&live, b"a"), Unrelated);
    assert_eq!(store.offer(&live, b"b"), Present);
}
