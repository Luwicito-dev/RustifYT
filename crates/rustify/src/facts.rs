//! The song's own data: what the services tell of it and what's measured from its sound.
//! The listener chooses which to see.
use super::*;
use rustify_player::Facts;
use std::sync::{Mutex, OnceLock};

pub const NAMES: [&str; 13] = [
    "Publicada", "Pulsaciones", "Tonalidad", "Volumen", "Reproducciones", "Tus escuchas", "Calidad", "Álbum", "Duración", "Recorrido", "Sello", "Pista", "En la playlist desde",
];
/// What a list can say of each song, beside its length.
pub const LISTED: [&str; 6] = ["Reproducciones", "Pulsaciones", "Tonalidad", "Volumen", "Tus escuchas", "Nada"];

/// What's seen until something else is chosen.
const USUAL: [u8; 6] = [0, 1, 2, 3, 4, 5];

/// Measured before: speed, loudness and key, by song.
type Known = HashMap<String, (Option<f32>, Option<f32>, Option<(u8, bool)>)>;
fn path() -> PathBuf {
    user_data::data_dir().join("cache").join("facts.json")
}
fn known() -> &'static Mutex<Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let read = || serde_json::from_slice(&std::fs::read(path()).ok()?).ok();
        Mutex::new(if cfg!(test) { None } else { read() }.unwrap_or_default())
    })
}
pub fn put(uri: &str, f: Facts) {
    let Ok(mut all) = known().lock() else { return };
    let new = (f.bpm, f.loud, f.key);
    if all.get(uri) == Some(&new) {
        return;
    }
    all.insert(uri.to_owned(), new);
    if all.len() > 4_000 {
        let extra: Vec<String> = all.keys().filter(|k| *k != uri).take(1_000).cloned().collect();
        extra.iter().for_each(|k| {
            all.remove(k);
        });
    }
    if !cfg!(test) {
        if let Ok(data) = serde_json::to_vec(&*all) {
            std::thread::spawn(move || {
                static WRITING: Mutex<()> = Mutex::new(());
                let _one = WRITING.lock();
                let tmp = path().with_extension("tmp");
                if std::fs::write(&tmp, data).is_ok() {
                    let _ = std::fs::rename(tmp, path());
                }
            });
        }
    }
}
fn of(uri: &str) -> Facts {
    let (bpm, loud, key) = known().lock().ok().and_then(|k| k.get(uri).copied()).unwrap_or_default();
    Facts { bpm, loud, key, secs: 0. }
}
pub fn key_name((root, minor): (u8, bool)) -> String {
    let names = ["Do", "Do♯", "Re", "Mi♭", "Mi", "Fa", "Fa♯", "Sol", "La♭", "La", "Si♭", "Si"];
    format!("{} {}", names[root as usize % 12], if minor { "menor" } else { "mayor" })
}

/// The key as those who mix write it: its number on their wheel, and A for minor or B for major.
/// The same one, or its neighbours, go well together.
pub fn wheel((root, minor): (u8, bool)) -> String {
    let major = if minor { root + 3 } else { root } as u32;
    format!("{}{}", (major * 7 + 7) % 12 + 1, if minor { 'A' } else { 'B' })
}

impl Desk {
    /// How fast a song goes, once measured.
    /// All that is known of how a song sounds.
    pub fn sound_of(&self, t: &Track) -> Facts {
        let (kept, now) = (of(&t.uri), &self.audio.facts);
        if !self.current(&t.uri) {
            return kept;
        }
        Facts { bpm: now.bpm.or(kept.bpm), loud: now.loud.or(kept.loud), key: now.key.or(kept.key), secs: now.secs }
    }
    pub fn bpm_of(&self, t: &Track) -> Option<f32> {
        self.audio.facts.bpm.filter(|_| self.current(&t.uri)).or_else(|| of(&t.uri).bpm)
    }
    /// Keeps what's measured while a song plays. A longer listen says more than a short one.
    pub fn facts_tick(&mut self) {
        let f = self.audio.facts;
        if let Some(t) = self.audio.now_playing.as_ref().filter(|_| f.secs > 25. && self.v.facts_said != f.secs) {
            put(&t.uri, f);
            self.v.facts_said = f.secs;
        }
    }
    /// One of the data of this song, if it's known.
    fn fact(&mut self, t: &Track, which: u8) -> Option<String> {
        let current = self.current(&t.uri);
        let live = if current && self.audio.facts.secs > 0. { self.audio.facts } else { of(&t.uri) };
        let live = if live.bpm.is_none() && live.key.is_none() { of(&t.uri) } else { live };
        let album = t.album.as_ref().filter(|a| !a.uri.is_empty()).map(|a| Route::item(&a.uri));
        let page = |d: &mut Self| {
            let r = album.clone()?;
            d.ensure(&r);
            d.pages.get(&r).cloned()
        };
        let filled = |s: String| (!s.trim().is_empty()).then_some(s);
        match which {
            0 => page(self).and_then(|p| match p.as_ref() {
                Page::Album(a) => filled(a.year.clone()),
                _ => None,
            }),
            1 => live.bpm.map(|b| format!("{b:.0} BPM")),
            2 => live.key.map(key_name),
            3 => live.loud.map(|l| format!("{l:.1} dB").replace('-', "−").replace('.', ",")),
            4 => t.playcount.filter(|n| *n > 0).map(format_count),
            5 => {
                let n = self.v.heard.times(&t.uri);
                (n > 0).then(|| if n == 1 { tr("1 vez").into() } else { tf("{n} veces", &[("n", &n.to_string())]) })
            }
            6 => current.then(|| self.audio.format_label.split(" · ").next().unwrap_or("").to_owned()).and_then(filled),
            7 => t.album.as_ref().and_then(|a| filled(a.name.clone())),
            8 => (t.duration_ms > 0).then(|| format_ms(t.duration_ms)),
            9 => (current && self.audio.duration_ms > 0).then(|| format!("{} %", (self.audio.position_ms * 100 / self.audio.duration_ms).min(100))),
            10 => page(self).and_then(|p| match p.as_ref() {
                Page::Album(a) => filled(a.label.clone()),
                _ => None,
            }),
            11 => (t.track_number > 0).then(|| format!("N.º {}", t.track_number)),
            _ => filled(t.added_at.chars().take(10).collect::<String>().split('-').rev().collect::<Vec<_>>().join("/")),
        }
    }
    /// What was chosen to see of each song in a list.
    pub fn listed(&mut self, t: &Track) -> Option<String> {
        let which = *[4, 1, 2, 3, 5].get(self.extra.list_fact)?;
        self.fact(t, which)
    }
    fn facts_mine(&self) -> Vec<u8> {
        self.extra.facts.clone().unwrap_or_else(|| USUAL.to_vec())
    }
    /// The first ones in a line, to go by the title.
    pub fn facts_line(&mut self, t: &Track) -> Option<String> {
        if !self.extra.facts_line {
            return None;
        }
        let said: Vec<String> = self.facts_mine().into_iter().filter_map(|f| self.fact(t, f)).take(4).collect();
        (!said.is_empty()).then(|| said.join("   "))
    }
    fn facts_shown(&mut self, t: &Track) -> Vec<(u8, Option<String>)> {
        let mine = self.facts_mine();
        if self.v.facts_open {
            return (0..NAMES.len() as u8).map(|f| (f, self.fact(t, f))).collect();
        }
        mine.into_iter().filter(|f| (*f as usize) < NAMES.len()).filter_map(|f| Some((f, Some(self.fact(t, f)?)))).collect()
    }
    /// The card with them, as tall as it needs.
    pub fn facts_card(&mut self, ui: &mut Ui, t: &Track) {
        const TILE: f32 = 58.;
        let shown = self.facts_shown(t);
        let mut mine = self.facts_mine();
        let open = self.v.facts_open;
        let w = ui.available_width();
        let columns = ((w - 40.) / 168.).floor().max(1.) as usize;
        let rows = shown.len().div_ceil(columns).max(1);
        let foot = if open { 46. } else { 0. };
        let a = ui.allocate(vec2(w, 62. + rows as f32 * (TILE + 8.) + 10. + foot));
        surface(ui, a, 26., 0.);
        text(ui, sub(a, 20., 14., w - 160., 34.), "La canción en datos", 20., Weight::Bold, WHITE);
        let label = if open { "Listo" } else { "Elegir datos" };
        let wide = if open { 84. } else { 134. };
        if pill(ui, "facts-open", sub(a, w - wide - 16., 14., wide, 34.), label, Some(if open { Icon::Check } else { Icon::Sliders }), open) {
            self.v.facts_open ^= true;
        }
        if shown.is_empty() {
            text(ui, sub(a, 20., 62., w - 40., 40.), "Se están midiendo mientras suena.", 14., Weight::Regular, MUTED);
        }
        let each = (w - 40. - (columns - 1) as f32 * 8.) / columns as f32;
        for (i, (f, said)) in shown.into_iter().enumerate() {
            let b = sub(a, 20. + (i % columns) as f32 * (each + 8.), 62. + (i / columns) as f32 * (TILE + 8.), each, TILE);
            let on = mine.contains(&f);
            let mut hover = 0.;
            if open {
                let (r, h) = hit(ui, ("fact", f), b, if on { "Quitar" } else { "Mostrar" });
                hover = h;
                if r.clicked() {
                    if on {
                        mine.retain(|x| *x != f);
                    } else {
                        mine.push(f);
                    }
                    self.extra.facts = Some(mine.clone());
                    self.save();
                }
            }
            let lit = if open { ui.ctx.animate_bool(ui.make_id(("fact-on", f)), on, Tuning::SNAP).clamp(0., 1.) } else { 0. };
            ui.painter().fill(b, 16., Color::white(0.05 + hover * 0.05).lerp(accent_color().fade(0.3), lit));
            let ink = if open && !on { MUTED } else { WHITE };
            text(ui, sub(b, 14., 8., each - 28., 18.), NAMES[f as usize], 12.5, Weight::Medium, MUTED);
            text(ui, sub(b, 14., 26., each - 28., 24.), said.as_deref().unwrap_or("—"), 16., Weight::Semibold, ink);
        }
        if open {
            let b = sub(a, 20., a.height() - 50., w - 40., 36.);
            text(ui, sub(b, 0., 0., b.width() - 70., 36.), "Ver los cuatro primeros también arriba", 14., Weight::Medium, WHITE);
            let mut on = self.extra.facts_line;
            if ui.in_rect("facts-line", sub(b, b.width() - 54., 5.2, 54., 26.), |ui| ui.add(Toggle::new(&mut on).scale(0.8))).changed() {
                self.extra.facts_line = on;
                self.save();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_are_said_as_they_are_sung() {
        assert_eq!(key_name((9, true)), "La menor");
        assert_eq!([(9, true), (0, false), (7, false), (5, false), (11, false), (10, false), (2, true)].map(wheel), ["8A", "8B", "9B", "7B", "1B", "6B", "7A"]);
        assert_eq!(key_name((6, false)), "Fa♯ mayor");
    }
}
