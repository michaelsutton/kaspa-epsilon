//! Independent evaluator for already known openings. No metadata enters suggest_state.
use kaspa_script_patterns::suggest_state;
use silverscript_abi::{CompiledContractArtifact, template_hash};
use std::{collections::HashSet, env, error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let mut total = 0;
    let mut exact = 0;
    let mut abstained = 0;
    let mut distinct = HashSet::new();
    for path in env::args_os().skip(1) {
        let doc: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        let contracts = doc["sil_abi"]["contracts"]
            .as_object()
            .ok_or("expected an Argent artifact")?;
        for (name, contract) in contracts {
            let compiled: CompiledContractArtifact =
                serde_json::from_value(contract["compiled"].clone())?;
            total += 1;
            let script = compiled.bytecode;
            distinct.insert(script.clone());
            let proposal = suggest_state(&script);
            let span = compiled.state_span;
            let verdict = match proposal {
                Some(parts) => {
                    let start = parts.encoded.start;
                    let end = parts.encoded.end;
                    let digest = template_hash(&script[..start], &script[end..]);
                    if start == span.offset
                        && end - start == span.len
                        && digest == compiled.template_hash
                    {
                        exact += 1;
                        format!("exact span and hash, {} pushes", parts.pushes.len())
                    } else {
                        format!("mismatch, candidate {start}..{end}")
                    }
                }
                None if span.len == 0 => {
                    abstained += 1;
                    "no state declared, no candidate".into()
                }
                None => "missed state".into(),
            };
            println!(
                "{name:24} script {:5} B  state {:4} B  {verdict}",
                script.len(),
                span.len
            );
        }
    }
    if total == 0 {
        return Err("supply at least one artifact.json with compiled scripts".into());
    }
    let misses = total - exact - abstained;
    println!(
        "{total} records, {} distinct byte strings, {exact} records with matching spans and hashes, {abstained} stateless abstentions, {misses} discrepancies",
        distinct.len()
    );
    Ok(())
}
