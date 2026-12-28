use covenant_state_indexer::live::{Admission, Budget, Delta, LiveIndex};
use kaspa_consensus_core::{
    Hash,
    tx::{TransactionOutpoint, UtxoEntry},
};
use kaspa_txscript::pay_to_script_hash_script;
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Coin {
    number: u8,
    amount: u64,
    binding: Option<u8>,
    redeem: &'static [u8],
}

impl Coin {
    fn outpoint(&self) -> TransactionOutpoint {
        TransactionOutpoint::new(hash(self.number), 0)
    }

    fn entry(&self) -> UtxoEntry {
        UtxoEntry::new(
            self.amount,
            pay_to_script_hash_script(self.redeem),
            u64::from(self.number),
            false,
            self.binding.map(hash),
        )
    }
}

fn hash(number: u8) -> Hash {
    Hash::from_bytes([number; 32])
}

fn snapshot(coins: &[Coin]) -> HashMap<TransactionOutpoint, UtxoEntry> {
    coins
        .iter()
        .map(|coin| (coin.outpoint(), coin.entry()))
        .collect()
}

fn transition(from: u8, to: u8, previous: &[Coin], next: &[Coin]) -> Delta {
    let difference = |a: &[Coin], b: &[Coin]| {
        a.iter()
            .filter(|coin| !b.iter().any(|other| coin.number == other.number))
            .map(|coin| (coin.outpoint(), coin.entry()))
            .collect::<Vec<_>>()
    };
    Delta {
        from: hash(from),
        to: hash(to),
        removed: difference(previous, next),
        added: difference(next, previous),
    }
}

fn assert_view(index: &LiveIndex, view: u8, coins: &[Coin], revealed: &[&[u8]]) {
    assert_eq!(index.view(), hash(view));
    let rows: Vec<_> = index.rows().collect();
    let by_point: HashMap<_, _> = rows.iter().map(|row| (row.outpoint, row)).collect();
    assert_eq!(rows.len(), coins.len());
    assert_eq!(by_point.len(), coins.len());
    for coin in coins {
        let point = coin.outpoint();
        let expected_redeem = revealed.contains(&coin.redeem).then_some(coin.redeem);
        let row = by_point[&point];
        assert_eq!(
            (row.entry, row.redeem),
            (&coin.entry(), expected_redeem),
            "{point}"
        );
        let row = index.get(&point).unwrap();
        assert_eq!(
            (row.outpoint, row.entry, row.redeem),
            (point, &coin.entry(), expected_redeem)
        );
    }
}

#[test]
fn cold_snapshot_and_hot_index_converge_with_current_peer_openings() {
    // Distinct redeem scripts, each pushing a number, dropping it, then pushing true.
    const SHARED: &[u8] = &[0x51, 0x75, 0x51];
    const SPENT: &[u8] = &[0x52, 0x75, 0x51];
    const WITHHELD: &[u8] = &[0x53, 0x75, 0x51];
    const BRANCH: &[u8] = &[0x54, 0x75, 0x51];
    const FORK: &[u8] = &[0x55, 0x75, 0x51];
    const WRONG: &[u8] = &[0x56, 0x75, 0x51];

    let left = Coin {
        number: 1,
        amount: 55,
        binding: Some(41),
        redeem: SHARED,
    };
    let right = Coin {
        number: 2,
        amount: 78,
        binding: Some(42),
        redeem: SHARED,
    };
    let spent = Coin {
        number: 3,
        amount: 110,
        binding: None,
        redeem: SPENT,
    };
    let withheld = Coin {
        number: 4,
        amount: 22,
        binding: Some(43),
        redeem: WITHHELD,
    };
    let branch = Coin {
        number: 5,
        amount: 31,
        binding: None,
        redeem: BRANCH,
    };
    let fork = Coin {
        number: 6,
        amount: 45,
        binding: None,
        redeem: FORK,
    };

    let initial = [left, right, spent];
    let current = [right, withheld, branch];
    let reorganized = [left, right, withheld, fork];

    let budget = Budget {
        bytes: 4_096,
        max_script: 64,
        grace_steps: 2,
    };
    let mut hot = LiveIndex::new(hash(90), snapshot(&initial), budget);
    assert_eq!(hot.offer(SHARED), Admission::Stored);
    assert_view(&hot, 90, &initial, &[SHARED]);

    hot.apply(&transition(90, 91, &initial, &current)).unwrap();
    assert_view(&hot, 91, &current, &[SHARED]);
    let mut cold = LiveIndex::new(hash(91), snapshot(&current), budget);
    assert_view(&cold, 91, &current, &[]);
    assert_eq!(cold.offer(SHARED), Admission::Stored);

    for index in [&mut hot, &mut cold] {
        assert_eq!(index.offer(WRONG), Admission::Unanchored);
        assert_eq!(index.offer(SPENT), Admission::Unanchored);
        assert!(index.get(&spent.outpoint()).is_none());
        assert_eq!(index.offer(BRANCH), Admission::Stored);
        assert_view(index, 91, &current, &[SHARED, BRANCH]);
    }

    let reorg = transition(91, 92, &current, &reorganized);
    for index in [&mut hot, &mut cold] {
        index.apply(&reorg).unwrap();
        assert_eq!(index.offer(BRANCH), Admission::Unanchored);
        assert!(index.get(&branch.outpoint()).is_none());
        assert_view(index, 92, &reorganized, &[SHARED]);

        assert_eq!(index.offer(FORK), Admission::Stored);
        assert_view(index, 92, &reorganized, &[SHARED, FORK]);
        assert_eq!(index.offer(WITHHELD), Admission::Stored);
        assert_view(index, 92, &reorganized, &[SHARED, FORK, WITHHELD]);
    }
}
