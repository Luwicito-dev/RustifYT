//! On-disk cache for decrypted Ogg audio files.

use crate::error::SpotifyError;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

/// Some 250 songs at 320 kbps, or 60 without loss.
/// The same for whoever writes in it, whatever the listener chose.
static MOST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(2048 << 20);

#[derive(Clone, Debug)]
pub struct AudioCache {
    dir: PathBuf,
    max_bytes: u64,
}

/// Whether the account gives the best there is, so that what was kept from before is asked for again.
static BEST: AtomicBool = AtomicBool::new(false);
pub fn set_best(yes: bool) {
    BEST.store(yes, Relaxed);
}
/// Written next to a song's format when the account gave the best of it.
const FULL: &str = "best";
/// Kept with less than the account gives now.
fn outgrown(note: &str) -> bool {
    use crate::spclient::{audio_quality, AudioQuality};
    let mut words = note.split_whitespace();
    let low = matches!(words.next(), Some("0" | "1"));
    low && words.next() != Some(FULL) && BEST.load(Relaxed) && !matches!(audio_quality(), AudioQuality::Normal | AudioQuality::Low) && !crate::offline::no_network()
}

impl AudioCache {
    /// Default cache directory: `%LOCALAPPDATA%\rustify\cache\audio`
    /// (or `$RUSTIFY_CACHE/audio` when set).
    pub fn default_dir() -> Self {
        let base = if let Ok(p) = std::env::var("RUSTIFY_CACHE") {
            PathBuf::from(p)
        } else {
            crate::user_data::data_dir().join("cache")
        };
        Self {
            dir: base.join("audio"),
            max_bytes: MOST.load(Relaxed),
        }
    }

    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
        }
    }

    /// What the default one may take from now on.
    pub fn limit(bytes: u64) {
        MOST.store(bytes, Relaxed);
    }

    /// Makes room now, as when the limit was lowered.
    pub fn tidy(&self) {
        self.prune();
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    fn key(uri: &str) -> String {
        let raw = uri.strip_prefix("spotify:track:").unwrap_or(uri);
        let clean: String = raw
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        format!("{clean}.{}", crate::spclient::audio_quality().cache_tag())
    }

    fn data_path(&self, uri: &str) -> PathBuf {
        self.dir.join(format!("{}.ogg", Self::key(uri)))
    }

    fn format_path(&self, uri: &str) -> PathBuf {
        self.dir.join(format!("{}.fmt", Self::key(uri)))
    }

    /// Keep a handle to the same file even if the cache is pruned during playback.
    pub fn open(&self, uri: &str) -> Option<(u32, fs::File)> {
        // What was downloaded to stay comes first: it's the best there is of it.
        if let Some(kept) = crate::offline::open(uri) {
            return Some(kept);
        }
        if fs::read_to_string(self.format_path(uri)).is_ok_and(|n| outgrown(&n)) {
            return None;
        }
        self.open_any(uri)
    }
    /// What there is of it, even if the account gives better now.
    pub fn open_any(&self, uri: &str) -> Option<(u32, fs::File)> {
        let path = self.data_path(uri);
        let file = fs::File::open(&path).ok()?;
        let meta = file.metadata().ok()?;
        if meta.len() < 64 {
            return None;
        }
        // What was heard last is the last to go.
        let old = meta.modified().ok().and_then(|t| t.elapsed().ok());
        if old.is_some_and(|t| t > Duration::from_secs(3600)) {
            if let Ok(f) = fs::OpenOptions::new().write(true).open(&path) {
                let _ = f.set_modified(SystemTime::now());
            }
        }
        let format = fs::read_to_string(self.format_path(uri))
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<u32>().ok())
            .unwrap_or(1);
        Some((format, file))
    }

    pub fn get(&self, uri: &str) -> Option<(u32, Vec<u8>)> {
        use std::io::Read;
        let (format, mut file) = self.open(uri)?;
        let mut data = Vec::new();
        file.read_to_end(&mut data).ok()?;
        Some((format, data))
    }

    /// Writes the decrypted file atomically and prunes old entries above the
    /// configured cache limit.
    pub fn put(&self, uri: &str, format: u32, data: &[u8]) -> Result<(), SpotifyError> {
        if data.len() < 64 {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let data_path = self.data_path(uri);
        let fmt_path = self.format_path(uri);
        // The same song may be getting ready twice at once: each writes a file of its own.
        static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let turn = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let place = |path: &Path, bytes: &[u8]| {
            let tmp = path.with_extension(format!("{}-{turn}.tmp", std::process::id()));
            let done = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, path));
            if done.is_err() {
                let _ = fs::remove_file(&tmp);
            }
            done
        };
        // The format first: a song without it would be taken for another quality.
        let note = if BEST.load(Relaxed) { format!("{format} {FULL}") } else { format.to_string() };
        place(&fmt_path, note.as_bytes())?;
        place(&data_path, data)?;
        self.prune();
        Ok(())
    }

    pub fn remove(&self, uri: &str) {
        crate::offline::broken(uri);
        let _ = fs::remove_file(self.data_path(uri));
        let _ = fs::remove_file(self.format_path(uri));
    }

    fn prune(&self) {
        let mut entries: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        let Ok(read) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut total = 0u64;
        for entry in read.flatten() {
            let path = entry.path();
            // Left halfway by a program that was closed.
            if path.extension().is_some_and(|e| e == "tmp") {
                let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
                if old.is_some_and(|t| t > Duration::from_secs(3600)) {
                    let _ = fs::remove_file(&path);
                }
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("ogg") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(meta.len());
            entries.push((modified, meta.len(), path));
        }
        if total <= self.max_bytes {
            return;
        }
        entries.sort_by_key(|(t, _, _)| std::cmp::Reverse(*t));
        // YouTube's come again at once and Spotify gives few a minute: but for the last ones,
        // YouTube's go first.
        let mut seen = 0;
        let mut entries: Vec<_> = entries
            .into_iter()
            .map(|(t, len, path)| {
                let again = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("youtube_track_"));
                seen += again as usize;
                (!(again && seen > 12), t, len, path)
            })
            .collect();
        entries.sort_by_key(|(stays, t, ..)| (*stays, *t));
        for (_, _, len, path) in entries {
            if total <= self.max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(len);
                let fmt = path.with_extension("fmt");
                let _ = fs::remove_file(fmt);
            }
        }
    }
}

#[allow(dead_code)]
pub fn cache_age(path: &Path) -> Option<Duration> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    modified.elapsed().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the account gives is one for all.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[test]
    fn a_better_account_asks_again_once() {
        let _one = ONE.lock();
        let dir = std::env::temp_dir().join(format!("rustify-cache-best-{}", std::process::id()));
        let cache = AudioCache::new(&dir, 1 << 20);
        let (old, full) = ("spotify:track:old", "spotify:track:full");
        cache.put(old, 1, &[7u8; 512]).unwrap();
        cache.put(full, 2, &[7u8; 512]).unwrap();
        set_best(true);
        let (seen, still) = (cache.open(old).is_none(), cache.open(full).is_some());
        // Nothing else to be had, it's still there; and a song that has no more isn't asked for again.
        let any = cache.open_any(old).is_some();
        cache.put(old, 1, &[8u8; 512]).unwrap();
        let settled = cache.open(old).map(|f| f.0);
        set_best(false);
        let _ = fs::remove_dir_all(&dir);
        assert!(seen && still && any);
        assert_eq!(settled, Some(1));
    }

    #[test]
    fn what_comes_again_at_once_goes_first() {
        let _one = ONE.lock();
        let dir = std::env::temp_dir().join(format!("rustify-cache-order-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir, 30 * 512);
        let uri = |i: i32| if i < 10 { format!("spotify:track:s{i}") } else { format!("youtube:track:y{i}") };
        for i in 0..40 {
            cache.put(&uri(i), 1, &[7u8; 512]).unwrap();
            let when = SystemTime::now() - Duration::from_secs(3000 - 60 * i as u64);
            fs::OpenOptions::new().write(true).open(cache.data_path(&uri(i))).unwrap().set_modified(when).unwrap();
        }
        cache.put(&uri(40), 1, &[7u8; 512]).unwrap();
        let there: Vec<i32> = (0..41).filter(|&i| cache.open_any(&uri(i)).is_some()).collect();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(there, (0..10).chain(21..41).collect::<Vec<_>>());
    }

    #[test]
    fn roundtrip_and_prune() {
        let _one = ONE.lock();
        let dir = std::env::temp_dir().join(format!(
            "rustify-cache-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let cache = AudioCache::new(&dir, 1024);
        let uri = "spotify:track:abc123";
        let data = vec![7u8; 512];
        cache.put(uri, 1, &data).unwrap();
        assert_eq!(cache.get(uri).map(|(f, d)| (f, d.len())), Some((1, 512)));
        // Being heard makes it recent again.
        let old = SystemTime::now() - Duration::from_secs(7200);
        fs::OpenOptions::new().write(true).open(cache.data_path(uri)).unwrap().set_modified(old).unwrap();
        cache.open(uri).unwrap();
        assert!(cache_age(&cache.data_path(uri)).unwrap() < Duration::from_secs(60));
        let (_, mut reader) = cache.open(uri).unwrap();
        cache.remove(uri);
        assert!(cache.open(uri).is_none());
        let mut read = Vec::new();
        std::io::Read::read_to_end(&mut reader, &mut read).unwrap();
        assert_eq!(read, data);
        drop(reader);
        let _ = fs::remove_dir_all(&dir);
    }
}
