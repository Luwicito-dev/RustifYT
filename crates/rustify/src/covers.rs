//! Covers kept on disk, so a page seen before comes back at once and with no network.
use super::*;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::SystemTime;

/// What they may take before the ones not seen for longest go.
const MOST: u64 = 400 * 1024 * 1024;

pub fn dir() -> PathBuf {
    user_data::data_dir().join("cache").join("covers")
}
fn name(url: &str) -> String {
    // Two different hashes: the name is all that says whose cover it is.
    let of = |seed: u8| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (seed, url).hash(&mut h);
        h.finish()
    };
    format!("{:016x}{:016x}", of(1), of(2))
}
/// The file of what's kept under that name.
pub fn place(dir: &Path, url: &str) -> PathBuf {
    dir.join(name(url))
}
pub fn get(dir: &Path, url: &str) -> Option<Vec<u8>> {
    let path = dir.join(name(url));
    let data = std::fs::read(&path).ok().filter(|d| !d.is_empty())?;
    // Marked as seen, at most once a day.
    let old = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().is_ok_and(|t| t.as_secs() > 86_400);
    if old {
        let _ = std::fs::File::options().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
    }
    Some(data)
}
pub fn put(dir: &Path, url: &str, data: &[u8]) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let to = dir.join(name(url));
    let tmp = to.with_extension(format!("{n}.tmp"));
    let _ = std::fs::create_dir_all(dir);
    if std::fs::write(&tmp, data).and_then(|_| std::fs::rename(&tmp, &to)).is_err() {
        let _ = std::fs::remove_file(tmp);
    }
}
pub fn drop_one(dir: &Path, url: &str) {
    let _ = std::fs::remove_file(dir.join(name(url)));
}
/// Makes room. Once each time the program starts, away from the window.
pub fn tidy(dir: &Path, most: u64) {
    let Ok(all) = std::fs::read_dir(dir) else { return };
    let mut all: Vec<(SystemTime, u64, PathBuf)> = all
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            Some((m.modified().ok()?, m.len(), e.path()))
        })
        .collect();
    let mut size: u64 = all.iter().map(|f| f.1).sum();
    all.sort();
    for (_, len, path) in all {
        let left_over = path.extension().is_some_and(|x| x == "tmp");
        if (size > most || left_over) && std::fs::remove_file(path).is_ok() {
            size -= len;
        }
    }
}
pub fn start() {
    std::thread::spawn(|| tidy(&dir(), MOST));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covers_come_back_and_the_oldest_make_room() {
        let dir = std::env::temp_dir().join(format!("rustify-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(get(&dir, "https://a/1").is_none());
        for i in 0..4u64 {
            let url = format!("https://a/{i}");
            put(&dir, &url, &[i as u8 + 1; 100]);
            let f = std::fs::File::options().write(true).open(dir.join(name(&url))).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(1000 - i * 100)).unwrap();
        }
        assert_eq!(get(&dir, "https://a/2").unwrap(), [3; 100]);
        tidy(&dir, 200);
        assert!(get(&dir, "https://a/0").is_none() && get(&dir, "https://a/1").is_none());
        assert!(get(&dir, "https://a/2").is_some() && get(&dir, "https://a/3").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
