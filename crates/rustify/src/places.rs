//! Where the program can be opened from: the desktop, the Start menu and Windows' own start.

#[cfg(windows)]
pub use imp::{has, set, welcome};

#[derive(Clone, Copy)]
pub enum Place {
    Desktop,
    StartMenu,
    Startup,
}
pub const ALL: [(Place, &str); 3] = [
    (Place::Desktop, "Acceso directo en el escritorio"),
    (Place::StartMenu, "Acceso en el menú Inicio"),
    (Place::Startup, "Abrir al encender el equipo"),
];

#[cfg(windows)]
mod imp {
    use super::{Place, ALL};
    use windows_registry::CURRENT_USER;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const OURS: &str = r"Software\RustifYT";

    fn command() -> Option<String> {
        Some(format!("\"{}\"", std::env::current_exe().ok()?.display()))
    }
    pub fn has(place: Place) -> bool {
        match place {
            Place::Startup => CURRENT_USER.open(RUN).and_then(|k| k.get_string("RustifYT")).ok() == command(),
            _ => crate::setup::link_path(place).is_some_and(|p| p.exists()),
        }
    }
    pub fn set(place: Place, on: bool) -> Result<(), String> {
        if crate::stays_in() {
            return Ok(());
        }
        match place {
            Place::Startup => {
                let key = CURRENT_USER.create(RUN).map_err(|e| e.to_string())?;
                if on {
                    key.set_string("RustifYT", command().ok_or("exe")?).map_err(|e| e.to_string())
                } else {
                    key.remove_value("RustifYT").map_err(|e| e.to_string())
                }
            }
            _ => crate::setup::set_link(place, on),
        }
    }
    /// If the program was moved to another folder, what opened it follows it.
    fn mend() {
        for (place, _) in ALL {
            crate::setup::mend_link(place);
        }
        let start = CURRENT_USER.open(RUN).and_then(|k| k.get_string("RustifYT"));
        if start.is_ok_and(|s| !std::path::Path::new(s.trim_matches('"')).exists()) {
            let _ = set(Place::Startup, true);
        }
        // Once it's beside the clock.
        std::thread::sleep(std::time::Duration::from_secs(4));
        crate::identity::renew_icon();
    }
    /// The first time it's opened it puts itself in all three; after that they're the listener's.
    pub fn welcome() {
        let ours = std::env::current_exe().is_ok_and(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("RustifYT.exe")));
        let Ok(key) = CURRENT_USER.create(OURS) else { return };
        if !ours {
            return;
        }
        if key.get_u32("Placed").is_ok() {
            std::thread::spawn(mend);
            return;
        }
        // Once only, even if one can't be put: trying each time would bring back those the
        // listener takes away.
        for (place, name) in ALL {
            if let Err(e) = set(place, true) {
                eprintln!("{name}: {e}");
            }
        }
        let _ = key.set_u32("Placed", 1);
    }
}
