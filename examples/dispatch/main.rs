mod fixture;
use covenant_state_indexer::{observe, resolve, trace};
use kaspa_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use kaspa_script_patterns::suggest_frame;
use std::{env, fs};

fn main() {
    let mut args = env::args_os().skip(1);
    let app = fs::read_to_string(args.next().expect("OutputLog.sil path")).unwrap();
    let receipt = fs::read_to_string(args.next().expect("Receipt.sil path")).unwrap();
    let (tx, spent) = fixture::build(&app, &receipt, false);
    let observed = trace(&tx, &spent).expect("matching receipt");
    // Compare a client asking for live state with and without optional read tracking.
    let plain = observe(&tx, &spent).unwrap();
    assert_eq!(plain, observed.openings);
    let live = tx
        .outputs
        .iter()
        .enumerate()
        .map(|(i, o)| {
            (
                TransactionOutpoint::new(tx.id(), i as u32),
                UtxoEntry::new(
                    o.value,
                    o.script_public_key.clone(),
                    1,
                    false,
                    o.covenant.as_ref().map(|b| b.covenant_id),
                ),
            )
        })
        .collect();
    let rows = resolve(&live, plain.iter().map(|o| o.bytes.as_slice()));
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| r.redeem.is_some() && r.state_candidate().is_some())
    );
    assert_eq!(rows[0].redeem, rows[1].redeem);
    assert_ne!(rows[0].entry.covenant_id, rows[1].entry.covenant_id);
    println!(
        "Default observation opened 2/2 live P2SH outputs (1 shared lock). Diagnostic tracing preserved the same openings."
    );
    let mut candidates = Vec::new();
    for read in &observed.reads {
        if read.source == read.reader || read.range.start != 0 {
            continue;
        }
        let shared = observed.reads.iter().any(|other| {
            other.reader == read.source && other.source == read.source && other.range == read.range
        });
        if !shared {
            continue;
        }
        let prefix = &tx.inputs[read.source].signature_script[read.range.clone()];
        if let Some(frame) = suggest_frame(prefix) {
            println!(
                "input {} at byte {} and input {} both read input {}'s first {} B",
                read.reader,
                read.offset,
                read.source,
                read.source,
                prefix.len()
            );
            candidates.push((read.reader, read.source, *frame.tag));
        }
    }
    assert_eq!(
        candidates,
        [(0, 1, fixture::METHOD), (2, 1, fixture::METHOD)]
    );
    assert_ne!(spent[0].covenant_id, spent[2].covenant_id);
    assert_eq!(
        tx.outputs[0].script_public_key,
        tx.outputs[1].script_public_key
    );
    for index in [0, 2] {
        assert!(observed.openings.iter().any(|o| o.input == index
            && o.offset.is_some()
            && kaspa_txscript::pay_to_script_hash_script(&o.bytes)
                == tx.outputs[0].script_public_key));
    }
    let (bad, spent) = fixture::build(&app, &receipt, true);
    let err = trace(&bad, &spent).expect_err("a different claim must fail");
    assert!(err.contains("input 2 failed script validation"), "{err}");
    println!(
        "Two callers, one self-read, shared successor bytes under distinct covenant IDs. Negative control rejected at input 2."
    );
}
