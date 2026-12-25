//! Shazam: the best moment of one song after another, each as a clip, to find out in seconds
//! whether it's worth hearing whole. What was playing waits and comes back afterwards.
use super::*;
use menus::Menu;
use peaks::{star_color, By, LONG};
use rustify_player::clip;
use rustify_player::twin::Service;

const GAP: f32 = 14.;
/// How many are brought at a time.
const MOST: usize = 24;
/// How long a clip takes to go quiet at its end.
const FADE: u64 = 900;
/// After this long without finding the moment, one that's usual is heard.
const PATIENCE: Duration = Duration::from_secs(25);
/// The same on a phone, where who passes from one to the next doesn't wait that long.
const LOOK: Duration = Duration::from_secs(if cfg!(target_os = "android") { 7 } else { 25 });

/// The clip that's being heard, or about to be.
#[derive(Clone, PartialEq, Debug)]
pub struct Playing {
    pub uri: String,
    /// Its moment is still being looked for.
    pub looking: bool,
    /// The song has been heard since it was asked for.
    heard: bool,
    asked: Instant,
    at: u64,
    long: u64,
    /// The stretch being heard: the moment, unless the listener moved elsewhere.
    from: u64,
    until: u64,
    /// It goes on to the end of the song.
    pub whole: bool,
    /// Where it was the last time it was looked at.
    seen: Option<(u64, Instant)>,
    /// When it began to go quiet.
    fading: Option<Instant>,
    /// How long it takes to.
    quiet: u64,
}
impl Playing {
    fn new(uri: &str) -> Self {
        Playing { uri: uri.into(), looking: true, heard: false, asked: Instant::now(), at: 0, long: 0, from: 0, until: 0, whole: false, seen: None, fading: None, quiet: FADE }
    }
    /// The listener paused it: nothing goes on until it plays again.
    fn stands(&mut self, uri: &str, pos: u64, paused: bool) -> bool {
        // At the end of its fade the player pauses it by itself.
        let by_itself = self.fading.is_some_and(|f| f.elapsed().as_millis() as u64 + 120 >= self.quiet);
        if !paused || !self.heard || uri != self.uri || by_itself {
            return false;
        }
        if self.seen.is_some_and(|s| s.0.abs_diff(pos) > 700) {
            self.moved(pos);
        }
        self.fading = None;
        self.seen = Some((pos, Instant::now()));
        true
    }
    /// The listener went to another part of the song: it's still the clip, from there.
    fn moved(&mut self, pos: u64) {
        self.from = pos;
        if !self.whole && pos + 2_000 >= self.until {
            self.until = pos + self.long.max(5_000);
        }
        self.fading = None;
    }
}
/// What to do with the song now.
#[derive(PartialEq, Debug)]
enum Step {
    Wait,
    /// The listener went elsewhere in it.
    Moved,
    Fade(u64),
    Next,
    Leave,
}
fn step(p: &mut Playing, uri: &str, pos: u64, loading: bool, duration: u64) -> Step {
    let here = uri == p.uri && !loading;
    if !here {
        // Another song was chosen, or it couldn't be played.
        return if p.heard && !loading || p.asked.elapsed() > PATIENCE { Step::Leave } else { Step::Wait };
    }
    let end = if p.whole { duration } else { p.until.min(duration) }.max(p.from + 2_000).min(duration.saturating_sub(300));
    if !p.heard {
        p.heard = pos + 1_500 >= p.from && pos < end + 2_500;
        p.seen = p.heard.then(|| (pos, Instant::now()));
        return Step::Wait;
    }
    let (last, when) = p.seen.replace((pos, Instant::now())).unwrap_or((pos, Instant::now()));
    // Even at three times its speed it couldn't have got there by itself.
    if pos + 700 < last || pos > last + 700 + when.elapsed().as_millis() as u64 * 3 {
        return Step::Moved;
    }
    match p.fading {
        Some(since) if since.elapsed().as_millis() as u64 >= FADE || pos >= end => Step::Next,
        None if pos + FADE >= end => Step::Fade(end.saturating_sub(pos).clamp(100, FADE)),
        _ => Step::Wait,
    }
}

/// How clips are heard: what's chosen in the page's options.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Clips {
    /// How long each one lasts, in seconds. 0 is what its label chose.
    pub long: u64,
    /// What comes after one: the next, or nothing (2). A 1 is from before there was `whole`.
    pub after: usize,
    /// Each song is heard to its end, not only its moment.
    whole: bool,
    /// Suggestions: a bit of everything, what's known, or what's new.
    pub bold: usize,
    /// It doesn't go quiet at its end.
    pub hard: bool,
    /// Liked songs in any order.
    pub mixed: bool,
}

impl Clips {
    fn whole(&self) -> bool {
        self.whole || self.after == 1
    }
    fn set_whole(&mut self, on: bool) {
        self.whole = on;
        if self.after == 1 {
            self.after = 0;
        }
    }
}
#[test]
fn hearing_them_whole_is_remembered() {
    // Someone who had chosen it the old way keeps it, and can take it off.
    let mut c: Clips = serde_json::from_str(r#"{"after":1}"#).unwrap();
    assert!(c.whole());
    c.set_whole(false);
    assert_eq!((c.whole(), c.after), (false, 0));
    c.after = 2;
    c.set_whole(true);
    let c: Clips = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!((c.whole(), c.after), (true, 2));
}

#[derive(Default)]
pub struct Tryouts {
    /// Suggestions, or the liked songs.
    pub source: usize,
    pub(crate) for_you: Arc<Vec<Track>>,
    asked: bool,
    pub loading: bool,
    /// The next ones take the place of what there is.
    anew: bool,
    /// How many times more were asked for, and how many in a row brought nothing.
    turn: usize,
    dry: u8,
    /// The liked songs, and what they were taken from.
    liked: (usize, bool, Arc<Vec<Track>>),
    options: bool,
    /// The clips are those of the page: what's found later joins them.
    follows: bool,
    /// What's being played through.
    queue: Vec<Track>,
    /// The times that next was asked for with nothing next.
    skips: u64,
}

impl Desk {
    /// The song of the clip that's on, or being looked for.
    pub fn clip_song(&self) -> Option<Track> {
        let p = self.v.best.as_ref()?;
        self.v.tryouts.queue.iter().find(|t| t.uri == p.uri).cloned()
    }
    fn clip_after(&self, uri: &str) -> Option<Track> {
        let list = &self.v.tryouts.queue;
        let n = list.iter().position(|t| t.uri == uri)?;
        list.get(n + 1).cloned()
    }
    /// Another song was chosen: that's all of the clips.
    fn let_clip_go(&mut self) {
        if self.v.best.take().is_some_and(|p| p.fading.is_some()) {
            self.player.send(PlayerCommand::FadeOut(None));
        }
    }
    /// Songs are heard to their end, or only their moment: this one and those that come.
    fn whole_clip(&mut self, on: bool) {
        self.extra.clips.set_whole(on);
        self.save();
        let pos = self.audio.position_ms;
        let Some(p) = &mut self.v.best else { return };
        p.whole = on;
        if !on {
            p.until = p.until.max(pos + 2_500);
        }
        if p.fading.take().is_some() {
            self.player.send(PlayerCommand::FadeOut(None));
        }
    }
    /// Stops the clip and goes back to what was playing before.
    pub fn end_clip(&mut self) {
        let was = self.v.best.take();
        if self.local.aside.is_some() {
            self.player.send(PlayerCommand::EndClip);
        } else if was.is_some_and(|p| !p.looking && self.current(&p.uri)) && self.audio.is_playing() {
            self.pause_active();
        }
    }
    /// The next clip, or back to what was playing.
    pub fn next_clip(&mut self) {
        // How much of it was wanted tells whether it was liked.
        if let Some(t) = self.clip_song().filter(|_| self.v.best.as_ref().is_some_and(|p| p.heard)) {
            self.magic_clip(&t, self.clip_done(), false);
        }
        match self.v.best.as_ref().and_then(|p| self.clip_after(&p.uri)) {
            Some(next) => {
                self.play_clip(&next);
                let t = &self.v.tryouts;
                let left = t.queue.iter().position(|q| q.uri == next.uri).map_or(0, |n| t.queue.len() - n);
                if t.follows && t.source == 0 && left < 6 {
                    self.find_tryouts();
                }
            }
            None => self.end_clip(),
        }
    }
    /// A clip got to its end.
    fn clip_over(&mut self) {
        if self.extra.clips.after == 2 { self.end_clip() } else { self.next_clip() }
    }
    /// The song that was just asked for, while its moment is looked for: what sounds is still the
    /// other one, but this is the one to show.
    pub fn clip_coming(&self) -> Option<Track> {
        self.v.best.as_ref().filter(|p| p.looking && !self.current(&p.uri))?;
        self.clip_song()
    }
    /// The clip before this one, or this one again if it's the first. False with no clips.
    pub fn clip_before(&mut self) -> bool {
        let Some(uri) = self.v.best.as_ref().map(|p| p.uri.clone()) else { return false };
        let list = &self.v.tryouts.queue;
        match list.iter().position(|t| t.uri == uri) {
            Some(n) if n > 0 => {
                let t = list[n - 1].clone();
                self.play_clip(&t);
                true
            }
            _ => self.replay_clip() || self.v.best.is_some(),
        }
    }
    /// Hears the clip again from its start, or the one before if it has just begun.
    pub fn replay_clip(&mut self) -> bool {
        let Some(p) = self.v.best.clone().filter(|p| !p.looking) else { return false };
        if self.audio.position_ms < p.from + 3_000 {
            let list = &self.v.tryouts.queue;
            let before = list.iter().position(|t| t.uri == p.uri).and_then(|n| n.checked_sub(1)).map(|n| list[n].clone());
            if let Some(t) = before {
                self.play_clip(&t);
                return true;
            }
        }
        if p.fading.is_some() {
            self.player.send(PlayerCommand::FadeOut(None));
        }
        self.seek_active(p.at);
        self.v.best = Some(Playing { heard: false, asked: Instant::now(), from: p.at, until: p.at + p.long, fading: None, ..p });
        true
    }
    fn play_clip(&mut self, t: &Track) {
        if self.track_blocked(t) {
            self.v.best = None;
            return;
        }
        if self.v.best.as_ref().is_some_and(|p| p.fading.is_some()) && self.current(&t.uri) {
            self.player.send(PlayerCommand::FadeOut(None));
        }
        clip::hurry(&t.uri);
        self.ask_peak(t);
        self.player.point(t);
        self.v.best = Some(Playing::new(&t.uri));
        self.start_clip();
    }
    /// Starts the clip being looked for if its moment is known, or it takes too long.
    fn start_clip(&mut self) {
        let (Some(t), Some(p)) = (self.clip_song(), self.v.best.clone()) else {
            self.v.best = None;
            return;
        };
        let (at, long) = match self.best_of(&t) {
            Some(b) => (b.at, if self.extra.clips.long > 0 { self.extra.clips.long * 1000 } else { b.long }),
            None => {
                let unknown = peaks::known(&t.uri).is_some();
                if unknown {
                    // Its lyrics may still tell where the chorus is.
                    self.ensure(&Route::Lyrics(t.uri.clone()));
                }
                if p.asked.elapsed() < if unknown { Duration::from_secs(3) } else { LOOK } {
                    return;
                }
                // Where the stores cut when nobody chooses.
                (if t.duration_ms > 90_000 { 45_000 } else { 0 }, LONG)
            }
        };
        if self.current(&t.uri) && !self.audio.audio_loading {
            self.seek_active(at);
            self.go_on();
        } else if self.remote_target().is_some() {
            self.single(&t);
        } else {
            self.dj.cancel();
            self.v.started = true;
            self.v.pending_play = None;
            self.v.restore = None;
            self.player.send(PlayerCommand::Clip { track: t, from: at, label: "Shazam".into() });
        }
        self.v.best = Some(Playing { looking: false, asked: Instant::now(), at, long, from: at, until: at + long, whole: self.extra.clips.whole(), ..p });
    }
    pub fn moments_tick(&mut self) {
        let skipped = std::mem::replace(&mut self.v.tryouts.skips, self.local.empty_next_serial) != self.local.empty_next_serial;
        if skipped && self.local.aside.is_some() {
            return self.next_clip();
        }
        let Some(mut p) = self.v.best.clone() else { return };
        if p.looking {
            return self.start_clip();
        }
        if self.v.seek.is_some() && self.current(&p.uri) {
            // Its line is being dragged: wherever it's taken, it isn't over.
            p.moved(self.audio.position_ms);
            self.v.best = Some(p);
            return;
        }
        let a = &self.audio;
        let uri = a.now_playing.as_ref().map_or("", |t| t.uri.as_str());
        if p.stands(uri, a.position_ms, a.paused) {
            self.v.best = Some(p);
            return;
        }
        let (was_heard, last) = (p.heard, p.seen.map_or(0, |s| s.0));
        match step(&mut p, uri, a.position_ms, a.audio_loading, a.duration_ms) {
            Step::Wait => {
                if p.heard && !was_heard {
                    self.ensure(&Route::Lyrics(p.uri.clone()));
                    // While one plays, the next is made ready, so it comes in without a wait.
                    // The ones after it too, in case it's skipped soon.
                    let mut uri = p.uri.clone();
                    for n in 0..3 {
                        let Some(next) = self.clip_after(&uri) else { break };
                        if n < 2 {
                            self.player.point(&next);
                            clip::hurry(&next.uri);
                        }
                        self.ask_peak(&next);
                        uri = next.uri;
                    }
                }
                self.v.best = Some(p)
            }
            Step::Moved => {
                if p.fading.is_some() {
                    self.player.send(PlayerCommand::FadeOut(None));
                }
                p.moved(self.audio.position_ms);
                self.v.best = Some(p)
            }
            Step::Fade(left) => {
                if self.remote_target().is_none() && !self.extra.clips.hard && !p.whole {
                    self.player.send(PlayerCommand::FadeOut(Some(Duration::from_millis(left))));
                }
                p.fading = Some(Instant::now());
                p.quiet = left;
                self.v.best = Some(p)
            }
            Step::Next => self.clip_over(),
            // It ended while nobody looked, as when the window is hidden.
            Step::Leave if p.heard && self.local.aside.is_none() && last + 4_000 > p.until.min(self.clip_song().map_or(u64::MAX, |t| t.duration_ms)) && self.clip_after(&p.uri).is_some() => self.clip_over(),
            Step::Leave => self.let_clip_go(),
        }
    }
    /// The clip of the song playing, for the gallery.
    #[cfg(test)]
    pub fn clip_shown(&mut self) {
        let Some(t) = self.audio.now_playing.clone() else { return };
        let at = self.audio.position_ms - 12_000;
        self.v.tryouts.queue = vec![t.clone(), t.clone()];
        peaks::put(&t.uri, peaks::Star { at, ..peaks::known(&t.uri).unwrap() });
        self.v.best = Some(Playing { looking: false, heard: true, at, long: LONG, from: at, until: at + LONG, ..Playing::new(&t.uri) });
    }
    /// How much of the clip has gone by, from 0 to 1.
    fn clip_done(&self) -> f32 {
        self.v.best.as_ref().filter(|p| !p.looking && p.heard).map_or(0., |p| {
            let until = if p.whole { self.audio.duration_ms } else { p.until.min(self.audio.duration_ms) };
            (self.audio.position_ms.saturating_sub(p.from) as f32 / until.saturating_sub(p.from).max(1) as f32).clamp(0., 1.)
        })
    }
    /// What was found to try: the ones that suit best what's liked, after those there were.
    pub fn tryouts_found(&mut self, mut lists: Vec<Vec<Track>>) {
        self.v.tryouts.loading = false;
        for list in &mut lists {
            list.retain(|t| !self.track_blocked(t));
        }
        let anew = std::mem::take(&mut self.v.tryouts.anew);
        // Asked for again, those there were don't come back at once.
        let there: HashSet<String> = self.v.tryouts.for_you.iter().map(youtube::song_key).collect();
        let found = self.choose_songs(&lists, &there, self.extra.clips.bold, MOST);
        let t = &mut self.v.tryouts;
        t.dry = if found.is_empty() { t.dry + 1 } else { 0 };
        if found.is_empty() {
            return;
        }
        if t.follows && t.source == 0 {
            t.queue.extend(found.iter().cloned());
        }
        let list = Arc::make_mut(&mut t.for_you);
        if anew {
            list.clear();
        }
        list.extend(found);
        ready::put_tryouts(list[list.len().saturating_sub(24)..].to_vec());
    }
    fn liked_songs(&mut self) -> Arc<Vec<Track>> {
        let route = Route::item(LIKED);
        let Some(page) = self.pages.get(&route).cloned() else {
            self.ensure(&route);
            return Arc::default();
        };
        let Page::List(l) = page.as_ref() else { return Arc::default() };
        let (at, mixed) = (Arc::as_ptr(&page) as usize, self.extra.clips.mixed);
        if (self.v.tryouts.liked.0, self.v.tryouts.liked.1) != (at, mixed) || self.v.tryouts.liked.2.is_empty() {
            let mut songs: Vec<Track> = l.tracks.iter().filter(|t| !self.track_blocked(t)).cloned().collect();
            if mixed {
                // The same order every time it's drawn, and another for each list.
                songs.sort_by_key(|t| {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (&t.uri, l.tracks.len(), self.v.tryouts.turn / 64).hash(&mut h);
                    h.finish()
                });
            }
            self.v.tryouts.liked = (at, mixed, Arc::new(songs));
        }
        self.v.tryouts.liked.2.clone()
    }
    /// Asks what goes well with what's playing, with what's liked most and with the last
    /// ones found, so there's always more.
    fn find_tryouts(&mut self) {
        if self.v.tryouts.loading || self.v.tryouts.dry > 4 {
            return;
        }
        let liked = self.liked_songs();
        let turn = self.v.tryouts.turn;
        let mut seeds: Vec<Track> = Vec::new();
        let mut add = |t: Option<Track>| {
            if let Some(t) = t.filter(|t| t.narration.is_none() && Service::of(&t.uri).is_some() && seeds.len() < 3 && !seeds.iter().any(|s| s.uri == t.uri)) {
                seeds.push(t);
            }
        };
        add(self.audio.now_playing.clone().filter(|_| turn == 0));
        add(self.v.heard.favorite(turn));
        // A step that shares nothing with the length goes over all of them.
        add((!liked.is_empty()).then(|| liked[(turn * 37 + turn / 3) % liked.len()].clone()));
        let found = &self.v.tryouts.for_you;
        add((!found.is_empty()).then(|| found[found.len() - 1 - (turn * 5) % found.len().min(20)].clone()));
        add(self.audio.now_playing.clone());
        if seeds.is_empty() {
            return;
        }
        let t = &mut self.v.tryouts;
        (t.asked, t.loading, t.turn) = (true, true, turn + 1);
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let lists = magic::recommended(jobs.api.clone(), seeds).await;
            jobs.send(Event::Tryouts(lists));
        });
    }
    /// How clips are heard.
    fn clip_options(&mut self, ui: &mut Ui) {
        let before = self.extra.clips.clone();
        let mut c = before.clone();
        let longs = [0, 10, 15, 30, 45];
        let mut at = longs.iter().position(|l| *l == c.long).unwrap_or(0);
        let mut quiet = !c.hard as usize;
        let mut mixed = c.mixed as usize;
        let mut whole = c.whole() as usize;
        let mut stop = (c.after == 2) as usize;
        let line = |ui: &mut Ui, name: &str, names: &[&str], v: &mut usize| {
            let b = self.setting(ui, name);
            ui.in_rect(name, b, |ui| ui.add(Segmented::new(v, names).width(b.width())));
        };
        line(ui, "Duración de cada una", &["Original", "10 s", "15 s", "30 s", "45 s"], &mut at);
        line(ui, "Cada canción", &["Su mejor momento", "Completa"], &mut whole);
        line(ui, "Al terminar", &["Siguiente", "Para"], &mut stop);
        line(ui, "Para ti", &["De todo", "Lo mío", "Nuevo"], &mut c.bold);
        line(ui, "Me gusta", &["En orden", "Mezcladas"], &mut mixed);
        line(ui, "Final", &["De golpe", "Suave"], &mut quiet);
        (c.long, c.hard, c.mixed) = (longs[at], quiet == 0, mixed == 1);
        if (whole == 1) != before.whole() {
            c.set_whole(whole == 1);
        }
        if stop != (before.after == 2) as usize {
            c.set_whole(whole == 1);
            c.after = stop * 2;
        }
        if c != before {
            let other = c.bold != before.bold;
            let turned = c.whole() != before.whole();
            self.extra.clips = c;
            self.save();
            if turned {
                self.whole_clip(whole == 1);
            }
            if other {
                (self.v.tryouts.anew, self.v.tryouts.dry) = (true, 0);
                self.find_tryouts();
            }
        }
        ui.space(12.);
    }

    pub fn moments_page(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let liked = self.liked_songs();
        if !self.v.tryouts.asked {
            if self.v.tryouts.for_you.is_empty() {
                let mut last = ready::get_tryouts();
                last.retain(|t| !self.track_blocked(t));
                self.v.tryouts.for_you = Arc::new(last);
            }
            self.find_tryouts();
        }
        let list = if self.v.tryouts.source == 0 { self.v.tryouts.for_you.clone() } else { liked };
        let on = self.clip_song();

        let a = row(ui, 66.);
        let time = ui.ctx.time;
        stars::Face::of(None).draw(&mut ui.painter(), vec2(a.left() + 16., a.top() + 20.), 26., 0.9, time);
        text(ui, sub(a, 40., 0., w - 40., 38.), "Shazam", 33., Weight::Bold, WHITE);
        text(ui, sub(a, 1., 45., w, 18.), "El mejor momento de cada canción, uno tras otro", 12.5, Weight::Medium, MUTED);

        if let Some(t) = on.clone().or_else(|| list.first().cloned()) {
            self.clip_card(ui, &t, on.is_some(), &list);
            ui.space(16.);
        }
        let a = row(ui, 40.);
        // Without room for their names, the buttons are only their signs.
        let phone = self.v.phone;
        let half = if phone { w - 100. } else { 210. };
        ui.in_rect("moments-source", sub(a, 0., 2., half, 36.), |ui| {
            ui.add(Segmented::new(&mut self.v.tryouts.source, &["Para ti", "Me gusta"]).width(half))
        });
        let open = self.v.tryouts.options;
        let pressed = if phone {
            icon(ui, "moments-options", sub(a, w - 38., 1., 38., 38.), Icon::Sliders, "Opciones", open)
        } else {
            pill(ui, "moments-options", sub(a, w - 122., 2., 122., 36.), "Opciones", Some(Icon::Sliders), open)
        };
        if pressed {
            self.v.tryouts.options = !open;
        }
        let others = self.v.tryouts.source == 0 && if phone {
            icon(ui, "moments-new", sub(a, w - 84., 1., 38., 38.), Icon::Repeat, "Otras", false)
        } else {
            pill(ui, "moments-new", sub(a, 222., 2., 112., 36.), "Otras", Some(Icon::Repeat), false)
        };
        if others {
            (self.v.tryouts.anew, self.v.tryouts.dry) = (true, 0);
            self.find_tryouts();
        }
        ui.space(12.);
        if open {
            self.clip_options(ui);
        }

        if list.is_empty() {
            if self.v.tryouts.source == 0 && self.v.tryouts.loading {
                empty(ui, Icon::Star, "Buscando canciones para ti", "Un momento.")
            } else if self.v.tryouts.source == 0 {
                empty(ui, Icon::Star, "Pon una canción", "Con ella buscamos otras parecidas para probar.")
            } else {
                empty(ui, Icon::Heart, "Aún no hay favoritas", "Las canciones que marques con el corazón aparecen aquí.")
            }
            return;
        }
        let cols = (((w + GAP) / (170. + GAP)) as usize).max(2);
        let tile = (w - GAP * (cols - 1) as f32) / cols as f32;
        let tall = tile + 52.;
        ui.spacing = 0.;
        let area = ui.allocate(vec2(w, list.len().div_ceil(cols) as f32 * (tall + GAP) + 8.));
        for (n, t) in list.iter().enumerate() {
            let b = rect(area.left() + (n % cols) as f32 * (tile + GAP), area.top() + (n / cols) as f32 * (tall + GAP), tile, tall);
            if !b.intersects(&ui.clip) {
                continue;
            }
            let this = on.as_ref().is_some_and(|o| o.uri == t.uri);
            let looking = this && self.v.best.as_ref().is_some_and(|p| p.looking);
            let mut pressed = false;
            let (r, _) = hit(ui, ("moment", &t.uri), b, &t.title);
            // The button lies over the tile and takes the pointer from it: being on the button
            // is being on the tile too, or it'd come and go without end.
            let spot = Rect::from_center_size(vec2(b.center().x, b.top() + 9. + (tile - 18.) * 0.5), vec2(56., 62.));
            let inside = r.hovered || ui.ctx.input.pointer.is_some_and(|p| spot.contains(p) && ui.clip.contains(p));
            let h = ui.ctx.animate_bool(r.id.with("inside"), inside, Tuning::SNAP).clamp(0., 1.);
            if inside {
                self.warm(ui.ctx, t);
                if !self.fingers() {
                    clip::hurry(&t.uri);
                }
            }
            self.v.right_targets.push((b, Menu::track(t.clone(), None)));
            let lit = b.translate(vec2(0., -3. * h));
            surface(ui, lit, 18., h + if this { 0.5 } else { 0. });
            let art = sub(lit, 9., 9., tile - 18., tile - 18.);
            self.cover(ui, art, &t.art, false, Icon::Music);
            self.ask_peak_idle(t);
            if this || h > 0.05 {
                let old = ui.opacity;
                ui.opacity *= if this { 1. } else { h };
                let c = art.center();
                pressed = self.clip_button(ui, ("moment-play", &t.uri), c, 25., this, looking);
                ui.opacity = old;
            }
            text(ui, sub(lit, 12., tile - 2., tile - 24., 22.), &t.title, 14.5, Weight::Semibold, if this { accent_color() } else { WHITE });
            text(ui, sub(lit, 12., tile + 21., tile - 24., 20.), &t.artist_names, 12., Weight::Regular, MUTED);
            if pressed || r.clicked() {
                self.clip_pressed(&list, t, this);
            }
        }
        // There's always more: it's looked for before the end is in sight.
        if self.v.tryouts.source == 0 {
            if area.bottom() < ui.clip.bottom() + 1_600. {
                self.find_tryouts();
            }
            if self.v.tryouts.loading {
                let a = row(ui, 54.);
                spinner(ui, a.center(), 1.);
            }
        }
    }
    pub fn clip_pressed(&mut self, list: &[Track], t: &Track, this: bool) {
        match this {
            true if self.v.best.as_ref().is_some_and(|p| p.looking) => self.end_clip(),
            true => self.toggle(),
            false => {
                self.v.tryouts.queue = list.to_vec();
                self.v.tryouts.follows = true;
                self.play_clip(t);
            }
        }
    }
    /// The button of a clip, with a ring that fills up as it goes by. Whether it was pressed:
    /// it lies over the cover, so a press on it never gets there.
    fn clip_button(&mut self, ui: &mut Ui, key: impl std::hash::Hash, c: Vec2, r: f32, this: bool, looking: bool) -> bool {
        use std::f32::consts::{FRAC_PI_2, TAU};
        let pressed = play(ui, key, Rect::from_center_size(c, vec2(r * 2., r * 2.)), this && self.audio.is_playing() && !looking, looking);
        if this && !looking {
            let done = self.clip_done();
            let mut p = ui.painter();
            p.arc(c, r + 5., 3.5, 0., TAU, Color::black(0.45), Color::black(0.45));
            if done > 0.002 {
                p.arc(c, r + 5., 3.5, -FRAC_PI_2, TAU * done, star_color(), star_color());
            }
            if self.audio.is_playing() {
                ui.ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        pressed
    }
    /// The clip that's on, large: its song, where its moment is and why, and the song's own shape.
    fn clip_card(&mut self, ui: &mut Ui, t: &Track, on: bool, list: &[Track]) {
        let w = ui.available_width();
        let slim = w < 640.;
        // On a phone what it can do has a line of its own, under the cover.
        let phone = self.v.phone;
        let tall = if phone { 214. } else if slim { 200. } else { 248. };
        let a = ui.allocate(vec2(w, tall));
        if !a.intersects(&ui.clip) {
            return;
        }
        surface(ui, a, 28., 0.2);
        self.ask_peak(t);
        let best = self.best_of(t);
        let face = stars::Face::of(self.my_star(&t.uri));
        let looking = self.v.best.as_ref().is_some_and(|p| p.looking);
        let side = if phone { 122. } else { tall - 36. };
        let art = sub(a, 18., 18., side, side);
        let tint = self.art.color(&t.art).map_or(accent_color(), look::light);
        ui.painter().shadow(art.expand(-14.), 26., 34., tint.fade(if on { 0.55 } else { 0.3 }));
        self.cover(ui, art, &t.art, false, Icon::Music);
        let (r, _) = hit(ui, "clip-cover", art, "Escuchar su mejor momento");
        let pressed = self.clip_button(ui, "clip-play", art.center(), if slim { 28. } else { 36. }, on, on && looking);
        if pressed || r.clicked() {
            self.clip_pressed(list, t, on);
        }
        self.v.right_targets.push((a, Menu::track(t.clone(), None)));

        let x = side + if phone { 32. } else { 42. };
        let room = w - x - if phone { 16. } else { 22. };
        let say = |b: &peaks::Best| {
            let who = match b.by {
                _ if b.mine => "la que pusiste tú",
                Some(By::Label) => "el que eligió su sello",
                Some(By::Ear) => "encontrado al escucharla",
                None => "su estribillo",
            };
            tf("Empieza en {time}  ·  {who}", &[("time", &format_ms(b.at)), ("who", tr(who))])
        };
        let line = best.as_ref().map_or(if peaks::known(&t.uri).is_some() { tr("Sin un momento claro").into() } else { tr("Buscando su mejor momento…").into() }, say);
        text(ui, sub(a, x, 24., room, 20.), &line, 13., Weight::Semibold, if best.is_some() { face.ink } else { MUTED });
        let big = if slim { 22. } else { 29. };
        text(ui, sub(a, x, 46., room, big + 11.), &t.title, big, Weight::Bold, WHITE);
        text(ui, sub(a, x, 57. + big, room, 22.), &t.artist_names, 14.5, Weight::Medium, MUTED);

        let y = a.bottom() - 18. - 38.;
        let shape = rect(a.left() + x, a.top() + 86. + big, room, if phone { 32. } else { (y - 14.) - (a.top() + 86. + big) });
        if shape.height() > 14. {
            let long = t.duration_ms.max(1) as f32;
            let place = |ms: u64| shape.left() + shape.width() * (ms as f32 / long).min(1.);
            let from = best.as_ref().map_or(shape.left(), |b| place(b.at));
            let here = on && !looking && self.current(&t.uri);
            let (r, _) = hit(ui, "clip-shape", shape, "Ir a esa parte");
            let pulled = if here { self.scrub(ui, &r, shape, t.duration_ms) } else { None };
            let now = match pulled {
                Some(k) => shape.left() + shape.width() * k,
                None if here => place(self.audio.position_ms),
                None => from,
            };
            let ink = accent_color();
            self.song_wave(ui, shape, t, |x| match () {
                // Also when it's taken to before its best moment: what sounds is always seen.
                _ if here && x <= now && (x >= from || now < from) => ink,
                _ if here && x <= now => ink.fade(0.5),
                _ if x < from => Color::white(0.18),
                _ => Color::white(0.42),
            });
            if let Some(b) = &best {
                peaks::start_mark(&mut ui.painter(), shape, from, place(b.at + b.long), &face);
            }
            if let Some(k) = pulled {
                peaks::told_time(ui, shape, now, (long * k) as u64);
            }
        }
        let mut x = a.left() + if phone { 18. } else { x };
        let (whole_w, all_w) = if phone { (w - 36. - 3. * 46. - 46., w - 36. - 2. * 46.) } else { (130., 168.) };
        let several = self.v.tryouts.queue.len() > 1;
        let whole_w = if phone && !several { whole_w + 46. } else { whole_w };
        let mut place = |w: f32| {
            let b = rect(x, y, w, 38.);
            x += w + 8.;
            b
        };
        if on {
            if several && icon(ui, "clip-next", place(38.), Icon::Forward, "El siguiente", false) {
                self.next_clip();
            }
            self.heart(ui, "clip-like", place(38.), t);
            self.keep_button(ui, "clip-keep", place(38.), t);
            let whole = self.extra.clips.whole();
            if pill(ui, "clip-whole", place(whole_w), "Completa", Some(if whole { Icon::Check } else { Icon::Close }), whole) {
                if !whole {
                    self.magic_clip(t, 1., true);
                }
                self.whole_clip(!whole);
            }
            let stop = if phone { icon(ui, "clip-stop", place(38.), Icon::Close, "Parar", false) } else { pill(ui, "clip-stop", place(96.), "Parar", Some(Icon::Pause), false) };
            if stop {
                self.end_clip();
            }
        } else if pill(ui, "clip-all", place(all_w), "Escuchar todos", Some(Icon::Play), true) {
            self.clip_pressed(list, t, false);
        } else {
            self.heart(ui, "clip-like", place(38.), t);
            self.keep_button(ui, "clip-keep", place(38.), t);
        }
    }
    /// Asks which list a song goes into.
    pub fn keep_button(&mut self, ui: &mut Ui, key: &str, a: Rect, t: &Track) {
        if !local_files::is_local_uri(&t.uri) && icon(ui, key, a, Icon::Plus, "Guardar en una playlist", false) {
            self.popup(ui.ctx, menus::Menu::Keep(Box::new(t.clone())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_clip_ends_softly_and_follows_the_listener() {
        let new = || Playing { looking: false, at: 60_123, long: 30_000, from: 60_123, until: 90_123, ..Playing::new("a") };
        let mut p = new();
        // The song before is still there while it loads.
        assert_eq!(step(&mut p, "b", 100_000, false, 200_000), Step::Wait);
        assert_eq!(step(&mut p, "a", 0, true, 200_000), Step::Wait);
        assert_eq!(step(&mut p, "a", 60_200, false, 200_000), Step::Wait);
        assert!(p.heard);
        p.seen = Some((89_000, Instant::now()));
        assert_eq!(step(&mut p, "a", 89_300, false, 200_000), Step::Fade(823));
        p.fading = Some(Instant::now());
        assert_eq!(step(&mut p, "a", 89_600, false, 200_000), Step::Wait);
        assert_eq!(step(&mut p, "a", 90_123, false, 200_000), Step::Next);
        // Moving through the song, even right past its end, is still hearing it.
        for (to, until) in [(70_000, 90_123), (91_000, 121_000), (10_000, 121_000), (190_000, 220_000)] {
            assert_eq!(step(&mut p, "a", to, false, 200_000), Step::Moved);
            p.moved(to);
            assert_eq!((p.from, p.until, p.fading), (to, until, None));
            assert_eq!(step(&mut p, "a", to + 200, false, 200_000), Step::Wait);
        }
        // Paused by hand as it goes quiet, it doesn't go on to the next one by itself.
        let mut q = Playing { heard: true, seen: Some((89_600, Instant::now())), fading: Some(Instant::now()), ..new() };
        assert!(q.stands("a", 89_600, true) && q.fading.is_none());
        assert!(q.stands("a", 89_600, true), "it waits for as long as it takes");
        assert!(!q.stands("a", 89_600, false));
        assert!(matches!(step(&mut q, "a", 89_650, false, 200_000), Step::Fade(_)));
        // Paused by its own fade, it goes on.
        q.fading = Instant::now().checked_sub(Duration::from_millis(900));
        assert!(!q.stands("a", 90_100, true));
        p.seen = Some((199_600, Instant::now()));
        assert!(matches!(step(&mut p, "a", 199_650, false, 200_000), Step::Fade(_)));
        assert_eq!(step(&mut p, "b", 0, false, 200_000), Step::Leave);
        // Whole, it only ends where the song does.
        let mut p = Playing { whole: true, ..new() };
        step(&mut p, "a", 60_200, false, 200_000);
        p.seen = Some((90_000, Instant::now()));
        assert_eq!(step(&mut p, "a", 90_200, false, 200_000), Step::Wait);
    }
}
