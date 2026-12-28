//! Resolve only the field consumed by an already accepted script.
//! The trusted node checked chain membership and depth when accepting the spend.
use crate::packet::Packet;
use anyhow::{Result, bail, ensure};
use covenant_state_indexer::{
    Trace,
    sequence::{EngineProfile, Failure, Session},
};
use kaspa_consensus_core::{Hash, config::params::TESTNET14_PARAMS, mass::Gram};
use kaspa_grpc_client::GrpcClient;
use kaspa_rpc_core::api::rpc::RpcApi;
use kaspa_txscript::EngineFlags;
use std::collections::HashMap;

// Quotas bound work per observation page and per transaction.
const MAX_HEADERS: usize = 64;
const MAX_QUERIES: usize = 4;

pub struct Commitments<'a> {
    client: &'a GrpcClient,
    cache: HashMap<Hash, Hash>,
}

impl<'a> Commitments<'a> {
    pub fn new(client: &'a GrpcClient) -> Self {
        Self {
            client,
            cache: HashMap::new(),
        }
    }

    async fn get(&mut self, hash: Hash) -> Result<Hash> {
        if let Some(root) = self.cache.get(&hash) {
            return Ok(*root);
        }
        ensure!(
            self.cache.len() < MAX_HEADERS,
            "header lookup budget exhausted"
        );
        // No traversal, present-day chain check or verbose GHOSTDAG data.
        let header = self.client.get_block(hash, false).await?.header;
        ensure!(header.hash == hash, "header lookup mismatch");
        let root = header.accepted_id_merkle_root;
        self.cache.insert(hash, root);
        Ok(root)
    }

    pub async fn trace(&mut self, packet: &Packet, audit: bool) -> Result<(Trace, usize)> {
        // The pinned TN14 profile enables PQ opcodes unconditionally.
        // Explicitly refuse a future conditional fork profile here.
        ensure!(
            TESTNET14_PARAMS.pq_activation.is_active(0),
            "different activation profile"
        );
        let profile = EngineProfile {
            flags: EngineFlags {
                sigop_script_units: Gram(TESTNET14_PARAMS.mass_per_sig_op).into(),
            },
            configure: |ctx| ctx.with_pq_opcodes(true),
        };
        let mut session =
            Session::accepted(&packet.tx, &packet.spent, packet.accepting, MAX_QUERIES)
                .with_profile(profile);
        if audit {
            session = session.audit_inputs();
        }
        let mut requests = 0;
        loop {
            match session.run() {
                Ok(t) => return Ok((t, requests)),
                Err(Failure::Need(req)) => {
                    let req = *req;
                    let commitment = self.get(req.block).await?;
                    session
                        .supply(req, commitment)
                        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
                    requests += 1;
                }
                Err(e) => bail!("replay inconclusive: {e:?}"),
            }
        }
    }
}
