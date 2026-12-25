//! GitHub Releases update checker, downloader and iOS-style update sheet.

use super::*;
use rust_glass::accessibility::Role;
use rustify_core::user_data;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Whether there's a way to put a new version in place.
pub const FOLLOWS: bool = cfg!(any(windows, target_os = "android"));
/// Where this app's versions are published; the script that publishes says which one.
const REPO: &str = match option_env!("RUSTIFY_REPO") {
    Some(repo) => repo,
    None => "juandiegoach99-sys/RustifYT",
};
/// GitHub. Only a build made to try the updates out asks somewhere else; the key never goes there.
const API: &str = match option_env!("RUSTIFY_API") {
    Some(api) => api,
    None => "https://api.github.com",
};
/// The page that makes the key, already filled in.
pub const NEW_KEY: &str = "https://github.com/settings/personal-access-tokens/new?name=RustifYT&description=Actualizaciones+de+RustifYT&expires_in=365&contents=read";
fn key_file() -> PathBuf {
    user_data::data_dir().join("update-key")
}
/// The key that opens the repository when it's private. It stays in this computer.
pub fn key() -> Option<String> {
    fs::read_to_string(key_file()).ok().map(|k| k.trim().to_owned()).filter(|k| !k.is_empty())
}
pub fn keep_key(key: &str) {
    if let Err(e) = user_data::write_whole(&key_file(), key.trim().as_bytes()) {
        eprintln!("update key: {e}");
    }
}
/// A request to GitHub, with the key if there is one. It isn't sent on to where GitHub
/// points for the file itself.
fn asked(client: &reqwest::blocking::Client, url: &str) -> reqwest::blocking::RequestBuilder {
    let request = client.get(url);
    match key() {
        Some(k) if url.starts_with("https://api.github.com/") => request.bearer_auth(k),
        _ => request,
    }
}
const MAX_UPDATE_BYTES: u64 = 400 * 1024 * 1024;

#[derive(Clone, Debug, serde::Deserialize)]
struct AssetJson {
    name: String,
    /// Where it's asked for; it works with the repository private too.
    url: String,
    size: u64,
}

#[derive(Clone, Debug, serde::Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

#[derive(Clone, Debug)]
struct UpdateRelease {
    version: String,
    asset: String,
    url: String,
    size: u64,
    sha256: String,
}

fn parse_version(raw: &str) -> (u32, u32, u32) {
    let raw = raw.trim().trim_start_matches(['v', 'V']);
    let core = raw.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub(super) fn version_newer(latest: &str, current: &str) -> bool {
    parse_version(latest) > parse_version(current)
}

fn checksum_from_sums(text: &str, asset: &str) -> Option<String> {
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(hash) = fields.next() else { continue };
        let Some(name) = fields.next() else { continue };
        let name = name.trim_start_matches('*');
        if name == asset && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn asset_name(version: &str) -> String {
    format!("RustifYT-{version}-windows-x86_64.exe")
}

#[cfg(target_os = "linux")]
fn asset_name(version: &str) -> String {
    if std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty()) {
        format!("RustifYT-{version}-x86_64.AppImage")
    } else {
        format!("RustifYT-{version}-linux-x86_64")
    }
}

#[cfg(target_os = "macos")]
fn asset_name(version: &str) -> String {
    format!("RustifYT-{version}-macos-universal.zip")
}

#[cfg(target_os = "android")]
fn asset_name(version: &str) -> String {
    format!("RustifYT-{version}-android-arm64.apk")
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos", target_os = "android")))]
fn asset_name(version: &str) -> String {
    format!("RustifYT-{version}-linux-x86_64")
}

fn http_client(seconds: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("RustifYT/{CURRENT_VERSION}"))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(seconds))
        .build()
        .map_err(|e| format!("network client: {e}"))
}

fn fetch_latest() -> Result<Option<UpdateRelease>, String> {
    let client = http_client(18)?;
    let latest = format!("{API}/repos/{REPO}/releases/latest");
    let release: ReleaseJson = asked(&client, &latest)
        .header("Accept", "application/vnd.github+json")
        .header("Cache-Control", "no-cache")
        .send()
        .map_err(|e| format!("update check: {e}"))?
        .error_for_status()
        .map_err(|e| format!("update check: {e}"))?
        .json()
        .map_err(|e| format!("update check: {e}"))?;
    if !version_newer(&release.tag_name, CURRENT_VERSION) {
        return Ok(None);
    }
    let tag = release.tag_name.trim().to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let wanted = asset_name(&version);
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == wanted)
        .ok_or_else(|| format!("release {} has no asset {wanted}", release.tag_name))?;
    if asset.size == 0 || asset.size > MAX_UPDATE_BYTES {
        return Err(tr("release asset has an invalid size").into());
    }
    let sums_asset = release
        .assets
        .iter()
        .find(|a| a.name == "SHA256SUMS.txt")
        .ok_or(tr("release has no SHA256SUMS.txt"))?;
    let ours = format!("{API}/repos/{REPO}/releases/assets/");
    if !asset.url.starts_with(&ours) || !sums_asset.url.starts_with(&ours) {
        return Err("release asset from somewhere else".into());
    }
    let sums = asked(&client, &sums_asset.url)
        .header("Accept", "application/octet-stream")
        .send()
        .map_err(|e| format!("checksum download: {e}"))?
        .error_for_status()
        .map_err(|e| format!("checksum download: {e}"))?
        .text()
        .map_err(|e| format!("checksum download: {e}"))?;
    let sha256 = checksum_from_sums(&sums, &asset.name)
        .ok_or_else(|| format!("no checksum for {}", asset.name))?;
    let _ = tag;
    Ok(Some(UpdateRelease {
        version,
        asset: asset.name.clone(),
        url: asset.url.clone(),
        size: asset.size,
        sha256,
    }))
}

fn update_dir() -> PathBuf {
    user_data::data_dir().join("updates")
}

fn unique_suffix() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        ^ (std::process::id() as u128)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn dir_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".rustify-write-{}", unique_suffix()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

struct DownloadProgress {
    bytes: AtomicU64,
    paused: AtomicBool,
    cancel: AtomicBool,
}

#[allow(dead_code)]
enum StagedInstall {
    ReplaceExe {
        stage: PathBuf,
        target: PathBuf,
        spawn: PathBuf,
        user_desktop: bool,
    },
    MacApp {
        new_app: PathBuf,
        target_app: PathBuf,
        script_dir: PathBuf,
    },
}

struct StagedUpdate {
    install: StagedInstall,
    cleanup: bool,
}

impl Drop for StagedUpdate {
    fn drop(&mut self) {
        if !self.cleanup {
            return;
        }
        match &self.install {
            StagedInstall::ReplaceExe { stage, .. } => {
                let _ = fs::remove_file(stage);
            }
            StagedInstall::MacApp {
                new_app,
                script_dir,
                ..
            } => {
                let _ = fs::remove_dir_all(new_app);
                let _ = fs::remove_dir_all(script_dir);
            }
        }
    }
}

fn download_to_part(
    release: &UpdateRelease,
    part: &Path,
    progress: &DownloadProgress,
) -> Result<(), String> {
    if let Some(parent) = part.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("updates folder: {e}"))?;
    }
    let client = http_client(1800)?;
    let mut response = asked(&client, &release.url)
        .header("Accept", "application/octet-stream")
        .send()
        .map_err(|e| format!("download: {e}"))?
        .error_for_status()
        .map_err(|e| format!("download: {e}"))?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(part)
        .map_err(|e| format!("create update file: {e}"))?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        while progress.paused.load(Ordering::Relaxed) && !progress.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if progress.cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(tr("Canceled").into());
        }
        let n = match response.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(part);
                return Err(format!("download: {e}"));
            }
        };
        total = total.saturating_add(n as u64);
        if total > release.size || total > MAX_UPDATE_BYTES {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(tr("Downloaded update has an unexpected size").into());
        }
        if let Err(e) = file.write_all(&buf[..n]) {
            drop(file);
            let _ = fs::remove_file(part);
            return Err(format!("write update: {e}"));
        }
        hash.update(&buf[..n]);
        progress.bytes.store(total, Ordering::Relaxed);
    }
    if let Err(e) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(part);
        return Err(format!("write update: {e}"));
    }
    drop(file);
    if total != release.size {
        let _ = fs::remove_file(part);
        return Err(format!(
            "Update size mismatch ({} vs {} bytes)",
            total, release.size
        ));
    }
    let hex: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hex != release.sha256 {
        let _ = fs::remove_file(part);
        return Err(tr("Update checksum mismatch").into());
    }
    Ok(())
}

/// The package waits here for Android to install it.
#[cfg(target_os = "android")]
fn finalize_update(_r: &UpdateRelease, part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    let apk = update_dir().join("RustifYT.apk");
    let _ = fs::remove_file(&apk);
    fs::rename(part, &apk).map_err(|e| format!("stage update: {e}"))?;
    Ok((apk.clone(), apk, false))
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos", target_os = "android")))]
fn finalize_update(_r: &UpdateRelease, _part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    Err(tr("Automatic updates aren't supported on this platform").into())
}

#[cfg(target_os = "windows")]
fn finalize_update(_r: &UpdateRelease, part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let stage = exe.with_file_name(format!(
        "{}.{}.update",
        exe.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("RustifYT.exe"),
        unique_suffix()
    ));
    if fs::rename(part, &stage).is_err() {
        fs::copy(part, &stage).map_err(|e| format!("stage update: {e}"))?;
        let _ = fs::remove_file(part);
    }
    Ok((stage, exe, false))
}

#[cfg(target_os = "linux")]
fn finalize_update(_r: &UpdateRelease, part: &Path) -> Result<(PathBuf, PathBuf, bool), String> {
    use std::os::unix::fs::PermissionsExt;
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let appimage = std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let (target, user_desktop) = if let Some(app) = appimage {
        (app, false)
    } else if exe.parent().is_some_and(dir_writable)
        && exe.parent().is_some_and(|p| p != Path::new("/usr/bin"))
        && exe.parent().is_some_and(|p| p != Path::new("/usr/sbin"))
    {
        (exe.clone(), false)
    } else {
        (update_dir().join("RustifYT"), true)
    };
    let parent = target
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(update_dir);
    fs::create_dir_all(&parent).map_err(|e| format!("updates folder: {e}"))?;
    let stage = parent.join(format!(
        ".{}.{}.update",
        target
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("RustifYT"),
        unique_suffix()
    ));
    if fs::rename(part, &stage).is_err() {
        fs::copy(part, &stage).map_err(|e| format!("stage update: {e}"))?;
        let _ = fs::remove_file(part);
    }
    let _ = fs::set_permissions(&stage, fs::Permissions::from_mode(0o755));
    Ok((stage, target, user_desktop))
}

#[cfg(target_os = "macos")]
fn mac_app_bundle() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    for ancestor in exe.ancestors() {
        if ancestor.extension().and_then(|e| e.to_str()) == Some("app") {
            return Ok(ancestor.to_path_buf());
        }
    }
    Err("RustifYT is not running from a .app bundle".into())
}

#[cfg(target_os = "macos")]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
fn finalize_update(r: &UpdateRelease, part: &Path) -> Result<StagedInstall, String> {
    let work = update_dir();
    fs::create_dir_all(&work).map_err(|e| format!("updates folder: {e}"))?;
    let extract = work.join(format!("extract-{}", unique_suffix()));
    fs::create_dir_all(&extract).map_err(|e| format!("updates folder: {e}"))?;
    let status = std::process::Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(part)
        .arg(&extract)
        .status()
        .map_err(|e| format!("unzip update: {e}"))?;
    if !status.success() {
        let _ = fs::remove_dir_all(&extract);
        let _ = fs::remove_file(part);
        return Err(tr("Couldn't unpack the update").into());
    }
    let mut app = None;
    if let Ok(entries) = fs::read_dir(&extract) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("app") {
                app = Some(path);
                break;
            }
        }
    }
    let Some(found) = app else {
        let _ = fs::remove_dir_all(&extract);
        let _ = fs::remove_file(part);
        return Err(tr("Update archive has no RustifYT.app").into());
    };
    let new_app = work.join(format!("RustifYT-{}.app", r.version));
    if new_app.exists() {
        let _ = fs::remove_dir_all(&new_app);
    }
    fs::rename(&found, &new_app).map_err(|e| format!("stage app: {e}"))?;
    let _ = fs::remove_dir_all(&extract);
    let _ = fs::remove_file(part);

    let current = mac_app_bundle()?;
    let parent = current.parent().ok_or("invalid app location")?;
    let target_app = if dir_writable(parent) {
        current
    } else {
        let home = std::env::var("HOME").map_err(|_| "HOME is not set")?;
        let fallback = PathBuf::from(home).join("Applications").join("RustifYT.app");
        fs::create_dir_all(fallback.parent().unwrap_or(Path::new("/Applications")))
            .map_err(|e| format!("Applications folder: {e}"))?;
        fallback
    };
    let script_dir = work.join(format!("helper-{}", unique_suffix()));
    fs::create_dir_all(&script_dir).map_err(|e| format!("updates folder: {e}"))?;
    let script = script_dir.join("update.sh");
    let content = format!(
        "#!/bin/sh\nwhile kill -0 {} 2>/dev/null; do sleep 0.2; done\nrm -rf {}\nmkdir -p \"$(dirname {})\"\nmv {} {} || exit 1\nopen {}\nrm -rf {}\n",
        std::process::id(),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&new_app.to_string_lossy()),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&target_app.to_string_lossy()),
        sh_quote(&script_dir.to_string_lossy()),
    );
    fs::write(&script, content).map_err(|e| format!("write updater helper: {e}"))?;
    Ok(StagedInstall::MacApp {
        new_app,
        target_app,
        script_dir,
    })
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn stage_update(
    r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    let (stage, target, desktop) = finalize_update(r, part)?;
    Ok(StagedUpdate {
        install: StagedInstall::ReplaceExe {
            stage,
            target,
            spawn: PathBuf::new(),
            user_desktop: desktop,
        },
        cleanup: true,
    })
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn stage_update(
    _r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    let (stage, target, user_desktop) = finalize_update(_r, part)?;
    let spawn = target.clone();
    Ok(StagedUpdate {
        install: StagedInstall::ReplaceExe {
            stage,
            target,
            spawn,
            user_desktop,
        },
        cleanup: true,
    })
}

#[cfg(target_os = "macos")]
fn stage_update(
    r: &UpdateRelease,
    part: &Path,
    _progress: &DownloadProgress,
) -> Result<StagedUpdate, String> {
    Ok(StagedUpdate {
        install: finalize_update(r, part)?,
        cleanup: true,
    })
}

fn download_update(r: &UpdateRelease, progress: &DownloadProgress) -> Result<StagedUpdate, String> {
    let part = update_dir().join(format!("{}.{}.part", r.asset, unique_suffix()));
    download_to_part(r, &part, progress)?;
    match stage_update(r, &part, progress) {
        Ok(staged) => Ok(staged),
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

#[cfg(target_os = "linux")]
fn write_user_desktop(exe: &Path) {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local").join("share"))
        });
    let Some(base) = base else { return };
    let dir = base.join("applications");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let exec = exe.to_string_lossy().replace('"', "\\\"");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=RustifYT\nComment=Independent Spotify client\nExec=\"{exec}\"\nIcon=rustify\nTerminal=false\nCategories=AudioVideo;Audio;Player;\n"
    );
    let _ = fs::write(dir.join("rustify.desktop"), text);
}

fn prune_previous() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else { return };
    let Some(name) = exe.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    let prefix = format!("{name}.");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(name) = file.to_str() else { continue };
        if name.starts_with(&prefix) && name.ends_with(".previous") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

impl StagedUpdate {
    fn install(&mut self) -> Result<(), String> {
        // Android installs it, asking the person first, and closes the app itself.
        #[cfg(target_os = "android")]
        if let StagedInstall::ReplaceExe { stage, .. } = &self.install {
            droid::ask("install", &stage.to_string_lossy());
            self.cleanup = false;
            return Ok(());
        }
        match &self.install {
            StagedInstall::ReplaceExe {
                stage,
                target,
                spawn,
                user_desktop,
            } => {
                let backup = target.with_file_name(format!(
                    "{}.{}.previous",
                    target
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("RustifYT"),
                    unique_suffix()
                ));
                if target.exists() {
                    fs::rename(target, &backup).map_err(|e| format!("replace old version: {e}"))?;
                }
                if let Err(e) = fs::rename(stage, target) {
                    if backup.exists() {
                        let _ = fs::rename(&backup, target);
                    }
                    return Err(format!("install update: {e}"));
                }
                if let Err(e) = std::process::Command::new(spawn)
                    .arg("--replace-instance")
                    .spawn()
                {
                    let _ = fs::remove_file(target);
                    if backup.exists() {
                        let _ = fs::rename(&backup, target);
                    }
                    return Err(format!("launch updated version: {e}"));
                }
                #[cfg(target_os = "linux")]
                if *user_desktop {
                    write_user_desktop(target);
                }
                #[cfg(not(target_os = "linux"))]
                let _ = user_desktop;
                self.cleanup = false;
                Ok(())
            }
            StagedInstall::MacApp {
                new_app,
                target_app,
                script_dir,
            } => {
                let script = script_dir.join("update.sh");
                std::process::Command::new("/bin/sh")
                    .arg(&script)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("launch updater helper: {e}"))?;
                self.cleanup = false;
                let _ = (new_app, target_app);
                Ok(())
            }
        }
    }
}

struct Transfer {
    progress: Arc<DownloadProgress>,
    rx: Receiver<Result<StagedUpdate, String>>,
}

pub struct Updater {
    check_rx: Option<Receiver<Result<Option<UpdateRelease>, String>>>,
    manual: bool,
    offer: Option<UpdateRelease>,
    transfer: Option<Transfer>,
    ready: Option<StagedUpdate>,
    failed: Option<String>,
    status: String,
    opened: f64,
    closing_at: Option<f64>,
    restarting: bool,
    /// When it last asked: the app may stay open for days.
    asked_at: Option<std::time::Instant>,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            check_rx: None,
            manual: false,
            offer: None,
            transfer: None,
            ready: None,
            failed: None,
            status: String::new(),
            opened: 0.,
            closing_at: None,
            restarting: false,
            asked_at: None,
        }
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        if let Some(t) = &self.transfer {
            t.progress.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Updater {
    pub fn check(&mut self, manual: bool) {
        if !FOLLOWS {
            return;
        }

        if self.check_rx.is_some() || self.transfer.is_some() {
            return;
        }
        if self.offer.is_some() && self.closing_at.is_none() && manual {
            return;
        }
        if self.closing_at.is_some() {
            self.offer = None;
            self.closing_at = None;
        }
        self.failed = None;
        self.ready = None;
        self.asked_at = Some(std::time::Instant::now());
        self.status = tr("Checking for updates…").into();
        self.manual = manual;
        let (tx, rx) = mpsc::channel();
        self.check_rx = Some(rx);
        std::thread::spawn(move || {
            if !manual {
                std::thread::sleep(Duration::from_secs(2));
            }
            prune_previous();
            let _ = tx.send(fetch_latest());
        });
    }

    /// Called from Settings. Returns true when a check was started.
    pub fn check_now(&mut self) -> bool {
        if self.check_rx.is_some() || self.transfer.is_some() {
            return false;
        }
        self.check(true);
        true
    }

    pub fn visible(&self) -> bool {
        self.offer.is_some() && self.closing_at.is_none()
    }

    pub fn checking(&self) -> bool {
        self.check_rx.is_some()
    }

    pub fn restarting(&self) -> bool {
        self.restarting
    }

    pub fn summary(&self) -> String {
        if self.checking() {
            return tr("Checking for updates…").into();
        }
        if let Some(t) = &self.transfer {
            let total = self.offer.as_ref().map_or(1, |r| r.size.max(1));
            let pct = (t.progress.bytes.load(Ordering::Relaxed) as f32 / total as f32 * 100.)
                .clamp(0., 100.);
            return tf(
                "Downloading update… {pct}%",
                &[("pct", &format!("{pct:.0}"))],
            );
        }
        if self.ready.is_some() {
            return tr("Update ready to install").into();
        }
        if self.failed.is_some() {
            return tr("Couldn’t update. Try again.").into();
        }
        if let Some(r) = &self.offer {
            if self.closing_at.is_none() {
                return tf(
                    "Update available: RustifYT {version}",
                    &[("version", &r.version)],
                );
            }
        }
        if self.status.is_empty() {
            tr("Updates arrive through GitHub Releases").into()
        } else {
            self.status.clone()
        }
    }

    pub fn dismiss(&mut self, now: f64) {
        if self.offer.is_none() || self.closing_at.is_some() {
            return;
        }
        if let Some(t) = self.transfer.take() {
            t.progress.cancel.store(true, Ordering::Relaxed);
        }
        self.ready = None;
        self.failed = None;
        self.closing_at = Some(now);
    }

    fn start_download(&mut self, release: UpdateRelease) {
        if self.transfer.is_some() || self.ready.is_some() {
            return;
        }
        self.failed = None;
        let progress = Arc::new(DownloadProgress {
            bytes: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let p = progress.clone();
        let r = release.clone();
        std::thread::spawn(move || {
            let _ = tx.send(download_update(&r, &p));
        });
        self.transfer = Some(Transfer { progress, rx });
    }

    pub fn show(&mut self, ctx: &mut Context, reduce: bool) -> bool {
        let now = ctx.time;
        if self.offer.is_none() && self.asked_at.is_some_and(|at| at.elapsed() > Duration::from_secs(6 * 3600)) {
            self.check(false);
        }
        // Poll the background update check.
        if self.check_rx.is_some() {
            let polled = match self.check_rx.as_ref().unwrap().try_recv() {
                Ok(r) => Some(Ok(r)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(tr("update check stopped").to_string()))
                }
            };
            match polled {
                None => ctx.request_repaint_after(Duration::from_millis(120)),
                Some(result) => {
                    self.check_rx = None;
                    match result {
                        Ok(Ok(Some(release))) => {
                            self.status = tf(
                                "Update available: RustifYT {version}",
                                &[("version", &release.version)],
                            );
                            self.offer = Some(release);
                            self.opened = now;
                            self.closing_at = None;
                            self.failed = None;
                            self.ready = None;
                        }
                        Ok(Ok(None)) => {
                            self.status = tr("RustifYT is up to date").into();
                            if self.manual {
                                ctx.toast(Some(Icon::Check), tr("RustifYT is up to date"));
                            }
                        }
                        Ok(Err(_)) | Err(_) => {
                            // A private repository answers nothing without its key.
                            let why = if key().is_none() { tr("Falta la llave de GitHub") } else { tr("Couldn’t check for updates") };
                            self.status = why.into();
                            if self.manual {
                                ctx.toast(Some(Icon::Warning), why);
                            }
                        }
                    }
                }
            }
        }
        // Poll the active download.
        if self.transfer.is_some() {
            let polled = match self.transfer.as_ref().unwrap().rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(tr("update download stopped").to_string()))
                }
            };
            match polled {
                None => ctx.request_repaint_after(Duration::from_millis(50)),
                Some(result) => {
                    self.transfer = None;
                    match result {
                        Ok(staged) => {
                            self.ready = Some(staged);
                            self.failed = None;
                            self.status = tr("Update ready to install").into();
                        }
                        Err(e) => {
                            self.failed = Some(e);
                            self.status = tr("Couldn’t download the update").into();
                        }
                    }
                }
            }
        }
        if self.offer.is_none() {
            return false;
        }
        let open = self.closing_at.is_none();
        let t = if reduce {
            if open {
                1.
            } else {
                0.
            }
        } else if let Some(start) = self.closing_at {
            (1. - stage::phase(now, start, 0.20)).clamp(0., 1.)
        } else {
            stage::phase(now, self.opened, 0.24)
        };
        if !open && t <= 0.001 {
            self.offer = None;
            self.closing_at = None;
            self.failed = None;
            self.ready = None;
            return false;
        }
        if t < 1. {
            ctx.request_repaint();
        }
        let release = self.offer.clone().unwrap();
        let screen = ctx.screen;
        let area = Rect::from_center_size(screen.center(), vec2(446f32.min(screen.width() - 20.), 274.));
        let layer = ctx.layer(Id::new("update-modal-scrim"), Order::Modal);
        ctx.interact(
            Id::new("update-modal-block"),
            screen,
            screen,
            layer,
            Sense::Click,
        );
        {
            let mut p = ctx.painter(layer, screen);
            if !reduce && t > 0.01 {
                p.blur(screen, 0., 16. * t);
            }
            p.fill(screen, 0., Color::black(0.48 * t));
        }
        let panel_rect = area.scale_from_center(1. - 0.05 * (1. - t), 1. - 0.05 * (1. - t));
        let mut clicked_primary = false;
        let mut clicked_secondary = false;
        let downloading = self.transfer.is_some();
        let ready = self.ready.is_some();
        let failed = self.failed.is_some();
        let fraction = self
            .offer
            .as_ref()
            .map(|r| {
                self.transfer.as_ref().map_or(0., |t| {
                    (t.progress.bytes.load(Ordering::Relaxed) as f32 / r.size.max(1) as f32)
                        .clamp(0., 1.)
                })
            })
            .unwrap_or(0.);
        let paused = self
            .transfer
            .as_ref()
            .is_some_and(|t| t.progress.paused.load(Ordering::Relaxed));
        Panel::new(("update-modal", self.opened.to_bits()), panel_rect)
            .presence(t)
            .order(Order::Popup)
            .padding(0.)
            .corner(30.)
            .show(ctx, |ui| {
                ui.opacity = t;
                let full = ui.available();
                ui.painter().gradient(
                    full,
                    30.,
                    Color::hex(0x2a335f).fade(0.76),
                    Color::hex(0x0b0c1a).fade(0.86),
                    vec2(0.16, 1.),
                );
                ui.painter().stroke(full, 30., 1., Color::white(0.17));
                // Soft top highlight like the FearLink update glass.
                ui.painter().gradient(
                    rect(full.left() + 28., full.top() + 1., full.width() - 56., 70.),
                    0.,
                    Color::hex(0x7b9aff).fade(0.10),
                    Color::TRANSPARENT,
                    vec2(0., 1.),
                );
                center(
                    ui,
                    sub(full, 16., 24., full.width() - 32., 40.),
                    tr("Update Available"),
                    27.,
                    Weight::Bold,
                    WHITE,
                );
                let detail = if downloading {
                    format!(
                        "{}  ·  {:.0}%",
                        if paused {
                            tr("Paused")
                        } else {
                            tr("Downloading update")
                        },
                        fraction * 100.
                    )
                } else if ready {
                    tf(
                        "RustifYT {version}  ·  Download complete",
                        &[("version", &release.version)],
                    )
                } else if failed {
                    tr("Couldn’t download the update").to_string()
                } else {
                    tf(
                        "RustifYT {version}  ·  {size} MB",
                        &[
                            ("version", &release.version),
                            ("size", &format!("{:.1}", release.size as f64 / 1_000_000.)),
                        ],
                    )
                };
                center(
                    ui,
                    sub(full, 16., 66., full.width() - 32., 24.),
                    &detail,
                    14.5,
                    Weight::Medium,
                    Color::white(0.64),
                );
                let primary_label = if downloading {
                    if paused {
                        tr("Resume")
                    } else {
                        tr("Pause")
                    }
                } else if ready {
                    tr("Update & Restart")
                } else if failed {
                    tr("Try Again")
                } else {
                    tr("Update Now")
                };
                clicked_primary = update_primary(
                    ui,
                    sub(full, 26., 112., full.width() - 52., 58.),
                    primary_label,
                    downloading,
                    fraction,
                    paused,
                );
                let secondary = if downloading {
                    tr("Cancel")
                } else if ready {
                    tr("Not Now")
                } else {
                    tr("Not Now")
                };
                clicked_secondary =
                    update_secondary(ui, sub(full, 26., 188., full.width() - 52., 52.), secondary);
            });
        if clicked_primary && open {
            if let Some(t) = &self.transfer {
                let now_paused = !t.progress.paused.load(Ordering::Relaxed);
                t.progress.paused.store(now_paused, Ordering::Relaxed);
            } else if self.ready.is_some() {
                let mut staged = self.ready.take().unwrap();
                match staged.install() {
                    Ok(()) if cfg!(target_os = "android") => self.dismiss(now),
                    Ok(()) => {
                        self.restarting = true;
                        ctx.host_commands
                            .push(rust_glass::context::HostCommand::Close);
                    }
                    Err(e) => {
                        drop(staged);
                        self.failed = Some(e);
                        self.status = tr("Couldn’t install the update").into();
                    }
                }
            } else if let Some(release) = self.offer.clone() {
                self.start_download(release);
            }
            ctx.request_repaint();
        }
        if clicked_secondary && open {
            self.dismiss(now);
            ctx.request_repaint();
        }
        true
    }
}

pub(super) fn update_primary(
    ui: &mut Ui,
    slot: Rect,
    label: &str,
    downloading: bool,
    progress: f32,
    paused: bool,
) -> bool {
    let id = ui.make_id("update-primary");
    let t = ui
        .ctx
        .animate_bool(id.with("collapse"), downloading, Tuning::new(0.32, 1.0))
        .clamp(0., 1.);
    let r = Rect::from_center_size(
        slot.center(),
        vec2(slot.width() + (58. - slot.width()) * t, 58. - 4. * t),
    );
    let response = ui.interact(id, r, Sense::Click);
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, Role::Button, r) {
        n.label(label);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let hover = ui
        .ctx
        .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
    let press = ui
        .ctx
        .animate_bool(id.with("down"), response.held, Tuning::PRESS);
    let f = ui
        .ctx
        .animate(id.with("progress"), progress, Tuning::new(0.18, 1.0))
        .clamp(0., 1.);
    let a = slot.center();
    let angle = if ui.ctx.theme.reduce_motion {
        0.
    } else {
        ui.ctx.time as f32 * 5.
    };
    if downloading && !paused && progress == 0. && !ui.ctx.theme.reduce_motion {
        ui.ctx.request_repaint();
    }
    let body = r.shrink(press * 1.5);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let fg = theme.button_active_color.unwrap_or(Color::WHITE).fade(op);
    {
        let mut p = ui.painter();
        if t < 0.98 {
            let default_base = Color::hex(0x4f95ff).lerp(Color::hex(0x6cb2ff), hover);
            let default_bottom = Color::hex(0x2f70f2).lerp(Color::hex(0x4e92ff), hover);
            let base = theme
                .button_active_bg
                .map(|c| c.lerp(Color::white(c.a), hover * 0.14))
                .unwrap_or(default_base)
                .fade(op);
            let bottom = theme
                .button_active_bg_bottom
                .or(theme.button_active_bg)
                .map(|c| c.lerp(Color::white(c.a), hover * 0.14))
                .unwrap_or(default_bottom)
                .fade(op);
            let glow = theme
                .button_active_bg
                .unwrap_or(Color::hex(0x3f7dff))
                .fade((0.28 + 0.12 * hover) * (1. - t) * op);
            let border = theme
                .button_border
                .unwrap_or_else(|| Color::white(0.18 * (1. - t)))
                .fade(op);
            p.shadow(body, Corner::Capsule, 15., glow);
            p.gradient(body, Corner::Capsule, base, bottom, vec2(0.15, 1.));
            p.stroke(body, Corner::Capsule, 1., border);
        }
        if t > 0.01 {
            let c = Color::white(t);
            let track = Color::white(0.20 * t);
            p.arc(a, 18., 3.4, 0., std::f32::consts::TAU, track, track);
            if downloading && progress == 0. && !paused {
                p.arc(a, 18., 3.4, angle, 1.5, Color::TRANSPARENT, c);
            } else {
                p.arc(
                    a,
                    18.,
                    3.4,
                    -std::f32::consts::FRAC_PI_2,
                    f * std::f32::consts::TAU,
                    c,
                    c,
                );
                let icon = if paused { Icon::Play } else { Icon::Pause };
                p.icon(a, 16., icon, c);
            }
        }
    }
    if t < 0.6 {
        let alpha = ((0.6 - t) / 0.6).clamp(0., 1.);
        center(ui, body, label, 18., Weight::Bold, fg.fade(alpha));
    }
    ui.focus_ring(id, r, Corner::Capsule);
    response.clicked()
}

pub(super) fn update_secondary(ui: &mut Ui, slot: Rect, label: &str) -> bool {
    let id = ui.make_id("update-secondary");
    let response = ui.interact(id, slot, Sense::Click);
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, Role::Button, slot) {
        n.label(label);
    }
    if response.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let hover = ui
        .ctx
        .animate_bool(id.with("hover"), response.hovered, Tuning::SNAP);
    let press = ui
        .ctx
        .animate_bool(id.with("down"), response.held, Tuning::PRESS);
    let body = slot.shrink(press * 1.5);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let base_top = theme
        .button_bg
        .unwrap_or_else(|| Color::white(0.13 + 0.07 * hover));
    let base_bottom = theme
        .button_bg_bottom
        .or(theme.button_bg)
        .unwrap_or_else(|| Color::white(0.085 + 0.06 * hover));
    let (top, bottom) = if let Some(hov) = theme.button_hover_bg {
        (base_top.lerp(hov, hover), base_bottom.lerp(hov, hover))
    } else {
        (base_top, base_bottom)
    };
    let border = theme
        .button_border
        .unwrap_or_else(|| Color::white(0.10 + 0.08 * hover))
        .fade(op);
    let fg = theme
        .button_color
        .unwrap_or_else(|| Color::WHITE.fade(0.94))
        .fade(op);
    let mut p = ui.painter();
    p.gradient(
        body,
        Corner::Capsule,
        top.fade(op),
        bottom.fade(op),
        vec2(0.15, 1.),
    );
    p.stroke(body, Corner::Capsule, 1., border);
    drop(p);
    center(ui, body, label, 17., Weight::Bold, fg);
    ui.focus_ring(id, slot, Corner::Capsule);
    response.clicked()
}

// Keep the short in-app list available offline, including for manual upgrades.
fn highlights() -> impl Iterator<Item = &'static str> {
    include_str!("../../../RELEASE_NOTES.md")
        .lines()
        .skip_while(|line| *line != "## What’s new")
        .skip(1)
        .take_while(|line| !line.starts_with('#'))
        .filter_map(|line| line.strip_prefix("- "))
        .filter(|line| cfg!(windows) || !line.starts_with("Windows:"))
        .take(3)
}

/// Which version was last opened. RustifYT counts its own, from 0.1.
const MARK: &str = "rustifyt-version";

fn pending_news(dir: &Path, current: &str) -> bool {
    let path = dir.join(MARK);
    match fs::read_to_string(&path) {
        Ok(old) => version_newer(current, &old),
        // Versions through 0.1.2 saved preferences but no version marker.
        Err(_) if dir.join("interface.json").is_file() || dir.join("prefs.json").is_file() => true,
        Err(_) => {
            remember_version(dir, current);
            false
        }
    }
}

fn remember_version(dir: &Path, current: &str) {
    let tmp = dir.join(format!("last-version.{}.tmp", unique_suffix()));
    if fs::create_dir_all(dir)
        .and_then(|_| fs::write(&tmp, current))
        .and_then(|_| fs::rename(&tmp, dir.join(MARK)))
        .is_err()
    {
        let _ = fs::remove_file(tmp);
    }
}

#[derive(Default)]
pub(super) struct News {
    opened: Option<f64>,
    closing: Option<f64>,
    pending: Option<PathBuf>,
}

impl News {
    pub fn startup() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let dir = user_data::data_dir();
        pending_news(&dir, CURRENT_VERSION).then_some(Self {
            pending: Some(dir),
            ..Self::default()
        })
    }

    pub fn visible(&self) -> bool {
        self.opened.is_some()
    }

    pub fn show(&mut self, ctx: &mut Context) -> bool {
        let now = ctx.time;
        let open = *self.opened.get_or_insert(now);
        let t = if ctx.theme.reduce_motion {
            if self.closing.is_some() {
                return true;
            }
            1.
        } else if let Some(start) = self.closing {
            1. - stage::phase(now, start, 0.18)
        } else {
            stage::phase(now, open, 0.36)
        };
        if self.closing.is_some() && t <= 0.001 {
            return true;
        }
        if t < 1. || self.closing.is_some() {
            ctx.request_repaint();
        }
        let screen = ctx.screen;
        let layer = ctx.layer(Id::new("news-scrim"), Order::Modal);
        let top = if cfg!(windows) { 36. } else { 0. };
        let body = sub(screen, 0., top, screen.width(), screen.height() - top);
        ctx.interact(Id::new("news-block"), body, screen, layer, Sense::Click);
        let blur = !ctx.theme.reduce_motion && ctx.quality != Quality::Low;
        let mut p = ctx.painter(layer, screen);
        if blur && t > 0.01 {
            p.blur(body, 0., 6. * t);
        }
        p.fill(body, 0., Color::black(0.42 * t));
        drop(p);
        let mut done = ctx.input.take_key(Key::Escape)
            || ctx.input.take_key(Key::Enter)
            || ctx.input.take_key(Key::Space);
        welcome_panel("updated", screen, t, 0.)
            .order(Order::Popup)
            .show(ctx, |ui| {
                let a = ui.available();
                welcome_header(
                    ui,
                    tr("RustifYT updated"),
                    &tf("What’s new in {version}", &[("version", CURRENT_VERSION)]),
                    t,
                    false,
                );
                let first = 201. - (highlights().count() as f32 - 1.) * 20.;
                for (i, line) in highlights().enumerate() {
                    let y = first + i as f32 * 40.;
                    ui.painter()
                        .icon(sub(a, 22., y, 24., 32.).center(), 17., Icon::Check, accent_color());
                    text(
                        ui,
                        sub(a, 56., y, a.width() - 62., 32.),
                        line,
                        15.,
                        Weight::Medium,
                        WHITE,
                    );
                }
                done |= update_primary(
                    ui,
                    sub(a, 0., 306., a.width(), 58.),
                    tr("OK"),
                    false,
                    0.,
                    false,
                );
            });
        if t >= 0.95 || done {
            if let Some(dir) = self.pending.take() {
                remember_version(&dir, CURRENT_VERSION);
            }
        }
        if done {
            self.closing.get_or_insert(now);
            ctx.request_repaint();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_once_after_upgrade_only() {
        let dir = std::env::temp_dir().join(format!("rustify-news-{}", unique_suffix()));
        assert!(!pending_news(&dir, "0.1.2"));
        assert!(pending_news(&dir, "0.1.3"));
        assert_eq!(
            fs::read_to_string(dir.join(MARK)).unwrap(),
            "0.1.2"
        );
        remember_version(&dir, "0.1.3");
        assert!(!pending_news(&dir, "0.1.3"));
        assert!(!pending_news(&dir, "0.1.2"));
        assert!(!pending_news(&dir, "0.1.3"));
        fs::remove_file(dir.join(MARK)).unwrap();
        fs::write(dir.join("interface.json"), "{}").unwrap();
        assert!(pending_news(&dir, CURRENT_VERSION));
        remember_version(&dir, CURRENT_VERSION);
        assert!(!pending_news(&dir, CURRENT_VERSION));
        fs::remove_dir_all(dir).unwrap();
        assert!(include_str!("../../../RELEASE_NOTES.md")
            .starts_with(&format!("# RustifYT {CURRENT_VERSION}")));
        assert!((1..=3).contains(&highlights().count()));
    }

    #[test]
    fn compares_versions() {
        assert!(version_newer("v0.2.0", "0.1.0"));
        assert!(version_newer("0.2.10", "0.2.9"));
        assert!(!version_newer("v0.2.0", "0.2.0"));
        assert!(!version_newer("0.1.9", "0.2.0"));
        assert_eq!(parse_version("v1.2.3-beta"), (1, 2, 3));
    }

    #[test]
    fn parses_sha256sums() {
        let h = "a".repeat(64);
        let text = format!(
            "{h}  RustifYT-0.2.0-windows-x86_64.exe\n{}  *other.zip\n",
            "b".repeat(64)
        );
        assert_eq!(
            checksum_from_sums(&text, "RustifYT-0.2.0-windows-x86_64.exe").as_deref(),
            Some(h.as_str())
        );
        assert_eq!(checksum_from_sums(&text, "other.zip"), Some("b".repeat(64)));
        assert_eq!(checksum_from_sums(&text, "missing"), None);
        assert_eq!(checksum_from_sums("nothex  x", "x"), None);
    }

    #[test]
    fn asset_name_has_release_version() {
        let n = asset_name("0.2.0");
        assert!(n.contains("0.2.0"));
    }
}
