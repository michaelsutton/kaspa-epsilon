use super::{Admission, Budget, LiveIndex, RECORD_CHARGE};
use kaspa_txscript::pay_to_script_hash_script;
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, ErrorKind, Read, Seek, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const MAGIC: &[u8; 8] = b"KSOPEN\0\x01";
const HEADER_BYTES: usize = MAGIC.len() + size_of::<u64>();
const WINDOW_LOG: u32 = 20;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

fn file_limit(budget: Budget) -> io::Result<u64> {
    let decoded = budget
        .bytes
        .checked_add(HEADER_BYTES)
        .filter(|&size| size <= isize::MAX as usize)
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "checkpoint budget is too large"))?;
    // Each length prefix fits inside the corresponding logical record charge.
    // Leave room for the streaming frame and checksum even for incompressible data.
    Ok(zstd::zstd_safe::compress_bound(decoded) as u64 + 32)
}

fn read_u64(reader: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

impl LiveIndex {
    /// Write one checksummed zstd frame and atomically replace the cache file.
    /// The versioned payload contains a record count and length-prefixed bytes
    /// for each known live lock. The result is the physical file size in bytes.
    pub fn save_openings(&self, path: &Path) -> io::Result<u64> {
        let limit = file_limit(self.budget)?;
        let name = path.file_name().ok_or_else(|| {
            io::Error::new(ErrorKind::InvalidInput, "checkpoint path needs a file name")
        })?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut temporary_name = name.to_os_string();
        temporary_name.push(format!(
            ".{}-{}.tmp",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        ));
        let temporary = parent.join(temporary_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        let result = (|| {
            let openings = self
                .slots
                .values()
                .filter(|slot| slot.refs != 0)
                .filter_map(|slot| slot.opening.as_deref());
            let (count, raw_bytes) = openings
                .clone()
                .fold((0_u64, HEADER_BYTES), |(count, len), bytes| {
                    (count + 1, len + size_of::<u64>() + bytes.len())
                });
            let mut encoder = zstd::Encoder::new(file, 3)?;
            encoder.window_log(WINDOW_LOG)?;
            encoder.include_checksum(true)?;
            encoder.set_pledged_src_size(Some(raw_bytes as u64))?;
            encoder.write_all(MAGIC)?;
            encoder.write_all(&count.to_le_bytes())?;
            for script in openings {
                encoder.write_all(&(script.len() as u64).to_le_bytes())?;
                encoder.write_all(script)?;
            }
            let file = encoder.finish()?;
            let size = file.metadata()?.len();
            if size > limit {
                return Err(invalid("checkpoint exceeds the compressed size limit"));
            }
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, path)?;
            Ok(size)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        #[cfg(unix)]
        if result.is_ok() {
            File::open(parent)?.sync_all()?;
        }
        result
    }

    /// Load newly anchored openings into the current ledger and return how many
    /// were stored. Previously known and stale openings do not count.
    ///
    /// The wire charge is the script size plus the same fixed charge as a live
    /// record. Every record must fit the script limit and their combined charge
    /// must fit the configured budget. Disk input is bounded by zstd's compression
    /// bound on that budget plus the header and frame overhead. Validation stages
    /// O(budget) bytes and zstd uses a 1 MiB maximum window plus its I/O buffers.
    ///
    /// The index remains unchanged if validation fails or if all new live
    /// openings cannot fit with the existing live openings (StorageFull).
    /// Successful admission can evict older grace entries.
    pub fn load_openings(&mut self, path: &Path) -> io::Result<usize> {
        let scripts = read_checkpoint(path, self.budget)?;

        let grace_charge: usize = self
            .expiry
            .values()
            .map(|key| RECORD_CHARGE + self.slots[key].opening.as_ref().unwrap().len())
            .sum();
        let mut capacity = self.budget.bytes - (self.charged - grace_charge);
        let mut keys = HashSet::new();
        for script in &scripts {
            let key = pay_to_script_hash_script(script);
            let needs_space = self
                .slots
                .get(&key)
                .is_some_and(|slot| slot.refs != 0 && slot.opening.is_none());
            if !keys.insert(key) {
                return Err(invalid("duplicate checkpoint lock"));
            }
            if needs_space {
                capacity = capacity
                    .checked_sub(RECORD_CHARGE + script.len())
                    .ok_or_else(|| io::Error::from(ErrorKind::StorageFull))?;
            }
        }
        drop(keys);
        Ok(scripts
            .into_iter()
            .map(|script| self.admit(script))
            .filter(|status| *status == Admission::Stored)
            .count())
    }
}

fn read_checkpoint(path: &Path, budget: Budget) -> io::Result<Vec<Box<[u8]>>> {
    let limit = file_limit(budget)?;
    let metadata = path.metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(invalid("checkpoint must be a bounded regular file"));
    }
    let mut file = File::open(path)?;
    let mut frame = [0; 5];
    file.read_exact(&mut frame)?;
    // The fifth byte is the zstd frame descriptor. Bit 2 requires a checksum.
    if frame[..4] != [0x28, 0xb5, 0x2f, 0xfd] || frame[4] & 4 == 0 {
        return Err(invalid("checkpoint requires a checksummed zstd frame"));
    }
    file.rewind()?;
    let mut decoder = zstd::Decoder::new(file.take(limit + 1))?.single_frame();
    decoder.window_log_max(WINDOW_LOG)?;
    let mut magic = [0; MAGIC.len()];
    decoder.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(invalid("unknown checkpoint format"));
    }
    let count = read_u64(&mut decoder)?;
    if count > (budget.bytes / RECORD_CHARGE) as u64 {
        return Err(invalid("checkpoint record count exceeds budget"));
    }
    let mut scripts = Vec::new();
    let mut remaining = budget.bytes;
    for _ in 0..count {
        let size = read_u64(&mut decoder)?;
        let len = usize::try_from(size)
            .ok()
            .filter(|&len| len <= budget.max_script)
            .ok_or_else(|| invalid("checkpoint script exceeds size limit"))?;
        remaining = remaining
            .checked_sub(RECORD_CHARGE)
            .and_then(|free| free.checked_sub(len))
            .ok_or_else(|| invalid("checkpoint records exceed budget"))?;
        let mut script = Vec::new();
        // Allocate only for bytes actually decoded, even if a length is large.
        (&mut decoder).take(size).read_to_end(&mut script)?;
        if script.len() != len {
            return Err(invalid("truncated checkpoint script"));
        }
        scripts.push(script.into_boxed_slice());
    }
    // Drive zstd through the checksum and reject extra decoded or physical bytes.
    if decoder.read(&mut [0])? != 0 || !decoder.finish().fill_buf()?.is_empty() {
        return Err(invalid("checkpoint has trailing data"));
    }
    Ok(scripts)
}
