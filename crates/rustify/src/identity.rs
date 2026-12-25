//! Who Windows takes this program to be. Without a name of its own the taskbar knows it by its
//! path, and keeps showing whatever icon it first saw there, even a blank one.

use windows::core::HSTRING;

/// Change the last number if Windows ever holds on to a wrong icon again.
pub const ID: &str = "RustifYT.Player.1";

/// Takes the name, before any window opens, and tells Windows what to call it.
pub fn claim() {
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    if let Err(e) = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(ID)) } {
        eprintln!("app identity: {e}");
        return;
    }
    // The name the volume mixer and the media controls show.
    if let Err(e) = windows_registry::CURRENT_USER
        .create(format!("Software\\Classes\\AppUserModelId\\{ID}"))
        .and_then(|key| key.set_string("DisplayName", "RustifYT"))
    {
        eprintln!("app identity: {e}");
    }
}

/// Windows keeps pictures of the program's icon in several places, and goes on showing them
/// after it changes. Puts today's in all of them, and takes away the ones of programs of ours
/// that are no longer there.
pub fn renew_icon() {
    use std::hash::{Hash, Hasher};
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_IDLIST, SHCNF_PATHW};
    use windows_registry::{Type, CURRENT_USER};
    let Ok(exe) = std::env::current_exe() else { return };
    let icon = crate::brand::app_icon();
    let mut png = std::io::Cursor::new(Vec::new());
    let made = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba).is_some_and(|i| i.write_to(&mut png, image::ImageFormat::Png).is_ok());
    if !made {
        return;
    }
    let png = png.into_inner();
    // The list of the icons beside the clock, in the settings of the taskbar.
    if let Ok(all) = CURRENT_USER.options().read().write().open(r"Control Panel\NotifyIconSettings") {
        let names: Vec<String> = all.keys().map(Iterator::collect).unwrap_or_default();
        for name in names {
            let Ok(one) = all.options().read().write().open(&name) else { continue };
            let (Ok(path), Ok(tip)) = (one.get_string("ExecutablePath"), one.get_string("InitialTooltip")) else { continue };
            let path = std::path::PathBuf::from(path);
            if !ours(&path, &tip) {
                continue;
            }
            if !path.exists() {
                drop(one);
                let _ = all.remove_tree(&name);
            } else if path == exe && one.get_bytes("IconSnapshot").ok().as_deref() != Some(&png) {
                let _ = one.set_bytes("IconSnapshot", Type::Bytes, &png);
            }
        }
    }
    // Task Manager, the startup apps and the shortcuts take it from the Shell, which is told
    // only once: it makes the desktop draw itself again.
    let mut hash = std::hash::DefaultHasher::new();
    // The number goes up when something else has to take it again.
    (&png, &exe, 2).hash(&mut hash);
    let mark = format!("{:x}", hash.finish());
    let Ok(key) = CURRENT_USER.create(r"Software\RustifYT") else { return };
    if key.get_string("Icon").ok().as_ref() == Some(&mark) {
        return;
    }
    let mut paths = vec![exe];
    for place in [crate::places::Place::Desktop, crate::places::Place::StartMenu] {
        crate::setup::touch_link(place);
        paths.extend(crate::setup::link_path(place).filter(|p| p.exists()));
    }
    unsafe {
        for path in paths {
            let path = HSTRING::from(path.as_os_str());
            SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(path.as_ptr().cast()), None);
        }
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    let _ = key.set_string("Icon", &mark);
}
/// This program under any of the names it has had.
fn ours(exe: &std::path::Path, tip: &str) -> bool {
    let file = exe.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    file.starts_with("rustify") && file.ends_with(".exe") && ["rustify", "rustifyt"].contains(&tip.split([' ', '·', '-']).next().unwrap_or_default().to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::ours;
    use std::path::Path;
    #[test]
    fn only_its_own_icons_are_touched() {
        assert!(ours(Path::new(r"C:\x\Rustify-Mix.exe"), "Rustify"));
        assert!(ours(Path::new(r"C:\x\RustifYT.exe"), "RustifYT"));
        assert!(!ours(Path::new(r"C:\x\Spotify.exe"), "Spotify"));
        assert!(!ours(Path::new(r"C:\x\rustify-tool.exe"), "Another"));
    }
}
