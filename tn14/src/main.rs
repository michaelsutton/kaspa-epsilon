mod context;
mod control;
mod packet;
mod work;
use anyhow::{Context, Result, bail, ensure};
use context::Commitments;
use kaspa_consensus_core::{Hash, config::params::TESTNET14_PARAMS};
use kaspa_grpc_client::GrpcClient;
use kaspa_rpc_core::{RpcAcceptingBlock, RpcDataVerbosityLevel, api::rpc::RpcApi};
use packet::Packet;
use std::{env, time::Duration};
use tokio::time::{sleep, timeout};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let client = timeout(
        Duration::from_secs(6),
        GrpcClient::connect("grpc://127.0.0.1:16210".into()),
    )
    .await??;
    let res = probe(&client).await;
    timeout(Duration::from_secs(5), client.disconnect()).await??;
    res
}

async fn probe(client: &GrpcClient) -> Result<()> {
    let info = timeout(Duration::from_secs(6), client.get_server_info()).await??;
    ensure!(
        info.network_id == TESTNET14_PARAMS.net && info.is_synced,
        "expected synced TN14"
    );
    ensure!(
        info.server_version == "2.3.0-tn14.1",
        "check profile before changing node version"
    );
    println!(
        "network {}  node {}  synced {}",
        info.network_id, info.server_version, info.is_synced
    );
    let mut args = env::args().skip(1);
    let opt = args.next();
    let seconds = Duration::from_secs(20);
    if opt.as_deref() == Some("lookup") {
        let accepting = args.next().context("accepting block hash")?.parse()?;
        let ids = args
            .map(|id| id.parse())
            .collect::<Result<Vec<Hash>, _>>()?;
        ensure!(
            (1..=16).contains(&ids.len()),
            "supply 1 to 16 transaction IDs"
        );
        return timeout(seconds, by_block(client, accepting, ids)).await?;
    }
    let mut cursor = timeout(seconds, client.get_block_dag_info()).await??.sink;
    let audit = opt.as_deref() == Some("audit");
    let pages = match opt.as_deref() {
        Some("control") => return timeout(seconds, control::run(client, cursor)).await?,
        None => 1,
        Some("follow" | "audit") => {
            let n: usize = args.next().context("page count")?.parse()?;
            ensure!((1..=240).contains(&n), "use 1 to 240 pages");
            if let Some(hash) = args.next() {
                cursor = hash.parse()?;
            }
            ensure!(args.next().is_none(), "too many arguments");
            n
        }
        _ => bail!(
            "expected control | follow COUNT [START_HASH] | audit COUNT [START_HASH] | lookup ACCEPTING_HASH TXID ..."
        ),
    };
    for i in 0..pages {
        sleep(Duration::from_secs(3)).await;
        cursor = timeout(seconds, page(client, cursor, i, audit))
            .await
            .with_context(|| format!("timeout, resume from {cursor}"))?
            .with_context(|| format!("page incomplete, cursor remains {cursor}"))?;
    }
    println!("resume={cursor}");
    Ok(())
}

async fn by_block(client: &GrpcClient, accepting: Hash, ids: Vec<Hash>) -> Result<()> {
    let result = client
        .get_transactions_by_accepting_block(RpcAcceptingBlock::Hash(accepting), ids.clone())
        .await?;
    ensure!(result.len() == ids.len(), "lookup count mismatch");
    let mut work = work::Work::default();
    for raw in &result {
        work.admit(raw)?;
    }
    let mut commitments = Commitments::new(client);
    for (id, raw) in ids.into_iter().zip(result) {
        let packet = Packet::decode(accepting, raw)?;
        ensure!(packet.tx.id() == id, "lookup order mismatch");
        let (trace, requests) = commitments.trace(&packet, false).await?;
        println!(
            "id={id} populated={} p2sh={} openings={} seq_requests={requests}",
            packet.spent.len(),
            packet.p2sh_count(),
            trace.openings.len()
        );
    }
    Ok(())
}

async fn page(client: &GrpcClient, cursor: Hash, page_id: usize, audit: bool) -> Result<Hash> {
    let page = client
        .get_virtual_chain_from_block_v2(cursor, Some(RpcDataVerbosityLevel::Full), None)
        .await?;
    let blocks = &page.chain_block_accepted_transactions;
    let mut work = work::Work::default();
    for raw in blocks.iter().flat_map(|b| &b.accepted_transactions) {
        work.admit(raw)?;
    }
    let removed = page.removed_chain_block_hashes.len();
    ensure!(
        blocks.len() == page.added_chain_block_hashes.len(),
        "incomplete V2 groups"
    );
    if removed > 0 {
        ensure!(
            page.removed_chain_block_hashes[0] == cursor,
            "unexpected removal anchor"
        );
        ensure!(
            !blocks.is_empty(),
            "removal without a successor needs a fresh anchor"
        );
    }
    let (
        mut txs,
        mut inputs,
        mut p2sh,
        mut confirmed,
        mut checked,
        mut missing,
        mut paired_inputs,
        mut openings,
        mut requests,
    ) = (0, 0, 0, 0, 0, 0, 0, 0, 0);
    let mut commitments = Commitments::new(client);
    let mut skipped = 0;
    let mut comparisons = 0;
    for (b, &accepting) in blocks.iter().zip(page.added_chain_block_hashes.iter()) {
        ensure!(
            b.chain_block_header.hash == Some(accepting),
            "group order mismatch"
        );
        let mut decoded = Vec::new();
        for raw in &b.accepted_transactions {
            let packet = Packet::decode(accepting, raw.clone()).context("V2 Full")?;
            txs += 1;
            inputs += packet.spent.len();
            if (audit && !packet.spent.is_empty()) || packet.p2sh_count() > 0 {
                let (trace, needs) = commitments.trace(&packet, audit).await?;
                confirmed += trace.other_executed;
                skipped += trace.unsupported_versions;
                requests += needs;
                openings += trace.openings.len();
                p2sh += packet.p2sh_count();
            }
            decoded.push(packet);
        }

        // Compare one group with real inputs, or the first group on a quiet page.
        if audit
            && comparisons < 2
            && !decoded.is_empty()
            && (checked == 0 || (paired_inputs == 0 && decoded.iter().any(|p| !p.spent.is_empty())))
        {
            comparisons += 1;
            let ids = decoded
                .iter()
                .take(16)
                .map(|p| p.tx.id())
                .collect::<Vec<_>>();
            let count = ids.len();
            let result = client
                .get_transactions_by_accepting_block(RpcAcceptingBlock::Hash(accepting), ids)
                .await?;
            ensure!(result.len() == count, "accepting lookup count");
            let mut comparison = work::Work::default();
            for raw in &result {
                comparison.admit(raw)?;
            }
            for (expected, raw) in decoded.iter().zip(result) {
                let packet = Packet::decode(accepting, raw).context("accepting block lookup")?;
                expected.check_same(&packet)?;
                checked += 1;
                paired_inputs += packet.spent.len();
                if packet.containing.is_none() {
                    missing += 1;
                }
            }
        }
    }
    if audit {
        ensure!(confirmed + p2sh + skipped == inputs, "input accounting");
    }
    println!(
        "page={page_id} removed={removed} added={} tx={txs} inputs={inputs} ordinary={confirmed} skipped={skipped} p2sh={p2sh} openings={openings} requests={requests} paired={checked} paired_inputs={paired_inputs} missing_containing={missing}",
        blocks.len()
    );
    Ok(page
        .added_chain_block_hashes
        .last()
        .copied()
        .unwrap_or(cursor))
}
