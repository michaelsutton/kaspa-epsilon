//! Demand-driven execution context for OpChainblockSeqCommit.
//! Each session belongs to one populated transaction in one acceptance event.
//! The engine never performs I/O. Only the trusted node adapter may supply facts.
use crate::{Trace, replay};
use kaspa_consensus_core::{
    Hash,
    tx::{Transaction, UtxoEntry},
};
use kaspa_txscript::{EngineCtxUnsync, EngineFlags, SeqCommitAccessor};
use std::{collections::HashMap, sync::Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub accepting: Hash,
    pub transaction: Hash,
    pub input: usize,
    pub block: Hash,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Need(Box<Request>),
    Limit,
    Invalid(String),
    UnexpectedReply,
}

/// The adapter selects the appropriate engine settings for this network and
/// acceptance. Defaults are for the local stock-VM experiments.
#[derive(Clone, Copy)]
pub struct EngineProfile {
    pub flags: EngineFlags,
    pub configure: for<'c> fn(EngineCtxUnsync<'c>) -> EngineCtxUnsync<'c>,
}
impl Default for EngineProfile {
    fn default() -> Self {
        Self {
            flags: EngineFlags::default(),
            configure: |ctx| ctx,
        }
    }
}

pub struct Session<'a> {
    tx: &'a Transaction,
    spent: &'a [UtxoEntry],
    accepting: Hash,
    limit: usize,
    profile: EngineProfile,
    audit: bool,
    pending: Option<Request>,
    resolved: HashMap<Hash, Hash>,
}

impl<'a> Session<'a> {
    /// Replay evidence from an already accepted transaction supplied by a
    /// trusted node. Consensus checked ancestry and depth for executed
    /// lookups. This adapter cannot validate new transactions or peer claims.
    pub fn accepted(
        tx: &'a Transaction,
        spent: &'a [UtxoEntry],
        accepting: Hash,
        limit: usize,
    ) -> Self {
        Self {
            tx,
            spent,
            accepting,
            limit,
            profile: EngineProfile::default(),
            audit: false,
            pending: None,
            resolved: HashMap::new(),
        }
    }

    pub fn with_profile(mut self, profile: EngineProfile) -> Self {
        self.profile = profile;
        self
    }

    /// Also validate direct script inputs in their historical context.
    /// This costs additional work and never turns them into P2SH evidence.
    pub fn audit_inputs(mut self) -> Self {
        self.audit = true;
        self
    }

    /// Replay from the beginning. No observations escape a paused or failed run.
    pub fn run(&mut self) -> Result<Trace, Failure> {
        if let Some(q) = self.pending {
            return Err(Failure::Need(Box::new(q)));
        }
        let mut access = Lookup {
            facts: &self.resolved,
            input: 0,
            missing: Mutex::new(None),
        };
        let result = replay::run::<true>(
            self.tx,
            self.spent,
            Some(&mut access),
            self.profile,
            self.audit,
        );
        if let Some(block) = access.missing.into_inner().unwrap() {
            if self.resolved.len() >= self.limit {
                return Err(Failure::Limit);
            }
            let req = Request {
                accepting: self.accepting,
                transaction: self.tx.id(),
                input: access.input,
                block,
            };
            self.pending = Some(req);
            Err(Failure::Need(Box::new(req)))
        } else {
            result.map_err(Failure::Invalid)
        }
    }

    /// Supply the commitment from the requested header on the trusted node.
    /// Drop the session on rollback. A matching ticket alone cannot establish
    /// acceptance or the authenticity of a header.
    pub fn supply(&mut self, req: Request, commitment: Hash) -> Result<(), Failure> {
        if self.pending != Some(req) {
            return Err(Failure::UnexpectedReply);
        }
        self.resolved.insert(req.block, commitment);
        self.pending = None;
        Ok(())
    }
}

pub(crate) struct Lookup<'a> {
    pub(crate) input: usize,
    facts: &'a HashMap<Hash, Hash>,
    missing: Mutex<Option<Hash>>,
}

impl SeqCommitAccessor for Lookup<'_> {
    fn is_chain_ancestor_from_pov(&self, block: Hash) -> Option<bool> {
        // Acceptance already attests the check for this executed path.
        // Pause here on a cache miss so the VM never sees a made-up root.
        if self.facts.contains_key(&block) {
            return Some(true);
        }
        *self.missing.lock().unwrap() = Some(block);
        None
    }
    fn seq_commitment_within_depth(&self, block: Hash) -> Option<Hash> {
        self.facts.get(&block).copied()
    }
}
