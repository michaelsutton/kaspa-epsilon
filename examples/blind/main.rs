//! Run with cargo run --locked --example blind
mod fixture;

use covenant_state_indexer::{observe, resolve, witnesses};
use kaspa_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use std::collections::HashMap;

fn main() {
    run(5, true);
}

fn run(value: i64, print: bool) {
    let fixture::Case {
        tx,
        spent,
        expected,
    } = fixture::build(value);

    // This adapter is the only part of the experiment that knows the scenario.
    // Treat the four outputs as live at a synthetic post-transaction checkpoint.
    let live: HashMap<_, _> = tx
        .outputs
        .iter()
        .enumerate()
        .map(|(i, output)| {
            let key = TransactionOutpoint::new(tx.id(), i as u32);
            let utxo = UtxoEntry::new(
                output.value,
                output.script_public_key.clone(),
                1,
                false,
                output.covenant.as_ref().map(|c| c.covenant_id),
            );
            (key, utxo)
        })
        .collect();

    // No source, layout hints, offsets, expected bytes or future spend cross this call.
    let witness_only = witnesses(&tx, &spent).expect("populated inputs");
    let reuse = resolve(&live, witness_only.iter().map(|o| o.bytes.as_slice()));
    let observations = observe(&tx, &spent).expect("VM replay");
    let mut rows = resolve(&live, observations.iter().map(|o| o.bytes.as_slice()));
    rows.sort_by_key(|r| r.outpoint.index);

    // Only after prediction do we consult the answer key.
    let successor = &expected[0];
    assert!(tx.inputs.iter().all(|i| {
        !i.signature_script
            .windows(successor.len())
            .any(|w| w == successor)
    }));
    assert_eq!(
        reuse
            .iter()
            .filter(|r| r.redeem.is_some())
            .map(|r| r.outpoint.index)
            .collect::<Vec<_>>(),
        [1]
    );
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows[0].entry.script_public_key,
        rows[2].entry.script_public_key
    );
    assert_ne!(rows[0].entry.covenant_id, rows[2].entry.covenant_id);
    for row in &rows {
        let index = row.outpoint.index as usize;
        assert_eq!(
            row.redeem,
            (index != 3).then_some(expected[index].as_slice())
        );
        if print {
            let evidence = match row.redeem {
                None => "unresolved".into(),
                Some(script) => {
                    let origin = observations.iter().find(|o| o.bytes == script).unwrap();
                    match origin.offset {
                        None => format!("input {} witness", origin.input),
                        Some(pc) => {
                            format!("input {} executed OpBlake2b at byte {pc}", origin.input)
                        }
                    }
                }
            };
            let binding = if row.entry.covenant_id.is_some() {
                "bound"
            } else {
                "plain"
            };
            println!("output {index}  {binding}  {evidence}");
        }
    }
    let count = rows.iter().filter(|r| r.redeem.is_some()).count();
    let reused = reuse.iter().filter(|r| r.redeem.is_some()).count();
    if print {
        println!(
            "Live outputs: {reused}/{} by witness reuse, {count}/{} including executed hash operands.",
            live.len(),
            live.len()
        );
    }
}

#[test]
fn multiple_initial_states() {
    for value in [1, 5, 127, 128, 255, 1000] {
        run(value, false);
    }
}
