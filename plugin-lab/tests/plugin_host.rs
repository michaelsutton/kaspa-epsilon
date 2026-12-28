use std::{ffi::OsStr, time::Duration};

use kaspa_plugin_lab::{
    HostError, OPENINGS_CHANNEL, OPENINGS_VERSION, PeerBudget, PeerReply, PluginHost, STATE_GET,
    State,
};

const TIMEOUT: Duration = Duration::from_secs(2);

fn start(args: &[&OsStr]) -> Result<PluginHost, HostError> {
    PluginHost::start(
        OsStr::new(env!("CARGO_BIN_EXE_state-worker")),
        args,
        TIMEOUT,
    )
}

#[test]
fn routes_only_the_allowlisted_local_method() {
    let mut host = start(&[]).unwrap();
    assert_eq!(host.rpc(STATE_GET, 7).unwrap(), State::Absent);
    host.replace_live(7, 500).unwrap();
    assert_eq!(
        host.rpc(STATE_GET, 7).unwrap(),
        State::LiveUnknown { amount: 500 }
    );

    for forbidden in [
        "getInfo",
        "p2sh.state.reset",
        "p2sh.state.get.extra",
        "other.state.get",
    ] {
        assert!(matches!(host.rpc(forbidden, 7), Err(HostError::RpcDenied)));
    }
    host.replace_live(8, 900).unwrap();
    assert_eq!(host.rpc(STATE_GET, 7).unwrap(), State::Absent);
    assert_eq!(
        host.rpc(STATE_GET, 8).unwrap(),
        State::LiveUnknown { amount: 900 }
    );
}

#[test]
fn handshake_rejects_the_wrong_ipc_version_and_namespace() {
    for mode in ["--bad-version", "--bad-namespace"] {
        assert!(matches!(
            start(&[OsStr::new(mode)]),
            Err(HostError::Incompatible)
        ));
    }
}

#[test]
fn peer_requires_the_exact_channel_and_both_endpoints_support_it() {
    let mut host = start(&[]).unwrap();
    let budget = PeerBudget {
        incoming_bytes: 24,
        dispatches: 2,
    };
    let payload = 7_u64.to_le_bytes();
    for offered in [
        None,
        Some(("other", OPENINGS_VERSION)),
        Some((OPENINGS_CHANNEL, OPENINGS_VERSION + 1)),
    ] {
        let mut peer = host.negotiate_peer(offered, budget);
        assert!(matches!(
            host.peer_request(&mut peer, OPENINGS_CHANNEL, &payload),
            Err(HostError::PeerDenied)
        ));
        assert_eq!(peer.remaining(), budget);
    }

    let offer = Some((OPENINGS_CHANNEL, OPENINGS_VERSION));
    let mut peer = host.negotiate_peer(offer, budget);
    assert!(matches!(
        host.peer_request(&mut peer, "getInfo", &payload),
        Err(HostError::PeerDenied)
    ));
    assert_eq!(peer.remaining(), budget);

    let mut other_host = start(&[]).unwrap();
    assert!(matches!(
        other_host.peer_request(&mut peer, OPENINGS_CHANNEL, &payload),
        Err(HostError::PeerDenied)
    ));
    assert_eq!(peer.remaining(), budget);

    let mut host = start(&[OsStr::new("--no-openings")]).unwrap();
    let mut peer = host.negotiate_peer(offer, budget);
    assert!(matches!(
        host.peer_request(&mut peer, OPENINGS_CHANNEL, &payload),
        Err(HostError::PeerDenied)
    ));
    assert_eq!(peer.remaining(), budget);
}

#[test]
fn charges_peer_payload_and_dispatches_independently() {
    let mut host = start(&[]).unwrap();
    host.replace_live(7, 500).unwrap();
    let offer = Some((OPENINGS_CHANNEL, OPENINGS_VERSION));
    let mut peer = host.negotiate_peer(
        offer,
        PeerBudget {
            incoming_bytes: 24,
            dispatches: 2,
        },
    );
    assert!(matches!(
        host.peer_request(&mut peer, OPENINGS_CHANNEL, &[0; 9]),
        Err(HostError::InvalidPeerRequest)
    ));
    assert_eq!(
        peer.remaining(),
        PeerBudget {
            incoming_bytes: 15,
            dispatches: 2
        }
    );

    let payload = 7_u64.to_le_bytes();
    assert_eq!(
        host.peer_request(&mut peer, OPENINGS_CHANNEL, &payload)
            .unwrap(),
        PeerReply::State(State::LiveUnknown { amount: 500 }),
    );
    assert_eq!(
        peer.remaining(),
        PeerBudget {
            incoming_bytes: 7,
            dispatches: 1
        }
    );
    assert!(matches!(
        host.peer_request(&mut peer, OPENINGS_CHANNEL, &payload),
        Err(HostError::PeerQuota)
    ));
    assert_eq!(
        peer.remaining(),
        PeerBudget {
            incoming_bytes: 7,
            dispatches: 1
        }
    );

    let mut limited = host.negotiate_peer(
        offer,
        PeerBudget {
            incoming_bytes: 32,
            dispatches: 0,
        },
    );
    assert!(matches!(
        host.peer_request(&mut limited, OPENINGS_CHANNEL, &payload),
        Err(HostError::PeerQuota)
    ));
    assert_eq!(
        limited.remaining(),
        PeerBudget {
            incoming_bytes: 24,
            dispatches: 0
        }
    );
    assert_eq!(
        peer.remaining(),
        PeerBudget {
            incoming_bytes: 7,
            dispatches: 1
        }
    );
}

#[test]
fn the_host_decides_whether_to_disconnect_after_a_report() {
    let mut host = start(&[]).unwrap();
    let offer = Some((OPENINGS_CHANNEL, OPENINGS_VERSION));
    let mut peer = host.negotiate_peer(
        offer,
        PeerBudget {
            incoming_bytes: 24,
            dispatches: 3,
        },
    );
    assert_eq!(
        host.peer_request(&mut peer, OPENINGS_CHANNEL, &0_u64.to_le_bytes())
            .unwrap(),
        PeerReply::ReportedInvalidOutpoint,
    );
    assert!(!peer.is_disconnected());
    assert_eq!(
        host.peer_request(&mut peer, OPENINGS_CHANNEL, &7_u64.to_le_bytes())
            .unwrap(),
        PeerReply::State(State::Absent),
    );
    host.rpc(STATE_GET, 7).unwrap();
    peer.disconnect();
    assert!(matches!(
        host.peer_request(&mut peer, OPENINGS_CHANNEL, &7_u64.to_le_bytes()),
        Err(HostError::PeerDenied)
    ));
    assert_eq!(
        peer.remaining(),
        PeerBudget {
            incoming_bytes: 8,
            dispatches: 1
        }
    );
}

#[test]
fn crash_and_oversized_reply_disable_only_the_failed_worker() {
    let mut healthy = start(&[]).unwrap();
    healthy.replace_live(7, 500).unwrap();

    let mut crash = start(&[OsStr::new("--crash")]).unwrap();
    assert!(matches!(
        crash.rpc(STATE_GET, 7),
        Err(HostError::Unavailable)
    ));

    let mut oversized = start(&[OsStr::new("--oversized-reply")]).unwrap();
    assert!(matches!(
        oversized.rpc(STATE_GET, 7),
        Err(HostError::Protocol)
    ));
    assert!(matches!(
        oversized.rpc(STATE_GET, 7),
        Err(HostError::Unavailable)
    ));

    assert_eq!(
        healthy.rpc(STATE_GET, 7).unwrap(),
        State::LiveUnknown { amount: 500 }
    );
}

#[cfg(target_os = "linux")]
mod child_lifecycle {
    use std::{
        env, fs, io,
        path::{Path, PathBuf},
        process,
        sync::{
            atomic::{AtomicU64, Ordering},
            mpsc,
        },
        thread,
        time::Instant,
    };

    use super::*;

    struct PidMarker(PathBuf);

    impl PidMarker {
        fn new() -> Self {
            static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
            loop {
                let sequence = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
                let dir =
                    env::temp_dir().join(format!("kaspa-plugin-lab-{}-{sequence}", process::id()));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(dir.join("pid")),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("create PID marker directory: {error}"),
                }
            }
        }

        fn start_worker(&self, mode: &str) -> Result<PluginHost, HostError> {
            start(&[OsStr::new(mode), self.0.as_os_str()])
        }

        fn wait_for_pid(&self, deadline: Instant) -> u32 {
            loop {
                if let Some(pid) = fs::read_to_string(&self.0)
                    .ok()
                    .and_then(|value| value.parse().ok())
                {
                    return pid;
                }
                assert!(
                    Instant::now() < deadline,
                    "worker did not publish a PID marker"
                );
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Drop for PidMarker {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
            let _ = fs::remove_dir(self.0.parent().unwrap());
        }
    }

    fn proc_entry(pid: u32) -> PathBuf {
        Path::new("/proc").join(pid.to_string())
    }

    fn assert_reaped(pid: u32) {
        assert_eq!(
            fs::metadata(proc_entry(pid)).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn a_stalled_plugin_wait_is_off_the_core_lane() {
        let marker = PidMarker::new();
        let mut host = marker.start_worker("--stall").unwrap();
        let mut peer = host.negotiate_peer(
            Some((OPENINGS_CHANNEL, OPENINGS_VERSION)),
            PeerBudget {
                incoming_bytes: 24,
                dispatches: 2,
            },
        );
        let query = 7_u64.to_le_bytes();
        let (result, done) = mpsc::sync_channel(1);
        let mut simulated_core_height = 1;
        let pid = thread::scope(|scope| {
            let deadline = Instant::now() + TIMEOUT;
            scope.spawn(|| {
                result
                    .send(host.peer_request(&mut peer, OPENINGS_CHANNEL, &query))
                    .unwrap();
            });
            // The fixture writes its PID when it receives the request it will stall on.
            let pid = marker.wait_for_pid(deadline);
            assert!(proc_entry(pid).is_dir());
            simulated_core_height += 1;
            assert!(
                Instant::now() < deadline,
                "core tick missed the exchange window"
            );
            assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)));
            assert!(matches!(done.recv().unwrap(), Err(HostError::Timeout)));
            pid
        });
        assert_eq!(simulated_core_height, 2);
        assert_reaped(pid);
        let after_timeout = PeerBudget {
            incoming_bytes: 16,
            dispatches: 1,
        };
        assert_eq!(peer.remaining(), after_timeout);
        assert!(matches!(
            host.peer_request(&mut peer, OPENINGS_CHANNEL, &query),
            Err(HostError::Unavailable)
        ));
        assert_eq!(peer.remaining(), after_timeout);
        assert!(!peer.is_disconnected());
    }

    #[test]
    fn reaps_the_direct_child_on_drop_and_handshake_rejection() {
        let normal = PidMarker::new();
        let host = normal.start_worker("--normal").unwrap();
        let normal_pid = normal.wait_for_pid(Instant::now() + TIMEOUT);
        assert!(proc_entry(normal_pid).is_dir());
        drop(host);
        assert_reaped(normal_pid);

        let rejected = PidMarker::new();
        assert!(matches!(
            rejected.start_worker("--bad-version"),
            Err(HostError::Incompatible)
        ));
        assert_reaped(rejected.wait_for_pid(Instant::now() + TIMEOUT));
    }
}
