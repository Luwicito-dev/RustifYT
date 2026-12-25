//! The drawer and the stage share the playback timeline and highlight settings.
use super::*;
use playback::active_line;
use rust_glass::widgets::scroll::{scroll_to, set_scroll_offset};
use std::rc::Rc;

fn interval(l: &lyrics::Lyrics, n: usize, duration: u64) -> u64 {
    let x = &l.lines[n];
    let next = l.lines.get(n + 1).map(|p| p.start_ms).unwrap_or(duration);
    x.end_ms
        .filter(|ms| *ms > x.start_ms)
        .unwrap_or(next)
        .min(next)
        .saturating_sub(x.start_ms)
        .max(1)
}
/// How long a word takes to sing, next to the others: its syllables, roughly.
fn weight(word: &str) -> f32 {
    let vowel = |c: char| "aeiouyáéíóúàèìòùäëïöüâêîôûãõаеёиоуыэюя".contains(c.to_lowercase().next().unwrap_or(c));
    let mut before = false;
    let mut n = 0;
    for c in word.chars() {
        let v = vowel(c);
        n += usize::from(v && !before);
        before = v;
    }
    // Writing without vowels of its own, like Chinese or Japanese: each sign is a beat.
    if n == 0 {
        n = word.chars().filter(|c| c.is_alphanumeric()).count().min(6);
    }
    let pause = if word.ends_with([',', '.', ';', '!', '?', '…']) { 0.6 } else { 0. };
    n.max(1) as f32 + 0.35 + pause
}
/// The line with a time for each word. Where the lyrics don't bring one, it is worked
/// out from how long each word takes to say.
fn timed(line: &lyrics::LyricLine, length: u64) -> std::borrow::Cow<'_, lyrics::LyricLine> {
    use std::borrow::Cow;
    if !line.syllables.is_empty() {
        return Cow::Borrowed(line);
    }
    let (starts, weights) = beats(&line.words);
    if starts.is_empty() {
        return Cow::Borrowed(line);
    }
    let all: f32 = weights.iter().sum();
    // A long gap after the words is the music going on, not a slow singer.
    let sung = (length as f32 * 0.94).min(all * BEAT);
    let mut before = 0.;
    let syllables = starts
        .iter()
        .zip(&weights)
        .map(|(&start, w)| {
            let from = line.start_ms + (before / all * sung) as u64;
            before += w;
            lyrics::Syllable { start, start_ms: from, end_ms: Some(line.start_ms + (before / all * sung) as u64) }
        })
        .collect();
    Cow::Owned(lyrics::LyricLine { syllables, ..line.clone() })
}
/// What a syllable takes, in milliseconds, in a song without hurry.
const BEAT: f32 = 430.;
/// About how long some words take to sing.
pub fn spoken(words: &str) -> u64 {
    (beats(words).1.iter().sum::<f32>() * BEAT) as u64
}
/// Where each word begins, and how long it is next to the others.
fn beats(words: &str) -> (Vec<usize>, Vec<f32>) {
    let mut starts: Vec<usize> = Vec::new();
    let mut space = true;
    for (i, c) in words.char_indices() {
        let wide = ('\u{3040}'..='\u{9fff}').contains(&c);
        if !c.is_whitespace() && (space || wide) {
            starts.push(i);
        }
        space = c.is_whitespace() || wide;
    }
    let weights = starts
        .iter()
        .enumerate()
        .map(|(i, &at)| weight(words[at..starts.get(i + 1).copied().unwrap_or(words.len())].trim()))
        .collect();
    (starts, weights)
}

/// How the translation of the line being sung stands out: `Extras::said_look`.
pub const SAID: [&str; 3] = ["Suave", "Color", "Cristal"];

/// Three dots while nobody sings, which fill up until the voice comes back. `x` is their left.
fn dots(ui: &mut Ui, x: f32, y: f32, size: f32, part: f32, lit: f32, ink: Color) {
    let time = ui.ctx.time as f32;
    let still = ui.ctx.theme.reduce_motion;
    let mut p = ui.painter();
    for k in 0..3 {
        let full = (part * 3. - k as f32).clamp(0., 1.) * lit;
        let sway = if still { 0. } else { (time * 2.6 - k as f32 * 0.7).sin() * 0.07 * lit };
        let r = size * (0.13 + 0.05 * lit + 0.03 * full) * (1. + sway);
        let c = vec2(x + size * (0.2 + 0.56 * k as f32), y);
        if full > 0. {
            p.shadow(Rect::from_center_size(c, Vec2::splat(r * 2.)), Corner::Capsule, size * 0.34, ink.fade(0.4 * full));
        }
        p.fill(Rect::from_center_size(c, Vec2::splat(r * 2.)), Corner::Capsule, WHITE.fade(0.18 + 0.12 * lit).lerp(ink, full));
    }
}
/// What the three of them take.
const DOTS: f32 = 1.52;

/// The word being sung: where it starts and ends in the line, and how much of it is sung.
fn singing(line: &lyrics::LyricLine, now: u64, length: u64) -> Option<(usize, usize, f32)> {
    let cues = &line.syllables;
    let n = cues.partition_point(|c| c.start_ms <= now).checked_sub(1)?;
    let cue = &cues[n];
    let limit = cues.get(n + 1).map_or(line.start_ms + length, |s| s.start_ms);
    let until = cue.end_ms.unwrap_or(limit).min(limit).max(cue.start_ms + 1);
    let next = cues.get(n + 1).map_or(line.words.len(), |s| s.start);
    let word = line.words.get(cue.start..next)?.trim_end();
    let part = (now - cue.start_ms) as f32 / (until - cue.start_ms) as f32;
    (!word.is_empty()).then(|| (cue.start, cue.start + word.len(), part.clamp(0., 1.)))
}

/// How the word being sung stands out: `Extras::word_mark`.
pub const MARKS: [&str; 4] = ["Luz", "Caja", "Raya", "Nada"];

/// What marks the word being sung. It slides from one to the next.
#[allow(clippy::too_many_arguments)]
fn spot(ui: &mut Ui, id: Id, mark: usize, layout: &rust_glass::text::TextLayout, at: Vec2, scale: f32, about: Vec2, word: (usize, usize, f32), ink: Color) {
    let (from, to, part) = word;
    let (x0, top, h) = layout.caret(from);
    let (x1, top1, _) = layout.caret(to);
    if (top - top1).abs() > 1. || x1 <= x0 {
        return;
    }
    let goal = about + (at + vec2((x0 + x1) * 0.5, top + h * 0.5) - about) * scale;
    // On another line of the verse it's lit there, instead of crossing over the words.
    let id = id.with(top.to_bits());
    let c = ui.ctx.animate_vec2(id.with("spot"), goal, Tuning::new(0.24, 0.9)).value();
    let w = ui.ctx.animate(id.with("spot-wide"), (x1 - x0) * scale, Tuning::new(0.24, 0.94));
    let mut p = ui.painter();
    match mark {
        0 => {
            // Comes up and goes with the word.
            let k = (part * 6.).min((1. - part) * 3.).clamp(0.35, 1.);
            let b = Rect::from_center_size(c, vec2(w + h * 0.1, h * scale * 0.5));
            p.shadow(b, Corner::Capsule, h * 0.42, ink.fade(0.3 * k));
        }
        1 => {
            let b = Rect::from_center_size(c, vec2(w + h * 0.36, h * scale * 0.96));
            p.fill(b, Corner::Radius(h * 0.34), ink.fade(0.17));
        }
        _ => {
            let b = rect(c.x - w * 0.5, c.y + h * scale * 0.44, w, (h * 0.07).max(2.5));
            p.fill(b, Corner::Capsule, ink.fade(0.2));
            p.fill(rect(b.left(), b.top(), b.width() * part, b.height()), Corner::Capsule, ink.fade(0.95));
        }
    }
}

/// Where the singing is: the word at those bytes, up to the next one, and how much of it.
fn edge(line: &lyrics::LyricLine, now: u64, length: u64) -> ((usize, usize), f32) {
    let cues = &line.syllables;
    let Some(n) = cues.partition_point(|c| c.start_ms <= now).checked_sub(1) else {
        // Before its first word, or a line without any.
        return match cues.first() {
            Some(c) => ((c.start, c.start), 0.),
            None => ((0, line.words.len()), (now.saturating_sub(line.start_ms) as f32 / length.min(6000) as f32).min(1.)),
        };
    };
    let cue = &cues[n];
    let limit = cues.get(n + 1).map_or(line.start_ms + length, |s| s.start_ms);
    let until = cue.end_ms.unwrap_or(limit).min(limit).clamp(cue.start_ms + 1, cue.start_ms + 6000);
    let next = cues.get(n + 1).map_or(line.words.len(), |s| s.start);
    ((cue.start, next), ((now - cue.start_ms) as f32 / (until - cue.start_ms) as f32).clamp(0., 1.))
}

/// The width that leaves the rows of a verse about as long as each other, instead of a word
/// alone in the last one.
fn even(ui: &mut Ui, words: &str, style: &TextStyle, wrap: f32) -> f32 {
    let full = ui.layout_text(words, style).size;
    if full.y < style.size * 1.9 {
        return wrap;
    }
    // Never so narrow that a word has to be cut.
    let longest = words.split_whitespace().max_by_key(|w| w.chars().count()).unwrap_or_default();
    let mut low = ui.layout_text(longest, style).size.x.max(full.x * 0.5) + 2.;
    let mut high = wrap.min(full.x + 2.);
    for _ in 0..6 {
        if high - low < style.size * 0.3 {
            break;
        }
        let mid = (low + high) * 0.5;
        if ui.layout_text(words, &style.clone().wrap(mid)).size.y <= full.y + 0.5 { high = mid } else { low = mid }
    }
    high.ceil() + 1.
}
/// How lyrics follow one another: `Extras::lyric_flow`.
pub const FLOWS: [&str; 2] = ["Cascada", "Suave"];

/// How lyrics look, in the order they're offered.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Classic,
    /// The words sung take the color, like a karaoke.
    Karaoke,
    /// Everything but the line being sung is out of focus.
    Blur,
    /// One line at a time.
    Focus,
    /// Plain text to read along.
    Page,
    /// One line at a time, whose words come up as they are sung.
    Rise,
    /// The line being sung glows.
    Neon,
    /// The line being sung is under glass.
    Glass,
}
impl Style {
    pub const NAMES: [&str; 8] = ["Clásica", "Karaoke", "Desenfoque", "Una línea", "Lectura", "Aparece", "Neón", "Cristal"];
    pub fn of(i: usize) -> Self {
        [Self::Classic, Self::Karaoke, Self::Blur, Self::Focus, Self::Page, Self::Rise, Self::Neon, Self::Glass][i.min(7)]
    }
    /// Shows a single line, big.
    fn alone(self) -> bool {
        matches!(self, Self::Focus | Self::Rise)
    }
}

/// Place the original reading engine's byte spans above the corresponding glyphs.
fn show_ruby(ui: &mut Ui, main: &rust_glass::text::TextLayout, reading: &rustify_core::readings::LineReading, at: Vec2, size: f32, color: Color, scale: f32, origin: Vec2) {
    let small = TextStyle::new(size * 0.42).weight(Weight::Bold);
    for ruby in &reading.ruby {
        let Some((a, b)) = main.span(ruby.start, ruby.end) else { continue };
        let layout = ui.layout_text(&ruby.text, &small);
        let (_, top, height) = main.caret(ruby.start);
        let point = at + vec2((a + b - layout.size.x) * 0.5, top + height * 0.5 - size * 0.46 - layout.size.y);
        ui.painter().text_scaled(point, &layout, color, scale, origin);
    }
}

impl Desk {
    /// How early the lyrics of a song go: what's set for all, and for it.
    pub fn lyric_shift(&self, uri: &str) -> i64 {
        self.extra.offset as i64 + self.extra.lyric_shifts.get(uri).copied().unwrap_or(0) as i64
    }
    fn lyric_ink(&self, song: &Track) -> Color {
        match self.extra.lyric_color {
            1 => self.art.color(&song.art).or(song.color).map_or(WHITE, look::light),
            3 => look::readable(self.extra.lyric_own.unwrap_or(0xffd76b)),
            2 => accent_color(),
            _ => Color::WHITE,
        }
    }
    /// One line at a time, with the next one waiting under it.
    fn verse_focus(&mut self, ui: &mut Ui, b: Rect, l: &lyrics::Lyrics, words: &[&str], said: Option<&[String]>, read: Option<&[String]>, ruby: Option<&[rustify_core::readings::LineReading]>, song: &Track, now: u64, size: f32) {
        let n = active_line(l, now);
        let next = n.map_or(0, |n| n + 1);
        let id = ui.make_id("focus");
        let t = if self.extra.reduce {
            1.
        } else {
            let since = match ui.ctx.try_get::<(Option<usize>, f64)>(id) {
                Some((line, at)) if line == n => at,
                _ => {
                    let at = ui.ctx.time;
                    ui.ctx.set(id, (n, at));
                    at
                }
            };
            stage::phase(ui.ctx.time, since, 0.42)
        };
        if t < 1. {
            ui.ctx.request_repaint();
        }
        let ink = self.lyric_ink(song);
        let style = |k: f32| TextStyle::new(size * k).weight(Weight::Bold).verse().wrap(b.width() * 0.88).align(TextAlign::Center);
        let mid = b.center();
        let mut under = mid.y;
        if let Some(n) = n {
            let empty = words[n].trim().is_empty();
            let wrap = even(ui, words[n], &style(1.3), b.width() * 0.88);
            let reading = ruby.and_then(|r| r.get(n)).filter(|r| !r.ruby.is_empty());
            let layout = ui.layout_text(words[n], &style(1.3).wrap(wrap).leading(if reading.is_some() { 1.5 } else { 1. }));
            let at = vec2(mid.x - layout.size.x * 0.5, mid.y - layout.size.y * 0.5 + 26. * (1. - t));
            let length = interval(l, n, song.duration_ms);
            let whole = words[n] != l.lines[n].words;
            let line = if whole { lyrics::LyricLine { syllables: vec![], ..l.lines[n].clone() } } else { l.lines[n].clone() };
            let rise = Style::of(self.extra.lyric_style) == Style::Rise;
            let dim = ink.fade(if rise { 0. } else { 0.42 * t });
            let line = timed(&line, length);
            if self.extra.word_mark < 3 && !self.extra.reduce && !empty && t >= 1. {
                if let Some(word) = singing(&line, now, length) {
                    spot(ui, id.with(n), self.extra.word_mark, &layout, at, 1., mid, word, ink);
                }
            }
            if empty {
                let s = size * 1.3;
                let part = now.saturating_sub(line.start_ms) as f32 / length as f32;
                dots(ui, mid.x - s * DOTS * 0.5, mid.y, s, part.min(1.), t, ink);
            } else if self.extra.no_sweep || self.extra.reduce {
                ui.painter().text(at, &layout, ink.fade(t));
            } else {
                let (word, part) = edge(&line, now, length);
                ui.painter().text_sweep(at, &layout, [dim, ink.fade(t)], 1., mid, word, part, if rise { 0.16 } else { 0.07 });
            }
            if let Some(reading) = reading { show_ruby(ui, &layout, reading, at, size * 1.3, ink.fade(t), 1., mid); }
            under = at.y + layout.size.y;
            for (of, k, reading) in [(read, 0.5, true), (said, 0.66, false)] {
                let Some(s) = of.and_then(|s| s.get(n)).filter(|s| !s.is_empty()) else { continue };
                let layout = ui.layout_text(s, &TextStyle::new(size * k).weight(if reading { Weight::Medium } else { Weight::Semibold }).verse().wrap(b.width() * 0.88).align(TextAlign::Center));
                let at = vec2(mid.x - layout.size.x * 0.5, under + size * 0.3);
                self.below(ui, at, &layout, size, t, 1., reading, song);
                under = at.y + layout.size.y;
            }
            if self.audio.is_playing() {
                ui.ctx.request_repaint_after(Duration::from_millis(if self.eco() { 33 } else { 16 }));
            }
        }
        if let Some(w) = words.get(next).filter(|w| !w.trim().is_empty()) {
            let layout = ui.layout_text(w, &style(0.62));
            let y = under + size * 1.1;
            if y + layout.size.y < b.bottom() {
                ui.painter().text(vec2(mid.x - layout.size.x * 0.5, y), &layout, WHITE.fade(0.3 * t));
            }
        }
    }
    pub fn mini_lyric(&mut self, ui: &mut Ui, b: Rect, song: &Track, pos: u64) -> bool {
        let key = Route::Lyrics(song.uri.clone());
        self.ensure(&key);
        let Some(page) = self.pages.get(&key).cloned() else { return false };
        let Page::Lyrics(lyrics) = page.as_ref() else { return false };
        let now = pos.saturating_add_signed(self.lyric_shift(&song.uri));
        let Some(n) = active_line(lyrics, now) else { return false };
        let line = &lyrics.lines[n];
        if line.words.trim().is_empty() { return false; }
        let translation = match self.v.said.get(&song.uri) {
            Some(words::Said::Ready(s)) if self.extra.translate_only && !self.extra.translate_off => s.get(n).filter(|s| !s.is_empty()),
            _ => None,
        };
        let words = translation.map_or(line.words.as_str(), String::as_str);
        let style = TextStyle::new(13.).weight(Weight::Medium).verse();
        let layout = ui.layout_text(words, &style);
        if layout.size.x > b.width() || translation.is_some() || self.extra.no_sweep || self.extra.reduce || lyrics.sync_type == "UNSYNCED" {
            center(ui, b, words, 13., Weight::Medium, MUTED);
            return true;
        }
        let length = interval(lyrics, n, song.duration_ms);
        let line = timed(line, length);
        let (word, part) = edge(&line, now, length);
        let at = b.center() - layout.size * 0.5;
        let ink = self.lyric_ink(song);
        ui.painter().text_sweep(at, &layout, [MUTED, ink], 1., b.center(), word, part, 0.07);
        if self.audio.is_playing() { ui.ctx.request_repaint_after(Duration::from_millis(33)); }
        true
    }
    pub fn set_lyric_shift(&mut self, uri: &str, ms: i32) {
        let ms = ms.clamp(-30_000, 30_000);
        if ms == 0 {
            self.extra.lyric_shifts.remove(uri);
        } else {
            self.extra.lyric_shifts.insert(uri.to_owned(), ms);
        }
        self.save();
    }
    /// A line under the one sung: how it's read, or what it says. `lit` is how much it's the
    /// one being sung, and `seen` how much it shows otherwise.
    #[allow(clippy::too_many_arguments)]
    fn below(&self, ui: &mut Ui, at: Vec2, layout: &Rc<rust_glass::text::TextLayout>, size: f32, lit: f32, seen: f32, reading: bool, song: &Track) {
        let color = || self.art.color(&song.art).or(song.color).map_or_else(accent_color, look::light);
        let mut p = ui.painter();
        let ink = if reading {
            color().fade(0.3 + 0.55 * lit)
        } else {
            let plain = WHITE.fade(0.34 + 0.5 * lit);
            match self.extra.said_look {
                1 => plain.lerp(color(), lit),
                2 => {
                    let b = Rect::from_min_size(at, layout.size).expand2(vec2(size * 0.34, size * 0.13));
                    p.fill(b, Corner::Radius((b.height() * 0.5).min(size * 0.44)), WHITE.fade(0.12 * lit));
                    p.stroke(b, Corner::Radius((b.height() * 0.5).min(size * 0.44)), 1., WHITE.fade(0.2 * lit));
                    WHITE.fade(0.34 + 0.62 * lit)
                }
                _ => plain,
            }
        };
        p.text(at, layout, ink.fade(seen));
    }
    pub fn verse(&mut self, ui: &mut Ui, a: Rect, song: &Track, pos: u64, big: bool, old: bool) {
        let key = Route::Lyrics(song.uri.clone());
        if !old && youtube::is_track(&song.uri) {
            self.know(song);
            self.ensure(&key)
        }
        let page = self.pages.get(&key).cloned();
        let Some(Page::Lyrics(l)) = page.as_deref() else {
            if old {
                return;
            }
            if self.loading.contains_key(&key) {
                let big = if big { 1.7 } else { 1. };
                let w = a.width().min(1380.) * if big > 1. { 0.6 } else { 0.9 };
                let left = if big > 1. { a.center().x - w * 0.5 } else { a.left() + 6. };
                for (i, k) in [0.8, 0.55, 0.95, 0.4, 0.7, 0.86, 0.5].into_iter().enumerate() {
                    let y = a.top() + 30. + i as f32 * 46. * big;
                    if y < a.bottom() - 40. {
                        skeleton(ui, rect(left, y, w * k, 17. * big), 9. * big);
                    }
                }
                return;
            }
            center(ui, a, "No encontramos la letra", 21., Weight::Bold, WHITE);
            if youtube::is_track(&song.uri)
                && pill(
                    ui,
                    "retry",
                    Rect::from_center_size(a.center() + vec2(0., 54.), vec2(112., 36.)),
                    tr("Retry"),
                    Some(Icon::Repeat),
                    false,
                )
            {
                self.reload(key)
            }
            return;
        };
        if l.lines.is_empty() {
            center(ui, a, "Instrumental", 22., Weight::Bold, MUTED);
            return;
        }
        let shift = self.lyric_shift(&song.uri);
        let now = pos.saturating_add_signed(shift);
        let active = active_line(l, now);
        let width = a.width().min(1380.);
        let look = Style::of(self.extra.lyric_style);
        let answer = if old { self.v.said.get(&song.uri).cloned() } else { self.said(&song.uri) };
        let said = match &answer {
            Some(words::Said::Ready(s)) if !self.extra.translate_off && s.len() == l.lines.len() => Some(s.clone()),
            _ => None,
        };
        let only = self.extra.translate_only && said.is_some();
        let read = if old { self.v.read_as.get(&song.uri).cloned().flatten() } else { self.read_as(&song.uri) };
        let ruby = read.filter(|r| !self.extra.reading_off && !only && r.len() == l.lines.len());
        let read = ruby.as_ref().map(|r| Arc::new(r.iter().map(|r| r.roman.clone()).collect::<Vec<_>>()));
        let words: Vec<&str> = l
            .lines
            .iter()
            .enumerate()
            .map(|(i, line)| match &said {
                Some(s) if only && !s[i].is_empty() => s[i].as_str(),
                _ => line.words.as_str(),
            })
            .collect();
        let under = said.as_ref().filter(|_| !only);
        // The translation comes in parts, and each one moves the lines.
        let told = said.as_ref().map_or(0, |s| s.iter().filter(|s| !s.is_empty()).count());
        let ink = self.lyric_ink(song);
        let size = if big {
            (width * 0.045).clamp(29., 64.)
        } else {
            20.
        } * [0.85, 1., 1.16, 1.36][self.extra.lyric_size.min(3)]
            * match look {
                Style::Page => 0.72,
                // The translation needs its room.
                _ if big && (under.is_some() || read.is_some()) => 0.86,
                _ => 1.,
            };
        let align = self.extra.lyric_align.min(2);
        let wrap = width * if big { 0.83 } else { 0.90 };
        let style = TextStyle::new(size)
            .weight(Weight::Bold)
            .verse()
            .wrap(wrap)
            .align(if big {
                [TextAlign::Center, TextAlign::Left, TextAlign::Right][align]
            } else if l.is_rtl {
                TextAlign::Right
            } else {
                TextAlign::Left
            });
        let sources = self.extra.lyric_source;
        let b = rect(a.center().x - width * 0.5, a.top(), width, a.height() - if sources { 30. } else { 4. });
        let provider = l
            .provider_display_name
            .as_deref()
            .or(l.provider.as_deref())
            .unwrap_or("Lyrics");
        let state = match &answer {
            Some(words::Said::Working) => tr("· Traduciendo…"),
            Some(words::Said::Ready(_)) => tr("· Traducción automática"),
            Some(words::Said::Failed) => tr("· Sin traducción"),
            _ => "",
        };
        let provider = &format!("{provider} {state}");
        if look.alone() && l.sync_type != "UNSYNCED" {
            ui.in_rect(("verse-focus", &song.uri, big), b, |ui| {
                self.verse_focus(ui, b, l, &words, under.map(|s| s.as_slice()), read.as_ref().map(|s| s.as_slice()), ruby.as_ref().map(|r| r.as_slice()), song, now, size * if big { 1. } else { 1.15 });
            });
        }
        if sources {
            center(ui, rect(b.left(), b.bottom() + 4., width, 24.), provider, 12., Weight::Medium, MUTED);
        }
        if look.alone() && l.sync_type != "UNSYNCED" {
            return;
        }
        // Under each line, how it's read and what it says.
        let kinds = [
            (read.as_ref(), TextStyle { size: size * 0.5, weight: Weight::Medium, ..style.clone() }, size * 0.1, true),
            (under, TextStyle { size: size * 0.62, weight: Weight::Semibold, ..style.clone() }, size * if self.extra.said_look == 2 { 0.3 } else { 0.18 }, false),
        ];
        let layouts = |ui: &mut Ui, i: usize| -> Vec<(Rc<rust_glass::text::TextLayout>, f32, bool)> {
            kinds.iter().filter_map(|(of, style, gap, reading)| of.map(|s| s[i].as_str()).filter(|s| !s.is_empty()).map(|s| (ui.layout_text(s, style), *gap, *reading))).collect()
        };
        let line_style = |i: usize| style.leading(if ruby.as_ref().is_some_and(|r| !r[i].ruby.is_empty()) { 1.5 } else { 1. });
        ui.in_rect(("verse", &song.uri, big), b, |ui| {
            let id = ui.make_id(("metric", ui.ctx.text.generation, wrap.to_bits(), size.to_bits(), l.lines.len(), under.is_some(), only, told, (read.is_some(), self.extra.said_look == 2, self.extra.lyric_air)));
            let pad = size * [0.46, 0.78, 1.2][self.extra.lyric_air.unwrap_or(1).min(2)];
            // How tall each one is, and how wide it's let to be.
            let sizes: Rc<(Vec<f32>, Vec<f32>)> = ui.ctx.try_get(id).unwrap_or_else(|| {
                let v = Rc::new(
                    l.lines
                        .iter()
                        .enumerate()
                        .map(|(i, _)| {
                            let below: f32 = layouts(ui, i).iter().map(|(b, gap, _)| b.size.y + gap).sum();
                            let wide = even(ui, words[i], &style, wrap);
                            (ui.layout_text(words[i], &line_style(i).wrap(wide)).size.y.max(size) + below + pad, wide)
                        })
                        .unzip(),
                );
                ui.ctx.set(id, v.clone());
                v
            });
            let (heights, wide) = (&sizes.0, &sizes.1);
            // Where the line being sung stays.
            let anchor = b.height() * if self.extra.lyric_high { 0.33 } else { 0.5 };
            let lead = if l.sync_type == "UNSYNCED" {
                0.
            } else {
                (anchor - heights[0] * 0.5).max(0.)
            };
            let tail = if l.sync_type == "UNSYNCED" {
                0.
            } else {
                (b.height() - anchor - heights.last().unwrap() * 0.5).max(0.)
            };
            let manual = ui.make_id("manual");
            if ui.ctx.input.scroll.y != 0. && ui.ctx.input.pointer.is_some_and(|p| b.contains(p)) {
                ui.ctx.set(manual, ui.ctx.time + 3.)
            }
            let resume = ui.ctx.try_get::<f64>(manual).unwrap_or(0.);
            let n = active.unwrap_or(0);
            // Where it was left, unless it was measured otherwise or wasn't on screen: then it
            // goes straight to the line instead of travelling to it.
            let seen = ui.make_id("last");
            let left = ui.ctx.try_get::<(Id, usize, f64)>(seen);
            let last = left.filter(|(of, _, at)| *of == id && ui.ctx.time - at < 0.5).map(|(_, n, _)| n);
            let follow = !old
                && l.sync_type != "UNSYNCED"
                && ui.ctx.time >= resume
                && (last != Some(n) || resume > 0.);
            // The ones to come catch up one after another.
            let turned = {
                let key = ui.make_id("turned");
                match ui.ctx.try_get::<(usize, f64)>(key) {
                    Some((line, at)) if line == n => at,
                    before => {
                        // Jumping elsewhere isn't singing on.
                        let at = if before.is_some_and(|(line, _)| line + 1 == n) { ui.ctx.time } else { -9. };
                        ui.ctx.set(key, (n, at));
                        at
                    }
                }
            };
            let since = (ui.ctx.time - turned) as f32;
            let flows = self.extra.lyric_flow == 0 && !self.extra.reduce && !old && since < 1.;
            if flows {
                ui.ctx.request_repaint();
            }
            let fade = (b.height() * 0.22).min(size * 2.7);
            ScrollArea::new()
                .id("lines")
                .height(b.height())
                .fade(fade, fade)
                .show(ui, |ui| {
                    ui.spacing = 0.;
                    ui.space(lead);
                    for (i, line) in l.lines.iter().enumerate() {
                        let r = row(ui, heights[i]);
                        if !ui.clip.intersects(&r) {
                            continue;
                        }
                        let (pressed, h) = if old {
                            (false, 0.)
                        } else {
                            let (response, h) = hit(ui, i, r, &line.words);
                            // This is the one that sounds now: the lyrics of this song go with it.
                            if response.secondary_clicked && l.sync_type != "UNSYNCED" {
                                self.set_lyric_shift(&song.uri, (line.start_ms as i64 - pos as i64 - self.extra.offset as i64) as i32);
                                ui.ctx.toast(Some(Icon::Check), "La letra va con esta línea");
                                ui.ctx.set(manual, 0.01f64)
                            }
                            (response.clicked(), h)
                        };
                        let late = i.saturating_sub(n).min(6) as f32;
                        let r = if flows && late > 0. {
                            let u = (since / (0.5 + 0.07 * late)).min(1.);
                            r.translate(vec2(0., (u * std::f32::consts::PI).sin() * late * size * 0.11))
                        } else {
                            r
                        };
                        if pressed && l.sync_type != "UNSYNCED" {
                            self.seek_active(
                                line.start_ms
                                    .saturating_add_signed(-shift),
                            );
                            ui.ctx.set(manual, 0.01f64)
                        }
                        let on = active == Some(i);
                        let lit = ui
                            .ctx
                            .animate_bool(id.with(("focus", i)), on, Tuning::new(0.42, 0.86))
                            .clamp(0., 1.);
                        let distance = ((r.center().y - b.top() - anchor) / b.height()).abs();
                        let layout = ui.layout_text(words[i], &line_style(i).wrap(wide[i]));
                        let below = layouts(ui, i);
                        let extra: f32 = below.iter().map(|(b, gap, _)| b.size.y + gap).sum();
                        let origin = vec2(
                            if big {
                                [b.center().x, b.left() + width * 0.07, b.right() - width * 0.07][align]
                            } else if l.is_rtl {
                                b.right() - 8.
                            } else {
                                b.left() + 6.
                            },
                            r.center().y,
                        );
                        let x = if big {
                            origin.x - layout.size.x * [0.5, 0., 1.][align]
                        } else if l.is_rtl {
                            origin.x - layout.size.x
                        } else {
                            origin.x
                        };
                        if words[i].trim().is_empty() {
                            if l.sync_type == "UNSYNCED" {
                                continue;
                            }
                            let w = size * DOTS;
                            let x = if big { origin.x - w * [0.5, 0., 1.][align] } else if l.is_rtl { origin.x - w } else { origin.x };
                            let part = if on { now.saturating_sub(line.start_ms) as f32 / interval(l, i, song.duration_ms) as f32 } else { 0. };
                            dots(ui, x, r.center().y, size, part.min(1.), lit, ink);
                            if on && !old && self.audio.is_playing() {
                                ui.ctx.request_repaint_after(Duration::from_millis(if self.eco() { 33 } else { 16 }));
                            }
                            continue;
                        }
                        let at = vec2(x, r.center().y - (layout.size.y + extra) * 0.5);
                        let scale = if self.extra.reduce || look == Style::Page {
                            1.
                        } else {
                            1. + lit * if big { 0.12 } else { 0.065 }
                        };
                        if look == Style::Glass && lit > 0.01 {
                            // Their boxes are as wide as they're let to be, not as the words.
                            let one = ui.ctx.measure(words[i], size, Weight::Bold).x.min(layout.size.x) * scale;
                            let wide = kinds.iter().filter_map(|(of, s, ..)| of.map(|o| (o[i].as_str(), s))).map(|(t, s)| ui.ctx.measure(t, s.size, s.weight).x).fold(one, f32::max).min(b.width() * 0.94);
                            let tall = layout.size.y * scale + extra;
                            let left = if big { origin.x - wide * [0.5, 0., 1.][align] } else if l.is_rtl { origin.x - wide } else { origin.x };
                            let g = rect(left, r.center().y - tall * 0.5, wide, tall).expand2(vec2(size * 0.5, size * 0.26)).intersect(rect(b.left(), r.top() - pad, b.width(), r.height() + pad * 2.));
                            let round = Corner::Radius((g.height() * 0.5).min(size * 0.72));
                            let tone = self.art.color(&song.art).or(song.color).map_or(WHITE, look::light);
                            let mut p = ui.painter();
                            p.shadow(g, round, size * 0.7, Color::hex(0).fade(0.22 * lit));
                            p.gradient(g, round, WHITE.lerp(tone, 0.3).fade(0.2 * lit), WHITE.lerp(tone, 0.6).fade(0.07 * lit), vec2(0.35, 1.));
                            p.stroke(g, round, 1.2, WHITE.fade(0.3 * lit));
                        }
                        let sweep = on && !self.extra.no_sweep && !self.extra.reduce && look != Style::Page;
                        let shade = if l.sync_type == "UNSYNCED" {
                            WHITE
                        } else if look == Style::Page {
                            WHITE.fade(0.66).lerp(ink, lit)
                        } else if look == Style::Karaoke {
                            // What was sung stays colored; what's to come waits in white.
                            let past = active.is_some_and(|n| i < n);
                            if past { ink.fade(0.42) } else { WHITE.fade(0.4).lerp(WHITE, h * 0.4 + lit * 0.18) }
                        } else {
                            let dim = (0.43 - distance * 0.78).clamp(0.16, 0.43);
                            let tint = song
                                .color
                                .map(Color::hex)
                                .unwrap_or(accent_color())
                                .lerp(WHITE, 0.80);
                            tint.fade(dim).lerp(WHITE, h * 0.24)
                        };
                        if sweep {
                            let length = interval(l, i, song.duration_ms);
                            // A translated line has its own words: it fills as a whole.
                            let whole;
                            let line = if words[i] == line.words {
                                line
                            } else {
                                whole = lyrics::LyricLine { syllables: vec![], ..line.clone() };
                                &whole
                            };
                            let line = timed(line, length);
                            if look == Style::Neon && !self.eco() {
                                // The light is the same words out of focus, under the sharp ones.
                                let glow = self.art.color(&song.art).or(song.color).map_or(accent_color(), Color::hex).lerp(ink, 0.3);
                                let area = r.expand2(vec2(size, 0.));
                                ui.painter().text_scaled(at, &layout, glow.fade(lit), scale, origin);
                                ui.painter().blur(area, size * 0.4, size * 0.24 * lit);
                                ui.painter().text_scaled(at, &layout, glow.fade(0.7 * lit), scale, origin);
                                ui.painter().blur(area, size * 0.4, size * 0.09 * lit);
                            } else if self.extra.word_mark < 3 && look != Style::Rise {
                                if let Some(word) = singing(&line, now, length) {
                                    let key = id.with(("word", i));
                                    spot(ui, key, self.extra.word_mark, &layout, at, scale, origin, word, ink);
                                }
                            }
                            let (word, part) = edge(&line, now, length);
                            ui.painter().text_sweep(at, &layout, [shade, ink], scale, origin, word, part, 0.055);
                            if !old
                                && self.audio.is_playing()
                                && now.saturating_sub(line.start_ms) < length
                            {
                                ui.ctx.request_repaint_after(Duration::from_millis(
                                    if self.eco() { 33 } else { 16 },
                                ))
                            }
                        } else {
                            let color = shade.lerp(if lit > 0.01 { ink } else { WHITE }, lit.max(h * 0.50));
                            ui.painter().text_scaled(at, &layout, color, scale, origin);
                        }
                        if let Some(reading) = ruby.as_ref().map(|r| &r[i]) {
                            show_ruby(ui, &layout, reading, at, size, shade.lerp(ink, lit), scale, origin);
                        }
                        let mut y = at.y + layout.size.y + lit * size * 0.05;
                        // Away from the middle they go out as the lines do.
                        let seen = if l.sync_type == "UNSYNCED" { 1. } else { (1.15 - distance * 1.5).clamp(0.45, 1.).max(lit).max(h) };
                        for (below, gap, reading) in &below {
                            let x = if big {
                                origin.x - below.size.x * [0.5, 0., 1.][align]
                            } else if l.is_rtl {
                                origin.x - below.size.x
                            } else {
                                origin.x
                            };
                            self.below(ui, vec2(x, y + gap), below, size, lit, seen, *reading, song);
                            y += gap + below.size.y;
                        }
                        if look == Style::Blur && l.sync_type != "UNSYNCED" && !self.extra.reduce && !self.eco() {
                            let free = ui.ctx.time < resume;
                            let away = active.map_or(1, |n| n.abs_diff(i)).min(4) as f32;
                            let soft = ui.ctx.animate(id.with(("soft", i)), if free || h > 0.5 { 0. } else { away }, Tuning::SMOOTH);
                            if soft > 0.05 {
                                ui.painter().blur(r.expand2(vec2(0., -pad * 0.2)), 0., soft * size * 0.055);
                            }
                        }
                    }
                    ui.space(tail);
                });
            if follow {
                let y = (lead + heights[..n].iter().sum::<f32>() + heights[n] * 0.5 - anchor)
                    .max(0.);
                if last.is_none() {
                    set_scroll_offset(ui, "lines", vec2(0., y));
                    ui.ctx.request_repaint()
                } else {
                    scroll_to(ui, "lines", vec2(0., y))
                }
                ui.ctx.set(manual, 0f64)
            }
            // The line it's at now, or the one it was at while it's being read by hand.
            let at = if follow { Some(n) } else { last };
            if let Some(n) = at {
                let now = ui.ctx.time;
                ui.ctx.set(seen, (id, n, now));
            }
        });
    }
}
#[test]
fn interval_uses_server_end_and_bounds() {
    let mut l = lyrics::Lyrics::default();
    for start_ms in [0, 900, 2300] {
        l.lines.push(lyrics::LyricLine {
            start_ms,
            ..Default::default()
        })
    }
    l.lines[0].end_ms = Some(500);
    assert_eq!(interval(&l, 0, 5000), 500);
    assert_eq!(interval(&l, 1, 5000), 1400);
    assert_eq!(interval(&l, 2, 5000), 2700);
}

#[test]
fn the_edge_goes_through_the_words_without_jumps() {
    let cue = |start, start_ms, end_ms| lyrics::Syllable { start, start_ms, end_ms };
    let line = lyrics::LyricLine {
        start_ms: 100,
        words: "муза".into(),
        syllables: vec![cue(0, 180, Some(350)), cue("му".len(), 480, None)],
        ..Default::default()
    };
    assert_eq!(edge(&line, 115, 900), ((0, 0), 0.));
    assert_eq!(edge(&line, 265, 900), ((0, 4), 0.5));
    // Between two words it waits at the end of the first, where the next one starts.
    assert_eq!(edge(&line, 400, 900), ((0, 4), 1.));
    assert_eq!(edge(&line, 740, 900), ((4, 8), 0.5));
    assert_eq!(edge(&line, 5000, 900), ((4, 8), 1.));
    let whole = lyrics::LyricLine { start_ms: 100, words: "Air".into(), ..Default::default() };
    assert_eq!(edge(&whole, 600, 1000), ((0, 3), 0.5));
}

#[test]
#[ignore = "requires a graphics adapter"]
fn render_lyric_progress() {
    struct Demo;
    impl App for Demo {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let a = ctx.screen;
            ctx.background().fill(a, 0., Color::hex(0x191927));
            region(ctx, "controls", a, |ui| {
                for (i, glyph) in [Icon::Shuffle, Icon::Repeat, Icon::RepeatOne, Icon::Shuffle]
                    .into_iter()
                    .enumerate()
                {
                    icon(
                        ui,
                        i,
                        rect(133. + i as f32 * 56., 10., 38., 38.),
                        glyph,
                        "",
                        i >= 2,
                    );
                }
                let line = lyrics::LyricLine {
                    words: "RustifYT".into(),
                    ..Default::default()
                };
                let layout = ui.layout_text(&line.words, &TextStyle::new(44.).weight(Weight::Bold));
                for (i, ms) in [0, 320, 480, 900].into_iter().enumerate() {
                    let p = vec2(236., 92. + 65. * i as f32);
                    let (word, part) = edge(&line, ms, 1000);
                    ui.painter().text_sweep(p - layout.size * 0.5, &layout, [WHITE.fade(0.39), Color::WHITE], 1., p, word, part, 0.);
                }
            });
        }
    }
    let mut host = rust_glass::headless::Headless::new(472, 340, 1.).unwrap();
    host.settle(&mut Demo, 0.5);
    let frame = host.pixels();
    if let Some(path) = std::env::var_os("RUSTIFY_TEST_PREVIEW") {
        image::save_buffer(path, &frame, 472, 340, image::ColorType::Rgba8).unwrap();
    }
    let light = |y: usize| {
        frame[472 * 4 * y..472 * 4 * (y + 60)]
            .chunks_exact(4)
            .map(|p| p[0] as u64)
            .sum::<u64>()
    };
    assert!(light(62) < light(127) && light(127) < light(192) && light(192) < light(257));
}
