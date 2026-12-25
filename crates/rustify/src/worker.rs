//! Network and blocking work live outside the render loop. Each signed-in
//! session owns a separate channel, so a late reply cannot reach a new account.
use super::*;

pub enum Event {
    /// The shelves of YouTube Music's home.
    YouTubeHome(Vec<rustify_core::catalog::HomeSection>),
    Tryouts(Vec<Vec<Track>>),
    /// What goes with the listener's songs, for Home.
    ForYou(Vec<Vec<Track>>),
    /// Which part of that song is the best is known, or that it can't be.
    Peak,
    MixImport(Result<Vec<(String,String)>, &'static str>),
    MixExport(std::io::Result<PathBuf>),
    MixSongs(Vec<(String, Track)>),
    /// What each source recommends for the context of that revision.
    Magic(u64, Vec<Vec<Track>>),
    YouTubeAccount(Result<bool, String>),
    /// The session that had ended is back by itself, or it isn't.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    YouTubeBack(bool),
    /// The name and photo of the YouTube account.
    YouTubeWho(String, String),
    Said(String, words::Said),
    ReadAs(String, Vec<rustify_core::readings::LineReading>),
    /// Better timed lyrics than the ones shown.
    Words(String, rustify_core::lyrics::Lyrics),
    Outputs(Vec<(String, String)>),
    Account(String, String),
    Saved(String, u64, bool),
    Page(Route, u64, Result<Arc<Page>, &'static str>),
    /// A page that isn't as it was, and which revision it was asked in.
    Fresh(Route, u64, Arc<Page>),
    /// Spotify says something of the account changed: a list, or what's liked.
    Elsewhere(String),
    /// Where a short link goes.
    Linked(Option<String>),
    /// The lists of YouTube Music that can take that song, and whether they have it.
    Fits(String, Vec<(String, bool)>),
    SearchMore(Route, SearchGroup, u64, Result<SearchData, &'static str>),
    Art(String, Option<(u32, u32, Vec<u8>, u32, Vec<u8>)>),
    Canvas(String, u64, Result<Option<reel::Clip>, ()>),
    Movie(String, u64, Option<reel::Source>),
    /// The other copy of this song was looked for.
    Copies(String),
    FilmTimes(String, String, Vec<(u64, i64)>),
    History(Option<Vec<RecentItem>>),
    Changed(Result<Option<String>, &'static str>),
    /// Something that couldn't be done, to be told.
    Failed(&'static str),
    Picked(Option<String>),
    LocalExport(bool),
    /// The photo picked for a list, ready to send. None when it can't be read.
    Photo(Option<PathBuf>),
    /// Lists by other people for that page.
    Others(String, Vec<rustify_core::catalog::Card>),
    Scanned(bool),
    Cache(Option<u64>),
    ArtistYear(String, Option<u32>),
    DjAccess(Option<bool>),
    Radio(String, String, Result<Vec<Track>, &'static str>),
    LibraryFolder(String, u64, Result<Vec<LibraryItem>, &'static str>),
    Credits(String, Result<TrackCredits, &'static str>),
    ConnectTracks(Vec<String>, Vec<Track>),
}
#[derive(Clone)]
pub struct Jobs {
    pub api: ApiClient,
    pub user: String,
    /// No Spotify account: everything comes from YouTube Music and this computer.
    pub guest: bool,
    pub tx: mpsc::Sender<Event>,
    /// Covers downloaded at once.
    pub limit: Arc<tokio::sync::Semaphore>,
    /// Covers opened at once.
    pub decoding: Arc<tokio::sync::Semaphore>,
    pub tracks: Arc<std::sync::Mutex<HashMap<String, Track>>>,
    pub show_sort: Arc<std::sync::Mutex<HashMap<String, EpisodeSort>>>,
}
impl Jobs {
    pub fn send(&self, event: Event) {
        let _ = self.tx.send(event);
    }
    /// What the Spotify account pays for, which changes without notice.
    pub fn plan(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            if let Ok((plan, market)) = actions::account_summary(&j.api).await {
                j.send(Event::Account(plan, market))
            }
        });
    }
    pub fn dj_access(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let available = rustify_core::dj::available(&j.api).await;
            j.send(Event::DjAccess(available))
        });
    }
    pub fn artist_year(&self, uri: String, total: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let year = rustify_core::catalog::load_artist_first_year(&pf, &uri, total).await;
            j.send(Event::ArtistYear(uri, year));
        });
    }
    /// A page from whoever has it: Spotify, YouTube or this computer.
    pub async fn read(&self, r: &Route) -> Result<Page, SpotifyError> {
        self.find(r).await.map(|(page, _)| page)
    }
    /// The page, and whether it's as its service has it: what's downloaded may be a part.
    async fn find(&self, r: &Route) -> Result<(Page, bool), SpotifyError> {
        // With no connection a downloaded list comes from here, and also if it can't be read.
        if rustify_core::offline::no_network() {
            if let Some(page) = downloads::page(r) {
                return Ok((page, false));
            }
        }
        match self.ask(r).await {
            Err(e) => downloads::page(r).map(|p| (p, false)).ok_or(e),
            Ok(page) => Ok((page, true)),
        }
    }
    /// A page as its service has it now.
    async fn ask(&self, r: &Route) -> Result<Page, SpotifyError> {
        if let Route::Lyrics(uri) = r {
            let song = self.tracks.lock().ok().and_then(|t| t.get(uri).cloned());
            let (j, of) = (self.clone(), uri.clone());
            return Ok(Page::Lyrics(words::load(&self.api, uri, song, move |l| j.send(Event::Words(of.clone(), l))).await?));
        }
        if youtube::is_youtube(r.uri()) {
            youtube::page(r).await.map_err(|e| std::io::Error::other(e).into())
        } else {
            self.fetch(r).await
        }
    }
    /// `revision`: the page as it was the last time will do meanwhile, and the new one is
    /// told apart.
    pub fn load(&self, r: Route, id: u64, revision: Option<u64>) {
        let j = self.clone();
        if r == Route::home() {
            self.youtube_home();
        }
        if r == Route::Profile {
            self.plan();
        }
        tokio::spawn(async move {
            let mut before = None;
            // With no connection, what's downloaded is what can be heard.
            if let Some(revision) = revision.filter(|_| !rustify_core::offline::no_network() || downloads::page(&r).is_none()) {
                if let Some(page) = ready::get(&r).await.map(Arc::new) {
                    youtube::recall(&page);
                    j.send(Event::Page(r.clone(), id, Ok(page.clone())));
                    before = Some((page, revision));
                }
            }
            let work = async {
                // What's kept is the whole of it: a part wouldn't be better.
                if before.is_some() { j.ask(&r).await.map(|p| (p, true)) } else { j.find(&r).await }
            };
            let data = tokio::time::timeout(Duration::from_secs(40), work)
                .await
                .map_err(|_| tr("Request timed out. Try again."))
                .and_then(|x| {
                    x.map(|(page, whole)| (Arc::new(page), whole)).map_err(|e| match e {
                        SpotifyError::MissingToken if j.guest => tr("Connect Spotify in Settings to open this."),
                        e => friendly(&e.to_string()),
                    })
                });
            if let Ok((page, true)) = &data {
                ready::put(&r, page);
            }
            match (before, data.map(|(page, _)| page)) {
                (None, data) => j.send(Event::Page(r, id, data)),
                // What was there will do if this didn't come.
                (Some((old, revision)), Ok(new)) if !live::same(&old, &new) => j.send(Event::Fresh(r, revision, new)),
                _ => (),
            }
        });
    }
    /// Reads a page again with nobody noticing, and tells only if it changed.
    pub fn look(&self, r: Route, old: Arc<Page>, revision: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            if let Ok(Ok(new)) = tokio::time::timeout(Duration::from_secs(40), j.ask(&r)).await {
                if live::print(&new) != live::print(&old) {
                    let new = Arc::new(new);
                    ready::put(&r, &new);
                    j.send(Event::Fresh(r, revision, new));
                }
            }
        });
    }
    /// The links Spotify's phone app shares lead to the real one.
    pub fn short_link(&self, link: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let url = if link.contains("://") { link } else { format!("https://{link}") };
            let find = async {
                let client = reqwest::Client::builder().timeout(Duration::from_secs(12)).build().ok()?;
                let answer = client.get(&url).header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)").send().await.ok()?;
                let at = answer.url().to_string();
                if Route::link(&at).is_some() {
                    return Some(at);
                }
                let text = answer.text().await.ok()?;
                text.match_indices("https://open.spotify.com/").find_map(|(i, _)| {
                    let link = text[i..].split(['"', '\'', '<', '&', '\\', ' ']).next()?;
                    Route::link(link).map(|_| link.to_owned())
                })
            };
            j.send(Event::Linked(find.await));
        });
    }
    /// Which lists of YouTube Music can take a song.
    pub fn fits(&self, t: Track) {
        let j = self.clone();
        tokio::spawn(async move {
            // Of a song of Spotify's, its copy there: the one that would go in.
            let there = if youtube::is_track(&t.uri) && youtube::is_youtube(&t.uri) {
                Some(t.uri.clone())
            } else {
                rustify_player::twin::find(&j.api, &t).await.map(|t| t.uri)
            };
            let Some(id) = there.as_deref().and_then(|u| u.strip_prefix(rustify_youtube::convert::TRACK)) else { return };
            if let Some(lists) = youtube::open_lists(id).await {
                j.send(Event::Fits(t.uri, lists));
            }
        });
    }
    pub fn search_more(&self, r: Route, query: String, group: SearchGroup, offset: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let data = tokio::time::timeout(
                Duration::from_secs(40),
                load_search_page(&pf, &query, group, offset),
            )
            .await
            .map_err(|_| tr("Request timed out. Try again."))
            .and_then(|x| x.map_err(|e| friendly(&e.to_string())));
            j.send(Event::SearchMore(r, group, offset, data));
        });
    }
    /// The pages that are Spotify's, without Spotify.
    async fn without_spotify(&self, r: &Route) -> Option<Page> {
        Some(match r {
            Route::Home(_) => return None,
            Route::Search(q) if q.is_empty() => Page::Browse(Vec::new()),
            Route::Search(_) => Page::Search(SearchData::default(), Vec::new()),
            Route::Library(f) if f.is_empty() => {
                let mut lib = LibraryV3::default();
                youtube::merge_library(&mut lib, youtube::library().await);
                lists::merge(&mut lib, lists::all());
                lib.items.sort_by_key(panels::library_rank);
                Page::Library(lib)
            }
            Route::Item(u, _) if u == LIKED => {
                let mut page = PlaylistPage { uri: LIKED.into(), title: tr("Liked Songs").into(), ..Default::default() };
                youtube::merge_likes(&mut page, youtube::likes().await);
                page.total_ms = page.tracks.iter().map(|t| t.duration_ms).sum();
                page.total_tracks = page.tracks.len() as u64;
                Page::List(page)
            }
            Route::Recents(_) => Page::Recent(RecentsPage::default()),
            Route::Profile | Route::Settings | Route::Moments | Route::Downloads => Page::Profile(actions::UserProfile::default()),
            _ => return None,
        })
    }
    pub(crate) async fn fetch(&self, r: &Route) -> Result<Page, SpotifyError> {
        if self.guest {
            if matches!(r, Route::Home(_)) {
                let sections = home::youtube_shelves().await.map_err(std::io::Error::other)?;
                return Ok(Page::Home(HomeData { sections, ..Default::default() }));
            }
            if let Some(page) = self.without_spotify(r).await {
                return Ok(page);
            }
        }
        let api = &self.api;
        let pf = Pathfinder::new(api.clone());
        let sp = SpClient::new(api.clone());
        let user = (!self.user.is_empty()).then_some(self.user.as_str());
        Ok(match r {
            Route::Home(f) => Page::Home(load_home(&pf, f).await?),
            Route::Search(q) if q.is_empty() => Page::Browse(load_browse(&pf).await?),
            Route::Search(q) => {
                let (s, shows) = load_search_with_shows(&pf, q).await?;
                Page::Search(s, shows)
            }
            Route::Library(f) => Page::Library(if f.is_empty() {
                let (lib, mut theirs) = tokio::join!(load_library_v3(&pf, user), youtube::library());
                let mut lib = lib?;
                youtube::merge_library(&mut lib, std::mem::take(&mut theirs));
                lists::merge(&mut lib, lists::all());
                lib.items.sort_by_key(panels::library_rank);
                lib
            } else {
                load_library_folder(&pf, user, Some(f)).await?
            }),
            Route::Mixes => {
                let mut lib = LibraryV3::default();
                lists::merge(&mut lib, lists::all());
                Page::Library(lib)
            }
            Route::Item(u, _) if lists::is_mixed(u) => Page::List(lists::page(u)?),
            Route::Item(u, offset) => match u.split(':').nth(1) {
                Some("album") => Page::Album(load_album(&pf, u).await?),
                Some("artist") => Page::Artist(load_artist(&pf, u).await?),
                Some("show") => {
                    let sort = self.show_sort.lock().ok().and_then(|sorts| sorts.get(u).copied()).unwrap_or_default();
                    let p = match sort {
                        EpisodeSort::Oldest => podcast::load_show_oldest(&pf, u, *offset, 40).await?,
                        EpisodeSort::Newest => podcast::load_show(&pf, u, *offset, 40).await?,
                    };
                    let tracks = p.episodes.iter().map(|e| e.as_track()).collect();
                    Page::Show(p, tracks)
                }
                Some("episode") => Page::Episode(podcast::load_episode(&pf, u).await?),
                Some("track") => Page::Track(load_track(&pf, u).await?),
                Some("collection") if u == LIKED => {
                    let (page, theirs) =
                        tokio::join!(load_liked_songs_for(&sp, api, user), youtube::likes());
                    let mut page = page?;
                    youtube::merge_likes(&mut page, theirs);
                    Page::List(page)
                }
                _ => Page::List(load_playlist_for(&sp, api, u, user).await?),
            },
            Route::User(u) => {
                let (profile, follow) = tokio::join!(
                    load_user_profile(&sp, u),
                    actions::is_following_users(api, std::slice::from_ref(u))
                );
                let mut profile = profile?;
                if let Ok(f) = follow {
                    if let Some((_, on)) = f.first() {
                        profile.is_following = *on;
                    }
                }
                Page::User(profile)
            }
            Route::Recents(n) => Page::Recent(load_recents(&pf, *n, 50).await?),
            Route::Moments | Route::Downloads => Page::Profile(actions::UserProfile::default()),
            Route::Profile | Route::Settings => Page::Profile(actions::load_profile(api).await?),
            Route::Files => Page::Files(
                tokio::task::spawn_blocking(local_files::all_tracks)
                    .await
                    .unwrap_or_default(),
            ),
            Route::Lyrics(_) => unreachable!("read() handles lyrics"),
        })
    }
    /// The file of a cover: from this computer, or brought and kept.
    pub async fn cover_file(&self, url: &str) -> Option<Vec<u8>> {
        let of = url.to_owned();
        if of.starts_with("rustify-local-cover:") {
            return tokio::task::spawn_blocking(move || local_files::cover_for_url(&of)).await.ok().flatten();
        }
        let kept = tokio::task::spawn_blocking(move || match photo::file(&of) {
            Some(path) => std::fs::read(path).ok(),
            None => covers::get(&covers::dir(), &of),
        });
        if let Some(data) = kept.await.ok().flatten() {
            return Some(data);
        }
        if photo::file(url).is_some() {
            return None;
        }
        let get = self.api.get_public_bytes(url, &[("User-Agent", "Spotify/1.3.14.3042")]);
        tokio::time::timeout(Duration::from_secs(14), get).await.ok()?.ok()
    }
    pub fn image(&self, url: String, avatar: bool) {
        let j = self.clone();
        tokio::spawn(async move {
            let kept = {
                let url = url.clone();
                tokio::task::spawn_blocking(move || match photo::file(&url) {
                    _ if url.starts_with("rustify-local-cover:") => local_files::cover_for_url(&url),
                    Some(path) => std::fs::read(path).ok(),
                    None if cfg!(test) => None,
                    None => covers::get(&covers::dir(), &url),
                })
                .await
                .ok()
                .flatten()
            };
            let was_kept = kept.is_some();
            let data = if was_kept || photo::file(&url).is_some() || url.starts_with("rustify-local-cover:") {
                kept
            } else {
                // The profile photo has its own slot, even while Home is fetching covers.
                let _slot = if avatar {
                    None
                } else {
                    let Ok(slot) = j.limit.acquire().await else {
                        return;
                    };
                    Some(slot)
                };
                tokio::time::timeout(
                    Duration::from_secs(14),
                    j.api
                        .get_public_bytes(&url, &[("User-Agent", "Spotify/1.3.14.3042")]),
                )
                .await
                .ok()
                .and_then(Result::ok)
            };
            // Only so many at once, to leave the processor to the music and the window.
            let Ok(_turn) = j.decoding.acquire().await else {
                return;
            };
            let still = url.contains("ytimg.com/");
            let of = url.clone();
            let img = tokio::task::spawn_blocking(move || {
                let data = data?;
                let is_file = photo::file(&of).is_some() || of.starts_with("rustify-local-cover:");
                let Ok(mut img) = image::load_from_memory(&data) else {
                    if was_kept && !is_file {
                        covers::drop_one(&covers::dir(), &of);
                    }
                    return None;
                };
                if !was_kept && !is_file && !cfg!(test) {
                    covers::put(&covers::dir(), &of, &data);
                }
                drop(data);
                // A video's still is wide, with bars above and below in the small sizes.
                if still {
                    if let Some((x, y, side)) =
                        rustify_youtube::model::square_crop_px(img.width(), img.height())
                    {
                        img = img.crop_imm(x, y, side, side);
                    }
                }
                let color = look::color_of(img.thumbnail_exact(48, 48).to_rgb8().pixels().map(|p| p.0));
                let mut backdrop = img.thumbnail_exact(80, 80).blur(3.2).to_rgba8().into_raw();
                // Lift dark covers and preserve the original hue under the contrast scrim.
                for px in backdrop.chunks_exact_mut(4) {
                    let l = (px[0] as f32 + px[1] as f32 + px[2] as f32) / 3.;
                    for c in &mut px[..3] {
                        *c = (l * 1.12 + (*c as f32 - l) * 1.62).clamp(0., 255.) as u8
                    }
                }
                let (w, h, rgba) = if img.width().max(img.height()) > 600 {
                    let thumb = img.thumbnail(600, 600);
                    drop(img);
                    (thumb.width(), thumb.height(), thumb.into_rgba8().into_raw())
                } else {
                    (img.width(), img.height(), img.into_rgba8().into_raw())
                };
                Some((
                    w,
                    h,
                    rgba,
                    color,
                    backdrop,
                ))
            })
            .await
            .ok()
            .flatten();
            j.send(Event::Art(url, img));
        });
    }
    pub fn outputs(&self) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || j.send(Event::Outputs(Player::outputs())));
    }
    pub fn scan(&self, dirs: Vec<String>) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            let paths: Vec<_> = dirs.into_iter().map(PathBuf::from).collect();
            j.send(Event::Scanned(
                local_files::scan_and_register(&paths).is_ok(),
            ));
        });
    }
    pub fn pick_folder(&self) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || j.send(Event::Picked(native::pick_folder())));
    }
    pub fn cache(&self, clear: bool) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            let cache = AudioCache::default_dir();
            let res = (|| -> std::io::Result<u64> {
                let mut bytes = 0;
                if cache.dir().is_dir() {
                    for entry in std::fs::read_dir(cache.dir())? {
                        let entry = entry?;
                        let p = entry.path();
                        if !entry.file_type()?.is_file()
                            || p.extension().and_then(|x| x.to_str()) != Some("ogg")
                            || !p.with_extension("fmt").is_file()
                        {
                            continue;
                        }
                        if clear {
                            std::fs::remove_file(&p)?;
                            std::fs::remove_file(p.with_extension("fmt"))?
                        } else {
                            bytes += entry.metadata()?.len()
                        }
                    }
                }
                Ok(bytes)
            })();
            j.send(Event::Cache(res.ok()))
        });
    }
    pub fn history(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let searches = load_recent_searches(&pf).await.ok();
            j.send(Event::History(searches));
        });
    }
    pub fn remove_recent_searches(&self, uris: Vec<String>) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let _ = remove_recent_searches(&pf, &uris).await;
        });
    }
    pub fn save_recent_search(&self, uri: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let _ = save_recent_searches(&pf, &[uri]).await;
        });
    }
    pub fn radio(&self, label: String, context: String, seed: String) {
        let j = self.clone();
        tokio::spawn(async move {
            if youtube::is_youtube(&context) || youtube::is_youtube(&seed) {
                let result = youtube::radio(&context, &seed)
                    .await
                    .map_err(|_| tr("Couldn't start radio. Try again."));
                j.send(Event::Radio(label, context, result));
                return;
            }
            let sp = SpClient::new(j.api.clone());
            let pf = Pathfinder::new(j.api.clone());
            let mut seed = seed;
            if seed.is_empty() && context.starts_with("spotify:artist:") {
                if let Ok(artist) = load_artist(&pf, &context).await {
                    seed = artist
                        .top_tracks
                        .first()
                        .map(|t| t.uri.clone())
                        .unwrap_or_default();
                }
            }
            if seed.is_empty() {
                seed = context.clone();
            }
            let result = load_autoplay(&sp, &j.api, &context, &seed)
                .await
                .map_err(|_| tr("Couldn't start radio. Try again."));
            j.send(Event::Radio(label, context, result));
        });
    }
    pub fn library_folder(&self, folder: String, request: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let user = (!j.user.is_empty()).then_some(j.user.as_str());
            let result = load_library_folder(&pf, user, Some(&folder))
                .await
                .map(|library| library.items)
                .map_err(|_| tr("Couldn't load this folder."));
            j.send(Event::LibraryFolder(folder, request, result));
        });
    }
    pub fn credits(&self, uri: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let result = load_track_credits(&pf, &uri)
                .await
                .map_err(|_| tr("Couldn't load credits."));
            j.send(Event::Credits(uri, result));
        });
    }
    pub fn connect_tracks(&self, uris: Vec<String>) {
        let j = self.clone();
        tokio::spawn(async move {
            let mut out = Vec::new();
            let tracks: Vec<String> = uris
                .iter()
                .filter(|u| u.starts_with("spotify:track:"))
                .cloned()
                .collect();
            if !tracks.is_empty() {
                out.extend(
                    load_tracks_at_once(&j.api, &tracks)
                        .await
                        .into_iter()
                        .filter(|t| t.playable && t.title != "Unavailable track"),
                );
            }
            let pf = Pathfinder::new(j.api.clone());
            for uri in uris.iter().filter(|u| u.starts_with("spotify:episode:")) {
                if let Ok(ep) = podcast::load_episode(&pf, uri).await {
                    out.push(ep.as_track());
                }
            }
            if let Ok(mut cache) = j.tracks.lock() {
                for track in &out {
                    cache.insert(track.uri.clone(), track.clone());
                }
            }
            j.send(Event::ConnectTracks(uris, out));
        });
    }
    /// What there is to see while a song plays: its Canvas or its video. A song of one
    /// service has what the other knows of the same recording.
    pub fn canvas_meta(&self, t: Track, kind: usize, token: u64) -> tokio::task::JoinHandle<()> {
        let j = self.clone();
        tokio::spawn(async move {
            let order: &[bool] = [&[false, true][..], &[true, false], &[true]][kind.min(2)];
            let (mut found, mut failed) = (None, false);
            for canvas in order {
                let r = if *canvas { j.canvas_of(&t).await } else { video_of(&t).await };
                match r {
                    Ok(Some(clip)) => {
                        found = Some(clip);
                        break;
                    }
                    Ok(None) => {}
                    Err(()) => failed = true,
                }
            }
            let result = if found.is_none() && failed { Err(()) } else { Ok(found) };
            j.send(Event::Canvas(t.uri, token, result));
        })
    }
    async fn canvas_of(&self, t: &Track) -> Result<Option<reel::Clip>, ()> {
        let uri = if t.uri.starts_with("spotify:track:") {
            t.uri.clone()
        } else {
            match rustify_player::twin::find(&self.api, t).await {
                Some(twin) => twin.uri,
                None => return Ok(None),
            }
        };
        let pf = Pathfinder::new(self.api.clone());
        let info = canvas::load_canvas(&pf, &uri).await.map_err(|_| ())?;
        // Some are a still picture, which the cover already is.
        Ok(info.filter(|i| i.url.is_some() && !i.kind.contains("IMAGE")).map(reel::Clip::Canvas))
    }
    pub fn movie(&self, u: String, clip: reel::Clip, height: u32, token: u64) -> tokio::task::JoinHandle<()> {
        let j = self.clone();
        tokio::spawn(async move {
            let source = match clip {
                reel::Clip::Canvas(info) => canvas::download_canvas(&j.api, &info).await.ok().filter(|b| b.len() < 40 << 20).map(reel::Source::Loop),
                reel::Clip::Video(id, _) => rustify_youtube::engine().film(&id, height).await.ok().map(reel::Source::Pieces),
            };
            j.send(Event::Movie(u, token, source));
        })
    }
    /// Where each moment of the song is in its video.
    pub fn film_times(&self, uri: String, heard: String, video: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let sp = SpClient::new(j.api.clone());
            let times = rustify_player::copies::film_times(&sp, &heard, &video, &AudioCache::default_dir()).await;
            j.send(Event::FilmTimes(uri, heard, times));
        });
    }
    /// Finds the other service's copy of a song, and what each one is.
    pub fn copies(&self, t: Track) {
        let j = self.clone();
        tokio::spawn(async move {
            let sp = SpClient::new(j.api.clone());
            let look = async { rustify_player::copies::look(&sp, &t, &AudioCache::default_dir()).await };
            let _ = tokio::time::timeout(Duration::from_secs(25), look).await;
            j.send(Event::Copies(t.uri));
        });
    }
}
/// The video whose picture goes with this song's sound.
pub async fn video_of(t: &Track) -> Result<Option<reel::Clip>, ()> {
    use rustify_core::same::Song;
    // What's playing may be the video itself: its picture is wider than a cover.
    let wide = t.art.sources.iter().any(|s| matches!((s.width, s.height), (Some(w), Some(h)) if w * 10 > h * 12));
    if let Some(id) = rustify_youtube::convert::track_id(&t.uri).filter(|_| wide) {
        return Ok(Some(reel::Clip::Video(id.to_owned(), false)));
    }
    let song = Song::new(t);
    let asked = rustify_player::twin::questions(t);
    let asked = |n: usize| asked.get(n).cloned();
    let look = |q: Option<String>| async move {
        match q {
            Some(q) => rustify_youtube::engine().videos(&q).await.map_err(|_| ()),
            None => Ok(Vec::new()),
        }
    };
    let (a, b) = tokio::join!(look(asked(0)), look(asked(1)));
    let found = match (a, b) {
        (Err(()), Err(())) => return Err(()),
        (a, b) => [a.unwrap_or_default(), b.unwrap_or_default()].concat(),
    };
    // Many have a scene before the song, or go on after it. The artist's own goes before
    // what others made of the song.
    let best = found
        .iter()
        .filter(|v| v.duration_ms + 6000 > t.duration_ms && v.duration_ms < t.duration_ms + 240_000)
        .filter_map(|v| {
            let own = song.same(&Song { length: song.length, ..Song::new(v) });
            let said = own || Song::readings(v).into_iter().any(|r| song.same(&Song { length: song.length, ..r }));
            said.then_some((!own, v.duration_ms.abs_diff(t.duration_ms), v))
        })
        .min_by_key(|(other, gap, _)| (*other, *gap))
        .map(|(_, _, v)| v);
    let sure = |v: &Track| v.duration_ms.abs_diff(t.duration_ms) <= 2000;
    Ok(best.and_then(|v| Some((rustify_youtube::convert::track_id(&v.uri)?, sure(v)))).map(|(id, sure)| reel::Clip::Video(id.to_owned(), sure)))
}
