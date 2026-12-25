//! What Aeri's cache module does for the prepared player scripts: whole writes, and
//! clearing what interrupted ones left behind.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// A spare older than this is a leftover of a write that never finished (a crash); younger,
/// it may be another task's write still under way.
const STALE_TMP_AGE: Duration = Duration::from_secs(5 * 60);

/// Write `bytes` to `path` whole: beside it first, then moved in, so a crash leaves no half
/// a file. The spare is named for this write alone, since two tasks can write one file at once.
/// If the write or the move fails, the spare goes.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Keep a cache folder in bounds: leftovers of unfinished writes go (once older than
/// `STALE_TMP_AGE`, so a write under way is left alone), then entries (files
/// ending in `ext`) that `stale` says are no use, then the least recently used until the
/// entries take at most `cap` bytes. Returns how many were evicted for room, and the bytes left.
pub fn trim(dir: &Path, ext: &str, cap: u64, stale: impl Fn(&Path, &std::fs::Metadata) -> bool) -> (usize, u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, 0) };
    let mut kept = Vec::new();
    for e in rd.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(ext) {
            let old = meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age > STALE_TMP_AGE);
            if name.ends_with(".tmp") && old {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        if stale(&path, &meta) {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        kept.push((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len(), path));
    }
    let mut total: u64 = kept.iter().map(|k| k.1).sum();
    let mut evicted = 0;
    if total > cap {
        kept.sort_by_key(|k| k.0);
        for (_, len, path) in kept {
            if total <= cap {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
                evicted += 1;
            }
        }
    }
    (evicted, total)
}
