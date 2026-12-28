//! Fixture producer. The compiler output is local to this process.
#[path = "blind/fixture.rs"]
mod fixture;
#[path = "round/frame.rs"]
mod round;
use kaspa_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use std::{env, io};

fn main() {
    let value = env::args()
        .nth(1)
        .unwrap_or_else(|| "5".into())
        .parse()
        .expect("initial counter 1..1000");
    let fixture::Case {
        tx,
        spent,
        expected,
    } = fixture::build(value);
    assert_eq!(expected.len(), tx.outputs.len());
    let live = tx
        .outputs
        .iter()
        .enumerate()
        .map(|(i, out)| {
            (
                TransactionOutpoint::new(tx.id(), i as u32),
                UtxoEntry::new(
                    out.value,
                    out.script_public_key.clone(),
                    1,
                    false,
                    out.covenant.as_ref().map(|b| b.covenant_id),
                ),
            )
        })
        .collect();
    // A single synthetic checkpoint. In this exercise the transaction ID
    // names the frame. An actual virtual view needs its own unique token.
    let frame = round::Frame {
        version: 1,
        view: tx.id(),
        tx,
        spent,
        live,
    };
    serde_json::to_writer(io::stdout().lock(), &frame).unwrap();
}
