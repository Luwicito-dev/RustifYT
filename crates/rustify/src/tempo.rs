//! The speed and pitch of each song, and the sleep timer.

use crate::studio::{pick, slide, switch};
use crate::*;
use rustify_player::Tune;
use std::time::Instant;

/// A tune as it's written down. Those from before had only the first three.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(from = "Written")]
pub struct Kept {
    pub speed: f32,
    pub pitch: f32,
    pub vinyl: bool,
    pub space: f32,
    pub body: f32,
    /// Without what makes up for the change.
    pub raw: bool,
    /// Whose it is, to list it.
    pub song: Option<Box<Track>>,
}
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Written {
    Old(f32, f32, bool),
    New {
        speed: f32,
        pitch: f32,
        vinyl: bool,
        #[serde(default)]
        space: f32,
        #[serde(default)]
        body: f32,
        #[serde(default)]
        raw: bool,
        #[serde(default)]
        song: Option<Box<Track>>,
    },
}
impl From<Written> for Kept {
    fn from(w: Written) -> Self {
        match w {
            Written::Old(speed, pitch, vinyl) => Self { speed, pitch, vinyl, ..Default::default() },
            Written::New { speed, pitch, vinyl, space, body, raw, song } => Self { speed, pitch, vinyl, space, body, raw, song },
        }
    }
}
impl Kept {
    pub fn new(t: Tune, song: Option<Track>) -> Self {
        Self { speed: t.speed, pitch: t.pitch, vinyl: t.vinyl, space: t.space, body: t.body, raw: !t.care, song: song.map(Box::new) }
    }
    pub fn tune(&self) -> Tune {
        Tune { speed: self.speed, pitch: self.pitch, vinyl: self.vinyl, space: self.space, body: self.body, care: !self.raw }.tidy()
    }
}
/// What the player has to know of the tunes that were kept.
pub fn tunes(e: &Extras) -> PlayerCommand {
    PlayerCommand::Tunes {
        all: e.tune_all.as_ref().map(Kept::tune).unwrap_or_default(),
        songs: e.tunes.iter().map(|(uri, t)| (uri.clone(), t.tune())).collect(),
    }
}
const FADES: [u32; 4] = [0, 15, 30, 60];

/// What is known of a song to suggest how to hear it.
#[derive(Default)]
struct About<'a> {
    title: &'a str,
    bpm: Option<f32>,
    key: Option<(u8, bool)>,
    /// How loud it is, in dB; the louder the closer to 0.
    loud: Option<f32>,
    /// Words sung in a second, when its lyrics say when each line goes.
    pace: Option<f32>,
    hour: Option<u16>,
    /// How others of the same artist were left: speeds and tones.
    habits: Vec<(f32, f32)>,
}
/// A way of hearing a song worked out from the song itself.
struct Idea {
    name: &'static str,
    why: String,
    tune: Tune,
    points: f32,
}
/// The speed a tone goes with when a record turns slower or faster.
fn of_tone(semitones: f32) -> f32 {
    2f32.powf(semitones / 12.)
}
fn fine(speed: f32) -> f32 {
    (speed * 1000.).round() / 1000.
}
/// The pulse to take a song to: of those people settle on, the one a small change reaches.
/// `best` is the change that suits most, and none goes past `most`.
fn pulse(bpm: f32, goals: &[f32], best: f32, most: f32) -> Option<(f32, f32)> {
    goals
        .iter()
        // A song counted at double or half goes the same.
        .flat_map(|g| [*g, g * 0.5, g * 2.])
        .map(|g| (g / bpm, g))
        .filter(|(k, _)| if most > 1. { *k > 1.012 && *k <= most } else { *k < 0.988 && *k >= most })
        .min_by(|a, b| (a.0 - best).abs().total_cmp(&(b.0 - best).abs()))
}
/// Two or three ways to hear a song, from its pulse, its key, its loudness and its words.
fn suggest(a: &About) -> Vec<Idea> {
    let title = a.title.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| title.contains(w));
    let night = a.hour.is_some_and(|h| !(7..22).contains(&h));
    // A loud master already is full; a quiet one takes some body without getting muddy.
    let quiet = a.loud.map_or(0.3, |l| ((-9. - l) / 9.).clamp(0., 1.));
    let part = |x: f32| (x * 100.).round() / 100.;
    let mut ideas = Vec::new();
    if !a.habits.is_empty() {
        let n = a.habits.len() as f32;
        let (s, p) = a.habits.iter().fold((0., 0.), |(s, p), h| (s + h.0 / n, p + h.1 / n));
        let tune = Tune { speed: fine(s), pitch: part(p), ..Default::default() };
        let why = if a.habits.len() == 1 { tr("Como dejaste otra de este artista").into() } else { tf("Como sueles dejar a este artista, en {n} canciones", &[("n", &a.habits.len().to_string())]) };
        ideas.push(Idea { name: "A tu manera", why, tune, points: 5. + n.min(4.) });
    }
    // Faster, to a pulse the body follows by itself.
    let up = a.bpm.and_then(|b| pulse(b, &[96., 104., 112., 120., 128., 140., 174.], 1.05, 1.12).map(|(k, g)| (k, tf("De {from} a {to} BPM, con la misma voz", &[("from", &format!("{b:.0}")), ("to", &format!("{g:.0}"))]))));
    let (k, why) = up.unwrap_or((1.04, tr("Un poco más rápida, con la misma voz").into()));
    let lively = a.bpm.is_some_and(|b| b > 112.);
    ideas.push(Idea {
        name: "Con más empuje",
        why,
        tune: Tune { speed: fine(k), body: part(0.18 * quiet), ..Default::default() },
        points: 2. + if lively { 0.8 } else { 0. } + if night { -1. } else { 0.5 } + if has(&["remix", "club", "dance"]) { 1.5 } else { 0. },
    });
    // Slower as a tape: tone and pulse go down together, and as much as leaves it in tune.
    let slow = if a.bpm.is_some_and(|b| b < 92.) { 0.5 } else { 1. };
    ideas.push(Idea {
        name: "Más calma",
        why: match a.bpm {
            Some(b) => tf(
                if slow == 1. { "Como una cinta: baja un semitono y queda a {bpm} BPM" } else { "Como una cinta: baja medio semitono y queda a {bpm} BPM" },
                &[("bpm", &format!("{:.0}", b * of_tone(-slow)))],
            ),
            None => tr("Como una cinta, un semitono más grave").into(),
        },
        tune: Tune { speed: fine(of_tone(-slow)), vinyl: true, space: part(0.1 + 0.12 * quiet), body: part(0.2 * quiet), ..Default::default() },
        points: 1.8 + if night { 1.8 } else { 0. } + if has(&["acoustic", "acústic", "piano", "ballad", "balada", "slow", "chill"]) { 1.5 } else { 0. },
    });
    if let Some(p) = a.pace.filter(|p| *p > 2.5) {
        let k = fine((2.35 / p).clamp(0.72, 0.97));
        let why = tf("Se cantan {n} palabras por segundo: así caben en la boca", &[("n", &format!("{p:.1}").replace('.', ","))]);
        ideas.push(Idea { name: "Para cantarla", why, tune: Tune { speed: k, ..Default::default() }, points: 3.2 });
    }
    // To a key with no sharps to play along, or to the softer tuning.
    let easy: &[(u8, bool)] = &[(0, false), (7, false), (2, false), (9, true), (4, true), (2, true)];
    let near = a.key.filter(|k| !easy.contains(k)).and_then(|(root, minor)| {
        [-1i32, 1, -2, 2].into_iter().find_map(|d| {
            let to = ((root as i32 + d).rem_euclid(12) as u8, minor);
            easy.contains(&to).then_some((d, facts::key_name((root, minor)), facts::key_name(to)))
        })
    });
    ideas.push(match near {
        Some((d, from, to)) => Idea {
            name: "Fácil de tocar",
            why: tf("De {from} a {to}, al mismo ritmo", &[("from", from.as_ref()), ("to", to.as_ref())]),
            tune: Tune { pitch: d as f32, ..Default::default() },
            points: 1.6,
        },
        None => Idea {
            name: "Afinación suave",
            why: tr("El la a 432 Hz, al mismo ritmo").into(),
            tune: Tune { pitch: -0.32, ..Default::default() },
            points: 1.5,
        },
    });
    ideas.sort_by(|x, y| y.points.total_cmp(&x.points));
    let mut out: Vec<Idea> = Vec::new();
    for i in ideas {
        let same = |o: &Idea| (o.tune.speed - i.tune.speed).abs() < 0.008 && (o.tune.pitch - i.tune.pitch).abs() < 0.2;
        if out.len() < 3 && !i.tune.plain() && !out.iter().any(same) {
            out.push(i);
        }
    }
    out
}
/// A line that opens and closes what's under it.
fn fold(ui: &mut Ui, key: &'static str, name: &str, open: &mut bool) -> bool {
    let a = row(ui, 36.);
    let (r, h) = hit(ui, key, a, name);
    surface(ui, a, 18., h * 0.7);
    text(ui, sub(a, 14., 0., a.width() - 52., 36.), name, 13.5, Weight::Semibold, text_color());
    let mid = vec2(a.right() - 22., a.center().y);
    ui.painter().icon(mid, 15., if *open { Icon::ChevronUp } else { Icon::ChevronDown }, MUTED);
    if r.clicked() {
        *open ^= true;
        ui.ctx.request_repaint();
    }
    *open
}

/// A number with only the decimals it needs, at least `least`.
fn short(v: f32, least: usize) -> String {
    let mut s = format!("{v:.3}");
    while s.ends_with('0') && s.len() - s.find('.').unwrap_or(0) - 1 > least {
        s.pop();
    }
    s.trim_end_matches('.').to_owned()
}
/// "x1.15", with the tone if it isn't the song's.
pub fn said(t: Tune) -> String {
    let speed = (t.speed != 1.).then(|| format!("x{}", short(t.speed, 2)));
    let pitch = (t.pitch != 0.).then(|| format!("{}{} st", if t.pitch > 0. { "+" } else { "-" }, short(t.pitch.abs(), 0)));
    let words: Vec<String> = speed.into_iter().chain(pitch).collect();
    if words.is_empty() { tr("Efecto").into() } else { words.join(" ") }
}

/// Speed or tone: a wheel to turn, with its name and its value over it.
struct Knob {
    name: &'static str,
    range: (f32, f32),
    /// What it is without touching it.
    home: f32,
    /// How much each mark is; ten times finer by hand.
    mark: f32,
    say: fn(i64) -> String,
}
fn knob(ui: &mut Ui, a: Rect, w: Knob, v: &mut f32, run: &mut f32, big: &str, small: &str) {
    text(ui, sub(a, 16., 0., a.width() * 0.4, 30.), w.name, 13.5, Weight::Semibold, MUTED);
    let changed = *v != w.home;
    let ink = if changed { accent_color() } else { text_color() };
    let wide = ui.ctx.measure(big, 23., Weight::Bold).x;
    center(ui, sub(a, 0., 0., a.width(), 30.), big, 23., Weight::Bold, ink);
    if changed && icon(ui, (w.name, 2), sub(a, a.width() - 44., 0., 30., 30.), Icon::Close, "Dejarla como era", false) {
        (*v, *run) = (w.home, 0.);
        return;
    }
    let room = a.width() * 0.5 - wide * 0.5 - if changed { 54. } else { 24. };
    if room > 56. && !small.is_empty() {
        text(ui, rect(a.center().x + wide * 0.5 + 9., a.top() + 2., room, 29.), small, 11.5, Weight::Regular, MUTED);
    }
    for (n, i, tip, side) in [(0, Icon::Minus, "Un poco menos", -1.), (1, Icon::Plus, "Un poco más", 1.)] {
        let b = sub(a, if n == 0 { 8. } else { a.width() - 40. }, 37., 32., 32.);
        if icon(ui, (w.name, n), b, i, tip, false) {
            // The next mark, exactly.
            let k = *v / w.mark;
            let next = if side > 0. { (k + 0.05).floor() + 1. } else { (k - 0.05).ceil() - 1. };
            (*v, *run) = ((next * w.mark).clamp(w.range.0, w.range.1), 0.);
        }
    }
    let marks = |v: f32| ((v - w.range.0) / w.mark) as f64;
    let mut at = marks(*v);
    let turn = Wheel { key: w.name, apart: 9., major: 10, max: marks(w.range.1), keep: 10., name: w.say, whole: false, most: 3. };
    let moving = wheel(ui, sub(a, 46., 30., a.width() - 92., 60.), turn, &mut at, run);
    let home = marks(w.home);
    if moving {
        // It holds on a little when it goes by where it was recorded.
        if (at - home).abs() < 0.45 && run.abs() < 140. {
            at = home;
        }
        let new = w.range.0 + (at * 10.).round() as f32 / 10. * w.mark;
        *v = if (at - home).abs() < 0.01 { w.home } else { (new * 1000.).round() / 1000. };
    }
}

/// What the timer's ruler is at.
#[derive(Default)]
pub struct Dial {
    /// Time, or songs.
    pub kind: usize,
    pub secs: f64,
    pub songs: f64,
    /// How fast each ruler goes on by itself after letting it go.
    speed: [f32; 5],
    moving: bool,
}
const MOST_TIME: f64 = 24. * 3600.;
const MOST_SONGS: f64 = 9999.;
pub fn clock(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}
/// The hour it will be after some seconds.
fn ends_at(secs: u64) -> Option<String> {
    let (h, m, s) = home::hms()?;
    let t = (h as u64 * 3600 + m as u64 * 60 + s as u64 + secs) % 86_400;
    Some(format!("{}:{:02}", t / 3600, t / 60 % 60))
}
/// A ruler without end that runs under a needle.
struct Wheel {
    key: &'static str,
    /// How far each mark is from the next.
    apart: f32,
    /// Every how many marks there is a tall one with its number.
    major: i64,
    max: f64,
    /// It stops on whole marks counted in this many pieces: a minute keeps its seconds.
    keep: f64,
    name: fn(i64) -> String,
    /// It rests on a whole mark after a run.
    whole: bool,
    /// How many times further it may go for being dragged quickly.
    most: f32,
}
/// How much further it goes the faster it's dragged, to reach far numbers in a few pulls.
fn gain(speed: f32) -> f32 {
    1. + ((speed.abs() - 500.).max(0.) / 260.).powf(1.3).min(24.)
}
/// Turns it. True while it moves by the listener's hand.
fn wheel(ui: &mut Ui, b: Rect, w: Wheel, v: &mut f64, speed: &mut f32) -> bool {
    let id = ui.make_id((w.key, "wheel"));
    let r = ui.interact(id, b, Sense::Drag);
    let dt = ui.ctx.dt.clamp(0.001, 0.05);
    let before = *v;
    let mut moving = r.held;
    if r.hovered || r.held {
        ui.ctx.cursor = rust_glass::context::Cursor::Grab;
    }
    let part = (*v * w.keep).round() / w.keep;
    if r.held {
        let by = -ui.ctx.input.delta.x;
        let now = by / dt;
        let far = gain(now).min(w.most);
        *v += (by * far / w.apart) as f64;
        *speed += (now * far - *speed) * (dt * 22.).min(1.);
    } else if speed.abs() > 25. {
        // It runs on after being let go, slower and slower.
        *v += (*speed * dt / w.apart) as f64;
        *speed *= (-3.4 * dt).exp();
        moving = true;
    } else if *speed != 0. {
        // And rests on a mark, with the seconds it had.
        *speed = 0.;
        let whole = if w.whole && w.keep > 1. { v.round() } else { part };
        *v = whole;
        moving = true;
    }
    if r.hovered && ui.ctx.input.scroll != Vec2::ZERO {
        let turn = ui.ctx.input.scroll;
        let by = if turn.y.abs() > turn.x.abs() { -turn.y } else { turn.x };
        *v = v.round() + by.signum() as f64;
        ui.ctx.input.scroll = Vec2::ZERO;
        moving = true;
    }
    if *v < 0. || *v > w.max {
        *v = v.clamp(0., w.max);
        *speed = 0.;
    }
    if moving {
        ui.ctx.request_repaint();
    }
    let hold = ui.ctx.animate_bool(id.with("hold"), r.held, Tuning::SNAP).clamp(0., 1.);
    let mid = b.center().x;
    let half = b.width() * 0.5;
    let first = (*v - (half / w.apart) as f64).ceil().max(0.) as i64;
    let last = (*v + (half / w.apart) as f64).floor().min(w.max) as i64;
    let line = b.top() + b.height() * 0.42;
    for k in first..=last {
        let x = mid + ((k as f64 - *v) as f32) * w.apart;
        let far = ((x - mid) / half).abs();
        // It turns away at both ends, like the edge of a wheel.
        let seen = (1. - far * far).max(0.);
        let tall = k % w.major == 0;
        let near = (1. - (x - mid).abs() / (w.apart * 1.6)).max(0.);
        let high = (if tall { 22. } else { 11. }) + 6. * near * (1. + hold * 0.6);
        let ink = Color::white(if tall { 0.75 } else { 0.32 } * seen).lerp(accent_color(), near);
        ui.painter().fill(Rect::from_center_size(vec2(x, line), vec2(if tall { 2.4 } else { 1.8 }, high * (0.7 + 0.3 * seen))), Corner::Capsule, ink);
        if tall {
            let name = (w.name)(k);
            let c = Rect::from_center_size(vec2(x, line + 24.), vec2(44., 14.));
            center(ui, c, &name, 11., Weight::Medium, WHITE.fade(0.7 * seen));
        }
    }
    let mut p = ui.painter();
    let needle = Rect::from_center_size(vec2(mid, line), vec2(3., 34. + 6. * hold));
    p.shadow(needle, Corner::Capsule, 9., accent_color().fade(0.5));
    p.fill(needle, Corner::Capsule, accent_color());
    moving || *v != before
}
/// What suits this song, worked out from it. The one picked.
fn ideas(ui: &mut Ui, now: Tune, all: &[Idea]) -> Option<Tune> {
    let mut picked = None;
    for (n, idea) in all.iter().enumerate() {
        let b = row(ui, 56.);
        let on = now == Tune { care: now.care, ..idea.tune };
        let (r, h) = hit(ui, ("idea", n), b, idea.name);
        let lit = ui.ctx.animate_bool(ui.make_id(("idea-on", n)), on, Tuning::SNAP).clamp(0., 1.);
        surface(ui, b, 18., h * 0.7);
        if lit > 0.01 {
            ui.painter().fill(b, 18., accent_color().fade(0.26 * lit));
            ui.painter().stroke(b, 18., 1.4, accent_color().fade(0.8 * lit));
        }
        let value = said(idea.tune);
        let w = ui.ctx.measure(&value, 14.5, Weight::Bold).x;
        text(ui, sub(b, b.width() - w - 15., 0., w + 4., 56.), &value, 14.5, Weight::Bold, accent_color());
        text(ui, sub(b, 15., 9., b.width() - w - 44., 21.), idea.name, 14., Weight::Semibold, text_color());
        text(ui, sub(b, 15., 30., b.width() - w - 44., 17.), &idea.why, 11.8, Weight::Regular, MUTED);
        if r.clicked() {
            // Once more takes it off.
            picked = Some(Tune { care: now.care, ..if on { Tune::default() } else { idea.tune } });
        }
    }
    picked
}

impl Desk {
    /// The speed and the tone are changed from the big view.
    pub fn open_tempo(&mut self, now: f64) {
        if !self.v.expanded {
            self.expand_player(now);
        }
        self.v.pane = Pane::Tempo;
    }
    /// How the song playing sounds.
    pub fn tune_now(&self) -> Tune {
        let own = self.audio.now_playing.as_ref().and_then(|t| self.extra.tunes.get(&t.uri));
        own.or(self.extra.tune_all.as_ref()).map(Kept::tune).unwrap_or_default()
    }
    fn put_tune(&mut self, t: Tune, now: f64) {
        let t = t.tidy();
        if self.v.tune_scope == 1 {
            self.extra.tune_all = (!t.plain()).then(|| Kept::new(t, None));
        } else if let Some(song) = self.audio.now_playing.clone() {
            // A song may be the exception to what all the others do.
            if t.plain() && self.extra.tune_all.is_none() {
                self.extra.tunes.remove(&song.uri);
            } else {
                self.extra.tunes.insert(song.uri.clone(), Kept::new(t, Some(song)));
            }
        }
        self.player.send(tunes(&self.extra));
        self.v.tune_dirty = Some(now);
    }
    /// Says over the player that this song doesn't go as it was recorded.
    pub fn tune_chip(&mut self, ui: &mut Ui, at: Vec2) {
        let t = self.tune_now();
        if t.plain() || self.audio.now_playing.is_none() {
            return;
        }
        let words = said(t);
        let w = ui.ctx.measure(&words, 11.5, Weight::Bold).x + 27.;
        let b = rect(at.x, at.y, w, 20.);
        let (r, h) = hit(ui, "tune-chip", b.expand(2.), "Velocidad y sonido de esta canción");
        ui.painter().fill(b, Corner::Capsule, accent_color().fade(0.88 + 0.12 * h));
        ui.painter().icon(vec2(b.left() + 11., b.center().y), 12., Icon::Gauge, INK);
        text(ui, sub(b, 20., 0., w - 24., 20.), &words, 11.5, Weight::Bold, INK);
        if r.clicked() {
            self.open_tempo(ui.ctx.time);
        }
    }
    pub fn tempo(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        ScrollArea::new().id("tempo").height(h).fade(6., 18.).show(ui, |ui| {
            ui.spacing = 8.;
            self.tempo_song(ui);
            self.tempo_list(ui);
            ui.space(20.);
        });
        // Written once the slider rests.
        if self.v.tune_dirty.is_some_and(|t| ui.ctx.time - t > 0.6) {
            self.v.tune_dirty = None;
            self.save();
        }
    }
    fn tempo_song(&mut self, ui: &mut Ui) {
        let song = self.audio.now_playing.clone();
        let own = song.as_ref().is_some_and(|t| self.extra.tunes.contains_key(&t.uri));
        if let Some(t) = &song {
            let a = row(ui, 66.);
            surface(ui, a, 20., 0.);
            self.cover(ui, sub(a, 9., 9., 48., 48.), &t.art, false, Icon::Music);
            let now = self.tune_now();
            let words = said(now);
            let chip = if now.plain() { 0. } else { ui.ctx.measure(&words, 12.5, Weight::Bold).x + 22. };
            text(ui, sub(a, 68., 11., a.width() - 84. - chip, 24.), &t.title, 15., Weight::Semibold, text_color());
            let line = match (self.bpm_of(t), own) {
                (Some(bpm), _) if now.speed != 1. => tf("De {from} a {to} BPM", &[("from", &format!("{bpm:.0}")), ("to", &format!("{:.0}", bpm * now.speed))]),
                (Some(bpm), _) => format!("{bpm:.0} BPM"),
                (_, true) => tr("Cambiada solo aquí").into(),
                _ => t.artist_names.clone(),
            };
            text(ui, sub(a, 68., 33., a.width() - 84. - chip, 20.), &line, 12.5, Weight::Regular, MUTED);
            if chip > 0. {
                let b = sub(a, a.width() - chip - 11., 21., chip, 24.);
                ui.painter().fill(b, Corner::Capsule, accent_color());
                center(ui, b, &words, 12.5, Weight::Bold, INK);
            }
        } else {
            para(ui, "Pon una canción para cambiarla solo a ella.");
        }
        if let Some(t) = song.as_ref().filter(|t| self.remote_target().is_none() && t.narration.is_none()) {
            self.part_row(ui, t);
        }
        if self.remote_target().is_some() {
            para(ui, "La música suena en otro aparato: esto solo cambia en este.");
        }
        if song.is_none() {
            self.v.tune_scope = 1;
        }
        let mut scope = self.v.tune_scope;
        let a = row(ui, 36.);
        ui.in_rect("tune-scope", a, |ui| ui.add(Segmented::new(&mut scope, &["Esta canción", "Toda la música"]).width(a.width())));
        if song.is_some() {
            self.v.tune_scope = scope;
        }
        let all = self.v.tune_scope == 1;
        let before = if all { self.extra.tune_all.as_ref().map(Kept::tune).unwrap_or_default() } else { self.tune_now() };
        let mut t = before;
        let long = song.as_ref().map_or(0, |t| t.duration_ms);
        let suited = song.as_ref().map_or_else(Vec::new, |s| suggest(&self.about_song(s)));
        let a = row(ui, 206.);
        surface(ui, a, 24., 0.);
        let small = if t.speed == 1. || long == 0 || all { String::new() } else { tf("dura {time}", &[("time", &format_ms((long as f32 / t.speed) as u64))]) };
        let turn = Knob { name: "Velocidad", range: (0.5, 2.), home: 1., mark: 0.01, say: |n| short(0.5 + n as f32 * 0.01, 1) };
        let mut run = [self.v.dial.speed[3], self.v.dial.speed[4]];
        knob(ui, sub(a, 0., 9., a.width(), 92.), turn, &mut t.speed, &mut run[0], &format!("x{}", short(before.speed, 2)), &small);
        let tone = match before.pitch {
            0. => tr("Original").to_owned(),
            v => format!("{}{}", if v > 0. { "+" } else { "−" }, short(v.abs(), 0)).replace('.', ","),
        };
        let turn = Knob { name: "Tono", range: (-12., 12.), home: 0., mark: 0.1, say: |n| format!("{}", n / 10 - 12) };
        knob(ui, sub(a, 0., 106., a.width(), 92.), turn, &mut t.pitch, &mut run[1], &tone, if before.pitch == 0. { "" } else { "semitonos" });
        (self.v.dial.speed[3], self.v.dial.speed[4]) = (run[0], run[1]);
        if !suited.is_empty() && !all {
            heading(ui, "Pensadas para esta canción");
            if let Some(made) = ideas(ui, t, &suited) {
                t = made;
            }
        }
        if fold(ui, "tune-more", "Sala, cuerpo y más", &mut self.v.tune_more_open) {
            slide(ui, "Sala", &mut t.space, 0.0..=1., |v| if v < 0.02 { tr("Sin eco").into() } else { format!("{:.0} %", v * 100.) });
            slide(ui, "Cuerpo", &mut t.body, 0.0..=1., |v| if v < 0.02 { tr("Normal").into() } else { format!("{:.0} %", v * 100.) });
            for x in [&mut t.space, &mut t.body] {
                *x = if *x < 0.02 { 0. } else { (*x * 100.).round() / 100. };
            }
            if switch(ui, "Cuidar el sonido al cambiarla", t.care) {
                t.care ^= true;
            }
            if switch(ui, "Como un disco: el tono sigue a la velocidad", t.vinyl) {
                t.vinyl ^= true;
            }
        }
        if !t.plain() || t.vinyl || !t.care {
            let a = row(ui, 38.);
            if pill(ui, "tune-back", a, "Volver a la original", Some(Icon::Repeat), false) {
                t = Tune::default();
            }
        }
        if t != before {
            self.put_tune(t, ui.ctx.time);
            ui.ctx.request_repaint_after(std::time::Duration::from_millis(700));
        }
    }
    /// A part of the song, round and round: to learn it, or because it's the best one.
    fn part_row(&mut self, ui: &mut Ui, t: &Track) {
        let now = self.audio.position_ms;
        let from = self.v.part_from.as_ref().filter(|p| p.0 == t.uri).map(|p| p.1);
        let part = self.audio.part;
        let a = row(ui, 24.);
        text(ui, sub(a, 3., 0., a.width() - 6., 22.), "Repetir un trozo", 13.5, Weight::Medium, muted_color());
        let a = row(ui, 38.);
        let w = (a.width() - 8.) / 2.;
        let start = part.map(|p| p.0).or(from);
        let first = start.map_or_else(|| tr("Empieza aquí").to_owned(), format_ms);
        if pill(ui, "part-from", sub(a, 0., 0., w, 36.), &first, Some(Icon::Repeat), start.is_some()) {
            // Pressed again, it begins again from here.
            self.v.part_from = Some((t.uri.clone(), now));
            if part.is_some() {
                self.player.send(PlayerCommand::Part(None));
            }
        }
        if part.is_some() {
            if pill(ui, "part-off", sub(a, w + 8., 0., w, 36.), "Dejar de repetir", Some(Icon::Close), false) {
                self.v.part_from = None;
                self.player.send(PlayerCommand::Part(None));
            }
        } else {
            let from = from.filter(|f| now >= f + 500);
            ui.add_enabled(from.is_some(), |ui| {
                if pill(ui, "part-to", sub(a, w + 8., 0., w, 36.), "Acaba aquí", None, from.is_some()) {
                    if let Some(from) = from {
                        self.player.send(PlayerCommand::Part(Some((from, now))));
                    }
                }
            });
        }
        ui.space(2.);
    }
    /// The songs that have their own way of sounding.
    fn tempo_list(&mut self, ui: &mut Ui) {
        if self.extra.tunes.is_empty() {
            return;
        }
        ui.space(6.);
        heading(ui, "Con su propio ritmo");
        let mut songs: Vec<(String, Kept)> = self.extra.tunes.iter().map(|(u, k)| (u.clone(), k.clone())).collect();
        let name = |k: &Kept| k.song.as_ref().map(|t| t.title.to_lowercase());
        // Those from before have no name until they're played again.
        songs.sort_by(|(u, a), (v, b)| (a.song.is_none(), name(a), u).cmp(&(b.song.is_none(), name(b), v)));
        for (uri, k) in songs {
            let a = row(ui, 52.);
            if !a.intersects(&ui.clip) {
                continue;
            }
            let title = k.song.as_ref().map_or("Canción de antes", |t| t.title.as_str());
            let (r, h) = hit(ui, ("tuned", &uri), a, title);
            surface(ui, a, 16., h * 0.6);
            let art = k.song.as_ref().map(|t| t.art.clone()).unwrap_or_default();
            self.cover(ui, sub(a, 7., 7., 38., 38.), &art, false, Icon::Music);
            let words = said(k.tune());
            let chip = ui.ctx.measure(&words, 11.5, Weight::Bold).x + 18.;
            let w = a.width() - 54. - chip - 50.;
            text(ui, sub(a, 54., 7., w, 21.), title, 13.5, Weight::Semibold, if self.current(&uri) { accent_color() } else { text_color() });
            text(ui, sub(a, 54., 26., w, 18.), k.song.as_ref().map_or("", |t| t.artist_names.as_str()), 12., Weight::Regular, MUTED);
            let b = sub(a, a.width() - chip - 42., 15., chip, 22.);
            ui.painter().fill(b, Corner::Capsule, accent_color().fade(0.22));
            center(ui, b, &words, 11.5, Weight::Bold, accent_color());
            if icon(ui, ("untune", &uri), sub(a, a.width() - 38., 9., 34., 34.), Icon::Close, "Volver a la original", false) {
                self.extra.tunes.remove(&uri);
                self.player.send(tunes(&self.extra));
                self.save();
            } else if let (true, Some(t)) = (r.clicked(), &k.song) {
                self.single(t);
            }
        }
    }
    /// What the suggestions go by.
    fn about_song<'a>(&self, t: &'a Track) -> About<'a> {
        let pace = match self.pages.get(&Route::Lyrics(t.uri.clone())).map(|p| p.as_ref()) {
            Some(Page::Lyrics(l)) if l.sync_type != "UNSYNCED" && l.lines.len() > 4 => {
                let words: usize = l.lines.iter().map(|l| l.words.split_whitespace().count()).sum();
                let sung = l.lines.last().map_or(0, |l| l.start_ms) - l.lines[0].start_ms.min(l.lines.last().map_or(0, |l| l.start_ms));
                (sung > 20_000).then(|| words as f32 * 1000. / sung as f32)
            }
            _ => None,
        };
        let artist = t.artist_names.split(',').next().unwrap_or("").trim();
        let same = |k: &&Kept| k.song.as_ref().is_some_and(|s| s.uri != t.uri && !artist.is_empty() && s.artist_names.starts_with(artist));
        let mut habits: Vec<(f32, f32)> = self.extra.tunes.values().filter(same).map(|k| (k.speed, k.pitch)).filter(|h| *h != (1., 0.)).collect();
        habits.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let known = self.sound_of(t);
        About { title: &t.title, bpm: known.bpm, key: known.key, loud: known.loud, pace, hour: home::hour(), habits }
    }
    pub fn sleep_pane(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        ScrollArea::new().id("sleep").height(h).show(ui, |ui| self.sleep_body(ui));
    }
    fn sleep_body(&mut self, ui: &mut Ui) {
        ui.spacing = 10.;
        let running = match &self.v.sleep {
            Some(SleepTimer::Time { until, .. }) => Some((0, until.saturating_duration_since(Instant::now()).as_secs_f64())),
            Some(SleepTimer::Songs { left, .. }) => Some((1, *left as f64)),
            None => None,
        };
        let a = row(ui, 36.);
        let mut kind = self.v.dial.kind;
        ui.in_rect("sleep-kind", a, |ui| ui.add(Segmented::new(&mut kind, &["Tiempo", "Canciones"]).width(a.width())));
        self.v.dial.kind = kind;
        let mut dial = std::mem::take(&mut self.v.dial);
        // While it counts, the ruler goes with it; dragging it changes what's left.
        if !dial.moving {
            match running {
                Some((0, left)) => dial.secs = left,
                Some((_, left)) => dial.songs = left,
                None => {}
            }
        }
        let was = dial.moving;
        dial.moving = false;
        let counting = running.is_some_and(|r| r.0 == kind);
        let a = row(ui, if kind == 0 { 262. } else { 190. });
        surface(ui, a, 26., 0.);
        if kind == 0 {
            let secs = dial.secs.round() as u64;
            center(ui, sub(a, 0., 18., a.width(), 58.), &clock(secs), 52., Weight::Bold, if counting { accent_color() } else { text_color() });
            let under = if secs == 0 { tr("Arrastra la regla").to_owned() } else { ends_at(secs).map_or_else(String::new, |t| tf("Se apaga a las {time}", &[("time", &t)])) };
            center(ui, sub(a, 0., 76., a.width(), 18.), &under, 12.5, Weight::Medium, MUTED);
            let mut minutes = dial.secs / 60.;
            let turn = Wheel { key: "minutes", apart: 11., major: 5, max: MOST_TIME / 60., keep: 60., whole: true, most: 25., name: |n| if n >= 60 && n % 60 == 0 { format!("{} h", n / 60) } else { n.to_string() } };
            let moved = wheel(ui, sub(a, 14., 102., a.width() - 28., 62.), turn, &mut minutes, &mut dial.speed[0]);
            if moved {
                dial.secs = minutes * 60.;
            }
            let turn = Wheel { key: "seconds", apart: 9., major: 5, max: MOST_TIME, keep: 1., whole: true, most: 25., name: |n| format!("{}", n % 60) };
            let moved_too = wheel(ui, sub(a, 14., 184., a.width() - 28., 56.), turn, &mut dial.secs, &mut dial.speed[1]);
            for (y, name) in [(165., "minutos"), (241., "segundos")] {
                center(ui, sub(a, 0., y, a.width(), 14.), name, 10.5, Weight::Medium, FAINT);
            }
            dial.moving = moved || moved_too;
        } else {
            let n = dial.songs.round() as usize;
            center(ui, sub(a, 0., 18., a.width(), 58.), &n.to_string(), 52., Weight::Bold, if counting { accent_color() } else { text_color() });
            let last = n.checked_sub(2).map(|i| self.audio.upcoming.get(i).map(|u| u.track.title.clone()));
            let under = match (n, last) {
                (0, _) => tr("Arrastra la regla").to_owned(),
                (1, _) => tr("Acaba esta y se apaga").to_owned(),
                (_, Some(Some(title))) => tf("La última será {title}", &[("title", &title)]),
                _ => tr("canciones, y se apaga").to_owned(),
            };
            center(ui, sub(a, 16., 76., a.width() - 32., 18.), &under, 12.5, Weight::Medium, MUTED);
            let turn = Wheel { key: "songs", apart: 13., major: 5, max: MOST_SONGS, keep: 1., whole: true, most: 25., name: |n| n.to_string() };
            dial.moving = wheel(ui, sub(a, 14., 106., a.width() - 28., 66.), turn, &mut dial.songs, &mut dial.speed[2]);
        }
        let (secs, songs) = (dial.secs.round() as u64, dial.songs.round() as u32);
        let (still, some) = (was && !dial.moving, if kind == 0 { secs > 0 } else { songs > 0 });
        self.v.dial = dial;
        if still && counting {
            // Let go: that's what's left from now on.
            match (some, kind) {
                (false, _) => self.clear_sleep(Some(&mut *ui.ctx)),
                (_, 0) => self.put_time(secs),
                _ => self.put_songs(songs),
            }
        }
        let a = row(ui, 44.);
        if counting {
            if pill(ui, "sleep-off", a, "Quitar el temporizador", Some(Icon::Close), false) {
                self.clear_sleep(Some(&mut *ui.ctx));
            }
            ui.ctx.request_repaint_after(Duration::from_millis(250));
        } else if ui.add_enabled(some, |ui| pill(ui, "sleep-on", a, "Empezar", Some(Icon::Moon), some)) && some {
            if kind == 0 {
                self.set_sleep_secs(ui.ctx, secs);
            } else {
                self.set_sleep_songs(ui.ctx, songs);
            }
        }
        if kind == 0 {
            let mut fade = FADES.iter().position(|f| *f == self.extra.sleep_fade.unwrap_or(30)).unwrap_or(2);
            let old = fade;
            pick(ui, "Bajar el volumen antes de apagarse", &mut fade, &["No", "15 s", "30 s", "1 min"]);
            if fade != old {
                self.extra.sleep_fade = Some(FADES[fade]);
                self.save();
            }
        }
    }
    /// What's left of the timer, next to what it's about. Says how wide it is.
    pub fn sleep_chip(&mut self, ui: &mut Ui, at: Vec2) -> f32 {
        let Some(left) = self.sleep_status() else { return 0. };
        let w = ui.ctx.measure(&left, 11.5, Weight::Bold).x + 27.;
        let b = rect(at.x, at.y, w, 20.);
        let (r, h) = hit(ui, "sleep-chip", b.expand(2.), "Temporizador");
        ui.painter().fill(b, Corner::Capsule, Color::white(0.12 + 0.08 * h));
        ui.painter().icon(vec2(b.left() + 11., b.center().y), 11., Icon::Moon, accent_color());
        text(ui, sub(b, 20., 0., w - 24., 20.), &left, 11.5, Weight::Bold, WHITE);
        if r.clicked() {
            self.v.pane = if self.v.pane == Pane::Sleep { Pane::None } else { Pane::Sleep };
        }
        ui.ctx.request_repaint_after(Duration::from_millis(500));
        w
    }
    pub fn sleep_status(&self) -> Option<String> {
        match self.v.sleep.as_ref()? {
            SleepTimer::Time { until, .. } => Some(clock(until.saturating_duration_since(Instant::now()).as_secs().max(1))),
            SleepTimer::Songs { left: 1, .. } => Some(tr("Acaba esta").into()),
            SleepTimer::Songs { left, .. } => Some(tf("{count} canciones", &[("count", &left.to_string())])),
        }
    }
    fn set_sleep(&mut self, timer: Option<SleepTimer>) {
        let local = self.remote_target().is_none();
        let songs = match &timer {
            Some(SleepTimer::Songs { left, .. }) if local => Some(*left),
            _ => None,
        };
        self.player.send(PlayerCommand::StopAfter(songs));
        if std::mem::take(&mut self.v.sleep_fading) {
            self.player.send(PlayerCommand::FadeOut(None));
        }
        self.v.sleep = timer;
    }
    fn put_time(&mut self, long: u64) {
        self.set_sleep(Some(SleepTimer::Time { until: Instant::now() + Duration::from_secs(long), long }));
    }
    fn put_songs(&mut self, left: u32) {
        if let Some(uri) = self.audio.now_playing.as_ref().map(|t| t.uri.clone()) {
            self.set_sleep(Some(SleepTimer::Songs { left, uri }));
        }
    }
    pub fn set_sleep_secs(&mut self, ctx: &mut Context, long: u64) {
        self.put_time(long);
        self.v.dial.kind = 0;
        ctx.toast(Some(Icon::Moon), &tf("La música se apagará en {time}", &[("time", &clock(long))]));
        ctx.request_repaint();
    }
    pub fn set_sleep_songs(&mut self, ctx: &mut Context, left: u32) {
        if self.audio.now_playing.is_none() {
            ctx.toast(Some(Icon::Info), tr("Nothing is playing."));
            return;
        }
        self.put_songs(left);
        self.v.dial.kind = 1;
        let said = if left == 1 { tr("La música se apagará cuando acabe esta canción").into() } else { tf("La música se apagará en {left} canciones", &[("left", &left.to_string())]) };
        ctx.toast(Some(Icon::Moon), &said);
        ctx.request_repaint();
    }
    pub fn clear_sleep(&mut self, ctx: Option<&mut Context>) {
        self.set_sleep(None);
        if let Some(c) = ctx {
            c.toast(Some(Icon::Clock), tr("Sleep timer turned off"));
            c.request_repaint();
        }
    }
    pub fn sleep_poll(&mut self, ctx: Option<&mut Context>) {
        let Some(timer) = self.v.sleep.clone() else {
            return;
        };
        let local = self.remote_target().is_none();
        let mut ended = false;
        match timer {
            SleepTimer::Time { until, long } => {
                let left = until.saturating_duration_since(Instant::now());
                // A short one keeps some music at full volume.
                let fade = Duration::from_secs((self.extra.sleep_fade.unwrap_or(30) as u64).min(long / 2));
                if left.is_zero() {
                    if self.audio.is_on() {
                        self.pause_active();
                    }
                    ended = true;
                } else if local && left <= fade && !self.v.sleep_fading && self.audio.is_playing() {
                    self.v.sleep_fading = true;
                    self.player.send(PlayerCommand::FadeOut(Some(left)));
                }
            }
            SleepTimer::Songs { left, uri } => {
                let now = self.audio.now_playing.as_ref().map(|t| t.uri.clone());
                if local {
                    // The player counts them, and stops at the very end of the last.
                    match self.audio.stop_after {
                        Some(n) => self.v.sleep = Some(SleepTimer::Songs { left: n, uri }),
                        None => ended = !self.audio.playing && !self.audio.paused && !self.audio.audio_loading,
                    }
                } else if now.is_none() {
                    ended = true;
                } else if now.as_ref() != Some(&uri) {
                    self.v.sleep = Some(SleepTimer::Songs { left: left.max(2) - 1, uri: now.unwrap() });
                } else if left == 1 && self.audio.is_playing() && self.audio.duration_ms > 0 && self.audio.position_ms + 900 >= self.audio.duration_ms {
                    self.pause_active();
                    ended = true;
                }
            }
        }
        if ended {
            // The fade is undone when the music is played again.
            self.v.sleep = None;
            self.v.sleep_fading = false;
            if let Some(c) = ctx {
                c.toast(Some(Icon::Moon), tr("Sleep timer ended"));
                c.request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tunes_from_before_are_still_read() {
        let old: HashMap<String, Kept> = serde_json::from_str(r#"{"a":[1.15,-2.0,true]}"#).unwrap();
        assert_eq!(old["a"].tune(), Tune { speed: 1.15, pitch: -2., vinyl: true, ..Default::default() });
        let song = Track { title: "X".into(), ..Default::default() };
        let new = Kept::new(Tune { speed: 1.25, space: 0.4, care: false, ..Default::default() }, Some(song));
        let back: Kept = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back.tune(), new.tune());
        assert_eq!(back.song.unwrap().title, "X");
    }
    #[test]
    fn the_ruler_reaches_far_and_stops_exactly() {
        assert_eq!((clock(17 * 60 + 23), clock(3725)), ("17:23".into(), "1:02:05".into()));
        assert_eq!(gain(120.), 1.);
        // A quick pull goes several times further than a slow one.
        assert!(gain(2_000.) > 8. && gain(90_000.) <= 25.);
    }
    #[test]
    fn each_song_gets_its_own_suggestions() {
        let names = |a: About| suggest(&a).iter().map(|i| i.name).collect::<Vec<_>>();
        let find = |a: About, name: &str| suggest(&a).into_iter().find(|i| i.name == name).map(|i| i.tune);
        // To the pulse of dance, and exactly there.
        let t = find(About { title: "X", bpm: Some(122.), ..Default::default() }, "Con más empuje").unwrap();
        assert!((122. * t.speed - 128.).abs() < 0.2, "{}", t.speed);
        assert_ne!(find(About { bpm: Some(99.), ..Default::default() }, "Con más empuje").unwrap().speed, t.speed);
        // A tape lowered by a whole semitone is still in tune with others.
        let t = find(About { bpm: Some(120.), hour: Some(23), ..Default::default() }, "Más calma").unwrap();
        assert!((12. * t.speed.log2() + 1.).abs() < 0.01 && t.vinyl);
        assert_eq!(names(About { hour: Some(23), ..Default::default() })[0], "Más calma");
        assert_eq!(names(About { title: "Rap God", pace: Some(3.4), hour: Some(12), ..Default::default() })[0], "Para cantarla");
        let t = suggest(&About { habits: vec![(0.96, -1.), (0.98, -0.5)], ..Default::default() });
        assert_eq!((t[0].name, t[0].tune.speed, t[0].tune.pitch), ("A tu manera", 0.97, -0.75));
        for bpm in 50..210 {
            let all = suggest(&About { bpm: Some(bpm as f32), key: Some((1, false)), ..Default::default() });
            assert_eq!(all.len(), 3);
            assert!(all.iter().all(|i| (0.7..=1.13).contains(&i.tune.speed) && i.tune.tidy() == i.tune), "{bpm}");
        }
    }
    #[test]
    fn it_says_what_changed() {
        assert_eq!(said(Tune { speed: 1.15, ..Default::default() }), "x1.15");
        assert_eq!(said(Tune { speed: 0.9, pitch: -2., ..Default::default() }), "x0.90 -2 st");
        assert_eq!(said(Tune { space: 0.4, ..Default::default() }), "Effect");
        assert_eq!(said(Tune { speed: 0.944, pitch: -0.32, ..Default::default() }), "x0.944 -0.32 st");
    }
}
