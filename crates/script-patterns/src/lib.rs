//! Local patterns in Kaspa script bytes. The caller decides what they mean.
//! The parser uses txscript's instruction boundaries. No VM or ledger is needed.
#![forbid(unsafe_code)]
mod frame;
pub use frame::{FrameCandidate, suggest_frame};

use std::ops::Range;

use kaspa_consensus_core::{hashing::sighash::SigHashReusedValuesUnsync, tx::PopulatedTransaction};
use kaspa_txscript::opcodes::{
    codes::{OpFromAltStack, OpReserved, OpToAltStack},
    deserialize_next_opcode,
};

/// Structural evidence only. A fixed constant can have exactly this shape.
/// Ranges are half-open offsets into the original bytecode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateCandidate {
    /// Complete prologue including both stack instructions.
    pub evidence: Range<usize>,
    /// The contiguous sequence of pushes inside the prologue.
    pub encoded: Range<usize>,
    /// Each push includes its opcode and any length prefix.
    pub pushes: Vec<Range<usize>>,
}

/// Suggests state spans from a leading `OpToAltStack` / `OpFromAltStack` prologue.
/// Each span covers one push instruction, including its header.
pub fn suggest_state(script: &[u8]) -> Option<StateCandidate> {
    let mut bytes = script.strip_prefix(&[OpToAltStack])?.iter();
    let mut spans = Vec::new();

    loop {
        let start = script.len() - bytes.len();
        let opcode =
            deserialize_next_opcode::<_, PopulatedTransaction<'_>, SigHashReusedValuesUnsync>(
                &mut bytes,
            )?
            .ok()?;
        if opcode.value() == OpFromAltStack {
            return (!spans.is_empty()).then_some(StateCandidate {
                evidence: 0..script.len() - bytes.len(),
                encoded: 1..start,
                pushes: spans,
            });
        }
        // The parser's push-only classification includes this reserved opcode.
        if opcode.value() == OpReserved || !opcode.is_push_opcode() {
            return None;
        }
        spans.push(start..script.len() - bytes.len());
    }
}

#[cfg(test)]
mod tests {
    use super::suggest_state;
    use kaspa_txscript::opcodes::codes::{
        Op0, Op1Negate, OpData2, OpDrop, OpFromAltStack, OpPushData1, OpPushData2, OpReserved,
        OpToAltStack,
    };

    #[test]
    fn returns_full_push_spans_with_opcode_bytes_in_payloads() {
        let mut script = vec![
            OpToAltStack,
            OpData2,
            OpToAltStack,
            OpFromAltStack,
            OpPushData1,
            76,
        ];
        script.extend([OpFromAltStack; 76]);
        script.extend([Op0, Op1Negate, OpFromAltStack, OpDrop]);

        assert_eq!(
            suggest_state(&script).map(|c| c.pushes),
            Some(vec![1..4, 4..82, 82..83, 83..84])
        );
    }

    #[test]
    fn rejects_missing_or_non_push_prologues() {
        assert_eq!(
            suggest_state(&[Op0, OpToAltStack, Op0, OpFromAltStack]),
            None
        );
        assert_eq!(suggest_state(&[OpToAltStack, OpFromAltStack]), None);
        assert_eq!(suggest_state(&[OpToAltStack, OpDrop, OpFromAltStack]), None);
        assert_eq!(
            suggest_state(&[OpToAltStack, OpReserved, OpFromAltStack]),
            None
        );
    }

    #[test]
    fn rejects_incomplete_prologues() {
        assert_eq!(suggest_state(&[OpToAltStack, Op0]), None);
        assert_eq!(
            suggest_state(&[OpToAltStack, OpData2, OpFromAltStack]),
            None
        );
        assert_eq!(suggest_state(&[OpToAltStack, OpPushData2, 0]), None);
    }
}
