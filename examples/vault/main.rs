//! Controlled cases for live protected state. Inputs are generated SilverScript sources.
mod fixture;
mod receive;
mod reliability;
mod reserve;
use covenant_state_indexer::observe;
use kaspa_consensus_core::tx::{TransactionOutpoint, UtxoEntry};
use kaspa_script_patterns::suggest_state;
use reserve::{Admission, Reserve, Snapshot};
use std::{env, fs};

fn main() {
    let mut args = env::args_os().skip(1);
    let account = fs::read_to_string(args.next().expect("Account.sil path")).unwrap();
    let vault = fs::read_to_string(args.next().expect("Vault.sil path")).unwrap();
    exercise("Account.use", fixture::rotate(&account, [0x33; 32]), true);
    exercise("Vault.receive", receive::receive(&vault), false);
}

fn exercise(label: &str, case: fixture::Rotation, changes: bool) {
    let fixture::Rotation {
        tx,
        spent,
        old_script,
        new_script,
        state,
    } = case;
    let id = spent[0].covenant_id.unwrap();
    let before = tx.inputs[0].previous_outpoint;
    let old = Snapshot::from([(before, spent[0].clone())]);
    let current = TransactionOutpoint::new(tx.id(), 1);
    let output = &tx.outputs[1];
    let after = Snapshot::from([(
        current,
        UtxoEntry::new(
            output.value,
            output.script_public_key.clone(),
            1,
            false,
            output.covenant.as_ref().map(|b| b.covenant_id),
        ),
    )]);
    assert_eq!(after[&current].covenant_id, Some(id));
    let observed = observe(&tx, &spent).expect("P2SH replay");
    reliability::check(
        label,
        &old,
        &after,
        &observed,
        &old_script,
        &new_script,
        &state,
    );
    let mut protected = Reserve::new(8192, [id]);
    assert_eq!(protected.offer(&old, &old_script), Admission::Present);
    protected.reconcile(&after);
    assert_eq!(protected.get(&after, before), None);
    assert_eq!(protected.get(&after, current).is_none(), changes);
    for opening in &observed {
        protected.offer(&after, &opening.bytes);
    }
    let script = protected.get(&after, current).expect("successor opening");
    let layout = suggest_state(script).expect("inline state");
    assert_eq!(script, new_script);
    assert_eq!(&script[layout.encoded], state);
    assert_eq!(old_script != new_script, changes);
    if changes {
        assert!(
            observed
                .iter()
                .any(|o| o.input == 0 && o.offset.is_some() && o.bytes == new_script)
        );
    } else {
        assert!(output.value > spent[0].amount);
    }

    // A second instance starts with only ledger commitments. Treat all answers as untrusted.
    let mut cold = Reserve::new(script.len(), [id]);
    assert_eq!(cold.get(&after, current), None);
    let mut wrong = script.to_vec();
    wrong[0] ^= 1;
    assert_eq!(cold.offer(&after, &wrong), Admission::Unrelated);
    assert_eq!(cold.offer(&after, script), Admission::Present);
    for i in 0..1024_u32 {
        assert_eq!(cold.offer(&after, &i.to_le_bytes()), Admission::Unrelated);
        assert_eq!(cold.get(&after, current), Some(script));
    }
    assert_eq!(cold.used(), script.len());
    cold.reconcile(&Snapshot::new());
    assert_eq!(cold.used(), 0);
    println!(
        "{label}: {} B script, {} B encoded state, {} pushes, {} -> {} sompi, {}. Cold lookup recovered from second instance.",
        script.len(),
        state.len(),
        layout.pushes.len(),
        spent[0].amount,
        output.value,
        if changes { "new lock" } else { "same lock" }
    );
}
