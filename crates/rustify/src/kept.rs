//! Songs liked without an account of their service: they stay in this computer, and show in
//! Liked Songs with the others.
use super::*;
use std::sync::Mutex;

static KEPT: Mutex<Option<Vec<Track>>> = Mutex::new(None);

fn path() -> PathBuf {
    user_data::data_dir().join("likes.json")
}
fn with<T>(f: impl FnOnce(&mut Vec<Track>) -> T) -> T {
    let mut kept = KEPT.lock().unwrap_or_else(|k| k.into_inner());
    f(kept.get_or_insert_with(|| if cfg!(test) { Vec::new() } else { user_data::read_whole(&path()).unwrap_or_default() }))
}
/// The latest first.
pub fn all() -> Vec<Track> {
    with(|k| k.clone())
}
pub fn set(t: &Track, on: bool) -> std::io::Result<()> {
    with(|k| {
        let had = k.len();
        k.retain(|x| x.uri != t.uri);
        if on {
            k.insert(0, Track { added_at: heard::iso(session::now_ms() / 1000), ..t.clone() });
        }
        if cfg!(test) || !on && had == k.len() {
            return Ok(());
        }
        user_data::write_whole(&path(), &serde_json::to_vec(k)?)
    })
}

#[test]
fn a_song_is_kept_once() {
    let song = |u: &str| Track { uri: u.into(), ..Default::default() };
    for u in ["a", "b", "a"] {
        set(&song(u), true).unwrap();
    }
    assert_eq!(all().iter().map(|t| t.uri.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    set(&song("b"), false).unwrap();
    assert_eq!(all().len(), 1);
    set(&song("a"), false).unwrap();
}
