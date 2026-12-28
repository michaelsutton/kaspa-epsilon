use std::{
    fs,
    io::{self, Write},
    path::Path,
    process, thread,
};

use crate::{
    OPENINGS_VERSION,
    ipc::{IPC_VERSION, NAMESPACE, Request, Response, State},
};

#[derive(Clone, Copy)]
pub enum Mode {
    Normal,
    Stall,
    Crash,
    BadVersion,
    BadNamespace,
    NoOpenings,
    OversizedReply,
}

pub fn run(mode: Mode, pid_marker: Option<&Path>) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    if !matches!(
        Request::read(&mut input)?,
        Some(Request::Hello {
            version: IPC_VERSION
        })
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected compatible plugin handshake",
        ));
    }
    if !matches!(mode, Mode::Stall) {
        mark_pid(pid_marker)?;
    }
    Response::Hello {
        version: if matches!(mode, Mode::BadVersion) {
            IPC_VERSION + 1
        } else {
            IPC_VERSION
        },
        namespace: if matches!(mode, Mode::BadNamespace) {
            *b"fake.state"
        } else {
            NAMESPACE
        },
        openings_version: if matches!(mode, Mode::NoOpenings) {
            0
        } else {
            OPENINGS_VERSION
        },
    }
    .write(&mut output)?;

    let mut live = None;
    while let Some(request) = Request::read(&mut input)? {
        match mode {
            Mode::Stall => {
                mark_pid(pid_marker)?;
                loop {
                    thread::park();
                }
            }
            Mode::Crash => process::exit(23),
            Mode::OversizedReply => {
                output.write_all(&u32::MAX.to_le_bytes())?;
                return output.flush();
            }
            _ => {}
        }

        let reply = match request {
            Request::Hello { .. } => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected plugin handshake",
                ));
            }
            Request::ReplaceLive { outpoint, amount } => {
                live = Some((outpoint, amount));
                Response::Stored
            }
            Request::PeerQuery { outpoint: 0 } => Response::InvalidPeerOutpoint,
            Request::Query { outpoint } | Request::PeerQuery { outpoint } => {
                let state = live
                    .filter(|(live_outpoint, _)| outpoint == *live_outpoint)
                    .map_or(State::Absent, |(_, amount)| State::LiveUnknown { amount });
                Response::State(state)
            }
        };
        reply.write(&mut output)?;
    }

    Ok(())
}

fn mark_pid(path: Option<&Path>) -> io::Result<()> {
    if let Some(path) = path {
        fs::write(path, process::id().to_string())?;
    }
    Ok(())
}
