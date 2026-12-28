use std::{
    error::Error,
    ffi::OsStr,
    fmt, io,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::Duration,
};

use crate::ipc::{IPC_VERSION, NAMESPACE, Request, Response, State};

pub const STATE_GET: &str = "p2sh.state.get";
pub const OPENINGS_CHANNEL: &str = "p2sh.openings";
pub const OPENINGS_VERSION: u16 = 1;

#[derive(Debug)]
pub enum HostError {
    Launch(io::Error),
    Incompatible,
    Unavailable,
    Timeout,
    Protocol,
    RpcDenied,
    PeerDenied,
    PeerQuota,
    InvalidPeerRequest,
}

impl fmt::Display for HostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Launch(error) => write!(formatter, "plugin launch failed ({error})"),
            Self::Incompatible => formatter.write_str(
                "plugin handshake did not match the configured namespace and IPC version",
            ),
            Self::Unavailable => formatter.write_str("plugin is unavailable"),
            Self::Timeout => formatter.write_str("plugin exchange timed out"),
            Self::Protocol => formatter.write_str("invalid plugin reply"),
            Self::RpcDenied => formatter.write_str("plugin RPC method denied"),
            Self::PeerDenied => formatter.write_str("peer channel denied"),
            Self::PeerQuota => formatter.write_str("peer quota exhausted"),
            Self::InvalidPeerRequest => formatter.write_str("invalid peer query"),
        }
    }
}

impl Error for HostError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Launch(error) => Some(error),
            _ => None,
        }
    }
}

/// Lifetime application payload and admitted dispatch limits for one simulated connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerBudget {
    pub incoming_bytes: usize,
    pub dispatches: usize,
}

pub struct PeerSession {
    negotiated_for: Option<Arc<()>>,
    disconnected: bool,
    remaining: PeerBudget,
}

impl PeerSession {
    pub fn remaining(&self) -> PeerBudget {
        self.remaining
    }

    pub fn disconnect(&mut self) {
        self.disconnected = true;
    }

    pub fn is_disconnected(&self) -> bool {
        self.disconnected
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerReply {
    State(State),
    ReportedInvalidOutpoint,
}

/// Owns one configured worker for the p2sh.state namespace.
pub struct PluginHost {
    transport: Option<Transport>,
    openings_supported: bool,
    peer_scope: Arc<()>,
    timeout: Duration,
}

impl PluginHost {
    /// The executable and arguments come from trusted operator configuration.
    /// Call from a service thread because starting a worker waits for its handshake.
    pub fn start(
        executable: &OsStr,
        args: &[&OsStr],
        timeout: Duration,
    ) -> Result<Self, HostError> {
        let mut child = Command::new(executable)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(HostError::Launch)?;
        let mut input = child.stdin.take().expect("worker stdin is piped");
        let mut output = child.stdout.take().expect("worker stdout is piped");
        let (requests, incoming) = mpsc::sync_channel::<Request>(1);
        let (outgoing, responses) = mpsc::sync_channel(1);
        let transport = Transport {
            child,
            requests,
            responses,
        };

        thread::Builder::new()
            .name("plugin-ipc".into())
            .spawn(move || {
                while let Ok(request) = incoming.recv() {
                    let reply = request
                        .write(&mut input)
                        .and_then(|()| Response::read(&mut output));
                    let failed = reply.is_err();
                    if outgoing.send(reply).is_err() || failed {
                        break;
                    }
                }
            })
            .map_err(HostError::Launch)?;

        let mut host = Self {
            transport: Some(transport),
            timeout,
            openings_supported: false,
            peer_scope: Arc::new(()),
        };
        match host.exchange(Request::Hello {
            version: IPC_VERSION,
        })? {
            Response::Hello {
                version: IPC_VERSION,
                namespace: NAMESPACE,
                openings_version,
            } => {
                host.openings_supported = openings_version == OPENINGS_VERSION;
                Ok(host)
            }
            Response::Hello { .. } => Err(HostError::Incompatible),
            _ => Err(HostError::Protocol),
        }
    }

    /// Publishes a synthetic, one-entry live snapshot on the service thread.
    pub fn replace_live(&mut self, outpoint: u64, amount: u64) -> Result<(), HostError> {
        match self.exchange(Request::ReplaceLive { outpoint, amount })? {
            Response::Stored => Ok(()),
            _ => self.unexpected_reply(),
        }
    }

    /// Dispatches an allowlisted local fallback method on the service thread.
    pub fn rpc(&mut self, method: &str, outpoint: u64) -> Result<State, HostError> {
        if method != STATE_GET {
            return Err(HostError::RpcDenied);
        }
        match self.exchange(Request::Query { outpoint })? {
            Response::State(state) => Ok(state),
            _ => self.unexpected_reply(),
        }
    }

    pub fn negotiate_peer(&self, offered: Option<(&str, u16)>, budget: PeerBudget) -> PeerSession {
        let negotiated = self.transport.is_some()
            && self.openings_supported
            && offered == Some((OPENINGS_CHANNEL, OPENINGS_VERSION));
        PeerSession {
            negotiated_for: negotiated.then(|| Arc::clone(&self.peer_scope)),
            disconnected: false,
            remaining: budget,
        }
    }

    /// Applies host policy before dispatching a simulated peer's borrowed payload.
    pub fn peer_request(
        &mut self,
        peer: &mut PeerSession,
        channel: &str,
        payload: &[u8],
    ) -> Result<PeerReply, HostError> {
        let negotiated_here = peer
            .negotiated_for
            .as_ref()
            .is_some_and(|scope| Arc::ptr_eq(scope, &self.peer_scope));
        if peer.disconnected || !negotiated_here || channel != OPENINGS_CHANNEL {
            return Err(HostError::PeerDenied);
        }
        if self.transport.is_none() {
            return Err(HostError::Unavailable);
        }
        peer.remaining.incoming_bytes = peer
            .remaining
            .incoming_bytes
            .checked_sub(payload.len())
            .ok_or(HostError::PeerQuota)?;
        let outpoint = u64::from_le_bytes(
            payload
                .try_into()
                .map_err(|_| HostError::InvalidPeerRequest)?,
        );
        peer.remaining.dispatches = peer
            .remaining
            .dispatches
            .checked_sub(1)
            .ok_or(HostError::PeerQuota)?;

        match self.exchange(Request::PeerQuery { outpoint })? {
            Response::State(state) => Ok(PeerReply::State(state)),
            Response::InvalidPeerOutpoint => Ok(PeerReply::ReportedInvalidOutpoint),
            _ => self.unexpected_reply(),
        }
    }

    fn exchange(&mut self, request: Request) -> Result<Response, HostError> {
        let transport = self.transport.as_ref().ok_or(HostError::Unavailable)?;
        let result = transport.exchange(request, self.timeout);
        if result.is_err() {
            self.transport.take();
        }
        result
    }

    fn unexpected_reply<T>(&mut self) -> Result<T, HostError> {
        self.transport.take();
        Err(HostError::Protocol)
    }
}

struct Transport {
    child: Child,
    requests: SyncSender<Request>,
    responses: Receiver<io::Result<Response>>,
}

impl Transport {
    fn exchange(&self, request: Request, timeout: Duration) -> Result<Response, HostError> {
        self.requests
            .try_send(request)
            .map_err(|_| HostError::Unavailable)?;
        match self.responses.recv_timeout(timeout) {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => {
                Err(HostError::Protocol)
            }
            Err(RecvTimeoutError::Timeout) => Err(HostError::Timeout),
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => Err(HostError::Unavailable),
        }
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
