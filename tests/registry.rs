//! Live lookup exercise only. A three-byte push encodes a toy role and two
//! fields. We use real P2SH locks but simulate the registry transitions.
use covenant_state_indexer::live::{Admission, Budget, Delta, LiveIndex};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint as Point, UtxoEntry},
};
use kaspa_txscript::pay_to_script_hash_script;

#[derive(Clone, Copy)]
enum Rule {
    Accounts,
    Names,
}
use Rule::*;

#[derive(Debug, PartialEq)]
enum Evidence {
    Account(Point),
    Deed(Point),
    Pending(Point),
    Range(Point),
    Unknown,
    Conflict,
}
use Evidence::*;

// One immutable read. No inference from nearby rows or from a scan miss.
// The unresolved count describes other possible matches independently.
fn scan(index: &LiveIndex, covenant: Hash, rule: Rule, key: u8) -> (Evidence, usize) {
    let mut found = Unknown;
    let mut unresolved = 0;
    for row in index
        .rows()
        .filter(|r| r.entry.covenant_id == Some(covenant))
    {
        let p = row.outpoint;
        let candidate = match (rule, row.redeem) {
            (Accounts, Some([3, b'A', s, _])) => (*s == key).then_some(Account(p)),
            (Accounts, Some([3, b'F', lo, hi])) if lo <= hi => {
                (*lo <= key && key <= *hi).then_some(Range(p))
            }
            (Names, Some([3, b'D', k, _])) => (*k == key).then_some(Deed(p)),
            (Names, Some([3, b'P', k, _])) => (*k == key).then_some(Pending(p)),
            (Names, Some([3, b'G', lo, hi])) if lo < hi => {
                (*lo < key && key < *hi).then_some(Range(p))
            }
            _ => {
                unresolved += 1;
                continue;
            }
        };
        if let Some(hit) = candidate {
            found = if found == Unknown { hit } else { Conflict };
        }
    }
    (found, unresolved)
}

type Coin = (Point, UtxoEntry);
fn id(n: u8) -> Hash {
    Hash::from_bytes([n; 32])
}

fn coin(n: u8, covenant: Hash, bytes: &[u8]) -> Coin {
    (
        Point::new(id(n), 0),
        UtxoEntry::new(
            1,
            pay_to_script_hash_script(bytes),
            1,
            false,
            Some(covenant),
        ),
    )
}

fn snapshot(rows: &[Coin]) -> LiveIndex {
    LiveIndex::new(
        id(1),
        rows.iter().cloned().collect(),
        Budget {
            bytes: 1024,
            max_script: 4,
            grace_steps: 0,
        },
    )
}

#[test]
fn find_the_account_through_initialization_rotation_and_rollback() {
    let c = id(90);
    let whole = [3, b'F', 0, 255];
    let left = [3, b'F', 0, 39];
    let right = [3, b'F', 41, 255];
    let first = [3, b'A', 40, 7];
    let next = [3, b'A', 40, 8];
    let initial = coin(10, c, &whole);
    let account = coin(12, c, &first);
    let rotated = coin(14, c, &next);
    let mut index = snapshot(std::slice::from_ref(&initial));
    index.offer(&whole);
    assert_eq!(scan(&index, c, Accounts, 40), (Range(initial.0), 0));

    let split = Delta {
        from: id(1),
        to: id(2),
        removed: vec![initial],
        added: vec![coin(11, c, &left), account.clone(), coin(13, c, &right)],
    };
    index.apply(&split).unwrap();
    index.offer(&left);
    index.offer(&right);
    assert_eq!(scan(&index, c, Accounts, 40), (Unknown, 1));
    assert_eq!(scan(&index, c, Accounts, 39), (Range(split.added[0].0), 1));
    assert_eq!(index.offer(&whole), Admission::Unanchored);
    assert_eq!(index.offer(&first), Admission::Stored);
    assert_eq!(index.view(), id(2));
    assert_eq!(scan(&index, c, Accounts, 40), (Account(account.0), 0));

    let rotation = Delta {
        from: id(2),
        to: id(3),
        removed: vec![account.clone()],
        added: vec![rotated.clone()],
    };
    index.apply(&rotation).unwrap();
    index.offer(&next);
    assert_eq!(scan(&index, c, Accounts, 40), (Account(rotated.0), 0));
    assert_eq!(scan(&index, c, Accounts, 41), (Range(split.added[2].0), 0));

    index.apply(&rotation.reverse()).unwrap();
    assert_eq!(scan(&index, c, Accounts, 40), (Unknown, 1));
    index.offer(&first);
    assert_eq!(scan(&index, c, Accounts, 40), (Account(account.0), 0));
    index.apply(&split.reverse()).unwrap();
    index.offer(&whole);
    assert_eq!(
        scan(&index, c, Accounts, 40),
        (Range(split.removed[0].0), 0)
    );
}

#[test]
fn a_name_at_a_gap_boundary_needs_its_own_evidence() {
    let c = id(80);
    let gap = [3, b'G', 10, 40];
    let pending = [3, b'P', 40, 5];
    let deed = [3, b'D', 10, 6];
    let mut index = snapshot(&[
        coin(1, c, &gap),
        coin(2, c, &pending),
        coin(3, c, &deed),
        coin(4, id(81), &deed),
    ]);
    index.offer(&gap);
    index.offer(&deed);
    assert_eq!(scan(&index, c, Names, 10), (Deed(Point::new(id(3), 0)), 1));
    assert_eq!(scan(&index, c, Names, 39), (Range(Point::new(id(1), 0)), 1));
    assert_eq!(scan(&index, c, Names, 40), (Unknown, 1));
    index.offer(&pending);
    assert_eq!(
        scan(&index, c, Names, 40),
        (Pending(Point::new(id(2), 0)), 0)
    );
    assert_eq!(scan(&index, c, Names, 70), (Unknown, 0));
}

#[test]
fn never_choose_between_incompatible_live_witnesses() {
    let c = id(90);
    let singleton = [3, b'F', 0, 0];
    let account = [3, b'A', 0, 9];
    let mut index = snapshot(&[coin(1, c, &singleton), coin(2, c, &account)]);
    index.offer(&singleton);
    assert_eq!(
        scan(&index, c, Accounts, 0),
        (Range(Point::new(id(1), 0)), 1)
    );
    index.offer(&account);
    assert_eq!(scan(&index, c, Accounts, 0), (Conflict, 0));
}
