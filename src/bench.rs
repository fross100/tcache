//! Small O_DIRECT disk benchmark shared by the GUI's Benchmark dialog and by
//! `optane-cache-gui --bench <volume> [seconds]` for headless runs.
//!
//! All passes use a single thread and queue depth 1 on a temporary 512 MiB file at
//! the root of the cached mount: sequential read, random 4 KiB read, sequential
//! write. Buffers are page aligned so O_DIRECT works without bouncing.

use std::alloc::{Layout, alloc, dealloc};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Size of the temporary test file (also the working set of the random pass).
pub const TEST_FILE_SIZE: u64 = 512 * 1024 * 1024;
pub const TEST_FILE_NAME: &str = ".optane-cache-bench.tmp";

const SEQ_CHUNK: usize = 1024 * 1024;
const RAND_CHUNK: usize = 4096;

pub fn test_path(mount: &str) -> PathBuf {
    Path::new(mount).join(TEST_FILE_NAME)
}

#[derive(Clone, Debug)]
pub struct PhaseResult {
    pub bytes: u64,
    pub ops: u64,
    pub elapsed: Duration,
    pub cancelled: bool,
}

impl PhaseResult {
    pub fn mb_per_s(&self) -> f64 {
        let s = self.elapsed.as_secs_f64();
        if s > 0.0 { self.bytes as f64 / 1_000_000.0 / s } else { 0.0 }
    }

    pub fn avg_ms(&self) -> f64 {
        if self.ops > 0 { self.elapsed.as_secs_f64() * 1000.0 / self.ops as f64 } else { 0.0 }
    }
}

/// Page-aligned heap buffer (required for O_DIRECT).
struct AlignedBuf {
    ptr: *mut u8,
    layout: Layout,
}

impl AlignedBuf {
    fn new(len: usize) -> Result<Self, String> {
        let layout = Layout::from_size_align(len, 4096).map_err(|e| e.to_string())?;
        let ptr = unsafe { alloc(layout) };
        if ptr.is_null() {
            return Err("out of memory allocating the benchmark buffer".into());
        }
        Ok(Self { ptr, layout })
    }

    fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.layout.size()) }
    }

    fn as_mut_slice(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        unsafe { dealloc(self.ptr, self.layout) }
    }
}

struct Rng(u64);

impl Rng {
    fn new() -> Self {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x1234_5678);
        Self(nanos | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

fn fill_random(buf: &mut [u8], rng: &mut Rng) {
    let mut i = 0;
    while i + 8 <= buf.len() {
        buf[i..i + 8].copy_from_slice(&rng.next().to_le_bytes());
        i += 8;
    }
    for b in &mut buf[i..] {
        *b = rng.next() as u8;
    }
}

fn open_err(path: &Path, e: std::io::Error) -> String {
    format!("cannot open {}: {e}", path.display())
}

/// Create (or truncate) the test file, fill it with pseudo-random data and fsync it.
pub fn prepare_file(mount: &str, size: u64, cancel: &AtomicBool) -> Result<(), String> {
    let path = test_path(mount);
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    let mut buf = AlignedBuf::new(SEQ_CHUNK)?;
    fill_random(buf.as_mut_slice(), &mut Rng::new());
    let mut written = 0u64;
    while written < size {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err("cancelled".into());
        }
        let n = std::cmp::min(SEQ_CHUNK as u64, size - written) as usize;
        file.write_all(&buf.as_slice()[..n]).map_err(|e| format!("writing the test file failed: {e}"))?;
        written += n as u64;
    }
    file.sync_all().map_err(|e| format!("fsync of the test file failed: {e}"))?;
    Ok(())
}

/// Remove the test file; missing file is fine.
pub fn remove_file(mount: &str) {
    let _ = std::fs::remove_file(test_path(mount));
}

pub fn remove_file_checked(mount: &str) -> Result<(), String> {
    let path = test_path(mount);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
    }
}

fn open_direct(mount: &str, write: bool) -> Result<File, String> {
    let path = test_path(mount);
    OpenOptions::new()
        .read(!write)
        .write(write)
        .custom_flags(libc::O_DIRECT)
        .open(&path)
        .map_err(|e| open_err(&path, e))
}

/// Sequential O_DIRECT read in 1 MiB chunks, wrapping around the file until `duration`.
pub fn seq_read(mount: &str, file_size: u64, duration: Duration, cancel: &AtomicBool) -> Result<PhaseResult, String> {
    let file = open_direct(mount, false)?;
    let mut buf = AlignedBuf::new(SEQ_CHUNK)?;
    let start = Instant::now();
    let mut bytes = 0u64;
    let mut ops = 0u64;
    let mut offset = 0u64;
    while start.elapsed() < duration {
        if cancel.load(Ordering::Relaxed) {
            return Ok(PhaseResult { bytes, ops, elapsed: start.elapsed(), cancelled: true });
        }
        if offset + SEQ_CHUNK as u64 > file_size {
            offset = 0;
        }
        let n = std::cmp::min(SEQ_CHUNK as u64, file_size - offset) as usize;
        let read = file.read_at(&mut buf.as_mut_slice()[..n], offset).map_err(|e| format!("read failed: {e}"))?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        ops += 1;
        offset += read as u64;
    }
    Ok(PhaseResult { bytes, ops, elapsed: start.elapsed(), cancelled: false })
}

/// Random 4 KiB O_DIRECT reads across the file, queue depth 1, until `duration`.
pub fn rand_read(mount: &str, file_size: u64, duration: Duration, cancel: &AtomicBool) -> Result<PhaseResult, String> {
    let file = open_direct(mount, false)?;
    let mut buf = AlignedBuf::new(RAND_CHUNK)?;
    let blocks = (file_size / RAND_CHUNK as u64).max(1);
    let mut rng = Rng::new();
    let start = Instant::now();
    let mut bytes = 0u64;
    let mut ops = 0u64;
    let mut since_cancel_check = 0u32;
    while start.elapsed() < duration {
        if since_cancel_check >= 64 {
            since_cancel_check = 0;
            if cancel.load(Ordering::Relaxed) {
                return Ok(PhaseResult { bytes, ops, elapsed: start.elapsed(), cancelled: true });
            }
        }
        since_cancel_check += 1;
        let offset = (rng.next() % blocks) * RAND_CHUNK as u64;
        let read = file.read_at(&mut buf.as_mut_slice()[..RAND_CHUNK], offset).map_err(|e| format!("read failed: {e}"))?;
        bytes += read as u64;
        ops += 1;
    }
    Ok(PhaseResult { bytes, ops, elapsed: start.elapsed(), cancelled: false })
}

/// Sequential O_DIRECT write in 1 MiB chunks, wrapping around the file until `duration`.
/// The file is fsynced after the timed loop; the fsync is not part of the reported speed.
pub fn seq_write(mount: &str, file_size: u64, duration: Duration, cancel: &AtomicBool) -> Result<PhaseResult, String> {
    let file = open_direct(mount, true)?;
    let mut buf = AlignedBuf::new(SEQ_CHUNK)?;
    fill_random(buf.as_mut_slice(), &mut Rng::new());
    let start = Instant::now();
    let mut bytes = 0u64;
    let mut ops = 0u64;
    let mut offset = 0u64;
    while start.elapsed() < duration {
        if cancel.load(Ordering::Relaxed) {
            return Ok(PhaseResult { bytes, ops, elapsed: start.elapsed(), cancelled: true });
        }
        if offset + SEQ_CHUNK as u64 > file_size {
            offset = 0;
        }
        let n = std::cmp::min(SEQ_CHUNK as u64, file_size - offset) as usize;
        file.write_all_at(&buf.as_slice()[..n], offset).map_err(|e| format!("write failed: {e}"))?;
        bytes += n as u64;
        ops += 1;
        offset += n as u64;
    }
    let elapsed = start.elapsed();
    file.sync_all().map_err(|e| format!("fsync after the write pass failed: {e}"))?;
    Ok(PhaseResult { bytes, ops, elapsed, cancelled: false })
}

/// Rough free-space check before creating the 512 MiB test file.
pub fn has_free_space(mount: &str, needed: u64) -> bool {
    let Ok(c_mount) = std::ffi::CString::new(mount) else {
        return false;
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_mount.as_ptr(), &mut st) } != 0 {
        return false;
    }
    let avail = (st.f_bavail as u64).saturating_mul(st.f_frsize as u64);
    avail >= needed
}
