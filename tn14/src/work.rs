//! Local post-decode work limits for the development probe.
//! The gRPC client has already decoded this response. A production transport
//! needs its own wire and expanded-size caps before it allocates the page.
use anyhow::{Result, ensure};
use kaspa_rpc_core::RpcOptionalTransaction;

const TX_LIMIT: usize = 8_192;
const INPUT_LIMIT: usize = 8_192;
const OUTPUT_LIMIT: usize = 32_768;
const BYTES_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub struct Work {
    txs: usize,
    inputs: usize,
    outputs: usize,
    bytes: usize,
}

impl Work {
    pub fn admit(&mut self, raw: &RpcOptionalTransaction) -> Result<()> {
        self.txs += 1;
        self.inputs = self.inputs.saturating_add(raw.inputs.len());
        self.outputs = self.outputs.saturating_add(raw.outputs.len());
        ensure!(
            self.txs <= TX_LIMIT && self.inputs <= INPUT_LIMIT && self.outputs <= OUTPUT_LIMIT,
            "observation page over local item budget at {} txs, {} inputs, {} outputs",
            self.txs,
            self.inputs,
            self.outputs
        );
        self.bytes = self
            .bytes
            .saturating_add(raw.payload.as_ref().map_or(0, Vec::len));
        for input in &raw.inputs {
            self.bytes = self
                .bytes
                .saturating_add(input.signature_script.as_ref().map_or(0, Vec::len));
            if let Some(spk) = input
                .verbose_data
                .as_ref()
                .and_then(|v| v.utxo_entry.as_ref())
                .and_then(|e| e.script_public_key.as_ref())
            {
                self.bytes = self.bytes.saturating_add(spk.script().len());
            }
        }
        for out in &raw.outputs {
            if let Some(spk) = &out.script_public_key {
                self.bytes = self.bytes.saturating_add(spk.script().len());
            }
        }
        ensure!(
            self.bytes <= BYTES_LIMIT,
            "observation page over local script and payload budget"
        );
        Ok(())
    }
}

#[test]
fn same_page_count_different_work() {
    let id = kaspa_consensus_core::Hash::from_bytes([5; 32]);
    let (raw, _) = crate::control::fixture(id, id).unwrap();
    let mut at_limit = Work {
        inputs: INPUT_LIMIT - 1,
        ..Work::default()
    };
    at_limit.admit(&raw).unwrap();
    assert!(at_limit.admit(&raw).is_err());
    let mut nearly_full = Work {
        bytes: BYTES_LIMIT - 1,
        ..Work::default()
    };
    assert!(nearly_full.admit(&raw).is_err());
}
