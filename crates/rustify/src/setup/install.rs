use crate::i18n::{tf, tr};
use crate::updater::{version_newer, CURRENT_VERSION};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    core::{Interface, GUID, HSTRING},
    Win32::{System::Com::*, UI::Shell::*},
};
use windows_registry::{Value, CURRENT_USER};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustifYT";
const TRAILER: &[u8; 16] = b"Rustify.Setup.v1";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn is_setup(file: &mut File) -> io::Result<bool> {
    let mut tail = [0; TRAILER.len()];
    file.seek(SeekFrom::End(-(tail.len() as i64)))?;
    file.read_exact(&mut tail)?;
    Ok(&tail == TRAILER)
}

fn copy_payload(source: &Path, dest: &Path) -> Result<()> {
    let mut input = File::open(source)?;
    let mut size = input.metadata()?.len();
    if is_setup(&mut input)? {
        size -= TRAILER.len() as u64;
    }
    input.rewind()?;
    let mut output = File::create_new(dest)?;
    if io::copy(&mut input.take(size), &mut output)? != size {
        return Err(tr("Incomplete installer. Download RustifYT again.").into());
    }
    output.sync_all()?;
    Ok(())
}

fn folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let ptr = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let path = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(path?.into())
    }
}

pub fn registered() -> Option<PathBuf> {
    let key = CURRENT_USER.open(KEY).ok()?;
    Some(PathBuf::from(key.get_string("InstallLocation").ok()?).join("RustifYT.exe"))
}

// Shell links expand DOS short names. The target itself may already have
// been moved aside during uninstall, so resolve only the directory.
pub(crate) fn same_target(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    let (Some(left), Some(right)) = (a.file_name(), b.file_name()) else {
        return false;
    };
    left.eq_ignore_ascii_case(right)
        && a.parent()
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| b.parent().and_then(|d| d.canonicalize().ok()) == Some(p))
}

pub fn installed(exe: &Path) -> bool {
    registered().is_some_and(|target| same_target(&target, exe))
}

pub fn default_dir() -> PathBuf {
    folder(&FOLDERID_LocalAppData)
        .unwrap_or_else(|_| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()))
        .join(r"Programs\RustifYT")
}

pub fn sync_version(exe: &Path) -> bool {
    if !installed(exe) {
        return false;
    }
    if let Ok(key) = CURRENT_USER.options().read().write().open(KEY) {
        if key.get_string("DisplayVersion").ok().as_deref() != Some(CURRENT_VERSION) {
            let _ = key.set_string("DisplayVersion", CURRENT_VERSION);
            if let Ok(info) = exe.metadata() {
                let _ = key.set_u32("EstimatedSize", info.len().div_ceil(1024) as u32);
            }
        }
    }
    true
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn apartment() -> Result<Apartment> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    Ok(Apartment)
}

fn shortcut(path: &Path, exe: &Path, create: bool) -> Result<bool> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        let name = HSTRING::from(path.as_os_str());
        if path.try_exists()? {
            file.Load(&name, STGM_READ)?;
            let mut buf = [0; 32768];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
            let len = buf.iter().position(|&n| n == 0).unwrap_or(buf.len());
            let path_text = String::from_utf16(&buf[..len])?;
            let ours = same_target(Path::new(&path_text), exe);
            if create && !ours {
                return Err(
                    tr("A different RustifYT shortcut already exists. Rename it first.").into(),
                );
            }
            if !create && ours {
                fs::remove_file(path)?;
            }
            return Ok(false);
        }
        if create {
            write_link(path, exe)?;
        }
        Ok(create)
    }
}
fn write_link(path: &Path, exe: &Path) -> Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let target = HSTRING::from(exe.as_os_str());
        link.SetPath(&target)?;
        link.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap().as_os_str()))?;
        link.SetIconLocation(&target, 0)?;
        // The same identity the running window has, so a pinned shortcut stays one button.
        let store: windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore = link.cast()?;
        let id = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(crate::identity::ID);
        store.SetValue(&windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID, &id)?;
        store.Commit()?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(path.as_os_str()), true)?;
        Ok(())
    }
}

/// Where the shortcut of a place goes.
pub(crate) fn link_path(place: crate::places::Place) -> Option<PathBuf> {
    let id = match place {
        crate::places::Place::Desktop => &FOLDERID_Desktop,
        crate::places::Place::StartMenu => &FOLDERID_Programs,
        crate::places::Place::Startup => return None,
    };
    Some(folder(id).ok()?.join("RustifYT.lnk"))
}

/// A shortcut of ours whose program was moved or deleted opens this one again.
pub(crate) fn mend_link(place: crate::places::Place) {
    let Some(path) = link_path(place).filter(|p| p.exists()) else { return };
    let Ok(_apt) = apartment() else { return };
    if target(&path).is_ok_and(|t| !t.as_os_str().is_empty() && !t.exists()) {
        let _ = set_link(place, true);
    }
}
/// Writes a shortcut of ours again as it is: Start keeps the picture it had when the file was
/// last written, whatever the program looks like now.
pub(crate) fn touch_link(place: crate::places::Place) {
    let Some(path) = link_path(place).filter(|p| p.exists()) else { return };
    let (Ok(_apt), Ok(exe)) = (apartment(), std::env::current_exe()) else { return };
    if target(&path).is_ok_and(|t| same_target(&t, &exe)) {
        let _ = write_link(&path, &exe);
    }
}
fn target(path: &Path) -> Result<PathBuf> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        let mut buf = [0; 32768];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
        let len = buf.iter().position(|&n| n == 0).unwrap_or(buf.len());
        Ok(PathBuf::from(String::from_utf16(&buf[..len])?))
    }
}

/// Puts or takes away a shortcut to this program.
pub(crate) fn set_link(place: crate::places::Place, on: bool) -> std::result::Result<(), String> {
    let path = link_path(place).ok_or("no folder")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _apt = apartment().map_err(|e| e.to_string())?;
    // One left pointing at an older copy is replaced.
    if on && path.exists() {
        fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    shortcut(&path, &exe, on).map(drop).map_err(|e| e.to_string())
}

struct Locations {
    key: String,
    menu: PathBuf,
    desktop: Option<PathBuf>,
}

impl Locations {
    fn user(desktop: bool) -> Result<Self> {
        Ok(Self {
            key: KEY.into(),
            menu: folder(&FOLDERID_Programs)?.join("RustifYT.lnk"),
            desktop: desktop
                .then(|| folder(&FOLDERID_Desktop))
                .transpose()?
                .map(|p| p.join("RustifYT.lnk")),
        })
    }

    fn install(&self, source: &Path, dir: &Path) -> Result<()> {
        let _apt = apartment()?;
        let exe = dir.join("RustifYT.exe");
        // Undone by hand if something fails: Windows' own registry transactions don't work in
        // every computer (error 0x80071A91), and nothing could be installed there.
        let before = CURRENT_USER.open(&self.key).ok();
        let values: Vec<(String, Value)> = before.as_ref().and_then(|k| k.values().ok()).map_or_else(Vec::new, Iterator::collect);
        let previous = before.as_ref().and_then(|k| k.get_string("InstallLocation").ok());
        if let (Some(old), Some(before)) = (&previous, &before) {
            if Path::new(old) != dir {
                return Err(tr("Uninstall the existing copy before changing folders.").into());
            }
            if before
                .get_string("DisplayVersion")
                .is_ok_and(|v| version_newer(&v, CURRENT_VERSION))
            {
                return Err(tr("A newer version is installed. Download the latest Setup.").into());
            }
        }
        let fresh = !dir.try_exists()?;
        if !fresh && previous.is_none() && fs::read_dir(dir)?.next().is_some() {
            return Err(tr("Choose an empty folder or create a new one.").into());
        }
        super::drives::check_space(dir, source.metadata()?.len())?;
        fs::create_dir_all(dir)?;
        let stage = dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        let backup = dir.join(format!("RustifYT.exe.{}.previous", uuid::Uuid::new_v4()));
        let mut saved = false;
        let mut placed = false;
        let mut created = Vec::new();
        let result = (|| -> Result<()> {
            copy_payload(source, &stage)?;
            if previous.is_some() && exe.try_exists()? {
                crate::instance::close_running(Some(&exe))
                    .map_err(|error| io::Error::other(error))?;
                fs::rename(&exe, &backup)?;
                saved = true;
            }
            fs::rename(&stage, &exe)?;
            placed = true;
            for link in std::iter::once(&self.menu).chain(self.desktop.iter()) {
                if shortcut(link, &exe, true)? {
                    created.push(link);
                }
            }
            let key = CURRENT_USER.options().read().write().create().open(&self.key)?;
            key.set_string("DisplayName", "RustifYT")?;
            key.set_string("Publisher", "RustifYT")?;
            key.set_string("DisplayVersion", CURRENT_VERSION)?;
            key.set_string("InstallLocation", dir.to_string_lossy())?;
            key.set_string("DisplayIcon", format!("\"{}\",0", exe.display()))?;
            key.set_string(
                "UninstallString",
                format!("\"{}\" --uninstall", exe.display()),
            )?;
            key.set_u32("EstimatedSize", exe.metadata()?.len().div_ceil(1024) as u32)?;
            key.set_u32("NoModify", 1)?;
            key.set_u32("NoRepair", 1)?;
            key.set_u32("DesktopShortcut", self.desktop.is_some() as u32)?;
            Ok(())
        })();
        if result.is_err() {
            if before.is_none() {
                let _ = CURRENT_USER.remove_tree(&self.key);
            } else if let Ok(key) = CURRENT_USER.options().read().write().open(&self.key) {
                let new: Vec<String> = key.values().map_or_else(|_| Vec::new(), |v| v.map(|(name, _)| name).collect());
                for name in new.iter().filter(|n| !values.iter().any(|(old, _)| old == *n)) {
                    let _ = key.remove_value(name);
                }
                for (name, value) in &values {
                    let _ = key.set_value(name, value);
                }
            }
            for link in created {
                let _ = fs::remove_file(link);
            }
            let _ = fs::remove_file(stage);
            if placed {
                let _ = fs::remove_file(&exe);
            }
            if saved {
                let _ = fs::rename(&backup, &exe);
            }
            if fresh {
                let _ = fs::remove_dir(dir);
            }
        } else if saved {
            let _ = fs::remove_file(backup);
        }
        result
    }
}

pub fn desktop_selected() -> bool {
    CURRENT_USER
        .open(KEY)
        .and_then(|k| k.get_u32("DesktopShortcut"))
        .unwrap_or(1)
        != 0
}

pub fn install(dir: &Path, desktop: bool) -> std::result::Result<(), String> {
    if !dir.is_absolute() || dir.file_name().is_none() || dir.to_string_lossy().contains('"') {
        return Err(tr("Enter a full folder path, including the drive.").into());
    }
    let result = (|| -> Result<()> {
        let source = std::env::current_exe()?;
        let dir = std::path::absolute(dir)?;
        let old_link = !desktop && desktop_selected() && registered().is_some();
        Locations::user(desktop)?.install(&source, &dir)?;
        crate::instance::close_running(None).map_err(|error| {
            tf(
                "RustifYT is installed. Close the open app and start RustifYT again. {error}",
                &[("error", &error.to_string())],
            )
        })?;
        if old_link {
            if let (Ok(_apt), Ok(folder)) = (apartment(), folder(&FOLDERID_Desktop)) {
                let _ = shortcut(&folder.join("RustifYT.lnk"), &dir.join("RustifYT.exe"), false);
            }
        }
        Ok(())
    })();
    result.map_err(|e| {
        if e.downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
        {
            tr("Access denied. Choose a writable folder in your profile.").into()
        } else {
            e.to_string()
        }
    })
}

pub fn uninstall() -> std::result::Result<(), String> {
    remove_installed().map_err(|e| e.to_string())
}

fn remove_installed() -> Result<()> {
    let _apt = apartment()?;
    let exe = std::env::current_exe()?;
    if !installed(&exe) {
        return Err(tr("This copy is not the installed version.").into());
    }
    let locations = Locations::user(desktop_selected())?;
    let helper = folder(&FOLDERID_System)?.join(r"WindowsPowerShell\v1.0\powershell.exe");
    let retired = exe.with_file_name(format!("{}.uninstall", uuid::Uuid::new_v4()));
    fs::rename(&exe, &retired)?;
    // The running image stays locked until this window exits. Pass paths as
    // data, and remove only our renamed image and its now-empty directory.
    let cleanup = Command::new(helper)
        .args(["-NoProfile", "-NonInteractive", "-Command", r#"
            Wait-Process -Id $env:RUSTIFY_PARENT -ErrorAction SilentlyContinue
            for ($i=0; $i -lt 50; $i++) {
                try { [IO.File]::Delete($env:RUSTIFY_RETIRED); break } catch { Start-Sleep -Milliseconds 200 }
            }
            try { [IO.Directory]::Delete([IO.Path]::GetDirectoryName($env:RUSTIFY_RETIRED), $false) } catch {}
        "#])
        .env("RUSTIFY_PARENT", std::process::id().to_string())
        .env("RUSTIFY_RETIRED", &retired)
        .current_dir(std::env::temp_dir())
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .spawn();
    if let Err(e) = cleanup {
        fs::rename(retired, exe)?;
        return Err(e.into());
    }
    if let Err(e) = CURRENT_USER.remove_tree(KEY) {
        fs::rename(retired, exe)?;
        return Err(e.into());
    }
    let _ = crate::autostart::clear_for(&exe);
    for path in std::iter::once(&locations.menu).chain(locations.desktop.iter()) {
        let _ = shortcut(path, &exe, false);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_repairs_and_rolls_back_without_overwriting_other_files() -> Result<()> {
        let id = uuid::Uuid::new_v4();
        let tmp = std::env::temp_dir().join(format!("RustifYT test {id}"));
        let dir = tmp.join("Музыка & RustifYT");
        let exe = dir.join("RustifYT.exe");
        fs::create_dir_all(&dir)?;
        let setup = tmp.join("Renamed.exe");
        let payload = b"Portable test file, no trailer";
        fs::write(&setup, [payload.as_slice(), TRAILER].concat())?;
        let mut locations = Locations {
            key: format!(r"Software\RustifYTTest-{id}"),
            menu: tmp.join("Start.lnk"),
            desktop: None,
        };
        let desktop = tmp.join("Desktop.lnk");
        let result = (|| -> Result<()> {
            fs::write(&exe, "unrelated")?;
            assert!(locations.install(&setup, &dir).is_err());
            assert_eq!(fs::read(&exe)?, b"unrelated");
            assert!(CURRENT_USER.open(&locations.key).is_err(), "nothing is noted when it can't install");
            fs::remove_file(&exe)?;
            locations.install(&setup, &dir)?;
            assert_eq!(fs::read(&exe)?, payload);
            assert!(locations.menu.is_file() && !desktop.exists());
            let key = CURRENT_USER.open(&locations.key)?;
            assert_eq!(key.get_string("DisplayVersion")?, CURRENT_VERSION);
            assert_eq!(
                key.get_string("UninstallString")?,
                format!("\"{}\" --uninstall", exe.display())
            );
            drop(key);
            locations.desktop = Some(desktop.clone());
            fs::write(&desktop, "foreign shortcut")?;
            fs::write(&exe, "old version")?;
            assert!(locations.install(&setup, &dir).is_err());
            assert_eq!(fs::read(&desktop)?, b"foreign shortcut");
            assert_eq!(fs::read(&exe)?, b"old version");
            assert_eq!(CURRENT_USER.open(&locations.key)?.get_u32("DesktopShortcut")?, 0, "it stays as it was");
            fs::remove_file(&desktop)?;
            fs::write(&setup, payload)?;
            locations.install(&setup, &dir)?;
            assert_eq!(fs::read(&exe)?, payload);
            assert!(desktop.is_file());
            let _apt = apartment()?;
            shortcut(&desktop, &setup, false)?;
            assert!(desktop.exists());
            shortcut(&desktop, &exe, false)?;
            shortcut(&locations.menu, &exe, false)?;
            assert!(!desktop.exists() && !locations.menu.exists());
            Ok(())
        })();
        let _ = CURRENT_USER.remove_tree(&locations.key);
        fs::remove_dir_all(tmp)?;
        result
    }
}
