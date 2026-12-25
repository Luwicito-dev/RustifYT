use super::*;
mod both;
mod fresh;
mod only;
mod chat;
mod live;
mod own;
mod wish;
use wish::Asked;
pub use live::reason as why;
use rust_glass::geometry::{lerp, smoothstep};
use rustify_core::dj::{self, URI};
use std::f32::consts::TAU;

const MINT: Color = Color::hex(0x19e68c);
const ICE: Color = Color::hex(0xd2e6ff);
const BLUE: Color = Color::hex(0x2860ba);
pub const DEEP: Color = Color::hex(0x153f82);
const PICK: &str = "Let DJ pick";
const SEND_TIME: f64 = 0.48;
const SUGGESTIONS: &[&str] = &[
    "Más como esta",
    "Late night synthwave",
    "Algo más tranquilo",
    "Play my old favorites",
    "Más de este artista",
    "Con más energía",
    "Melodic techno for a morning workout",
    "Find new artists I might like",
    "Chill jazz for cooking",
];

/// The app's own understands more.
const OWN_SUGGESTIONS: &[&str] = &[
    "Pon Mi mezcla",
    "Más como esta",
    "Algo nuevo que se parezca a lo mío",
    "Play my old favorites",
    "Algo más tranquilo",
    "Guarda este set como playlist",
    "Con más energía",
    "Más de este artista",
    "Late night synthwave",
    "¿Por qué esta canción?",
    "Pon otra cosa",
    "Descarga este set",
    "Chill jazz for cooking",
    "Apágate en 30 minutos",
    "¿Qué sigue?",
];

enum Found {
    /// What it answers while it chooses.
    Said(String),
    /// What YouTube recommends with a page that's playing already.
    Later(both::Others),
    /// Spotify's, and what YouTube recommends with it.
    Page(dj::Page, both::Others),
    /// For the app's own DJ to choose among.
    Lists(Vec<Vec<Track>>),
}
struct Job {
    rx: mpsc::Receiver<Result<Found, &'static str>>,
    append: bool,
    revision: u64,
    task: tokio::task::JoinHandle<()>,
}

/// The set that began without waiting for YouTube's songs, which go in as they come.
struct Later {
    job: Job,
    page: Vec<Track>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort()
    }
}

#[derive(Clone, PartialEq)]
enum Feed {
    Line(String),
    Thinking,
}

pub struct PanelState {
    pub open: bool,
    pub editing: bool,
    /// What is pressed now was pressed outside the panel.
    pub outside: bool,
    pub anchor: Rect,
    pub bounds: Rect,
    /// Where the panel ends up once it has opened.
    pub place: Rect,
    pub draft: String,
    job: Option<Job>,
    applying: Option<(u64, Option<usize>)>,
    next: Option<dj::Cursor>,
    refill_for: Option<(u64, String)>,
    advance_from: Option<(String, usize)>,
    skip_pending: bool,
    segment: Option<usize>,
    prompt: String,
    old_prompt: Option<String>,
    prompt_at: f64,
    feed: Feed,
    old_feed: Option<Feed>,
    feed_at: f64,
    last_clip: String,
    /// The last thing it said only in writing.
    last_said: String,
    suggestion: usize,
    /// The last request, in case Spotify's DJ turns out not to be there for it.
    last: Option<String>,
    own: own::Own,
    later: Option<Later>,
    /// What it offered to put on and hasn't been answered: see `chat.rs`.
    offer: Option<Option<String>>,
    greeted: bool,
    /// What has sounded, the latest first, and what sets have had: see `fresh.rs`.
    passed: Vec<fresh::Name>,
    passed_uri: String,
    put: HashSet<fresh::Name>,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            open: false,
            editing: false,
            outside: false,
            anchor: Rect::default(),
            bounds: Rect::default(),
            place: Rect::default(),
            draft: String::new(),
            job: None,
            applying: None,
            next: None,
            refill_for: None,
            advance_from: None,
            skip_pending: false,
            segment: None,
            prompt: String::new(),
            old_prompt: None,
            prompt_at: -1.,
            feed: Feed::Line(tr("DJ X here. What can I play for you?").into()),
            old_feed: None,
            feed_at: -1.,
            last_clip: String::new(),
            last_said: String::new(),
            suggestion: 0,
            last: None,
            own: Default::default(),
            later: None,
            offer: None,
            greeted: false,
            passed: Vec::new(),
            passed_uri: String::new(),
            put: HashSet::new(),
        }
    }
}

impl PanelState {
    /// For the pictures: a set about `words`.
    #[cfg(test)]
    pub fn pretend(&mut self, words: &str) {
        self.own.asked = Asked::Words(words.into());
        (self.prompt, self.prompt_at, self.feed_at) = (format!("Ponme {words}"), 0., 0.);
        self.feed = Feed::Line(format!("Me pediste {words}. Vamos con ello."));
    }
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.applying.is_some()
    }
    pub(crate) fn waiting(&self) -> bool {
        matches!(self.applying, Some((_, None))) || self.job.as_ref().is_some_and(|j| !j.append)
    }
    pub fn cancel(&mut self) {
        if self.feed == Feed::Thinking {
            self.feed = Feed::Line(tr("Request canceled.").into());
            self.old_feed = None;
            self.feed_at = -1.;
        }
        self.job = None;
        self.later = None;
        self.applying = None;
        self.next = None;
        self.refill_for = None;
        self.advance_from = None;
        self.skip_pending = false;
        self.segment = None;
    }
    fn show_feed(&mut self, now: f64, feed: Feed) {
        if self.feed == feed {
            return;
        }
        self.old_feed = Some(std::mem::replace(&mut self.feed, feed));
        self.feed_at = now;
    }
    fn show_prompt(&mut self, now: f64, text: &str) {
        if text.is_empty() {
            return;
        }
        let old = std::mem::replace(&mut self.prompt, text.to_owned());
        self.old_prompt =
            (!old.is_empty() && now - self.prompt_at >= SEND_TIME * 0.8).then_some(old);
        self.prompt_at = now;
    }
    fn spoken(&mut self, now: f64, track: &Track) {
        if let Some(clip) = &track.narration {
            if track.uri != self.last_clip || self.feed == Feed::Thinking {
                self.show_feed(now, Feed::Line(clip.text.to_string()));
                self.last_clip = track.uri.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_an_in_flight_prompt_doesnt_flash_it_in_the_final_slot() {
        let mut panel = PanelState::default();
        panel.show_prompt(1., PICK);
        panel.show_prompt(2., "Morning jazz");
        assert_eq!(panel.old_prompt.as_deref(), Some(PICK));
        panel.show_prompt(2.1, "Late night jazz");
        assert!(panel.old_prompt.is_none());
        assert_eq!(panel.prompt, "Late night jazz");
        assert_eq!(panel.prompt_at, 2.1);
    }

    #[test]
    fn cancel_clears_thinking_and_keeps_draft() {
        let mut panel = PanelState {
            draft: "Next request".into(),
            applying: Some((1, None)),
            ..Default::default()
        };
        panel.show_feed(1., Feed::Thinking);
        assert!(panel.waiting());
        panel.cancel();
        assert!(!panel.busy() && panel.feed != Feed::Thinking);
        assert_eq!(panel.draft, "Next request");
    }
}

impl Desk {
    fn dj_load(&mut self, ctx: &mut Context, more: bool, prompt: Option<String>) {
        let cursor = if more { self.dj.next.clone() } else { None };
        if !more {
            if prompt
                .as_ref()
                .is_some_and(|p| p.chars().count() > 500 || p.chars().any(char::is_control))
            {
                self.dj.show_feed(
                    ctx.time,
                    Feed::Line(tr("Enter a request of up to 500 characters.").into()),
                );
                return;
            }
            self.dj
                .show_prompt(ctx.time, prompt.as_deref().unwrap_or(tr(PICK)));
            if prompt.is_some() {
                self.dj.draft.clear();
            }
            self.dj.show_feed(ctx.time, Feed::Thinking);
            self.v.pending_play = None;
            self.v.restore = None;
            self.dj.skip_pending = false;
            self.dj.advance_from = None;
            self.dj.last = prompt.clone();
        }
        self.dj.later = None;
        // It doesn't know what sounds here: it's told.
        let prompt = if self.dj_own() { prompt } else { prompt.map(|p| self.told(p)) };
        let voice = !self.extra.skip_dj_speech;
        let own = self.dj_own().then(|| self.own_search(more, prompt.as_deref()));
        let api = self.jobs.api.clone();
        let market = self.v.market.clone();
        let jobs = self.jobs.clone();
        // The set goes on being about what was asked.
        let asked = both::words(self.dj.last.as_deref());
        let (tx, rx) = mpsc::channel();
        let task = tokio::spawn(async move {
            if let Some(search) = own {
                let _ = tx.send(Ok(Found::Lists(search.await)));
                return;
            }
            // Looked for meanwhile, not to make it wait.
            let said = asked.map(|w| {
                let words = w.clone();
                (w, tokio::spawn(async move { own::there(&jobs, &words).await }))
            });
            let result = tokio::time::timeout(Duration::from_secs(40), async {
                if let Some(page) = cursor {
                    page.load(&api, voice).await
                } else if let Some(q) = prompt {
                    dj::request(&api, &market, &q, voice, |s| drop(tx.send(Ok(Found::Said(s.to_owned()))))).await
                } else {
                    dj::start(&api, voice).await
                }
            })
            .await
            .unwrap_or(Err(tr("Spotify DJ timed out. Try again.")));
            let result = match result {
                Ok(page) if more => {
                    let others = both::others(api, &page.tracks, said, both::LATER).await;
                    Ok(Found::Page(page, others))
                }
                // The music doesn't wait.
                Ok(page) => {
                    let tracks = page.tracks.clone();
                    let _ = tx.send(Ok(Found::Page(page, Default::default())));
                    Ok(Found::Later(both::others(api, &tracks, said, both::LATER).await))
                }
                Err(e) => Err(e),
            };
            let _ = tx.send(result);
        });
        let revision = self
            .dj
            .applying
            .map_or(self.audio.context_revision, |(n, _)| n.wrapping_add(1));
        self.dj.job = Some(Job {
            rx,
            append: more,
            revision,
            task,
        });
    }

    pub fn dj_tick(&mut self, ctx: &mut Context) {
        self.own_fetched(ctx);
        self.dj_passed();
        let active = self.remote_target().is_none() && self.audio.context_uri == URI;
        if self.local.empty_next_serial != self.v.empty_next_serial {
            self.v.empty_next_serial = self.local.empty_next_serial;
            if active {
                let current = self
                    .audio
                    .now_playing
                    .as_ref()
                    .map(|t| (t.uri.clone(), self.audio.context_index));
                if !self.dj.waiting() && current.is_some() {
                    self.dj.advance_from = current.clone();
                    self.dj.refill_for = current.map(|(uri, _)| (self.audio.context_revision, uri));
                    self.dj_load(ctx, true, None);
                } else if self.dj.waiting() {
                    self.dj.advance_from = current;
                }
                ctx.toast(Some(Icon::Info), tr("Loading more music from DJ…"));
            } else if self.remote_target().is_none() {
                ctx.toast(Some(Icon::Info), tr("No more tracks in the queue."));
            }
        }
        // A fade can leave the previous queue visible for several UI frames.
        if let Some((revision, added)) = self.dj.applying {
            if revision == self.audio.context_revision {
                return;
            }
            self.dj.applying = None;
            if !active || self.audio.context_revision != revision.wrapping_add(1) {
                self.dj.cancel();
                return;
            }
            self.dj.segment = added.map(|n| self.audio.context_len.saturating_sub(n));
            if let Some((uri, index)) = self.dj.advance_from.take() {
                // A track that ended while the page loaded is already advancing
                // inside the player; only skip here if the current track is still playing.
                if self.audio.context_index == index
                    && self
                        .audio
                        .now_playing
                        .as_ref()
                        .is_some_and(|t| t.uri == uri)
                {
                    if self.audio.upcoming.is_empty() {
                        ctx.toast(Some(Icon::Info), tr("DJ found no playable tracks."));
                    } else {
                        self.player.next();
                    }
                }
            }
        }
        if active && !self.dj.waiting() {
            if let Some(t) = self.audio.now_playing.as_ref() {
                self.dj.spoken(ctx.time, t)
            }
            if let Some((uri, words)) = self.audio.dj_says.as_ref().filter(|(uri, _)| *uri != self.dj.last_said && *uri != self.dj.last_clip) {
                self.dj.last_said.clone_from(uri);
                self.dj.show_feed(ctx.time, Feed::Line(words.to_string()));
            }
            // Asked without voice, and now it's wanted.
            if !self.extra.skip_dj_speech {
                for clip in self.audio.upcoming.iter().filter_map(|u| u.track.narration.as_ref()).filter(|c| c.wants_voice()) {
                    let (api, clip) = (self.jobs.api.clone(), clip.clone());
                    tokio::spawn(async move { clip.speak(&api).await });
                }
            }
            self.own_says(ctx.time);
        }
        self.dj_weave(ctx);
        if let Some(job) = &self.dj.job {
            if job.revision != self.audio.context_revision || (job.append && !active) {
                self.dj.cancel();
                return;
            }
            let result = match job.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(tr("DJ stopped responding. Try again.")),
            };
            let append = job.append;
            let revision = job.revision;
            if let Ok(Found::Said(s)) = result {
                self.dj.show_feed(ctx.time, Feed::Line(s));
                return ctx.request_repaint();
            }
            let job = self.dj.job.take();
            let result = match result {
                Ok(Found::Said(_) | Found::Later(_)) => return,
                Ok(Found::Page(mut page, others)) => {
                    page.tracks = self.fresh_page(page.tracks, append);
                    self.both_set(&mut page.tracks, others, append);
                    if !append {
                        self.dj.later = job.map(|job| Later { job, page: page.tracks.clone() });
                    }
                    Ok(page)
                }
                Ok(Found::Lists(lists)) => {
                    let tracks = self.own_set(lists);
                    if tracks.is_empty() {
                        Err(if self.dj.own.asked == Asked::Mix && !append { own::EMPTY } else { own::NOTHING })
                    } else {
                        if !append {
                            let hello = self.own_hello(&tracks[0]);
                            self.dj.own.why.insert(magic::key(&tracks[0]), hello);
                        }
                        Ok(dj::Page { tracks, next: None, missed_voice: false })
                    }
                }
                Err(e) => Err(e),
            };
            match result {
                Ok(page) => {
                    self.dj.applying = Some((revision, append.then_some(page.tracks.len())));
                    self.dj.next = page.next;
                    self.dj.refill_for = None;
                    let own = self.dj_own();
                    self.player.send(PlayerCommand::SkipDjSpeech(self.extra.skip_dj_speech));
                    if page.missed_voice && !self.extra.skip_dj_speech {
                        ctx.toast(
                            Some(Icon::Info),
                            tr("Some DJ speech is unavailable. Music will continue."),
                        )
                    }
                    if append {
                        self.player.send(PlayerCommand::AppendDj {
                            revision,
                            tracks: page.tracks,
                        });
                    } else {
                        self.v.started = true;
                        self.dj.segment = None;
                        if self.extra.skip_dj_speech {
                            if let Some(t) = page.tracks.iter().find(|t| t.narration.is_some()) {
                                self.dj.spoken(ctx.time, t);
                            }
                        }
                        if page.tracks.first().is_some_and(|t| t.narration.is_none()) {
                            self.dj
                                .show_feed(ctx.time, Feed::Line(tr("Your set is ready.").into()));
                        }
                        self.player.play_context(
                            if own { "DJ".into() } else { tr("Spotify DJ").into() },
                            URI.into(),
                            page.tracks,
                            0,
                        );
                    }
                }
                Err(e) => {
                    if append {
                        self.dj.next = None
                    }
                    if e == dj::UNAVAILABLE {
                        // The app's own does it.
                        self.set_dj_access(false);
                        if !append {
                            let last = self.dj.last.take();
                            self.dj_load(ctx, false, last);
                            return;
                        }
                    }
                    self.dj.show_feed(ctx.time, Feed::Line(e.to_owned()));
                    self.dj.skip_pending = false;
                    self.dj.advance_from = None;
                    if !self.dj.open {
                        ctx.toast(Some(Icon::Warning), e)
                    }
                }
            }
            return;
        }
        if !active {
            self.dj.cancel();
            return;
        }
        if self.dj.skip_pending
            && self
                .audio
                .upcoming
                .iter()
                .any(|u| u.track.narration.is_none())
        {
            self.dj.skip_pending = false;
            if self
                .audio
                .now_playing
                .as_ref()
                .is_some_and(|t| t.narration.is_some())
            {
                self.dj_skip_speech(ctx)
            }
        }
        // A transferred DJ queue has no local page cursor. Start one continuation
        // when it runs out, keeping the current track and any transferred songs.
        let current = self
            .audio
            .now_playing
            .as_ref()
            .map(|t| t.uri.clone())
            .unwrap_or_default();
        if self.dj.refill_for.as_ref().is_some_and(|(revision, uri)| {
            *revision != self.audio.context_revision || *uri != current
        }) {
            self.dj.refill_for = None;
        }
        let low = self
            .audio
            .context_len
            .saturating_sub(self.audio.context_index)
            <= 7;
        let left = self.audio.upcoming.len();
        if self.dj.next.is_some() && self.audio.playing && low {
            self.dj_load(ctx, true, None);
        } else if self.dj_own() && self.audio.playing && left < 4 && self.dj.refill_for.is_none() {
            self.dj.refill_for = Some((self.audio.context_revision, current));
            self.dj_load(ctx, true, None);
        } else if self.dj.next.is_none()
            && self.dj.advance_from.is_none()
            && !self.dj.waiting()
            && !self.audio.paused
            && !self.audio.audio_loading
            && self.audio.now_playing.is_some()
            && self.audio.upcoming.is_empty()
            && self.dj.refill_for.is_none()
        {
            self.dj.refill_for = Some((self.audio.context_revision, current));
            self.dj_load(ctx, true, None);
        }
    }
    pub fn set_dj_access(&mut self, allowed: bool) {
        if self.dj_access == Some(allowed) {
            return;
        }
        self.dj_access = Some(allowed);
        self.extra.dj_access = Some(allowed);
        self.save();
    }
    /// YouTube's songs go into the set that's playing, from the second song on.
    fn dj_weave(&mut self, ctx: &mut Context) {
        let Some(later) = &self.dj.later else { return };
        if self.audio.context_uri != URI || self.audio.context_revision != later.job.revision.wrapping_add(1) {
            self.dj.later = None;
            return;
        }
        let Ok(found) = later.job.rx.try_recv() else { return ctx.request_repaint_after(Duration::from_millis(250)) };
        let Some(later) = self.dj.later.take() else { return };
        // What sounds and what's next are ready already.
        let after = self.audio.context_index + 1;
        if let (Ok(Found::Later(others)), Some(rest)) = (found, later.page.get(after + 1..).filter(|r| !r.is_empty())) {
            let mut rest = rest.to_vec();
            self.both_set(&mut rest, others, true);
            self.player.send(PlayerCommand::WeaveDj { revision: self.audio.context_revision, after, tracks: rest });
        }
    }
    pub fn open_dj(&mut self) {
        if !self.dj.open && !self.dj_own() && !cfg!(test) {
            let (api, market) = (self.jobs.api.clone(), self.v.market.clone());
            tokio::spawn(async move { dj::warm(&api, &market).await });
        }
        self.dj.open = true;
        if !cfg!(test) {
            self.dj_greet(self.v.felt_at);
        }
        self.v.search_history_open = false;
        self.v.menu = None;
    }
    fn dj_close(&mut self) {
        self.dj.open = false;
        self.dj.editing = false;
    }
    pub fn dj_escape(&mut self, ctx: &mut Context) {
        self.dj_close();
        ctx.set_focus(None);
    }
    pub fn dj_skip_speech(&mut self, ctx: &mut Context) {
        if let Some(i) = self
            .audio
            .upcoming
            .iter()
            .position(|u| u.track.narration.is_none())
        {
            self.player.play_upcoming(i)
        } else if self.dj.job.is_some() || self.dj.applying.is_some() || self.dj.next.is_some() {
            self.dj.skip_pending = true;
            if self.dj.job.is_none() && self.dj.applying.is_none() {
                self.dj_load(ctx, true, None)
            }
        } else {
            self.dj_load(ctx, false, None)
        }
    }
    pub fn dj_pick(&mut self, ctx: &mut Context) {
        if self.dj.waiting() {
            return;
        }
        if let Some(segment) = self
            .dj
            .segment
            .filter(|i| self.audio.context_uri == URI && *i > self.audio.context_index)
        {
            if let Some(index) = self.audio.upcoming.iter().position(
                |u| matches!(u.source,rustify_player::UpcomingSource::Context(n) if n>=segment),
            ) {
                let voice = self
                    .audio
                    .upcoming
                    .get(index)
                    .is_some_and(|u| u.track.narration.is_some());
                self.dj.show_prompt(ctx.time, tr(PICK));
                self.dj.show_feed(
                    ctx.time,
                    if voice {
                        Feed::Thinking
                    } else {
                        Feed::Line(tr("Your set is ready.").into())
                    },
                );
                self.player.play_upcoming(index);
                return;
            }
        }
        self.dj_load(ctx, false, None)
    }
    pub fn dj_button(&mut self, a: Rect) {
        self.dj.anchor = a.shrink(2.);
    }
    pub fn dj_panel(&mut self, ctx: &mut Context) {
        let own = self.dj_own();
        let name = if own { "DJ" } else { tr("Spotify DJ") };
        // Until something is said, the greeting is that of who's there, in the language there is.
        if self.dj.feed_at < 0. {
            let hello = tr(if own { own::HELLO } else { "DJ X here. What can I play for you?" });
            if !matches!(&self.dj.feed, Feed::Line(s) if s == hello) {
                self.dj.feed = Feed::Line(hello.into());
            }
        }
        // Over the whole player there's no place for it to wait in.
        if self.v.phone && (self.v.expanded || self.v.pane != Pane::None) && !self.dj.open {
            return;
        }
        let id = Id::new("dj-chat");
        let t = if self.extra.reduce {
            self.dj.open as u8 as f32
        } else {
            let tuning = if self.dj.open {
                Tuning::new(0.60, 0.88)
            } else {
                Tuning::new(0.48, 0.90)
            };
            ctx.animate_bool(id.with("split"), self.dj.open, tuning)
                .clamp(0., 1.)
        };
        let mut home = self.dj.anchor;
        let keys = phone::edges(ctx).keyboard;
        if self.v.phone && keys > 0. {
            home = home.translate(vec2(0., ctx.screen.bottom() - keys + 34. - home.center().y));
        }
        let layer = ctx.layer(id, Order::Popover);
        let w = 452f32.min(ctx.screen.width() - 20.);
        let h = (ctx.screen.height() - 171.).clamp(340., 404.);
        let x = (home.center().x - w * 0.5).clamp(10., (ctx.screen.right() - w - 10.).max(10.));
        let target = rect(x, home.center().y - if self.v.phone { 42. } else { 62. } - h, w, h);
        let spread = smoothstep(0.14, 1., t);
        let seed = home.width() * 0.5;
        let size = Vec2::splat(seed).lerp(vec2(w, h), spread);
        let bottom = lerp(
            home.center().y + seed * 0.5,
            home.top() - 3.,
            smoothstep(0., 0.38, t),
        ) - (home.top() - 3. - target.bottom()) * smoothstep(0.38, 1., t);
        let a = rect(
            lerp(home.center().x, target.center().x, spread) - size.x / 2.,
            bottom - size.y,
            size.x,
            size.y,
        );
        if self.dj.open {
            self.dj.bounds = a;
            self.dj.place = target;
        }
        let radius = (30. + 26. * (1. - spread)).min(size.y * 0.5);
        let anchor = Color::hex(0x095bb5).fade(0.88);
        let tint = anchor.lerp(BLUE.fade(0.62), smoothstep(0.22, 0.55, t));
        let mut shapes = vec![GlassShape::new(home, Corner::Capsule).tint(Some(anchor))];
        if t > 0. {
            shapes.push(GlassShape::new(a, radius).tint(Some(tint)));
        }
        // Keep a neck rooted at the lower edge even when the panel is clamped
        // off-center. Retract its tip into the panel during the last few pixels.
        let pull = smoothstep(0.82, 1., t);
        let fuse = 24. * smoothstep(0., 0.32, t) * (1. - pull);
        if t > 0.38 && t < 1. {
            let x = home.center().x.clamp(a.left() + radius, (a.right() - radius).max(a.left() + radius));
            let width = lerp(10., 19., smoothstep(0.38, 0.65, t)) * (1. - 0.75 * pull);
            let reach = smoothstep(0.38, 0.52, t) * (1. - smoothstep(0.9, 1., t));
            let tip = lerp(bottom - 26., home.top() + 2., reach);
            let top = bottom - 38.;
            let neck = rect(x - width * 0.5, top, width, tip - top);
            shapes.push(GlassShape::new(neck, Corner::Capsule).tint(Some(tint)));
        }
        let mut glass = Glass::group(shapes, ctx.theme.regular).fuse(fuse);
        ctx.prepare_glass(id, &mut glass, false);
        let mut ui = Ui::new(ctx, layer, id, a);
        ui.surface = Surface::Glass { dark: 1. };
        ui.painter().glass(&glass);
        let speaking = self
            .audio
            .now_playing
            .as_ref()
            .is_some_and(|t| t.narration.is_some());
        let live = speaking && self.audio.is_playing();
        let level = ui.ctx.animate(
            id.with("voice"),
            if speaking && !self.extra.reduce {
                self.audio.dj_level
            } else {
                0.
            },
            Tuning::new(0.095, 1.),
        );
        if !self.extra.reduce && (live || self.dj.waiting()) {
            ui.ctx.request_repaint_after(Duration::from_millis(32));
        }
        let motion = if self.extra.reduce {
            0.
        } else if self.dj.waiting() {
            ui.ctx.time as f32
        } else if speaking {
            self.audio.position_ms as f32 / 1000.
        } else {
            0.
        };
        // The bottom of the layout contains the dark input well. Never let
        // it paint through the seed while it is still inside the DJ button.
        if bottom < home.top() {
            ui.interact(id.with("block"), a, Sense::Hover);
            ui.opacity = smoothstep(0., 9., home.top() - bottom);
            ui.painter().gradient(
                a,
                radius,
                BLUE.fade(0.3 * spread),
                Color::hex(0x1e4f9b).fade(0.6 * spread),
                vec2(0.24, 1.),
            );
            // The content is already laid out inside the liquid; the moving glass
            // outline reveals it instead of crossfading the whole panel in.
            let mask =
                ui.painter()
                    .add_mask(a, radius, false, rust_glass::paint::Feather::default());
            ui.mask = mask;
            ui.enabled = true;
            ui.clip = a.shrink(4.);
            let area = rect(a.center().x - w / 2., a.bottom() - h, w, h);
            let head = sub(area, 18., 13., w - 36., 36.);
            jellyfish(
                &mut ui,
                vec2(head.left() + 18., head.center().y),
                31.,
                motion,
                level,
            );
            text(
                &mut ui,
                sub(head, 44., 0., 86., 36.),
                if own { "DJ" } else { tr("DJ X") },
                17.,
                Weight::Bold,
                WHITE,
            );
            if !own {
            let label = tr("Skip speech");
            // As wide as it needs, up to its name.
            let long = (ui.ctx.measure(label, 15., Weight::Medium).x + 2.).min(150.);
            let row = sub(head, head.width() - 139. - long, 0., long + 85., 36.);
            let caption = sub(row, 0., 0., long + 29., 36.);
            let on = if self.extra.skip_dj_speech { "Sí" } else { "No" };
            text(&mut ui, sub(caption, 0., 0., long, 36.), label, 15., Weight::Medium, WHITE);
            text(&mut ui, sub(caption, long + 5., 0., 24., 36.), tr(on), 15., Weight::Bold, if self.extra.skip_dj_speech { MINT } else { ICE });
            let clicked = hit(&mut ui, "auto-label", caption, label).0.clicked();
            if clicked {
                self.extra.skip_dj_speech = !self.extra.skip_dj_speech;
            }
            let toggle = ui.in_rect("auto", sub(row, long + 34., 4.5, 51., 27.), |ui| {
                ui.add(
                    Toggle::new(&mut self.extra.skip_dj_speech)
                        .tint(MINT)
                        .scale(0.85),
                )
            });
            ui.ctx.access_label(toggle.id, label);
            if clicked || toggle.changed() {
                if self.extra.skip_dj_speech && speaking {
                    self.dj_skip_speech(ui.ctx)
                }
                self.player
                    .send(PlayerCommand::SkipDjSpeech(self.extra.skip_dj_speech));
                self.save();
            }
            }
            if icon(
                &mut ui,
                "fold",
                sub(head, head.width() - 36., 0., 36., 36.),
                Icon::ChevronDown,
                tr("Collapse DJ"),
                false,
            ) {
                self.dj_escape(ui.ctx)
            }
            let mut chat = sub(area, 20., 58., w - 40., h - 221.);
            // What it's doing, always in sight.
            if own && self.audio.context_uri == URI && !self.dj.waiting() {
                let asked = &self.dj.own.asked;
                let line = asked.label();
                let wide = (ui.ctx.measure(&line, 13., Weight::Semibold).x + 40.).min(chat.width());
                let b = sub(chat, 0., 0., wide, 26.);
                ui.painter().fill(b, Corner::Capsule, Color::white(0.1));
                ui.painter().icon(vec2(b.left() + 16., b.center().y), 14., asked.icon(), MINT);
                text(&mut ui, sub(b, 28., 0., wide - 38., 26.), &line, 13., Weight::Semibold, ICE);
                chat = sub(chat, 0., 32., chat.width(), chat.height() - 32.);
            }
            let actions = sub(area, 18., h - 151., w - 36., 70.);
            self.dj_actions(&mut ui, actions, speaking);
            let input = sub(area, 12., h - 66., w - 24., 54.);
            let send = sub(input, input.width() - 47., 7., 40., 40.);
            self.dj_input(&mut ui, input, send);
            self.dj_messages(&mut ui, chat, send.center());
            if !self.dj.open {
                // Content stays fully painted while the liquid recedes, but
                // blocks its own widgets so a hidden control cannot fire.
                ui.interact(id.with("closing"), a, Sense::Hover);
            }
        }
        // The anchor is the topmost, stable hit on the DJ layer. This keeps
        // rapid open/close clicks reliable throughout the liquid motion.
        ui.enabled = true;
        ui.clip = Rect::EVERYTHING;
        ui.mask = 0;
        ui.opacity = 1.;
        let (r, hov) = hit(&mut ui, "dj", home, name);
        let down = press(&mut ui, &r);
        let visual = home.shrink(down * 2.);
        ui.painter().gradient(
            visual,
            Corner::Capsule,
            Color::hex(0x398dff).fade(0.36),
            Color::hex(0x0350aa).fade(0.55),
            vec2(0.3, 1.),
        );
        if hov > 0.002 {
            ui.painter()
                .fill(visual, Corner::Capsule, Color::white(0.09 * hov));
        }
        jellyfish(
            &mut ui,
            visual.center(),
            visual.width() * 0.74,
            motion,
            level,
        );
        if r.hovered && !self.dj.open {
            tooltip(ui.ctx, r.id, home, name);
        }
        if r.clicked() {
            if self.dj.open {
                self.dj_escape(ui.ctx)
            } else {
                ui.ctx.set_focus(None);
                self.open_dj()
            }
        }
    }
    fn dj_messages(&mut self, ui: &mut Ui, a: Rect, origin: Vec2) {
        let now = ui.ctx.time;
        let reduce = ui.ctx.theme.reduce_motion;
        let duration = if reduce { 0.12 } else { SEND_TIME };
        let prompt_x = if self.dj.prompt_at < 0. {
            1.
        } else {
            ((now - self.dj.prompt_at) / duration).clamp(0., 1.) as f32
        };
        let feed_x = if reduce || self.dj.feed_at < 0. {
            1.
        } else {
            ((now - self.dj.feed_at) / 0.38).clamp(0., 1.) as f32
        };
        let prompt_out = smoothstep(0., if reduce { 0.5 } else { 0.32 }, prompt_x);
        let feed_out = smoothstep(0., 0.30, feed_x);
        let feed_in = if self.dj.feed_at < 0. {
            1.
        } else {
            smoothstep(0.06, 0.58, feed_x)
        };
        if prompt_x < 1. || feed_x < 1. {
            ui.ctx.request_repaint();
        }
        if !reduce && matches!(self.dj.feed, Feed::Thinking) {
            ui.ctx.request_repaint_after(Duration::from_millis(16));
        }
        let has_prompt = !self.dj.prompt.is_empty() || self.dj.old_prompt.is_some();
        let prompt_y = if has_prompt { 42. } else { 0. };
        ui.in_rect("messages", a, |ui| {
            ui.clip = ui.clip.intersect(a);
            let reply = sub(a, 0., prompt_y, a.width(), a.height() - prompt_y);
            if feed_out < 1. {
                if let Some(old) = &self.dj.old_feed {
                    draw_feed(ui, reply, old, 1. - feed_out, -10. * feed_out, now, reduce);
                }
            }
            draw_feed(
                ui,
                reply,
                &self.dj.feed,
                feed_in,
                12. * (1. - feed_in),
                now,
                reduce,
            );
        });
        // Paint above the input and action cards, still inside the panel mask.
        let slot = sub(a, 0., 1., a.width(), 36.);
        if prompt_out >= 1. {
            self.dj.old_prompt = None;
        } else if let Some(old) = &self.dj.old_prompt {
            let offset = if reduce { 0. } else { -7. * prompt_out };
            draw_prompt(
                ui,
                slot.translate(vec2(0., offset)),
                old,
                origin,
                1.,
                1. - prompt_out,
            );
        }
        if !self.dj.prompt.is_empty() {
            let (flight, alpha) = if reduce {
                (1., smoothstep(0.35, 1., prompt_x))
            } else {
                (prompt_x, smoothstep(0., 0.12, prompt_x))
            };
            draw_prompt(ui, slot, &self.dj.prompt, origin, flight, alpha);
        }
        if reduce || feed_x >= 1. {
            self.dj.old_feed = None;
        }
    }
    fn dj_actions(&mut self, ui: &mut Ui, a: Rect, speaking: bool) {
        let first = sub(a, 0., 0., 121., a.height());
        let own = self.dj_own();
        let all = if own { OWN_SUGGESTIONS } else { SUGGESTIONS };
        let skip = speaking && !self.extra.skip_dj_speech;
        let label = if skip { tr("Skip speech") } else { tr(PICK) };
        let (r, hover) = hit(ui, "pick", first, label);
        let d = press(ui, &r);
        ui.painter().fill(
            first.shrink(d * 2.),
            16.,
            Color::white(0.135 + hover * 0.09),
        );
        jellyfish(ui, vec2(first.center().x, first.top() + 21.), 23., 0., 0.);
        center(
            ui,
            sub(first, 0., 37., 121., 24.),
            label,
            14.,
            Weight::Bold,
            WHITE,
        );
        if r.clicked() {
            if skip {
                self.dj_skip_speech(ui.ctx)
            } else {
                self.dj_pick(ui.ctx)
            }
        }
        let next = sub(a, a.width() - 35., 16., 36., 38.);
        if icon(
            ui,
            "suggestions",
            next,
            Icon::ChevronRight,
            tr("More requests"),
            false,
        ) {
            self.dj.suggestion = (self.dj.suggestion + 1) % all.len();
        }
        let card = sub(a, 131., 0., a.width() - 170., a.height());
        let raw = all[self.dj.suggestion % all.len()];
        let query = tr(raw);
        let (r, h) = hit(ui, ("suggestion", self.dj.suggestion), card, query);
        let ease = ui.ctx.animate_bool(
            ui.make_id(("suggest", self.dj.suggestion)),
            true,
            Tuning::SMOOTH,
        );
        ui.painter().fill(card, 16., Color::white(0.035 + h * 0.08));
        ui.painter()
            .stroke(card, 16., 1., Color::white(0.24 + h * 0.16));
        let layout = ui.layout_text(
            query,
            &TextStyle::new(15.)
                .weight(Weight::Medium)
                .wrap(card.width() - 28.),
        );
        ui.painter().text(
            vec2(
                (card.left() + 14. + (1. - ease) * 10.).round(),
                (card.center().y - layout.size.y / 2.).round(),
            ),
            &layout,
            ICE,
        );
        if r.clicked() && !self.dj.waiting() {
            self.dj_ask(ui.ctx, query.into())
        }
    }
    fn dj_input(&mut self, ui: &mut Ui, a: Rect, button: Rect) {
        let busy = self.dj.waiting();
        let enter = self.dj.open
            && self.dj.editing
            && !busy
            && ui.ctx.input.key(Key::Enter)
            && ui.ctx.input.preedit.is_none();
        ui.painter().fill(a, Corner::Capsule, DEEP.fade(0.96));
        let height = ui.ctx.theme.control_height;
        let ear = self.can_hear() && !busy;
        let field = sub(a, 7., (a.height() - height) * 0.5, a.width() - if ear { 103. } else { 61. }, height);
        if ear {
            self.mic_button(ui, Rect::from_center_size(button.center() - vec2(button.width() * 0.5 + 24., 0.), vec2(34., 34.)), Ear::Dj);
        }
        let hint = if self.v.mic.ear == Some(Ear::Dj) { "Escuchando…" } else { tr("Ask DJ for music…") };
        let accent = ui.ctx.theme.accent;
        ui.ctx.theme.accent = MINT;
        let r = ui.in_rect("prompt", field, |ui| {
            ui.add(
                TextEdit::new(&mut self.dj.draft)
                    .hint(hint)
                    .width(field.width()),
            )
        });
        ui.ctx.theme.accent = accent;
        self.dj.editing = self.dj.open && r.focused;
        let ready = !busy && !self.dj.draft.trim().is_empty();
        let t = ui
            .ctx
            .animate_bool(ui.make_id("to-send"), ready, Tuning::new(0.18, 0.87))
            .clamp(0., 1.);
        let label = if busy {
            tr("DJ is choosing music")
        } else {
            tr("Send request")
        };
        let (r, h) = hit(ui, "action", button, label);
        let d = press(ui, &r);
        let b = button.expand((h - 2. * d) * t);
        if busy {
            ui.painter().fill(b, Corner::Capsule, Color::white(0.15));
            ui.painter()
                .stroke(b, Corner::Capsule, 1., Color::white(0.16));
            let c = b.center();
            let spin = if ui.ctx.theme.reduce_motion {
                0.
            } else {
                ((ui.ctx.time * 1.65) % 1.) as f32 * TAU
            };
            ui.painter()
                .arc(c, 9.5, 2.4, 0., TAU, Color::white(0.16), Color::white(0.16));
            ui.painter()
                .arc(c, 9.5, 2.4, spin, 1.85, MINT, Color::hex(0xc1e7ff));
        } else {
            ui.painter()
                .fill(b, Corner::Capsule, Color::white(0.18).lerp(MINT, t));
            ui.painter().icon(
                b.center(),
                21. + h * t,
                Icon::ArrowUp,
                Color::white(0.65).lerp(DEEP, t),
            );
        }
        if ready && (enter || r.clicked()) {
            let said = self.dj.draft.trim().to_owned();
            self.dj_ask(ui.ctx, said);
        } else if r.hovered && (ready || busy) {
            tooltip(ui.ctx, r.id, button, label)
        }
    }
    /// Closes the panel when a click lands outside it. The click that hit a
    /// player control is allowed to complete first.
    pub fn dj_dismiss(&mut self, ctx: &mut Context) {
        // Where it was pressed counts: the keyboard moves the panel while a finger is down.
        if ctx.input.pressed {
            let p = ctx.input.press_origin;
            self.dj.outside = !self.dj.bounds.contains(p) && !self.dj.anchor.contains(p);
        }
        if self.dj.open
            && ctx.input.released
            && std::mem::take(&mut self.dj.outside)
            && ctx
                .input
                .pointer
                .is_some_and(|p| !self.dj.bounds.contains(p) && !self.dj.anchor.contains(p))
        {
            self.dj_close()
        }
    }
}

fn draw_prompt(ui: &mut Ui, area: Rect, s: &str, origin: Vec2, t: f32, alpha: f32) {
    if alpha <= 0.002 || area.width() < 1. {
        return;
    }
    let style = TextStyle::new(15.).weight(Weight::Medium);
    let layout = ui.layout_text(s, &style);
    let width = (layout.size.x.ceil() + 30.).clamp(44., (area.width() - 42.).max(44.));
    let rise = 1. - (1. - smoothstep(0., 0.84, t)).powi(2);
    let open = smoothstep(0.24, 0.81, t);
    let bounce = smoothstep(0.56, 0.76, t) * (1. - smoothstep(0.76, 1., t));
    let w = lerp(18., width, open) + 5. * bounce;
    let h = lerp(18., 36., rise) + 9. * (rise - open) - 3. * bounce;
    let right = lerp(origin.x + 9., area.right(), rise);
    let y = lerp(origin.y, area.center().y, rise) - 4. * bounce;
    let bubble = rect(right - w, y - h * 0.5, w, h);
    let base = ui.opacity;
    ui.opacity = base * alpha;
    let mut p = ui.painter();
    if t < 0.8 {
        let ripple = smoothstep(0., 0.38, t);
        p.stroke(
            Rect::from_center_size(origin, Vec2::splat(35. + 22. * ripple)),
            Corner::Capsule,
            2.,
            MINT.fade(0.6 * (1. - ripple)),
        );
        for (lag, drift, size) in [(0.04, -28., 12.), (0.10, 9., 8.), (0.16, -12., 6.)] {
            let u = smoothstep(lag, lag + 0.62, t);
            let arc = (u * TAU * 0.5).sin().max(0.);
            let dest = vec2(right - w * 0.24, y);
            let pos = origin.lerp(dest, u) + vec2(drift * arc, 0.);
            let drop = Rect::from_center_size(pos, vec2(size, size * (1. + arc)));
            p.fill(drop, Corner::Capsule, MINT.lerp(ICE, u).fade(arc));
        }
    }
    p.gradient(
        bubble,
        Corner::Capsule,
        MINT.lerp(Color::hex(0x397de2), open),
        Color::hex(0x2466cd),
        vec2(0.4, 1.),
    );
    p.stroke(bubble, Corner::Capsule, 1., ICE.fade(0.26));
    ui.opacity *= smoothstep(0.69, 0.9, t);
    let clip = ui.clip;
    ui.clip = clip.intersect(bubble.shrink(5.));
    text(
        ui,
        rect(right - width + 15., y - 18., width - 30., 36.),
        s,
        15.,
        Weight::Medium,
        WHITE,
    );
    ui.clip = clip;
    ui.opacity = base;
}

fn draw_feed(ui: &mut Ui, a: Rect, feed: &Feed, alpha: f32, dy: f32, now: f64, reduce: bool) {
    if alpha <= 0.002 || a.height() < 1. {
        return;
    }
    let base = ui.opacity;
    ui.opacity = base * alpha;
    match feed {
        Feed::Thinking => draw_thinking(ui, a.translate(vec2(0., dy)), now, reduce),
        Feed::Line(s) => {
            let inner = rect(
                a.left() + 3.,
                a.top(),
                (a.width() - 22.).max(10.),
                a.height(),
            );
            let mut layout = ui.layout_text(
                s,
                &TextStyle::new(16.).weight(Weight::Bold).wrap(inner.width()),
            );
            for size in [27., 25., 23., 21., 19., 18., 17.] {
                let candidate = ui.layout_text(
                    s,
                    &TextStyle::new(size)
                        .weight(Weight::Bold)
                        .wrap(inner.width()),
                );
                if candidate.size.y <= inner.height() {
                    layout = candidate;
                    break;
                }
            }
            if layout.size.y > inner.height() {
                let id = Id::new(("dj-fit", s, inner.height().to_bits()));
                let short = ui
                    .ctx
                    .try_get::<std::rc::Rc<String>>(id)
                    .unwrap_or_else(|| {
                        let line = layout.caret(0).2;
                        let rows = (inner.height() / line).floor().max(1.);
                        let end = layout.hit(vec2(inner.width() - 24., (rows - 0.5) * line));
                        let short = std::rc::Rc::new(format!("{}…", s[..end].trim_end()));
                        ui.ctx.set(id, short.clone());
                        short
                    });
                layout = ui.layout_text(
                    &short,
                    &TextStyle::new(16.).weight(Weight::Bold).wrap(inner.width()),
                );
            }
            let old_clip = ui.clip;
            ui.clip = ui.clip.intersect(a);
            ui.painter().text(
                vec2(
                    inner.left().round(),
                    (inner.center().y - layout.size.y * 0.5 + dy).round(),
                ),
                &layout,
                WHITE,
            );
            ui.clip = old_clip;
        }
    }
    ui.opacity = base;
}

fn draw_thinking(ui: &mut Ui, a: Rect, now: f64, reduce: bool) {
    let time = if reduce { 0.35 } else { (now % 24.) as f32 };
    let cycle = time * TAU / 24.;
    let c = a.center() - vec2(0., 13.);
    let width = a.width().min(276.);
    let height = ((a.height() - 32.) * 0.35).min(29.);
    let mut p = ui.painter();
    p.shadow(
        Rect::from_center_size(c, vec2(width * 0.62, height)),
        Corner::Capsule,
        21.,
        Color::hex(0x28ebd8).fade(0.19),
    );
    for (i, color) in [Color::hex(0x54adff), Color::hex(0x38f2e7), MINT]
        .into_iter()
        .enumerate()
    {
        let k = i as f32;
        let offset = k * TAU / 3.;
        let phase = cycle * (8. + k) + offset;
        let pulse = 0.81 + 0.19 * (cycle * 5. + offset).sin();
        let head = (time * (10. + k) / 24. + k / 3.).fract();
        let point = |u: f32| {
            let envelope = (u * TAU * 0.5).sin();
            let wave = (u * TAU * (1.4 + k * 0.17) - phase).sin()
                + 0.22 * (u * TAU * 3. + cycle * 6. + offset).sin();
            c + vec2((u - 0.5) * width, wave * envelope * height * pulse)
        };
        let mut last = point(0.);
        let mut edge = last;
        for n in 1..=64 {
            let u = n as f32 / 64.;
            let next = point(u);
            let light = (1. - (u - head).abs() * 7.).max(0.).powi(2);
            let fade = (u * TAU * 0.5).sin().max(0.);
            let fold = (u * TAU * 1.75 - phase + 1.2).sin() * fade;
            let rim = next + vec2(0., fold * 6.);
            let tone = color.lerp(Color::hex(0x57ffbf), u * 0.46);
            p.line(last, next, 3. + 9. * fold.abs(), tone.fade(0.11 * fade));
            p.line(edge, rim, 1.1, tone.fade(0.5 * fade));
            p.line(
                last,
                next,
                1.3 + fade + light * 1.5,
                tone.lerp(WHITE, light).fade(fade),
            );
            last = next;
            edge = rim;
        }
        let pos = point(head);
        let fade = (head * TAU * 0.5).sin();
        p.shadow(
            Rect::from_center_size(pos, Vec2::splat(18.)),
            Corner::Capsule,
            9.,
            color.fade(0.65 * fade),
        );
        for (size, tone) in [(9., color.fade(0.42)), (4., WHITE)] {
            p.fill(
                Rect::from_center_size(pos, Vec2::splat(size)),
                Corner::Capsule,
                tone.fade(fade),
            );
        }
        if !reduce {
            for j in 1..=3 {
                let age = (head + j as f32 * 0.23).fract();
                let sparkle = point(age) - vec2(0., 4. + 7. * age);
                p.fill(
                    Rect::from_center_size(sparkle, Vec2::splat(2.)),
                    Corner::Capsule,
                    ICE.fade(0.75 * (age * TAU * 0.5).sin()),
                );
            }
        }
    }
    let label = Rect::from_center_size(c + vec2(0., height + 16.), vec2(width, 22.));
    center(ui, label, tr("Thinking…"), 15., Weight::Semibold, ICE);
}

fn jellyfish(ui: &mut Ui, c: Vec2, size: f32, time: f32, level: f32) {
    let mut p = ui.painter();
    // At rest the silhouette leans right like the DJ mark. Speech opens the
    // crease and lets the back layers ripple out from behind it.
    let segments = if size > 80. { 104 } else { 44 };
    let width = (size * 0.074).max(1.75);
    let radius = (size - width) * 0.5;
    let fold = -0.88 + 0.26 * (time * 1.65).sin() + 0.10 * (time * 2.35 + 0.6).sin();
    let swell = 0.38 + 0.22 * (time * 1.15 + 0.7).sin();
    for (i, color) in [Color::hex(0x1e95d7), Color::hex(0x1ed7bc), MINT]
        .into_iter()
        .enumerate()
    {
        let k = i as f32;
        let phase = time * 2.35 + k * 0.62;
        let dent_depth = 0.065 + 0.07 * k + level * 0.068;
        let swell_depth = 0.19 - 0.04 * k + level * 0.045;
        let mut last = None;
        for n in 0..=segments {
            let angle = n as f32 / segments as f32 * TAU;
            let dent = (5.2 * ((angle - fold - 0.05 * k).cos() - 1.)).exp();
            let swell = (2.9 * ((angle - swell - 0.05 * k).cos() - 1.)).exp();
            let r = radius
                * (1. - dent_depth * dent
                    + swell_depth * swell
                    + 0.020 * (angle * 2. + phase - 0.8).sin()
                    + level
                        * ((angle * 3. - phase * 1.45).sin() * 0.052
                            + (angle * 2. + phase).sin() * 0.038));
            let v = c + vec2(angle.cos(), angle.sin()) * r;
            if let Some(from) = last {
                p.line(from, v, width, color)
            }
            last = Some(v)
        }
    }
}

pub fn artwork(ui: &mut Ui, a: Rect, audio: &PlayerState) {
    let size = a.width().min(a.height());
    ui.painter().fill(a, size * 0.09, Color::hex(0x0b59b4));
    let (time, level) = if ui.ctx.theme.reduce_motion {
        (0., 0.)
    } else {
        (
            audio.position_ms as f32 / 1000.,
            ui.ctx.animate(
                ui.make_id("dj-amplitude"),
                audio.dj_level,
                Tuning::new(0.10, 1.),
            ),
        )
    };
    jellyfish(ui, a.center(), size * 0.74, time, level);
}
