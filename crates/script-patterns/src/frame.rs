//! Recognition of compact statement shapes in an observed witness prefix.

/// A possible method tag and opaque arguments / result. Ordinary pushes can have
/// the same layout. Report a typed method only with independent schema evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameCandidate<'a> {
    pub tag: &'a [u8; 32],
    pub body: &'a [u8],
}

/// The input is exactly the prefix read from byte zero, excluding the remainder
/// of the signature script. Only canonical direct pushes are recognized here.
pub fn suggest_frame(prefix: &[u8]) -> Option<FrameCandidate<'_>> {
    let (&len, payload) = prefix.split_first()?;
    if !(32..=75).contains(&len) || payload.len() != usize::from(len) {
        return None;
    }
    let (tag, body) = payload.split_first_chunk::<32>()?;
    Some(FrameCandidate { tag, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_only_exact_direct_pushes() {
        let mut prefix = vec![70; 71];
        let frame = suggest_frame(&prefix).unwrap();
        assert_eq!(frame.tag, &[70; 32]);
        assert_eq!(frame.body.len(), 38);
        assert!(suggest_frame(&prefix[..70]).is_none());
        prefix.push(0);
        assert!(suggest_frame(&prefix).is_none());
        assert!(suggest_frame(&[31; 32]).is_none());
        assert!(suggest_frame(&[76; 77]).is_none());
        assert!(suggest_frame(&[]).is_none());
    }
}
