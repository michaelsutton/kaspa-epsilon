//! Independent scoring of all claimed openings against the frozen live snapshot.
//! The evaluator uses no compiler, discovery code, or secret layout.
mod round;
use kaspa_txscript::{pay_to_script_hash_script, script_class::ScriptClass};
use round::{Frame, Prediction};
use std::{
    collections::{HashMap, HashSet},
    env,
    fs::File,
    io::{self, Read},
};

#[derive(Default, Debug, PartialEq, Eq, serde::Serialize)]
struct Coverage {
    rows: usize,
    distinct_locks: usize,
    sompi: u128,
    opened_rows: usize,
    opened_locks: usize,
    opened_sompi: u128,
}

fn score(frame: &Frame, answers: &Prediction) -> Result<Coverage, &'static str> {
    if frame.version != 1 || answers.version != 1 || frame.view != answers.view {
        return Err("wrong version or view");
    }
    let mut remaining = HashMap::new();
    let mut locks = HashSet::new();
    let mut opened = HashSet::new();
    let mut coverage = Coverage::default();
    for (point, u) in &frame.live {
        if ScriptClass::from_script(&u.script_public_key) != ScriptClass::ScriptHash
            || remaining.insert(point, u).is_some()
        {
            return Err("invalid P2SH snapshot");
        }
        locks.insert(&u.script_public_key);
        coverage.rows += 1;
        coverage.sompi += u128::from(u.amount);
    }
    for (point, answer) in &answers.rows {
        let u = remaining
            .remove(point)
            .ok_or("duplicate or unknown outpoint")?;
        if let Some(bytes) = answer {
            if pay_to_script_hash_script(bytes) != u.script_public_key {
                return Err("incorrect opening");
            }
            opened.insert(&u.script_public_key);
            coverage.opened_rows += 1;
            coverage.opened_sompi += u128::from(u.amount);
        }
    }
    if !remaining.is_empty() {
        return Err("incomplete prediction, use null to abstain");
    }
    coverage.distinct_locks = locks.len();
    coverage.opened_locks = opened.len();
    Ok(coverage)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = File::open(env::args_os().nth(1).ok_or("supply a frozen JSON frame")?)?;
    let frame: Frame = serde_json::from_reader(file)?;
    let mut reply = Vec::new();
    let limit = 1024 * 1024;
    io::stdin().lock().take(limit + 1).read_to_end(&mut reply)?;
    if reply.len() as u64 > limit {
        return Err("prediction exceeds 1 MiB".into());
    }
    let prediction: Prediction = serde_json::from_slice(&reply)?;
    println!("{}", serde_json::to_string(&score(&frame, &prediction)?)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaspa_consensus_core::{
        Hash,
        subnets::SUBNETWORK_ID_NATIVE,
        tx::{Transaction, TransactionOutpoint, UtxoEntry},
    };
    #[test]
    fn exact_byte_credit_is_per_row_and_distinct_lock() {
        let view = Hash::from_bytes([4; 32]);
        let p = TransactionOutpoint::new(view, 1);
        let q = TransactionOutpoint::new(view, 2);
        let coin =
            |amount| UtxoEntry::new(amount, pay_to_script_hash_script(&[81]), 1, false, None);
        let frame = Frame {
            version: 1,
            view,
            tx: Transaction::new(1, vec![], vec![], 0, SUBNETWORK_ID_NATIVE, 0, vec![]),
            spent: vec![],
            live: vec![(p, coin(70)), (q, coin(10))],
        };
        let mut answer = Prediction {
            version: 1,
            view,
            rows: vec![(p, Some(vec![81])), (q, None)],
        };
        assert_eq!(
            score(&frame, &answer).unwrap(),
            Coverage {
                rows: 2,
                distinct_locks: 1,
                sompi: 80,
                opened_rows: 1,
                opened_locks: 1,
                opened_sompi: 70
            }
        );
        answer.rows[1].1 = Some(vec![81]);
        let both = score(&frame, &answer).unwrap();
        assert_eq!(
            (both.opened_rows, both.opened_locks, both.opened_sompi),
            (2, 1, 80)
        );
        answer.rows[1].1 = Some(vec![82]);
        assert_eq!(score(&frame, &answer), Err("incorrect opening"));
        answer.rows[1] = (p, None);
        assert_eq!(score(&frame, &answer), Err("duplicate or unknown outpoint"));
        answer.rows.pop();
        assert!(score(&frame, &answer).is_err());
        answer.view = Hash::from_bytes([9; 32]);
        assert_eq!(score(&frame, &answer), Err("wrong version or view"));
    }
}
