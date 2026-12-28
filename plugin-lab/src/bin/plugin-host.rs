use std::{env, error::Error, ffi::OsStr, thread, time::Duration};

use kaspa_plugin_lab::{OPENINGS_CHANNEL, OPENINGS_VERSION, PeerBudget, PluginHost, STATE_GET};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let executable = args
        .next()
        .ok_or("usage: plugin-host <installed-state-worker>")?;
    if args.next().is_some() {
        return Err("usage: plugin-host <installed-state-worker>".into());
    }

    let mut plugin = PluginHost::start(&executable, &[], Duration::from_secs(1))?;
    plugin.replace_live(7, 500)?;
    println!("local live query: {:?}", plugin.rpc(STATE_GET, 7)?);
    println!("local missing query: {:?}", plugin.rpc(STATE_GET, 8)?);
    println!("core RPC fallback: {:?}", plugin.rpc("getInfo", 7));

    let budget = PeerBudget {
        incoming_bytes: 24,
        dispatches: 2,
    };
    let mut unnegotiated = plugin.negotiate_peer(None, budget);
    let mut peer = plugin.negotiate_peer(Some((OPENINGS_CHANNEL, OPENINGS_VERSION)), budget);
    let query = 7_u64.to_le_bytes();
    println!(
        "unnegotiated peer: {:?}",
        plugin.peer_request(&mut unnegotiated, OPENINGS_CHANNEL, &query)
    );
    println!(
        "negotiated peer: {:?}",
        plugin.peer_request(&mut peer, OPENINGS_CHANNEL, &query)
    );
    println!(
        "worker report: {:?}",
        plugin.peer_request(&mut peer, OPENINGS_CHANNEL, &0_u64.to_le_bytes())
    );
    println!("host left peer connected: {}", !peer.is_disconnected());
    println!(
        "peer quota: {:?}",
        plugin.peer_request(&mut peer, OPENINGS_CHANNEL, &query)
    );

    let mut core_height = 0;
    for mode in ["--stall", "--crash"] {
        let mut plugin =
            PluginHost::start(&executable, &[OsStr::new(mode)], Duration::from_millis(500))?;
        thread::scope(|scope| {
            let pending = scope.spawn(|| plugin.rpc(STATE_GET, 7));
            core_height += 1;
            println!("simulated core accepted block {core_height}");
            println!(
                "{mode} query: {:?}",
                pending.join().expect("plugin client thread")
            );
        });
    }

    Ok(())
}
