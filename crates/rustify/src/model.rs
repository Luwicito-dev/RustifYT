use super::*;
pub use crate::i18n::Language;
pub use rustify_core::spclient::AudioQuality;

pub const LIKED: &str = COLLECTION_TRACKS_URI;
pub const LOCAL: &str = "rustify:files";
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home(String),
    Search(String),
    Library(String),
    Item(String, u64),
    Recents(u64),
    Files,
    /// The mixed playlists.
    Mixes,
    /// What's downloaded.
    Downloads,
    /// The best stretch of one song after another.
    Moments,
    Settings,
    Profile,
    Lyrics(String),
    User(String),
}
impl Route {
    pub fn home() -> Self {
        Self::Home(String::new())
    }
    pub fn library() -> Self {
        Self::Library(String::new())
    }
    pub fn item(u: &str) -> Self {
        Self::Item(if u == LIKED_SONGS_URI { LIKED } else { u }.into(), 0)
    }
    pub fn uri(&self) -> &str {
        match self {
            Self::Item(u, _) | Self::Library(u) => u,
            Self::Files => LOCAL,
            _ => "",
        }
    }
    pub fn link(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        // As it's copied from some places: with no beginning, or an old one.
        let bare = raw.strip_prefix("http://").unwrap_or(raw);
        let full;
        let raw = if ["open.spotify.com/", "youtu.be/", "www.youtube.com/", "youtube.com/", "m.youtube.com/", "music.youtube.com/"].iter().any(|h| bare.starts_with(h)) {
            full = format!("https://{bare}");
            full.as_str()
        } else {
            raw
        };
        if lists::is_mixed(raw) {
            return Some(Self::item(raw));
        }
        if let Some(uri) = youtube::uri(raw) {
            return Some(Self::item(&uri));
        }
        let uri = if let Some(link) = raw.strip_prefix("https://open.spotify.com/") {
            let mut parts = link
                .split(['?', '#'])
                .next()?
                .trim_matches('/')
                .split('/')
                .rev();
            let id = parts.next()?;
            format!("spotify:{}:{id}", parts.next()?)
        } else {
            raw.to_owned()
        };
        let mut parts = uri.split(':');
        if parts.next() != Some("spotify") {
            return None;
        }
        let k = parts.next()?;
        let id = parts.next()?;
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        {
            return None;
        }
        if k == "user" && parts.next() == Some("folder") {
            return Some(Self::Library(uri));
        }
        if k == "user" {
            // Old links name the owner first.
            let rest: Vec<&str> = uri.split(':').skip(3).collect();
            return Some(match rest[..] {
                ["collection", ..] => Self::item(LIKED),
                ["playlist", id] => Self::item(&format!("spotify:playlist:{id}")),
                _ => Self::User(uri),
            });
        }
        if k == "search" {
            return Some(Self::Search(id.replace('+', " ")));
        }
        matches!(
            k,
            "track"
                | "playlist"
                | "artist"
                | "album"
                | "episode"
                | "show"
                | "collection"
                | "audiobook"
                | "chapter"
        )
        .then(|| {
            Self::item(
                &uri.replace("spotify:audiobook:", "spotify:show:")
                    .replace("spotify:chapter:", "spotify:episode:"),
            )
        })
    }
}

#[derive(Clone)]
pub enum Page {
    Home(HomeData),
    Browse(Vec<BrowseCard>),
    Search(SearchData, Vec<Card>),
    Library(LibraryV3),
    List(PlaylistPage),
    Album(AlbumPage),
    Artist(ArtistPage),
    Show(ShowPage, Vec<Track>),
    Episode(podcast::Episode),
    Track(Track),
    Recent(RecentsPage),
    Files(Vec<Track>),
    Profile(actions::UserProfile),
    Lyrics(lyrics::Lyrics),
    User(UserProfileView),
}
impl Page {
    pub fn playback(&self) -> Option<(&str, &str, &[Track])> {
        Some(match self {
            Self::List(p) => (&p.title, &p.uri, &p.tracks),
            Self::Album(p) => (&p.title, &p.uri, &p.tracks),
            Self::Artist(p) => (&p.name, &p.uri, &p.top_tracks),
            Self::Show(p, ts) => (&p.show.name, &p.show.uri, ts),
            Self::Track(t) => (&t.title, &t.uri, std::slice::from_ref(t)),
            Self::Files(ts) => (tr("Local Files"), LOCAL, ts),
            Self::Search(s, _) => (tr("Search"), "", &s.tracks),
            _ => return None,
        })
    }
    pub fn color(&self) -> Option<u32> {
        match self {
            Self::List(p) => p.color,
            Self::Album(p) => p.color,
            Self::Artist(p) => p.color,
            Self::Show(p, _) => p.show.color,
            Self::Episode(e) => e.color,
            Self::Track(t) => t.color,
            Self::User(p) => p.color,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Pane {
    #[default]
    None,
    Queue,
    Lyrics,
    Connect,
    AudioOutput,
    Details,
    Studio,
    /// The speed and the pitch.
    Tempo,
    /// The equalizer, of the song or of all of them.
    Equalizer,
    /// When the music turns itself off.
    Sleep,
    /// The star of one song.
    Star,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Transition {
    #[default]
    None,
    Reveal,
    Slide(f32),
    SlideX(f32),
    Morph,
}
pub const MORPH_DURATION: f64 = 0.26;
pub const SPINNER_FADE: f64 = 0.26;
#[derive(Clone)]
pub struct CoverMorph {
    pub art: ImageSet,
    pub round: bool,
    pub fallback: Icon,
    pub from: Rect,
    pub to: Rect,
    pub dest_route: Route,
    pub at: f64,
    pub reverse: bool,
}
#[derive(Clone)]
pub struct MorphBack {
    pub origin: Route,
    pub dest: Route,
    pub art: ImageSet,
    pub round: bool,
    pub fallback: Icon,
    pub card: Rect,
    pub hero: Option<Rect>,
}
#[derive(Clone)]
pub struct ArtistModal {
    pub uri: String,
    pub gallery: usize,
    pub pending: Option<usize>,
    pub dir: f32,
    pub at: f64,
    pub opened: f64,
    pub closing_at: Option<f64>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FpsLimit {
    Fps60,
    Fps90,
    #[default]
    #[serde(alias = "Monitor")]
    Adaptive,
}
impl FpsLimit {
    pub fn interval(self) -> Option<std::time::Duration> {
        match self {
            Self::Fps60 => Some(std::time::Duration::from_micros(16_666)),
            Self::Fps90 => Some(std::time::Duration::from_micros(11_111)),
            Self::Adaptive => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CloseBehavior {
    #[default]
    MinimizeToTray,
    Quit,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistSort {
    #[default]
    Custom,
    Title,
    Artist,
    Album,
    Added,
    Duration,
}
impl PlaylistSort {
    pub fn default_desc(self) -> bool {
        matches!(self, Self::Added)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlaylistSortSetting {
    pub key: PlaylistSort,
    pub desc: bool,
}
impl PlaylistSortSetting {
    pub fn new(key: PlaylistSort) -> Self {
        Self {
            key,
            desc: key.default_desc(),
        }
    }
}
pub const PLAYLIST_SORTS: [PlaylistSort; 6] = [
    PlaylistSort::Custom,
    PlaylistSort::Title,
    PlaylistSort::Artist,
    PlaylistSort::Album,
    PlaylistSort::Added,
    PlaylistSort::Duration,
];
pub const LIKED_SORTS: [PlaylistSort; 5] = [
    PlaylistSort::Added,
    PlaylistSort::Title,
    PlaylistSort::Artist,
    PlaylistSort::Album,
    PlaylistSort::Duration,
];
/// Order of a podcast's episodes. Oldest first unless the listener picks otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeSort {
    #[default]
    Oldest,
    Newest,
}
impl EpisodeSort {
    pub const ALL: [Self; 2] = [Self::Oldest, Self::Newest];
    pub fn label(self) -> &'static str {
        match self {
            Self::Oldest => tr("Más antiguos primero"),
            Self::Newest => tr("Más recientes primero"),
        }
    }
}

pub fn playlist_sort_label(key: PlaylistSort, liked: bool) -> &'static str {
    match key {
        PlaylistSort::Custom => tr("Custom order"),
        PlaylistSort::Title => tr("Title"),
        PlaylistSort::Artist => tr("Artist"),
        PlaylistSort::Album => tr("Album"),
        PlaylistSort::Added if liked => tr("Recently added"),
        PlaylistSort::Added => tr("Added to playlist"),
        PlaylistSort::Duration => tr("Duration"),
    }
}
pub fn playlist_sort_order(tracks: &[Track], setting: PlaylistSortSetting) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    if setting.key == PlaylistSort::Custom || tracks.len() < 2 {
        return order;
    }
    let desc = setting.desc;
    if setting.key == PlaylistSort::Added {
        // Those with no date go last either way.
        order.sort_by(|&a, &b| {
            let (a, b) = (&tracks[a].added_at, &tracks[b].added_at);
            let by = if desc { b.cmp(a) } else { a.cmp(b) };
            a.is_empty().cmp(&b.is_empty()).then(by)
        });
        return order;
    }
    let words = |t: &Track| match setting.key {
        PlaylistSort::Title => t.title.to_lowercase(),
        PlaylistSort::Artist => t.artist_names.to_lowercase(),
        PlaylistSort::Album => t.album.as_ref().map_or_else(String::new, |x| x.name.to_lowercase()),
        _ => String::new(),
    };
    // What each goes by is worked out once, not at every comparison.
    let by: Vec<(String, u64)> = tracks.iter().map(|t| (words(t), if setting.key == PlaylistSort::Duration { t.duration_ms } else { 0 })).collect();
    order.sort_by(|&a, &b| if desc { by[b].cmp(&by[a]) } else { by[a].cmp(&by[b]) });
    order
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Extras {
    #[serde(default)]
    pub show_sort: HashMap<String, EpisodeSort>,
    /// The YouTube account's name and photo.
    pub youtube_me: Option<(String, String)>,
    /// What the player says of the sound: simple, detailed or nothing.
    pub sound_label: usize,
    /// Always play the copy that was chosen, though the other service's sounds better.
    pub own_copy: bool,
    /// The songs that are loved, by name, so that they are on both services.
    pub loved: HashSet<String>,
    /// The buttons under the window's thumbnail in the taskbar; see `taskbar::ACTIONS`.
    pub taskbar: Option<Vec<usize>>,
    /// A `rustify_audio::Hearing`, packed.
    pub hearing: u32,
    /// Where the listener was when the app was closed.
    pub left: session::Left,
    /// It always starts at home.
    pub start_home: bool,
    /// Everything is heard from this service when it has it, whichever sounds best.
    pub service: Option<rustify_player::twin::Service>,
    /// Songs start at their best moment.
    pub star_mode: bool,
    /// How clips are heard on the Shazam page.
    pub clips: moments::Clips,
    /// The songs heard from a service chosen by hand.
    pub copies: HashMap<String, rustify_player::twin::Service>,
    /// Lyrics without their translation.
    pub translate_off: bool,
    /// Only the translation, instead of under each line.
    pub translate_only: bool,
    /// How the translation stands out under the line being sung: see `verse::SAID`.
    pub said_look: usize,
    /// Without how Japanese and Korean are read under their lines.
    pub reading_off: bool,
    /// How lyrics look: see `verse::Style`.
    pub lyric_style: usize,
    /// In the middle, or at one side.
    pub lyric_align: usize,
    /// The line being sung stays in the upper third instead of the middle.
    pub lyric_high: bool,
    /// The room between lines: little, normal or much.
    pub lyric_air: Option<usize>,
    /// How they follow one another: see `verse::FLOWS`.
    pub lyric_flow: usize,
    /// Their color: white, the cover's, the app's or their own.
    pub lyric_color: usize,
    pub lyric_own: Option<u32>,
    /// What moves with the music does it 30 times a second instead of 60.
    pub calm: bool,
    /// The same, the other way round on a phone: 60 only when asked for.
    pub smooth_phone: bool,
    /// Says under them where they came from.
    pub lyric_source: bool,
    /// The kind of saved items the sidebar shows; 0 is all.
    pub side_filter: usize,
    pub youtube_links: Vec<(String, String)>,
    /// Speed, semitones, and whether the pitch follows the speed: of all, and of single songs.
    pub tune_all: Option<tempo::Kept>,
    pub tunes: HashMap<String, tempo::Kept>,
    /// The best moments put by hand.
    pub my_stars: HashMap<String, stars::Mine>,
    /// The best moment isn't marked on the song's line.
    pub no_star: bool,
    /// The names of the player's buttons come up under the pointer.
    pub tips: bool,
    /// How the sound goes to wireless headphones: one of [`headset::MODES`].
    pub headset: u8,
    /// The headphones that Android was already asked to link, and "" for the permission.
    pub headset_asked: Vec<String>,
    /// Which data of the song are seen, in order. None: the usual ones.
    pub facts: Option<Vec<u8>>,
    /// The first of them also in the big view's top bar.
    pub facts_line: bool,
    /// Which of [`facts::LISTED`] is seen in the lists.
    pub list_fact: usize,
    /// Seconds it takes to go quiet before sleeping.
    pub sleep_fade: Option<u32>,
    pub mix_manual: bool,
    /// The YouTube account was offered at the start and left for later.
    pub accounts_asked: bool,
    /// Magic shuffle: suggestions among the shuffled songs.
    pub magic: bool,
    /// Whose songs it brings: half and half, the ones that sound best, more of Spotify
    /// or more of YouTube.
    pub magic_mix: usize,
    /// Known ones, a bit of everything, or new ones; from 0 to 2.
    pub magic_bold: Option<usize>,
    /// How many of the list's songs go between two.
    pub magic_range: Option<usize>,

    pub mix_shelves: Vec<(String,Vec<(String,String)>)>,
    pub last_volume: Option<f32>,
    pub history: Vec<String>,
    pub discord: bool,
    pub discord_migrated: bool,
    /// The room for songs that was given by default was too little once.
    pub roomier: bool,
    pub canvas: bool,
    /// Its Canvas or else its video; the other way around; or only the Canvas.
    pub video_kind: usize,
    /// Over the whole view, or in the cover's place.
    pub video_place: usize,
    /// In a small square over the view instead. Where it was left, as a part of the room
    /// there is, and how much bigger or smaller than usual it was made.
    pub small_film: bool,
    pub film_at: Option<(f32, f32)>,
    pub film_size: Option<f32>,
    pub reduce: bool,
    pub compact: bool,
    pub eco: bool,
    /// The phone doesn't save by itself when it's short of battery.
    pub saver_off: bool,
    /// Uses a phone's own data as if it were Wi-Fi.
    pub data_freely: bool,
    /// The phone's smaller limit for music already heard was put on.
    pub phone_room: bool,
    /// The phone's own first look was already put on.
    pub phone_look: bool,
    pub fps_limit: FpsLimit,
    pub close_behavior: CloseBehavior,
    pub plain: bool,
    /// The accent color, how clear the glass is and how dark the background: see `look`.
    pub accent: usize,
    pub glass: usize,
    pub veil: usize,
    /// The whole appearance. The four above, and `plain`, are what there was before it.
    pub style: crate::style::Style,
    pub styled: bool,
    /// The looks that were saved, with their names.
    pub styles: Vec<(String, crate::style::Style)>,
    /// Where the small windows were left.
    pub places: [floats::Place; 3],
    /// They may go under other apps.
    pub float_low: bool,
    /// The keys held for the shortcuts that work from any program: see `hotkeys::HELD`.
    pub hotkeys: usize,
    /// Seconds that the end of a song goes over the start of the next.
    pub overlap: u64,
    /// Where the music and everything else goes through, from the next start on.
    pub proxy: String,
    /// Floating panels stay open when something else is clicked.
    pub pane_pin: bool,
    pub output: Option<String>,
    pub audio_quality: AudioQuality,
    #[serde(default)]
    pub language: Option<Language>,
    pub no_keys: bool,
    pub no_connect: bool,
    /// What sounds in this phone is told to Spotify all the time.
    pub connect_shown: bool,
    pub custom_css: bool,
    pub skip_dj_speech: bool,
    #[serde(default)]
    pub dj_access: Option<bool>,
    /// Its plan, as it was last seen: it counts from the first song.
    pub spotify_premium: bool,
    #[serde(default)]
    pub connect_id: String,
    #[serde(default = "normal_size")]
    pub lyric_size: usize,
    pub offset: i32,
    /// The same for only one song, in milliseconds.
    #[serde(default)]
    pub lyric_shifts: std::collections::BTreeMap<String, i32>,
    pub no_sweep: bool,
    /// What marks the word being sung: see `verse::MARKS`.
    #[serde(default)]
    pub word_mark: usize,
    /// The library as rows instead of covers, and in which order.
    #[serde(default)]
    pub lib_list: bool,
    #[serde(default)]
    pub lib_sort: u8,
    /// Whether long silences inside songs are left whole.
    #[serde(default)]
    pub keep_silence: bool,
    /// Offline cache of search-history entities; listening history is separate.
    #[serde(default)]
    pub local_recent: Vec<RecentItem>,
    #[serde(default)]
    pub search_history_v2: bool,
    #[serde(default)]
    pub hidden_recent: Vec<String>,
    #[serde(default)]
    pub blocked_artists: Vec<String>,
    pub eq_enabled: bool,
    #[serde(default = "flat_eq")]
    pub eq_gains: [f32; EQ_BANDS],
    pub eq_preset: usize,
    pub eq_pro: bool,
    pub eq_detail: [f32; 6],
    pub eq_preamp: Option<f32>,
    pub eq_no_spectrum: bool,
    #[serde(
        default,
        alias = "eq_underwater",
        deserialize_with = "crate::equalizer::deserialize_effect_index"
    )]
    pub eq_effect: u8,
    pub eq_saved: Vec<(String, equalizer::Curve)>,
    pub eq_devices: HashMap<String, equalizer::Profile>,
    pub eq_name: Option<String>,
    /// The songs with an equalizer of their own; the one in place now, and everybody's meanwhile.
    pub eq_songs: HashMap<String, equalizer::Own>,
    pub eq_song: Option<String>,
    pub eq_base: Option<equalizer::Profile>,
    #[serde(default)]
    pub playlist_sort: HashMap<String, PlaylistSortSetting>,
}
fn normal_size() -> usize {
    1
}
fn flat_eq() -> [f32; EQ_BANDS] {
    [0.0; EQ_BANDS]
}
pub const EQ_CUSTOM: usize = EQ_PRESETS.len();
pub const EQ_PRESETS: &[(&str, [f32; EQ_BANDS])] = &[
    ("Flat", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Acoustic", [4.0, 3.0, 1.0, 1.5, 2.5, 2.0]),
    ("Bass Booster", [5.0, 4.0, 3.0, 1.0, 0.0, 0.0]),
    ("Bass Reducer", [-3.0, -3.0, -1.0, 0.0, 0.0, 0.0]),
    ("Classical", [4.0, 3.0, 0.0, 0.0, 0.0, 3.0]),
    ("Dance", [5.0, 3.0, 0.0, 1.0, 3.0, 4.0]),
    ("Deep", [4.0, 2.0, 0.0, 1.0, 3.0, 2.0]),
    ("Electronic", [4.0, 2.0, 0.0, 0.0, 3.0, 5.0]),
    ("Hip-Hop", [5.0, 3.0, 0.0, 1.0, 2.0, 1.0]),
    ("Jazz", [3.0, 1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Latin", [3.0, 0.0, 0.0, 1.0, 3.0, 4.0]),
    ("Loudness", [5.0, 3.0, 0.0, 0.0, 3.0, 4.0]),
    ("Lounge", [3.0, 0.0, 0.0, 0.0, 2.0, 3.0]),
    ("Piano", [3.0, 1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Pop", [-1.0, -1.0, 2.0, 3.0, 2.0, 0.0]),
    ("R&B", [4.0, 2.0, 0.0, 1.0, 2.0, 1.0]),
    ("Rock", [4.0, 2.0, 0.0, 1.0, 3.0, 4.0]),
    ("Small Speakers", [4.0, 2.0, 0.0, -1.0, -2.0, -2.0]),
    ("Spoken Word", [-2.0, -1.0, 0.0, 2.0, 3.0, 1.0]),
    ("Treble Booster", [0.0, 0.0, 0.0, 1.0, 3.0, 5.0]),
    ("Treble Reducer", [0.0, 0.0, 0.0, -2.0, -3.0, -3.0]),
    ("Vocal Booster", [-1.0, -2.0, 0.0, 3.0, 3.0, 2.0]),
];
impl Extras {
    /// Rich Presence is on by default now that RustifYT ships a built-in Discord
    /// application. Existing configs predate the marker and migrate once;
    /// turning the toggle off afterwards is preserved.
    pub fn migrate_discord_default(&mut self) -> bool {
        if self.discord_migrated {
            return false;
        }
        self.discord_migrated = true;
        self.discord = true;
        true
    }
    /// Turns the few choices there were into a style.
    pub fn migrate_style(&mut self) -> bool {
        self.style = std::mem::take(&mut self.style).sane();
        for (_, s) in &mut self.styles {
            *s = std::mem::take(s).sane();
        }
        // Who had the app before the phone had a look of its own gets it too, where
        // nothing was chosen by hand.
        let mut own = false;
        if cfg!(target_os = "android") && !std::mem::replace(&mut self.phone_look, true) {
            let (desk, phone) = (crate::style::Wave::usual_desk(), crate::style::Wave::usual_phone());
            for n in 0..desk.len() {
                if self.style.waves[n] == desk[n] {
                    self.style.waves[n] = phone[n].clone();
                    own = true;
                }
            }
        }
        if std::mem::replace(&mut self.styled, true) {
            return own;
        }
        // 0 was violet, the second of its list.
        self.style.accent = [0, 1, 2, 3, 4, 6, 7, 8, 10][(self.accent + 1) % 9];
        self.style.milk = [0.22, 0.1, 0.42][self.glass.min(2)];
        self.style.veil = [1., 0.66, 1.24][self.veil.min(2)];
        self.style.back = if self.plain { 2 } else { 0 };
        true
    }
    pub fn toggle_mute(&mut self, current: f32) -> f32 {
        if current > 0.0 {
            self.last_volume = Some(current);
            0.0
        } else {
            self.last_volume.unwrap_or(0.3)
        }
    }

    pub fn remember(&mut self, q: &str) {
        if q.trim().is_empty() {
            return;
        }
        self.history.retain(|s| !s.eq_ignore_ascii_case(q));
        self.history.insert(0, q.into());
        self.history.truncate(10)
    }
}
pub type Pages = HashMap<Route, Arc<Page>>;
#[derive(Default)]
pub struct View {
    /// The song whose lyrics weren't found: when, and how many times they were looked for.
    pub unsung: Option<(String, std::time::Instant, u8)>,
    pub frame: crate::frame::Frame,
    pub settings_tab: usize,
    /// The option that's being looked for.
    pub sift: String,
    pub proxy: String,
    pub proxy_new: bool,
    /// What's being typed as the key of the updates.
    pub update_key: String,
    /// Where the part to repeat begins, before it's known where it ends, and of what song.
    pub part_from: Option<(String, u64)>,
    /// When the last song was dropped on the window: those that come with it go after it.
    pub dropped_at: f64,
    /// Where the cover of the bar is.
    pub bar_cover: Rect,
    /// The screen is that of a phone: `phone.rs` says where everything goes.
    pub phone: bool,
    /// The window is big, and its parts come together: `frame::grown`.
    pub big: bool,
    /// Where everything was when that changed, and since when it goes to its place.
    pub grew: Option<(frame::Frame, f64)>,
    /// The song's panel came out by itself with the big window.
    pub grew_pane: bool,
    /// The page goes back to its start.
    pub go_top: bool,
    /// Where the places of the sidebar end, from its top.
    pub side_mid: f32,
    pub spectrum: Option<rustify_player::Spectrum>,
    pub ear: crate::ear::Ear,
    pub heard_now: [f32; crate::ear::RANGES],
    pub felt_at: f64,
    pub effort: look::Effort,
    /// A hidden sidebar was called.
    pub side_out: bool,
    pub studio: crate::studio::Studio,
    pub headset: headset::Headset,
    pub mic: headset::Mic,
    /// Android was already told that the app is open.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub droid_on: bool,
    pub pop: Option<panels::Pop>,
    pub homes: home::Homes,
    /// How the player was last told to choose between copies.
    pub choice: Option<rustify_player::copies::Choice>,
    pub looked: copies::Look,
    /// Songs whose other copy turned out not to play.
    pub lone: HashSet<String>,
    pub switch_failed: u64,
    /// Since when another copy is awaited; negative once it was said.
    pub switch_since: f64,
    /// How tall the sound panel's content came out.
    pub sound_height: f32,
    pub lyrics_height: f32,
    /// The panel is being carried by its header.
    pub pane_held: bool,
    /// The other button was just pressed twice in the same place: what's there goes back to
    /// where it opens by itself.
    pub right_twice: bool,
    pub right_last: (Vec2, f64),
    /// On its way back to where it opens: where it was, and since when.
    pub pane_home: Option<(Vec2, f64)>,
    /// The last place the song was taken to while its line is dragged, and when.
    pub scrubbed: Option<(f64, u64)>,
    /// Translated lyrics, by song.
    pub said: HashMap<String, words::Said>,
    /// When one that failed was last asked for, and how many times.
    pub unsaid: HashMap<String, (Instant, u32)>,
    /// How their lines are read in Latin letters.
    pub read_as: HashMap<String, Option<Arc<Vec<rustify_core::readings::LineReading>>>>,
    pub pop_at: Rect,
    /// Where the pointer took the small panel that's open, from its corner.
    pub pop_grab: Option<Vec2>,
    pub global_search: global_search::GlobalSearch,
    pub finder: finder::Finder,
    pub show_mix: bool,
    pub mix: mix::Mix,
    pub magic: magic::Magic,
    /// The Google sign-in window is open.
    pub youtube_busy: bool,
    /// The session that ended is being looked for behind, and when it last was.
    pub renewing: bool,
    pub renewed: Option<Instant>,
    /// The whole player was opened by a finger that's still down.
    pub slid: bool,
    /// The start offers to link the YouTube account.
    pub ask_accounts: bool,
    pub ask_since: Option<f64>,
    /// The rate Spotify last streamed at.
    pub spotify_kbps: Option<u32>,
    pub youtube_url: String,
    pub youtube_title: String,
    pub eq: equalizer::Editor,
    pub plan: String,
    /// When it was last asked for.
    pub plan_asked: f64,
    pub market: String,
    pub edit_when_ready: Option<String>,
    pub membership: HashMap<String, bool>,
    /// When each page was last looked at again for what changed elsewhere, and when it will be.
    pub looks: HashMap<Route, (f64, f64)>,
    /// Pages the service said that changed.
    pub nudged: HashSet<Route>,
    pub was_here: bool,
    pub revision: u64,
    pub past: Vec<Route>,
    pub forward: Vec<Route>,
    pub entered: f64,
    pub query: String,
    pub search_at: Option<f64>,
    pub focus_search: bool,
    pub editing: bool,
    pub filter: usize,
    pub local_filter: String,
    /// What the library is searched for, and from which service it shows.
    pub lib_search: String,
    pub lib_source: usize,
    pub find: find::Find,
    pub pane: Pane,
    pub last_pane: Pane,
    /// The one open in the last frame, what it grew from and where it was dragged to.
    pub seen_pane: Pane,
    /// The last press, to know what was asked for from where.
    pub touched: (Vec2, f64),
    pub heard: heard::Heard,
    pub recent_tab: usize,
    /// Asked once to forget what was heard.
    pub forget: bool,
    pub best: Option<moments::Playing>,
    pub peaks: peaks::Peaks,
    pub downloads: downloads::Downloads,
    pub my_star: stars::Editor,
    pub facts_open: bool,
    /// Where the open panel is.
    pub pane_rect: Rect,
    /// The order of the list on screen, and what it was worked out from.
    pub order: (u64, Arc<Vec<usize>>),
    /// Seconds heard when the song's data were last kept.
    pub facts_said: f32,
    pub tryouts: moments::Tryouts,
    /// The heart just pressed, and when; and whether what one press does is done.
    pub hearts: Option<(Track, f64)>,
    pub hearts_done: bool,
    pub carry: Option<carry::Carry>,
    pub carry_turn: u64,
    /// It was said that a sorted list can't be put in order by hand.
    pub told_order: bool,
    /// Songs moved while another move was being saved.
    pub moves: std::collections::VecDeque<changes::Change>,
    /// How far down the queue was asked for, and of which one.
    pub asked_ahead: (u64, usize),
    pub dial: tempo::Dial,
    /// The song under the pointer: since when, the last time, and whether it's being made ready.
    pub warm: Option<(String, f64, f64, bool)>,
    /// The songs that came on screen, those whose other copy is still to be looked for, and
    /// when the wheel last moved.
    pub seen_songs: HashSet<String>,
    pub sights: Vec<Track>,
    pub scrolled: f64,
    /// Lyrics were opened since the start, so they'll be wanted.
    pub sings: bool,
    pub pane_from: Rect,
    /// A list or a palette is open over it.
    pub pane_busy: bool,
    pub expanded: bool,
    pub video: usize,
    pub seek: Option<f32>,
    pub menu: Option<menus::Menu>,
    pub menu_pos: Vec2,
    pub menu_time: f64,
    pub menu_focus: bool,
    pub menu_exit: Option<menus::MenuExit>,
    pub submenu: Option<menus::Submenu>,
    pub submenu_pos: Vec2,
    pub submenu_time: f64,
    pub right_targets: Vec<(Rect, menus::Menu)>,
    /// The page of what the pointer is on, and since when.
    pub pointed: Option<(Route, f64)>,
    pub create_add_track: Option<Track>,
    /// The list whose songs go into the one being created.
    pub create_add_from: Option<String>,
    /// The description and the photo of the one being created.
    pub create_more: Option<(String, Option<PathBuf>)>,
    /// What's left to save once the change under way is done.
    pub afterwards: std::collections::VecDeque<changes::Change>,
    pub others: others::Others,
    pub sleep: Option<SleepTimer>,
    pub sleep_fading: bool,
    /// What the speed controls change: this song or all.
    pub tune_scope: usize,
    pub tune_more_open: bool,
    pub tune_dirty: Option<f64>,
    pub credits: Option<credits::Modal>,
    pub logout: bool,
    pub shelves: HashMap<Id, usize>,
    pub descriptions: HashSet<Id>,
    pub cache_bytes: Option<u64>,
    pub scanning: bool,
    pub rescan: bool,
    pub error_serial: u64,
    pub empty_next_serial: u64,
    pub finished: u64,
    pub saved_at: f64,
    pub snapshot_ready: bool,
    pub last_presence: Option<(String, bool, i64)>,
    pub pending_play: Option<Route>,
    pub restore: Option<Route>,
    /// What was heard the last time, until it's back in the player.
    pub last: Option<last::Last>,
    pub wrote: last::Written,
    /// A small window to open or close, asked from another one.
    pub float_next: Option<floats::Kind>,
    pub started: bool,
    pub outputs: Option<Vec<(String, String)>>,
    pub history_tab: usize,
    pub fullscreen: bool,
    pub media_tried: bool,
    pub media_error: bool,
    /// When what failed for lack of internet is asked for again, and how many times it was.
    pub retry: (f64, usize),
    pub stage: stage::Stage,
    pub square: square::Square,
    pub loading_done: Option<f64>,
    pub loading_out_from: f32,
    pub loading_since: Option<f64>,
    pub page_in_at: f64,
    pub cover_morph: Option<CoverMorph>,
    pub morph_back: Option<MorphBack>,
    pub hero_current: Option<(Route, Rect)>,
    pub rendering_old: bool,
    pub search_history_open: bool,
    pub search_rect: Rect,
    pub history_searches: Vec<RecentItem>,
    pub history_loading: bool,
    pub history_at: f64,
    pub search_filter: usize,
    /// When the current UI language was picked, for the fade/slide swap.
    pub lang_at: f64,
    /// Scroll position of each search page and filter. The state of a scroll
    /// area is forgotten when it is not drawn for a while.
    pub search_scroll: HashMap<(Route, usize), Place>,
    /// Where the endless list of the search page drawn last starts on screen.
    pub search_list: Option<(ListKind, f32)>,
    /// How far down each page was left, and the page seen in the last frame.
    pub scrolls: HashMap<Route, f32>,
    pub shown_page: Option<Route>,
    /// When to write down where the listener is.
    pub left_at: f64,
    /// Where each floating panel was dragged to, by its name.
    pub panes_at: HashMap<String, (f32, f32)>,
    /// Where the pointer took the open one, from its corner.
    pub pane_grab: Vec2,
    pub search_loading: HashSet<(Route, SearchGroup)>,
    pub search_errors: HashMap<(Route, SearchGroup), &'static str>,
    pub transition: Transition,
    pub transition_at: f64,
    pub next_transition: Option<Transition>,
    pub side_index: usize,
    pub prev_route: Option<Route>,
    pub prev_page: Option<Arc<Page>>,
    pub home_prev: Option<HomeData>,
    pub home_dir: f32,
    pub home_at: f64,
    pub home_pending: bool,
    pub home_fade_only: bool,
    pub artist_modal: Option<ArtistModal>,
    pub artist_years: HashMap<String, Option<u32>>,
    pub bar_old: Option<Track>,
    pub bar_since: f64,
    pub bar_sign: f32,
    pub connect: connect::ConnectState,
    pub remote_tracks: HashMap<String, Track>,
    pub connect_fetching: HashSet<String>,
    pub connect_skipped: HashSet<String>,
    pub connect_fetch_at: f64,
    pub connect_remote: String,
    /// One that didn't answer, and what was known of it then: until it says something new, this
    /// one isn't its remote.
    pub connect_deaf: Option<(String, i64)>,
    /// What is brought after opening, one by one, when nothing else is going on. And since when.
    pub waiting: Vec<Route>,
    pub waited: f64,
    /// The list that's about to start does so shuffled.
    pub mix_next: bool,
    pub connect_pending: Option<(String, f64)>,
    pub connect_volume: Option<RemoteVolume>,
    pub connect_active: Option<connect::DeviceView>,
    pub connect_prev_active: Option<connect::DeviceView>,
    pub connect_switch_at: f64,
}
/// An endless list on the search page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListKind {
    #[cfg_attr(not(test), allow(dead_code))]
    Tracks,
    Cards,
}
impl ListKind {
    /// Items in a row and the height of a row, in a list this wide.
    pub fn rows(self, width: f32) -> (usize, f32) {
        match self {
            Self::Tracks => (1, 60.),
            Self::Cards => {
                let (count, gap, w) = card_columns(width);
                (count, w + 59. + gap)
            }
        }
    }
}
/// Number of cards in a row of this width, the gap and the width of a card.
pub fn card_columns(width: f32) -> (usize, f32, f32) {
    let size = crate::look::style().card_size;
    let count = (width / (166. * size)).floor().clamp(2., 12.) as usize;
    let gap = 18.;
    (count, gap, (width + gap) / count as f32 - gap)
}
/// A scroll position that stays at the same item when the width changes, and
/// with it the number of cards in a row.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    pub y: f32,
    /// The list, and where it starts in the content.
    list: Option<(ListKind, f32)>,
    width: f32,
    /// The item at the top, and how much of its row is scrolled away. There is
    /// none while the page is above the list.
    pub item: Option<usize>,
    part: f32,
}
impl Place {
    /// Takes over a position the reader scrolled to. The item stays the same
    /// if the position did, so going through several widths adds up to nothing.
    pub fn scrolled(&mut self, y: f32) {
        if (y - self.y).abs() <= 0.5 {
            return;
        }
        self.y = y;
        self.item = None;
        if let Some((kind, top)) = self.list.filter(|(_, top)| y > *top) {
            let (count, height) = kind.rows(self.width);
            let row = ((y - top) / height).round();
            self.item = Some(row as usize * count);
            self.part = (y - top) / height - row;
        }
    }
    /// Notes the layout of this frame. Returns `true` if the position moved.
    pub fn laid_out(&mut self, list: Option<(ListKind, f32)>, width: f32) -> bool {
        let same = self.width == width
            && match (self.list, list) {
                (Some((a, x)), Some((b, y))) => a == b && (x - y).abs() <= 1.,
                (a, b) => a == b,
            };
        if same {
            return false;
        }
        let old = self.y;
        let first = self.list.is_none();
        (self.list, self.width) = (list, width);
        if first {
            self.y = f32::NEG_INFINITY;
            self.scrolled(old);
        } else if let (Some(item), Some((kind, top))) = (self.item, list) {
            let (count, height) = kind.rows(width);
            self.y = (top + ((item / count) as f32 + self.part) * height).max(0.);
        }
        (self.y - old).abs() > 0.5
    }
    pub fn resized(&mut self, width: f32) -> bool {
        self.laid_out(self.list, width)
    }
}
#[derive(Clone)]
pub struct RemoteVolume {
    pub target: String,
    pub value: f32,
    pub changed_at: f64,
    pub sent_at: f64,
}
#[derive(Clone)]
pub enum SleepTimer {
    Time {
        until: std::time::Instant,
        /// How long it was set for, in seconds.
        long: u64,
    },
    /// Songs left, with the one playing.
    Songs {
        left: u32,
        uri: String,
    },
}

pub fn friendly(e: &str) -> &'static str {
    if e.starts_with("offline: ") {
        tr("Sin conexión: esta canción no está descargada")
    } else if e.contains("http status 403") {
        tr("This track can’t be played on your account. It may be restricted by explicit-content settings, unavailable in your region, or require Premium.")
    } else if e.contains("http status 401")
        || e.contains("token refresh failed")
        || e.contains("no access token")
    {
        tr("Session expired. Sign in again from Settings.")
    } else if e.contains("output") {
        tr("Check your audio output device and try again.")
    } else if e.contains("local file") {
        tr("File unavailable. Rescan your music folders.")
    } else {
        tr("Couldn’t load this item. Check your connection and try again.")
    }
}
pub fn sidebar_index(route: &Route) -> Option<usize> {
    match route {
        Route::Home(_) | Route::Search(_) => Some(0),
        Route::Library(_) => Some(1),
        Route::Item(u, _) if u == LIKED => Some(2),
        Route::Moments => Some(3),
        Route::Mixes => Some(4),
        Route::Recents(_) => Some(5),
        Route::Downloads => Some(6),
        Route::Files => Some(7),
        Route::Settings => Some(9),
        _ => None,
    }
}
pub fn recent_item_from_card(c: &Card) -> RecentItem {
    RecentItem {
        uri: c.uri.clone(),
        kind: c.kind,
        title: c.title.clone(),
        subtitle: strip_html(&c.subtitle),
        art: c.art.clone(),
        color: c.color,
        added_at: String::new(),
    }
}
pub fn recent_item_from_track(t: &Track) -> RecentItem {
    RecentItem {
        uri: t.uri.clone(),
        kind: if t.uri.starts_with("spotify:episode:") {
            EntityKind::Other
        } else {
            EntityKind::Track
        },
        title: t.title.clone(),
        subtitle: t.artist_names.clone(),
        art: t.art.clone(),
        color: t.color,
        added_at: String::new(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_place_stays_at_its_item_through_widths() {
        let list = Some((ListKind::Cards, 57.));
        let mut p = Place::default();
        p.scrolled(4000.);
        p.laid_out(list, 1076.);
        let (y, item) = (p.y, p.item.unwrap());
        assert!(y == 4000. && item > 0 && item % 6 == 0);
        // A drawer slides open and shut: every width on the way is drawn.
        for w in (500..=1076).rev().chain(500..=1076) {
            p.resized(w as f32);
            p.scrolled(p.y);
            p.laid_out(list, w as f32);
            let (count, height) = ListKind::Cards.rows(w as f32);
            let top = 57. + (item / count) as f32 * height;
            assert!((p.y - top).abs() <= height * 0.51, "width {w}");
            assert_eq!(p.item, Some(item));
        }
        assert!((p.y - y).abs() < 0.5);

        // Songs keep their row when the shelves above them grow.
        let mut p = Place::default();
        p.scrolled(3000.);
        p.laid_out(Some((ListKind::Tracks, 2000.)), 1076.);
        assert!(p.laid_out(Some((ListKind::Tracks, 2150.)), 900.));
        assert!((p.y - 3150.).abs() < 0.5);
    }

    #[test]
    fn mute_preserves_quiet_volume_across_restart() {
        let mut prefs: Extras = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.toggle_mute(0.0), 0.3);
        assert_eq!(prefs.toggle_mute(0.02), 0.0);
        let mut restored: Extras =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(restored.toggle_mute(0.0), 0.02);
    }
    #[test]
    fn equalizer_prefs_roundtrip_and_defaults() {
        let mut prefs = Extras::default();
        assert!(!prefs.eq_enabled);
        assert_eq!(prefs.eq_gains, [0.0; EQ_BANDS]);
        assert_eq!(prefs.eq_preset, 0);
        prefs.eq_enabled = true;
        prefs.eq_gains = EQ_PRESETS[2].1;
        prefs.eq_preset = 2;
        let restored: Extras =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert!(restored.eq_enabled);
        assert_eq!(restored.eq_gains, prefs.eq_gains);
        assert_eq!(restored.eq_preset, 2);
        let legacy: Extras = serde_json::from_str("{\"history\":[]}").unwrap();
        assert!(!legacy.eq_enabled);
        assert_eq!(legacy.eq_gains, [0.0; EQ_BANDS]);
        assert_eq!(legacy.eq_preset, 0);
        for (name, gains) in EQ_PRESETS {
            assert!(
                gains.iter().all(|g| g.abs() <= EQ_MAX_DB),
                "preset {name} out of range"
            );
        }
    }
    #[test]
    fn discord_defaults_on_with_one_time_opt_out() {
        let mut fresh = Extras::default();
        assert!(!fresh.discord_migrated);
        assert!(fresh.migrate_discord_default());
        assert!(fresh.discord);
        assert!(!fresh.migrate_discord_default());
        fresh.discord = false;
        let mut restored: Extras =
            serde_json::from_slice(&serde_json::to_vec(&fresh).unwrap()).unwrap();
        assert!(!restored.migrate_discord_default());
        assert!(!restored.discord);
        let mut legacy: Extras = serde_json::from_str("{\"discord\":false}").unwrap();
        assert!(legacy.migrate_discord_default());
        assert!(legacy.discord);
    }
    #[test]
    fn links() {
        assert_eq!(
            Route::link("https://open.spotify.com/intl-de/album/abcdef?si=x"),
            Some(Route::item("spotify:album:abcdef"))
        );
        assert_eq!(
            Route::link("spotify:playlist:37i9dQZF1F5p3rmiWPIYgZ"),
            Some(Route::item(LIKED))
        );
        assert_eq!(Route::link("other:track:abc"), None);
        let song = Some(Route::item("youtube:track:abcdefghijk"));
        for l in ["youtu.be/abcdefghijk?si=x", "http://www.youtube.com/watch?v=abcdefghijk&list=PL1", "https://youtube.com/shorts/abcdefghijk", "m.youtube.com/watch?v=abcdefghijk"] {
            assert_eq!(Route::link(l), song, "{l}");
        }
        assert_eq!(Route::link("open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8?si=x"), Some(Route::item("spotify:track:4PTG3Z6ehGkBFwjybzWkR8")));
        assert_eq!(Route::link("youtube.com"), None);
        assert_eq!(
            Route::link("spotify:user:a:folder:b"),
            Some(Route::Library("spotify:user:a:folder:b".into()))
        );
    }
    #[test]
    fn frame_rate_limit_defaults_to_adaptive() {
        let extras: Extras = serde_json::from_str("{}").unwrap();
        assert_eq!(extras.fps_limit, FpsLimit::Adaptive);
        assert_eq!(extras.close_behavior, CloseBehavior::MinimizeToTray);
        assert_eq!(extras.audio_quality, AudioQuality::Auto);
        assert_eq!(extras.language, None);
        assert!(!extras.custom_css);
        assert_eq!(
            FpsLimit::Fps60.interval(),
            Some(std::time::Duration::from_micros(16_666))
        );
        assert_eq!(
            FpsLimit::Fps90.interval(),
            Some(std::time::Duration::from_micros(11_111))
        );
        assert_eq!(FpsLimit::Adaptive.interval(), None);
    }
    #[test]
    fn history() {
        let mut x = Extras::default();
        for n in 0..15 {
            x.remember(&n.to_string())
        }
        x.remember("12");
        assert_eq!(x.history.len(), 10);
        assert_eq!(x.history[0], "12");
    }
}
