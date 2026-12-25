//! Local audio files: folder scanning, `spotify:local:` URI registry and
//! conversion to playable [`Track`] values. Decoding itself lives in
//! `rustify-audio::decode_file` (Symphonia: MP3/AAC/FLAC/Ogg/WAV).

use crate::catalog::{AlbumRef, ArtistRef, ImageSet, ImageSource, Track};
use crate::error::SpotifyError;
use crate::user_data::data_dir;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

const AUDIO_EXTS: &[&str] = &["mp3", "flac", "ogg", "oga", "wav", "m4a", "aac"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalFile {
    pub uri: String,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

impl LocalFile {
    pub fn as_track(&self) -> Track {
        let artists = if self.artist.is_empty() {
            Vec::new()
        } else {
            vec![ArtistRef {
                uri: String::new(),
                name: self.artist.clone(),
            }]
        };
        Track {
            uri: self.uri.clone(),
            title: self.title.clone(),
            artists,
            artist_names: if self.artist.is_empty() {
                "Unknown artist".into()
            } else {
                self.artist.clone()
            },
            album: if self.album.is_empty() {
                None
            } else {
                Some(AlbumRef {
                    uri: String::new(),
                    name: self.album.clone(),
                })
            },
            duration_ms: self.duration_ms,
            art: ImageSet { sources: vec![ImageSource { url: format!("rustify-local-cover:{}", self.uri), ..Default::default() }] },
            color: None,
            playable: true,
            explicit: false,
            track_number: 0,
            disc_number: 0,
            playcount: None,
            added_at: String::new(),
            narration: None,
        }
    }
}

pub fn registry_path() -> PathBuf {
    data_dir().join("local_files.json")
}

pub fn load_registry_from(path: &Path) -> Vec<LocalFile> {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn load_registry() -> Vec<LocalFile> {
    load_registry_from(&registry_path())
}

pub fn save_registry_to(path: &Path, files: &[LocalFile]) -> Result<(), SpotifyError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(files)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn save_registry(files: &[LocalFile]) -> Result<(), SpotifyError> {
    save_registry_to(&registry_path(), files)
}

fn enc_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn path_hash(path: &Path) -> String {
    let mut h = DefaultHasher::new();
    path.to_string_lossy().hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

fn parse_stem(stem: &str) -> (String, String) {
    if let Some((artist, title)) = stem.split_once(" - ") {
        let artist = artist.trim();
        let title = title.trim();
        if !artist.is_empty() && !title.is_empty() {
            return (artist.to_string(), title.to_string());
        }
    }
    ("Local Files".to_string(), stem.trim().to_string())
}

fn make_uri(artist: &str, album: &str, title: &str, duration_ms: u64) -> String {
    format!(
        "spotify:local:{}:{}:{}:{}",
        enc_component(artist),
        enc_component(album),
        enc_component(title),
        duration_ms
    )
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() { continue; }
        #[cfg(windows)]
        if kind.is_dir() {
            use std::os::windows::fs::MetadataExt;
            // Do not descend into directory junctions (including loops).
            if entry.metadata().is_ok_and(|m| m.file_attributes() & 0x400 != 0) { continue; }
        }
        if kind.is_dir() {
            collect_files(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if AUDIO_EXTS.iter().any(|x| ext.eq_ignore_ascii_case(x)) {
                out.push(path);
            }
        }
    }
}

/// The tags of a file, and where it has none its name and folder. `known` is the
/// uri it had before: history and queues refer to it, so new tags do not change it.
fn local_file_from_path(path: &Path, known: Option<&String>, existing: &HashSet<String>) -> LocalFile {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .to_string();
    let info = rustify_audio::probe_info(path).unwrap_or_default();
    let (artist, title) = match (info.artist.is_empty(), info.title.is_empty()) {
        (false, false) => (info.artist, info.title),
        (true, true) => parse_stem(&stem),
        (true, false) => (parse_stem(&stem).0, info.title),
        (false, true) => (info.artist, parse_stem(&stem).1),
    };
    let album = if info.album.is_empty() {
        path.parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Local Files")
            .to_string()
    } else {
        info.album
    };
    let duration_ms = info.duration_ms;
    let mut uri = known.cloned().unwrap_or_else(|| make_uri(&artist, &album, &title, duration_ms));
    if existing.contains(&uri) {
        uri = format!("{uri}:{}", path_hash(path));
    }
    LocalFile {
        uri,
        path: path.to_path_buf(),
        title,
        artist,
        album,
        duration_ms,
    }
}

/// Scans `folders` recursively, replaces registry entries for those folders and
/// persists the merged registry. Returns the complete updated registry.
pub fn scan_and_register(folders: &[PathBuf]) -> Result<Vec<LocalFile>, SpotifyError> {
    let mut existing = load_registry();
    let mut paths: Vec<PathBuf> = Vec::new();
    for folder in folders {
        // A disconnected drive should not erase the previous index.
        fs::read_dir(folder)?;
        collect_files(folder, &mut paths);
    }
    paths.sort();
    paths.dedup();
    let known: HashMap<PathBuf, String> = existing.iter().map(|f| (f.path.clone(), f.uri.clone())).collect();
    // Remove old entries that belong to the rescanned folders.
    existing.retain(|f| {
        !folders
            .iter()
            .any(|folder| f.path.starts_with(folder))
    });
    let mut ids: HashSet<_> = existing.iter().map(|f| f.uri.clone()).collect();
    for path in paths {
        let entry = local_file_from_path(&path, known.get(&path), &ids);
        ids.insert(entry.uri.clone());
        existing.push(entry);
    }
    existing.sort_by(|a, b| {
        a.artist
            .to_lowercase()
            .cmp(&b.artist.to_lowercase())
            .then_with(|| a.album.to_lowercase().cmp(&b.album.to_lowercase()))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    save_registry(&existing)?;
    Ok(existing)
}

/// Adds one song that's anywhere, without its folder. `None` if it isn't one that can be played.
pub fn add_file(path: &Path) -> Option<Track> {
    let ext = path.extension()?.to_str()?;
    if !AUDIO_EXTS.iter().any(|x| ext.eq_ignore_ascii_case(x)) {
        return None;
    }
    let mut all = load_registry();
    if let Some(known) = all.iter().find(|f| f.path == path) {
        return Some(known.as_track());
    }
    let made = local_file_from_path(path, None, &all.iter().map(|f| f.uri.clone()).collect());
    let track = (made.duration_ms > 0).then(|| made.as_track())?;
    all.push(made);
    save_registry(&all).ok()?;
    Some(track)
}

pub fn cover_for_url(url: &str) -> Option<Vec<u8>> {
    let uri = url.strip_prefix("rustify-local-cover:")?;
    let path = path_for_uri(uri)?;
    rustify_audio::local::probe_embedded_cover(&path)
}

pub fn lyric_sidecar(path: &Path) -> Option<(bool, Vec<u8>)> {
    let (timed, bytes) = rustify_audio::local::read_lyric_sidecar(path)?;
    Some((timed, rustify_audio::text::decode(&bytes).into_bytes()))
}

pub fn path_for_uri(uri: &str) -> Option<PathBuf> {
    load_registry()
        .into_iter()
        .find(|f| f.uri == uri)
        .map(|f| f.path)
}

pub fn entry_for_uri(uri: &str) -> Option<LocalFile> {
    load_registry().into_iter().find(|f| f.uri == uri)
}

pub fn track_for_uri(uri: &str) -> Option<Track> {
    entry_for_uri(uri).map(|f| f.as_track())
}

pub fn all_tracks() -> Vec<Track> {
    load_registry().iter().map(LocalFile::as_track).collect()
}

/// True for local-file URIs handled without any Spotify network request.
pub fn is_local_uri(uri: &str) -> bool {
    uri.starts_with("spotify:local:")
}

/// True for local-file URIs or `file://` paths.
pub fn is_playable_local(uri: &str) -> bool {
    is_local_uri(uri) || uri.starts_with("file://")
}

/// Filesystem-safe base name for a downloaded track: `Artist - Title`.
fn export_file_base(track: &Track) -> String {
    let title = track.title.trim();
    let title = if title.is_empty() { "Track" } else { title };
    let artists = track.artist_names.trim();
    let raw = if artists.is_empty() {
        title.to_string()
    } else {
        format!("{artists} - {title}")
    };
    let mut clean = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let ch = if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            '_'
        } else {
            ch
        };
        clean.push(ch);
    }
    let clean = clean.trim().trim_end_matches(['.', ' ']).trim();
    let clean: String = clean.chars().take(120).collect();
    let clean = clean.trim_end_matches(['.', ' ']).trim();
    let clean = if clean.is_empty() { "Track" } else { clean };
    let stem = clean.split('.').next().unwrap_or(clean).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{clean}")
    } else {
        clean.to_string()
    }
}

/// Copies a registered local Vorbis file, keeping complete Ogg pages and avoiding overwrite.
pub fn export_local_ogg(uri: &str, dir: &Path) -> std::io::Result<PathBuf> {
    let entry = entry_for_uri(uri).ok_or(std::io::ErrorKind::NotFound)?;
    export_local_entry(&entry, dir)
}

fn export_local_entry(entry: &LocalFile, dir: &Path) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let data = fs::read(&entry.path)?;
    let (start, end) = rustify_audio::ogg::ogg_stream_bounds(&data).map_err(std::io::Error::other)?;
    let data = &data[start..end];
    if rustify_audio::vorbis_info(data).is_err() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "Not an Ogg Vorbis file"));
    }
    let base = export_file_base(&entry.as_track());
    for n in 1..=u32::MAX {
        let path = dir.join(if n == 1 { format!("{base}.ogg") } else { format!("{base} ({n}).ogg") });
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(data) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_local_vorbis_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("sweep.ogg");
        fs::write(&source, include_bytes!("../../rustify-audio/testdata/sweep.ogg")).unwrap();
        let track = LocalFile { uri: "spotify:local:test".into(), path: source, title: "Sweep".into(), artist: "Test".into(), album: String::new(), duration_ms: 1 };
        let first = export_local_entry(&track, dir.path()).unwrap();
        let second = export_local_entry(&track, dir.path()).unwrap();
        assert_ne!(first, second);
        let decoded = rustify_audio::decode_ogg_vorbis(&fs::read(&first).unwrap()).unwrap();
        assert!(decoded.frames() > 0);
        assert_eq!(fs::read(first).unwrap(), fs::read(second).unwrap());
    }

    #[test]
    fn parses_artist_title_and_makes_uri() {
        let (artist, title) = parse_stem("Daft Punk - Instant Crush");
        assert_eq!(artist, "Daft Punk");
        assert_eq!(title, "Instant Crush");
        assert_eq!(parse_stem("Untitled"), ("Local Files".into(), "Untitled".into()));
        assert_eq!(
            make_uri("A B", "Alb", "T:1", 1234),
            "spotify:local:A%20B:Alb:T%3A1:1234"
        );
        assert!(is_local_uri("spotify:local:A:Alb:T:1234"));
    }

    #[test]
    fn registry_roundtrip() {
        let dir = std::env::temp_dir().join(format!("rustify-local-test-{}", std::process::id()));
        let path = dir.join("local_files.json");
        let _ = fs::remove_dir_all(&dir);
        let files = vec![LocalFile {
            uri: "spotify:local:A:Alb:T:100".into(),
            path: PathBuf::from("C:/music/a.mp3"),
            title: "T".into(),
            artist: "A".into(),
            album: "Alb".into(),
            duration_ms: 100,
        }];
        save_registry_to(&path, &files).unwrap();
        let loaded = load_registry_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].uri, "spotify:local:A:Alb:T:100");
        let _ = fs::remove_dir_all(&dir);
    }
}
