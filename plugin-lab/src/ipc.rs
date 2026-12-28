use std::io::{self, Read, Write};

pub(crate) const IPC_VERSION: u16 = 1;
pub(crate) const NAMESPACE: [u8; 10] = *b"p2sh.state";
const MAX_FRAME_BYTES: usize = 64;

const HELLO: u8 = 1;
const REPLACE_LIVE: u8 = 2;
const QUERY: u8 = 3;
const PEER_QUERY: u8 = 4;
const HELLO_ACK: u8 = 5;
const STORED: u8 = 6;
const ABSENT: u8 = 7;
const LIVE_UNKNOWN: u8 = 8;
const INVALID_PEER_OUTPOINT: u8 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Absent,
    LiveUnknown { amount: u64 },
}

pub(crate) enum Request {
    Hello { version: u16 },
    ReplaceLive { outpoint: u64, amount: u64 },
    Query { outpoint: u64 },
    PeerQuery { outpoint: u64 },
}

pub(crate) enum Response {
    Hello {
        version: u16,
        namespace: [u8; NAMESPACE.len()],
        openings_version: u16,
    },
    Stored,
    State(State),
    InvalidPeerOutpoint,
}

impl Request {
    pub(crate) fn write(self, writer: impl Write) -> io::Result<()> {
        match self {
            Self::Hello { version } => write_frame(writer, HELLO, &[&version.to_le_bytes()]),
            Self::ReplaceLive { outpoint, amount } => write_frame(
                writer,
                REPLACE_LIVE,
                &[&outpoint.to_le_bytes(), &amount.to_le_bytes()],
            ),
            Self::Query { outpoint } => write_frame(writer, QUERY, &[&outpoint.to_le_bytes()]),
            Self::PeerQuery { outpoint } => {
                write_frame(writer, PEER_QUERY, &[&outpoint.to_le_bytes()])
            }
        }
    }

    pub(crate) fn read(reader: impl Read) -> io::Result<Option<Self>> {
        let mut buffer = [0; MAX_FRAME_BYTES];
        let Some(frame) = read_frame(reader, &mut buffer)? else {
            return Ok(None);
        };
        let request = match frame {
            [HELLO, low, high] => Self::Hello {
                version: u16::from_le_bytes([*low, *high]),
            },
            [REPLACE_LIVE, data @ ..] if data.len() == 16 => {
                let (outpoint, amount) = data.split_at(8);
                Self::ReplaceLive {
                    outpoint: read_u64(outpoint)?,
                    amount: read_u64(amount)?,
                }
            }
            [QUERY, outpoint @ ..] => Self::Query {
                outpoint: read_u64(outpoint)?,
            },
            [PEER_QUERY, outpoint @ ..] => Self::PeerQuery {
                outpoint: read_u64(outpoint)?,
            },
            _ => return Err(malformed_frame()),
        };
        Ok(Some(request))
    }
}

impl Response {
    pub(crate) fn write(self, writer: impl Write) -> io::Result<()> {
        match self {
            Self::Hello {
                version,
                namespace,
                openings_version,
            } => write_frame(
                writer,
                HELLO_ACK,
                &[
                    &version.to_le_bytes(),
                    &openings_version.to_le_bytes(),
                    &namespace,
                ],
            ),
            Self::Stored => write_frame(writer, STORED, &[]),
            Self::State(State::Absent) => write_frame(writer, ABSENT, &[]),
            Self::State(State::LiveUnknown { amount }) => {
                write_frame(writer, LIVE_UNKNOWN, &[&amount.to_le_bytes()])
            }
            Self::InvalidPeerOutpoint => write_frame(writer, INVALID_PEER_OUTPOINT, &[]),
        }
    }

    pub(crate) fn read(reader: impl Read) -> io::Result<Self> {
        let mut buffer = [0; MAX_FRAME_BYTES];
        let frame = read_frame(reader, &mut buffer)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        match frame {
            [HELLO_ACK, lo, hi, openings_lo, openings_hi, namespace @ ..] => Ok(Self::Hello {
                version: u16::from_le_bytes([*lo, *hi]),
                namespace: namespace.try_into().map_err(|_| malformed_frame())?,
                openings_version: u16::from_le_bytes([*openings_lo, *openings_hi]),
            }),
            [STORED] => Ok(Self::Stored),
            [ABSENT] => Ok(Self::State(State::Absent)),
            [LIVE_UNKNOWN, amount @ ..] => Ok(Self::State(State::LiveUnknown {
                amount: read_u64(amount)?,
            })),
            [INVALID_PEER_OUTPOINT] => Ok(Self::InvalidPeerOutpoint),
            _ => Err(malformed_frame()),
        }
    }
}

fn write_frame(mut writer: impl Write, tag: u8, fields: &[&[u8]]) -> io::Result<()> {
    let length = 1 + fields.iter().map(|field| field.len()).sum::<usize>();
    if length > MAX_FRAME_BYTES {
        return Err(malformed_frame());
    }
    writer.write_all(&(length as u32).to_le_bytes())?;
    writer.write_all(&[tag])?;
    for field in fields {
        writer.write_all(field)?;
    }
    writer.flush()
}

fn read_frame(
    mut reader: impl Read,
    buffer: &mut [u8; MAX_FRAME_BYTES],
) -> io::Result<Option<&[u8]>> {
    let mut header = [0; 4];
    match reader.read_exact(&mut header[..1]) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        result => result?,
    }
    reader.read_exact(&mut header[1..])?;
    let length = u32::from_le_bytes(header) as usize;
    if !(1..=MAX_FRAME_BYTES).contains(&length) {
        return Err(malformed_frame());
    }
    reader.read_exact(&mut buffer[..length])?;
    Ok(Some(&buffer[..length]))
}

fn read_u64(bytes: &[u8]) -> io::Result<u64> {
    Ok(u64::from_le_bytes(
        bytes.try_into().map_err(|_| malformed_frame())?,
    ))
}

fn malformed_frame() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid plugin IPC frame")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_lengths_before_reading_a_body() {
        for length in [0, MAX_FRAME_BYTES as u32 + 1, u32::MAX] {
            let mut buffer = [0; MAX_FRAME_BYTES];
            let error = read_frame(length.to_le_bytes().as_slice(), &mut buffer).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn distinguishes_end_of_stream_from_partial_frame() {
        assert!(matches!(Request::read(&[][..]), Ok(None)));
        for partial in [&[1, 0][..], &[2, 0, 0, 0, HELLO][..]] {
            assert!(
                matches!(Request::read(partial), Err(error) if error.kind() == io::ErrorKind::UnexpectedEof)
            );
        }
    }
}
