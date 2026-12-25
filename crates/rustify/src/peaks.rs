//! The best moment of each song, marked with a star and played as a clip, as Shazam does.
//! `rustify_player::clip` finds it; here it's asked for, kept and shown.
use super::*;
use rustify_core::data;
use rustify_core::lyrics::Lyrics;
pub use rustify_player::clip::{By, Moment as Star, LONG};
use rustify_player::clip;
use rustify_player::twin::{self, Service};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

type Known = HashMap<String, Star>;

fn path() -> std::path::PathBuf {
    // Named anew when the way to choose changes, as what's kept is the choice.
    rustify_core::user_data::data_dir().join("cache").join("stars.json")
}
fn known_ones() -> &'static Mutex<Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let kept: Known = if cfg!(test) { None } else { std::fs::read(path()).ok().and_then(|d| serde_json::from_slice(&d).ok()) }.unwrap_or_default();
        // The player starts songs there when it's asked to.
        for (uri, star) in kept.iter().filter(|(_, s)| s.by.is_some()) {
            clip::note(uri, Some(star.at));
        }
        Mutex::new(kept)
    })
}
/// What's known of a song: nothing yet, or its best moment, with nobody in `by` if it
/// couldn't be found.
pub fn known(uri: &str) -> Option<Star> {
    known_ones().lock().ok()?.get(uri).cloned()
}
/// Whether how it sounds is known.
fn drawn(s: &Star) -> bool {
    s.wave.len() > 10
}
/// It couldn't be listened to, or not as well as it could.
fn doubtful(s: &Star) -> bool {
    s.by.is_none() && !drawn(s) || s.for_now
}
/// Forgets that it couldn't be listened to.
fn forget(uri: &str) {
    if let Ok(mut all) = known_ones().lock() {
        if all.get(uri).is_some_and(|s| s.by.is_none()) {
            all.remove(uri);
            clip::unsure(uri);
        }
    }
}
/// How a song sounds all along, if it was already listened to.
fn wave_of(uri: &str) -> Option<Vec<u8>> {
    known(uri).filter(drawn).map(|s| s.wave)
}
/// What's drawn of a song that hasn't been listened to yet: a shape of its own, always the
/// same for it, with a crest that goes over it while it's being listened to.
fn waiting(uri: &str, time: f64) -> Vec<u8> {
    let seed = uri.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let turn = |n: u32| (seed >> (n * 8) & 0xff) as f32 / 255. * std::f32::consts::TAU;
    let crest = (time * 0.42).fract() as f32 * 1.5 - 0.25;
    (0..240)
        .map(|i| {
            let x = i as f32 / 239.;
            let ends = (x * 14.).min((1. - x) * 11.).clamp(0.12, 1.);
            let parts = 0.5 + 0.2 * (x * 13. + turn(0)).sin() + 0.12 * (x * 29. + turn(1)).sin();
            let grain = 0.16 * (x * 190. + turn(2)).sin() * (x * 71. + turn(3)).cos();
            let near = (-((x - crest) * 9.).powi(2)).exp();
            ((parts + grain) * ends * (0.62 + 0.55 * near) * 255.).clamp(20., 255.) as u8
        })
        .collect()
}
pub fn put(uri: &str, star: Star) {
    clip::note(uri, star.by.is_some().then_some(star.at));
    if let Ok(mut all) = known_ones().lock() {
        if all.len() > 5000 {
            all.clear();
        }
        all.insert(uri.to_owned(), star);
    }
}
fn save() {
    if cfg!(test) {
        return;
    }
    // What the app kept when it worked them out in another way.
    let _ = std::fs::remove_file(path().with_file_name("moments.json"));
    // One that wasn't found may be some day: only the others are kept.
    let Ok(all) = known_ones().lock().map(|a| a.iter().filter(|(_, h)| (h.by.is_some() || drawn(h)) && !h.for_now).map(|(u, h)| (u.clone(), h.clone())).collect::<Known>()) else { return };
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock();
    let tmp = path().with_extension("tmp");
    let _ = path().parent().map(std::fs::create_dir_all);
    if serde_json::to_vec(&all).is_ok_and(|d| std::fs::write(&tmp, d).is_ok()) {
        let _ = std::fs::rename(tmp, path());
    }
}

/// Where the chorus starts, going by the lines that are sung more than once.
pub fn chorus(l: &Lyrics) -> Option<u64> {
    let key = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let keys: Vec<String> = l.lines.iter().map(|x| key(&x.words)).collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for k in keys.iter().filter(|k| k.chars().count() >= 8 || !k.is_ascii() && k.chars().count() >= 4) {
        *count.entry(k).or_default() += 1;
    }
    let counts: Vec<usize> = keys.iter().map(|k| count.get(k.as_str()).copied().unwrap_or(0)).collect();
    // The run of repeated lines that is sung the most; the first one of those that tie.
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < counts.len() {
        if counts[i] < 2 {
            i += 1;
            continue;
        }
        let from = i;
        let mut score = 0;
        while i < counts.len() && counts[i] >= 2 && i - from < 6 {
            score += counts[i];
            i += 1;
        }
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, from));
        }
    }
    let line = &l.lines[best?.1];
    // Lyrics without times have every line at the start.
    (line.start_ms > 0).then(|| line.start_ms.saturating_sub(300))
}
/// The line sung as a moment starts.
fn phrase(l: &Lyrics, at: u64) -> String {
    if l.sync_type == "UNSYNCED" {
        return String::new();
    }
    let sung = |x: &&rustify_core::lyrics::LyricLine| x.words.chars().any(char::is_alphanumeric);
    // One that has just begun, or the next.
    let near = l.lines.iter().filter(sung).find(|x| x.start_ms + 1_200 >= at);
    near.filter(|x| x.start_ms < at + 8_000).map(|x| x.words.trim().to_owned()).unwrap_or_default()
}

/// The best moment of a song, ready to be shown.
#[derive(Clone, Default)]
pub struct Best {
    pub at: u64,
    pub long: u64,
    pub line: String,
    pub by: Option<By>,
    /// The listener put it.
    pub mine: bool,
}
#[derive(Default)]
pub struct Peaks {
    asked: HashSet<String>,
    /// How many times those that couldn't be listened to were asked for again, and when.
    tries: HashMap<String, (u32, Instant)>,
    now: Option<Best>,
    /// What `now` was made from.
    made: (String, bool, Star),
    /// Those about to be heard that are being listened to again, how many times and when.
    retried: HashMap<String, (u32, Instant)>,
    /// The song playing whose moment was measured again on its own copy, and when it was
    /// last looked whether that's possible.
    again: Option<(String, Instant, bool)>,
    /// The song that began before its moment was known, when it's to be heard from there.
    late: Option<String>,
    /// When the ones that come next were last looked over.
    looked: Option<Instant>,
}
impl Peaks {
    /// What was worked out is worked out again.
    pub fn renew(&mut self) {
        self.made = Default::default();
        self.now = None;
    }
}

/// How much each part of a song is replayed on YouTube, by its own video or its twin's.
pub async fn heat(api: rustify_core::ApiClient, t: Track) -> Option<Vec<f32>> {
    let id = |uri: &str| rustify_youtube::convert::track_id(uri).map(str::to_owned);
    let work = async {
        let first = match Service::of(&t.uri) {
            Some(Service::YouTube) => id(&t.uri),
            Some(Service::Spotify) => twin::find(&api, &t).await.and_then(|w| id(&w.uri)),
            None => None,
        };
        for turn in 0..2 {
            let video = match turn {
                0 => first.clone(),
                // The song's video has many more listeners than its sound alone.
                _ => match worker::video_of(&t).await {
                    Ok(Some(reel::Clip::Video(v, _))) if Some(&v) != first.as_ref() => Some(v),
                    _ => None,
                },
            };
            let Some(video) = video else { continue };
            let Ok(parts) = rustify_youtube::engine().heat(&video).await else { continue };
            let long: u64 = parts.iter().map(|p| p.0).sum();
            let (low, high) = parts.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.1), h.max(p.1)));
            if long.abs_diff(t.duration_ms) <= 5_000 && high - low > 0.02 {
                return Some(parts.iter().map(|p| p.1).collect());
            }
        }
        None
    };
    tokio::time::timeout(Duration::from_secs(15), work).await.ok().flatten()
}
/// How many songs are being listened to.
static BUSY: AtomicUsize = AtomicUsize::new(0);

impl worker::Jobs {
    /// Finds the best moment of a song.
    fn peak(&self, t: Track) {
        static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(5);
        let j = self.clone();
        BUSY.fetch_add(1, Ordering::Relaxed);
        tokio::spawn(async move {
            // Those being waited for don't stand in line.
            let _turn = loop {
                if clip::hurried(&t.uri) {
                    break None;
                }
                if let Ok(turn) = tokio::time::timeout(Duration::from_millis(150), TURNS.acquire()).await {
                    break turn.ok();
                }
            };
            let cache = rustify_core::AudioCache::default_dir();
            let mut found = None;
            for turn in 0..2 {
                if turn > 0 {
                    // Whoever plays it needn't wait for a second try.
                    clip::note(&t.uri, None);
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                let one = clip::find(&j.api, &t, &cache, heat(j.api.clone(), t.clone()), |m| clip::guess(&t.uri, m.at));
                found = tokio::time::timeout(Duration::from_secs(60), one).await.ok().flatten();
                if found.is_some() || known(&t.uri).is_some() {
                    break;
                }
            }
            // Measuring it again may fail: the one before still stands.
            if found.is_some() || known(&t.uri).is_none() {
                put(&t.uri, found.unwrap_or_default());
                let _ = tokio::task::spawn_blocking(save).await;
            }
            BUSY.fetch_sub(1, Ordering::Relaxed);
            j.send(worker::Event::Peak);
        });
    }
}

impl Desk {
    /// Asks for the best moment of a song, once.
    pub fn ask_peak(&mut self, t: &Track) {
        let there = Service::of(&t.uri).is_some() || local_files::is_playable_local(&t.uri);
        if !there || t.narration.is_some() {
            return;
        }
        let Ok((known, drawn)) = known_ones().lock().map(|a| a.get(&t.uri).map_or((false, false), |s| (true, drawn(s)))) else { return };
        if !known {
            if self.v.peaks.asked.insert(t.uri.clone()) {
                self.jobs.peak(t.clone());
            }
        } else if !drawn {
            // It couldn't be listened to: while it's looked at it's tried again, less each time.
            let most = if self.fingers() { 2 } else { 6 };
            let (n, last) = self.v.peaks.tries.entry(t.uri.clone()).or_insert((0, Instant::now()));
            if *n < most && last.elapsed() > Duration::from_secs(6 << *n) {
                (*n, *last) = (*n + 1, Instant::now());
                self.jobs.peak(t.clone());
            }
        }
    }
    /// Whether moments are found before anybody asks for them: each one takes listening to a
    /// whole song and to the clips of the shops, some megabytes.
    fn finds_ahead(&self) -> bool {
        self.extra.star_mode || !data::frugal() && !data::gone()
    }
    /// Asks for the moment of a song that's just in sight, if there's nothing else to do. Only
    /// where they're all to be tried: in a list it'd be to download it all for passing by.
    pub fn ask_peak_idle(&mut self, t: &Track) {
        let room = if self.fingers() { 2 } else { 5 };
        if self.route == Route::Moments && self.finds_ahead() && !self.eco() && BUSY.load(Ordering::Relaxed) < room {
            self.ask_peak(t);
        }
    }
    /// The best moment of a song with what is known by now. `None` is not to know it yet.
    pub fn best_of(&self, t: &Track) -> Option<Best> {
        let words = match self.pages.get(&Route::Lyrics(t.uri.clone())).map(AsRef::as_ref) {
            Some(Page::Lyrics(l)) => Some(l),
            _ => None,
        };
        let star = known(&t.uri);
        if let Some(m) = self.my_star(&t.uri) {
            let long = star.map(|s| s.long).filter(|l| *l > 0).unwrap_or(LONG);
            return Some(Best { at: m.at, long, line: words.map(|l| phrase(l, m.at)).unwrap_or_default(), by: None, mine: true });
        }
        let star = star?;
        // One that couldn't be listened to still has a chorus.
        let (at, long) = match star.by {
            Some(_) => (star.at, star.long),
            None => (words.and_then(chorus)?, LONG),
        };
        Some(Best { at, long, line: words.map(|l| phrase(l, at)).unwrap_or_default(), by: star.by, mine: false })
    }
    /// What couldn't be listened to, or without its label's opinion, gets another chance when
    /// it's about to be heard: by then it may be on the disk, or whoever was busy answers.
    fn retry_peak(&mut self, t: &Track) {
        let most = if self.fingers() { 1 } else { 4 };
        if !self.finds_ahead() || !known(&t.uri).is_some_and(|s| doubtful(&s)) {
            return;
        }
        let all = &mut self.v.peaks.retried;
        if all.len() > 400 {
            all.clear();
        }
        match all.get_mut(&t.uri) {
            Some((n, last)) if *n >= most || last.elapsed() < Duration::from_secs(15 << *n) => return,
            Some((n, last)) => (*n, *last) = (*n + 1, Instant::now()),
            None => {
                all.insert(t.uri.clone(), (0, Instant::now()));
            }
        }
        forget(&t.uri);
        self.jobs.peak(t.clone());
    }
    /// Has ready the best moment of the song playing, and asks for the next one's.
    pub fn peaks_tick(&mut self) {
        let Some(t) = self.audio.now_playing.clone() else {
            self.v.peaks.now = None;
            return;
        };
        let words = self.pages.contains_key(&Route::Lyrics(t.uri.clone()));
        let star = known(&t.uri);
        if self.v.peaks.made.0 != t.uri {
            clip::hurry(&t.uri);
            self.my_star_ready(&t.uri);
            if self.finds_ahead() {
                self.ask_peak(&t);
            }
            self.retry_peak(&t);
            let waits = self.extra.star_mode && star.as_ref().is_none_or(|s| s.by.is_none()) && t.narration.is_none() && self.my_star(&t.uri).is_none();
            if waits {
                self.v.peaks.late = Some(t.uri.clone());
            } else if self.v.peaks.late.as_ref().is_some_and(|l| *l != t.uri) {
                self.v.peaks.late = None;
            }
        }
        // What comes next is known before its turn, however the queue changes.
        let ahead = match (self.extra.star_mode, self.fingers()) {
            (true, false) => 7,
            (true, true) if data::frugal() => 1,
            (true, true) => 3,
            _ => 0,
        };
        if self.v.peaks.looked.is_none_or(|l| l.elapsed() > Duration::from_millis(400)) {
            self.v.peaks.looked = Some(Instant::now());
            // Also tries again the one playing, if there's still no drawing of it.
            if self.finds_ahead() {
                self.ask_peak(&t);
            }
            for u in self.audio.upcoming.iter().take(ahead) {
                self.my_star_ready(&u.track.uri);
            }
            let next: Vec<Track> = self.audio.upcoming.iter().take(ahead).map(|u| u.track.clone()).filter(|t| known(&t.uri).is_none()).collect();
            if self.extra.star_mode {
                for t in self.audio.upcoming.iter().take(ahead.min(3)).map(|u| u.track.clone()).collect::<Vec<_>>() {
                    clip::hurry(&t.uri);
                    self.retry_peak(&t);
                }
            }
            for (n, t) in next.iter().enumerate() {
                if n == 0 || BUSY.load(Ordering::Relaxed) < 5 {
                    self.ask_peak(t);
                }
            }
        }
        // It's gone to as soon as it's known, unless a good part was already heard.
        if let (Some(uri), Some(s)) = (&self.v.peaks.late, &star) {
            let early = !self.audio.audio_loading && self.audio.position_ms < 15_000;
            if *uri == t.uri && s.by.is_some() && early && self.v.best.is_none() {
                self.seek_active(s.at);
            }
            // One that couldn't be found yet is still being looked for.
            if !self.audio.audio_loading && (s.by.is_some() || !early) {
                self.v.peaks.late = None;
            }
        }
        // Told on another copy, it's told again on this one as soon as it's whole here.
        if star.as_ref().is_some_and(|s| !s.exact) {
            let p = &mut self.v.peaks;
            if p.again.as_ref().is_none_or(|a| a.0 != t.uri) {
                p.again = Some((t.uri.clone(), Instant::now(), false));
            }
            if let Some((_, since, done)) = p.again.as_mut().filter(|a| !a.2 && a.1.elapsed() > Duration::from_secs(4)) {
                *since = Instant::now();
                if clip::at_hand(&t.uri) {
                    *done = true;
                    self.jobs.peak(t.clone());
                }
            }
        }
        let made = (t.uri.clone(), words, star.unwrap_or_default());
        if self.v.peaks.made != made {
            self.v.peaks.now = self.best_of(&t);
            self.v.peaks.made = made;
        }
    }
    /// Whether songs start at their best moment, for all of them and until it's turned off.
    pub fn set_star_mode(&mut self, ctx: &mut Context, on: bool) {
        self.extra.star_mode = on;
        clip::from_star(on);
        self.save();
        if !on {
            self.v.peaks.late = None;
            return ctx.toast(Some(Icon::Star), "Las canciones vuelven a empezar desde el principio");
        }
        ctx.toast(Some(Icon::Star), "Cada canción empezará en su mejor momento");
        let Some(t) = self.audio.now_playing.clone() else { return };
        let mine = self.my_star(&t.uri).map(|m| m.at);
        for t in std::iter::once(t.clone()).chain(self.audio.upcoming.iter().take(3).map(|u| u.track.clone())).collect::<Vec<_>>() {
            self.ask_peak(&t);
        }
        // The one that has just begun goes there too.
        match mine.or_else(|| known(&t.uri).filter(|s| s.by.is_some()).map(|s| s.at)) {
            Some(at) if self.audio.position_ms < at.min(15_000) => self.seek_active(at),
            None if self.audio.position_ms < 15_000 => self.v.peaks.late = Some(t.uri),
            _ => (),
        }
    }
    /// The star beside shuffle: with it on, songs start at their best moment.
    pub fn star_toggle(&mut self, ui: &mut Ui, key: impl std::hash::Hash, a: Rect) {
        let on = self.extra.star_mode;
        let (r, h) = hit(ui, key, a, if on { "Empiezan en su mejor momento  ·  púlsala para quitarlo" } else { "Empezar cada canción en su mejor momento" });
        let t = ui.ctx.animate_bool(r.id.with("on"), on, Tuning::SMOOTH).clamp(0., 1.);
        let pop = ui.ctx.animate_bool(r.id.with("pop"), on, Tuning::BOUNCY);
        let d = press(ui, &r);
        let side = a.width().min(a.height()).min(40.);
        let mut p = ui.painter();
        p.fill(a.shrink(d * 2.), Corner::Capsule, Color::white(h * 0.1));
        if t > 0.01 {
            p.shadow(Rect::from_center_size(a.center(), vec2(side * 0.3, side * 0.3)), Corner::Capsule, 12., star_color().fade(0.6 * t));
            let dot = Rect::from_center_size(vec2(a.center().x, a.bottom() - 1.5), vec2(4., 4.) * t);
            p.fill(dot, Corner::Capsule, star_color().fade(t));
        }
        p.icon(a.center(), side * (0.52 + 0.03 * h + 0.05 * pop), stars::Face::of(None).icon(), muted_color().lerp(text_color(), h).lerp(star_color(), t));
        if r.clicked() {
            self.set_star_mode(ui.ctx, !on);
        }
    }
    pub fn best_now(&self) -> Option<&Best> {
        self.v.peaks.now.as_ref()
    }
    /// Hears a song from its best moment to its end.
    pub fn play_from_star(&mut self, t: &Track) {
        if !self.current(&t.uri) || self.audio.audio_loading {
            self.my_star_ready(&t.uri);
            clip::once(&t.uri);
            clip::hurry(&t.uri);
            self.ask_peak(t);
            // Another device can't be told where: it's gone to once it plays.
            let known = self.my_star(&t.uri).is_some();
            self.v.peaks.late = (self.remote_target().is_some() && !known).then(|| t.uri.clone());
            return self.single(t);
        }
        let Some(b) = self.best_of(t) else {
            clip::hurry(&t.uri);
            self.ask_peak(t);
            self.v.peaks.late = Some(t.uri.clone());
            return;
        };
        self.seek_active(b.at);
        self.go_on();
    }
    /// Goes to the best moment of what's playing, and on from there.
    pub fn go_best(&mut self, ctx: &mut Context) {
        match self.audio.now_playing.clone() {
            Some(t) if self.best_now().is_some() => self.play_from_star(&t),
            Some(_) => ctx.toast(Some(Icon::Star), "Aún se está buscando su mejor momento"),
            None => ctx.toast(Some(Icon::Info), "No suena nada"),
        }
    }
    /// Where the star of what plays goes on its line, and where its moment ends.
    fn star_place(&self, b: Rect) -> Option<(f32, f32)> {
        let long = self.audio.duration_ms;
        if self.extra.no_star || long == 0 {
            return None;
        }
        let best = self.best_now().filter(|m| m.at < long)?;
        let at = self.v.my_star.pulled.unwrap_or(best.at);
        let part = |ms: u64| (ms as f32 / long as f32).min(1.);
        // On one of the little bars, when that's what the line is made of.
        let x = if look::style().line == 2 { playback::bar_at(b, part(at)) } else { b.left() + b.width() * part(at) };
        Some((x.clamp(b.left() + 7., (b.right() - 7.).max(b.left() + 7.)), b.left() + b.width() * part(at + best.long)))
    }
    fn star_time(&self, now: f64, face: &stars::Face) -> f64 {
        if self.audio.is_playing() && !self.extra.reduce && !self.eco() && face.moves != 3 { now } else { 0. }
    }
    /// What it does to the line.
    pub fn star_blend(&self, now: f64, b: Rect) -> stars::Blend {
        let Some(((x, end), t)) = self.star_place(b).zip(self.audio.now_playing.as_ref()) else { return stars::Blend::NONE };
        let face = stars::Face::of(self.my_star(&t.uri));
        face.blend(x, end, self.star_time(now, &face))
    }
    /// The star over the song's line, where its best moment starts. It plays it.
    pub fn peak_mark(&mut self, ui: &mut Ui, b: Rect) {
        let long = self.audio.duration_ms;
        if self.extra.no_star || long == 0 {
            return;
        }
        let Some(best) = self.best_now().cloned().filter(|m| m.at < long) else { return };
        let Some(t) = self.audio.now_playing.clone() else { return };
        let at = self.v.my_star.pulled.unwrap_or(best.at);
        let Some((x0, end)) = self.star_place(b) else { return };
        let y = b.center().y;
        let c = vec2(x0, y);
        let said = if best.line.is_empty() { String::new() } else { format!("  ·  «{}»", best.line) };
        let tip = tf("El mejor momento  ·  {time}", &[("time", &format_ms(best.at))]) + &said;
        // Low enough not to be in the way of the line itself.
        let (r, h) = hit(ui, "peak", Rect::from_center_size(c - vec2(0., 6.), vec2(22., 18.)), &tip);
        let come = ui.ctx.animate_bool(ui.make_id(("peak-in", &self.v.peaks.made.0)), true, Tuning::SMOOTH).clamp(0., 1.);
        let face = stars::Face::of(self.my_star(&t.uri));
        // Held for a moment it comes off the line, to be put anywhere in the song.
        let now = ui.ctx.time;
        if r.pressed {
            self.v.my_star.grab = Some((now, ui.ctx.pointer_or(c).x));
        }
        let grab = self.v.my_star.grab.filter(|_| r.held || r.released);
        let loose = grab.is_some_and(|g| now - g.0 > 0.38);
        if r.held {
            ui.ctx.request_repaint();
        }
        if let (true, true, Some(q), Some(g)) = (loose, r.held, r.pointer, grab) {
            if self.v.my_star.pulled.is_some() || (q.x - g.1).abs() > 3. {
                self.v.my_star.pulled = Some((((q.x - b.left()) / b.width()).clamp(0., 0.9999) as f64 * long as f64) as u64);
            }
        }
        let lift = ui.ctx.animate_bool(r.id.with("lift"), loose && r.held, Tuning::BOUNCY);
        let time = self.star_time(now, &face);
        let moving = time > 0.;
        // As the song gets there it goes off, once.
        let since = self.audio.position_ms.checked_sub(at).filter(|ms| *ms < 1_100 && self.audio.is_playing() && !self.extra.reduce);
        let mut p = ui.painter();
        if let Some(ms) = since {
            face.burst(&mut p, c, 15., ms as f32 / 1_100.);
        }
        // Only where it starts: from there on it's the song.
        let tall = if matches!(look::style().line, 2 | 7) { 28. } else { 20. };
        let spot = Rect::from_center_size(vec2(b.center().x, y - 7. * lift), vec2(b.width(), tall));
        face.mark(&mut p, spot, c.x, end, (12.5 + 4. * h + 5. * lift) * come, 0.45 + 0.55 * h.max(lift), time);
        if since.is_some() {
            ui.ctx.request_repaint();
        } else if moving {
            ui.ctx.request_repaint_after(Duration::from_millis(if face.moves == 1 { 33 } else { 50 }));
        }
        if let Some(at) = self.v.my_star.pulled {
            said_over(ui, b.translate(vec2(0., -30.)), x0, &stars::exact(at));
        }
        if r.released || r.clicked() {
            self.v.my_star.grab = None;
            match self.v.my_star.pulled.take() {
                Some(at) => {
                    self.put_my_star(&t, at);
                    ui.ctx.toast(Some(face.icon()), &tf("Tu estrella, solo en esta canción  ·  {time}", &[("time", &stars::exact(at))]));
                }
                None if loose => self.open_my_star(None, now),
                None => self.go_best(ui.ctx),
            }
        } else if !r.held {
            (self.v.my_star.grab, self.v.my_star.pulled) = (None, None);
        }
    }
    /// The star of a song in a list. Whether it was pressed: the song is to be heard from its
    /// best moment on. All of them look the same, known already or not.
    pub fn star_button(&mut self, ui: &mut Ui, id: Id, a: Rect, t: &Track) -> bool {
        if t.narration.is_some() || Service::of(&t.uri).is_none() && !local_files::is_playable_local(&t.uri) {
            return false;
        }
        let mine = self.my_star(&t.uri).cloned();
        let at = mine.as_ref().map(|m| m.at).or_else(|| known_ones().lock().ok()?.get(&t.uri).filter(|s| s.by.is_some()).map(|s| s.at));
        let tip = match at {
            Some(at) => tf("Desde su mejor momento  ·  {time}", &[("time", &format_ms(at))]),
            None => tr("Desde su mejor momento").into(),
        };
        let (r, h) = hit(ui, id, a, &tip);
        if r.hovered && !self.fingers() {
            // It'll be ready by the time it's pressed.
            clip::hurry(&t.uri);
            self.ask_peak(t);
        }
        self.ask_peak_idle(t);
        let d = press(ui, &r);
        let mut p = ui.painter();
        stars::Face::of(mine.as_ref()).plain(&mut p, a.center(), 17. + 2. * h - 2. * d, h);
        r.clicked()
    }
    /// The best moment as a card: its line, when it comes, and the whole song's shape.
    pub fn peak_card(&mut self, ui: &mut Ui, a: Rect, t: &Track) {
        surface(ui, a, 26., 0.);
        let best = self.best_now().cloned();
        let none = best.is_none();
        let best = best.unwrap_or_default();
        let face = stars::Face::of(self.my_star(&t.uri));
        let inside = self.current(&t.uri) && self.audio.position_ms + 1_000 >= best.at;
        if play(ui, "best-play", sub(a, 20., 22., 48., 48.), inside && self.audio.is_playing(), false) {
            if inside && self.audio.is_playing() {
                self.toggle();
            } else {
                self.go_best(ui.ctx);
            }
        }
        let w = a.width() - 104.;
        face.draw(&mut ui.painter(), vec2(a.left() + 91., a.top() + 29.), 14., 0.6, 0.);
        let line = if none { tr("Buscando su mejor momento…").into() } else { tf("El mejor momento empieza en {time}", &[("time", &format_ms(best.at))]) };
        text(ui, sub(a, 104., 20., w - 20., 18.), &line, 12.5, Weight::Semibold, face.ink);
        let said = if best.line.is_empty() { t.title.clone() } else { format!("«{}»", best.line) };
        text(ui, sub(a, 84., 39., w, 28.), &said, 20., Weight::Bold, WHITE);
        let long = self.audio.duration_ms.max(1) as f32;
        let b = sub(a, 22., 84., a.width() - 44., a.height() - 104.);
        let (r, _) = hit(ui, "best-shape", b, "Ir a esa parte");
        let from = b.left() + b.width() * (best.at as f32 / long).min(1.);
        let x = b.left() + b.width() * self.scrub(ui, &r, b, long as u64).unwrap_or((self.audio.position_ms as f32 / long).min(1.));
        self.song_wave(ui, b, t, |at| if at <= x { WHITE.fade(0.85) } else { Color::white(0.28) });
        let mut p = ui.painter();
        if !none {
            let end = b.left() + b.width() * ((best.at + best.long) as f32 / long).min(1.);
            start_mark(&mut p, b, from, end, &face);
        }
        p.fill(rect(x - 1., b.top(), 2., b.height()), Corner::Capsule, WHITE.fade(0.8));
        if r.held {
            self.v.best = None;
            told_time(ui, b, x, ((x - b.left()) / b.width() * long) as u64);
        }
    }
}
impl Desk {
    /// How a song sounds, or what stands for it until it's been listened to. There's always
    /// something, and one turns into the other.
    pub fn shown_wave(&mut self, ui: &mut Ui, t: &Track) -> Vec<u8> {
        if self.finds_ahead() {
            self.ask_peak(t);
        }
        let real = wave_of(&t.uri);
        let come = ui.ctx.animate_bool(ui.make_id(("wave", &t.uri)), real.is_some(), Tuning::SMOOTH).clamp(0., 1.);
        match real {
            Some(w) if come > 0.99 => w,
            real => {
                // It only moves while something is really coming.
                let still = self.extra.reduce || self.eco() || !self.finds_ahead() || self.v.peaks.tries.contains_key(&t.uri);
                if !still {
                    ui.ctx.request_repaint_after(Duration::from_millis(if self.fingers() { 66 } else { 33 }));
                }
                let mut out = waiting(&t.uri, if still { 0.6 } else { ui.ctx.time });
                if let Some(w) = real {
                    let n = out.len();
                    for (i, v) in out.iter_mut().enumerate() {
                        *v = (*v as f32 + (w[i * w.len() / n] as f32 - *v as f32) * come) as u8;
                    }
                }
                out
            }
        }
    }
    pub fn song_wave(&mut self, ui: &mut Ui, b: Rect, t: &Track, ink: impl Fn(f32) -> Color) {
        let wave = self.shown_wave(ui, t);
        sound(&mut ui.painter(), b, &wave, ink);
    }
}
/// The time where the line of a song is held, over it.
pub fn told_time(ui: &mut Ui, b: Rect, x: f32, ms: u64) {
    said_over(ui, b, x, &format_ms(ms));
}
fn said_over(ui: &mut Ui, b: Rect, x: f32, said: &str) {
    let w = ui.ctx.measure(said, 13., Weight::Bold).x + 20.;
    let x = x.clamp(b.left() + w * 0.5, (b.right() - w * 0.5).max(b.left() + w * 0.5));
    let a = Rect::from_center_size(vec2(x, b.top() + 6.), vec2(w, 24.));
    let mut p = ui.painter();
    p.shadow(a, Corner::Capsule, 10., Color::black(0.4));
    p.fill(a, Corner::Capsule, WHITE);
    center(ui, a, said, 13., Weight::Bold, INK);
}
/// The color of the stars that aren't of one song alone.
pub fn star_color() -> Color {
    stars::Face::of(None).ink
}
/// Where the best moment starts over the shape of a song: a thin line under its star.
pub fn start_mark(p: &mut rust_glass::paint::Painter, b: Rect, x: f32, end: f32, face: &stars::Face) {
    if face.mark != 0 && face.mark != stars::MELT {
        return face.mark(p, b.expand(3.), x, end, 13., 0.6, 0.);
    }
    p.gradient(rect(x - 1., b.top(), 2., b.height()), Corner::Capsule, face.ink, face.ink.fade(0.25), vec2(0., 1.));
    face.draw(p, vec2(x, b.top() - 3.), 14., 0.5, 0.);
}
/// A song as it sounds, from its middle up and down, in the color that `ink` gives each place.
pub fn sound(p: &mut rust_glass::paint::Painter, b: Rect, wave: &[u8], ink: impl Fn(f32) -> Color) {
    if wave.len() < 2 || b.height() < 1. {
        return;
    }
    let n = (b.width() / 4.).floor().max(2.) as usize;
    let each = b.width() / n as f32;
    for i in 0..n {
        let (from, to) = (i * wave.len() / n, ((i + 1) * wave.len() / n).max(i * wave.len() / n + 1));
        let v = wave[from..to.min(wave.len())].iter().map(|v| *v as f32).fold(0., f32::max) / 255.;
        let tall = (b.height() * (0.1 + 0.9 * v * v.sqrt())).max(2.);
        let x = b.left() + each * i as f32;
        p.fill(rect(x + each * 0.18, b.center().y - tall * 0.5, each * 0.64, tall), Corner::Capsule, ink(x + each * 0.5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_chorus_is_the_part_that_comes_back() {
        let sung = ["Caminando por la orilla", "Vuelve a casa esta noche", "Que yo te estoy esperando", "Otra vez miro el reloj", "Vuelve a casa esta noche", "Que yo te estoy esperando", "oh oh"];
        let lines = sung.iter().enumerate().map(|(n, w)| rustify_core::lyrics::LyricLine { start_ms: 10_000 * (n as u64 + 1), end_ms: None, words: (*w).into(), syllables: Vec::new() }).collect();
        let l = Lyrics { sync_type: "LINE_SYNCED".into(), lines, provider: None, provider_display_name: None, language: None, is_rtl: false };
        assert_eq!(chorus(&l), Some(19_700));
        assert_eq!(phrase(&l, 19_500), "Vuelve a casa esta noche");
        assert_eq!(phrase(&l, 21_000), "Vuelve a casa esta noche");
        assert_eq!(phrase(&l, 200_000), "");
    }
}
