//! What only a phone has: headphones with a codec of their own, and an ear for the DJ.
use super::*;

/// Asks Android for something. Elsewhere there's nobody to ask.
pub fn ask(_what: &str, _with: &str) {
    #[cfg(target_os = "android")]
    droid::ask(_what, _with);
}

/// How the sound travels to the wireless headphones.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Headset {
    /// "ask" for the permission, "none" without Bluetooth, "off" with nothing connected, "link"
    /// when Android has to be told that they go together, "yes", and "hand" when it won't be told.
    pub on: String,
    pub who: String,
    pub name: String,
    pub rate: u32,
    pub bits: u32,
    pub kbps: u32,
    /// The best that both ends know.
    pub best: String,
}
/// What's asked of them: all they can, all that the signal lets them, or what Android wants.
pub const MODES: [&str; 3] = ["best", "steady", ""];

impl Headset {
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn read(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }
    pub fn there(&self) -> bool {
        !self.who.is_empty()
    }
    /// It carries more than a compressed stream does.
    pub fn high(&self) -> bool {
        let n = self.name.to_lowercase();
        ["ldac", "lhdc", "hd", "lossless"].iter().any(|k| n.contains(k)) || self.bits >= 24
    }
    /// "LHDC V5 · 24 bits · 96 kHz"
    pub fn line(&self) -> String {
        let mut all = vec![self.name.clone()];
        if self.kbps > 0 {
            all.push(format!("{} kbps", self.kbps));
        }
        if self.bits > 0 {
            all.push(format!("{} bits", self.bits));
        }
        if self.rate > 0 {
            all.push(format!("{} kHz", self.rate as f32 / 1000.));
        }
        all.retain(|s| !s.is_empty());
        all.join("  ·  ")
    }
}

/// Where the words that are said go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ear {
    Dj,
    Search,
}
/// What the phone's recognizer says while someone talks.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Heard {
    Ready,
    /// How loud, from 0 to 1.
    Loud(f32),
    /// So far.
    Part(String),
    All(String),
    /// Nothing was understood, or it was closed.
    End,
    /// It has no network, isn't allowed, or this phone has none.
    Offline,
    Denied,
    None,
}
#[derive(Default)]
pub struct Mic {
    pub ear: Option<Ear>,
    pub loud: f32,
}

impl Desk {
    /// Once the app is open, and whenever the way of sending it changes.
    pub fn headset_start(&mut self) {
        ask("codec", MODES[self.extra.headset.min(2) as usize]);
    }
    /// What Android says of the headphones. What only the person can allow is asked once.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn headset_said(&mut self, ctx: &mut Context, now: Headset) {
        let was = std::mem::replace(&mut self.v.headset, now.clone());
        if now.on == "link" && now.there() && !self.extra.headset_asked.contains(&now.who) && self.extra.headset < 2 {
            self.extra.headset_asked.push(now.who.clone());
            self.save();
            ask("codec_link", "");
        }
        if !self.fingers() && now.there() && !now.name.is_empty() && (now.who != was.who || now.name != was.name) {
            ctx.toast(Some(Icon::Headphones), &format!("{}  ·  {}", now.who, now.line()));
        }
    }
    /// The permission to see them is asked when there's music to send, and once.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn headset_tick(&mut self) {
        if self.v.headset.on == "ask" && self.audio.is_playing() && !self.extra.headset_asked.iter().any(|w| w.is_empty()) {
            self.extra.headset_asked.push(String::new());
            self.save();
            ask("codec_ask", "");
        }
    }
    pub fn headset_card(&mut self, ui: &mut Ui) {
        let h = self.v.headset.clone();
        if h.on.is_empty() || h.on == "none" {
            return;
        }
        let a = row(ui, 74.);
        surface(ui, a, 18., 0.25);
        let lit = h.there();
        let c = vec2(a.left() + 36., a.center().y);
        ui.painter().fill(Rect::from_center_size(c, vec2(46., 46.)), Corner::Capsule, if lit { accent_color().fade(0.22) } else { Color::white(0.07) });
        glyph(ui, c, 23., Icon::Headphones, if lit { accent_color() } else { MUTED });
        let (title, about) = match h.on.as_str() {
            "ask" => (tr("Audífonos inalámbricos").to_owned(), tr("Deja que la app los vea para darles su mejor sonido").to_owned()),
            "off" => (tr("Audífonos inalámbricos").to_owned(), tr("Ninguno conectado").to_owned()),
            _ => (h.who.clone(), if h.name.is_empty() { tr("Conectados").to_owned() } else { h.line() }),
        };
        let button = match h.on.as_str() {
            "ask" => Some((tr("Permitir"), "codec_ask")),
            "link" => Some((tr("Vincular"), "codec_link")),
            "hand" => Some((tr("Abrir ajustes"), "codec_open")),
            _ => None,
        };
        let words = button.map_or(0., |(s, _)| ui.ctx.measure(s, 14.5, Weight::Semibold).x + 30.);
        let room = a.width() - 72. - words - if words > 0. { 24. } else { 14. };
        text(ui, sub(a, 70., 14., room, 24.), &title, 15.5, Weight::Semibold, WHITE);
        text(ui, sub(a, 70., 38., room, 22.), &about, 13., Weight::Medium, if h.high() { accent_color() } else { MUTED });
        if let Some((s, what)) = button {
            if pill(ui, "headset-do", sub(a, a.width() - words - 14., 19., words, 36.), s, None, true) {
                ask(what, "");
            }
        }
        if !h.there() {
            return;
        }
        let names = ["Máxima", "Estable", "Automática"];
        let b = self.setting_wide(ui, "Calidad en los audífonos", &names);
        let mut mode = self.extra.headset.min(2) as usize;
        if ui.in_rect("headset-mode", b, |ui| ui.add(Segmented::new(&mut mode, &names).width(b.width()))).changed() {
            self.extra.headset = mode as u8;
            self.save();
            self.headset_start();
        }
        let same = |a: &str, b: &str| a.to_lowercase().replace(' ', "") == b.to_lowercase().replace(' ', "");
        if h.on == "yes" && !h.best.is_empty() && same(&h.best, &h.name) {
            para(ui, &tf("{name} es lo mejor que tu móvil y tus audífonos entienden a la vez.", &[("name", &h.name)]));
        } else if h.on == "hand" {
            para(ui, "Tu móvil no deja que una app cambie el códec. Puedes elegirlo tú en sus ajustes de Bluetooth.");
        }
    }

    /// Whether there's an ear at all: only where the system understands what's said.
    pub fn can_hear(&self) -> bool {
        cfg!(target_os = "android") || cfg!(test) && self.v.phone
    }
    pub fn mic_toggle(&mut self, ctx: &mut Context, ear: Ear) {
        if self.v.mic.ear.take().is_some() {
            ask("hush", "");
            return;
        }
        ctx.set_focus(None);
        self.v.mic = Mic { ear: Some(ear), loud: 0. };
        ask("listen", self.extra.language.map_or("", |l| l.code()));
    }
    pub fn mic_button(&mut self, ui: &mut Ui, a: Rect, ear: Ear) {
        let on = self.v.mic.ear == Some(ear);
        let loud = ui.ctx.animate(Id::new("mic-loud"), if on { self.v.mic.loud } else { 0. }, Tuning::new(0.14, 0.8));
        let k = ui.ctx.animate_bool(Id::new(("mic-on", ear == Ear::Dj)), on, Tuning::SMOOTH).clamp(0., 1.);
        if k > 0.01 {
            // It grows with the voice.
            ui.painter().fill(a.expand(2. + 9. * loud), Corner::Capsule, accent_color().fade(0.22 * k));
            ui.painter().fill(a, Corner::Capsule, accent_color().fade(0.9 * k));
        }
        let (r, _) = hit(ui, "mic", a, if on { "Escuchando…" } else { "Dilo con tu voz" });
        let d = press(ui, &r);
        glyph(ui, a.center(), 20. - 2. * d, Icon::Mic, Color::white(0.8).lerp(dj::DEEP, k));
        if r.clicked() {
            self.mic_toggle(ui.ctx, ear);
        }
    }
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn mic_heard(&mut self, ctx: &mut Context, h: Heard) {
        let Some(ear) = self.v.mic.ear else { return };
        ctx.request_repaint();
        let mut put = |s: String| match ear {
            Ear::Dj => self.dj.draft = s,
            Ear::Search => self.v.query = s,
        };
        match h {
            Heard::Ready => (),
            Heard::Loud(n) => self.v.mic.loud = n,
            Heard::Part(s) => {
                if !s.is_empty() {
                    put(s)
                }
            }
            Heard::All(s) => {
                let s = s.trim().to_owned();
                self.v.mic = Mic::default();
                if s.is_empty() {
                    return;
                }
                match ear {
                    Ear::Dj => {
                        self.dj.draft = s.clone();
                        self.dj_ask(ctx, s);
                    }
                    Ear::Search => {
                        self.v.query = s.clone();
                        self.go(Route::Search(s));
                    }
                }
            }
            other => {
                self.v.mic = Mic::default();
                let why = match other {
                    Heard::Offline => "Sin conexión para entender la voz",
                    Heard::Denied => "Falta el permiso del micrófono",
                    Heard::None => "Este móvil no trae reconocimiento de voz",
                    _ => return,
                };
                ctx.toast(Some(Icon::Info), why);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_says_what_the_headphones_do() {
        let h = Headset::read(r#"{"on":"yes","who":"Buds","name":"LHDC V5","rate":96000,"bits":24,"best":"LHDC V5"}"#);
        assert!(h.there() && h.high());
        assert_eq!(h.line(), "LHDC V5  ·  24 bits  ·  96 kHz");
        let h = Headset::read(r#"{"on":"link","who":"Buds","name":"AAC","rate":44100,"bits":16}"#);
        assert!(!h.high());
        assert_eq!(h.line(), "AAC  ·  16 bits  ·  44.1 kHz");
        assert_eq!(Headset::read("?"), Headset::default());
    }
}
