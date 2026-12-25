//! Local user data that lives outside Spotify's own directories:
//! an offline/UI cache of Liked Songs and UI/player preferences under
//! `%LOCALAPPDATA%\rustify` on Windows, `~/Library/Application Support/rustify`
//! on macOS and `~/.local/share/rustify` on Linux.
//! The authoritative server-side Liked Songs
//! collection is fetched through `catalog::load_liked_songs_for` and
//! modified through `actions`.

use crate::catalog::Track;
use crate::error::SpotifyError;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        // As the system writes it: a user's name may not be plain text.
        let local = std::env::var_os("LOCALAPPDATA").filter(|p| !p.is_empty()).map(PathBuf::from);
        let home = || std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Local"));
        local.or_else(home).unwrap_or_else(std::env::temp_dir).join("rustify")
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("rustify");
            }
        }
        PathBuf::from(".rustify")
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("rustify");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home).join(".local").join("share").join("rustify");
            }
        }
        PathBuf::from(".rustify")
    }
}

/// Writes a file so that there's always a whole one: a power cut leaves the old or the new,
/// never half. An antivirus or a synced folder can hold it for a moment, so it insists.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut file = fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    let mut tries = 0;
    loop {
        match fs::rename(&tmp, path) {
            Err(_) if tries < 5 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(40 * tries));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
            Ok(()) => return Ok(()),
        }
    }
}

/// Reads what was saved. A damaged file is copied beside it, ending in `.damaged`, before
/// anything can write over it, and `None` comes back.
pub fn read_whole<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    let found = serde_json::from_slice(&bytes).ok();
    if found.is_none() {
        put_aside(path);
    }
    found
}

/// Like [`read_whole`] for settings: if one of them can't be understood, the others stay.
pub fn read_settings<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    if let Ok(all) = serde_json::from_slice(&bytes) {
        return Some(all);
    }
    put_aside(path);
    let serde_json::Value::Object(all) = serde_json::from_slice(&bytes).ok()? else { return None };
    let good = all.into_iter().filter(|(k, v)| {
        let one = serde_json::Map::from_iter([(k.clone(), v.clone())]);
        serde_json::from_value::<T>(one.into()).is_ok()
    });
    let good: serde_json::Map<_, _> = good.collect();
    serde_json::from_value(good.into()).ok()
}
fn put_aside(path: &Path) {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".damaged");
    let _ = fs::copy(path, aside);
}

/// Persistent 40-char hex device id shared by client-token and Connect.
pub fn stable_device_id() -> String {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let path = data_dir().join("device_id");
        if let Ok(raw) = fs::read_to_string(&path) {
            let id = raw.trim().to_ascii_lowercase();
            if id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return id;
            }
        }
        use ring::rand::{SecureRandom, SystemRandom};
        let mut bytes = [0u8; 20];
        let _ = SystemRandom::new().fill(&mut bytes);
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let _ = fs::create_dir_all(data_dir());
        let _ = fs::write(&path, &id);
        id
    })
    .clone()
}

pub fn liked_path() -> PathBuf {
    data_dir().join("liked.json")
}

pub fn load_liked_from(path: &Path) -> Vec<Track> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Loads the locally persisted Liked Songs collection (newest first).
pub fn load_liked() -> Vec<Track> {
    load_liked_from(&liked_path())
}

pub fn save_liked_to(path: &Path, tracks: &[Track]) -> Result<(), SpotifyError> {
    Ok(write_whole(path, &serde_json::to_vec_pretty(tracks)?)?)
}

pub fn save_liked(tracks: &[Track]) {
    let _ = save_liked_to(&liked_path(), tracks);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// 0.0..=1.0 output volume.
    pub volume: f32,
    pub shuffle: bool,
    /// "off" | "context" | "track"
    pub repeat: String,
    pub auto_advance: bool,
    /// Maximum size of the decrypted audio cache in MiB.
    pub audio_cache_limit_mb: u64,
    pub last_context_uri: String,
    pub last_context_label: String,
    pub last_track_uri: String,
    pub last_position_ms: u64,
    /// Account that owns the saved playback snapshot; empty for older prefs.
    pub last_account: String,
    /// Folders scanned for local audio files.
    #[serde(default)]
    pub local_folders: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            volume: 0.8,
            shuffle: false,
            repeat: "off".into(),
            auto_advance: true,
            audio_cache_limit_mb: 2048,
            last_context_uri: String::new(),
            last_context_label: String::new(),
            last_track_uri: String::new(),
            last_position_ms: 0,
            last_account: String::new(),
            local_folders: Vec::new(),
        }
    }
}

pub fn preferences_path() -> PathBuf {
    data_dir().join("prefs.json")
}

pub fn load_preferences_from(path: &Path) -> Preferences {
    read_settings(path).unwrap_or_default()
}

pub fn load_preferences() -> Preferences {
    load_preferences_from(&preferences_path())
}

pub fn save_preferences_to(path: &Path, prefs: &Preferences) -> Result<(), SpotifyError> {
    Ok(write_whole(path, &serde_json::to_vec_pretty(prefs)?)?)
}

pub fn save_preferences(prefs: &Preferences) {
    let _ = save_preferences_to(&preferences_path(), prefs);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Track;

    #[test]
    fn liked_roundtrip_and_missing_file() {
        let dir = std::env::temp_dir().join(format!("rustify-liked-test-{}", std::process::id()));
        let path = dir.join("liked.json");
        let _ = fs::remove_dir_all(&dir);
        assert!(load_liked_from(&path).is_empty());
        let tracks = vec![Track {
            uri: "spotify:track:a".into(),
            title: "A".into(),
            playable: true,
            ..Default::default()
        }];
        save_liked_to(&path, &tracks).unwrap();
        let loaded = load_liked_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].uri, "spotify:track:a");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_bad_setting_does_not_lose_the_others() {
        let dir = std::env::temp_dir().join(format!("rustifyt-whole-ñ-{}", std::process::id()));
        let path = dir.join("prefs.json");
        write_whole(&path, br#"{"volume":0.3,"shuffle":"what","repeat":"track"}"#).unwrap();
        let p = load_preferences_from(&path);
        assert!((p.volume - 0.3).abs() < 1e-6 && !p.shuffle && p.repeat == "track");
        assert!(dir.join("prefs.json.damaged").exists());
        // Cut in half, or all zeros after a power cut: it starts anew and says nothing.
        for bad in [&b"{\"volume\":0.3,\"sh"[..], &[0; 64], b"", b"[]"] {
            write_whole(&path, bad).unwrap();
            assert_eq!(load_preferences_from(&path).repeat, "off");
            assert!(read_whole::<Vec<u32>>(&path).is_none_or(|v| v.is_empty()));
        }
        assert!(!dir.join("prefs.json.tmp").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preferences_roundtrip() {
        let dir = std::env::temp_dir().join(format!("rustify-prefs-test-{}", std::process::id()));
        let path = dir.join("prefs.json");
        let _ = fs::remove_dir_all(&dir);
        let mut p = Preferences::default();
        p.volume = 0.42;
        p.shuffle = true;
        p.repeat = "track".into();
        save_preferences_to(&path, &p).unwrap();
        let loaded = load_preferences_from(&path);
        assert!((loaded.volume - 0.42).abs() < 1e-6);
        assert!(loaded.shuffle);
        assert_eq!(loaded.repeat, "track");
        p.last_account = "listener".into();
        p.last_track_uri = "spotify:track:test".into();
        save_preferences_to(&path, &p).unwrap();
        let loaded = load_preferences_from(&path);
        assert_eq!(loaded.last_account, "listener");
        assert_eq!(loaded.last_track_uri, "spotify:track:test");
        let _ = fs::remove_dir_all(&dir);
    }
}
