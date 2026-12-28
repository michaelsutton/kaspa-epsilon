use std::{env, ffi::OsStr, io, path::PathBuf};

use kaspa_plugin_lab::worker::{self, Mode};

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = match args.next().as_deref().map(OsStr::as_encoded_bytes) {
        None | Some(b"--normal") => Mode::Normal,
        Some(b"--stall") => Mode::Stall,
        Some(b"--crash") => Mode::Crash,
        Some(b"--bad-version") => Mode::BadVersion,
        Some(b"--bad-namespace") => Mode::BadNamespace,
        Some(b"--no-openings") => Mode::NoOpenings,
        Some(b"--oversized-reply") => Mode::OversizedReply,
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unrecognized fixture mode",
            ));
        }
    };
    let pid_marker = args.next().map(PathBuf::from);
    if args.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a fixture mode and an optional PID marker path",
        ));
    }
    worker::run(mode, pid_marker.as_deref())
}
