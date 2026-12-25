//! Self-contained background player service: context/queue/shuffle/repeat state,
//! audio fetching/caching/decoding and output. UI layers only send commands and
//! read immutable snapshots.

use rustify_audio::{DecodedAudio, Player as AudioOutput, StreamDecoder};
pub use rustify_audio::{Facts, Hearing, Tune};
pub use rustify_audio::{EQ_BANDS, EQ_FREQUENCIES, EQ_MAX_DB};
pub use rustify_audio::{eq::{EqConfig, EqEffect, EqShared, BASIC, PRO_FREQ}, Spectrum};
use rustify_core::catalog::{self, Track};
use rustify_core::offline;
use rustify_core::{ApiClient, AudioCache, AuthSession, SpClient, SpotifyError};

use rustify_youtube::convert::track_id;
pub use rustify_audio::align;
pub mod clip;
pub mod copies;
pub mod pace;
mod speed;
pub mod twin;
use twin::Service;

/// The format code of a YouTube stream; its label comes with the stream.
const YOUTUBE: u32 = 102;
/// How long before both copies of a song meet the other one is put at its output, in ms.
const MEET: u64 = 500;
/// The shortest part of a song that can be repeated.
const SHORTEST: u64 = 500;

/// How many consecutive license-restricted tracks auto-advance may skip before
/// stopping with the last error.
const MAX_AUTO_SKIPS: u8 = 8;
/// How far ahead a downloaded song is looked for when there's no connection.
const AHEAD_OFFLINE: usize = 400;

fn license_restricted(err: &SpotifyError) -> bool {
    matches!(err, SpotifyError::Status { status, .. } if *status == 403)
}

/// Whether there's internet: one of the two services answers the phone.
async fn online() -> bool {
    let knock = |host: &'static str| async move {
        let door = tokio::net::TcpStream::connect((host, 443));
        tokio::time::timeout(Duration::from_secs(4), door).await.is_ok_and(|d| d.is_ok())
    };
    let (a, b) = tokio::join!(knock("api.spotify.com"), knock("music.youtube.com"));
    a || b
}

fn clean_alternatives() -> &'static Mutex<HashMap<String, Track>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<String, Track>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    Context,
    Track,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpcomingSource {
    /// Index in the user queue (`play next` / `add to queue`).
    UserQueue(usize),
    /// Index in the active playback context.
    Context(usize),
    /// Index in the autoplay continuation appended after the context.
    Autoplay(usize),
}

#[derive(Clone, Debug)]
pub struct UpcomingItem {
    pub source: UpcomingSource,
    pub track: Track,
}

#[derive(Clone)]
pub struct PlayerState {
    pub now_playing: Option<Track>,
    pub context_uri: String,
    pub context_label: String,
    pub context_len: usize,
    pub context_revision: u64,
    pub context_index: usize,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub auto_advance: bool,
    pub audio_loading: bool,
    pub playing: bool,
    pub paused: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub finished_serial: u64,
    /// Manual Next reached the end without a playable continuation.
    pub empty_next_serial: u64,
    pub error_serial: u64,
    pub error: Option<String>,
    pub format_label: String,
    pub dj_level: f32,
    /// What the DJ says about this song when its voice is skipped: which one it is, and its words.
    pub dj_says: Option<(String, Arc<str>)>,
    pub upcoming: Arc<Vec<UpcomingItem>>,
    /// Magic shuffle is on: suggestions come among the context's songs.
    pub magic: bool,
    /// The URIs of the suggestions put in this context.
    pub suggested: Arc<HashSet<String>>,
    /// Songs left before it stops by itself, with the one playing.
    pub stop_after: Option<u32>,
    /// The copy that's really open, which may be the other service's.
    pub opened: String,
    /// Going to the other copy, which is being made ready while this one plays.
    pub switching: bool,
    /// Times the other copy couldn't be had.
    pub switch_failed: u64,
    /// What's been measured of the song playing.
    pub facts: Facts,
    /// A clip is playing, and this song comes back after it.
    pub aside: Option<Track>,
    /// The part of the song that's repeated, in milliseconds.
    pub part: Option<(u64, u64)>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            now_playing: None,
            context_uri: String::new(),
            context_label: String::new(),
            context_len: 0,
            context_revision: 0,
            context_index: 0,
            shuffle: false,
            repeat: RepeatMode::Off,
            auto_advance: true,
            audio_loading: false,
            playing: false,
            paused: false,
            position_ms: 0,
            duration_ms: 0,
            volume: 0.8,
            finished_serial: 0,
            empty_next_serial: 0,
            error_serial: 0,
            error: None,
            format_label: String::new(),
            opened: String::new(),
            switching: false,
            switch_failed: 0,
            facts: Facts::default(),
            aside: None,
            dj_level: 0.,
            dj_says: None,
            upcoming: Arc::new(Vec::new()),
            magic: false,
            suggested: Arc::default(),
            stop_after: None,
            part: None,
        }
    }
}

impl PlayerState {
    pub fn is_playing(&self) -> bool {
        self.playing && !self.paused && self.now_playing.is_some()
    }

    /// Whether music is on, or about to be: a song that's loading counts as playing.
    pub fn is_on(&self) -> bool {
        self.now_playing.is_some() && !self.paused && (self.playing || self.audio_loading)
    }

    pub fn is_context_active(&self, uri: &str) -> bool {
        self.context_uri == uri && self.now_playing.is_some()
    }
}

/// Commands accepted by the player service.
pub enum PlayerCommand {
    PlayContext {
        label: String,
        uri: String,
        tracks: Vec<Track>,
        start: usize,
    },
    PlayTrack(Track),
    Prefetch(String),
    /// Gets the start of this song ready, from the copy it'd play from.
    Point(Track),
    /// Looks for the other copy of these, which are on screen.
    Scout(Vec<Track>),
    TogglePause,
    SetPaused(bool),
    Transfer {
        label: String,
        uri: String,
        tracks: Vec<Track>,
        index: usize,
        position_ms: u64,
        paused: bool,
    },
    Next,
    Previous,
    /// The song before, however far this one has gone.
    Back,
    SeekMs(u64),
    SetVolume(f32),
    SetEqualizer {
        enabled: bool,
        gains: [f32; EQ_BANDS],
    },
    ToggleShuffle,
    SetShuffle(bool),
    /// Suggestions among the shuffled songs, which `Suggest` provides.
    SetMagic(bool),
    /// How many of the list's own songs go between two suggestions.
    MagicEvery(usize, usize),
    /// `sure`, from 0 to 1: how likely they are to be liked, which is how soon they come.
    Suggest { revision: u64, tracks: Vec<Track>, sure: f32 },
    /// Takes away suggestions that haven't played, by their addresses.
    Withdraw(Vec<String>),
    /// What orders the shuffled songs: see [`Judge`].
    Judge(Judge),
    /// What chooses the songs after the list's: see [`Guide`].
    Guide(Guide),
    CycleRepeat,
    SetRepeat(RepeatMode),
    SetAutoAdvance(bool),
    SetBlockedArtists(Vec<String>),
    SetOutput(Option<String>),
    ClearQueue,
    PlayNext(Track),
    AddToQueue(Track),
    /// Plays the item at this index of the published `upcoming` snapshot.
    PlayUpcoming(usize),
    /// Moves a track within the user queue, context order or autoplay tail.
    MoveUpcoming { from: usize, to: usize },
    AppendDj { revision: u64, tracks: Vec<Track> },
    /// What comes after the song at `after` of the same set, which goes on being the same.
    WeaveDj { revision: u64, after: usize, tracks: Vec<Track> },
    SkipDjSpeech(bool),
    /// Shows this many of the songs that are coming, looking for more if there aren't.
    ShowAhead(usize),
    /// How to choose between the copies of the songs both services have.
    Prefer(copies::Choice),
    /// Goes on with this service's copy of the song, from the same instant.
    Switch(Service),
    /// The speed and pitch of everything, and of the songs that have their own.
    Tunes { all: Tune, songs: HashMap<String, Tune> },
    /// How long the end of a song goes over the start of the next, in milliseconds.
    Overlap(u64),
    /// Goes round and round from the first of these moments of the song to the second.
    Part(Option<(u64, u64)>),
    /// Gets quieter for this long and pauses. `None` goes back to the volume there was.
    FadeOut(Option<Duration>),
    /// Stops when this many songs end, with the one playing.
    StopAfter(Option<u32>),
    Stop,
    /// Replaces the context/volume without starting playback (used for restore).
    /// Plays a song from a point on, leaving what was playing and its queue for later.
    Clip { track: Track, from: u64, label: String },
    /// Goes back to what was playing before the clip.
    EndClip,
    Restore {
        label: String,
        uri: String,
        tracks: Vec<Track>,
        index: usize,
        position_ms: u64,
        volume: f32,
    },
}

/// A handle to the background player service.
#[derive(Clone)]
pub struct Player {
    eq: Arc<EqShared>,
    tx: Sender<PlayerCommand>,
    shared: Arc<Mutex<Arc<PlayerState>>>,
}

impl Player {
    pub fn outputs() -> Vec<(String, String)> {
        AudioOutput::outputs()
    }
    pub fn spawn(session: AuthSession) -> Self {
        Self::spawn_with(session, AudioCache::default_dir())
    }

    pub fn spawn_with(session: AuthSession, cache: AudioCache) -> Self {
        let (tx, rx) = mpsc::channel::<PlayerCommand>();
        let shared = Arc::new(Mutex::new(Arc::new(PlayerState::default())));
        let shared2 = shared.clone();
        let eq = Arc::new(EqShared::new());
        let output_eq = eq.clone();
        std::thread::spawn(move || {
            // On its own threads: what's got ready while a song plays has to move by itself.
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("player")
                .enable_all()
                .build()
                .expect("player runtime");
            let api = ApiClient::from_session(&session);
            let sp = SpClient::new(api);
            let engine = Engine::new(shared2, rx, sp, session, cache, rt, output_eq);
            engine.run();
        });
        Self { tx, shared, eq }
    }

    /// Cheap snapshot of the full player state.
    pub fn snapshot(&self) -> Arc<PlayerState> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn send(&self, cmd: PlayerCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn play_context(&self, label: String, uri: String, tracks: Vec<Track>, start: usize) {
        self.send(PlayerCommand::PlayContext {
            label,
            uri,
            tracks,
            start,
        });
    }

    pub fn play_track(&self, track: Track) {
        self.send(PlayerCommand::PlayTrack(track));
    }

    pub fn prefetch(&self, uri: &str) {
        if !uri.is_empty() {
            self.send(PlayerCommand::Prefetch(uri.to_string()));
        }
    }

    /// The pointer is on this song: it may be the next one asked for.
    pub fn point(&self, t: &Track) {
        self.send(PlayerCommand::Point(t.clone()));
    }
    /// These can be seen: when one's asked for, where it's heard best is known already.
    pub fn scout(&self, songs: Vec<Track>) {
        self.send(PlayerCommand::Scout(songs));
    }

    /// Pauses or goes on. It says which of the two: heard twice, or while something else
    /// starts, it can't come out the other way round.
    pub fn toggle_pause(&self) {
        self.set_paused(self.snapshot().is_on());
    }
    pub fn set_paused(&self, paused: bool) {
        self.send(PlayerCommand::SetPaused(paused));
    }

    pub fn next(&self) {
        self.send(PlayerCommand::Next);
    }

    pub fn previous(&self) {
        self.send(PlayerCommand::Previous);
    }

    pub fn seek_ms(&self, ms: u64) {
        self.send(PlayerCommand::SeekMs(ms));
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(PlayerCommand::SetVolume(volume));
    }

    pub fn set_equalizer(&self, enabled: bool, gains: [f32; EQ_BANDS]) {
        self.eq.set(enabled, &gains);
    }

    pub fn equalizer(&self) -> &EqShared {
        &self.eq
    }

    pub fn toggle_shuffle(&self) {
        self.send(PlayerCommand::ToggleShuffle);
    }

    pub fn set_shuffle(&self, on: bool) {
        self.send(PlayerCommand::SetShuffle(on));
    }

    pub fn set_magic(&self, on: bool) {
        self.send(PlayerCommand::SetMagic(on));
    }

    pub fn cycle_repeat(&self) {
        self.send(PlayerCommand::CycleRepeat);
    }

    pub fn set_repeat(&self, mode: RepeatMode) {
        self.send(PlayerCommand::SetRepeat(mode));
    }

    pub fn set_auto_advance(&self, on: bool) {
        self.send(PlayerCommand::SetAutoAdvance(on));
    }

    pub fn set_blocked_artists(&self, artists: Vec<String>) {
        self.send(PlayerCommand::SetBlockedArtists(artists));
    }

    pub fn play_next(&self, track: Track) {
        self.send(PlayerCommand::PlayNext(track));
    }

    pub fn add_to_queue(&self, track: Track) {
        self.send(PlayerCommand::AddToQueue(track));
    }

    pub fn play_upcoming(&self, index: usize) {
        self.send(PlayerCommand::PlayUpcoming(index));
    }

    pub fn move_upcoming(&self, from: usize, to: usize) {
        self.send(PlayerCommand::MoveUpcoming { from, to });
    }

    pub fn stop(&self) {
        self.send(PlayerCommand::Stop);
    }
}

/// Pure queue/context state machine, independent of audio I/O.
/// Finds what to play after some songs, first the one to go on from.
pub type Guide = Arc<dyn Fn(ApiClient, Vec<Track>) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<Track>> + Send>> + Send + Sync>;
/// How soon a song should come when it's shuffled, around zero; whether magic is on.
pub type Judge = Arc<dyn Fn(&Track, bool) -> f32 + Send + Sync>;

pub struct QueueModel {
    pub context_tracks: Vec<Track>,
    pub context_label: String,
    pub context_uri: String,
    pub context_index: usize,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    shuffle_order: Vec<usize>,
    shuffle_pos: usize,
    /// What the next round of the shuffle comes from, so that it can be shown before it plays.
    round: u64,
    pub up_next: Vec<Track>,
    pub auto_advance: bool,
    autoplay_tracks: Vec<Track>,
    autoplay_next: usize,
    autoplay_current: Option<usize>,
    seen_uris: HashSet<String>,
    before_dj: Option<(bool, RepeatMode, bool)>,
    revision: u64,
    skip_dj_speech: bool,
    blocked_artists: HashSet<String>,
    magic: bool,
    /// How many tracks at the end of `context_tracks` are suggestions.
    suggested: usize,
    /// How many own songs go between two of them: the fewest, the most, and how close to the
    /// fewest it is now, from 0 to 1.
    every: (usize, usize),
    sure: f32,
    judge: Option<Judge>,
    /// How soon each own song should come and whose it is, as of the last shuffle.
    traits: Vec<(f32, u32)>,
    /// Someone put the songs in their order.
    moved: bool,
    /// What was playing before a clip, to go back to it. Choosing anything else drops it.
    aside: Option<Box<Aside>>,
    /// The song given last, and the ones before it with the place each one had.
    now: Option<Track>,
    /// It came after another one, and wasn't chosen: if it can't play, the next one does.
    flows: bool,
    trail: Vec<Spot>,
    /// The list that played before this one, to go back to it.
    older: Option<Box<QueueModel>>,
}
/// Where the queue was with a song.
struct Spot {
    song: Track,
    index: usize,
    /// The context's song there, as places move.
    at: String,
    auto: Option<usize>,
}
/// How many songs, and lists, there are to go back to.
const TRAIL: usize = 300;
const OLDER: usize = 8;
struct Aside {
    queue: QueueModel,
    song: Track,
    at: u64,
    playing: bool,
}

/// The last whole song came in a moment: with a connection like that more of them are kept
/// ready, so passing several in a row doesn't wait for any.
static QUICK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Between how many songs of the context magic shuffle puts one suggestion.
const SUGGEST_EVERY: (usize, usize) = (3, 5);

use rustify_core::same::key as song_key;

impl Default for QueueModel {
    fn default() -> Self {
        Self {
            context_tracks: Vec::new(),
            context_label: String::new(),
            context_uri: String::new(),
            context_index: 0,
            shuffle: false,
            repeat: RepeatMode::Off,
            shuffle_order: Vec::new(),
            shuffle_pos: 0,
            round: 0,
            up_next: Vec::new(),
            auto_advance: true,
            autoplay_tracks: Vec::new(),
            autoplay_next: 0,
            autoplay_current: None,
            seen_uris: HashSet::new(),
            before_dj: None,
            revision: 0,
            skip_dj_speech: false,
            blocked_artists: HashSet::new(),
            magic: false,
            suggested: 0,
            every: SUGGEST_EVERY,
            sure: 1.,
            judge: None,
            traits: Vec::new(),
            moved: false,
            aside: None,
            now: None,
            flows: false,
            trail: Vec::new(),
            older: None,
        }
    }
}

fn time_seed(extra: usize) -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    nanos ^ ((extra as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ 0xA5A5_5A5A_1234_5678
}

/// A random order that begins with `first`. Those with a higher number in `traits` tend
/// to come before, and the songs of one artist are kept apart. The same seed and traits
/// give the same order.
fn shuffle_with_seed(len: usize, first: usize, mut seed: u64, traits: &[(f32, u32)]) -> Vec<usize> {
    if len == 0 {
        return Vec::new();
    }
    let first = first.min(len - 1);
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    next();
    let mut rest: Vec<(f64, usize)> = (0..len)
        .filter(|i| *i != first)
        .map(|i| {
            // Each one draws a number; without traits all orders are as likely.
            let draw = ((next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
            (traits.get(i).map_or(0., |t| t.0 as f64) - (-draw.ln()).ln(), i)
        })
        .collect();
    rest.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut order = Vec::with_capacity(len);
    order.push(first);
    if traits.len() < len {
        order.extend(rest.into_iter().map(|(_, i)| i));
        return order;
    }
    let who = |i: usize| traits[i].1;
    let mut left: HashMap<u32, usize> = HashMap::new();
    rest.iter().for_each(|(_, i)| *left.entry(who(*i)).or_default() += 1);
    let mut rest: std::collections::VecDeque<usize> = rest.into_iter().map(|(_, i)| i).collect();
    while !rest.is_empty() {
        let last = who(order[order.len() - 1]);
        let near = &order[order.len().saturating_sub(3)..];
        // One with half of what's left has to go now, or its songs end up together.
        let much = left.iter().find(|(a, n)| **n * 2 > rest.len() && **a != last).map(|(a, _)| *a);
        let fits = |gap: usize| rest.iter().take(200).position(|i| !near.iter().rev().take(gap).any(|n| who(*n) == who(*i)));
        let at = match much {
            Some(a) => rest.iter().position(|i| who(*i) == a),
            None => fits(3).or_else(|| fits(1)),
        };
        let i = rest.remove(at.unwrap_or(0)).unwrap_or_default();
        if let Some(n) = left.get_mut(&who(i)) {
            *n -= 1;
            if *n == 0 {
                left.remove(&who(i));
            }
        }
        order.push(i);
    }
    order
}

/// What the song's own service plays after it.
async fn go_on(api: &ApiClient, context: &str, song: &str) -> Result<Vec<Track>, String> {
    if let Some(id) = track_id(song) {
        return rustify_youtube::engine().radio(id, 30).await;
    }
    let sp = SpClient::new(api.clone());
    catalog::load_autoplay(&sp, api, context, song).await.map_err(|e| e.to_string())
}
/// One of each in turns, once each song.
fn in_turns(a: Vec<Track>, b: Vec<Track>) -> Vec<Track> {
    let mut seen: HashSet<String> = HashSet::new();
    let (mut a, mut b) = (a.into_iter(), b.into_iter());
    let mut out = Vec::new();
    loop {
        let x = a.find(|t| seen.insert(song_key(t)));
        let y = b.find(|t| seen.insert(song_key(t)));
        if x.is_none() && y.is_none() {
            return out;
        }
        out.extend(x.into_iter().chain(y));
    }
}

impl QueueModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_blocked_artists(&mut self, artists: Vec<String>) {
        self.blocked_artists = artists.into_iter().collect();
    }

    /// Something the DJ says that isn't going to be heard.
    fn unheard(&self, t: &Track) -> bool {
        t.narration.as_ref().is_some_and(|c| self.skip_dj_speech || c.silent())
    }
    /// The last thing it had to say before this song, when it wasn't heard.
    fn dj_says(&self) -> Option<(String, Arc<str>)> {
        if self.context_uri != rustify_core::dj::URI || self.aside.is_some() || self.current_track()?.narration.is_some() {
            return None;
        }
        let t = self.context_tracks.get(self.context_index.checked_sub(1)?).filter(|t| self.unheard(t))?;
        Some((t.uri.clone(), t.narration.as_ref()?.text.clone()))
    }

    fn is_blocked(&self, track: &Track) -> bool {
        track
            .artists
            .iter()
            .any(|a| !a.uri.is_empty() && self.blocked_artists.contains(&a.uri))
    }

    pub fn set_context(&mut self, label: String, uri: String, tracks: Vec<Track>, start: usize) {
        if tracks.is_empty() {
            return;
        }
        let len = tracks.len();
        let mut start = start.min(len - 1);
        self.leave_behind();
        if uri == rustify_core::dj::URI {
            start = (start..len).find(|i| !self.unheard(&tracks[*i])).unwrap_or(start);
            self.before_dj.get_or_insert((self.shuffle, self.repeat, self.auto_advance));
            self.shuffle = false;
            self.repeat = RepeatMode::Off;
            self.auto_advance = true;
        } else if let Some((shuffle, repeat, advance)) = self.before_dj.take() {
            self.shuffle = shuffle;
            self.repeat = repeat;
            self.auto_advance = advance;
        }
        self.revision = self.revision.wrapping_add(1);
        self.aside = None;
        self.context_tracks = tracks;
        self.suggested = 0;
        self.shuffle_order.clear();
        self.shuffle_pos = 0;
        self.context_label = label;
        self.context_uri = uri;
        self.context_index = start;
        self.up_next.clear();
        self.autoplay_tracks.clear();
        self.autoplay_next = 0;
        self.autoplay_current = None;
        self.seen_uris.clear();
        for t in &self.context_tracks {
            if !t.uri.is_empty() {
                self.seen_uris.insert(t.uri.clone());
            }
        }
        self.reset_shuffle(start);
        self.now = self.current_track();
        self.flows = false;
    }

    /// Keeps the list that's playing, as it is, to go back to it from the next one.
    fn leave_behind(&mut self) {
        if let Some(a) = self.aside.take() {
            let clip = std::mem::replace(self, a.queue);
            self.revision = clip.revision;
            self.as_in(&clip);
        }
        if self.now.is_none() || self.before_dj.is_some() {
            (self.now, self.older) = (None, None);
            self.trail.clear();
            return;
        }
        let new = Self {
            shuffle: self.shuffle,
            repeat: self.repeat,
            auto_advance: self.auto_advance,
            revision: self.revision,
            skip_dj_speech: self.skip_dj_speech,
            blocked_artists: self.blocked_artists.clone(),
            magic: self.magic,
            every: self.every,
            sure: self.sure,
            judge: self.judge.clone(),
            ..Self::default()
        };
        self.older = Some(Box::new(std::mem::replace(self, new)));
        let mut q = &mut self.older;
        for _ in 0..OLDER {
            match q {
                Some(o) => q = &mut o.older,
                None => return,
            }
        }
        *q = None;
    }
    /// Shuffled or not as `other` is, which was the one in sight when that was chosen.
    fn as_in(&mut self, other: &Self) {
        if self.before_dj.is_none() || other.shuffle {
            self.set_shuffle(other.shuffle);
        }
        self.set_magic(other.magic);
    }
    fn spot(&self) -> Option<Spot> {
        let at = self.context_tracks.get(self.context_index).map(|t| t.uri.clone()).unwrap_or_default();
        Some(Spot { song: self.now.clone()?, index: self.context_index, at, auto: self.autoplay_current })
    }
    /// Notes that the queue went from `from` to this song.
    fn went(&mut self, from: Option<Spot>, to: Option<Track>) -> Option<Track> {
        let to = to?;
        if let Some(from) = from {
            if self.trail.len() >= TRAIL {
                self.trail.remove(0);
            }
            self.trail.push(from);
        }
        self.now = Some(to.clone());
        Some(to)
    }
    /// Puts the queue back where it was with a song.
    fn go_back(&mut self, s: Spot) -> Track {
        let there = |t: &Track| t.uri == s.at;
        let index = if self.context_tracks.get(s.index).is_some_and(there) { Some(s.index) } else { self.context_tracks.iter().position(there) };
        if let Some(index) = index {
            if self.shuffle {
                if let Some(p) = self.shuffle_order.iter().position(|&i| i == index) {
                    if p > self.shuffle_pos {
                        self.shuffle_order.remove(p);
                        self.shuffle_order.insert(self.shuffle_pos, index);
                    } else {
                        self.shuffle_pos = p;
                    }
                }
            }
            self.context_index = index;
        }
        self.autoplay_current = s.auto.filter(|i| *i < self.autoplay_tracks.len());
        self.autoplay_next = self.autoplay_current.map_or(0, |i| i + 1);
        s.song
    }
    /// The song given last couldn't be played: it's not one to go back to.
    fn skip_now(&mut self) {
        self.now = None;
    }

    pub fn set_single(&mut self, track: Track) {
        self.set_context("Single".into(), String::new(), vec![track], 0);
    }

    fn append_dj(&mut self, revision: u64, tracks: Vec<Track>) {
        if self.context_uri != rustify_core::dj::URI || self.revision != revision {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        // Keep a short rewind history without retaining hours of narration.
        let drop_count = self.context_index.saturating_sub(32);
        self.context_tracks.drain(..drop_count);
        self.context_index -= drop_count;
        self.context_tracks.extend(tracks);
    }

    fn weave_dj(&mut self, revision: u64, after: usize, tracks: Vec<Track>) -> bool {
        let good = self.context_uri == rustify_core::dj::URI && self.revision == revision && self.context_index <= after && after < self.context_tracks.len() && !self.shuffle;
        if good {
            self.context_tracks.truncate(after + 1);
            self.context_tracks.extend(tracks);
        }
        good
    }

    /// Appends an autoplay continuation, skipping tracks already seen in this
    /// context/continuation. Returns the number of newly added tracks.
    pub fn append_autoplay(&mut self, tracks: Vec<Track>) -> usize {
        let mut added = 0;
        for t in tracks {
            if t.uri.is_empty() || self.is_blocked(&t) || !self.seen_uris.insert(t.uri.clone()) {
                continue;
            }
            self.autoplay_tracks.push(t);
            added += 1;
        }
        added
    }

    /// The context's own tracks, without the suggestions after them.
    fn own_len(&self) -> usize {
        self.context_tracks.len() - self.suggested
    }

    /// A new order of the context's own tracks. Suggestions still to come stay ahead.
    fn reset_shuffle(&mut self, first: usize) {
        let own = self.own_len();
        let waiting: Vec<Track> = self
            .shuffle_order
            .iter()
            .skip(self.shuffle_pos + 1)
            .filter(|&&i| i >= own)
            .filter_map(|&i| self.context_tracks.get(i).cloned())
            .collect();
        self.context_tracks.truncate(own);
        self.suggested = 0;
        self.shuffle_order.clear();
        self.shuffle_pos = 0;
        self.round = time_seed(first);
        if self.shuffle && own > 0 {
            self.look_at_songs();
            self.shuffle_order = shuffle_with_seed(own, first, self.round, &self.traits);
            self.weave(waiting);
        }
    }
    fn look_at_songs(&mut self) {
        let mut names: HashMap<&str, u32> = HashMap::new();
        let own = &self.context_tracks[..self.context_tracks.len() - self.suggested];
        let traits = own
            .iter()
            .map(|t| {
                let name = t.artists.first().map_or(t.artist_names.as_str(), |a| a.name.as_str());
                let next = names.len() as u32;
                (self.judge.as_ref().map_or(0., |j| j(t, self.magic)), *names.entry(name).or_insert(next))
            })
            .collect();
        self.traits = traits;
        self.moved = false;
    }
    /// A new order for the songs still to come, if nobody has put them in theirs.
    fn order_rest(&mut self) {
        let own = self.own_len();
        let at = self.shuffle_pos + 1;
        if !self.shuffle || self.moved || self.before_dj.is_some() || at >= self.shuffle_order.len() || self.shuffle_order[at..].iter().any(|i| *i >= own) {
            return;
        }
        self.look_at_songs();
        self.round = time_seed(at);
        let rest: HashSet<usize> = self.shuffle_order.drain(at..).collect();
        let first = self.shuffle_order.iter().rev().copied().find(|i| *i < own).unwrap_or(0);
        self.shuffle_order.extend(shuffle_with_seed(own, first, self.round, &self.traits).into_iter().filter(|i| rest.contains(i)));
    }

    /// The order the shuffle will have once this one ends, when the list repeats. The song
    /// that ends one round never opens the next.
    fn next_round(&self) -> Vec<usize> {
        let own = self.own_len();
        if own == 0 {
            return Vec::new();
        }
        let last = self.shuffle_order.iter().rev().copied().find(|&i| i < own);
        let mut first = self.round as usize % own;
        if own > 1 && Some(first) == last {
            first = (first + 1) % own;
        }
        shuffle_with_seed(own, first, self.round.rotate_left(17) | 1, &self.traits)
    }

    /// How many own songs go before this suggestion: the ones that fit best come sooner.
    fn gap(&self, t: &Track) -> usize {
        let (least, most) = self.every;
        let fits = self.judge.as_ref().map_or(0., |j| j(t, true)) * 0.35;
        most - ((most - least) as f32 * (self.sure + fits).clamp(0., 1.)).round() as usize
    }
    /// Puts each track after the next few songs of the shuffled order.
    fn weave(&mut self, tracks: Vec<Track>) -> usize {
        let own = self.own_len();
        let last = self.shuffle_order.iter().rposition(|&i| i >= own);
        let mut from = last.map_or(0, |p| p + 1);
        let mut added = 0;
        for t in tracks {
            let at = (from + self.gap(&t)).max(self.shuffle_pos + 1);
            if at > self.shuffle_order.len() {
                break;
            }
            self.shuffle_order.insert(at, self.context_tracks.len());
            self.context_tracks.push(t);
            self.suggested += 1;
            added += 1;
            from = at + 1;
        }
        added
    }

    /// Takes suggestions for the context `revision`, leaving out what's already in it.
    /// Returns how many found a place.
    pub fn suggest(&mut self, revision: u64, tracks: Vec<Track>) -> usize {
        if !self.magic || !self.shuffle || self.before_dj.is_some() || self.revision != revision {
            return 0;
        }
        let mut names: HashSet<String> = self.context_tracks.iter().map(song_key).collect();
        let fresh: Vec<Track> = tracks
            .into_iter()
            .filter(|t| t.is_playable() && !t.uri.is_empty() && !self.is_blocked(t))
            .filter(|t| !self.seen_uris.contains(&t.uri) && names.insert(song_key(t)))
            .collect();
        let uris: Vec<String> = fresh.iter().map(|t| t.uri.clone()).collect();
        let added = self.weave(fresh);
        self.seen_uris.extend(uris.into_iter().take(added));
        added
    }

    /// Takes away the suggestions still to come that are in `uris`.
    fn withdraw(&mut self, uris: &[String]) {
        let (own, pos) = (self.own_len(), self.shuffle_pos);
        let tracks = &self.context_tracks;
        let mut n = 0;
        self.shuffle_order.retain(|&i| {
            n += 1;
            n <= pos + 1 || i < own || !uris.contains(&tracks[i].uri)
        });
    }

    pub fn set_magic(&mut self, on: bool) {
        let new = on && !self.magic;
        self.magic = on;
        if new {
            self.order_rest();
        }
        if !on {
            // The ones already heard stay, to go back to.
            let (own, pos) = (self.own_len(), self.shuffle_pos);
            let mut n = 0;
            self.shuffle_order.retain(|&i| {
                n += 1;
                n <= pos + 1 || i < own
            });
        }
    }

    pub fn current_track(&self) -> Option<Track> {
        if let Some(t) = self
            .autoplay_current
            .and_then(|i| self.autoplay_tracks.get(i))
        {
            return Some(t.clone());
        }
        self.context_tracks.get(self.context_index).cloned()
    }

    pub fn set_shuffle(&mut self, on: bool) {
        // The DJ orders its own set: this is for what's put on after it.
        if let Some(b) = &mut self.before_dj {
            b.0 = on;
            return;
        }
        if self.shuffle == on {
            return;
        }
        self.shuffle = on;
        let own = self.own_len();
        if self.context_index >= own {
            // From a suggestion, go on from the context's song before it.
            let heard = &self.shuffle_order[..(self.shuffle_pos + 1).min(self.shuffle_order.len())];
            self.context_index = heard.iter().rev().copied().find(|&i| i < own).unwrap_or(0);
        }
        if !on {
            self.shuffle_order.clear();
        }
        self.reset_shuffle(self.context_index);
    }

    pub fn toggle_shuffle(&mut self) {
        self.set_shuffle(!self.before_dj.map_or(self.shuffle, |b| b.0));
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat = match self.repeat {
            RepeatMode::Off => RepeatMode::Context,
            RepeatMode::Context => RepeatMode::Track,
            RepeatMode::Track => RepeatMode::Off,
        };
        self.repeat
    }

    fn next_context_index(&mut self, _auto: bool) -> Option<usize> {
        let len = self.context_tracks.len();
        if len == 0 {
            return None;
        }
        if self.shuffle {
            if self.shuffle_order.len() < self.own_len() {
                self.reset_shuffle(self.context_index);
            }
            let mut n = self.shuffle_pos + 1;
            while n < self.shuffle_order.len() {
                let idx = self.shuffle_order[n];
                if idx < len {
                    self.shuffle_pos = n;
                    return Some(idx);
                }
                n += 1;
            }
            if self.repeat == RepeatMode::Context {
                let order = self.next_round();
                let start = *order.first()?;
                self.reset_shuffle(start);
                self.shuffle_order = order;
                return Some(start);
            }
            None
        } else {
            let n = self.context_index + 1;
            if n < len {
                Some(n)
            } else if self.repeat == RepeatMode::Context {
                Some(0)
            } else {
                None
            }
        }
    }

    /// Returns the next playable track, taking the user queue first.
    pub fn next_track(&mut self, auto: bool) -> Option<Track> {
        self.flows = true;
        let from = self.spot();
        let to = self.step_on(auto);
        self.went(from, to)
    }
    fn step_on(&mut self, auto: bool) -> Option<Track> {
        while let Some(track) = self.up_next.first().cloned() {
            self.up_next.remove(0);
            if track.is_playable() && !self.is_blocked(&track) {
                return Some(track);
            }
        }
        let len = self.context_tracks.len();
        for _ in 0..len.max(1) {
            let Some(idx) = self.next_context_index(auto) else {
                break;
            };
            self.context_index = idx;
            if let Some(track) = self.context_tracks.get(idx) {
                if track.is_playable()
                    && !self.is_blocked(track)
                    && !self.unheard(track)
                {
                    self.autoplay_current = None;
                    return Some(track.clone());
                }
            }
        }
        while self.autoplay_next < self.autoplay_tracks.len() {
            let idx = self.autoplay_next;
            self.autoplay_next += 1;
            if let Some(track) = self.autoplay_tracks.get(idx).cloned() {
                if track.is_playable() && !self.is_blocked(&track) {
                    self.autoplay_current = Some(idx);
                    return Some(track);
                }
            }
        }
        None
    }

    /// The song heard before this one, in this list or in the one before; without any, the
    /// one that comes before in the list. The caller handles starting it again itself.
    pub fn previous_track(&mut self) -> Option<Track> {
        let to = self.back();
        self.flows = false;
        to
    }
    fn back(&mut self) -> Option<Track> {
        while let Some(s) = self.trail.pop() {
            if self.is_blocked(&s.song) || self.unheard(&s.song) {
                continue;
            }
            let song = self.go_back(s);
            self.now = Some(song.clone());
            return Some(song);
        }
        if let Some(mut old) = self.older.take() {
            old.set_shuffle(self.shuffle);
            old.set_magic(self.magic);
            (old.repeat, old.auto_advance, old.every, old.sure) = (self.repeat, self.auto_advance, self.every, self.sure);
            old.blocked_artists = std::mem::take(&mut self.blocked_artists);
            // What was asked to come next still does.
            old.up_next.splice(0..0, std::mem::take(&mut self.up_next));
            old.revision = self.revision.wrapping_add(1);
            *self = *old;
            return self.now.clone();
        }
        let to = self.step_back();
        self.went(None, to)
    }
    fn step_back(&mut self) -> Option<Track> {
        let len = self.context_tracks.len();
        if len == 0 {
            return None;
        }
        if let Some(mut cur) = self.autoplay_current {
            while cur > 0 {
                cur -= 1;
                if let Some(t) = self.autoplay_tracks.get(cur) {
                    if t.is_playable() && !self.is_blocked(t) {
                        self.autoplay_current = Some(cur);
                        self.autoplay_next = cur + 1;
                        return Some(t.clone());
                    }
                }
            }
            self.autoplay_current = None;
            self.autoplay_next = 0;
            if let Some(t) = self.context_tracks.get(self.context_index) {
                if t.is_playable() && !self.is_blocked(t) {
                    return Some(t.clone());
                }
            }
        }
        if self.shuffle {
            if self.shuffle_order.len() < self.own_len() {
                self.reset_shuffle(self.context_index);
                return None;
            }
            while self.shuffle_pos > 0 {
                self.shuffle_pos -= 1;
                let idx = self.shuffle_order[self.shuffle_pos];
                if let Some(t) = self.context_tracks.get(idx) {
                    if t.is_playable() && !self.is_blocked(t) {
                        self.context_index = idx;
                        return Some(t.clone());
                    }
                }
            }
            None
        } else if self.skip_dj_speech && self.before_dj.is_some() {
            let idx = (0..self.context_index).rev().find(|i| {
                let t = &self.context_tracks[*i];
                t.narration.is_none() && !self.is_blocked(t)
            })?;
            self.context_index = idx;
            self.context_tracks.get(idx).cloned()
        } else {
            if self.context_index > 0 {
                for idx in (0..self.context_index).rev() {
                    if let Some(t) = self.context_tracks.get(idx) {
                        if t.is_playable() && !self.is_blocked(t) {
                            self.context_index = idx;
                            return Some(t.clone());
                        }
                    }
                }
            }
            if self.repeat == RepeatMode::Context {
                for idx in (0..len).rev() {
                    if let Some(t) = self.context_tracks.get(idx) {
                        if t.is_playable() && !self.is_blocked(t) {
                            self.context_index = idx;
                            return Some(t.clone());
                        }
                    }
                }
            }
            None
        }
    }

    pub fn play_context_index(&mut self, idx: usize) -> Option<Track> {
        let track = self.context_tracks.get(idx)?.clone();
        if self.shuffle {
            // It plays now, after what was heard, and the rest of the order stays.
            let at = self.shuffle_order.iter().position(|&i| i == idx)?;
            self.shuffle_order.remove(at);
            self.shuffle_pos = (self.shuffle_pos + (at > self.shuffle_pos) as usize).min(self.shuffle_order.len());
            self.shuffle_order.insert(self.shuffle_pos, idx);
            self.context_index = idx;
            self.autoplay_current = None;
            return Some(track);
        }
        self.context_index = idx;
        self.autoplay_current = None;
        Some(track)
    }

    pub fn add_to_queue(&mut self, track: Track) {
        self.up_next.push(track);
    }

    pub fn play_next(&mut self, track: Track) {
        self.up_next.insert(0, track);
    }

    /// Upcoming list: user queue first, then context order (respecting shuffle
    /// and repeat-context wrapping).
    pub fn upcoming(&self, limit: usize) -> Vec<UpcomingItem> {
        let mut out = Vec::new();
        // What can't be played is passed over, so it isn't announced either.
        let skipped = |t: &Track| !t.is_playable() || self.is_blocked(t);
        for (i, t) in self.up_next.iter().enumerate() {
            if skipped(t) {
                continue;
            }
            if out.len() >= limit {
                return out;
            }
            out.push(UpcomingItem {
                source: UpcomingSource::UserQueue(i),
                track: t.clone(),
            });
        }
        let len = self.context_tracks.len();
        if len == 0 {
            return out;
        }
        if self.shuffle && self.shuffle_order.len() >= self.own_len() {
            let mut n = self.shuffle_pos + 1;
            while n < self.shuffle_order.len() && out.len() < limit {
                let idx = self.shuffle_order[n];
                if let Some(t) = self.context_tracks.get(idx) {
                    if !skipped(t) {
                        out.push(UpcomingItem {
                            source: UpcomingSource::Context(idx),
                            track: t.clone(),
                        });
                    }
                }
                n += 1;
            }
            if self.repeat == RepeatMode::Context && out.len() < limit {
                let round = self.next_round().into_iter().filter_map(|i| Some((i, self.context_tracks.get(i)?)));
                let left = limit - out.len();
                out.extend(round.filter(|(_, t)| !skipped(t)).take(left).map(|(i, t)| UpcomingItem {
                    source: UpcomingSource::Context(i),
                    track: t.clone(),
                }));
            }
        } else {
            for idx in self.context_index + 1..len {
                if self.skip_dj_speech && self.context_tracks[idx].narration.is_some() {
                    continue;
                }
                if skipped(&self.context_tracks[idx]) {
                    continue;
                }
                if out.len() >= limit {
                    return out;
                }
                out.push(UpcomingItem {
                    source: UpcomingSource::Context(idx),
                    track: self.context_tracks[idx].clone(),
                });
            }
            if self.repeat == RepeatMode::Context {
                for idx in 0..=self.context_index.min(len - 1) {
                    if out.len() >= limit {
                        break;
                    }
                    if let Some(t) = self.context_tracks.get(idx) {
                        if skipped(t) {
                            continue;
                        }
                        out.push(UpcomingItem {
                            source: UpcomingSource::Context(idx),
                            track: t.clone(),
                        });
                    }
                }
            }
        }
        if self.repeat != RepeatMode::Context {
            let mut idx = self.autoplay_next;
            while idx < self.autoplay_tracks.len() && out.len() < limit {
                if let Some(t) = self.autoplay_tracks.get(idx) {
                    if !skipped(t) {
                        out.push(UpcomingItem {
                            source: UpcomingSource::Autoplay(idx),
                            track: t.clone(),
                        });
                    }
                }
                idx += 1;
            }
        }
        out
    }

    /// Reorders an item inside the current upcoming snapshot. Tracks can move
    /// within the user queue, the context order or the autoplay tail.
    pub fn move_upcoming(&mut self, from: usize, to: usize) -> bool {
        if from == to {
            return false;
        }
        let items = self.upcoming(usize::MAX);
        let (Some(a), Some(b)) = (items.get(from), items.get(to)) else {
            return false;
        };
        match (a.source, b.source) {
            (UpcomingSource::UserQueue(fi), UpcomingSource::UserQueue(ti)) => {
                if fi >= self.up_next.len() || ti >= self.up_next.len() {
                    return false;
                }
                let track = self.up_next.remove(fi);
                self.up_next.insert(ti, track);
                true
            }
            (UpcomingSource::Context(fi), UpcomingSource::Context(ti)) => {
                if fi == ti {
                    return false;
                }
                if self.shuffle {
                    let Some(fp) = self.shuffle_order.iter().position(|x| *x == fi) else {
                        return false;
                    };
                    let Some(tp) = self.shuffle_order.iter().position(|x| *x == ti) else {
                        return false;
                    };
                    if fp <= self.shuffle_pos || tp <= self.shuffle_pos {
                        return false;
                    }
                    let idx = self.shuffle_order.remove(fp);
                    self.shuffle_order.insert(tp, idx);
                    self.moved = true;
                    true
                } else {
                    if fi >= self.context_tracks.len()
                        || ti >= self.context_tracks.len()
                        || fi == self.context_index
                        || ti == self.context_index
                    {
                        return false;
                    }
                    let current = self.context_index;
                    let track = self.context_tracks.remove(fi);
                    self.context_tracks.insert(ti, track);
                    let mut c = current;
                    if fi < c {
                        c -= 1;
                    }
                    if ti <= c {
                        c += 1;
                    }
                    self.context_index = c.min(self.context_tracks.len().saturating_sub(1));
                    true
                }
            }
            (UpcomingSource::Autoplay(fi), UpcomingSource::Autoplay(ti)) => {
                if fi >= self.autoplay_tracks.len()
                    || ti >= self.autoplay_tracks.len()
                    || fi == ti
                    || self.autoplay_current == Some(fi)
                    || self.autoplay_current == Some(ti)
                {
                    return false;
                }
                let track = self.autoplay_tracks.remove(fi);
                self.autoplay_tracks.insert(ti, track);
                if let Some(cur) = self.autoplay_current {
                    let mut c = cur;
                    if fi < c {
                        c -= 1;
                    }
                    if ti <= c {
                        c += 1;
                    }
                    self.autoplay_current = Some(c);
                }
                true
            }
            _ => false,
        }
    }

    /// Selects an item from the current upcoming snapshot by index.
    pub fn select_upcoming(&mut self, upcoming_index: usize) -> Option<Track> {
        self.flows = false;
        let from = self.spot();
        let to = self.pick_upcoming(upcoming_index);
        self.went(from, to)
    }
    fn pick_upcoming(&mut self, upcoming_index: usize) -> Option<Track> {
        let items = self.upcoming(usize::MAX);
        let item = items.get(upcoming_index)?;
        match item.source {
            UpcomingSource::UserQueue(i) => {
                if i < self.up_next.len() {
                    let track = self.up_next.remove(i);
                    Some(track)
                } else {
                    None
                }
            }
            UpcomingSource::Context(idx) => self.play_context_index(idx),
            UpcomingSource::Autoplay(idx) => {
                if idx >= self.autoplay_tracks.len() {
                    return None;
                }
                self.autoplay_current = Some(idx);
                self.autoplay_next = idx + 1;
                self.autoplay_tracks.get(idx).cloned()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Background engine

struct Switching {
    song: String,
    /// Nobody asked for it: the better copy was found with the song already playing.
    alone: bool,
    /// The service that was asked for.
    to: Option<Service>,
    rx: Receiver<Option<Ready>>,
    /// The search goes on while somebody keeps this.
    _keep: Arc<()>,
}
/// The other copy, open and ready to be heard.
struct Ready {
    uri: String,
    /// How much further it is than the one playing, in ms.
    ahead: i64,
    copy: copies::Copy,
}
/// The other copy already at its output, silent, until the one playing gets to `meet`.
struct Beside {
    output: AudioOutput,
    uri: String,
    ahead: i64,
    meet: u64,
    label: String,
    long: u64,
}
/// How many songs of what's coming are shown, unless more are asked for.
const AHEAD: usize = 64;
/// With fewer than these ahead, more are looked for.
const MORE_AT: usize = 20;
struct AutoplayJob {
    /// The list it was asked for.
    revision: u64,
    rx: Receiver<Result<Vec<Track>, String>>,
}

struct PrefetchJob {
    uri: String,
    /// The song, to look for its better copy first.
    twin_of: Option<(Track, copies::Choice)>,
    /// Only pointed at: its start is enough.
    start: bool,
    cache: AudioCache,
    prefetching: Arc<Mutex<HashSet<String>>>,
}

struct Engine {
    output: Option<String>,
    shared: Arc<Mutex<Arc<PlayerState>>>,
    rx: Receiver<PlayerCommand>,
    sp: SpClient,
    session: AuthSession,
    cache: AudioCache,
    rt: tokio::runtime::Runtime,
    queue: QueueModel,
    state: PlayerState,
    player: Option<AudioOutput>,
    pending: Option<Track>,
    pending_seek: Option<u64>,
    transfer_sync: Option<(Instant, u64, String)>,
    stop_requested: bool,
    prefetching: Arc<Mutex<HashSet<String>>>,
    prefetch_tx: Sender<PrefetchJob>,
    autoplay: Option<AutoplayJob>,
    guide: Option<Guide>,
    /// The next song, when it was last made ready.
    ready: String,
    /// When to ask again for more songs, and how many times it gave nothing new.
    autoplay_wait: Option<Instant>,
    /// Milliseconds that the end of a song goes over the start of the next.
    overlap: u64,
    /// The song before, going out, and when it's gone.
    tail: Option<(AudioOutput, Instant)>,
    /// The one that was passed by, going quiet by itself: the next one doesn't wait for it.
    leaving: Option<(AudioOutput, Instant)>,
    autoplay_dry: usize,
    eq: Arc<EqShared>,
    /// The pending track was chosen by playback finishing, not by a user action.
    pending_auto: bool,
    auto_skips: u8,
    dj_levels: Vec<f32>,
    /// What the YouTube stream playing is ("Opus 251 kbps").
    youtube_label: String,
    /// The YouTube play being noted in the account's history.
    listening: Option<rustify_youtube::Listening>,
    /// The YouTube song whose download broke, where, and how many times there.
    reopened: Option<(String, u64, u8)>,
    /// Opening again didn't help: the song to play from another copy, or to pass over.
    broken: Option<String>,
    /// Songs passed over in a row because they broke.
    broken_skips: u8,
    prefer: copies::Choice,
    /// The other copy being made ready: which one and how much further it is.
    switching: Option<Switching>,
    /// The copy to open next, chosen by hand.
    forced: Option<String>,
    /// Whether to see if the song playing has a better copy.
    improve: bool,
    /// When the better copy is looked for again, as it couldn't come, and how many times it was.
    improve_at: Option<Instant>,
    /// When the song being opened was asked for.
    began: Instant,
    improved: u8,
    /// How many of what's coming the interface wants to see.
    ahead: usize,
    start_paused: bool,
    /// The output it was playing on is gone: the same song opens again as it was.
    lost: bool,
    tunes: (Tune, HashMap<String, Tune>),
    fading: Option<(Instant, Duration)>,
    /// It stopped by itself after a song: playing goes on with the next.
    slept: bool,
    /// What's really open, which may be the other service's copy.
    opened: String,
}
/// Waits for a copy that's already being downloaded, so it isn't asked for twice.
async fn arrived(coming: &Mutex<HashSet<String>>, uri: &str) {
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(8) && coming.lock().is_ok_and(|c| c.contains(uri)) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
/// The copies of a song that were tried already.
#[derive(Default)]
struct Tried {
    uri: String,
    better: bool,
    /// The copies that didn't open.
    gone: Vec<String>,
    /// How many times it was asked for again after a while.
    waited: u8,
    /// Whether YouTube's copy was looked for to begin with.
    lead: bool,
    /// What was kept in the disk couldn't be read: it was downloaded again.
    again: bool,
}

impl Engine {
    fn new(
        shared: Arc<Mutex<Arc<PlayerState>>>,
        rx: Receiver<PlayerCommand>,
        sp: SpClient,
        session: AuthSession,
        cache: AudioCache,
        rt: tokio::runtime::Runtime,
        eq: Arc<EqShared>,
    ) -> Self {
        let state = PlayerState {
            auto_advance: true,
            ..Default::default()
        };
        let (prefetch_tx, prefetch_rx) = mpsc::channel::<PrefetchJob>();
        let prefetch_session = session.clone();
        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            else {
                return;
            };
            let _guard = rt.enter();
            let sp = SpClient::new(ApiClient::from_session(&prefetch_session));
            let permits = Arc::new(tokio::sync::Semaphore::new(4));
            let handle = rt.handle().clone();
            while let Ok(job) = prefetch_rx.recv() {
                let sp = sp.clone();
                let permits = permits.clone();
                handle.spawn(async move {
                    let Ok(permit) = permits.acquire_owned().await else {
                        return;
                    };
                    let mut uri = job.uri.clone();
                    if let Some((t, choice)) = &job.twin_of {
                        if job.start {
                            let _ = twin::find(sp.api(), t).await;
                        } else {
                            copies::look(&sp, t, &job.cache).await;
                        }
                        let twin = twin::known(&t.uri).flatten().filter(|w| w.exact || choice.picks.contains_key(&t.uri));
                        if let Some(better) = twin.filter(|w| choice.swaps(&t.uri, &w.uri)) {
                            uri = better.uri;
                        }
                    }
                    if let Some(id) = track_id(&uri) {
                        rustify_youtube::engine().prepare(id, !job.start, &job.cache);
                    } else if job.cache.open(&uri).is_none() {
                        // Whoever wants it now doesn't wait for this one's turn.
                        let mine = |on: bool| job.prefetching.lock().is_ok_and(|mut g| if on { g.insert(job.uri.clone()) } else { g.remove(&job.uri) });
                        drop(permit);
                        mine(false);
                        let alone = matches!(twin::known(&job.uri), Some(None));
                        if !pace::turn(&job.uri, alone, true, || job.cache.open(&uri).is_some()).await || !mine(true) {
                            return;
                        }
                        let start = Instant::now();
                        let came = copies::bring(&sp, &uri, &job.cache).await.is_ok();
                        QUICK.store(came && start.elapsed() < Duration::from_secs(3), std::sync::atomic::Ordering::Relaxed);
                    }
                    if let Ok(mut guard) = job.prefetching.lock() {
                        guard.remove(&job.uri);
                    }
                });
            }
        });
        Self {
            output: None,
            shared,
            rx,
            sp,
            session,
            cache,
            rt,
            queue: QueueModel::new(),
            state,
            player: None,
            pending: None,
            pending_seek: None,
            transfer_sync: None,
            stop_requested: false,
            prefetching: Arc::new(Mutex::new(HashSet::new())),
            prefetch_tx,
            autoplay: None,
            guide: None,
            ready: String::new(),
            autoplay_wait: None,
            overlap: 0,
            tail: None,
            leaving: None,
            autoplay_dry: 0,
            eq,
            pending_auto: false,
            auto_skips: 0,
            dj_levels: Vec::new(),
            youtube_label: String::new(),
            listening: None,
            reopened: None,
            broken: None,
            broken_skips: 0,
            prefer: Default::default(),
            switching: None,
            forced: None,
            improve: false,
            improve_at: None,
            began: Instant::now(),
            improved: 0,
            ahead: AHEAD,
            start_paused: false,
            lost: false,
            tunes: Default::default(),
            fading: None,
            slept: false,
            opened: String::new(),
        }
    }

    fn can_autoplay(&self) -> bool {
        self.queue.aside.is_none() && self.queue.before_dj.is_none() && self.queue.auto_advance && self.queue.repeat == RepeatMode::Off
    }

    /// Puts away what's playing with its queue, if it isn't already.
    fn put_aside(&mut self) -> Option<Box<Aside>> {
        if let Some(a) = self.queue.aside.take() {
            return Some(a);
        }
        let song = self.state.now_playing.clone()?;
        let q = &self.queue;
        let clip = QueueModel {
            revision: q.revision.wrapping_add(1),
            skip_dj_speech: q.skip_dj_speech,
            blocked_artists: q.blocked_artists.clone(),
            shuffle: q.shuffle,
            magic: q.magic,
            every: q.every,
            sure: q.sure,
            ..Default::default()
        };
        let playing = self.state.playing || self.state.audio_loading;
        let queue = std::mem::replace(&mut self.queue, clip);
        Some(Box::new(Aside { queue, song, at: self.state.position_ms, playing }))
    }
    /// Playback context used for autoplay resolution: the real context URI,
    /// or the track itself for single-track playback. It goes on from the last song there
    /// is ahead, and from the ones before it when that one gave nothing new.
    fn autoplay_seed(&self) -> Option<(String, String, Track)> {
        let mut last = self.queue.upcoming(MORE_AT + 1).into_iter().map(|u| u.track).filter(|t| Service::of(&t.uri).is_some()).collect::<Vec<_>>();
        last.reverse();
        last.extend(self.state.now_playing.clone().filter(|t| Service::of(&t.uri).is_some()));
        if last.is_empty() {
            return None;
        }
        let seed = last.swap_remove(self.autoplay_dry % last.len());
        if track_id(&seed.uri).is_some() {
            return Some((seed.uri.clone(), seed.uri.clone(), seed));
        }
        // A mixed or YouTube list means nothing to Spotify: go on from the song. So does
        // what follows what was already added.
        let context = if self.queue.context_uri.is_empty()
            || !self.queue.autoplay_tracks.is_empty()
            || self.autoplay_dry > 0
            || self.queue.context_uri.starts_with("rustify:")
            || rustify_youtube::convert::is_youtube(&self.queue.context_uri)
        {
            seed.uri.clone()
        } else {
            self.queue.context_uri.clone()
        };
        if !context.starts_with("spotify:") || rustify_core::local_files::is_local_uri(&context) {
            return None;
        }
        let context = if context == catalog::COLLECTION_TRACKS_URI {
            catalog::LIKED_SONGS_URI.to_string()
        } else {
            context
        };
        Some((context, seed.uri.clone(), seed))
    }

    /// Gets more songs in the background while there are still some ahead, so what's
    /// coming never ends.
    fn maybe_prefetch_autoplay(&mut self) {
        let want = MORE_AT.max(self.ahead.saturating_sub(AHEAD / 2));
        if self.autoplay.is_some() || !self.can_autoplay() || self.autoplay_wait.is_some_and(|at| Instant::now() < at) || self.queue.upcoming(want).len() >= want {
            return;
        }
        let Some((context, recent, song)) = self.autoplay_seed() else {
            return;
        };
        let revision = self.queue.revision;
        let (tx, rx) = mpsc::channel();
        let session = self.session.clone();
        // After what already goes on, from its last song; not one that came round again.
        let guide = self.guide.clone().filter(|_| self.autoplay_dry == 0);
        let q = &self.queue;
        let own = &q.context_tracks[..q.own_len()];
        let mut around = vec![song.clone()];
        around.extend(q.autoplay_tracks.iter().rev().chain(own).take(600).cloned());
        std::thread::spawn(move || {
            let res = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt.block_on(async {
                    let api = ApiClient::from_session(&session);
                    if let Some(guide) = guide {
                        let found = tokio::time::timeout(Duration::from_secs(9), guide(api.clone(), around)).await.unwrap_or_default();
                        if found.len() > 4 {
                            return Ok(found);
                        }
                    }
                    // What the other service would go on with, if it knows the song.
                    let other = async {
                        let twin = twin::find(&api, &song).await?.uri;
                        go_on(&api, &twin, &twin).await.ok()
                    };
                    let other = tokio::time::timeout(Duration::from_secs(9), other);
                    let (own, other) = tokio::join!(go_on(&api, &context, &recent), other);
                    match (own, other.ok().flatten()) {
                        (Ok(own), Some(other)) => Ok(in_turns(own, other)),
                        (Err(_), Some(other)) => Ok(other),
                        (own, None) => own,
                    }
                }),
                Err(e) => Err(e.to_string()),
            };
            let _ = tx.send(res);
        });
        self.autoplay = Some(AutoplayJob { revision, rx });
    }
    /// Takes the songs that came. Nothing new means asking from another song, a bit later.
    fn add_autoplay(&mut self, found: Result<Vec<Track>, String>) -> usize {
        let added = found.map_or(0, |tracks| self.queue.append_autoplay(tracks));
        if added > 0 {
            (self.autoplay_wait, self.autoplay_dry) = (None, 0);
        } else {
            self.autoplay_dry += 1;
            let wait = [1, 2, 5, 15, 40][self.autoplay_dry.min(5) - 1];
            self.autoplay_wait = Some(Instant::now() + Duration::from_secs(wait));
        }
        added
    }

    /// Moves a finished autoplay prefetch into the queue while the last context
    /// track is still playing. This makes manual Next work at the end and lets
    /// `upcoming` show the continuation immediately.
    fn absorb_autoplay(&mut self) {
        let Some(job) = &self.autoplay else { return };
        let revision = job.revision;
        let found = match job.rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(e) => Err(e.to_string()),
            Ok(found) => found,
        };
        self.autoplay = None;
        if revision != self.queue.revision {
            return;
        }
        let first = self.queue.upcoming(1).is_empty();
        if self.add_autoplay(found) > 0 {
            self.sync_queue_state();
            self.publish();
            if first && self.state.playing && self.queue.auto_advance {
                self.prefetch_next();
            }
        }
    }

    fn empty_next(&mut self) {
        self.state.empty_next_serial = self.state.empty_next_serial.wrapping_add(1);
        self.publish();
    }

    /// Manual Next at the end of a context: fetch/attach autoplay and start it.
    fn next_from_autoplay(&mut self) -> bool {
        if !self.can_autoplay() || self.autoplay_seed().is_none() {
            self.empty_next();
            return false;
        }
        self.state.playing = false;
        self.state.paused = false;
        self.state.audio_loading = true;
        self.state.format_label = "Finding more music…".into();
        self.publish();
        self.fade_player();
        self.player = None;
        self.autoplay_wait = None;
        self.maybe_prefetch_autoplay();
        if let Some(tracks) = self.wait_for_autoplay() {
            if self.stop_requested || self.pending.is_some() {
                return true;
            }
            if self.add_autoplay(Ok(tracks)) > 0 {
                if let Some(t) = self.queue.next_track(true) {
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.pending_seek = None;
                    self.pending_auto = false;
                    self.auto_skips = 0;
                    return true;
                }
            }
        }
        if self.pending.is_some() || self.halted() {
            return true;
        }
        self.state.audio_loading = false;
        self.state.format_label.clear();
        self.empty_next();
        true
    }

    /// Waits for the prefetched autoplay batch while keeping player commands
    /// responsive. Returns `None` on stop/context change/error.
    fn wait_for_autoplay(&mut self) -> Option<Vec<Track>> {
        let started = Instant::now();
        loop {
            while let Ok(cmd) = self.rx.try_recv() {
                match cmd {
                    PlayerCommand::Stop => {
                        self.pending = None;
                        self.pending_seek = None;
                        self.stop_requested = true;
                        self.state.playing = false;
                        self.state.paused = false;
                        self.state.audio_loading = false;
                        self.state.position_ms = 0;
                        self.state.format_label.clear();
                        self.autoplay = None;
                        self.publish();
                        return None;
                    }
                    // It stays there: what comes is asked for again when it goes on.
                    PlayerCommand::TogglePause | PlayerCommand::SetPaused(true) => {
                        self.state.playing = false;
                        self.state.paused = true;
                        self.state.audio_loading = false;
                        self.state.format_label.clear();
                        self.slept = true;
                        self.publish();
                        return None;
                    }
                    other => {
                        let changes = self.apply_meta_command(other);
                        if changes {
                            self.autoplay = None;
                            self.state.audio_loading = false;
                            self.state.format_label.clear();
                            return None;
                        }
                    }
                }
            }
            let result = match self.autoplay.as_ref() {
                Some(job) => match job.rx.try_recv() {
                    Ok(res) => Some(res),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => {
                        Some(Err("autoplay worker stopped".to_string()))
                    }
                },
                None => return None,
            };
            if let Some(res) = result {
                self.autoplay = None;
                return match res {
                    Ok(tracks) if !tracks.is_empty() => Some(tracks),
                    _ => None,
                };
            }
            if started.elapsed() > Duration::from_secs(20) {
                self.autoplay = None;
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn point_at(&mut self, t: Track) {
        if t.duration_ms > 900_000 || !self.wants_copy(&t) {
            // What it would begin with, too.
            self.ready_start(&t);
            return self.prefetch_uri(&t.uri);
        }
        if self.prefetching.lock().is_ok_and(|mut g| g.insert(t.uri.clone())) {
            let _ = self.prefetch_tx.send(PrefetchJob { uri: t.uri.clone(), twin_of: Some((t, self.prefer.clone())), start: true, cache: self.cache.clone(), prefetching: self.prefetching.clone() });
        }
    }
    /// Asks for the best copy while the one to begin with is looked for: the first to be here
    /// sounds. Whether it's on its way.
    fn ask_early(&self, uri: &str) -> bool {
        if pace::refused(uri) {
            return false;
        }
        // It may be coming already, from when it was the next one.
        let coming = self.prefetching.lock().is_ok_and(|c| c.contains(uri));
        coming || pace::plenty() && self.fetch_early(uri)
    }
    fn fetch_early(&self, uri: &str) -> bool {
        if !self.prefetching.lock().is_ok_and(|mut c| c.insert(uri.to_owned())) {
            return false;
        }
        pace::now();
        let (sp, cache, coming, uri) = (self.sp.clone(), self.cache.clone(), self.prefetching.clone(), uri.to_owned());
        self.rt.spawn(async move {
            if let Err(e) = copies::bring(&sp, &uri, &cache).await {
                eprintln!("{uri}: {e}");
            }
            if let Ok(mut c) = coming.lock() {
                c.remove(&uri);
            }
        });
        true
    }
    /// Has ready what a song would begin with if Spotify's copy, that comes whole, isn't here
    /// when it's its turn: passing to it doesn't wait for anything.
    fn ready_start(&self, t: &Track) {
        if !self.waits(t, &t.uri) || self.kept(&t.uri).is_some() {
            return;
        }
        if let Some(known) = twin::known(&t.uri) {
            if let Some(id) = known.filter(|w| w.exact).and_then(|w| track_id(&w.uri).map(str::to_owned)) {
                rustify_youtube::engine().prepare(&id, false, &self.cache);
            }
            return;
        }
        let (api, t, cache) = (self.sp.api().clone(), t.clone(), self.cache.clone());
        self.rt.spawn(async move {
            let found = twin::find(&api, &t).await.filter(|w| w.exact);
            if let Some(id) = found.as_ref().and_then(|w| track_id(&w.uri)) {
                rustify_youtube::engine().prepare(id, false, &cache);
            }
        });
    }
    fn prefetch_uri(&mut self, uri: &str) {
        if uri.is_empty() || rustify_core::local_files::is_local_uri(uri) {
            return;
        }
        // Downloaded, it only has to be read.
        let kept = self.kept(uri);
        let uri = kept.as_deref().unwrap_or(uri);
        if self.state.is_playing()
            && self.state.now_playing.as_ref().is_some_and(|t| t.uri == uri)
        {
            return;
        }
        if let Some(id) = track_id(uri) {
            rustify_youtube::engine().prepare(id, false, &self.cache);
            return;
        }
        if self
            .prefetching
            .lock()
            .map(|g| g.contains(uri))
            .unwrap_or(false)
            || self.cache.open(uri).is_some()
        {
            return;
        }
        if let Ok(mut guard) = self.prefetching.lock() {
            if !guard.insert(uri.to_string()) {
                return;
            }
        }
        let job = PrefetchJob {
            twin_of: None,
            start: false,
            uri: uri.to_string(),
            cache: self.cache.clone(),
            prefetching: self.prefetching.clone(),
        };
        if self.prefetch_tx.send(job).is_err() {
            if let Ok(mut guard) = self.prefetching.lock() {
                guard.remove(uri);
            }
        }
    }

    /// Warm the shared in-memory/disk cache for the next queue item in the
    /// background so auto-advance can start without a network round trip.
    fn prefetch_next(&mut self) {
        if !self.queue.auto_advance || self.queue.repeat == RepeatMode::Track {
            return;
        }
        let more = rustify_core::data::beyond(QUICK.load(std::sync::atomic::Ordering::Relaxed));
        let mut upcoming = self.queue.upcoming(6).into_iter().map(|u| u.track).filter(|t| t.narration.is_none());
        let Some(next) = upcoming.next() else {
            return;
        };
        if self.wants_copy(&next) {
            let busy = self.prefetching.lock().map_or(true, |mut g| !g.insert(next.uri.clone()));
            if !busy {
                let job = PrefetchJob {
                    uri: next.uri.clone(),
                    twin_of: Some((next, self.prefer.clone())),
                    start: false,
                    cache: self.cache.clone(),
                    prefetching: self.prefetching.clone(),
                };
                let _ = self.prefetch_tx.send(job);
            }
            // Whoever passes by one often passes by the next too.
            for t in upcoming.filter(|t| t.duration_ms <= 600_000 && !rustify_core::local_files::is_local_uri(&t.uri)).take(more) {
                let busy = self.prefetching.lock().map_or(true, |mut g| !g.insert(t.uri.clone()));
                if !busy {
                    let twin_of = self.wants_copy(&t).then(|| (t.clone(), self.prefer.clone()));
                    let _ = self.prefetch_tx.send(PrefetchJob { uri: t.uri, twin_of, start: false, cache: self.cache.clone(), prefetching: self.prefetching.clone() });
                }
            }
            return;
        }
        if self.kept(&next.uri).is_some() {
            self.prefetch_uri(&next.uri);
            for t in upcoming.filter(|t| t.duration_ms <= 600_000).take(more) {
                self.point_at(t);
            }
            return;
        }
        if let Some(id) = track_id(&next.uri) {
            // Hour-long uploads only get their start ready.
            rustify_youtube::engine().prepare(id, next.duration_ms <= 600_000, &self.cache);
            for t in upcoming.filter(|t| t.duration_ms <= 600_000).take(more) {
                self.prefetch_uri(&t.uri);
            }
            return;
        }
        if next.uri.is_empty()
            || rustify_core::local_files::is_local_uri(&next.uri)
            || next.duration_ms > 10 * 60 * 1000
            || self
                .state
                .now_playing
                .as_ref()
                .map(|t| t.uri == next.uri)
                .unwrap_or(false)
        {
            return;
        }
        {
            let Ok(mut guard) = self.prefetching.lock() else {
                return;
            };
            if !guard.insert(next.uri.clone()) {
                return;
            }
        }
        self.ready_start(&next);
        let uri = next.uri;
        let job = PrefetchJob {
            twin_of: None,
            start: false,
            uri: uri.clone(),
            cache: self.cache.clone(),
            prefetching: self.prefetching.clone(),
        };
        if self.prefetch_tx.send(job).is_err() {
            if let Ok(mut guard) = self.prefetching.lock() {
                guard.remove(&uri);
            }
        }
        for t in upcoming.filter(|t| t.duration_ms <= 600_000 && (t.uri.starts_with("spotify:track:") || track_id(&t.uri).is_some())).take(more) {
            self.point_at(t);
        }
    }

    /// Tells which songs are worth making ready.
    fn tell_near(&self) {
        let now = self.queue.now.as_ref().or(self.state.now_playing.as_ref()).map(|t| t.uri.clone());
        let next = self.state.upcoming.iter().take(7).map(|u| u.track.uri.clone());
        let mut all = Vec::new();
        for (far, uri) in now.into_iter().map(|u| (0, u)).chain(next.enumerate().map(|(i, u)| (i + 1, u))) {
            if let Some(w) = twin::known(&uri).flatten() {
                all.push((far, w.uri));
            }
            all.push((far, uri));
        }
        pace::near(all);
    }
    fn publish(&self) {
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        *g = Arc::new(self.state.clone());
    }

    fn sync_queue_state(&mut self) {
        self.state.context_uri = self.queue.context_uri.clone();
        self.state.context_label = self.queue.context_label.clone();
        self.state.context_len = self.queue.context_tracks.len();
        self.state.context_revision = self.queue.revision;
        self.state.context_index = self.queue.context_index;
        self.state.aside = self.queue.aside.as_ref().map(|a| a.song.clone());
        self.state.shuffle = self.queue.shuffle;
        self.state.repeat = self.queue.repeat;
        self.state.magic = self.queue.magic && self.queue.shuffle;
        if self.state.suggested.len() != self.queue.suggested || self.queue.suggested > 0 {
            let own = self.queue.own_len();
            let uris = self.queue.context_tracks[own..].iter().map(|t| t.uri.clone());
            self.state.suggested = Arc::new(uris.collect());
        }
        self.state.auto_advance = self.queue.auto_advance;
        self.state.dj_says = self.queue.dj_says();
        self.state.upcoming = Arc::new(self.queue.upcoming(self.ahead));
        self.tell_near();
        // Another song comes next than the one made ready: this one has to be, too.
        let next = self.state.upcoming.first().map(|u| u.track.uri.clone()).unwrap_or_default();
        if self.player.is_some() && !self.state.audio_loading && self.state.playing && next != self.ready
            && rustify_core::data::next_from(self.state.position_ms, self.state.duration_ms) {
            self.ready = next;
            self.prefetch_next();
        }
    }

    /// How the song that's playing should sound. Speech stays as it was recorded.
    fn tune(&self) -> Tune {
        let song = self.state.now_playing.as_ref();
        if song.is_none_or(|t| t.narration.is_some()) {
            return Tune::default();
        }
        song.and_then(|t| self.tunes.1.get(&t.uri)).copied().unwrap_or(self.tunes.0)
    }
    /// The volume, less what a fade out has taken of it.
    fn loudness(&self) -> f32 {
        let left = self.fading.map_or(1., |(from, time)| 1. - (from.elapsed().as_secs_f32() / time.as_secs_f32().max(0.05)).min(1.));
        // Squared, as ears hear it go down evenly.
        self.state.volume * left * left
    }
    fn set_loudness(&self) {
        if let Some(player) = &self.player {
            player.set_volume(self.loudness());
        }
    }
    fn fade_player(&mut self) {
        const QUIET: Duration = Duration::from_millis(190);
        self.let_go();
        if let Some(player) = self.player.take() {
            if self.pending.is_some() {
                player.fade_out(Duration::ZERO);
                self.leaving = Some((player, Instant::now() + QUIET));
            } else {
                player.fade_out(QUIET);
            }
        }
    }
    /// Closes the one that was passed by, once it can't be heard: cut before, it would click.
    fn let_go(&mut self) {
        if let Some((_old, until)) = self.leaving.take() {
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
        }
    }

    fn fail(&mut self, message: String) {
        self.state.audio_loading = false;
        self.state.playing = false;
        self.state.paused = false;
        self.state.error = Some(if offline::no_network() { format!("offline: {message}") } else { message });
        self.state.error_serial = self.state.error_serial.wrapping_add(1);
        self.player = None;
        self.publish();
    }

    /// The listener paused or stopped it while it was loading: it isn't to sound.
    fn halted(&self) -> bool {
        self.stop_requested || self.state.paused
    }
    /// Takes a track queued by a command received while the previous load was
    /// in flight. Returns `false` when loading should stop.
    fn take_loaded_pending(&mut self, track: &mut Track, auto: &mut bool) -> bool {
        match self.pending.take() {
            Some(next) => {
                self.state.paused = false;
                self.stop_requested = false;
                *auto = self.pending_auto;
                self.pending_auto = false;
                *track = next;
                true
            }
            None => false,
        }
    }

    /// Whether the other service's copy of this song would sound better.
    fn wants_copy(&self, t: &Track) -> bool {
        self.kept(&t.uri).is_none() && self.prefer.looks(t)
    }
    /// Whether this copy, the one that sounds best, would keep the song waiting: Spotify's come
    /// whole before they sound, and YouTube's at once. Then the song begins with YouTube's and
    /// `find_better` goes on with this one from the same instant.
    fn waits(&self, t: &Track, copy: &str) -> bool {
        self.prefer.leads(t) && Service::of(copy) == Some(Service::Spotify) && self.cache.open(copy).is_none()
    }
    /// The downloaded file that plays for this song, unless the listener chose the other service's.
    fn kept(&self, uri: &str) -> Option<String> {
        let copy = offline::copy(uri)?.from;
        let other = self.prefer.picks.get(uri).is_some_and(|p| Service::of(&copy) != Some(*p));
        (!other || offline::no_network()).then_some(copy)
    }
    /// Gets the other copy ready while this one plays.
    fn switch(&mut self, to: Service) {
        let Some(t) = self.state.now_playing.clone().filter(|t| Service::of(&t.uri).is_some()) else { return };
        self.prefer.picks.insert(t.uri.clone(), to);
        for uri in twin::known(&t.uri).flatten().map(|w| w.uri).iter().chain([&t.uri]) {
            pace::forgive(uri);
        }
        self.improve = false;
        // Pressed again while it comes: it's already on its way.
        if self.switching.as_ref().is_some_and(|s| s.to == Some(to) && s.song == t.uri) {
            return;
        }
        self.switching = None;
        self.state.switching = false;
        if self.player.is_some() && Service::of(&self.opened) != Some(to) {
            self.get_ready(t, Some(to));
            self.state.switching = true;
        }
        self.publish();
    }
    /// Looks for the copy of that service, or for the best one if none is said.
    fn get_ready(&mut self, mut t: Track, to: Option<Service>) {
        let (tx, rx) = mpsc::channel();
        let (sp, cache, from, prefer) = (self.sp.clone(), self.cache.clone(), self.opened.clone(), self.prefer.clone());
        if t.duration_ms == 0 {
            t.duration_ms = self.state.duration_ms;
        }
        let song = t.uri.clone();
        let coming = self.prefetching.clone();
        let keep = Arc::new(());
        let wanted = Arc::downgrade(&keep);
        self.rt.spawn(async move {
            let find = async {
                let target = match to {
                    Some(to) if Service::of(&t.uri) == Some(to) => t.uri.clone(),
                    Some(_) => twin::find(sp.api(), &t).await?.uri,
                    None => {
                        copies::look(&sp, &t, &cache).await;
                        let twin = twin::known(&t.uri).flatten().filter(|w| w.exact || prefer.picks.contains_key(&t.uri))?;
                        if prefer.swaps(&t.uri, &twin.uri) { twin.uri } else { t.uri.clone() }
                    }
                };
                if target == from {
                    return None;
                }
                arrived(&coming, &target).await;
                let here = || track_id(&target).is_some() || cache.open(&target).is_some();
                if !here() {
                    // Passed by, it doesn't need the better one.
                    if to.is_none() {
                        tokio::time::sleep(pace::patience()).await;
                    }
                    if !copies::insist(&sp, &target, &cache, || wanted.strong_count() > 0).await {
                        return None;
                    }
                }
                let ahead = copies::beside(&sp, &from, &target, &cache).await?;
                let copy = copies::open(&sp, &target, &cache).await?;
                Some(Ready { uri: target, ahead, copy })
            };
            let _ = tx.send(tokio::time::timeout(Duration::from_secs(240), find).await.ok().flatten());
        });
        self.switching = Some(Switching { song, alone: to.is_none(), to, rx, _keep: keep });
    }
    /// Whether the copy that's playing isn't the one that should be.
    fn has_better(&self) -> bool {
        let Some(t) = &self.state.now_playing else { return false };
        if self.opened != t.uri {
            return !self.prefer.swaps(&t.uri, &self.opened) && !pace::given_up(&t.uri);
        }
        twin::known(&t.uri).flatten().is_some_and(|w| (w.exact || self.prefer.picks.contains_key(&t.uri)) && self.prefer.swaps(&t.uri, &w.uri) && !pace::given_up(&w.uri))
    }
    /// The song began with the copy at hand: if there's a better one it goes on with it.
    fn find_better(&mut self) {
        self.improve = false;
        let Some(t) = self.state.now_playing.clone() else { return };
        // Close to its end it isn't worth it.
        let left = self.state.duration_ms.saturating_sub(self.state.position_ms);
        if self.switching.is_some() || left < 20_000 || self.state.duration_ms > 900_000 || Service::of(&self.opened).is_none() {
            return;
        }
        if self.opened != t.uri && !self.prefer.swaps(&t.uri, &self.opened) || self.opened == t.uri && self.prefer.looks(&t) {
            copies::note(&t.uri, &format!("sounds from {}: looking for the best", self.opened));
            if let Some(id) = track_id(&self.opened) {
                // Its end isn't downloaded yet: most likely it won't be heard from there.
                rustify_youtube::engine().enough(id, true);
            }
            self.get_ready(t, None);
        }
    }
    /// Puts the other copy, once it's ready, at its output: silent, a little further on.
    fn line_up(&mut self, now: u64, long: u64) -> Option<Beside> {
        let answer = match self.switching.as_ref()?.rx.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(found) => found,
            Err(_) => None,
        };
        let Switching { song, alone, .. } = self.switching.take()?;
        let same = self.state.now_playing.as_ref().is_some_and(|t| t.uri == song);
        let ready = answer.filter(|_| same).and_then(|r| {
            let long = if r.copy.long > 0 { r.copy.long } else { long };
            let (rate, bits) = (r.copy.decoder.sample_rate(), r.copy.decoder.flac_bits());
            let label = self.label(r.copy.format, &r.copy.label, rate, bits);
            let meet = if self.state.paused { now } else { now + MEET };
            let from = meet.saturating_add_signed(r.ahead);
            let output = AudioOutput::play_decoder(r.copy.decoder, long, self.output.as_deref(), self.eq.clone(), self.loudness(), self.tune(), from).ok()?;
            output.pause();
            Some(Beside { output, uri: r.uri, ahead: r.ahead, meet, label, long })
        });
        if ready.is_none() {
            self.state.switching = false;
            if let Some(id) = track_id(&self.opened) {
                rustify_youtube::engine().enough(id, false);
            }
            // Spotify may just be busy: the best copy isn't given up at the first try.
            if same && alone && self.improved < 40 && self.has_better() {
                self.improved += 1;
                let rest = rustify_core::spclient::resting().unwrap_or_default();
                let own = self.state.now_playing.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
                let best = if self.opened == own { twin::known(&own).flatten().map(|w| w.uri).unwrap_or_default() } else { own };
                let asked = Duration::from_secs(if self.improved < 4 { 5 } else { 15 });
                self.improve_at = Some(Instant::now() + rest.max(asked).max(pace::back_in(&best)));
                copies::note(&best, &format!("not yet: again in {} s", rest.max(asked).max(pace::back_in(&best)).as_secs()));
            }
            if same && !alone {
                self.prefer.picks.remove(&song);
                self.state.switch_failed += 1;
            }
            self.publish();
        }
        ready
    }
    /// Goes on with the other copy from the same instant, one coming in as the other goes out.
    /// It gives back how long the song is now, and the one going out.
    fn cross(&mut self, beside: Beside) -> (u64, Option<AudioOutput>) {
        let Beside { output, uri, label, long, .. } = beside;
        copies::note(&uri, &format!("came in: {label}"));
        output.set_tune(self.tune());
        output.set_volume(self.loudness());
        if self.state.playing {
            output.resume();
        }
        self.state.position_ms = output.position_ms();
        let old = self.player.replace(output);
        if let Some(old) = &old {
            old.pause();
        }
        if let Some(id) = track_id(&self.opened) {
            // The rest of the one left behind isn't downloaded.
            rustify_youtube::engine().rest(id);
        }
        self.opened = uri;
        self.state.opened.clone_from(&self.opened);
        copies::learn(&self.opened, &label);
        self.state.format_label = label;
        self.state.duration_ms = long;
        self.state.switching = false;
        self.listening = None;
        self.listen();
        self.publish();
        (long, old)
    }
    fn listen(&mut self) {
        self.listening = (track_id(&self.opened).is_some())
            .then(|| self.state.now_playing.as_ref().and_then(|t| track_id(&t.uri)))
            .flatten()
            .and_then(|id| rustify_youtube::engine().listening(id));
    }
    fn label(&self, format: u32, youtube: &str, rate: u32, bits: Option<u32>) -> String {
        match bits.filter(|b| *b > 0) {
            Some(bits) => format!("FLAC {bits}-bit · {:.1} kHz", rate as f32 / 1000.),
            None if format == YOUTUBE => format!("{youtube} · {:.1} kHz", rate as f32 / 1000.),
            None => Self::audio_format_label(format, rate),
        }
    }
    /// Waits for `work` in short steps, minding commands. None if one asked for something
    /// else, or it took too long.
    fn wait<T>(&mut self, limit: Duration, work: impl std::future::Future<Output = T>) -> Option<T> {
        let mut work = Box::pin(work);
        let start = Instant::now();
        loop {
            let ready = self.rt.block_on(async { tokio::time::timeout(Duration::from_millis(15), work.as_mut()).await });
            if self.drain_during_load() {
                return None;
            }
            match ready {
                Ok(done) => return Some(done),
                Err(_) if start.elapsed() > limit => return None,
                Err(_) => (),
            }
        }
    }
    fn twin(&mut self, t: &Track, limit: Duration) -> Option<twin::Twin> {
        if let Some(known) = twin::known(&t.uri) {
            return known;
        }
        let (api, t) = (self.sp.api().clone(), t.clone());
        self.wait(limit, async move { twin::find(&api, &t).await }).flatten()
    }
    /// With no internet nothing opens, and passing over songs would only use up the queue:
    /// it waits for it to come back, for half a minute. Whether it's worth trying again.
    fn network_back(&mut self) -> bool {
        const PATIENCE: Duration = Duration::from_secs(5);
        if cfg!(test) {
            return false;
        }
        match self.wait(PATIENCE, online()) {
            Some(false) => offline::network(false),
            up => {
                if up.is_some() {
                    offline::network(true);
                }
                return false;
            }
        }
        // There's something downloaded to go on with.
        if self.queue.upcoming(AHEAD_OFFLINE).iter().any(|u| offline::here(&u.track.uri)) {
            return false;
        }
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(30) {
            self.wait(Duration::from_millis(1200), std::future::pending::<()>());
            if self.pending.is_some() || self.stop_requested || self.state.paused {
                return false;
            }
            if self.wait(PATIENCE, online()) == Some(true) {
                offline::network(true);
                return true;
            }
        }
        false
    }
    /// Another copy to try when `now` didn't open: the song's own, or its twin's. `same` if a
    /// copy that isn't quite the same recording won't do.
    fn another(&mut self, t: &Track, now: &str, tried: &mut Tried, same: bool) -> Option<String> {
        tried.gone.push(now.to_owned());
        if !tried.gone.contains(&t.uri) {
            return Some(t.uri.clone());
        }
        Service::of(&t.uri)?;
        self.twin(t, Duration::from_secs(6)).filter(|w| w.exact || !same).map(|w| w.uri).filter(|uri| !tried.gone.contains(uri))
    }
    /// With no copy left to try: whether it's worth asking for the song again, after waiting
    /// for what stopped it. `rest` is how long Spotify asked to be left alone.
    fn once_more(&mut self, tried: &mut Tried, rest: Option<Duration>) -> bool {
        let long = match (rest, tried.waited) {
            // The other copy is looked for again meanwhile: a list keeps its order.
            (Some(left), 0..12) => (left + Duration::from_millis(300)).min(Duration::from_secs(6)),
            (None, 0) => Duration::from_millis(900),
            _ => return false,
        };
        tried.waited += 1;
        tried.gone.clear();
        self.wait(long, std::future::pending::<()>());
        true
    }

    /// The next song, when the one that was to follow by itself can't play: one that's gone
    /// doesn't stop the queue.
    fn pass_over(&mut self, auto: bool) -> Option<Track> {
        if !(auto || self.queue.flows) || !self.queue.auto_advance || self.auto_skips.max(self.broken_skips) >= MAX_AUTO_SKIPS {
            return None;
        }
        self.queue.skip_now();
        let next = self.queue.next_track(true)?;
        self.auto_skips = self.auto_skips.saturating_add(1);
        self.broken_skips = self.broken_skips.saturating_add(1);
        self.pending_seek = None;
        self.sync_queue_state();
        Some(next)
    }

    /// With no connection, the songs that aren't downloaded are passed over.
    fn reachable(&mut self, track: Track) -> Track {
        let near = |t: &Track| t.narration.is_some() || offline::here(&t.uri);
        if !offline::no_network() || near(&track) || !self.queue.upcoming(AHEAD_OFFLINE).iter().any(|u| near(&u.track)) {
            return track;
        }
        for _ in 0..=AHEAD_OFFLINE {
            match self.queue.next_track(true) {
                Some(t) if near(&t) => {
                    self.pending_seek = None;
                    self.sync_queue_state();
                    return t;
                }
                Some(_) => (),
                None => break,
            }
        }
        track
    }
    fn start_pending(&mut self, mut track: Track) {
        let mut tried = Tried::default();
        // Load/decrypt/decode with command draining between blocking stages.
        let mut auto = self.pending_auto;
        self.pending_auto = false;
        if !auto {
            self.tail = None;
        }
        let mut clean_attempted = false;
        let mut play_uri = track.uri.clone();
        let mut forced = self.forced.take();
        // Opened again after the output was lost, or here for the first time: whichever copy it
        // begins with, the best one comes in as soon as it can.
        self.improve = true;
        (self.improve_at, self.improved) = (None, 0);
        // Going quiet was for the song before: one chosen by hand is heard.
        if !auto && forced.is_none() && !self.lost {
            self.fading = None;
        }
        let mut again = false;
        // The best copy, asked for at the same time as the one to begin with: the first to be here
        // sounds. `later` is that same one when it wasn't asked for yet.
        let mut early: Option<String> = None;
        let mut later: Option<String> = None;
        if forced.is_none() && !std::mem::take(&mut self.lost) {
            self.start_paused = false;
        }
        'load: loop {
            // Paused while another way of opening it was looked for: it stays there.
            if std::mem::replace(&mut again, true) && self.halted() {
                return;
            }
            if auto {
                let near = self.reachable(track.clone());
                if near.uri != track.uri {
                    play_uri = near.uri.clone();
                    track = near;
                }
            }
            track = self.begin_track(track);
            if let Some(clip) = &track.narration {
                match clip.decode() {
                    Ok(audio) => {
                        let window = (audio.sample_rate as usize / 40 * audio.channels as usize).max(1);
                        self.dj_levels = audio.samples.chunks(window).map(|samples| {
                            let energy = samples.iter().map(|s| s*s).sum::<f32>() / samples.len() as f32;
                            (energy.sqrt() * 5.).min(1.)
                        }).collect();
                        self.play_audio(track, 101, audio)
                    }
                    Err(_) => {
                        self.queue.skip_now();
                        if let Some(next) = self.queue.next_track(true) {
                            self.sync_queue_state();
                            track = next;
                            play_uri = track.uri.clone();
                            continue 'load;
                        }
                        self.fail("DJ voice unavailable".into());
                    }
                }
                return;
            }
            if rustify_core::local_files::is_local_uri(&track.uri) {
                self.state.format_label = "Decoding local file…".into();
                self.publish();
                let decoded = match rustify_core::local_files::path_for_uri(&track.uri) {
                    Some(path) => StreamDecoder::file(&path),
                    None => Err("local file is not registered (run local-scan)".into()),
                };
                if self.drain_during_load() {
                    if self.take_loaded_pending(&mut track, &mut auto) {
                        play_uri = track.uri.clone();
                        continue 'load;
                    }
                    return;
                }
                match decoded {
                    Ok(audio) => self.play_stream(track, 100, audio),
                    Err(e) => {
                        if let Some(next) = self.pass_over(auto) {
                            track = next;
                            play_uri = track.uri.clone();
                            continue 'load;
                        }
                        self.fail(format!("Decode error: {e}"));
                    }
                }
                return;
            }
            if tried.uri != track.uri {
                tried = Tried { uri: track.uri.clone(), ..Default::default() };
                // What was on its way was for the song before.
                (early, later) = (None, None);
            }
            if let Some(broken) = self.broken.take().filter(|b| *b == track.uri) {
                tried.better = true;
                let last = self.opened.clone();
                if let Some(uri) = self.another(&track, &last, &mut tried, false).filter(|uri| *uri != last) {
                    play_uri = uri;
                } else if self.pending.is_none() && !self.stop_requested {
                    self.queue.skip_now();
                    let next = if self.queue.auto_advance && self.broken_skips < MAX_AUTO_SKIPS { self.queue.next_track(true) } else { None };
                    let Some(next) = next.filter(|t| t.uri != broken) else {
                        let broken = if track_id(&last).is_some() { "YouTube Music: connection lost" } else { "Decode error: the song can't be read" };
                        self.fail(broken.into());
                        return;
                    };
                    self.broken_skips += 1;
                    self.pending_seek = None;
                    self.sync_queue_state();
                    track = next;
                    play_uri = track.uri.clone();
                    continue 'load;
                }
                if self.pending.is_none() && self.halted() {
                    return;
                }
                if self.take_loaded_pending(&mut track, &mut auto) {
                    play_uri = track.uri.clone();
                    continue 'load;
                }
            }
            if let Some(uri) = forced.take() {
                tried.better = true;
                play_uri = uri;
            }
            if !tried.better {
                if let Some(kept) = self.kept(&track.uri) {
                    tried.better = true;
                    self.improve = false;
                    play_uri = kept;
                }
            }
            if !std::mem::replace(&mut tried.better, true) && self.wants_copy(&track) {
                // YouTube's begins at once and the better one, if there is, comes in later. Only
                // what can't go on from one to the other waits, and not for long.
                let picked = self.prefer.picks.contains_key(&track.uri);
                let starts = track_id(&track.uri).is_some() && self.prefer.leads(&track);
                let twin = if starts { twin::known(&track.uri).flatten() } else { self.twin(&track, Duration::from_millis(1800)) };
                let twin = twin.filter(|t| t.exact || picked);
                if let Some(better) = twin.filter(|t| self.prefer.swaps(&track.uri, &t.uri)) {
                    play_uri = better.uri;
                }
                if self.pending.is_some() && self.take_loaded_pending(&mut track, &mut auto) {
                    play_uri = track.uri.clone();
                    continue 'load;
                }
                if self.halted() {
                    return;
                }
            }
            if !std::mem::replace(&mut tried.lead, true) && self.waits(&track, &play_uri) {
                let best = play_uri.clone();
                let on_its_way = self.prefetching.lock().is_ok_and(|c| c.contains(&best));
                // One of them is asked, the one that answers sooner; both only if the first is
                // slow, or while it isn't known yet what the song is called there.
                let ours = speed::first() == Service::Spotify && !pace::refused(&best) && pace::plenty();
                let unknown = best == track.uri && twin::known(&track.uri).is_none();
                if on_its_way || (ours || unknown) && self.ask_early(&best) {
                    early = Some(best);
                } else {
                    later = Some(best);
                }
                let first = if early.is_some() && ours {
                    None
                } else if play_uri == track.uri {
                    // Found later than this, it still comes in as soon as it's known.
                    self.twin(&track, Duration::from_millis(500)).filter(|t| t.exact).map(|t| t.uri)
                } else {
                    Some(track.uri.clone())
                };
                if let Some(first) = first.filter(|_| self.cache.open(&play_uri).is_none()) {
                    play_uri = first;
                    self.improve = true;
                }
                if self.pending.is_some() && self.take_loaded_pending(&mut track, &mut auto) {
                    play_uri = track.uri.clone();
                    continue 'load;
                }
                if self.halted() {
                    return;
                }
            }
            self.opened.clone_from(&play_uri);
            if let Some(id) = track_id(&play_uri).map(str::to_owned) {
                let cache = self.cache.clone();
                let mut opening = Box::pin(rustify_youtube::engine().open(&id, &cache));
                // In short waits, so another choice doesn't wait for this one.
                let since = Instant::now();
                let opened = loop {
                    let ready = self.rt.block_on(async {
                        tokio::time::timeout(Duration::from_millis(15), opening.as_mut()).await
                    });
                    if self.drain_during_load() {
                        break None;
                    }
                    if let Ok(result) = ready {
                        break Some(result);
                    }
                    if let Some(best) = early.take_if(|best| self.cache.open(best).is_some()) {
                        play_uri = best;
                        self.improve = false;
                        continue 'load;
                    }
                    // Slow to begin with: the best one is asked for too, and the first to be here sounds.
                    if since.elapsed() > speed::enough(Service::YouTube) {
                        if let Some(best) = later.take().filter(|b| !pace::refused(b) && rustify_core::spclient::resting().is_none()) {
                            self.fetch_early(&best);
                            early = Some(best);
                        }
                    }
                    // What takes too long isn't coming: the other copy may.
                    let other = if play_uri == track.uri { twin::known(&track.uri).flatten().is_some_and(|w| w.exact) } else { true };
                    if since.elapsed() > Duration::from_secs(if other && tried.gone.is_empty() { 7 } else { 45 }) {
                        break Some(Err("timed out".into()));
                    }
                };
                match opened {
                    None => {
                        if self.take_loaded_pending(&mut track, &mut auto) {
                            play_uri = track.uri.clone();
                            continue 'load;
                        }
                    }
                    Some(Ok(song)) => {
                        speed::took(Service::YouTube, since.elapsed());
                        self.youtube_label = song.info.label();
                        if song.info.duration_ms > 0 {
                            track.duration_ms = song.info.duration_ms;
                        }
                        self.play_stream(track, YOUTUBE, song.decoder);
                    }
                    Some(Err(e)) => {
                        if self.network_back() {
                            continue 'load;
                        }
                        // One reopened because it broke gets the pause and the last try here too.
                        if let Some((_, _, n)) = self.reopened.as_mut().filter(|(uri, _, n)| *uri == track.uri && *n == 1) {
                            *n = 2;
                            self.wait(Duration::from_millis(900), std::future::pending::<()>());
                            if self.pending.is_none() && self.halted() {
                                return;
                            }
                            if self.take_loaded_pending(&mut track, &mut auto) {
                                play_uri = track.uri.clone();
                            }
                            continue 'load;
                        }
                        if let Some(uri) = self.another(&track, &play_uri, &mut tried, false) {
                            play_uri = uri;
                            continue 'load;
                        }
                        if self.take_loaded_pending(&mut track, &mut auto) {
                            play_uri = track.uri.clone();
                            continue 'load;
                        }
                        if self.halted() {
                            return;
                        }
                        eprintln!("{}: {e}", track.uri);
                        if self.once_more(&mut tried, rustify_core::spclient::resting().filter(|_| track_id(&track.uri).is_none())) {
                            if !self.take_loaded_pending(&mut track, &mut auto) && self.halted() {
                                return;
                            }
                            play_uri = track.uri.clone();
                            continue 'load;
                        }
                        // One that can't play doesn't stop the queue.
                        if let Some(next) = self.pass_over(auto) {
                            track = next;
                            play_uri = track.uri.clone();
                            continue 'load;
                        }
                        self.fail(format!("YouTube Music: {e}"));
                    }
                }
                return;
            }
            let fetched = if let Some((format, file)) = self.cache.open(&play_uri) {
                Ok((format, StreamDecoder::cached(file)))
            } else {
                pace::now();
                let (sp, cache, uri) = (self.sp.clone(), self.cache.clone(), play_uri.clone());
                let coming = self.prefetching.clone();
                let work = async move {
                    arrived(&coming, &uri).await;
                    copies::bring(&sp, &uri, &cache).await
                };
                // In short waits too: the controls keep answering.
                let mut work = self.rt.spawn(work);
                // As soon as YouTube's is found there's no need to make anyone wait.
                if tried.gone.is_empty() && play_uri == track.uri {
                    self.ready_start(&track);
                }
                let asked = Instant::now();
                let mut got = None;
                while got.is_none() && asked.elapsed() < Duration::from_secs(6) {
                    got = self.wait(Duration::from_millis(60), &mut work);
                    if self.pending.is_some() || !self.state.audio_loading || self.stop_requested || self.state.paused {
                        break;
                    }
                    if got.is_some() || asked.elapsed() < speed::enough(Service::Spotify) || !tried.gone.is_empty() || !self.prefer.leads(&track) {
                        continue;
                    }
                    let other = if play_uri == track.uri { twin::known(&track.uri).flatten().filter(|w| w.exact).map(|w| w.uri) } else { Some(track.uri.clone()) };
                    if let Some(other) = other {
                        // This one goes on coming meanwhile: whichever is here first sounds.
                        early = Some(std::mem::replace(&mut play_uri, other));
                        self.improve = true;
                        continue 'load;
                    }
                }
                if got.is_none() && self.pending.is_none() && self.state.audio_loading && !self.stop_requested && !self.state.paused {
                    // It's slow: the other copy sounds meanwhile and goes on with this one when it's here.
                    if let Some(uri) = self.another(&track, &play_uri, &mut tried, true) {
                        self.improve = true;
                        play_uri = uri;
                        continue 'load;
                    }
                    if self.pending.is_none() && self.state.audio_loading && !self.stop_requested && !self.state.paused {
                        got = self.wait(Duration::from_secs(40), &mut work);
                    }
                }
                let Some(got) = got else {
                    work.abort();
                    if self.take_loaded_pending(&mut track, &mut auto) {
                        play_uri = track.uri.clone();
                        continue 'load;
                    }
                    if self.state.audio_loading && !self.stop_requested && !self.state.paused {
                        if let Some(uri) = self.another(&track, &play_uri, &mut tried, false) {
                            play_uri = uri;
                            continue 'load;
                        }
                        if let Some(next) = self.pass_over(auto) {
                            track = next;
                            play_uri = track.uri.clone();
                            continue 'load;
                        }
                        self.fail("Playback error: timed out".into());
                    }
                    return;
                };
                got.unwrap_or_else(|e| Err(rustify_core::SpotifyError::Io(std::io::Error::other(e)))).map(|(format, data)| {
                        // On a cache miss the download has just been written to disk.
                        // Release its buffer before starting a long playback session.
                        let decoder = match self.cache.open(&play_uri) {
                            Some((f, file)) if f == format => StreamDecoder::cached(file),
                            _ => StreamDecoder::audio(data),
                        };
                        (format, decoder)
                    })
            };
            if self.drain_during_load() {
                if self.take_loaded_pending(&mut track, &mut auto) {
                    play_uri = track.uri.clone();
                    continue 'load;
                }
                return;
            }
            let (format, decoded) = match fetched {
                Ok(v) => v,
                Err(e) => {
                    if license_restricted(&e) && track.explicit && !clean_attempted {
                        clean_attempted = true;
                        let cached = clean_alternatives()
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&track.uri).cloned());
                        let clean = cached.or_else(|| {
                            let pf = rustify_core::Pathfinder::new(self.sp.api().clone());
                            let found =
                                self.rt.block_on(catalog::find_clean_alternative(&pf, &track));
                            if let Some(c) = &found {
                                if let Ok(mut g) = clean_alternatives().lock() {
                                    g.insert(track.uri.clone(), c.clone());
                                }
                            }
                            found
                        });
                        if let Some(clean) = clean {
                            play_uri = clean.uri;
                            continue 'load;
                        }
                    }
                    if matches!(e, rustify_core::SpotifyError::Http(_)) && self.network_back() {
                        continue 'load;
                    }
                    if self.pending.is_none() && self.halted() {
                        return;
                    }
                    // The same recording from the other service; a different one only if nothing else.
                    if let Some(uri) = self.another(&track, &play_uri, &mut tried, true) {
                        self.improve = true;
                        play_uri = uri;
                        continue 'load;
                    }
                    if self.take_loaded_pending(&mut track, &mut auto) {
                        play_uri = track.uri.clone();
                        continue 'load;
                    }
                    if self.pending.is_none() && self.halted() {
                        return;
                    }
                    eprintln!("{}: {e}", track.uri);
                    let rest = rustify_core::spclient::resting();
                    // In its place in the list, with what there is of it: the good one comes in when it can.
                    if let Some(uri) = self.another(&track, &play_uri, &mut tried, false) {
                        self.improve = true;
                        play_uri = uri;
                        continue 'load;
                    }
                    if e.is_passing() && self.once_more(&mut tried, rest) {
                        if !self.take_loaded_pending(&mut track, &mut auto) && self.halted() {
                            return;
                        }
                        play_uri = track.uri.clone();
                        continue 'load;
                    }
                    // One that isn't there for this listener doesn't stop the queue.
                    if let Some(next) = self.pass_over(auto) {
                        track = next;
                        play_uri = track.uri.clone();
                        continue 'load;
                    }
                    self.fail(format!("Playback error: {e}"));
                    return;
                }
            };
            match decoded {
                Ok(audio) => self.play_stream(track, format, audio),
                Err(e) => {
                    // What's kept in the disk was cut short or damaged: it's downloaded again.
                    if !std::mem::replace(&mut tried.again, true) {
                        self.cache.remove(&play_uri);
                        continue 'load;
                    }
                    if let Some(next) = self.pass_over(auto) {
                        track = next;
                        play_uri = track.uri.clone();
                        continue 'load;
                    }
                    self.fail(format!("Decode error: {e}"));
                }
            }
            return;
        }
    }

    fn audio_format_label(format: u32, sample_rate: u32) -> String {
        let label = match format {
            0 => "Ogg Vorbis 96 kbps",
            1 => "Ogg Vorbis 160 kbps",
            2 => "Ogg Vorbis 320 kbps",
            16 => "FLAC 16-bit",
            22 => "FLAC 24-bit",
            100 => "Local file",
            101 => "Spotify DJ",
            _ => "Audio",
        };
        if sample_rate > 0 {
            format!("{} · {:.1} kHz", label, sample_rate as f32 / 1000.0)
        } else {
            label.to_string()
        }
    }

    fn play_stream(&mut self, track: Track, format: u32, audio: StreamDecoder) {
        let sample_rate = audio.sample_rate();
        let flac_bits = audio.flac_bits();
        // It's opened right where it starts: nothing of its beginning gets to be heard.
        let Some(place) = self.place(&track, if track.duration_ms == 0 { audio.duration_ms() } else { track.duration_ms }) else { return };
        self.pending_seek = (place > 0).then_some(place);
        let output = AudioOutput::play_decoder(
            audio, track.duration_ms, self.output.as_deref(), self.eq.clone(), self.loudness(), self.tune(), place,
        );
        let label = self.label(format, &self.youtube_label, sample_rate, flac_bits);
        self.start_output(output, track.duration_ms, label);
    }

    fn start_output(&mut self, output: Result<AudioOutput, String>, duration_ms: u64, label: String) {
        let player = match output {
            Ok(p) => p,
            Err(e) => {
                self.fail(format!("Audio output error: {e}"));
                return;
            }
        };
        copies::note(&self.opened, &format!("began in {} ms", self.began.elapsed().as_millis()));
        let duration_ms = if duration_ms == 0 { player.total_ms() } else { duration_ms };
        if let Some((_, until)) = &self.tail {
            // Under the one going out for half of what's left of it: at its own volume from then on.
            player.rise(until.saturating_duration_since(Instant::now()).as_secs_f32() * 0.5);
        }
        self.auto_skips = 0;
        self.slept = false;
        self.state.audio_loading = false;
        self.state.playing = true;
        self.state.paused = false;
        self.state.position_ms = 0;
        self.state.duration_ms = duration_ms;
        self.state.format_label = label;
        self.state.error = None;
        self.state.opened.clone_from(&self.opened);
        copies::learn(&self.opened, &self.state.format_label);
        if let Some(ms) = self.pending_seek.take() {
            let target = ms.min(duration_ms);
            if player.position_ms().abs_diff(target) > 400 {
                let _ = player.seek_ms(target);
            }
            self.state.position_ms = target;
        }
        clip::started();
        if std::mem::take(&mut self.start_paused) {
            player.pause();
            self.state.paused = true;
            self.state.playing = false;
        }
        self.publish();
        self.player = Some(player);
        self.listen();
        self.run_active(duration_ms);
        self.listening = None;
    }

    /// Where the song playing goes when it's heard again.
    /// Whether it's time for the next song to come in over the end of this one.
    fn joins(&self, pos: u64, long: u64) -> bool {
        // A song shorter than this is a passage of its own.
        const WHOLE: u64 = 40_000;
        if self.overlap == 0 || long < WHOLE || long.saturating_sub(pos) > self.overlap || long.saturating_sub(pos) < 300 {
            return false;
        }
        let still = self.state.playing && self.queue.auto_advance && self.queue.repeat != RepeatMode::Track
            && self.state.stop_after.is_none_or(|n| n > 1) && self.fading.is_none() && self.state.aside.is_none() && self.state.part.is_none();
        let (Some(now), Some(next)) = (&self.state.now_playing, self.state.upcoming.first().map(|i| &i.track)) else { return false };
        // A record heard in order already goes from one to the next as it was made.
        let album = |t: &Track| t.album.as_ref().map(|a| a.uri.clone()).filter(|u| !u.is_empty());
        let in_order = album(now).is_some() && album(now) == album(next) && next.track_number == now.track_number + 1;
        still && !in_order && now.narration.is_none() && next.narration.is_none()
    }
    fn start_of_song(&self) -> u64 {
        match self.state.now_playing.as_ref().filter(|t| t.narration.is_none()).map(|t| clip::starts_at(&t.uri)) {
            Some(clip::Start::At(at) | clip::Start::Soon(Some(at))) => at,
            _ => 0,
        }
    }
    /// Where a song that's ready starts. If it's at its best moment and that's still being
    /// looked for, it's waited for a little. `None` if something else was asked for meanwhile.
    fn place(&mut self, track: &Track, duration_ms: u64) -> Option<u64> {
        if let Some((at, base, uri)) = self.transfer_sync.take() {
            if track.uri == uri && self.pending_seek.unwrap_or(0) == base {
                self.pending_seek = Some(base.saturating_add(at.elapsed().as_millis() as u64).min(duration_ms));
            }
        }
        // A clip already comes with its own place.
        if self.pending_seek.is_some() || track.narration.is_some() || self.queue.aside.is_some() || duration_ms < 45_000 && duration_ms > 0 {
            return Some(self.pending_seek.unwrap_or(0));
        }
        // What it took to open counts: nobody waits twice.
        let since = self.began;
        let at = loop {
            match clip::starts_at(&track.uri) {
                clip::Start::At(at) => break at,
                clip::Start::Soon(Some(at)) if since.elapsed() > Duration::from_millis(1_200) => break at,
                clip::Start::Soon(None) if since.elapsed() > Duration::from_millis(2_500) => break 0,
                clip::Start::Soon(_) => (),
            }
            self.wait(Duration::from_millis(20), async { tokio::time::sleep(Duration::from_millis(20)).await });
            if self.pending.is_some() || self.stop_requested || self.state.paused {
                return None;
            }
            // Moved by hand while it waited.
            if let Some(at) = self.pending_seek {
                return Some(at);
            }
        };
        Some(if duration_ms == 0 || at + 5_000 < duration_ms { at } else { 0 })
    }
    fn begin_track(&mut self, track: Track) -> Track {
        self.dj_levels.clear();
        self.state.dj_level = 0.;
        if self.switching.as_ref().is_some_and(|s| s.song != track.uri) {
            self.switching = None;
            self.state.switching = false;
        }
        if !self.state.audio_loading || self.state.now_playing.as_ref().is_none_or(|t| t.uri != track.uri) {
            self.began = Instant::now();
        }
        if self.state.now_playing.as_ref().is_none_or(|t| t.uri != track.uri) {
            self.state.part = None;
        }
        self.state.now_playing = Some(track.clone());
        self.state.audio_loading = true;
        self.state.playing = false;
        self.state.paused = false;
        self.state.position_ms = self.pending_seek.unwrap_or_default().min(track.duration_ms);
        self.state.duration_ms = track.duration_ms;
        self.state.error = None;
        self.state.format_label.clear();
        self.stop_requested = false;
        self.publish();
        self.tell_near();
        track
    }

    /// Drains commands while a track is loading. Returns `true` if the current
    /// load was superseded by a new playback request or a stop.
    fn drain_during_load(&mut self) -> bool {
        let mut interrupted = false;
        while let Ok(cmd) = self.rx.try_recv() {
            match cmd {
                PlayerCommand::PlayContext {
                    label,
                    uri,
                    tracks,
                    start,
                } => {
                    self.queue.set_context(label, uri, tracks, start);
                    self.autoplay = None;
                    (self.autoplay_wait, self.autoplay_dry, self.ahead) = (None, 0, AHEAD);
                    self.auto_skips = 0;
                    self.pending_auto = false;
                    self.sync_queue_state();
                    if let Some(t) = self.queue.current_track() {
                        self.pending = Some(t);
                        self.pending_seek = None;
                        interrupted = true;
                    }
                }
                PlayerCommand::PlayTrack(t) => {
                    self.queue.set_single(t.clone());
                    self.autoplay = None;
                    (self.autoplay_wait, self.autoplay_dry, self.ahead) = (None, 0, AHEAD);
                    self.auto_skips = 0;
                    self.pending_auto = false;
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.pending_seek = None;
                    interrupted = true;
                }
                PlayerCommand::Next => {
                    if let Some(t) = self.queue.next_track(false) {
                        self.sync_queue_state();
                        self.pending = Some(t);
                        self.pending_seek = None;
                        self.auto_skips = 0;
                        self.pending_auto = false;
                        interrupted = true;
                    } else {
                        self.empty_next();
                    }
                }
                PlayerCommand::Previous | PlayerCommand::Back => {
                    if let Some(t) = self.queue.previous_track() {
                        self.sync_queue_state();
                        self.pending = Some(t);
                        self.pending_seek = None;
                        self.auto_skips = 0;
                        self.pending_auto = false;
                        interrupted = true;
                    }
                }
                PlayerCommand::PlayUpcoming(i) => {
                    if let Some(t) = self.queue.select_upcoming(i) {
                        self.sync_queue_state();
                        self.pending = Some(t);
                        self.pending_seek = None;
                        self.auto_skips = 0;
                        self.pending_auto = false;
                        interrupted = true;
                    }
                }
                cmd @ (PlayerCommand::Transfer { .. } | PlayerCommand::Clip { .. }) => {
                    self.apply_meta_command(cmd);
                    interrupted = true;
                }
                PlayerCommand::EndClip => interrupted |= self.apply_meta_command(PlayerCommand::EndClip),
                // Pressed twice while it loads: it was stopped and is wanted again.
                PlayerCommand::TogglePause | PlayerCommand::SetPaused(false)
                    if interrupted && self.state.paused && self.pending.is_none() && self.state.now_playing.is_some() =>
                {
                    self.pending = self.state.now_playing.clone();
                    self.state.paused = false;
                    self.state.audio_loading = true;
                }
                PlayerCommand::SetPaused(true) | PlayerCommand::TogglePause => {
                    self.pending = None;
                    self.state.paused = true;
                    self.state.audio_loading = false;
                    self.state.position_ms = self.pending_seek.unwrap_or_default();
                    interrupted = true;
                }
                PlayerCommand::Stop => {
                    self.pending = None;
                    self.pending_seek = None;
                    self.autoplay = None;
                    self.state.audio_loading = false;
                    self.state.playing = false;
                    self.state.paused = false;
                    self.stop_requested = true;
                    self.publish();
                    interrupted = true;
                }
                PlayerCommand::SeekMs(ms) => {
                    self.pending_seek = Some(ms);
                }
                other => {
                    self.apply_meta_command(other);
                }
            }
        }
        if interrupted {
            self.publish();
        }
        interrupted
    }

    /// Applies commands that don't need an active audio stream. Returns true if
    /// the command changed playback context / requested a new track.
    fn apply_meta_command(&mut self, cmd: PlayerCommand) -> bool {
        if !matches!(&cmd, PlayerCommand::Transfer { .. }) {
            self.transfer_sync = None;
        }
        match cmd {
            PlayerCommand::Prefetch(uri) => self.prefetch_uri(&uri),
            PlayerCommand::Point(t) => self.point_at(t),
            PlayerCommand::Scout(songs) => {
                let songs: Vec<Track> = songs.into_iter().filter(|t| (self.wants_copy(t) || self.waits(t, &t.uri)) && twin::known(&t.uri).is_none()).collect();
                let api = self.sp.api().clone();
                self.rt.spawn(async move {
                    use futures_util::StreamExt;
                    futures_util::stream::iter(songs).for_each_concurrent(3, |t| { let api = &api; async move { let _ = twin::find(api, &t).await; } }).await;
                });
            }
            PlayerCommand::Prefer(choice) => {
                let accounts = |c: &copies::Choice| (c.auto, c.spotify, c.youtube);
                if accounts(&self.prefer) != accounts(&choice) {
                    copies::forget_measures();
                    self.improve = self.player.is_some();
                }
                self.improve |= self.player.is_some() && self.prefer.always != choice.always;
                self.prefer = choice;
            }
            PlayerCommand::ShowAhead(n) => {
                let n = n.clamp(AHEAD, 2000);
                if n > self.ahead {
                    self.ahead = n;
                    self.autoplay_wait = None;
                    self.sync_queue_state();
                    self.publish();
                }
            }
            PlayerCommand::Switch(service) => self.switch(service),
            PlayerCommand::Tunes { all, songs } => {
                self.tunes = (all, songs);
                if let Some(player) = &self.player {
                    player.set_tune(self.tune());
                }
            }
            PlayerCommand::Overlap(ms) => self.overlap = ms.min(12_000),
            PlayerCommand::Part(part) => {
                self.state.part = part.filter(|(a, b)| *b >= a + SHORTEST);
                self.publish();
            }
            PlayerCommand::FadeOut(time) => {
                self.fading = time.map(|t| (Instant::now(), t));
                self.set_loudness();
            }
            PlayerCommand::StopAfter(songs) => {
                self.state.stop_after = songs.filter(|n| *n > 0);
                self.publish();
            }
            PlayerCommand::SkipDjSpeech(skip) => {
                self.queue.skip_dj_speech = skip;
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::WeaveDj { revision, after, tracks } => {
                if self.queue.weave_dj(revision, after, tracks) {
                    self.sync_queue_state();
                    self.publish();
                }
            }
            PlayerCommand::AppendDj { revision, tracks } => {
                if self.queue.revision != revision || self.queue.before_dj.is_none() {
                    return false;
                }
                self.queue.append_dj(revision, tracks);
                self.sync_queue_state();
                self.publish();
                if self.player.is_none() && self.pending.is_none() && !self.state.paused
                    && !self.state.audio_loading && self.state.duration_ms > 0
                    && self.state.position_ms >= self.state.duration_ms {
                    return self.apply_meta_command(PlayerCommand::Next);
                }
            }
            // The DJ orders its own set: this is for what's put on after it.
            PlayerCommand::SetRepeat(mode) if self.queue.before_dj.is_some() => {
                self.queue.before_dj.iter_mut().for_each(|b| b.1 = mode);
            }
            PlayerCommand::SetAutoAdvance(on) if self.queue.before_dj.is_some() => {
                self.queue.before_dj.iter_mut().for_each(|b| b.2 = on);
            }
            PlayerCommand::CycleRepeat if self.queue.before_dj.is_some() => {}
            PlayerCommand::SetBlockedArtists(artists) => {
                self.queue.set_blocked_artists(artists);
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::SetVolume(v) => {
                self.state.volume = v.clamp(0.0, 1.5);
                self.publish();
            }
            PlayerCommand::SetEqualizer { enabled, gains } => {
                self.eq.set(enabled, &gains);
            }
            PlayerCommand::ToggleShuffle => {
                self.queue.toggle_shuffle();
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::SetShuffle(on) => {
                self.queue.set_shuffle(on);
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::MagicEvery(least, most) => self.queue.every = (least.max(1), most.max(least).max(1)),
            PlayerCommand::SetMagic(on) => {
                self.queue.set_magic(on);
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::Guide(guide) => self.guide = Some(guide),
            PlayerCommand::Judge(judge) => self.queue.judge = Some(judge),
            PlayerCommand::Withdraw(uris) => {
                self.queue.withdraw(&uris);
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::Suggest { revision, tracks, sure } => {
                self.queue.sure = sure;
                if self.queue.suggest(revision, tracks) > 0 {
                    self.sync_queue_state();
                    self.publish();
                }
            }
            PlayerCommand::CycleRepeat => {
                self.queue.cycle_repeat();
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::SetRepeat(mode) => {
                self.queue.repeat = mode;
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::ClearQueue => {
                self.queue.up_next.clear();
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::SetOutput(id) => {
                if self.output == id { return false; }
                self.output = id;
                if let Some(stream) = self.player.take() {
                    self.pending_seek = Some(stream.position_ms());
                    stream.fade_out(Duration::from_millis(120));
                    if self.state.playing {
                        self.pending = self.state.now_playing.clone();
                        self.pending_auto = false;
                    }
                    return true;
                }
            }
            PlayerCommand::SetAutoAdvance(on) => {
                self.queue.auto_advance = on;
                self.state.auto_advance = on;
                self.publish();
            }
            PlayerCommand::AddToQueue(t) => {
                self.queue.add_to_queue(t);
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::PlayNext(t) => {
                self.queue.play_next(t);
                self.sync_queue_state();
                self.publish();
            }
            PlayerCommand::PlayContext {
                label,
                uri,
                tracks,
                start,
            } => {
                self.queue.set_context(label, uri, tracks, start);
                self.autoplay = None;
                (self.autoplay_wait, self.autoplay_dry, self.ahead) = (None, 0, AHEAD);
                self.auto_skips = 0;
                self.pending_auto = false;
                self.sync_queue_state();
                self.pending = self.queue.current_track();
                self.pending_seek = None;
                return true;
            }
            PlayerCommand::PlayTrack(t) => {
                self.queue.set_single(t.clone());
                self.autoplay = None;
                (self.autoplay_wait, self.autoplay_dry, self.ahead) = (None, 0, AHEAD);
                self.auto_skips = 0;
                self.pending_auto = false;
                self.sync_queue_state();
                self.pending = Some(t);
                self.pending_seek = None;
                return true;
            }
            PlayerCommand::Next => {
                if let Some(t) = self.queue.next_track(false) {
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.pending_seek = None;
                    self.auto_skips = 0;
                    self.pending_auto = false;
                    return true;
                }
            }
            PlayerCommand::Previous | PlayerCommand::Back => {
                if let Some(t) = self.queue.previous_track() {
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.pending_seek = None;
                    self.auto_skips = 0;
                    self.pending_auto = false;
                    return true;
                }
            }
            PlayerCommand::PlayUpcoming(i) => {
                if let Some(t) = self.queue.select_upcoming(i) {
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.pending_seek = None;
                    self.auto_skips = 0;
                    self.pending_auto = false;
                    return true;
                }
            }
            PlayerCommand::MoveUpcoming { from, to } => {
                if self.queue.move_upcoming(from, to) {
                    self.sync_queue_state();
                    self.publish();
                }
            }
            PlayerCommand::Stop => {
                self.pending = None;
                self.pending_seek = None;
                self.autoplay = None;
                self.stop_requested = true;
                self.state.playing = false;
                self.state.paused = false;
                self.state.audio_loading = false;
                self.state.position_ms = 0;
                self.publish();
            }
            PlayerCommand::SetPaused(false) if !self.state.playing && !self.state.audio_loading => {
                self.pending = self.state.now_playing.clone();
                self.pending_auto = false;
                // What stopped because something failed goes on from where it was.
                if self.state.error.is_some() && self.state.position_ms > 0 {
                    self.pending_seek = Some(self.state.position_ms);
                }
                return self.pending.is_some();
            }
            PlayerCommand::TogglePause | PlayerCommand::SetPaused(_) => {
                // Handled by the active/idle loops.
            }
            PlayerCommand::SeekMs(_) => {}
            PlayerCommand::Transfer { label, uri, tracks, index, position_ms, paused } => {
                if tracks.is_empty() {
                    return false;
                }
                self.state.playing = false;
                self.state.paused = paused;
                self.state.audio_loading = !paused;
                self.state.error = None;
                self.state.format_label.clear();
                self.apply_meta_command(PlayerCommand::Restore {
                    label, uri, tracks, index, position_ms, volume: self.state.volume,
                });
                self.pending = if paused { None } else { self.queue.current_track() };
                if !paused {
                    if let Some(uri) = self.queue.current_track().map(|t| t.uri) {
                        self.transfer_sync = Some((Instant::now(), position_ms, uri));
                    }
                }
                return true;
            }
            PlayerCommand::Clip { track, from, label } => {
                let aside = self.put_aside();
                self.fading = None;
                self.apply_meta_command(PlayerCommand::Transfer {
                    label, uri: track.uri.clone(), tracks: vec![track], index: 0, position_ms: from, paused: false,
                });
                // It starts right there, however long it takes to open.
                self.transfer_sync = None;
                self.queue.aside = aside;
                self.sync_queue_state();
                self.publish();
                return true;
            }
            PlayerCommand::EndClip => {
                let Some(aside) = self.queue.aside.take() else { return false };
                let Aside { queue, song, at, playing } = *aside;
                let clip = std::mem::replace(&mut self.queue, queue);
                self.queue.revision = clip.revision.wrapping_add(1);
                self.queue.as_in(&clip);
                // What was added meanwhile was meant for after.
                self.queue.up_next.extend(clip.up_next);
                self.autoplay = None;
                (self.autoplay_wait, self.auto_skips, self.pending_auto) = (None, 0, false);
                self.fading = None;
                self.state.playing = false;
                self.state.paused = !playing;
                self.state.audio_loading = playing;
                self.state.format_label.clear();
                self.state.position_ms = at;
                self.state.duration_ms = song.duration_ms;
                self.state.now_playing = Some(song.clone());
                self.pending_seek = (at > 0).then_some(at);
                self.pending = playing.then_some(song);
                self.sync_queue_state();
                self.publish();
                return true;
            }
            PlayerCommand::Restore {
                label,
                uri,
                tracks,
                index,
                position_ms,
                volume,
            } => {
                self.queue.set_context(label, uri, tracks, index);
                self.queue.up_next.clear();
                self.autoplay = None;
                (self.autoplay_wait, self.autoplay_dry, self.ahead) = (None, 0, AHEAD);
                self.auto_skips = 0;
                self.pending_auto = false;
                self.state.volume = volume.clamp(0.0, 1.5);
                self.state.position_ms = position_ms;
                self.state.now_playing = self.queue.current_track();
                self.state.duration_ms = self.state.now_playing.as_ref().map_or(0, |t| t.duration_ms);
                self.pending_seek = (position_ms > 0).then_some(position_ms);
                self.sync_queue_state();
                self.publish();
            }
        }
        false
    }

    fn play_audio(&mut self, track: Track, format: u32, audio: DecodedAudio) {
        // DJ narration is already mastered speech; keep it out of music EQ/effects.
        let output = AudioOutput::play_owned(audio.samples, audio.sample_rate, audio.channels,
            self.output.as_deref(), Arc::new(EqShared::new()), self.loudness());
        self.start_output(output, track.duration_ms, Self::audio_format_label(format, audio.sample_rate));
    }

    fn run_active(&mut self, mut duration_ms: u64) {
        let mut warmed = false;
        let mut beside = None::<Beside>;
        // The copy that was heard until now, until it goes quiet.
        let mut going = None::<(Option<AudioOutput>, Instant)>;
        let (mut held, mut still) = (None, None::<Instant>);
        loop {
            // Drain pending commands.
            loop {
                let cmd = match held.take().map(Ok).unwrap_or_else(|| self.rx.try_recv()) {
                    Ok(cmd) => cmd,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.fade_player();
                        return;
                    }
                };
                match cmd {
                    PlayerCommand::SetPaused(paused) => {
                        if !paused && self.fading.take().is_some() {
                            self.set_loudness();
                        }
                        self.tail = None;
                        if let Some(player) = self.player.as_ref() {
                            if paused { player.pause(); } else { player.resume(); }
                            self.state.paused = paused;
                            self.state.playing = !paused;
                            self.publish();
                        }
                    }
                    PlayerCommand::TogglePause => {
                        self.tail = None;
                        let toggled = if let Some(player) = self.player.as_ref() {
                            Some(player.toggle_pause())
                        } else {
                            None
                        };
                        if let Some(running) = toggled {
                            if running && self.fading.take().is_some() {
                                self.set_loudness();
                            }
                            self.state.paused = !running;
                            self.state.playing = running;
                            self.publish();
                        }
                    }
                    PlayerCommand::SetVolume(v) => {
                        self.state.volume = v.clamp(0.0, 1.5);
                        self.set_loudness();
                        self.publish();
                    }
                    PlayerCommand::SeekMs(ms) => {
                        let target = ms.min(duration_ms);
                        if let Some(player) = self.player.as_ref() {
                            let _ = player.seek_ms(target);
                        }
                        self.state.position_ms = target;
                        self.publish();
                    }
                    PlayerCommand::Stop => {
                        self.stop_requested = true;
                        self.autoplay = None;
                        self.state.playing = false;
                        self.state.paused = false;
                        self.state.audio_loading = false;
                        self.state.position_ms = 0;
                        self.state.format_label.clear();
                        self.publish();
                        self.fade_player();
                        return;
                    }
                    PlayerCommand::Next => {
                        if let Some(t) = self.queue.next_track(false) {
                            self.sync_queue_state();
                            self.pending = Some(t);
                            self.pending_seek = None;
                            self.auto_skips = 0;
                            self.pending_auto = false;
                            self.fade_player();
                            return;
                        } else if self.next_from_autoplay() {
                            return;
                        }
                    }
                    cmd @ (PlayerCommand::Previous | PlayerCommand::Back) => {
                        let pos = self
                            .player
                            .as_ref()
                            .map(|p| p.position_ms())
                            .unwrap_or(0);
                        let start = self.start_of_song();
                        if pos.abs_diff(start) > 3000 && matches!(cmd, PlayerCommand::Previous) {
                            if let Some(player) = self.player.as_ref() {
                                let _ = player.seek_ms(start);
                            }
                            self.state.position_ms = start;
                            self.publish();
                        } else if let Some(t) = self.queue.previous_track() {
                            self.sync_queue_state();
                            self.pending = Some(t);
                            self.pending_seek = None;
                            self.auto_skips = 0;
                            self.pending_auto = false;
                            self.fade_player();
                            return;
                        } else {
                            if let Some(player) = self.player.as_ref() {
                                let _ = player.seek_ms(0);
                            }
                            self.state.position_ms = 0;
                            self.publish();
                        }
                    }
                    other => {
                        let changes_track = self.apply_meta_command(other);
                        if changes_track {
                            self.fade_player();
                            return;
                        }
                    }
                }
            }
            if self.stop_requested || self.pending.is_some() {
                self.fade_player();
                return;
            }
            self.absorb_autoplay();
            self.maybe_prefetch_autoplay();
            if self.improve_at.is_some_and(|at| Instant::now() >= at) && self.switching.is_none() {
                self.improve_at = None;
                self.improve = true;
            }
            // The better copy would be the same song twice.
            if self.improve && !rustify_core::data::frugal() {
                self.find_better();
            }
            let Some(player) = self.player.as_ref() else {
                return;
            };
            let pos = player.position_ms();
            // Headphones pulled out, another speaker chosen, or the computer slept: it goes
            // on from the same instant wherever sound comes out now.
            if player.lost() {
                self.player = None;
                self.pending = self.state.now_playing.clone();
                self.pending_seek = Some(pos);
                self.pending_auto = false;
                self.start_paused = self.state.paused;
                self.forced = Some(self.opened.clone()).filter(|u| Service::of(u).is_some());
                self.lost = true;
                self.fading = None;
                return;
            }
            if going.as_ref().is_some_and(|g| g.1.elapsed() > Duration::from_millis(250)) {
                going = None;
            }
            if self.leaving.as_ref().is_some_and(|l| Instant::now() >= l.1) {
                self.leaving = None;
            }
            if self.tail.as_ref().is_some_and(|t| Instant::now() >= t.1) {
                self.tail = None;
            }
            let facts = player.facts();
            let finished = player.is_finished();
            if let Some((a, b)) = self.state.part.filter(|p| self.state.playing && (pos >= p.1 || finished && player.stream_error().is_none()) && p.0 < duration_ms) {
                // Moved past its end by hand, it's left.
                if pos > b + 1500 {
                    self.state.part = None;
                    self.publish();
                } else {
                    let _ = player.seek_ms(a);
                    player.resume();
                    self.state.position_ms = a;
                    self.publish();
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
            }
            if !finished && self.joins(pos, duration_ms) {
                let left = duration_ms.saturating_sub(pos);
                if let Some(next) = self.queue.next_track(true) {
                    if let Some(old) = self.player.take() {
                        let time = left as f32 / 1000. / self.tune().speed.max(0.1);
                        old.fall(time);
                        self.tail = Some((old, Instant::now() + Duration::from_secs_f32(time + 0.2)));
                    }
                    self.state.stop_after = self.state.stop_after.map(|n| n.saturating_sub(1)).filter(|n| *n > 0);
                    self.state.position_ms = duration_ms;
                    self.state.finished_serial = self.state.finished_serial.wrapping_add(1);
                    self.publish();
                    self.sync_queue_state();
                    self.pending = Some(next);
                    self.pending_auto = true;
                    return;
                }
            }
            // Another copy was asked for meanwhile, or this one after all.
            if let Some(b) = &beside {
                let picked = self.state.now_playing.as_ref().and_then(|t| self.prefer.picks.get(&t.uri));
                if self.switching.is_some() || picked.is_some_and(|p| Service::of(&b.uri) != Some(*p)) {
                    beside = None;
                }
            }
            if beside.is_none() && !finished {
                beside = self.line_up(pos, duration_ms);
            }
            if let Some(mut b) = beside.take().filter(|_| !finished) {
                let Some(player) = self.player.as_ref() else { return };
                let still = self.state.paused;
                // Moved by hand, or paused, while it was coming.
                if still && b.meet != pos || !still && (pos + MEET + 200 < b.meet || pos > b.meet + 60) {
                    b.meet = if still { pos } else { pos + MEET };
                    let _ = b.output.seek_ms(b.meet.saturating_add_signed(b.ahead));
                }
                if still || pos + 40 >= b.meet {
                    let since = Instant::now();
                    while !still && player.position_ms() < b.meet && since.elapsed() < Duration::from_millis(90) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    let (long, old) = self.cross(b);
                    duration_ms = long;
                    going = Some((old, Instant::now()));
                    continue;
                }
                beside = Some(b);
            }
            let Some(player) = self.player.as_ref() else { return };
            if self.state.facts != facts {
                self.state.facts = facts;
                self.publish();
            }
            if let Some((from, time)) = self.fading.filter(|_| self.state.playing) {
                player.set_volume(self.loudness());
                if from.elapsed() >= time {
                    player.pause();
                    self.state.paused = true;
                    self.state.playing = false;
                    self.publish();
                }
            }
            if finished {
                if let Some(error) = player.stream_error() {
                    // A download that broke, or a file that was kept damaged, is opened again
                    // where it stopped.
                    let file = |t: &Track| t.narration.is_some() || rustify_core::local_files::is_local_uri(&t.uri);
                    if let Some(track) = self.state.now_playing.clone().filter(|t| !file(t)) {
                        match track_id(&self.opened) {
                            Some(id) => rustify_youtube::engine().stopped(id),
                            None => self.cache.remove(&self.opened),
                        }
                        let tries = match &self.reopened {
                            Some((uri, at, n)) if *uri == track.uri && pos < at + 1000 => *n,
                            _ => 0,
                        };
                        self.player = None;
                        if tries == 1 {
                            // A refusal often passes in a moment.
                            self.wait(Duration::from_millis(900), std::future::pending::<()>());
                            if self.pending.is_some() || self.halted() {
                                return;
                            }
                        }
                        if tries < 2 {
                            self.reopened = Some((track.uri.clone(), pos, tries + 1));
                        } else {
                            self.reopened = None;
                            self.broken = Some(track.uri.clone());
                        }
                        self.pending = Some(track);
                        self.pending_seek = Some(pos);
                        self.pending_auto = true;
                        return;
                    }
                    if let Some(next) = self.pass_over(true) {
                        self.player = None;
                        self.pending = Some(next);
                        self.pending_auto = true;
                        return;
                    }
                    self.fail(format!("Decode error: {error}"));
                    return;
                }
                // The last song before sleeping ends whole, and nothing comes after it.
                if let Some(left) = self.state.stop_after {
                    self.state.stop_after = (left > 1).then_some(left - 1);
                    if left <= 1 {
                        self.slept = true;
                        self.fading = None;
                        self.state.playing = false;
                        self.state.paused = false;
                        self.state.position_ms = duration_ms;
                        self.state.finished_serial = self.state.finished_serial.wrapping_add(1);
                        self.publish();
                        self.player = None;
                        return;
                    }
                }
                // Repeat-one restarts in place.
                if self.queue.auto_advance && self.queue.repeat == RepeatMode::Track {
                    let start = self.start_of_song();
                    let _ = player.seek_ms(start);
                    player.resume();
                    self.state.position_ms = start;
                    self.state.playing = true;
                    self.state.paused = false;
                    self.state.finished_serial = self.state.finished_serial.wrapping_add(1);
                    self.publish();
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                let next = if self.queue.auto_advance {
                    self.queue.next_track(true)
                } else {
                    None
                };
                let want_autoplay =
                    next.is_none() && self.can_autoplay() && self.autoplay_seed().is_some();
                self.state.playing = false;
                self.state.paused = false;
                self.state.position_ms = duration_ms;
                self.state.duration_ms = duration_ms;
                self.state.finished_serial = self.state.finished_serial.wrapping_add(1);
                if want_autoplay {
                    self.state.audio_loading = true;
                    self.state.format_label = "Finding more music…".into();
                    self.publish();
                    self.player = None;
                    self.autoplay_wait = None;
                    self.maybe_prefetch_autoplay();
                    if let Some(tracks) = self.wait_for_autoplay() {
                        if self.stop_requested || self.pending.is_some() {
                            return;
                        }
                        if self.add_autoplay(Ok(tracks)) > 0 {
                            if let Some(t) = self.queue.next_track(true) {
                                self.sync_queue_state();
                                self.pending = Some(t);
                                self.pending_auto = true;
                                return;
                            }
                        }
                    }
                    if self.pending.is_some() || self.halted() {
                        return;
                    }
                    self.state.audio_loading = false;
                    self.state.format_label.clear();
                    self.publish();
                    return;
                }
                self.publish();
                if let Some(t) = next {
                    self.sync_queue_state();
                    self.pending = Some(t);
                    self.pending_auto = true;
                } else {
                    // A clip heard to the end of its song gives way to what was playing.
                    self.apply_meta_command(PlayerCommand::EndClip);
                }
                self.player = None;
                return;
            }
            if pos > 5000 {
                self.broken_skips = 0;
            }
            let changed = self.state.position_ms != pos;
            self.state.position_ms = pos;
            if let Some(listening) = &self.listening {
                listening.at(pos);
            }
            if !self.dj_levels.is_empty() {
                self.state.dj_level = self.dj_levels.get((pos / 25) as usize).copied().unwrap_or_default();
            }
            self.state.duration_ms = duration_ms;
            // Wait out rapid skips, then warm the next track early enough to
            // cover slower links (especially Linux/WSL) before this one ends.
            if !warmed && self.state.playing && self.queue.auto_advance
                && self.queue.repeat != RepeatMode::Track
                && rustify_core::data::next_from(pos, duration_ms) {
                warmed = true;
                self.prefetch_next();
            }
            if changed {
                self.publish();
            }
            if !self.state.paused || self.state.playing || self.tail.is_some() {
                still = None;
                std::thread::sleep(Duration::from_millis(25));
            } else {
                // Paused for a while, the output is let go and the thread only wakes for an
                // order or now and then: a phone can sleep.
                if still.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3) {
                    if let Some(p) = &self.player {
                        p.rest();
                    }
                }
                held = self.rx.recv_timeout(Duration::from_millis(if cfg!(target_os = "android") { 700 } else { 250 })).ok();
            }
        }
    }

    fn run(mut self) {
        loop {
            // Wait for work while idle.
            if self.player.is_none() && self.pending.is_none() {
                self.let_go();
                match self.rx.recv() {
                    Ok(cmd @ (PlayerCommand::TogglePause | PlayerCommand::SetPaused(false)))
                        if matches!(cmd, PlayerCommand::TogglePause) || !self.state.audio_loading =>
                    {
                        // What stopped because something failed goes on from where it was.
                        if self.state.error.is_some() && self.state.position_ms > 0 {
                            self.pending_seek = Some(self.state.position_ms);
                        }
                        let next = if std::mem::take(&mut self.slept) { self.queue.next_track(true) } else { None };
                        if let Some(track) = next {
                            self.sync_queue_state();
                            self.pending_seek = None;
                            self.pending = Some(track);
                        } else if let Some(track) = self.state.now_playing.clone() {
                            self.pending = Some(track);
                        } else if let Some(track) = self.queue.current_track() {
                            self.pending = Some(track);
                        }
                        self.auto_skips = 0;
                        self.pending_auto = false;
                        continue;
                    }
                    Ok(PlayerCommand::SeekMs(ms)) if self.state.paused => {
                        self.state.position_ms = ms.min(self.state.duration_ms);
                        self.pending_seek = Some(self.state.position_ms);
                        self.publish();
                        continue;
                    }
                    Ok(PlayerCommand::SeekMs(ms)) => {
                        // If a track is loaded but currently idle (e.g. finished),
                        // restart it from the requested position.
                        if let Some(track) = self.state.now_playing.clone() {
                            self.pending = Some(track);
                            self.pending_seek = Some(ms);
                        }
                        self.auto_skips = 0;
                        self.pending_auto = false;
                        continue;
                    }
                    Ok(PlayerCommand::Next) => {
                        // Advance the existing queue first; only ask autoplay for
                        // a continuation when the queue is exhausted.
                        let changes = self.apply_meta_command(PlayerCommand::Next);
                        if !changes {
                            let _ = self.next_from_autoplay();
                        }
                        continue;
                    }
                    Ok(cmd) => {
                        let changes = self.apply_meta_command(cmd);
                        if !changes && self.pending.is_none() {
                            continue;
                        }
                    }
                    Err(_) => return,
                }
            }
            // Start pending tracks; commands received during loading can queue
            // another pending track.
            while let Some(track) = self.pending.take() {
                self.stop_requested = false;
                self.start_pending(track);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustify_core::catalog::Track;

    fn track(id: &str) -> Track {
        Track {
            uri: format!("spotify:track:{id}"),
            title: id.into(),
            artist_names: "Artist".into(),
            playable: true,
            ..Default::default()
        }
    }

    fn artist_track(id: &str, artist: &str) -> Track {
        let mut t = track(id);
        t.artists = vec![rustify_core::catalog::ArtistRef {
            uri: format!("spotify:artist:{artist}"),
            name: artist.into(),
        }];
        t
    }

    /// A minute of a tone, as the plainest FLAC there is.
    fn flac(hertz: f32) -> Vec<u8> {
        const BLOCK: u32 = 4096;
        let crc = |data: &[u8], poly: u32, bits: u32| {
            data.iter().fold(0u32, |mut c, b| {
                c ^= (*b as u32) << (bits - 8);
                for _ in 0..8 {
                    c = if c >> (bits - 1) & 1 == 1 { c << 1 ^ poly } else { c << 1 };
                }
                c & ((1 << bits) - 1)
            })
        };
        let blocks = 44_100 * 60 / BLOCK;
        let mut out = b"fLaC\x80\x00\x00\x22".to_vec();
        out.extend([(BLOCK as u16).to_be_bytes(), (BLOCK as u16).to_be_bytes()].concat());
        out.extend([0; 6]);
        out.extend((44_100u64 << 44 | 15 << 36 | (blocks * BLOCK) as u64).to_be_bytes());
        out.extend([0; 16]);
        let turn = std::f32::consts::TAU * hertz / 44_100.;
        for n in 0..blocks {
            let mut f = vec![0xff, 0xf8, 0xc9, 0x08];
            f.extend(char::from_u32(n).unwrap().to_string().bytes());
            f.push(crc(&f, 0x07, 8) as u8);
            f.push(0x02);
            f.extend((n * BLOCK..(n + 1) * BLOCK).flat_map(|i| (((i as f32 * turn).sin() * 9_000.) as i16).to_be_bytes()));
            let end = crc(&f, 0x8005, 16) as u16;
            f.extend(end.to_be_bytes());
            out.extend(f);
        }
        out
    }
    /// Three songs of a minute, a tone each, and a player with them that knows nobody.
    /// `other` is where the other copy of the first one is handed over.
    fn tones() -> (Player, AudioCache, mpsc::Sender<Option<Ready>>) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("rustifyt-tones-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let cache = AudioCache::new(dir, 256 << 20);
        for (n, id) in ["a", "b", "c", "other"].iter().enumerate() {
            cache.put(&format!("spotify:track:{id}"), 16, &flac(220. + 60. * n as f32)).unwrap();
        }
        let (tx, rx) = mpsc::channel();
        let (give, other) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Arc::new(PlayerState::default())));
        let eq = Arc::new(EqShared::new());
        let (s, e, c) = (shared.clone(), eq.clone(), cache.clone());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            let session = AuthSession::guest();
            let sp = SpClient::new(ApiClient::from_session(&session));
            let mut engine = Engine::new(s, rx, sp, session, c, rt, e);
            engine.switching = Some(Switching { song: "spotify:track:a".into(), alone: false, to: None, rx: other, _keep: Arc::new(()) });
            engine.run();
        });
        let player = Player { tx, shared, eq };
        player.set_volume(0.);
        (player, cache, give)
    }
    fn tone(id: &str) -> Track {
        Track { duration_ms: 60_000, ..track(id) }
    }
    /// Every change there was in `ms`: whether it plays, is paused and is loading.
    fn follow(p: &Player, ms: u64) -> Vec<(bool, bool, bool)> {
        let since = Instant::now();
        let mut out: Vec<(bool, bool, bool)> = vec![];
        while since.elapsed() < Duration::from_millis(ms) {
            let s = p.snapshot();
            let now = (s.playing, s.paused, s.audio_loading);
            if out.last() != Some(&now) {
                out.push(now);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        out
    }
    const ON: (bool, bool, bool) = (true, false, false);
    const STILL: (bool, bool, bool) = (false, true, false);

    #[test]
    #[ignore = "requires an audio output"]
    fn music_does_only_what_is_asked() {
        let (p, cache, _give) = tones();
        // The same order twice, as from a key and Windows at once.
        p.play_track(tone("a"));
        assert_eq!(follow(&p, 700).last(), Some(&ON));
        p.set_paused(true);
        p.set_paused(true);
        assert_eq!(follow(&p, 300).last(), Some(&STILL));
        p.set_paused(false);
        p.set_paused(false);
        assert_eq!(follow(&p, 300), [STILL, ON]);
        // Pressing while a song is loading pauses it, and it doesn't start by itself.
        p.play_track(tone("b"));
        p.set_paused(true);
        let seen = follow(&p, 900);
        assert_eq!(seen.last(), Some(&STILL), "{seen:?}");
        p.toggle_pause();
        assert_eq!(follow(&p, 700).last(), Some(&ON));
        assert_eq!(p.snapshot().now_playing.as_ref().unwrap().uri, "spotify:track:b");
        // Going to its best moment from the end of the song, and playing, is one thing.
        p.seek_ms(59_800);
        follow(&p, 900);
        assert!(!p.snapshot().playing);
        p.seek_ms(20_000);
        p.set_paused(false);
        assert_eq!(follow(&p, 700).last(), Some(&ON));
        assert!((20_000..21_500).contains(&p.snapshot().position_ms));
        // A song chosen while the one before goes quiet is heard whole.
        p.send(PlayerCommand::FadeOut(Some(Duration::from_millis(400))));
        follow(&p, 150);
        p.play_track(tone("c"));
        let seen = follow(&p, 1_200);
        assert_eq!(seen.last(), Some(&ON), "{seen:?}");
        assert!(!seen.contains(&STILL), "{seen:?}");
        // Many songs in a row end in the last one, playing.
        for id in ["a", "b", "c", "a", "b"] {
            p.play_track(tone(id));
            follow(&p, 35);
        }
        let seen = follow(&p, 900);
        assert_eq!(seen.last(), Some(&ON));
        assert!(!seen.contains(&STILL), "{seen:?}");
        p.stop();
        let _ = std::fs::remove_dir_all(cache.dir());
    }

    #[test]
    #[ignore = "requires an audio output"]
    fn a_part_goes_round_and_songs_are_joined() {
        let (p, cache, _give) = tones();
        p.play_context("List".into(), "spotify:playlist:x".into(), vec![tone("a"), tone("b"), tone("c")], 0);
        follow(&p, 700);
        p.send(PlayerCommand::Part(Some((20_000, 21_000))));
        p.seek_ms(20_100);
        let since = Instant::now();
        let (mut most, mut rounds, mut last) = (0, 0, 20_100);
        while since.elapsed() < Duration::from_millis(3_600) {
            std::thread::sleep(Duration::from_millis(5));
            let at = p.snapshot().position_ms;
            if since.elapsed() > Duration::from_millis(300) {
                most = most.max(at);
                rounds += (at + 500 < last) as usize;
            }
            last = at;
        }
        assert!(rounds >= 2 && most < 21_150, "{rounds} rounds, up to {most}");
        p.send(PlayerCommand::Part(None));
        // Two seconds before its end the next one is already heard.
        p.send(PlayerCommand::Overlap(2_000));
        p.seek_ms(57_000);
        follow(&p, 500);
        assert!(p.snapshot().now_playing.as_ref().unwrap().uri.ends_with(":a"));
        let seen = follow(&p, 1_100);
        let s = p.snapshot();
        assert!(s.now_playing.as_ref().unwrap().uri.ends_with(":b") && s.playing, "{seen:?} {} {}", s.position_ms, s.finished_serial);
        assert!(!seen.contains(&STILL), "{seen:?}");
        // Paused meanwhile, nothing goes on sounding.
        p.set_paused(true);
        assert_eq!(follow(&p, 300).last(), Some(&STILL));
        p.stop();
        let _ = std::fs::remove_dir_all(cache.dir());
    }

    #[test]
    #[ignore = "requires an audio output"]
    fn a_song_that_isnt_there_doesnt_stop_the_list() {
        let (p, cache, _give) = tones();
        let gone = |n: u32| Track { title: format!("zqxv{n}wkjh"), artist_names: "qzxwvkj".into(), ..tone(&format!("nothere{n}")) };
        p.play_context("List".into(), "spotify:playlist:x".into(), vec![tone("a"), gone(1), gone(2), tone("b"), tone("c")], 0);
        assert_eq!(follow(&p, 700).last(), Some(&ON));
        // Passed by hand, not because the one before ended.
        p.next();
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(30) && !(p.snapshot().playing && p.snapshot().now_playing.as_ref().is_some_and(|t| t.uri.ends_with(":b"))) {
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("over two songs in {:?}", since.elapsed());
        let s = p.snapshot();
        assert!(s.playing && s.error.is_none(), "{:?}", s.error);
        assert!(s.now_playing.as_ref().unwrap().uri.ends_with(":b"));
        p.next();
        assert_eq!(follow(&p, 900).last(), Some(&ON));
        p.stop();
        let _ = std::fs::remove_dir_all(cache.dir());
    }

    #[test]
    #[ignore = "requires an audio output"]
    fn the_better_copy_comes_in_without_a_stop() {
        for paused in [false, true] {
            let (p, cache, give) = tones();
            p.play_track(tone("a"));
            follow(&p, 700);
            if paused {
                p.set_paused(true);
                follow(&p, 300);
            }
            let (format, file) = cache.open("spotify:track:other").unwrap();
            let copy = copies::Copy { format, label: String::new(), long: 0, decoder: StreamDecoder::cached(file).unwrap() };
            give.send(Some(Ready { uri: "spotify:track:other".into(), ahead: 1_000, copy })).unwrap();
            let since = Instant::now();
            let mut worst = 0i64;
            let start = p.snapshot().position_ms as i64;
            while since.elapsed() < Duration::from_millis(1_800) {
                let s = p.snapshot();
                assert_eq!((s.playing, s.paused, s.audio_loading), if paused { STILL } else { ON });
                let gone = if paused { 0 } else { since.elapsed().as_millis() as i64 };
                let ahead = if s.opened.ends_with("other") { 1_000 } else { 0 };
                worst = worst.max((s.position_ms as i64 - start - gone - ahead).abs());
                std::thread::sleep(Duration::from_millis(1));
            }
            println!("paused {paused}: at most {worst} ms away");
            let s = p.snapshot();
            assert!(s.opened.ends_with("other") && s.now_playing.as_ref().unwrap().uri.ends_with(":a"));
            assert!(worst < 130, "{worst}");
            if paused {
                p.set_paused(false);
                assert_eq!(follow(&p, 400), [STILL, ON]);
            }
            p.stop();
            let _ = std::fs::remove_dir_all(cache.dir());
        }
    }

    #[test]
    fn blocked_artists_are_skipped_everywhere() {
        let mut q = QueueModel::new();
        q.set_blocked_artists(vec!["spotify:artist:a".into()]);
        let tracks = vec![
            artist_track("1", "a"),
            artist_track("2", "b"),
            artist_track("3", "a"),
            artist_track("4", "c"),
        ];
        q.set_context("Mix".into(), "spotify:playlist:1".into(), tracks, 1);
        q.add_to_queue(artist_track("q1", "a"));
        q.add_to_queue(artist_track("q2", "c"));
        let up: Vec<_> = q.upcoming(10).into_iter().map(|u| u.track.title).collect();
        assert_eq!(up, ["q2", "4"]);
        assert_eq!(q.next_track(true).unwrap().title, "q2");
        assert_eq!(q.next_track(true).unwrap().title, "4");
        assert!(q.next_track(true).is_none());
        assert_eq!(q.previous_track().unwrap().title, "q2");
        assert_eq!(q.previous_track().unwrap().title, "2");
        assert!(q.previous_track().is_none());
        q.set_single(artist_track("5", "b"));
        assert_eq!(q.append_autoplay(vec![artist_track("x", "a"), artist_track("y", "b")]), 1);
        assert_eq!(q.next_track(true).unwrap().title, "y");
        q.set_blocked_artists(vec![]);
        q.set_context("Mix".into(), "spotify:playlist:1".into(), vec![artist_track("1", "a"), artist_track("2", "b")], 0);
        assert_eq!(q.next_track(true).unwrap().title, "2");
    }

    #[test]
    fn dj_auto_skip_applies_to_start_paging_and_rewind() {
        let mut q = QueueModel::new();
        let mut voice = track("intro");
        voice.narration = Some(rustify_core::dj::Clip::from_mp3(vec![], "Hello".into()));
        q.skip_dj_speech = true;
        let set = vec![voice.clone(), voice.clone(), track("a")];
        q.set_context("DJ".into(), rustify_core::dj::URI.into(), set.clone(), 0);
        let old = q.revision;
        q.set_context("DJ".into(), rustify_core::dj::URI.into(), set, 0);
        q.append_dj(old, vec![track("stale")]);
        assert_eq!(q.current_track().unwrap().title, "a");
        // Its words stay, to be read.
        assert_eq!(&*q.dj_says().unwrap().1, "Hello");
        assert!(q.previous_track().is_none());
        q.append_dj(q.revision, vec![voice, track("b")]);
        assert_eq!(q.upcoming(10).len(), 1);
        assert_eq!(q.next_track(true).unwrap().title, "b");
        assert_eq!(q.previous_track().unwrap().title, "a");
        q.skip_dj_speech = false;
        assert_eq!(q.next_track(true).unwrap().title, "intro");
    }

    #[test]
    fn shuffle_asked_for_during_the_dj_is_there_after_it() {
        let mut q = QueueModel::new();
        let set = || vec![track("a"), track("b"), track("c")];
        q.set_context("DJ".into(), rustify_core::dj::URI.into(), set(), 0);
        q.set_magic(true);
        q.set_shuffle(true);
        assert!(!q.shuffle, "the set goes in its order");
        q.set_context("List".into(), "spotify:playlist:x".into(), set(), 0);
        assert!(q.shuffle && q.magic);
        assert_eq!(q.shuffle_order.len(), 3);
    }
    #[test]
    fn what_comes_later_goes_into_the_set_that_plays() {
        let mut q = QueueModel::new();
        q.set_context("DJ".into(), rustify_core::dj::URI.into(), vec![track("a"), track("b"), track("c")], 0);
        let now = q.revision;
        assert!(q.weave_dj(now, 1, vec![track("x"), track("c")]));
        let up = |q: &QueueModel| q.upcoming(9).into_iter().map(|u| u.track.title).collect::<Vec<_>>();
        assert_eq!((up(&q), q.revision), (vec!["b".to_owned(), "x".into(), "c".into()], now));
        // It moved on meanwhile, or it's another set.
        q.next_track(true);
        assert!(!q.weave_dj(now, 0, vec![track("z")]) && !q.weave_dj(now + 1, 2, vec![track("z")]));
        assert_eq!(up(&q), ["x", "c"]);
    }

    #[test]
    fn dj_pages_keep_order_and_restore_playback_options() {
        let mut q = QueueModel::new();
        q.repeat = RepeatMode::Track;
        q.set_shuffle(true);
        q.auto_advance = false;
        q.set_context("DJ".into(), rustify_core::dj::URI.into(), vec![track("speech"), track("a")], 0);
        assert!(q.auto_advance && !q.shuffle);
        assert_eq!(q.repeat, RepeatMode::Off);
        let revision = q.revision;
        q.append_dj(revision, vec![track("b")]);
        q.append_dj(revision, vec![track("stale")]);
        assert_eq!(q.current_track().unwrap().title, "speech");
        assert_eq!(q.select_upcoming(0).unwrap().title, "a");
        assert_eq!(q.next_track(true).unwrap().title, "b");
        assert!(q.next_track(true).is_none());
        q.set_single(track("other"));
        q.append_dj(q.revision, vec![track("stale")]);
        assert_eq!(q.context_tracks.len(), 1);
        assert!(q.shuffle && !q.auto_advance);
        assert_eq!(q.repeat, RepeatMode::Track);
    }

    #[test]
    fn license_restricted_is_only_403() {
        let status = |code| SpotifyError::Status {
            status: code,
            body: String::new(),
        };
        assert!(license_restricted(&status(403)));
        assert!(!license_restricted(&status(401)));
        assert!(!license_restricted(&status(429)));
        assert!(!license_restricted(&SpotifyError::MissingToken));
    }

    #[test]
    fn context_next_previous_and_repeat() {
        let mut q = QueueModel::new();
        let tracks: Vec<Track> = (0..3).map(|i| track(&i.to_string())).collect();
        q.set_context("ctx".into(), "spotify:playlist:p".into(), tracks, 0);
        assert_eq!(q.next_track(true).unwrap().uri, "spotify:track:1");
        assert_eq!(q.next_track(true).unwrap().uri, "spotify:track:2");
        assert!(q.next_track(true).is_none());
        q.repeat = RepeatMode::Context;
        assert_eq!(q.next_track(true).unwrap().uri, "spotify:track:0");
        assert_eq!(q.previous_track().unwrap().uri, "spotify:track:2");
        assert_eq!(q.previous_track().unwrap().uri, "spotify:track:1");
        let up = q.upcoming(10);
        assert_eq!(up.len(), 3);
        assert_eq!(up[0].track.uri, "spotify:track:2");
        assert_eq!(up[1].track.uri, "spotify:track:0");
        assert_eq!(up[2].track.uri, "spotify:track:1");
    }

    /// Whatever is pressed, and in whatever order, what's announced is what plays, and going
    /// back gives what was heard.
    #[test]
    fn what_is_announced_is_what_plays() {
        for case in 0..3000u64 {
            let mut seed = case.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut dice = move |n: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 20) as usize % n
            };
            let mut q = QueueModel::new();
            q.set_magic(dice(2) == 0);
            let mut heard: Vec<String> = vec![];
            let mut steps = String::new();
            for step in 0..60 {
                match if step == 0 { 0 } else { dice(14) } {
                    0 if step == 0 || dice(6) == 0 => {
                        let n = 1 + dice(9);
                        let list = (0..n).map(|i| track(&format!("s{step}-{i}"))).collect();
                        q.set_context("x".into(), format!("list:{step}"), list, dice(n));
                        steps += &format!("list {n}; ");
                    }
                    1 => q.set_shuffle(dice(2) == 0),
                    2 => q.repeat = if dice(2) == 0 { RepeatMode::Context } else { RepeatMode::Off },
                    3 => q.add_to_queue(track(&format!("q{step}"))),
                    4 => q.play_next(track(&format!("p{step}"))),
                    5 => {
                        let n = q.upcoming(usize::MAX).len().max(1);
                        q.move_upcoming(dice(n), dice(n));
                    }
                    6 => drop(q.append_autoplay((0..3).map(|i| track(&format!("a{step}-{i}"))).collect())),
                    7 => drop(q.suggest(q.revision, (0..3).map(|i| track(&format!("m{step}-{i}"))).collect())),
                    8 => {
                        let all = q.upcoming(usize::MAX);
                        if !all.is_empty() {
                            let i = dice(all.len());
                            let now = q.now.clone();
                            assert_eq!(q.select_upcoming(i).map(|t| t.uri), Some(all[i].track.uri.clone()), "case {case} step {step}");
                            heard.extend(now.map(|t| t.uri));
                        }
                    }
                    9 => {
                        let now = q.now.clone().map(|t| t.uri);
                        if !q.trail.is_empty() {
                            let last = q.trail.last().unwrap().song.uri.clone();
                            assert_eq!(q.previous_track().map(|t| t.uri), Some(last), "case {case} step {step}");
                            assert!(now.is_some());
                        }
                    }
                    _ => {
                        let said = q.upcoming(1).first().map(|u| u.track.uri.clone());
                        let now = q.now.clone().map(|t| t.uri);
                        let next = q.next_track(true).map(|t| t.uri);
                        assert_eq!(next, said, "case {case} step {step} shuffle {} repeat {:?}: {steps}", q.shuffle, q.repeat);
                        if q.context_tracks.len() > 1 && next.is_some() && q.trail.len() > 1 && q.up_next.is_empty() {
                            assert!(next != now || q.context_tracks.iter().filter(|t| Some(&t.uri) == now.as_ref()).count() != 1 || !q.shuffle, "case {case} step {step}: twice in a row");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn user_queue_wins_over_context() {
        let mut q = QueueModel::new();
        q.set_context("ctx".into(), "c".into(), vec![track("a"), track("b")], 0);
        q.play_next(track("q1"));
        q.add_to_queue(track("q2"));
        let up = q.upcoming(10);
        assert_eq!(up[0].track.title, "q1");
        assert_eq!(up[1].track.title, "q2");
        assert_eq!(up[2].track.title, "b");
        assert_eq!(q.next_track(true).unwrap().title, "q1");
        assert_eq!(q.next_track(true).unwrap().title, "q2");
        assert_eq!(q.next_track(true).unwrap().title, "b");
        assert_eq!(q.context_index, 1);
    }

    /// Each artist's songs are apart when they can be, each song is once, and what's liked
    /// tends to come before without the order being always the same.
    #[test]
    fn a_shuffle_spreads_artists_and_leans_to_what_is_liked() {
        let tracks: Vec<Track> = (0..60).map(|i| artist_track(&i.to_string(), &format!("a{}", if i < 28 { 0 } else { i % 9 + 1 }))).collect();
        let (mut early, mut orders) = (0, HashSet::new());
        for _ in 0..40 {
            let mut q = QueueModel::new();
            q.judge = Some(Arc::new(|t, magic| if magic && t.title.parse::<usize>().unwrap() >= 50 { 1.2 } else { -0.5 }));
            q.set_shuffle(true);
            q.set_magic(true);
            q.set_context("ctx".into(), "c".into(), tracks.clone(), 30);
            assert_eq!(q.shuffle_order.iter().collect::<HashSet<_>>().len(), 60);
            let who: Vec<&str> = q.shuffle_order.iter().map(|i| tracks[*i].artists[0].name.as_str()).collect();
            assert!(who.windows(2).all(|w| w[0] != w[1]), "{who:?}");
            early += q.shuffle_order[..30].iter().filter(|i| **i >= 50).count();
            orders.insert(q.shuffle_order.clone());
        }
        assert!(early > 40 * 6, "{early}");
        assert_eq!(orders.len(), 40);
    }
    #[test]
    #[ignore = "a measure"]
    fn how_long_a_large_shuffle_takes() {
        let tracks: Vec<Track> = (0..5000).map(|i| artist_track(&i.to_string(), &format!("a{}", i % 700))).collect();
        let mut q = QueueModel::new();
        q.judge = Some(Arc::new(|t, _| song_key(t).len() as f32 * 0.01));
        q.set_shuffle(true);
        let start = Instant::now();
        q.set_context("ctx".into(), "c".into(), tracks, 3);
        println!("shuffled in {:?}", start.elapsed());
        let start = Instant::now();
        q.next_round();
        println!("the next round in {:?}", start.elapsed());
    }
    #[test]
    fn a_missed_suggestion_takes_others_with_it() {
        let mut q = QueueModel::new();
        q.set_shuffle(true);
        q.set_magic(true);
        q.set_context("ctx".into(), "c".into(), (0..12).map(|i| track(&i.to_string())).collect(), 0);
        assert_eq!(q.suggest(q.revision, vec![track("x"), track("y")]), 2);
        q.withdraw(&[track("x").uri]);
        let names = |q: &QueueModel| q.upcoming(40).into_iter().map(|u| u.track.title).collect::<Vec<_>>();
        assert!(!names(&q).contains(&"x".into()) && names(&q).contains(&"y".into()));
        assert_eq!(names(&q).len(), 12);
        // Another can take its place.
        assert_eq!(q.suggest(q.revision, vec![track("z")]), 1);
    }
    #[test]
    fn suggestions_come_within_their_range() {
        let new = |n: usize| (0..n).map(|i| track(&format!("new{i}"))).collect::<Vec<_>>();
        for (sure, wait) in [(1., 3), (0.5, 4), (0., 5)] {
            let mut q = QueueModel { sure, ..Default::default() };
            q.set_shuffle(true);
            q.set_magic(true);
            q.set_context("ctx".into(), "c".into(), (0..40).map(|i| track(&format!("own{i}"))).collect(), 0);
            assert_eq!(q.suggest(q.revision, new(4)), 4);
            let at: Vec<usize> = (0..q.shuffle_order.len()).filter(|i| q.shuffle_order[*i] >= q.own_len()).collect();
            assert!(at.windows(2).all(|w| w[1] - w[0] == wait + 1), "{sure}: {at:?}");
        }
        // The one that fits best doesn't wait as long as the others.
        let q = QueueModel { sure: 0.5, judge: Some(Arc::new(|t, _| if t.title == "new1" { 1.2 } else { -2. })), ..Default::default() };
        assert_eq!((q.gap(&track("new1")), q.gap(&track("new2"))), (3, 5));
    }
    #[test]
    fn shuffle_visits_every_track_once() {
        let mut q = QueueModel::new();
        q.set_shuffle(true);
        let tracks: Vec<Track> = (0..8).map(|i| track(&i.to_string())).collect();
        q.set_context("ctx".into(), "c".into(), tracks, 3);
        let mut seen = vec![3usize];
        for _ in 0..7 {
            let t = q.next_track(true).unwrap();
            let idx: usize = t.title.parse().unwrap();
            assert!(!seen.contains(&idx), "duplicate {idx}");
            seen.push(idx);
        }
        assert!(q.next_track(true).is_none());
        seen.sort();
        assert_eq!(seen, (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn magic_shuffle_weaves_suggestions() {
        let mut q = QueueModel::new();
        q.set_shuffle(true);
        q.set_magic(true);
        let own: Vec<Track> = (0..12).map(|i| track(&format!("own{i}"))).collect();
        q.set_context("ctx".into(), "c".into(), own, 4);
        let new = |i: usize| track(&format!("new{i}"));
        assert_eq!(q.suggest(q.revision + 1, vec![new(0)]), 0, "another context");
        // One already in the context is left out.
        assert_eq!(q.suggest(q.revision, vec![track("own3"), new(0), new(1)]), 2);
        assert_eq!(q.suggest(q.revision, vec![new(1), new(2), new(3), new(4)]), 2);
        let titles = |q: &QueueModel| -> Vec<String> {
            q.upcoming(99).into_iter().map(|u| u.track.title).collect()
        };
        let next = titles(&q);
        assert_eq!(next.len(), 15);
        // The current song is the first of its three.
        for (i, t) in next.iter().enumerate() {
            assert_eq!(t.starts_with("new"), i % 4 == 2, "{next:?}");
        }
        for want in &next[..3] {
            assert_eq!(&q.next_track(true).unwrap().title, want);
        }
        assert!(q.next_track(true).unwrap().title.starts_with("own"));
        assert_eq!(q.previous_track().unwrap().title, next[2]);
        // Playing a later suggestion keeps the rest of the order.
        let before = titles(&q);
        let at = before.iter().position(|t| t.starts_with("new")).unwrap();
        assert_eq!(q.select_upcoming(at).unwrap().title, before[at]);
        let mut rest = before.clone();
        rest.remove(at);
        assert_eq!(titles(&q), rest);
        // Without magic none is left; without shuffle, the context is as it was.
        q.set_magic(false);
        assert!(titles(&q).iter().all(|t| t.starts_with("own")));
        q.set_shuffle(false);
        assert_eq!(q.context_tracks.len(), 12);
        assert!(q.context_index < 12);
        q.set_shuffle(true);
        assert_eq!(titles(&q).len(), 11);
    }

    #[test]
    fn magic_shuffle_repeats_only_the_context() {
        let mut q = QueueModel::new();
        q.repeat = RepeatMode::Context;
        q.set_shuffle(true);
        q.set_magic(true);
        q.set_context("ctx".into(), "c".into(), (0..4).map(|i| track(&i.to_string())).collect(), 0);
        assert_eq!(q.suggest(q.revision, vec![track("x"), track("y")]), 1);
        for _ in 0..4 {
            q.next_track(true).unwrap();
        }
        assert!(q.next_track(true).unwrap().title != "x");
        assert_eq!((q.context_tracks.len(), q.suggested), (4, 0));
    }

    #[test]
    fn what_was_heard_comes_back_after_choosing_from_the_queue() {
        for shuffle in [false, true] {
            let mut q = QueueModel::new();
            q.set_shuffle(shuffle);
            q.set_context("ctx".into(), "c".into(), (0..20).map(|i| track(&i.to_string())).collect(), 0);
            let heard = [q.current_track().unwrap().title, q.next_track(true).unwrap().title];
            let ahead: Vec<String> = q.upcoming(99).into_iter().map(|u| u.track.title).collect();
            assert_eq!(q.select_upcoming(7).unwrap().title, ahead[7]);
            if shuffle {
                // The rest stays ahead, in its order.
                let mut rest = ahead.clone();
                rest.remove(7);
                assert_eq!(q.upcoming(99).into_iter().map(|u| u.track.title).collect::<Vec<_>>(), rest);
            }
            assert_eq!(q.previous_track().unwrap().title, heard[1]);
            // Another list doesn't end what was heard either.
            q.set_context("other".into(), "d".into(), vec![track("x"), track("y")], 1);
            q.set_single(track("alone"));
            assert_eq!(q.previous_track().unwrap().title, "y");
            assert_eq!(q.previous_track().unwrap().title, heard[1]);
            assert_eq!(q.context_uri, "c");
            assert_eq!(q.previous_track().unwrap().title, heard[0]);
        }
    }
    #[test]
    fn select_upcoming_user_and_context() {
        let mut q = QueueModel::new();
        q.set_context("ctx".into(), "c".into(), vec![track("a"), track("b"), track("c")], 0);
        q.add_to_queue(track("u"));
        let up = q.upcoming(10);
        assert_eq!(up.len(), 3); // u, b, c (context index 0 => next b)
        let picked = q.select_upcoming(0).unwrap();
        assert_eq!(picked.title, "u");
        assert!(q.up_next.is_empty());
        let picked = q.select_upcoming(1).unwrap(); // after removal upcoming = b, c
        assert_eq!(picked.title, "c");
        assert_eq!(q.context_index, 2);
    }

    #[test]
    fn both_services_go_on_in_turns() {
        let own = vec![track("a"), track("b"), track("c")];
        let other = vec![track("b"), track("x")];
        let titles: Vec<String> = in_turns(own, other).into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["a", "b", "c", "x"]);
    }
    #[test]
    fn autoplay_continues_after_context_end() {
        let mut q = QueueModel::new();
        q.set_context("ctx".into(), "spotify:playlist:p".into(), vec![track("a"), track("b")], 0);
        assert_eq!(q.next_track(true).unwrap().title, "b");
        assert!(q.next_track(true).is_none());
        assert_eq!(q.append_autoplay(vec![track("x"), track("y")]), 2);
        assert_eq!(q.append_autoplay(vec![track("x"), track("z")]), 1);
        let up = q.upcoming(10);
        assert_eq!(up.len(), 3);
        assert_eq!(up[0].track.title, "x");
        assert!(matches!(up[0].source, UpcomingSource::Autoplay(0)));
        assert_eq!(q.next_track(true).unwrap().title, "x");
        assert_eq!(q.current_track().unwrap().title, "x");
        assert_eq!(q.next_track(true).unwrap().title, "y");
        assert_eq!(q.previous_track().unwrap().title, "x");
        assert_eq!(q.previous_track().unwrap().title, "b");
        assert_eq!(q.current_track().unwrap().title, "b");
        assert_eq!(q.next_track(true).unwrap().title, "x");
        assert_eq!(q.next_track(true).unwrap().title, "y");
        assert_eq!(q.next_track(true).unwrap().title, "z");
        assert!(q.next_track(true).is_none());
    }

    #[test]
    fn shuffle_then_autoplay_keeps_context_order_intact() {
        let mut q = QueueModel::new();
        q.set_shuffle(true);
        let tracks: Vec<Track> = (0..4).map(|i| track(&i.to_string())).collect();
        q.set_context("ctx".into(), "spotify:playlist:p".into(), tracks, 0);
        for _ in 0..3 {
            assert!(q.next_track(true).is_some());
        }
        assert!(q.next_track(true).is_none());
        assert_eq!(q.append_autoplay(vec![track("x"), track("y")]), 2);
        let up = q.upcoming(10);
        assert_eq!(up.len(), 2);
        assert_eq!(up[0].track.title, "x");
        assert!(matches!(up[0].source, UpcomingSource::Autoplay(0)));
        assert_eq!(q.next_track(true).unwrap().title, "x");
        assert_eq!(q.next_track(true).unwrap().title, "y");
        assert!(q.next_track(true).is_none());
    }

    #[test]
    fn select_upcoming_autoplay_track() {
        let mut q = QueueModel::new();
        q.set_context("ctx".into(), "spotify:playlist:p".into(), vec![track("a")], 0);
        q.append_autoplay(vec![track("x"), track("y"), track("z")]);
        let up = q.upcoming(10);
        assert_eq!(up[0].track.title, "x");
        assert_eq!(up[1].track.title, "y");
        let picked = q.select_upcoming(1).unwrap();
        assert_eq!(picked.title, "y");
        assert_eq!(q.current_track().unwrap().title, "y");
        assert_eq!(q.next_track(true).unwrap().title, "z");
        assert_eq!(q.previous_track().unwrap().title, "y");
    }
}
