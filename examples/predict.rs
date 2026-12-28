//! Example competitor. No fixture loader, compiler call, or answer key.
mod round;
use covenant_state_indexer::{observe, resolve, witnesses};
use round::{Frame, Prediction};
use std::{env, io};

fn main() {
    let frame: Frame = serde_json::from_reader(io::stdin().lock()).expect("read local frame");
    assert_eq!(frame.version, 1);
    let candidates = match env::args().nth(1).as_deref() {
        Some("witness") => witnesses(&frame.tx, &frame.spent),
        Some("replay") => observe(&frame.tx, &frame.spent),
        _ => panic!("expected witness or replay"),
    }
    .expect("observe fixture");
    let live = frame.live.into_iter().collect();
    let mut rows: Vec<_> = resolve(&live, candidates.iter().map(|o| o.bytes.as_slice()))
        .into_iter()
        .map(|r| (r.outpoint, r.redeem.map(<[u8]>::to_vec)))
        .collect();
    rows.sort_by_key(|r| (r.0.transaction_id, r.0.index));
    serde_json::to_writer(
        io::stdout().lock(),
        &Prediction {
            version: 1,
            view: frame.view,
            rows,
        },
    )
    .unwrap();
}
