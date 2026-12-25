//! UI language: system detection, persistence and a small JSON catalog.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    English,
    Russian,
    Polish,
    German,
    Spanish,
}

impl Language {
    pub const ALL: [Self; 5] = [
        Self::English,
        Self::Russian,
        Self::Polish,
        Self::German,
        Self::Spanish,
    ];

    /// Name shown in the language picker, always in that language.
    pub fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Russian => "Русский",
            Self::Polish => "Polski",
            Self::German => "Deutsch",
            Self::Spanish => "Español",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
            Self::Polish => "pl",
            Self::German => "de",
            Self::Spanish => "es",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::English => 0,
            Self::Russian => 1,
            Self::Polish => 2,
            Self::German => 3,
            Self::Spanish => 4,
        }
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or_default()
    }

    #[cfg(any(test, not(windows)))]
    pub fn from_locale(locale: &str) -> Self {
        let code = locale
            .trim()
            .split(['_', '-', '.', '@'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match code.as_str() {
            "ru" | "be" | "kk" => Self::Russian,
            "pl" => Self::Polish,
            "de" => Self::German,
            "es" | "ca" | "gl" => Self::Spanish,
            _ => Self::English,
        }
    }

    /// Best-effort system UI locale on a first launch.
    pub fn detect() -> Self {
        if cfg!(test) {
            return Self::English;
        }
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            let lang = unsafe { GetUserDefaultUILanguage() };
            return match lang & 0x03ff {
                0x19 => Self::Russian,
                0x15 => Self::Polish,
                0x07 => Self::German,
                0x0a => Self::Spanish,
                _ => Self::English,
            };
        }
        #[cfg(not(windows))]
        {
            let env = ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"]
                .iter()
                .find_map(|k| std::env::var(k).ok())
                .unwrap_or_default();
            let locale = if env.is_empty() || env == "C" || env == "POSIX" {
                #[cfg(target_os = "macos")]
                {
                    std::process::Command::new("defaults")
                        .args(["read", "-g", "AppleLocale"])
                        .output()
                        .ok()
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                        .unwrap_or_default()
                }
                #[cfg(not(target_os = "macos"))]
                String::new()
            } else {
                env
            };
            Self::from_locale(&locale)
        }
    }
}

type Catalog = HashMap<String, String>;

fn catalog(lang: Language) -> Option<&'static Catalog> {
    static RU: OnceLock<Catalog> = OnceLock::new();
    static PL: OnceLock<Catalog> = OnceLock::new();
    static DE: OnceLock<Catalog> = OnceLock::new();
    static ES: OnceLock<Catalog> = OnceLock::new();
    let (cell, a, b) = match lang {
        Language::English => return None,
        Language::Russian => (&RU, include_str!("ru_a.json"), include_str!("ru_b.json")),
        Language::Polish => (&PL, include_str!("pl_a.json"), include_str!("pl_b.json")),
        Language::German => (&DE, include_str!("de_a.json"), include_str!("de_b.json")),
        Language::Spanish => (&ES, include_str!("es_a.json"), include_str!("es_b.json")),
    };
    Some(cell.get_or_init(|| {
        let mut map: Catalog = serde_json::from_str(a).expect("language catalog a");
        let more: Catalog = serde_json::from_str(b).expect("language catalog b");
        map.extend(more);
        map
    }))
}

/// The texts the older catalogs don't have, a line each: as it is in the code and in the
/// other four languages, in the order [`Language::from_index`] has them less its own.
fn lines(all: &'static str, own: Language) -> impl Iterator<Item = (&'static str, [&'static str; 5])> {
    all.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(move |l| {
        let mut parts = l.split('|');
        let key = parts.next().unwrap_or_default();
        let mut said = [key; 5];
        // English, Spanish, then German, Polish and Russian: as they're written there.
        let other = if own == Language::Spanish { Language::English } else { Language::Spanish };
        for (to, text) in [other, Language::German, Language::Polish, Language::Russian].into_iter().zip(parts) {
            said[to.index()] = text;
        }
        (key, said)
    })
}
fn ours() -> &'static HashMap<&'static str, [&'static str; 5]> {
    static ALL: OnceLock<HashMap<&'static str, [&'static str; 5]>> = OnceLock::new();
    ALL.get_or_init(|| {
        lines(include_str!("ours.txt"), Language::Spanish)
            .chain(lines(include_str!("theirs.txt"), Language::English))
            .collect()
    })
}
/// Says in the current language a text written in the program itself. One that comes from
/// anywhere else, such as a song called «Cola», is never touched.
pub fn literal(text: &str) -> Option<&'static str> {
    if !written_here(text) {
        return None;
    }
    let core = text.trim_start();
    if core.len() != text.len() {
        return None;
    }
    lookup(current(), text)
}
/// Whether the text is part of the program's own file, as everything between quotes is.
#[cfg(windows)]
fn written_here(text: &str) -> bool {
    static IMAGE: OnceLock<std::ops::Range<usize>> = OnceLock::new();
    let image = IMAGE.get_or_init(|| unsafe {
        use windows::Win32::System::{LibraryLoader::GetModuleHandleW, ProcessStatus::{GetModuleInformation, MODULEINFO}, Threading::GetCurrentProcess};
        let mut info = MODULEINFO::default();
        let Ok(module) = GetModuleHandleW(None) else { return 0..0 };
        let known = GetModuleInformation(GetCurrentProcess(), module, &mut info, size_of::<MODULEINFO>() as u32);
        let start = info.lpBaseOfDll as usize;
        if known.is_ok() { start..start + info.SizeOfImage as usize } else { 0..0 }
    });
    image.contains(&(text.as_ptr() as usize))
}
#[cfg(target_os = "android")]
fn written_here(text: &str) -> bool {
    static IMAGE: OnceLock<std::ops::Range<usize>> = OnceLock::new();
    /// The library this very function is in, from its first byte to its last.
    unsafe extern "C" fn each(info: *mut libc::dl_phdr_info, _: usize, out: *mut std::ffi::c_void) -> i32 {
        unsafe {
            let info = &*info;
            let parts = std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize);
            let base = info.dlpi_addr as usize;
            let loaded = || parts.iter().filter(|p| p.p_type == libc::PT_LOAD).map(|p| base + p.p_vaddr as usize..base + (p.p_vaddr + p.p_memsz) as usize);
            let me = each as *const () as usize;
            if !loaded().any(|r| r.contains(&me)) {
                return 0;
            }
            let (from, to) = loaded().fold((usize::MAX, 0), |(a, b), r| (a.min(r.start), b.max(r.end)));
            *(out as *mut std::ops::Range<usize>) = from..to;
            1
        }
    }
    let image = IMAGE.get_or_init(|| {
        let mut found = 0..0;
        unsafe { libc::dl_iterate_phdr(Some(each), (&raw mut found).cast()) };
        found
    });
    image.contains(&(text.as_ptr() as usize))
}
#[cfg(not(any(windows, target_os = "android")))]
fn written_here(_: &str) -> bool {
    false
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn current() -> Language {
    Language::from_index(CURRENT.load(Ordering::Relaxed) as usize)
}

pub fn set(language: Language) {
    CURRENT.store(language.index() as u8, Ordering::Relaxed);
    rustify_core::client::set_language(language.code());
}

pub fn lookup(language: Language, key: &str) -> Option<&'static str> {
    if let Some(s) = catalog(language).and_then(|c| c.get(key)) {
        return Some(s.as_str());
    }
    ours().get(key).map(|said| said[language.index()])
}

/// Translates a static UI key in the current language.
pub fn tr<'a>(key: &'a str) -> &'a str {
    match lookup(current(), key) {
        Some(s) => s,
        None => key,
    }
}

/// Translates a template key containing `{name}` placeholders and fills them.
pub fn tf(pattern: &str, args: &[(&str, &str)]) -> String {
    let mut out = tr(pattern).to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

fn stored_language() -> Option<Language> {
    let path = rustify_core::user_data::data_dir().join("interface.json");
    let bytes = std::fs::read(path).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    serde_json::from_value(value.get("language")?.clone()).ok()
}

/// Called once when the app starts, before the login screen is drawn.
pub fn init_for_launch() -> Language {
    let language = stored_language().unwrap_or_else(Language::detect);
    set(language);
    let _ = rust_glass::text::IN_WORDS.set(literal);
    language
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locales_map_to_supported_languages() {
        assert_eq!(Language::from_locale("ru_RU.UTF-8"), Language::Russian);
        assert_eq!(Language::from_locale("pl-PL"), Language::Polish);
        assert_eq!(Language::from_locale("de_DE"), Language::German);
        assert_eq!(Language::from_locale("es_ES"), Language::Spanish);
        assert_eq!(Language::from_locale("en_US"), Language::English);
        assert_eq!(Language::from_locale("ja_JP"), Language::English);
    }

    #[test]
    fn native_names_and_indices_round_trip() {
        assert_eq!(Language::Russian.native_name(), "Русский");
        assert_eq!(Language::Polish.native_name(), "Polski");
        for (i, language) in Language::ALL.into_iter().enumerate() {
            assert_eq!(language.index(), i);
            assert_eq!(Language::from_index(i), language);
        }
    }

    #[test]
    fn every_language_has_translations() {
        let base = catalog(Language::Russian).expect("catalog");
        for language in Language::ALL {
            if language == Language::English {
                continue;
            }
            let map = catalog(language).expect("catalog");
            assert!(map.len() > 100, "{language:?} catalog too small");
            assert_eq!(map.len(), base.len(), "{language:?} key count");
            for (key, translation) in base {
                let value = map
                    .get(key)
                    .unwrap_or_else(|| panic!("{language:?} missing {key:?}"));
                assert!(!value.trim().is_empty(), "{language:?} empty {key:?}");
                let placeholders = |s: &str| {
                    let mut found: Vec<String> = s
                        .split('{')
                        .skip(1)
                        .filter_map(|p| p.split('}').next().map(str::to_owned))
                        .collect();
                    found.sort();
                    found
                };
                assert_eq!(
                    placeholders(key),
                    placeholders(translation),
                    "{language:?} placeholders for {key:?}"
                );
            }
        }
    }

    #[test]
    fn newer_texts_are_in_all_five() {
        for (all, own) in [(include_str!("ours.txt"), Language::Spanish), (include_str!("theirs.txt"), Language::English)] {
            let mut seen = std::collections::HashSet::new();
            for (n, line) in all.lines().enumerate().filter(|(_, l)| !l.starts_with('#')) {
                let parts: Vec<&str> = line.split('|').collect();
                assert_eq!(parts.len(), 5, "line {}: {line}", n + 1);
                assert!(parts.iter().all(|p| !p.trim().is_empty()), "line {}: {line}", n + 1);
                assert!(seen.insert(parts[0]), "twice: {}", parts[0]);
                let slots = |s: &str| {
                    let mut all: Vec<String> = s.split('{').skip(1).filter_map(|p| Some(p.split_once('}')?.0.to_owned())).collect();
                    all.sort();
                    all
                };
                assert!(parts.iter().all(|p| slots(p) == slots(parts[0])), "slots, line {}: {line}", n + 1);
            }
            assert_eq!(lookup(own, all.lines().nth(1).unwrap().split('|').next().unwrap()), all.lines().nth(1).unwrap().split('|').next());
        }
        assert_eq!(lookup(Language::English, "Cola"), Some("Queue"));
        assert_eq!(lookup(Language::German, "Sign in"), Some("Anmelden"));
    }

    #[test]
    fn a_song_is_never_translated() {
        assert!(written_here("Cola"));
        assert!(!written_here(&String::from("Cola")));
        assert_eq!(literal(&String::from("Cola")), None);
    }

    #[test]
    fn translates_core_labels_and_templates() {
        assert_eq!(lookup(Language::Russian, "Settings"), Some("Настройки"));
        assert_eq!(lookup(Language::Polish, "Language"), Some("Język"));
        assert_eq!(lookup(Language::German, "Settings"), Some("Einstellungen"));
        assert_eq!(lookup(Language::Spanish, "Settings"), Some("Ajustes"));
        let map = catalog(Language::Russian).expect("catalog");
        assert_eq!(
            map["Welcome to RustifYT"],
            lookup(Language::Russian, "Welcome to RustifYT").unwrap()
        );
    }
}
