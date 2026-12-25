use super::*;
/// Whether an address can be one of a proxy, and how it's written whole.
pub fn proxy_address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let whole = if typed.contains("://") { typed.to_owned() } else { format!("http://{typed}") };
    let kind = whole.split("://").next()?;
    let host = whole.split("://").nth(1)?.rsplit('@').next()?;
    let port = host.trim_end_matches('/').rsplit_once(':')?.1;
    (["http", "https", "socks5", "socks5h"].contains(&kind) && port.parse::<u16>().is_ok_and(|p| p > 0)).then_some(whole)
}
/// Before anything is asked for: everything that asks looks at these when it's made.
pub fn use_proxy() {
    let kept = user_data::read_settings::<Extras>(&extras_path()).and_then(|e| proxy_address(&e.proxy));
    if let Some(at) = kept {
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            std::env::set_var(name, &at);
        }
    }
}
fn extras_path() -> PathBuf {
    user_data::data_dir().join("interface.json")
}

pub fn restore_for_account(saved: &str, current: &str) -> bool {
    saved.is_empty() || current.is_empty() || saved.eq_ignore_ascii_case(current)
}

fn history_label(item: &RecentItem) -> Option<(String, String)> {
    (item.kind == EntityKind::Track).then(|| {
        (
            item.title.trim().to_lowercase(),
            item.subtitle.trim().to_lowercase(),
        )
    })
}

fn merge_search_history(
    local: &[RecentItem],
    server: &[RecentItem],
    hidden: &[String],
) -> Vec<RecentItem> {
    let hidden: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_labels = HashSet::new();
    for item in local.iter().chain(server) {
        if item.uri.is_empty()
            || hidden.contains(item.uri.as_str())
            || !seen.insert(item.uri.clone())
        {
            continue;
        }
        if let Some(label) = history_label(item) {
            if !seen_labels.insert(label) {
                continue;
            }
        }
        out.push(item.clone());
    }
    out.truncate(80);
    out
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn remote_image_url(raw: &str) -> Option<String> {
    if let Some(id) = raw.strip_prefix("spotify:image:") {
        return Some(format!("https://i.scdn.co/image/{id}"));
    }
    if raw.starts_with("https://") || raw.starts_with("http://") {
        return Some(raw.into());
    }
    if raw.len() >= 32 && raw.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("https://i.scdn.co/image/{raw}"));
    }
    None
}

fn remote_track_fallback(rt: &connect::RemoteTrackView, duration_ms: u64) -> Track {
    let meta = &rt.metadata;
    let pick = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| meta.get(*k).filter(|v| !v.is_empty()).cloned())
    };
    let title =
        pick(&["title", "name", "track_name"]).unwrap_or_else(|| tr("Loading track…").into());
    let artist_names = pick(&["artist_name", "artist_names", "artist"]).unwrap_or_default();
    let album_title = pick(&["album_title", "album_name"]).unwrap_or_default();
    let album_uri = if rt.album_uri.is_empty() {
        pick(&["album_uri"]).unwrap_or_default()
    } else {
        rt.album_uri.clone()
    };
    let artist_uri = if rt.artist_uri.is_empty() {
        pick(&["artist_uri"]).unwrap_or_default()
    } else {
        rt.artist_uri.clone()
    };
    let album = (!album_uri.is_empty()).then(|| AlbumRef {
        uri: album_uri,
        name: album_title,
    });
    let artists = if !artist_uri.is_empty() && !artist_names.is_empty() {
        vec![ArtistRef {
            uri: artist_uri,
            name: artist_names.clone(),
        }]
    } else {
        Vec::new()
    };
    let mut art = ImageSet::default();
    if let Some(url) = pick(&["image_url", "image_uri", "image"]).and_then(|u| remote_image_url(&u))
    {
        art.sources.push(ImageSource {
            url,
            width: Some(640),
            height: Some(640),
        });
    }
    let duration = pick(&["duration"])
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(duration_ms);
    Track {
        uri: rt.uri.clone(),
        title,
        artists,
        artist_names,
        album,
        duration_ms: duration,
        art,
        playable: true,
        ..Default::default()
    }
}

fn connect_toast(message: &str) -> String {
    match message {
        "Connect access denied" => tr("Spotify Connect access denied. Check your account.").into(),
        "Rate limited" => tr("Spotify Connect is rate limited. Try again in a minute.").into(),
        "Refreshing session" => tr("Refreshing Spotify session…").into(),
        "Connect request timed out" | "Connect unavailable" => {
            tr("Couldn't reach Spotify Connect. Check your connection.").into()
        }
        _ => tr("Spotify Connect request failed.").into(),
    }
}

/// An error of the connection, that may well be gone in a while.
fn passing(error: &str) -> bool {
    [tr("Couldn’t load this item. Check your connection and try again."), tr("Request timed out. Try again.")].contains(&error)
}
/// A song that can have something to see.
fn has_clip(uri: &str) -> bool {
    uri.starts_with("spotify:track:") || rustify_youtube::convert::track_id(uri).is_some()
}
/// One at a time, and only the latest.
static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Where the listener was: the page, how far down, and what was open.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Left {
    page: String,
    what: String,
    y: f32,
    recent_tab: usize,
    lib_source: usize,
    settings_tab: usize,
    search_filter: usize,
    queue_tab: usize,
    clips_source: usize,
    pane: u8,
    /// Where each floating panel was taken to.
    panes: HashMap<String, (f32, f32)>,
    floats: u32,
}
impl Left {
    fn of(r: &Route) -> (&'static str, &str) {
        match r {
            Route::Home(f) => ("home", f),
            Route::Search(q) => ("search", q),
            Route::Library(f) => ("library", f),
            Route::Item(u, _) => ("item", u),
            Route::Recents(_) => ("recents", ""),
            Route::Files => ("files", ""),
            Route::Mixes => ("mixes", ""),
            Route::Moments => ("shazam", ""),
            Route::Downloads => ("offline", ""),
            Route::Settings => ("settings", ""),
            Route::Profile => ("profile", ""),
            Route::User(u) => ("user", u),
            Route::Lyrics(_) => ("", ""),
        }
    }
    fn route(&self) -> Option<Route> {
        let what = self.what.clone();
        Some(match self.page.as_str() {
            "home" => Route::Home(what),
            "search" => Route::Search(what),
            "library" => Route::Library(what),
            "item" if !what.is_empty() => Route::Item(what, 0),
            "recents" => Route::Recents(0),
            "files" => Route::Files,
            "mixes" => Route::Mixes,
            "shazam" => Route::Moments,
            "offline" => Route::Downloads,
            "settings" => Route::Settings,
            "profile" => Route::Profile,
            "user" if !what.is_empty() => Route::User(what),
            _ => return None,
        })
    }
}

impl Desk {
    pub fn playlist_sort_for(&self, uri: &str, liked: bool) -> PlaylistSortSetting {
        self.extra
            .playlist_sort
            .get(uri)
            .copied()
            .unwrap_or_else(|| {
                if liked {
                    PlaylistSortSetting::new(PlaylistSort::Added)
                } else {
                    PlaylistSortSetting::default()
                }
            })
    }
    pub fn episode_sort_for(&self, uri: &str) -> EpisodeSort {
        self.extra.show_sort.get(uri).copied().unwrap_or_default()
    }
    /// Stores a podcast's episode order and fetches its pages again in that order.
    pub fn set_episode_sort(&mut self, uri: &str, sort: EpisodeSort) {
        self.extra.show_sort.insert(uri.to_string(), sort);
        if let Ok(mut sorts) = self.jobs.show_sort.lock() {
            sorts.insert(uri.to_string(), sort);
        }
        self.save();
        let mine = |r: &Route| matches!(r, Route::Item(u, _) if u == uri);
        self.pages.retain(|r, _| !mine(r));
        self.loading.retain(|r, _| !mine(r));
        self.errors.retain(|r, _| !mine(r));
        let target = Route::Item(uri.to_string(), 0);
        if matches!(&self.route, Route::Item(u, _) if u == uri) {
            self.switch(target)
        } else {
            self.go(target)
        }
    }
    pub fn playlist_order(&self, l: &PlaylistPage) -> Vec<usize> {
        let liked = l.uri == LIKED;
        playlist_sort_order(&l.tracks, self.playlist_sort_for(&l.uri, liked))
    }
    /// The same for the page on screen, worked out again only when something changed.
    pub fn order_of(&mut self, l: &PlaylistPage, sort: PlaylistSortSetting) -> Arc<Vec<usize>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        l.uri.hash(&mut h);
        (sort.key as usize, sort.desc).hash(&mut h);
        for t in l.tracks.iter() {
            t.uri.hash(&mut h);
        }
        let key = h.finish();
        if self.v.order.0 != key || self.v.order.1.len() != l.tracks.len() {
            self.v.order = (key, Arc::new(playlist_sort_order(&l.tracks, sort)));
        }
        self.v.order.1.clone()
    }
    pub fn playlist_tracks_ordered(&self, l: &PlaylistPage) -> Vec<Track> {
        let order = self.playlist_order(l);
        if order.iter().enumerate().all(|(i, &j)| i == j) {
            l.tracks.clone()
        } else {
            order
                .into_iter()
                .filter_map(|i| l.tracks.get(i).cloned())
                .collect()
        }
    }
    pub fn new(s: AuthSession) -> Self {
        let mut prefs = user_data::load_preferences();
        let mut extra: Extras = user_data::read_settings(&extras_path())
            .unwrap_or_else(|| Extras {
                lyric_size: 1,
                word_mark: 0,
                lib_list: false,
                lib_sort: 0,
                keep_silence: false,
                ..Default::default()
            });
        let language_first = extra.language.is_none();
        if language_first {
            extra.language = Some(crate::i18n::Language::detect());
        }
        crate::i18n::set(extra.language.unwrap_or_default());
        rustify_youtube::text::set_spanish(crate::i18n::current() == crate::i18n::Language::Spanish);
        let restyled = extra.migrate_style();
        let discord_migrated = extra.migrate_discord_default();
        // So little that songs had to be asked for again: that was the default before.
        let roomier = !std::mem::replace(&mut extra.roomier, true);
        if roomier && prefs.audio_cache_limit_mb == 512 {
            prefs.audio_cache_limit_mb = 2048;
        }
        let search_history_migrated = !extra.search_history_v2;
        if search_history_migrated {
            extra.local_recent.clear();
            extra.search_history_v2 = true;
        }
        extra.validate_eq();
        rustify_core::spclient::set_audio_quality(extra.audio_quality);
        rustify_core::cache::set_best(extra.spotify_premium);
        if !cfg!(test) {
            covers::start();
        }
        let cached_access = extra.dj_access;
        let account = s.username().unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let jobs = Jobs {
            api: ApiClient::from_session(&s),
            user: account.clone(),
            guest: s.is_guest(),
            tx,
            limit: Arc::new(tokio::sync::Semaphore::new(16)),
            decoding: Arc::new(tokio::sync::Semaphore::new(
                std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 6),
            )),
            tracks: Default::default(),
            show_sort: Arc::new(std::sync::Mutex::new(extra.show_sort.clone())),
        };
        // A phone's room is for more things than music that comes again when it's asked for.
        if cfg!(target_os = "android") && !std::mem::replace(&mut extra.phone_room, true) && prefs.audio_cache_limit_mb == 2048 {
            prefs.audio_cache_limit_mb = 512;
        }
        AudioCache::limit(prefs.audio_cache_limit_mb.clamp(64, 16384) * 1024 * 1024);
        rustify_core::data::freely(extra.data_freely);
        rustify_core::data::shown(extra.connect_shown);
        let cache = AudioCache::default_dir();
        if !cfg!(test) {
            let cache = cache.clone();
            std::thread::spawn(move || cache.tidy());
        }
        #[cfg(target_os = "android")]
        let on = droid::lent();
        #[cfg(not(target_os = "android"))]
        let on = None;
        let player = on.unwrap_or_else(|| Player::spawn_with(s.clone(), cache));
        let audio = player.snapshot();
        player.set_volume(prefs.volume);
        player.send(PlayerCommand::SkipDjSpeech(extra.skip_dj_speech));
        player.equalizer().configure(extra.eq_config());
        player.equalizer().set_trim_silence(!extra.keep_silence);
        player.equalizer().set_hearing(rustify_player::Hearing::unpack(extra.hearing));
        player.send(PlayerCommand::SetOutput(extra.output.clone()));
        player.set_auto_advance(prefs.auto_advance);
        player.set_blocked_artists(extra.blocked_artists.clone());
        player.set_shuffle(prefs.shuffle);
        player.set_magic(extra.magic);
        rustify_player::clip::from_star(extra.star_mode);
        for (uri, m) in &extra.my_stars {
            rustify_player::clip::own(uri, Some(m.at));
        }
        player.send(magic::every(extra.magic_range));
        player.send(PlayerCommand::Overlap(extra.overlap * 1000));
        player.send(tempo::tunes(&extra));
        player.set_repeat(match prefs.repeat.as_str() {
            "track" => RepeatMode::Track,
            "context" => RepeatMode::Context,
            _ => RepeatMode::Off,
        });
        let device_id = rustify_core::user_data::stable_device_id();
        let new_id = extra.connect_id != device_id;
        if new_id {
            extra.connect_id = device_id;
        }
        let mut d = Self {
            #[cfg(windows)]
            setup_child: None,
            #[cfg(windows)]
            startup: None,
            dj: Default::default(),
            dj_access: if cfg!(test) {
                Some(true)
            } else {
                cached_access.filter(|_| !jobs.guest)
            },
            connect: connect::Receiver::spawn(
                s,
                jobs.clone(),
                player.clone(),
                extra.connect_id.clone(),
                !extra.no_connect && !jobs.guest && !cfg!(test),
            ),
            media: None,
            hotkeys: None,
            jobs,
            rx,
            player,
            audio: audio.clone(),
            local: audio,
            prefs,
            extra,
            presence: None,
            route: Route::home(),
            pages: Pages::new(),
            loading: HashMap::new(),
            errors: HashMap::new(),
            serial: 0,
            likes: HashSet::new(),
            pending: None,
            art: Art::default(),
            floats: Vec::new(),
            movie: Default::default(),
            updater: Default::default(),
            news: updater::News::startup(),
            v: View::default(),
        };
        d.come_back();
        d.youtube_who();
        d.v.connect = d.connect.snapshot();
        if language_first || restyled || roomier || discord_migrated || new_id || search_history_migrated {
            d.save();
        }
        #[cfg(test)]
        if std::env::var_os("RUSTIFY_MIX_FIXTURE").is_some() {return d;}
        if !cfg!(test) {
            if !d.jobs.guest {
                d.jobs.dj_access();
            }
            // Its connections are open before the first search.
            d.v.ask_accounts = !d.jobs.guest
                && !rustify_youtube::engine().signed_in() && !d.extra.accounts_asked;
        }
        if d.extra.discord && !cfg!(test) {
            d.presence = discord::spawn()
        }
        if !cfg!(test) {
            d.last_home(&account);
            ready::of(&account);
        }
        // A computer brings all of it at once. A phone brings what is seen first, and the rest
        // in its turn: together they stop the first touches and warm it up.
        let (first, mut rest) = ([Route::home(), Route::library()], vec![Route::Mixes, Route::Profile, Route::item(LIKED)]);
        for r in first {
            d.request(r, true)
        }
        if cfg!(target_os = "android") {
            d.v.waiting = rest;
        } else {
            while let Some(r) = rest.pop() {
                d.request(r, true)
            }
        }
        // Written at each song; the preferences only know the one there was when they were saved.
        let last = last::Last::read(&account).filter(|_| d.audio.now_playing.is_none());
        if let Some(l) = &last {
            (d.prefs.last_track_uri, d.prefs.last_context_uri, d.prefs.last_position_ms) = (l.song.uri.clone(), l.uri.clone(), l.at);
            d.prefs.last_account = account.clone();
        }
        let loose = last.as_ref().is_some_and(last::Last::loose);
        d.v.last = last;
        if loose {
            d.back_now();
        } else if restore_for_account(&d.prefs.last_account, &account)
            && !d.prefs.last_track_uri.is_empty()
        {
            let r = if local_files::is_local_uri(&d.prefs.last_track_uri) {
                Some(Route::Files)
            } else {
                Route::link(&d.prefs.last_context_uri)
                    .or_else(|| Route::link(&d.prefs.last_track_uri))
            };
            if let Some(r) = r {
                d.ensure(&r);
                d.v.restore = Some(r)
            }
        }
        // Asked for when the search is opened.
        d.v.history_loading = !cfg!(target_os = "android");
        d.v.transition = Transition::Reveal;
        d.v.transition_at = -1.;
        d.v.entered = -1.;
        if d.v.history_loading {
            d.jobs.history();
        }
        if !cfg!(test) {
            d.jobs.downloads();
        }
        // The tests open many of these; none of them asks GitHub anything.
        if !cfg!(test) {
            d.updater.check(false);
        }
        let here = d.route.clone();
        d.ensure(&here);
        d
    }
    /// Goes back to where the listener was when the app was closed.
    fn come_back(&mut self) {
        let left = self.extra.left.clone();
        let v = &mut self.v;
        (v.recent_tab, v.lib_source, v.settings_tab) = (left.recent_tab, left.lib_source, left.settings_tab);
        (v.search_filter, v.history_tab) = (left.search_filter, left.queue_tab);
        v.tryouts.source = left.clips_source;
        v.panes_at = left.panes.clone();
        if self.extra.start_home || cfg!(test) {
            return;
        }
        if let Some(r) = left.route() {
            if let Route::Search(q) = &r {
                self.v.query = q.clone();
            }
            if let Some(i) = sidebar_index(&r) {
                self.v.side_index = i;
            }
            self.v.scrolls.insert(r.clone(), left.y);
            self.route = r;
        }
        self.v.pane = match left.pane {
            1 => Pane::Queue,
            2 => Pane::Lyrics,
            3 => Pane::Details,
            4 => Pane::Studio,
            _ => Pane::None,
        };
        for kind in floats::Kind::ALL {
            if left.floats & 1 << kind as u32 != 0 {
                self.toggle_float(kind);
            }
        }
    }
    /// Writes down where the listener is, a moment after it changes.
    fn note_place(&mut self, ctx: &mut Context) {
        let (page, what) = Left::of(&self.route);
        let v = &self.v;
        let now = Left {
            page: page.into(),
            what: what.into(),
            y: v.scrolls.get(&self.route).copied().unwrap_or(0.),
            recent_tab: v.recent_tab,
            lib_source: v.lib_source,
            settings_tab: v.settings_tab,
            search_filter: v.search_filter,
            queue_tab: v.history_tab,
            clips_source: v.tryouts.source,
            pane: match v.pane {
                Pane::Queue => 1,
                Pane::Lyrics => 2,
                Pane::Details => 3,
                Pane::Studio => 4,
                _ => 0,
            },
            panes: v.panes_at.clone(),
            floats: self.floats.iter().fold(0, |n, f| n | 1 << f.kind as u32),
        };
        if now != self.extra.left {
            self.extra.left = now;
            self.v.left_at = ctx.time + 1.5;
        }
        if self.v.left_at > 0. {
            if ctx.time >= self.v.left_at {
                self.v.left_at = 0.;
                self.save();
            } else {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
    }
    pub fn history_items(&self) -> Vec<RecentItem> {
        merge_search_history(
            &self.extra.local_recent,
            &self.v.history_searches,
            &self.extra.hidden_recent,
        )
    }
    pub fn refresh_history(&mut self, now: f64, force: bool) {
        if self.v.history_loading || (!force && now - self.v.history_at < 30.) {
            return;
        }
        self.v.history_loading = true;
        self.v.history_at = now;
        self.jobs.history();
    }
    pub fn remember_history(&mut self, item: RecentItem) {
        if item.uri.is_empty() || local_files::is_local_uri(&item.uri) {
            return;
        }
        self.extra.hidden_recent.retain(|u| u != &item.uri);
        let label = history_label(&item);
        self.extra
            .local_recent
            .retain(|x| x.uri != item.uri && label.as_ref().is_none_or(|l| history_label(x).as_ref() != Some(l)));
        self.extra.local_recent.insert(0, item.clone());
        self.extra.local_recent.truncate(80);
        if item.uri.starts_with("spotify:") {
            self.jobs.save_recent_search(item.uri);
        }
        self.save();
    }
    pub fn remove_history_item(&mut self, uri: &str) {
        let label = self
            .v
            .history_searches
            .iter()
            .chain(&self.extra.local_recent)
            .find(|x| x.uri == uri)
            .and_then(history_label);
        let matches = |x: &RecentItem| {
            x.uri == uri
                || label
                    .as_ref()
                    .is_some_and(|l| history_label(x).as_ref() == Some(l))
        };
        let mut removed = Vec::new();
        for x in self
            .v
            .history_searches
            .iter()
            .chain(&self.extra.local_recent)
        {
            if matches(x) && !removed.contains(&x.uri) {
                removed.push(x.uri.clone());
            }
        }
        let before = self.v.history_searches.len() + self.extra.local_recent.len();
        self.v.history_searches.retain(|x| !matches(x));
        self.extra.local_recent.retain(|x| !matches(x));
        let was_search = before != self.v.history_searches.len() + self.extra.local_recent.len();
        for u in &removed {
            if !self.extra.hidden_recent.iter().any(|h| h == u) {
                self.extra.hidden_recent.push(u.clone());
            }
        }
        if removed.is_empty() && !self.extra.hidden_recent.iter().any(|u| u == uri) {
            self.extra.hidden_recent.push(uri.to_string());
        }
        self.trim_hidden();
        self.save();
        if was_search {
            self.jobs.remove_recent_searches(if removed.is_empty() {
                vec![uri.to_string()]
            } else {
                removed
            });
        }
    }
    /// The ones hidden last are the ones that count.
    fn trim_hidden(&mut self) {
        let extra = self.extra.hidden_recent.len().saturating_sub(500);
        self.extra.hidden_recent.drain(..extra);
    }
    pub fn clear_history(&mut self) {
        let mut search_uris: Vec<String> = self
            .v
            .history_searches
            .iter()
            .chain(&self.extra.local_recent)
            .map(|it| it.uri.clone())
            .collect();
        search_uris.sort();
        search_uris.dedup();
        for it in self.history_items() {
            if !self.extra.hidden_recent.iter().any(|u| u == &it.uri) {
                self.extra.hidden_recent.push(it.uri);
            }
        }
        self.trim_hidden();
        self.extra.local_recent.clear();
        self.extra.history.clear();
        self.v.history_searches.clear();
        self.save();
        if !search_uris.is_empty() {
            self.jobs.remove_recent_searches(search_uris);
        }
    }
    pub fn save(&mut self) {
        // Headless playback tests use a muted player and a temporary queue.
        if cfg!(test) {
            return;
        }
        self.note_last(true);
        let a = self.player.snapshot();
        let p = &mut self.prefs;
        if self.v.snapshot_ready {
            p.volume = a.volume;
            if a.context_uri != rustify_core::dj::URI {
                p.shuffle = a.shuffle;
                p.auto_advance = a.auto_advance;
                p.repeat = format!("{:?}", a.repeat).to_lowercase();
            }
        }
        if let Some(t) = a.now_playing.as_ref().filter(|t| t.narration.is_none()) {
            if !self.jobs.user.is_empty() {
                p.last_account = self.jobs.user.clone();
            }
            p.last_track_uri = t.uri.clone();
            p.last_context_uri = if a.context_uri == rustify_core::dj::URI || a.context_uri == "rustify:mix" || a.context_uri.starts_with(heard::URI) {
                t.uri.clone()
            } else {
                a.context_uri.clone()
            };
            p.last_context_label = a.context_label.clone();
            p.last_position_ms = if a.position_ms >= a.duration_ms {
                0
            } else {
                a.position_ms
            };
        }
        // Written apart: the disk can take long, and the window waits for nobody.
        let (p, extra) = (p.clone(), serde_json::to_vec(&self.extra));
        let turn = SAVES.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            let _one = SAVING.lock();
            // A later one says it all.
            if SAVES.load(std::sync::atomic::Ordering::SeqCst) != turn {
                return;
            }
            user_data::save_preferences(&p);
            if let Ok(bytes) = extra {
                let _ = user_data::write_whole(&extras_path(), &bytes);
            }
        });
    }
    pub fn shutdown(&mut self, ctx: &mut Context) {
        // Signing out stops playback but keeps the listening position for the
        // same account, just like closing and reopening the app.
        self.save();
        self.connect.close();
        self.player.stop();
        if let Some(p) = self.presence.take() {
            p.clear()
        }
        self.movie.clear(ctx);
        self.art.clear(ctx);
        self.extra.history.clear();
        SAVES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _one = SAVING.lock();
        user_data::save_preferences(&self.prefs);
        if let Ok(b) = serde_json::to_vec(&self.extra) {
            let _ = user_data::write_whole(&extras_path(), &b);
        }
    }
    pub fn reload(&mut self, r: Route) {
        self.request(r, false)
    }
    /// `kept`: as it was the last time will do until it comes.
    fn request(&mut self, r: Route, kept: bool) {
        if r == Route::Settings {
            self.jobs.cache(false);
            if self.extra.output.is_some() && self.v.outputs.is_none() {
                self.jobs.outputs();
            }
            self.reload(Route::Profile);
            return;
        }
        self.serial += 1;
        self.errors.remove(&r);
        self.loading.insert(r.clone(), self.serial);
        self.jobs.load(r, self.serial, kept.then_some(self.v.revision))
    }
    /// The next of what waited for the app to be open and still. Two seconds is the most that
    /// something slow may hold it.
    fn waiting_tick(&mut self, ctx: &mut Context) {
        if self.v.waiting.is_empty() {
            return;
        }
        if self.v.waited == 0. {
            self.v.waited = ctx.time;
        }
        let since = ctx.time - self.v.waited;
        if ctx.touch_moving() || since < if self.loading.is_empty() { 0.3 } else { 2. } {
            return ctx.request_repaint_after(Duration::from_millis(300));
        }
        self.v.waited = ctx.time;
        if let Some(r) = self.v.waiting.pop() {
            self.ensure(&r);
        }
        ctx.request_repaint_after(Duration::from_millis(300));
    }
    /// What didn't load because there was no internet loads by itself when there is.
    fn retry_tick(&mut self, ctx: &mut Context) {
        let waits = |r: &Route| *r == self.route || Some(r) == self.v.restore.as_ref() || matches!(r, Route::Home(_) | Route::Library(_) | Route::Profile) || r.uri() == LIKED;
        let again: Vec<Route> = self.errors.iter().filter(|(r, e)| passing(e) && waits(r)).map(|(r, _)| r.clone()).collect();
        let (at, turn) = &mut self.v.retry;
        if again.is_empty() {
            // Not while one is on its way: it may fail too.
            if self.loading.is_empty() {
                *turn = 0;
            }
            *at = 0.;
            return;
        }
        if *at == 0. {
            *at = ctx.time + [4., 8., 15., 30., 60.][(*turn).min(4)];
            *turn += 1;
        }
        if ctx.time < *at {
            ctx.request_repaint_after(Duration::from_secs_f64((*at - ctx.time).clamp(0.05, 60.)));
            return;
        }
        *at = 0.;
        for r in again {
            self.reload(r);
        }
        self.youtube_who();
    }
    pub fn ensure(&mut self, r: &Route) {
        if *r != Route::Settings
            && !self.pages.contains_key(r)
            && !self.loading.contains_key(r)
            && !self.errors.contains_key(r)
        {
            self.request(r.clone(), true)
        }
    }
    pub fn go(&mut self, r: Route) {
        if r.uri() == rustify_core::dj::URI {
            self.open_dj();
            return;
        }
        if r != self.route {
            self.v.past.push(self.route.clone());
            self.v.forward.clear();
            self.switch(r)
        } else {
            // "Mi mezcla" is part of the library: asking for the library goes back to it.
            self.v.show_mix = false;
            self.v.expanded = false
        }
    }
    pub fn switch(&mut self, r: Route) {
        self.v.loading_done = None;
        self.v.menu = None;
        self.v.pop = None;
        self.v.forget = false;
        self.v.show_mix = false;
        self.v.search_history_open = false;
        self.v.editing = false;
        self.v.expanded = false;
        self.v.video = 0;
        self.v.search_at = None;
        self.v.filter = 0;
        self.v.query = if let Route::Search(q) = &r {
            q.clone()
        } else {
            String::new()
        };
        let old_route = self.route.clone();
        let old_page = self.pages.get(&old_route).cloned();
        let keep_home_nav = matches!(r, Route::Home(_)) && matches!(old_route, Route::Home(_));
        let leave_home = matches!(old_route, Route::Home(_)) && !matches!(r, Route::Home(_));
        if !keep_home_nav {
            self.v.home_prev = None;
            self.v.home_pending = false;
            self.v.home_fade_only = false;
        }
        let transition = self.v.next_transition.take().unwrap_or(Transition::Reveal);
        self.v.transition = transition;
        self.v.transition_at = -1.;
        self.v.loading_since = None;
        self.v.loading_out_from = 0.;
        self.v.page_in_at = 0.;
        self.v.hero_current = None;
        self.v.rendering_old = false;
        if !keep_home_nav
            && matches!(
                transition,
                Transition::Slide(_) | Transition::SlideX(_) | Transition::Morph
            )
        {
            self.v.prev_route = Some(old_route.clone());
            self.v.prev_page = old_page;
        } else {
            self.v.prev_route = None;
            self.v.prev_page = None;
        }
        if !matches!(transition, Transition::Morph) {
            self.v.cover_morph = None;
            self.v.morph_back = None;
        }
        if matches!(transition, Transition::Reveal) {
            self.v.entered = -1.;
        }
        if let Some(index) = sidebar_index(&r) {
            self.v.side_index = index;
        }
        if r == Route::Settings {
            self.jobs.cache(false)
        }
        self.ensure(&r);
        self.route = r;
        // Refresh Home in the background while the user is on another page,
        // so returning to it never swaps the visible feed in place.
        if leave_home
            && self.pages.contains_key(&old_route)
            && !self.loading.contains_key(&old_route)
            && !self.errors.contains_key(&old_route)
        {
            self.reload(old_route);
        }
    }
    /// Switching from the sidebar moves the page vertically in the direction
    /// of the sidebar item (`1.0` from below, `-1.0` from above).
    pub fn navigate_side(&mut self, r: Route, index: usize) {
        if r == self.route {
            self.v.next_transition = None;
            self.go(r);
            return;
        }
        let same_home = matches!((&self.route, &r), (Route::Home(_), Route::Home(_)));
        if same_home {
            self.v.home_prev = None;
            self.v.home_pending = false;
            self.v.home_fade_only = false;
        }
        let old = self.v.side_index;
        let dir = if index > old {
            1.
        } else if index < old {
            -1.
        } else {
            1.
        };
        self.v.side_index = index;
        self.v.next_transition = Some(if same_home {
            Transition::None
        } else {
            Transition::Slide(dir)
        });
        self.go(r);
    }
    fn reverse_morph_for(&self, target: &Route, old: &Route) -> Option<CoverMorph> {
        let b = self
            .v
            .morph_back
            .as_ref()
            .filter(|b| b.dest == *old && b.origin == *target)?
            .clone();
        let from = self
            .v
            .hero_current
            .as_ref()
            .filter(|(r, _)| *r == *old)
            .map(|(_, r)| *r)
            .or(b.hero)?;
        Some(CoverMorph {
            art: b.art,
            round: b.round,
            fallback: b.fallback,
            from,
            to: b.card,
            dest_route: target.clone(),
            at: -1.,
            reverse: true,
        })
    }
    fn forward_morph_for(&self, target: &Route, old: &Route) -> Option<CoverMorph> {
        let b = self
            .v
            .morph_back
            .as_ref()
            .filter(|b| b.origin == *old && b.dest == *target)?
            .clone();
        Some(CoverMorph {
            art: b.art,
            round: b.round,
            fallback: b.fallback,
            from: b.card,
            to: Rect::default(),
            dest_route: target.clone(),
            at: -1.,
            reverse: false,
        })
    }
    pub fn history_back(&mut self) {
        let Some(r) = self.v.past.pop() else {
            return;
        };
        self.v.forward.push(self.route.clone());
        let old = self.v.side_index;
        let target = sidebar_index(&r);
        if let Some(index) = target {
            self.v.side_index = index;
        }
        let dir = match target {
            Some(index) if index < old => -1.,
            Some(index) if index > old => 1.,
            _ => -1.,
        };
        let same_home = matches!((&self.route, &r), (Route::Home(_), Route::Home(_)));
        let reverse = self
            .reverse_morph_for(&r, &self.route)
            .filter(|_| !same_home);
        self.v.next_transition = Some(if same_home {
            Transition::None
        } else if let Some(m) = reverse {
            self.v.cover_morph = Some(m);
            Transition::Morph
        } else {
            Transition::Slide(dir)
        });
        self.switch(r);
    }
    pub fn history_forward(&mut self) {
        let Some(r) = self.v.forward.pop() else {
            return;
        };
        self.v.past.push(self.route.clone());
        let old = self.v.side_index;
        let target = sidebar_index(&r);
        if let Some(index) = target {
            self.v.side_index = index;
        }
        let dir = match target {
            Some(index) if index < old => -1.,
            Some(index) if index > old => 1.,
            _ => 1.,
        };
        let same_home = matches!((&self.route, &r), (Route::Home(_), Route::Home(_)));
        let forward = self
            .forward_morph_for(&r, &self.route)
            .filter(|_| !same_home);
        self.v.next_transition = Some(if same_home {
            Transition::None
        } else if let Some(m) = forward {
            self.v.cover_morph = Some(m);
            Transition::Morph
        } else {
            Transition::Slide(dir)
        });
        self.switch(r);
    }
    pub fn open(&mut self, ctx: &mut Context, u: &str) {
        if let Some(r) = Route::link(u) {
            self.go(r)
        } else if u == LOCAL {
            self.go(Route::Files)
        } else {
            ctx.toast(
                Some(Icon::Info),
                tr("This link isn’t available in the catalog"),
            )
        }
    }
    pub fn library(&self) -> &[LibraryItem] {
        match self.pages.get(&Route::library()).map(AsRef::as_ref) {
            Some(Page::Library(l)) => &l.items,
            _ => &[],
        }
    }
    pub fn saved(&self, u: &str) -> bool {
        if let Some(value) = self.v.membership.get(u) {
            return *value;
        }
        if youtube::is_track(u) {
            self.likes.contains(u)
        } else {
            self.pages.iter().any(|(r, p)| {
                matches!(r, Route::Library(_))
                    && matches!(p.as_ref(),Page::Library(l) if l.items.iter().any(|i|i.uri==u))
            })
        }
    }
    pub fn artist_blocked(&self, uri: &str) -> bool {
        self.extra.blocked_artists.iter().any(|u| u == uri)
    }
    pub fn track_blocked(&self, track: &Track) -> bool {
        track.artists.iter().any(|a| self.artist_blocked(&a.uri))
    }
    pub fn remote_target(&self) -> Option<&str> {
        (!self.v.connect_remote.is_empty()).then_some(self.v.connect_remote.as_str())
    }
    fn active_remote_id(&self, local: &PlayerState) -> Option<String> {
        if self.extra.no_connect || !self.v.connect.enabled || !self.v.connect.connected {
            return None;
        }
        let cluster = self.v.connect.cluster.as_ref()?;
        if !cluster.active_is_remote(&self.extra.connect_id) {
            return None;
        }
        if self.v.connect_deaf.as_ref().is_some_and(|(id, at)| *id == cluster.active_device_id && *at == cluster.changed_timestamp_ms) {
            return None;
        }
        if local.is_playing() || local.audio_loading {
            return None;
        }
        cluster.active().map(|_| cluster.active_device_id.clone())
    }
    pub fn pause_active(&mut self) {
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect.set_paused(&id, true);
        } else {
            self.player.send(PlayerCommand::SetPaused(true));
        }
    }
    /// Whatever it was doing, it plays.
    pub fn go_on(&mut self) {
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect.set_paused(&id, false);
        } else {
            self.player.set_paused(false);
        }
    }
    pub fn seek_active(&mut self, ms: u64) {
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect.seek(&id, ms);
        } else {
            self.player.seek_ms(ms);
        }
    }
    pub fn set_volume_active(&mut self, volume: f32) {
        if let Some(id) = self.remote_target().map(str::to_owned) {
            let locked = self
                .v
                .connect
                .cluster
                .as_ref()
                .and_then(|c| c.active())
                .is_some_and(|d| d.id == id && d.disable_volume);
            if !locked {
                self.connect.set_volume(&id, volume);
            }
        } else {
            self.player.set_volume(volume);
        }
    }
    pub fn toggle_shuffle_active(&mut self) {
        // The second press: shuffle with suggestions. The third turns it off.
        self.set_mix(match (self.audio.shuffle, self.audio.magic) {
            (false, _) => 1,
            (true, false) if self.remote_target().is_none() || self.remote_ours() => 2,
            _ => 0,
        });
    }
    /// What sounds elsewhere sounds in another RustifYT.
    fn remote_ours(&self) -> bool {
        self.v.connect.cluster.as_ref().and_then(|c| c.active()).is_some_and(|d| d.ours())
    }
    /// 0 in order, 1 shuffled, 2 shuffled with suggestions: where it sounds, and here for later.
    pub fn set_mix(&mut self, how: u8) {
        if let Some(id) = self.remote_target().map(str::to_owned) {
            if self.remote_ours() {
                self.connect.set_mix(&id, how);
            } else {
                self.connect.set_shuffle(&id, how > 0);
            }
        }
        self.set_magic(how == 2);
        self.player.set_shuffle(how > 0);
    }
    pub fn set_repeat_active(&mut self, mode: RepeatMode) {
        if let Some(id) = self.remote_target().map(str::to_owned) {
            self.connect
                .set_repeat(&id, mode == RepeatMode::Track, mode == RepeatMode::Context);
        } else {
            self.player.set_repeat(mode);
        }
    }
    pub fn cycle_repeat_active(&mut self) {
        let mode = match self.audio.repeat {
            RepeatMode::Off => RepeatMode::Context,
            RepeatMode::Context => RepeatMode::Track,
            RepeatMode::Track => RepeatMode::Off,
        };
        self.set_repeat_active(mode);
    }
    pub fn queue_track_active(&mut self, track: &Track, next: bool) {
        // Another Connect device can only play Spotify's songs, unless it's one of ours.
        let ours = self.v.connect.cluster.as_ref().and_then(|c| c.active()).is_some_and(|d| d.ours());
        let remote = self.remote_target().filter(|_| ours || !youtube::is_youtube(&track.uri));
        if let Some(id) = remote.map(str::to_owned) {
            if ours {
                self.connect.queue_whole(&id, track, next);
            } else {
                self.connect.queue(&id, &track.uri, next);
            }
        } else if next {
            self.player.play_next(track.clone());
        } else {
            self.player.add_to_queue(track.clone());
        }
    }
    pub fn connect_transfer(&mut self, ctx: &mut Context, from: &str, to: &str, paused: bool) {
        if !self.v.connect.connected {
            ctx.toast(Some(Icon::Warning), tr("Spotify Connect is offline."));
            return;
        }
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        self.v.connect_pending = Some((to.into(), ctx.time));
        // Between two of ours it goes whole, with the songs of YouTube and the queue as it is.
        let me = self.extra.connect_id.clone();
        let ours = |id: &str| self.v.connect.cluster.as_ref().and_then(|c| c.device(id)).is_some_and(|d| d.ours());
        let done = if from == me && ours(to) {
            connect::Handoff::of(&self.local, paused).is_some_and(|h| self.connect.hand(to, &h))
        } else if to == me && ours(from) {
            self.connect.ask(from, &me);
            true
        } else {
            false
        };
        if !done {
            self.connect.transfer(from, to, paused);
        }
        ctx.request_repaint();
    }
    fn build_remote_state(
        &self,
        cluster: &connect::ClusterView,
        local: &PlayerState,
        now: u64,
    ) -> PlayerState {
        let remote = &cluster.player;
        let device = cluster.active();
        let cache = &self.v.remote_tracks;
        let track_for = |rt: &connect::RemoteTrackView, duration_ms: u64| {
            cache
                .get(&rt.uri)
                .cloned()
                .unwrap_or_else(|| remote_track_fallback(rt, duration_ms))
        };
        let duration = if remote.duration_ms > 0 {
            remote.duration_ms as u64
        } else {
            track_for(&remote.track, 0).duration_ms
        };
        let mut now_playing = if remote.track.uri.is_empty() {
            None
        } else {
            Some(track_for(&remote.track, duration))
        };
        if let Some(t) = now_playing.as_mut() {
            if t.duration_ms == 0 {
                t.duration_ms = duration;
            }
        }
        let upcoming: Vec<rustify_player::UpcomingItem> = remote
            .next
            .iter()
            .take(64)
            .enumerate()
            .map(|(i, rt)| {
                let track = track_for(rt, 0);
                let source = match rt.provider.as_str() {
                    "queue" => rustify_player::UpcomingSource::UserQueue(i),
                    "autoplay" => rustify_player::UpcomingSource::Autoplay(i),
                    _ => rustify_player::UpcomingSource::Context(i),
                };
                rustify_player::UpcomingItem { source, track }
            })
            .collect();
        let context_label = remote
            .context_metadata
            .get("context_description")
            .or_else(|| remote.context_metadata.get("context_title"))
            .or_else(|| remote.page_metadata.get("context_description"))
            .cloned()
            .or_else(|| {
                match self
                    .pages
                    .get(&Route::item(&remote.context_uri))
                    .map(AsRef::as_ref)
                {
                    Some(Page::List(p)) => Some(p.title.clone()),
                    Some(Page::Album(a)) => Some(a.title.clone()),
                    Some(Page::Artist(a)) => Some(a.name.clone()),
                    Some(Page::Show(s, _)) => Some(s.show.name.clone()),
                    Some(Page::Track(t)) => Some(t.title.clone()),
                    _ => None,
                }
            })
            .or_else(|| {
                device.map(|d| {
                    if d.is_self {
                        tr("This computer").into()
                    } else {
                        tf("Playing on {device}", &[("device", &d.name)])
                    }
                })
            })
            .unwrap_or_else(|| tr("Connect").into());
        let mut volume = device.map(|d| d.volume()).unwrap_or(local.volume);
        if let Some(rv) = &self.v.connect_volume {
            if Some(rv.target.as_str()) == device.map(|d| d.id.as_str()) {
                volume = rv.value;
            }
        }
        let mut state = PlayerState::default();
        state.now_playing = now_playing;
        state.context_uri = remote.context_uri.clone();
        state.context_label = context_label;
        state.context_len = remote.index_track as usize + 1 + upcoming.len();
        state.context_revision = cluster.changed_timestamp_ms.max(0) as u64;
        state.context_index = remote.index_track as usize;
        state.shuffle = remote.shuffle;
        state.magic = remote.magic;
        state.suggested = Arc::default();
        state.repeat = if remote.repeat_track {
            RepeatMode::Track
        } else if remote.repeat_context {
            RepeatMode::Context
        } else {
            RepeatMode::Off
        };
        state.auto_advance = local.auto_advance;
        state.audio_loading = remote.is_buffering;
        state.playing = remote.is_active_playing() && state.now_playing.is_some();
        state.paused = remote.is_paused;
        state.position_ms = remote.position_at(now);
        state.duration_ms = duration;
        state.volume = volume.clamp(0., 1.);
        state.error_serial = local.error_serial;
        state.format_label.clear();
        state.upcoming = Arc::new(upcoming);
        state
    }
    fn sync_connect(&mut self, ctx: &mut Context) {
        if let Some(snapshot) = self.connect.changed() {
            let error_changed = snapshot.error_seq != self.v.connect.error_seq;
            let error = snapshot.error.clone();
            self.v.connect = snapshot;
            if error_changed {
                if let Some(message) = error {
                    // Nothing sounds there and it doesn't answer, as a phone with the app closed:
                    // what's pressed here is for here.
                    self.v.connect_deaf = self.v.connect.cluster.as_ref().filter(|c| !c.player.is_active_playing()).map(|c| (c.active_device_id.clone(), c.changed_timestamp_ms));
                    ctx.toast(Some(Icon::Warning), connect_toast(&message));
                }
            }
        }
        let mut send_volume = None;
        if let Some(rv) = self.v.connect_volume.as_mut() {
            if ctx.time - rv.changed_at > 1.2 {
                self.v.connect_volume = None;
            } else if ctx.time - rv.sent_at >= 0.06 {
                rv.sent_at = ctx.time;
                send_volume = Some((rv.target.clone(), rv.value));
            }
        }
        if let Some((target, value)) = send_volume {
            let locked = self
                .v
                .connect
                .cluster
                .as_ref()
                .and_then(|c| c.device(&target))
                .is_some_and(|d| d.disable_volume);
            if !locked {
                self.connect.set_volume(&target, value);
            } else {
                self.v.connect_volume = None;
            }
        }
        if let Some((target, at)) = self.v.connect_pending.clone() {
            let active = self
                .v
                .connect
                .cluster
                .as_ref()
                .map(|c| c.active_device_id.as_str())
                .unwrap_or_default();
            if active == target || ctx.time - at > 8. {
                self.v.connect_pending = None;
            }
        }
        if !self.extra.no_connect && self.v.connect.enabled && self.v.connect.connected {
            if let Some(cluster) = self.v.connect.cluster.clone() {
                if cluster.active_is_remote(&self.extra.connect_id) {
                    let uris: Vec<String> = std::iter::once(&cluster.player.track)
                        .chain(cluster.player.next.iter())
                        .take(24)
                        .map(|rt| rt.uri.clone())
                        .filter(|u| {
                            (u.starts_with("spotify:track:") || u.starts_with("spotify:episode:"))
                                && !self.v.remote_tracks.contains_key(u)
                                && !self.v.connect_fetching.contains(u)
                                && !self.v.connect_skipped.contains(u)
                        })
                        .collect();
                    if !uris.is_empty() && ctx.time - self.v.connect_fetch_at >= 0.8 {
                        self.v.connect_fetch_at = ctx.time;
                        for uri in &uris {
                            self.v.connect_fetching.insert(uri.clone());
                        }
                        self.jobs.connect_tracks(uris);
                    }
                }
            }
        }
    }
    pub fn check_saved(&mut self, u: &str) {
        // YouTube's library is loaded whole: it already says what's saved.
        if youtube::is_youtube(u) || self.v.membership.contains_key(u) || self.pending.is_some() {
            return;
        }
        self.v.membership.insert(u.into(), self.saved(u));
        let j = self.jobs.clone();
        let rev = self.v.revision;
        let u = u.to_string();
        tokio::spawn(async move {
            // Spotify says no to every playlist when it's asked so: they're in a list of their own.
            let saved = if u.starts_with("spotify:playlist:") {
                actions::follows_playlist(&j.api, &j.user, &u).await.ok()
            } else {
                actions::are_in_library(&j.api, std::slice::from_ref(&u)).await.ok().and_then(|d| Some(d.first()?.1))
            };
            if let Some(saved) = saved {
                j.send(Event::Saved(u, rev, saved))
            }
        });
    }
    pub fn scan(&mut self) {
        if !self.v.scanning {
            self.v.scanning = true;
            self.jobs.scan(self.prefs.local_folders.clone())
        }
    }
    pub fn add_folder(&mut self, path: String) {
        if self.v.scanning {
            self.v.rescan = true
        }
        if !self
            .prefs
            .local_folders
            .iter()
            .any(|x| x.eq_ignore_ascii_case(&path))
        {
            self.prefs.local_folders.push(path);
            self.save()
        }
        self.scan()
    }
    /// Plays a file dropped on the window; the others that come with it go after it.
    pub fn song_dropped(&mut self, ctx: &mut Context, p: &std::path::Path) {
        let Some(t) = local_files::add_file(p) else {
            ctx.toast(Some(Icon::Warning), tr("Ese archivo no es una canción que se pueda oír"));
            return;
        };
        if ctx.time - self.v.dropped_at < 2. && self.v.dropped_at > 0. {
            self.player.add_to_queue(t);
        } else {
            self.single(&t);
        }
        self.v.dropped_at = ctx.time;
        self.reload(Route::Files);
    }
    pub fn sync_discord(&mut self) {
        // While its line is dragged, it isn't told each place it goes by.
        if !self.extra.discord || self.v.seek.is_some() {
            return;
        }
        let Some(p) = &self.presence else { return };
        let a = &self.audio;
        // At another speed it takes another time.
        let speed = if self.remote_target().is_some() { 1. } else { self.tune_now().speed.max(0.1) as f64 };
        let real = |ms: u64| (ms as f64 / speed) as u64;
        if let Some(t) = a.now_playing.as_ref().filter(|_| a.playing || a.paused) {
            let stamp = if a.paused {
                a.position_ms as i64
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64
                    - real(a.position_ms) as i64
            };
            if self.v.last_presence.as_ref().is_some_and(|(u, paused, s)| {
                *u == t.uri && *paused == a.paused && (s - stamp).abs() < 1100
            }) {
                return;
            }
            self.v.last_presence = Some((t.uri.clone(), a.paused, stamp));
            let duration = if a.duration_ms > 0 {
                a.duration_ms
            } else {
                t.duration_ms
            };
            let activity =
                discord::DiscordActivity::for_track(t, real(a.position_ms), real(duration), a.paused).paused_as(tr("En pausa"));
            if a.paused {
                p.set_paused(activity)
            } else {
                p.set(activity)
            }
        } else if self.v.last_presence.take().is_some() {
            p.clear()
        }
    }
    pub fn sync_tray(&mut self) {
        let a = &self.audio;
        let tip = match a.now_playing.as_ref().filter(|_| a.playing || a.paused) {
            Some(t) => {
                let artists = t.artist_names.trim();
                if artists.is_empty() {
                    format!("RustifYT — {}", t.title)
                } else {
                    format!("RustifYT — {} — {}", t.title, artists)
                }
            }
            None => "RustifYT".into(),
        };
        tray::status(&tip, a.is_playing());
    }
    pub fn start(&mut self, label: &str, uri: &str, ts: &[Track], idx: usize) {
        if ts.is_empty() {
            return;
        }
        let tracks: Vec<Track> = if self.extra.blocked_artists.is_empty() {
            ts.to_vec()
        } else {
            ts.iter()
                .filter(|t| !self.track_blocked(t))
                .cloned()
                .collect()
        };
        self.dj.cancel();
        self.v.started = true;
        self.v.pending_play = None;
        self.v.restore = None;
        if tracks.is_empty() {
            return;
        }
        // By place, not by name: a list may have the same song twice.
        let start = ts.iter().take(idx).filter(|t| !self.track_blocked(t)).count().min(tracks.len() - 1);
        let mix = std::mem::take(&mut self.v.mix_next) || self.audio.shuffle;
        if self.beam(label, uri, &tracks, start, mix) {
            return;
        }
        self.player
            .play_context(label.into(), uri.into(), tracks, start)
    }
    pub fn single(&mut self, t: &Track) {
        if self.track_blocked(t) {
            return;
        }
        self.dj.cancel();
        self.v.started = true;
        self.v.pending_play = None;
        self.v.restore = None;
        if self.beam(&t.title, &t.uri, std::slice::from_ref(t), 0, false) {
            return;
        }
        self.player.play_track(t.clone())
    }
    /// While another device sounds, what's picked here sounds there, as with Spotify: this one
    /// is its remote. Between two RustifYT the songs of YouTube go too. `false`: it plays here.
    fn beam(&mut self, label: &str, uri: &str, ts: &[Track], start: usize, shuffle: bool) -> bool {
        let Some(to) = self.remote_target().map(str::to_owned) else { return false };
        let ours = self.v.connect.cluster.as_ref().and_then(|c| c.active()).is_some_and(|d| d.ours());
        if !ours && ts.get(start).is_none_or(|t| !t.uri.starts_with("spotify:")) {
            return false;
        }
        connect::Handoff::list(label, uri, ts, start, shuffle).is_some_and(|h| self.connect.hand(&to, &h))
    }
    pub fn play_route(&mut self, ctx: &mut Context, r: Route) {
        if r.uri() == rustify_core::dj::URI {
            self.open_dj();
            self.dj_pick(ctx);
            return;
        }
        self.dj.cancel();
        if self.audio.is_context_active(r.uri()) && self.audio.error.is_none() {
            self.toggle();
            return;
        }
        self.v.restore = None;
        self.v.pending_play = Some(r.clone());
        if self.errors.contains_key(&r) {
            self.reload(r.clone())
        } else {
            self.ensure(&r)
        }
        self.resolve(ctx)
    }
    pub fn toggle(&mut self) {
        if let Some(id) = self.remote_target().map(str::to_owned) {
            let pause = self.audio.is_playing();
            self.connect.set_paused(&id, pause);
            return;
        }
        if self.audio.now_playing.is_some() {
            self.player.toggle_pause()
        } else if let Some(p) = self.pages.get(&Route::item(LIKED)).cloned() {
            if let Page::List(l) = p.as_ref() {
                let ts = self.playlist_tracks_ordered(l);
                self.start(&l.title, &l.uri, &ts, 0)
            } else if let Some((l, u, ts)) = p.playback() {
                self.start(l, u, ts, 0)
            }
        }
    }
    fn resolve(&mut self, ctx: &mut Context) {
        if self.v.restore.is_some() && self.player.snapshot().now_playing.is_some() {
            self.v.restore = None;
        }
        let restore = self.v.restore.is_some() && !self.v.started;
        let Some(r) = self
            .v
            .pending_play
            .clone()
            .or_else(|| self.v.restore.clone())
        else {
            return;
        };
        if self.loading.contains_key(&r) {
            return;
        }
        // With no internet yet, what was being heard comes back when there is.
        if restore && self.v.pending_play.is_none() && self.v.last.is_none() && self.errors.get(&r).is_some_and(|e| passing(e)) {
            return;
        }
        self.v.pending_play = None;
        self.v.restore = None;
        let p = self.pages.get(&r).cloned();
        let data = match p.as_deref() {
            Some(Page::List(l)) => Some((
                l.title.clone(),
                l.uri.clone(),
                self.playlist_tracks_ordered(l),
            )),
            Some(Page::Episode(e)) => {
                let t = e.as_track();
                Some((t.title.clone(), t.uri.clone(), vec![t]))
            }
            Some(other) => other
                .playback()
                .map(|(l, u, ts)| (l.to_string(), u.to_string(), ts.to_vec())),
            None => None,
        };
        let last = self.v.last.take();
        if let Some(last) = last.filter(|_| restore) {
            let volume = self.prefs.volume;
            self.player.send(match data.filter(|d| !d.2.is_empty()) {
                Some((label, uri, mut tracks)) => {
                    let index = last.within(&mut tracks);
                    let position_ms = last.at.min(tracks[index].duration_ms);
                    PlayerCommand::Restore { label, uri, tracks, index, position_ms, volume }
                }
                None => last.alone(volume),
            });
        } else if restore {
            if let Some((_, _, ts)) = data.as_ref() {
                if let Some(idx) = ts.iter().position(|t| t.uri == self.prefs.last_track_uri) {
                    let position_ms = self.prefs.last_position_ms.min(ts[idx].duration_ms);
                    let (label, uri, ts) = data.expect("checked above");
                    self.player.send(PlayerCommand::Restore {
                        label,
                        uri,
                        tracks: ts,
                        index: idx,
                        position_ms,
                        volume: self.prefs.volume,
                    });
                    return;
                }
            }
            if let Some(other) = Route::link(&self.prefs.last_track_uri).filter(|k| *k != r) {
                self.ensure(&other);
                self.v.restore = Some(other)
            }
        } else if let Some((l, u, ts)) = data.filter(|x| !x.2.is_empty()) {
            self.start(&l, &u, &ts, 0)
        } else {
            ctx.toast(
                Some(Icon::Info),
                self.errors
                    .get(&r)
                    .copied()
                    .unwrap_or(tr("No audio available for this item")),
            )
        }
    }
    pub fn tick(&mut self, ctx: &mut Context) {
        #[cfg(target_os = "android")]
        self.droid_tick(ctx);
        self.poll_global_search(ctx);
        #[cfg(windows)]
        setup::handoff(ctx, &mut self.setup_child);
        if self.v.loading_since.is_none() && self.loading.contains_key(&self.route) {
            self.v.loading_since = Some(ctx.time);
        }
        self.sync_connect(ctx);
        let local = self.player.snapshot();
        self.local = local.clone();
        let remote_id = self.active_remote_id(local.as_ref());
        self.v.connect_remote = remote_id.unwrap_or_default();
        let display = if !self.v.connect_remote.is_empty() {
            if let Some(cluster) = self.v.connect.cluster.as_ref() {
                Arc::new(self.build_remote_state(cluster, local.as_ref(), now_ms()))
            } else {
                local.clone()
            }
        } else {
            local.clone()
        };
        self.track_transition(ctx, &display);
        self.audio = display;
        self.note_quality();
        self.note_last(false);
        self.magic_tick();
        self.hearts_tick(ctx);
        self.note_place(ctx);
        self.heard_tick();
        self.lyrics_ahead();
        self.prefer_sound();
        self.copies_tick(ctx);
        words::rest();
        self.dj_tick(ctx);
        self.sleep_poll(Some(ctx));
        self.retry_tick(ctx);
        self.waiting_tick(ctx);
        self.live_tick(ctx);
        self.moments_tick();
        self.peaks_tick();
        self.my_star_tick(ctx);
        self.sights_tick(ctx);
        self.warm_page(ctx);
        self.downloads_tick(ctx);
        self.facts_tick();
        self.hotkeys_tick(ctx);
        self.studio_tick(ctx);
        ctx.quality = if self.eco() || self.v.effort.short {
            Quality::Low
        } else {
            Quality::Reduced
        };
        ctx.theme.reduce_motion = self.extra.reduce;
        for _ in 0..10 {
            let Ok(evt) = self.rx.try_recv() else { break };
            match evt {
                Event::Outputs(list) => self.v.outputs = Some(list),
                Event::Account(plan, market) => {
                    let (had, has) = (copies::premium(&self.v.plan), copies::premium(&plan));
                    if !plan.is_empty() && self.extra.spotify_premium != has {
                        self.extra.spotify_premium = has;
                        rustify_core::cache::set_best(has);
                        rustify_core::spclient::forget_formats();
                        self.save();
                    }
                    if !self.v.plan.is_empty() && had != has {
                        // What was seen of its sound was the other plan's.
                        self.v.spotify_kbps = None;
                        if has {
                            ctx.toast(Some(Icon::Check), tr("Tu cuenta de Spotify ya es Premium"));
                        } else {
                            self.jobs.dj_access();
                        }
                    }
                    self.v.plan = plan;
                    self.v.market = market;
                    if self.dj_access != Some(true) && !self.jobs.guest && !cfg!(test) {
                        self.jobs.dj_access()
                    }
                }
                Event::DjAccess(value) => {
                    if let Some(allowed) = value {
                        self.set_dj_access(allowed);
                    }
                }
                Event::Saved(u, rev, value) => {
                    if rev == self.v.revision {
                        self.v.membership.insert(u, value);
                    }
                }
                Event::SearchMore(r, group, offset, result) => {
                    let key = (r, group);
                    self.v.search_loading.remove(&key);
                    match result {
                        Ok(more) => {
                            // Skip a reply for a page that was loaded again since.
                            if let Some(page) = self.pages.get_mut(&key.0).filter(|p| {
                                matches!(p.as_ref(), Page::Search(s, _)
                                    if s.next.get(&group) == Some(&offset))
                            }) {
                                if let Page::Search(s, _) = Arc::make_mut(page) {
                                    s.extend(group, more)
                                }
                            }
                        }
                        Err(e) => {
                            self.v.search_errors.insert(key, e);
                        }
                    }
                    ctx.request_repaint();
                }
                Event::Page(r, id, result) => {
                    if self.loading.get(&r) != Some(&id) {
                        continue;
                    }
                    self.loading.remove(&r);
                    match result {
                        Ok(p) => {
                            let p = match p.as_ref() {
                                Page::Home(h) if r == Route::home() => match self.spotify_home(h) {
                                    Some(merged) => merged,
                                    None => {
                                        self.v.loading_since = None;
                                        continue;
                                    }
                                },
                                _ => p,
                            };
                            if r == self.route
                                && r != Route::home()
                                && self.pages.contains_key(&r)
                                && matches!(r, Route::Home(_))
                            {
                                self.v.loading_since = None;
                                continue;
                            }
                            if matches!(
                                p.as_ref(),
                                Page::Artist(_)
                                    | Page::Album(_)
                                    | Page::Show(..)
                                    | Page::Episode(_)
                            ) {
                                self.check_saved(r.uri())
                            }
                            if let Page::List(l) = p.as_ref() {
                                if l.owner != "You" && l.uri != LIKED {
                                    self.check_saved(&l.uri)
                                }
                            }
                            if let Page::Profile(user) = p.as_ref() {
                                self.art.preload_avatar(&self.jobs, &user.avatar, ctx.time);
                                if self.jobs.user != user.username && !user.username.is_empty() {
                                    self.jobs.user = user.username.clone();
                                    self.reload(Route::library())
                                }
                            }
                            if r.uri() == LIKED {
                                if let Page::List(l) = p.as_ref() {
                                    self.likes = l
                                        .tracks
                                        .iter()
                                        .map(|t| t.uri.clone())
                                        .chain(youtube::liked())
                                        .collect()
                                }
                            }
                            if self.pages.len() > 64 {
                                // Lyrics come back from the disk at once; the rest from the network.
                                let near: Vec<&str> = self.audio.now_playing.iter().chain(self.audio.upcoming.iter().take(3).map(|u| &u.track)).map(|t| t.uri.as_str()).collect();
                                self.pages.retain(|k, _| !matches!(k, Route::Lyrics(u) if !near.contains(&u.as_str())));
                            }
                            if self.pages.len() > 64 {
                                self.pages.retain(|k, _| {
                                    *k == self.route
                                        || *k == Route::Profile
                                        || matches!(k, Route::Home(_) | Route::Library(_))
                                        || k.uri() == LIKED
                                        || (matches!(k, Route::Search(_))
                                            && (self.v.past.contains(k)
                                                || self.v.forward.contains(k)))
                                        || Some(k) == self.v.restore.as_ref()
                                        || Some(k) == self.v.pending_play.as_ref()
                                });
                            }
                            if self.v.edit_when_ready.as_deref() == Some(r.uri()) && self.route == r
                            {
                                if let Page::List(l) = p.as_ref() {
                                    if l.owner == "You" {
                                        self.popup(
                                            ctx,
                                            menus::Menu::Edit {
                                                uri: l.uri.clone(),
                                                name: l.title.clone(),
                                                desc: l.description.clone(),
                                                photo: None,
                                                folder: false,
                                            },
                                        );
                                    }
                                }
                                self.v.edit_when_ready = None;
                            }
                            if r == self.route {
                                if !self.pages.contains_key(&r) {
                                    let out = self.v.loading_since.map_or(0., |t| {
                                        let v =
                                            ((ctx.time - t) / SPINNER_FADE).clamp(0., 1.) as f32;
                                        1. - (1. - v).powi(3)
                                    });
                                    self.v.entered = ctx.time;
                                    self.v.page_in_at = ctx.time;
                                    self.v.loading_done = Some(ctx.time);
                                    self.v.loading_out_from = out;
                                }
                                self.v.loading_since = None;
                            }
                            // On a phone each one comes when it's opened.
                            let facets = if let (Page::Home(h), false) = (p.as_ref(), self.fingers()) {
                                h.chips
                                    .iter()
                                    .filter(|c| !c.id.is_empty())
                                    .map(|c| Route::Home(c.id.clone()))
                                    .collect::<Vec<_>>()
                            } else {
                                Vec::new()
                            };
                            downloads::follow(&p);
                            let library = matches!(r, Route::Library(_) | Route::Mixes);
                            self.pages.insert(r, p);
                            if library {
                                self.home_lists();
                            }
                            for facet in facets {
                                if facet != self.route
                                    && !self.pages.contains_key(&facet)
                                    && !self.loading.contains_key(&facet)
                                    && !self.errors.contains_key(&facet)
                                {
                                    self.reload(facet);
                                }
                            }
                        }
                        Err(e) => {
                            // On a phone the network comes and goes: what's there is still good.
                            if self.pages.contains_key(&r) && !self.fingers() {
                                ctx.toast(
                                    Some(Icon::Warning),
                                    tr("Couldn’t refresh. Showing the previous result."),
                                )
                            }
                            if r == self.route {
                                let out = self.v.loading_since.map_or(0., |t| {
                                    let v = ((ctx.time - t) / SPINNER_FADE).clamp(0., 1.) as f32;
                                    1. - (1. - v).powi(3)
                                });
                                self.v.loading_since = None;
                                self.v.loading_done = Some(ctx.time);
                                self.v.loading_out_from = out;
                            }
                            self.errors.insert(r, e);
                        }
                    }
                }
                Event::Fresh(r, revision, page) => self.freshen(ctx, r, revision, page),
                Event::Elsewhere(of) => self.nudge(ctx, &of),
                Event::Linked(link) => match link.as_deref().and_then(Route::link) {
                    Some(r) => self.go(r),
                    None => ctx.toast(Some(Icon::Warning), "Ese enlace no lleva a ninguna canción ni playlist"),
                },
                Event::Fits(uri, lists) => {
                    if let Some(menus::Submenu::Pick(pick)) = self.v.submenu.as_mut() {
                        if pick.track.uri == uri {
                            pick.fits = Some(lists.into_iter().collect());
                            ctx.request_repaint();
                        }
                    }
                }
                Event::Art(u, img) => self.picture(ctx, u, img),
                Event::Canvas(u, token, result) => {
                    if self.movie.uri == u
                        && self.movie.token == token
                        && self.movie.meta_task.is_some()
                    {
                        self.movie.meta_task = None;
                        match result {
                            Ok(Some(info)) => self.movie.meta_loaded(info),
                            Ok(None) => self.movie.meta_missing(),
                            Err(()) => self.movie.meta_failed(ctx.time),
                        }
                    }
                }
                Event::Copies(uri) => self.copies_looked(ctx, &uri),
                Event::Words(uri, l) => {
                    let r = Route::Lyrics(uri.clone());
                    let lines = |p: &Page| match p {
                        Page::Lyrics(l) => l.lines.iter().map(|l| l.words.clone()).collect(),
                        _ => Vec::new(),
                    };
                    let new = Page::Lyrics(l);
                    if self.pages.get(&r).is_some_and(|p| lines(p) != lines(&new)) {
                        self.v.said.remove(&uri);
                        self.v.read_as.remove(&uri);
                    }
                    self.errors.remove(&r);
                    self.pages.insert(r, Arc::new(new));
                }
                Event::FilmTimes(u, heard, times) => {
                    if self.movie.uri == u && self.movie.heard == heard {
                        self.movie.timed(times);
                    }
                }
                Event::Movie(u, token, source) => {
                    if self.movie.uri == u && self.movie.token == token && self.movie.task.is_some()
                    {
                        self.movie.task = None;
                        match source {
                            None => self.movie.video_failed(ctx.time),
                            Some(source) => {
                                let at = self.movie.at(self.audio.position_ms);
                                self.movie.video_loaded(reel::Reel::start(source, at, self.eco()));
                            }
                        }
                    }
                }
                Event::History(searches) => {
                    if let Some(s) = searches {
                        self.v.history_searches = s;
                    }
                    self.v.history_loading = false;
                    self.v.history_at = ctx.time;
                }
                Event::Changed(result) => self.finish_change(ctx, result),
                Event::Failed(why) => ctx.toast(Some(Icon::Warning), why),
                Event::MixImport(Ok(entries)) => {
                    let mut seen:HashSet<_>=self.extra.youtube_links.iter().map(|(_,u)|u.clone()).collect();
                    let before=self.extra.youtube_links.len();
                    self.extra.youtube_links.extend(entries.into_iter().filter(|(_,u)|seen.insert(u.clone())));
                    let added=self.extra.youtube_links.len()-before;
                    self.go(Route::library());
                    self.v.show_mix=true;
                    self.save();
                    ctx.toast(Some(Icon::Music),tf("Mi mezcla · {added} nuevas", &[("added", &added.to_string())]));
                }
                Event::MixImport(Err(msg))=>ctx.toast(Some(Icon::Warning),msg),
                Event::Magic(revision, lists) => self.magic_found(revision, lists),
                Event::Tryouts(lists) => self.tryouts_found(lists),
                Event::ForYou(lists) => self.home_for_you(lists),
                Event::Peak => ctx.request_repaint(),
                Event::MixSongs(found) => self.mix_songs(ctx, found),
                Event::Said(uri, said) => {
                    self.v.said.insert(uri, said);
                }
                Event::ReadAs(uri, read) => {
                    self.v.read_as.insert(uri, Some(Arc::new(read)));
                }
                Event::YouTubeHome(list) => {
                    self.youtube_home(list);
                    ctx.request_repaint();
                }
                Event::YouTubeWho(name, photo) => {
                    if self.extra.youtube_me.as_ref() != Some(&(name.clone(), photo.clone())) {
                        self.extra.youtube_me = Some((name, photo));
                        self.save();
                    }
                }
                Event::YouTubeAccount(result) => self.youtube_signed_in(ctx, result),
                Event::YouTubeBack(back) => {
                    self.v.renewing = false;
                    if back {
                        self.youtube_changed();
                        downloads::BACK.notify_waiters();
                    }
                }
                Event::MixExport(Ok(dir))=>css::open_folder(&dir.join("Mix.json")),
                Event::MixExport(Err(e))=>ctx.toast(Some(Icon::Warning),e.to_string()),
                Event::LocalExport(ok) => ctx.toast(Some(if ok { Icon::Download } else { Icon::Warning }), if ok { "OGG Vorbis exportado" } else { "No se pudo exportar: el archivo debe ser Ogg Vorbis local" }),
                Event::Picked(Some(path)) => self.add_folder(path),
                Event::Picked(None) => (),
                Event::Photo(path) => self.photo_picked(ctx, path),
                Event::Others(key, cards) => self.others_found(key, cards),
                Event::Scanned(ok) => {
                    self.v.scanning = false;
                    if std::mem::take(&mut self.v.rescan) {
                        self.scan()
                    } else if ok {
                        self.reload(Route::Files);
                        ctx.toast(Some(Icon::Check), tr("Local files updated"))
                    } else {
                        ctx.toast(
                            Some(Icon::Warning),
                            tr("Scan failed. Check your music folders."),
                        )
                    }
                }
                Event::Cache(b) => {
                    self.v.cache_bytes = b;
                    if b.is_none() {
                        ctx.toast(Some(Icon::Warning), tr("Couldn’t access the audio cache"))
                    }
                }
                Event::ArtistYear(uri, year) => {
                    self.v.artist_years.insert(uri, year);
                }
                Event::Radio(label, context, result) => match result {
                    Ok(tracks) => {
                        let tracks: Vec<Track> = tracks
                            .into_iter()
                            .filter(|t| !self.track_blocked(t))
                            .collect();
                        if tracks.is_empty() {
                            ctx.toast(
                                Some(Icon::Warning),
                                tr("No playable tracks for this radio."),
                            );
                        } else {
                            self.start(&label, &context, &tracks, 0);
                        }
                    }
                    Err(msg) => ctx.toast(Some(Icon::Warning), msg),
                },
                Event::LibraryFolder(folder, request, result) => {
                    if let Some(menus::Submenu::Pick(pick)) = self.v.submenu.as_mut() {
                        if pick.request == request
                            && pick.folder.as_ref().is_some_and(|f| f.uri == folder)
                        {
                            pick.loading = false;
                            match result {
                                Ok(items) => pick.items = Some(items),
                                Err(msg) => {
                                    pick.items = Some(Vec::new());
                                    ctx.toast(Some(Icon::Warning), msg);
                                }
                            }
                        }
                    }
                }
                Event::Credits(uri, result) => {
                    if let Some(m) = self.v.credits.as_mut().filter(|m| m.track.uri == uri) {
                        match result {
                            Ok(data) => m.data = Some(data),
                            Err(_) => m.error = true,
                        }
                        ctx.request_repaint();
                    }
                }
                Event::ConnectTracks(requested, tracks) => {
                    self.v.connect_fetching.clear();
                    for track in tracks {
                        self.v.remote_tracks.insert(track.uri.clone(), track);
                    }
                    for uri in requested {
                        if !self.v.remote_tracks.contains_key(&uri) {
                            self.v.connect_skipped.insert(uri);
                        }
                    }
                    if self.v.remote_tracks.len() > 400 {
                        self.v.remote_tracks.clear();
                    }
                }
            }
        }
        self.art.trim(ctx);
        self.sync_canvas(ctx);
        self.resolve(ctx);
        if self.local.error_serial != self.v.error_serial {
            self.v.error_serial = self.local.error_serial;
            ctx.toast(
                Some(Icon::Warning),
                friendly(self.local.error.as_deref().unwrap_or_default()),
            );
        }
        if self.local.finished_serial != self.v.finished {
            self.v.finished = self.local.finished_serial;
            self.v.seek = None
        }
        self.follow_eq(ctx.frame);
        self.sync_discord();
        self.sync_tray();
        if ctx.time > 0.5 {
            self.v.snapshot_ready = true
        }
        // A phone also keeps it when it's left.
        if ctx.time - self.v.saved_at > if self.fingers() { 30. } else { 6. } && self.local.is_playing() {
            self.save();
            self.v.saved_at = ctx.time
        }
        let busy = self.movie.busy()
            || self.dj.busy()
            || !self.loading.is_empty()
            || !self.v.search_loading.is_empty()
            || self.pending.is_some()
            || !self.art.idle()
            || self.v.pending_play.is_some()
            || self.v.history_loading
            || self.audio.audio_loading;
        let delay = if !ctx.input.keys.is_empty() || ctx.input.released {
            20
        } else if busy {
            35
        } else {
            // On a phone what comes from outside wakes it: only the time that goes by is left.
            match (self.audio.is_playing(), cfg!(target_os = "android")) {
                (true, false) => 125,
                // Its line goes by itself where it's wide enough to see it go.
                (true, true) => if self.v.expanded && !self.eco() { 125 } else { 250 },
                (false, false) => 420,
                (false, true) => 1_000,
            }
        };
        ctx.request_repaint_after(Duration::from_millis(delay))
    }
    /// Looks for it again, as when what to look for changes.
    pub fn new_clip(&mut self, ctx: &mut Context) {
        self.movie.clear(ctx);
    }
    fn sync_canvas(&mut self, ctx: &mut Context) {
        let uri = self
            .audio
            .now_playing
            .as_ref()
            .map(|t| t.uri.as_str())
            .unwrap_or_default();
        if uri != self.movie.uri {
            self.movie.clear(ctx);
            self.movie.uri = uri.to_owned();
            // Lyrics that weren't found get another chance with each song: the network may be back.
            self.errors.retain(|r, _| !matches!(r, Route::Lyrics(_)));
            if !native::VIDEO || !has_clip(uri) {
                self.movie.available = Some(false);
            }
        }
        let can_canvas =
            native::VIDEO && has_clip(uri) && !ctx.software_renderer();
        // The video behind the whole app asks for it on its own.
        let still = self.saving() || rustify_core::data::frugal();
        let behind = !still && self.extra.style.back == style::FILM_BACK && !ctx.software_renderer() && !uri.is_empty();
        let wanted = (self.extra.canvas || behind) && !still;
        let panel = (self.v.pane == Pane::Details || self.v.expanded)
            && !ctx.software_renderer()
            && !uri.is_empty();
        // Look up Canvas metadata as soon as a track starts, so opening Now Playing does not
        // depend on the first request completing. Failures are retried instead of cached as
        // "unavailable", which used to last until the next track change.
        if can_canvas
            && wanted
            && self.movie.available.is_none()
            && self.movie.meta_task.is_none()
            && self.movie.meta_due(ctx.time)
        {
            let token = self.movie.next_token();
            if let Some(t) = self.audio.now_playing.clone() {
                self.movie.meta_task = Some(self.jobs.canvas_meta(t, self.extra.video_kind, token));
            }
        }
        // Its times for the copy that sounds, which may start sooner or later than the video.
        if let Some(reel::Clip::Video(id, _)) = &self.movie.info {
            let opened = self.audio.opened.clone();
            if !opened.is_empty() && !self.audio.audio_loading && self.movie.heard != opened && wanted {
                let video = format!("youtube:track:{id}");
                self.movie.heard.clone_from(&opened);
                self.jobs.film_times(uri.to_owned(), opened, video);
            }
        }
        // Behind the lyrics too, when it fills the view.
        let floats = self.film_floats() && !ctx.software_renderer();
        let visible = floats || panel && (self.v.pane == Pane::Details || self.v.stage.mode == 0 || self.extra.video_place == 0);
        let visible = visible && self.extra.canvas && !still;
        if !visible && !behind {
            // Let the closing animation finish and avoid decoding again on a quick reopen.
            if !wanted || ctx.time - self.movie.last_visible > 1. {
                self.movie.release_video(ctx);
            }
            return;
        }
        self.movie.last_visible = ctx.time;
        if self.movie.available == Some(true)
            && self.movie.reel.is_none()
            && self.movie.ready()
            && self.movie.task.is_none()
            && self.movie.video_due(ctx.time)
        {
            if let Some(info) = self.movie.info.clone() {
                let token = self.movie.next_token();
                // Out of focus behind everything, the smallest is enough and saves data.
                let height = if self.eco() || !visible { 360 } else if self.v.expanded { 720 } else { 480 };
                self.movie.task = Some(self.jobs.movie(uri.to_owned(), info, height, token));
            }
        }
    }
    pub fn windows(&mut self, win: Option<&Window>) {
        let Some(w) = win else { return };
        if self.extra.no_keys {
            self.media = None;
            self.v.media_tried = false
        } else if !self.v.media_tried {
            self.v.media_tried = true;
            #[cfg(not(target_os = "android"))]
            {
                self.media = media::Media::start(w, &self.player);
            }
            #[cfg(target_os = "android")]
            {
                self.media = Some(media::Media::start(&self.player, self.jobs.clone()));
            }
            #[cfg(windows)]
            if let Some(m) = &mut self.media {
                m.jobs = Some(self.jobs.clone());
            }
        }
        #[cfg(target_os = "android")]
        self.tell_loved();
        if let Some(m) = &mut self.media {
            self.v.media_error = m.sync(&self.audio).is_err()
        }
        if self.v.fullscreen != w.fullscreen().is_some() {
            chrome::native_frame(w, !self.v.fullscreen);
            w.set_fullscreen(self.v.fullscreen.then_some(Fullscreen::Borderless(None)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{merge_search_history, restore_for_account, Left, RecentItem, Route};

    #[test]
    fn the_place_is_found_again() {
        for r in [
            Route::home(), Route::Search("mar".into()), Route::library(), Route::item("spotify:playlist:x"), Route::Recents(0),
            Route::Files, Route::Mixes, Route::Moments, Route::Downloads, Route::Settings, Route::Profile, Route::User("a".into()),
        ] {
            let (page, what) = Left::of(&r);
            assert_eq!(Left { page: page.into(), what: what.into(), ..Default::default() }.route(), Some(r));
        }
        assert_eq!(Left::default().route(), None);
    }

    fn recent(uri: &str) -> RecentItem {
        RecentItem {
            uri: uri.into(),
            title: uri.into(),
            ..Default::default()
        }
    }

    #[test]
    fn playback_snapshot_follows_the_same_account() {
        assert!(restore_for_account("listener", "listener"));
        assert!(restore_for_account("Listener", "listener"));
        assert!(restore_for_account("", "listener"));
        assert!(restore_for_account("listener", ""));
        assert!(!restore_for_account("first", "second"));
    }

    #[test]
    fn search_history_keeps_only_local_and_server_searches() {
        let local = vec![recent("spotify:track:clicked"), recent("spotify:album:x")];
        let server = vec![
            recent("spotify:track:clicked"),
            recent("spotify:artist:y"),
            recent("spotify:track:hidden"),
        ];
        let hidden = vec!["spotify:track:hidden".to_string()];
        let items = merge_search_history(&local, &server, &hidden);
        let uris: Vec<_> = items.iter().map(|item| item.uri.as_str()).collect();
        assert_eq!(
            uris,
            vec![
                "spotify:track:clicked",
                "spotify:album:x",
                "spotify:artist:y"
            ]
        );
    }
}
