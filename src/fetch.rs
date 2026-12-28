//! Simulated on-demand fetch, scoped to one local worker generation.
//! Host policy owns peer selection, network quotas, transport and deadlines
//! on the wire. No legacy or remote service is contacted by this module.
use crate::live::{Admission, LiveIndex};
use kaspa_consensus_core::tx::{ScriptPublicKey, TransactionOutpoint};
use kaspa_txscript::pay_to_script_hash_script;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// A local continuation held by the host. Only the lock needs to cross
/// the network with the host's peer-scoped correlation ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    generation: u64,
    serial: u64,
    lock: ScriptPublicKey,
}
impl Ticket {
    pub fn lock(&self) -> &ScriptPublicKey {
        &self.lock
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    OutsideProjection,
    AlreadyKnown,
    InFlight,
    Disabled,
    Busy,
    Send(Ticket),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Unrequested,
    Expired,
    NoAnswer,
    TooLarge,
    WrongLock,
    Offered(Admission),
}

struct Pending {
    serial: u64,
    deadline: Instant,
}

pub struct Fetches {
    generation: u64,
    last_serial: u64,
    max_pending: usize,
    max_bytes: usize,
    ttl: Duration,
    pending: HashMap<ScriptPublicKey, Pending>,
}

impl Fetches {
    /// The host supplies a unique generation on each start or reset.
    /// A zero request budget disables outbound work.
    pub fn new(generation: u64, max_pending: usize, max_bytes: usize, ttl: Duration) -> Self {
        Self {
            generation,
            last_serial: 0,
            max_pending,
            max_bytes,
            ttl,
            pending: HashMap::new(),
        }
    }

    pub fn start(&mut self, index: &LiveIndex, point: TransactionOutpoint, now: Instant) -> Start {
        let Some(row) = index.get(&point) else {
            return Start::OutsideProjection;
        };
        if row.redeem.is_some() {
            return Start::AlreadyKnown;
        }
        if self.max_pending == 0 || self.max_bytes == 0 || self.ttl.is_zero() {
            return Start::Disabled;
        }
        let lock = &row.entry.script_public_key;
        if self.pending.get(lock).is_some_and(|p| now < p.deadline) {
            return Start::InFlight;
        }
        if self.pending.len() >= self.max_pending {
            self.pending.retain(|_, p| now < p.deadline);
            if self.pending.len() >= self.max_pending {
                return Start::Busy;
            }
        }
        let Some(serial) = self.last_serial.checked_add(1) else {
            return Start::Busy;
        };
        let Some(deadline) = now.checked_add(self.ttl) else {
            return Start::Busy;
        };
        self.last_serial = serial;
        self.pending
            .insert(lock.clone(), Pending { serial, deadline });
        Start::Send(Ticket {
            generation: self.generation,
            serial,
            lock: lock.clone(),
        })
    }

    /// Consume a ticket once, including on a negative or invalid answer.
    /// Match this request before offering bytes to the current view.
    pub fn finish(
        &mut self,
        index: &mut LiveIndex,
        ticket: Ticket,
        answer: Option<&[u8]>,
        now: Instant,
    ) -> Outcome {
        let Some(p) = self.pending.get(&ticket.lock) else {
            return Outcome::Unrequested;
        };
        if self.generation != ticket.generation || p.serial != ticket.serial {
            return Outcome::Unrequested;
        }
        let deadline = p.deadline;
        self.pending.remove(&ticket.lock);
        if now >= deadline {
            return Outcome::Expired;
        }
        let Some(bytes) = answer else {
            return Outcome::NoAnswer;
        };
        if bytes.len() > self.max_bytes {
            return Outcome::TooLarge;
        }
        if pay_to_script_hash_script(bytes) != ticket.lock {
            return Outcome::WrongLock;
        }
        Outcome::Offered(index.offer(bytes))
    }
}
