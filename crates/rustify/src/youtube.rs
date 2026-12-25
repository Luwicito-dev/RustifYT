//! YouTube Music's side of the app: links, pages, library and account. The engine itself
//! lives in `rustify-youtube` and plays through the same player as Spotify.
use super::*;
use rustify_youtube::{convert, engine, ytm};
use std::sync::Mutex;

pub(super) fn canonical(raw: &str) -> Option<String> {
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let param = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, v)| v.into_owned())
    };
    let (path, key, id) = match (url.host_str()?, url.path()) {
        ("youtu.be", path) => ("watch", "v", path.strip_prefix('/')?.to_owned()),
        ("www.youtube.com" | "youtube.com" | "m.youtube.com", path) if path.starts_with("/shorts/") || path.starts_with("/live/") => {
            ("watch", "v", path.rsplit('/').next()?.to_owned())
        }
        ("music.youtube.com" | "www.youtube.com" | "youtube.com" | "m.youtube.com", "/watch") => {
            ("watch", "v", param("v")?)
        }
        ("music.youtube.com" | "www.youtube.com" | "youtube.com" | "m.youtube.com", "/playlist") => {
            ("playlist", "list", param("list")?)
        }
        _ => return None,
    };
    if id.is_empty()
        || id.len() > 128
        || (key == "v" && id.len() != 11)
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(format!("https://music.youtube.com/{path}?{key}={id}"))
}

pub(super) fn spotify_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let (kind, id) = if let Some(uri) = raw.strip_prefix("spotify:") {
        uri.split_once(':')?
    } else {
        raw.strip_prefix("https://open.spotify.com/")?
            .split(['?', '#'])
            .next()?
            .split_once('/')?
    };
    if !matches!(kind, "track" | "playlist")
        || id.len() != 22
        || !id.bytes().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(format!("https://open.spotify.com/{kind}/{id}"))
}

/// The URI a YouTube Music link stands for.
pub(super) fn uri(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let valid = |id: &str| {
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    if let Some(rest) = raw.strip_prefix("youtube:") {
        let (kind, id) = rest.split_once(':')?;
        return (matches!(kind, "track" | "album" | "artist" | "playlist") && valid(id))
            .then(|| raw.to_owned());
    }
    if let Some(url) = canonical(raw) {
        return if let Some((_, id)) = url.split_once("?v=") {
            Some(format!("{}{id}", convert::TRACK))
        } else {
            let id = url.split_once("?list=")?.1;
            Some(format!("{}{}", convert::PLAYLIST, id.strip_prefix("VL").unwrap_or(id)))
        };
    }
    let rest = raw.strip_prefix("https://music.youtube.com/")?;
    let (kind, id) = rest.split(['?', '#']).next()?.split_once('/')?;
    if !valid(id) {
        return None;
    }
    match kind {
        "browse" if id.starts_with("MPRE") => Some(format!("{}{id}", convert::ALBUM)),
        "browse" if id.starts_with("VL") => Some(format!("{}{}", convert::PLAYLIST, &id[2..])),
        "browse" | "channel" if id.starts_with("UC") => Some(format!("{}{id}", convert::ARTIST)),
        _ => None,
    }
}

/// The address to share for a URI of either service.
pub(super) fn web_link(uri: &str) -> String {
    if let Some(rest) = uri.strip_prefix("spotify:") {
        return format!("https://open.spotify.com/{}", rest.replace(':', "/"));
    }
    let Some((kind, id)) = uri.strip_prefix("youtube:").and_then(|r| r.split_once(':')) else {
        return uri.to_owned();
    };
    let path = match kind {
        "track" => "watch?v=",
        "playlist" => "playlist?list=",
        "artist" => "channel/",
        _ => "browse/",
    };
    format!("https://music.youtube.com/{path}{id}")
}

/// A song of either service, not a local file or an episode.
pub(super) fn is_track(uri: &str) -> bool {
    uri.starts_with("spotify:track:") || uri.starts_with(convert::TRACK)
}
pub(super) fn is_artist(uri: &str) -> bool {
    uri.starts_with("spotify:artist:") || uri.starts_with(convert::ARTIST)
}
pub(super) fn is_youtube(uri: &str) -> bool {
    convert::is_youtube(uri)
}
pub(super) fn source(uri: &str) -> &'static str {
    if local_files::is_local_uri(uri) {
        tr("Local Files")
    } else if is_youtube(uri) {
        "YouTube Music"
    } else {
        "Spotify"
    }
}

/// How names are compared across services.
pub(super) use rustify_core::same::fold as normalized;
pub(super) use rustify_core::same::{artists, key as song_key, same_recording};
fn song_name(title: &str) -> String {
    rustify_core::same::Title::new(title).name
}
/// Joins the account's liked songs of both services, newest first in each. A song liked
/// on both shows once, as Spotify's.
pub(super) fn merge_likes(page: &mut PlaylistPage, songs: Vec<Track>) {
    let mut names: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, t) in page.tracks.iter().enumerate() {
        names.entry(song_name(&t.title)).or_default().push(i);
    }
    let fresh: Vec<Track> = songs
        .into_iter()
        .filter(|s| {
            !names
                .get(&song_name(&s.title))
                .is_some_and(|ids| ids.iter().any(|&i| same_recording(&page.tracks[i], s)))
        })
        .collect();
    let own = std::mem::take(&mut page.tracks);
    let mut uids = std::mem::take(&mut page.uids).into_iter();
    // YouTube doesn't say when a song was liked: each takes the place, and the date to
    // sort by, of the Spotify one at its position.
    let mut added = String::new();
    let mut own = own.into_iter();
    let mut fresh = fresh.into_iter();
    loop {
        let (a, b) = (own.next(), fresh.next());
        if a.is_none() && b.is_none() {
            break;
        }
        if let Some(t) = a {
            added.clone_from(&t.added_at);
            page.uids.push(uids.next().unwrap_or_default());
            page.tracks.push(t);
        }
        if let Some(mut t) = b {
            t.added_at.clone_from(&added);
            page.uids.push(String::new());
            page.tracks.push(t);
        }
    }
    page.total_tracks = page.tracks.len() as u64;
    page.total_ms = page.tracks.iter().map(|t| t.duration_ms).sum();
}
/// Adds YouTube's saved items to the library, one after every two of Spotify's. What both
/// have shows once.
pub(super) fn merge_library(lib: &mut LibraryV3, items: Vec<LibraryItem>) {
    let key = |i: &LibraryItem| (i.kind as usize, normalized(&i.name));
    let have: HashMap<_, String> = lib
        .items
        .iter()
        .filter(|i| matches!(i.kind, LibraryKind::Artist | LibraryKind::Album))
        .map(|i| (key(i), normalized(&i.subtitle)))
        .collect();
    let mut fresh = items
        .into_iter()
        .filter(|i| match have.get(&key(i)) {
            Some(by) => i.kind == LibraryKind::Album && !normalized(&i.subtitle).contains(by.as_str()),
            None => true,
        })
        .collect::<Vec<_>>()
        .into_iter();
    let mut run = 0;
    for item in std::mem::take(&mut lib.items) {
        let fixed = item.pinned || matches!(item.kind, LibraryKind::LikedSongs | LibraryKind::YourEpisodes);
        lib.items.push(item);
        if !fixed {
            run += 1;
            if run % 2 == 0 {
                lib.items.extend(fresh.next());
            }
        }
    }
    lib.items.extend(fresh);
    lib.total_count = lib.items.len() as u64;
}

/// The last library and likes YouTube gave: what's shown when it doesn't answer.
static LIBRARY: Mutex<Vec<LibraryItem>> = Mutex::new(Vec::new());
static LIKES: Mutex<Vec<Track>> = Mutex::new(Vec::new());
/// YouTube must not hold the Spotify half back for longer than this.
const PATIENCE: Duration = Duration::from_secs(12);

fn library_items(kind: LibraryKind, cards: Vec<rustify_youtube::model::Card>) -> Vec<LibraryItem> {
    convert::cards(&cards)
        .into_iter()
        // Liked Music joins Liked Songs; "SE" is a list of podcast episodes.
        .filter(|c| is_youtube(&c.uri) && c.uri != convert::LIKED && c.uri != "youtube:playlist:SE")
        .map(|c| LibraryItem {
            uri: c.uri,
            kind,
            name: c.title,
            subtitle: if c.subtitle.is_empty() || kind == LibraryKind::Artist {
                "YouTube Music".into()
            } else {
                format!("YouTube Music · {}", c.subtitle)
            },
            art: c.art,
            ..Default::default()
        })
        .collect()
}
/// The account's own playlists that can take a song, and whether they have it.
pub(super) async fn open_lists(video: &str) -> Option<Vec<(String, bool)>> {
    if !engine().signed_in() {
        return None;
    }
    let video = video.to_owned();
    let load = engine().run(async move { ytm::playlists_open(engine().api(), &video).await });
    let lists = tokio::time::timeout(PATIENCE, load).await.ok()?.ok()?;
    Some(lists.into_iter().map(|(id, has)| (format!("{}{id}", convert::PLAYLIST), has)).collect())
}
/// Stands for a playlist of YouTube Music that isn't made yet.
pub(super) const NEW: &str = "youtube:new-list";
/// What the account saved on YouTube Music.
pub(super) async fn library() -> Vec<LibraryItem> {
    if !engine().signed_in() {
        return Vec::new();
    }
    let load = engine().run(async {
        let api = engine().api();
        let (lists, albums, artists) = tokio::join!(
            ytm::saved_playlists(api),
            ytm::saved_albums(api),
            ytm::subscribed_artists(api)
        );
        let mut items = library_items(LibraryKind::Playlist, lists?);
        items.extend(library_items(LibraryKind::Album, albums?));
        items.extend(library_items(LibraryKind::Artist, artists?));
        Ok(items)
    });
    if let Ok(Ok(items)) = tokio::time::timeout(PATIENCE, load).await {
        *LIBRARY.lock().unwrap() = items;
    }
    LIBRARY.lock().unwrap().clone()
}
pub(super) async fn likes() -> Vec<Track> {
    if !engine().signed_in() {
        return kept::all();
    }
    let load = engine().run(async {
        let list = ytm::playlist(engine().api(), "LM", true, None).await?;
        Ok(convert::tracks(&list.tracks))
    });
    if let Ok(Ok(songs)) = tokio::time::timeout(PATIENCE, load).await {
        *LIKES.lock().unwrap() = songs;
    }
    let mut songs = LIKES.lock().unwrap().clone();
    let there: HashSet<String> = songs.iter().map(|t| t.uri.clone()).collect();
    songs.extend(kept::all().into_iter().filter(|t| !there.contains(&t.uri)));
    songs
}
/// Songs liked on YouTube, the ones Liked Songs shows as Spotify's included.
pub(super) fn liked() -> Vec<String> {
    LIKES.lock().unwrap().iter().chain(&kept::all()).map(|t| t.uri.clone()).collect()
}
/// What YouTube's part was the last time, for when it doesn't answer.
pub(super) fn recall(page: &Page) {
    if !engine().signed_in() {
        return;
    }
    match page {
        Page::Library(l) => {
            let mut there = LIBRARY.lock().unwrap();
            if there.is_empty() {
                *there = l.items.iter().filter(|i| is_youtube(&i.uri)).cloned().collect();
            }
        }
        Page::List(l) if l.uri == LIKED => {
            let mut there = LIKES.lock().unwrap();
            if there.is_empty() {
                let own: HashSet<String> = kept::all().into_iter().map(|t| t.uri).collect();
                *there = l.tracks.iter().filter(|t| is_youtube(&t.uri) && !own.contains(&t.uri)).cloned().collect();
            }
        }
        _ => (),
    }
}
fn forget_account() {
    LIBRARY.lock().unwrap().clear();
    LIKES.lock().unwrap().clear();
}

/// Makes a change on the YouTube Music account. A new playlist's URI comes back.
pub(super) async fn apply(change: changes::Change) -> Result<Option<String>, String> {
    use actions::PlaylistPosition as Position;
    use changes::Change::*;
    let api = engine().api();
    let id = |uri: &str| uri.rsplit(':').next().unwrap_or_default().to_owned();
    // A playlist's rows are named "entry:song" (see `convert::playlist`).
    let entry = |uid: &str| {
        let (set, song) = uid.split_once(':').unwrap_or(("", uid));
        (song.to_owned(), set.to_owned())
    };
    let liked = match &change {
        Like(t, on) => Some((t.clone(), *on)),
        _ => None,
    };
    let made = engine()
        .run(async move {
            match change {
                Like(t, on) => ytm::set_like(api, &id(&t.uri), on).await?,
                Save(i, on) => match i.kind {
                    LibraryKind::Artist => ytm::set_subscribed(api, &id(&i.uri), on).await?,
                    LibraryKind::Album => {
                        let list = ytm::album_playlist(api, &id(&i.uri)).await?;
                        ytm::save_collection(api, &list, on).await?
                    }
                    _ => ytm::save_collection(api, &id(&i.uri), on).await?,
                },
                CreateThere(name) => {
                    let list = ytm::create_playlist(api, &name, None).await?;
                    return Ok(Some(format!("{}{list}", convert::PLAYLIST)));
                }
                Edit(u, name, about, photo) => {
                    if let Some(photo) = photo {
                        engine().set_photo(&id(&u), std::fs::read(photo)?).await?;
                    }
                    ytm::edit_playlist(api, &id(&u), &name, &about, None).await?
                }
                Public(u, on) => {
                    let list = ytm::playlist(api, &id(&u), true, Some(1)).await?;
                    let privacy = if on { "PUBLIC" } else { "PRIVATE" };
                    let about = list.description.unwrap_or_default();
                    ytm::edit_playlist(api, &id(&u), &list.title, &about, Some(privacy)).await?
                }
                Delete(u) => ytm::delete_playlist(api, &id(&u)).await?,
                Add(u, t) => {
                    ytm::add_videos(api, &id(&u), &[id(&t.uri)], ytm::Duplicates::Skip).await?;
                }
                Remove(u, uid) => ytm::remove_videos(api, &id(&u), &[entry(&uid)]).await?,
                Move(u, uid, to) => {
                    let before = match to {
                        Position::BeforeUid(k) => Some(entry(&k).1),
                        _ => None,
                    };
                    ytm::move_video(api, &id(&u), &entry(&uid).1, before.as_deref()).await?
                }
                Follow(..) | Pin(..) | Place(..) | Create(..) | CreateMixed(..) | AddFrom(..) => anyhow_unsupported()?,
            }
            Ok(None)
        })
        .await?;
    if let Some((t, on)) = liked {
        let mut likes = LIKES.lock().unwrap();
        likes.retain(|x| x.uri != t.uri);
        if on {
            likes.insert(0, t);
        }
    }
    Ok(made)
}
fn anyhow_unsupported() -> Result<(), std::io::Error> {
    Err(std::io::Error::other("YouTube Music has no such change"))
}

/// The page of a `youtube:` URI.
pub(super) async fn page(r: &Route) -> Result<Page, String> {
    let api = engine().api();
    let auth = engine().signed_in();
    let uri = r.uri();
    let (kind, id) = uri
        .strip_prefix("youtube:")
        .and_then(|r| r.split_once(':'))
        .ok_or("not a YouTube page")?;
    let id = id.to_owned();
    match kind {
        "album" => engine()
            .run(async move { Ok(Page::Album(convert::album(&ytm::album(api, &id).await?))) })
            .await,
        "artist" => engine()
            .run(async move { Ok(Page::Artist(convert::artist_page(&ytm::artist(api, &id, auth).await?))) })
            .await,
        "track" => {
            let found = engine().run(async move { ytm::song(api, &id, auth).await }).await?;
            Ok(Page::Track(convert::track(&found.ok_or("no such song")?)))
        }
        _ => engine()
            .run(async move { Ok(Page::List(convert::playlist(&ytm::playlist(api, &id, auth, None).await?))) })
            .await,
    }
}
/// Songs like those of `context`, or like `seed`.
pub(super) async fn radio(context: &str, seed: &str) -> Result<Vec<Track>, String> {
    let mut first = [seed, context]
        .iter()
        .find_map(|u| convert::track_id(u))
        .map(str::to_owned);
    if first.is_none() {
        first = page(&Route::item(context))
            .await?
            .playback()
            .and_then(|(_, _, ts)| ts.first())
            .and_then(|t| convert::track_id(&t.uri))
            .map(str::to_owned);
    }
    engine().radio(&first.ok_or("nothing to start from")?, 50).await
}

impl Desk {
    pub fn mix_tracks(&mut self, ctx: &mut Context, tracks: &[Track]) {
        let mut seen: HashSet<_> = self
            .extra
            .youtube_links
            .iter()
            .map(|(_, url)| url.clone())
            .collect();
        let before = self.extra.youtube_links.len();
        for t in tracks.iter().filter(|t| is_track(&t.uri)) {
            let url = web_link(&t.uri);
            if seen.insert(url.clone()) {
                self.v.mix.learn(&url, t);
                self.extra
                    .youtube_links
                    .push((format!("{} · {}", t.title, t.artist_names), url));
            }
        }
        let added = self.extra.youtube_links.len() - before;
        if added > 0 {
            self.v.mix.keep();
            self.save();
        }
        ctx.toast(Some(Icon::Music), tf("Mi mezcla · {added} nuevas", &[("added", &added.to_string())]));
    }

    // --------------------------------------------------------------- account

    pub fn youtube_account(&mut self, ui: &mut Ui) {
        let linked = self.linked();
        let name = self.extra.youtube_me.as_ref().map(|m| m.0.clone()).filter(|n| linked && !n.is_empty());
        let status = if self.v.youtube_busy {
            "Entra en la ventana de Google; se cerrará sola"
        } else if !linked {
            "Une tus playlists y favoritas con las de Spotify"
        } else if engine().lapsed() {
            "Tu sesión terminó en este aparato: entra otra vez"
        } else if engine().is_premium() {
            "YouTube Music · Premium · hasta 256 kbps"
        } else if engine().standing() == rustify_youtube::Standing::Free {
            "YouTube Music · Sin Premium · hasta 160 kbps"
        } else {
            "YouTube Music · hasta 160 kbps"
        };
        let again = linked && engine().lapsed();
        let button = match (self.v.youtube_busy, linked) {
            (true, _) => "",
            _ if again => "Iniciar sesión",
            (_, true) => tr("Sign out"),
            _ => "Iniciar sesión",
        };
        let face = self.youtube_face().filter(|_| linked);
        if self.account_card(ui, global_search::On::YouTube, name.as_deref().unwrap_or("YouTube Music"), status, face, (button, !linked || again)) {
            if linked && !again {
                engine().sign_out();
                #[cfg(target_os = "android")]
                droid::ask("forget", "");
                self.youtube_changed();
            } else {
                self.youtube_sign_in();
            }
        }
    }
    /// Google's own sign-in page, the one window that isn't the app's. The person signs in
    /// there; only the session comes back.
    pub fn youtube_sign_in(&mut self) {
        self.youtube_enter(false);
    }
    /// The same page, asking which account: Google would let the one that's here in again.
    /// This one stays until the other is in.
    pub fn youtube_other(&mut self) {
        self.youtube_enter(true);
    }
    fn youtube_enter(&mut self, other: bool) {
        #[cfg(any(windows, target_os = "macos"))]
        {
            use rustify_youtube::login::{spawn, Outcome, Site};
            if self.v.youtube_busy || crate::stays_in() {
                return;
            }
            self.v.youtube_busy = true;
            let jobs = self.jobs.clone();
            let rt = tokio::runtime::Handle::current();
            tokio::task::spawn_blocking(move || {
                if other {
                    engine().forget_page();
                }
                spawn(Site::Google, engine().login_profile(), move |outcome| {
                    rt.spawn(async move {
                        let result = match outcome {
                            Outcome::Cookie(cookie) => engine().sign_in(cookie).await.map(|_| true),
                            Outcome::Cancelled => Ok(false),
                            Outcome::Failed(e) => Err(e),
                        };
                        jobs.send(Event::YouTubeAccount(result));
                    });
                });
            });
        }
        #[cfg(target_os = "android")]
        {
            if self.v.youtube_busy {
                return;
            }
            self.v.youtube_busy = true;
            let jobs = self.jobs.clone();
            tokio::spawn(async move {
                let cookie = tokio::task::spawn_blocking(move || droid::wait(if other { "youtube-other" } else { "youtube" }, "cookie")).await.ok().flatten();
                let result = match cookie {
                    Some(cookie) => engine().sign_in(cookie).await.map(|_| true),
                    None => Ok(false),
                };
                jobs.send(Event::YouTubeAccount(result));
            });
        }
    }
    pub fn youtube_signed_in(&mut self, ctx: &mut Context, result: Result<bool, String>) {
        self.v.youtube_busy = false;
        match result {
            Ok(true) => {
                self.youtube_changed();
                ctx.show_window();
                if engine().standing() == rustify_youtube::Standing::Free {
                    ctx.toast(Some(Icon::Info), "Entraste, pero esta cuenta de YouTube no tiene Premium");
                } else {
                    ctx.toast(Some(Icon::Check), "YouTube Music vinculado");
                }
            }
            Ok(false) => (),
            #[cfg(any(windows, target_os = "macos"))]
            Err(e) if e.contains(rustify_youtube::login::NO_WEBVIEW) => {
                ctx.toast(Some(Icon::Warning), tr("Google’s sign-in window needs Microsoft Edge WebView2. Install it from Microsoft’s page and try again."));
                ctx.host_commands.push(rust_glass::context::HostCommand::OpenUrl("https://developer.microsoft.com/microsoft-edge/webview2/".into()));
            }
            Err(e) => {
                eprintln!("YouTube Music sign-in: {e}");
                // What that page remembers didn't serve: the next time it asks for the account.
                #[cfg(target_os = "android")]
                droid::ask("forget", "");
                ctx.toast(Some(Icon::Warning), tr("Couldn’t link YouTube Music. Check your connection and try again."));
            }
        }
    }
    /// Google ended this session, but its page here may still know who the person is: a new one
    /// is asked for behind, with nothing to see. Without that, it's theirs to sign in.
    pub fn youtube_renew(&mut self) {
        self.v.renewed = Some(Instant::now());
        #[cfg(target_os = "android")]
        {
            if self.v.renewing || self.v.youtube_busy || rustify_core::data::is_away() {
                return;
            }
            self.v.renewing = true;
            let jobs = self.jobs.clone();
            tokio::spawn(async move {
                let asked = tokio::task::spawn_blocking(|| droid::wait("renew", "renewed"));
                let cookie = tokio::time::timeout(Duration::from_secs(40), asked).await.ok().and_then(Result::ok).flatten();
                let back = match cookie {
                    Some(cookie) => engine().renew(cookie).await.is_ok(),
                    None => false,
                };
                jobs.send(Event::YouTubeBack(back));
            });
        }
    }
    pub fn youtube_changed(&mut self) {
        self.extra.youtube_me = None;
        self.youtube_who();
        forget_account();
        self.pages
            .retain(|r, _| !is_youtube(r.uri()) || *r == self.route);
        self.v.membership.retain(|u, _| !is_youtube(u));
        self.reload(Route::library());
        self.reload(Route::item(LIKED));
        self.renew_home();
    }

    pub fn youtube_settings(&mut self, ui: &mut Ui) {
        let header = row(ui, 48.);
        text(
            ui,
            sub(header, 0., 0., header.width() - 140., 48.),
            "Mi mezcla",
            30.,
            Weight::Bold,
            text_color(),
        );
        if self.v.show_mix
            && pill(
                ui,
                "mix-back",
                sub(header, header.width() - 139., 5., 130., 36.),
                "Biblioteca",
                Some(Icon::Folder),
                false,
            )
        {
            self.v.show_mix = false;
        }
        self.mix_tools(ui);
        if self.v.mix.editing {
            if let Some(track) = self
                .audio
                .now_playing
                .clone()
                .filter(|t| is_track(&t.uri))
            {
                if ui.link("Añadir la canción que suena").clicked {
                    self.mix_tracks(ui.ctx, &[track]);
                }
            }
            let width = ui.available_width();
            ui.add(
                TextEdit::new(&mut self.v.youtube_title)
                    .width(width)
                    .hint("Nombre de la canción o playlist"),
            );
            ui.add(
                TextEdit::new(&mut self.v.youtube_url)
                    .width(width)
                    .hint("Enlace de Spotify o YouTube Music"),
            );
            if action(ui, "Guardar enlace", Icon::Plus, true) {
                if let Some(url) =
                    canonical(&self.v.youtube_url).or_else(|| spotify_url(&self.v.youtube_url))
                {
                    let title = self.v.youtube_title.trim();
                    let label = if title.is_empty() {
                        url.clone()
                    } else {
                        title.to_owned()
                    };
                    self.extra.youtube_links.retain(|(_, link)| link != &url);
                    self.extra.youtube_links.insert(0, (label, url));
                    self.v.youtube_url.clear();
                    self.v.youtube_title.clear();
                    self.save();
                } else {
                    ui.ctx.toast(
                        Some(Icon::Warning),
                        "Usa un enlace de canción o playlist de Spotify o YouTube Music.",
                    );
                }
            }
        }
        if self.extra.youtube_links.is_empty() {
            empty(ui, Icon::Shuffle, "Tu mezcla está vacía", "En el menú de cualquier canción, elige Añadir a Mi mezcla.");
            return;
        }
        let width = ui.available_width();
        ui.add(
            TextEdit::new(&mut self.v.mix.filter)
                .width(width)
                .hint("Buscar en Mi mezcla"),
        );
        ui.add(
            Segmented::new(
                &mut self.v.mix.provider,
                &["Todo", "Spotify", "YouTube Music"],
            )
            .fit()
            .width(width),
        );
        let query = self.v.mix.filter.trim().to_lowercase();
        let mut movement = None;
        let mut remove = None;
        let mut play = None;
        let mut any = false;
        for (i, (name, link)) in self.extra.youtube_links.iter().enumerate() {
            let spotify = link.starts_with("https://open.spotify.com/");
            if (self.v.mix.provider == 1 && !spotify) || (self.v.mix.provider == 2 && spotify) {
                continue;
            }
            if !query.is_empty() && !name.to_lowercase().contains(&query) {
                continue;
            }
            any = true;
            let area = row(ui, 58.);
            if !area.intersects(&ui.clip) {
                continue;
            }
            let w = area.width() - 12.;
            let theme = css::active();
            let fill = theme
                .surface_bg
                .unwrap_or_else(|| Color::white(0.055))
                .fade(theme.surface_opacity.unwrap_or(1.));
            ui.painter().fill(sub(area, 0., 0., w, 58.), 13., fill);
            let label = if spotify { "Spotify" } else { "YouTube Music" };
            let (title, artist) = name.split_once(" · ").unwrap_or((name, ""));
            let tools = if self.v.mix.editing { 80. } else { 0. };
            let end = w - tools;
            let compact = end < 430.;
            let right = if compact { 0. } else { 143. };
            let tw = (end - right - 62.).max(40.);
            let clicked = icon(
                ui,
                ("mix-play", i),
                sub(area, 6., 9., 40., 40.),
                Icon::Play,
                label,
                false,
            );
            text(
                ui,
                sub(area, 51., 5., tw, 25.),
                title,
                15.,
                Weight::Semibold,
                text_color(),
            );
            let detail = artist.to_owned();
            let subtitle = if compact || detail.is_empty() {
                format!("{label}  {detail}")
            } else {
                detail
            };
            text(
                ui,
                sub(area, 51., 29., tw, 22.),
                &subtitle,
                13.,
                Weight::Regular,
                muted_color(),
            );
            let source_click = !compact
                && pill(
                    ui,
                    ("mix-source", i),
                    sub(area, end - 143., 11., 132., 36.),
                    label,
                    None,
                    false,
                );
            if clicked
                || source_click
                || hit(ui, ("mix-title", i), sub(area, 48., 0., tw, 56.), title)
                    .0
                    .clicked()
            {
                play = Some(i)
            }
            if self.v.mix.editing {
                if i > 0
                    && icon(
                        ui,
                        ("mix-up", i),
                        sub(area, end, 11., 34., 36.),
                        Icon::ArrowUp,
                        "Mover arriba",
                        false,
                    )
                {
                    movement = Some(i);
                }
                if icon(
                    ui,
                    ("mix-remove", i),
                    sub(area, end + 36., 11., 34., 36.),
                    Icon::Trash,
                    "Quitar de la mezcla",
                    false,
                ) {
                    remove = Some(i);
                }
            }
        }
        if !any {
            empty(ui, Icon::Search, "Nada coincide", "Cambia los filtros o el texto que buscas.");
        }
        if let Some(i) = movement {
            self.extra.youtube_links.swap(i - 1, i);
            self.save();
        }
        if let Some(index) = play {
            self.mix_play(ui.ctx, Some(index));
        }
        if let Some(i) = remove {
            self.extra.youtube_links.remove(i);
            self.save();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spotify_links() {
        let id = "4PTG3Z6ehGkBFwjybzWkR8";
        let url = format!("https://open.spotify.com/track/{id}");
        assert_eq!(
            spotify_url(&format!("spotify:track:{id}")),
            Some(url.clone())
        );
        assert_eq!(spotify_url(&format!("{url}?si=123")), Some(url));
        assert!(spotify_url("spotify:playlist:short").is_none());
        assert!(
            spotify_url("https://open.spotify.com.example.org/track/4PTG3Z6ehGkBFwjybzWkR8")
                .is_none()
        );
    }
    #[test]
    fn normalizes_shared_links() {
        assert_eq!(
            canonical("https://youtu.be/abcdefghijk?si=test").as_deref(),
            Some("https://music.youtube.com/watch?v=abcdefghijk")
        );
        assert!(canonical("https://music.youtube.com/playlist?list=PL_123").is_some());
        assert!(canonical("https://music.youtube.com.example.org/watch?v=abcdefghijk").is_none());
        assert!(canonical("https://music.youtube.com/watch?v=").is_none());
    }
    fn song(uri: &str, title: &str, artist: &str, secs: u64) -> Track {
        Track {
            uri: uri.into(),
            title: title.into(),
            artist_names: artist.into(),
            duration_ms: secs * 1000,
            ..Default::default()
        }
    }
    #[test]
    fn links_and_uris_agree() {
        for uri_ in ["youtube:track:abcdefghijk", "youtube:playlist:PL_123", "youtube:album:MPREb_x1", "youtube:artist:UCabc"] {
            assert_eq!(uri(&web_link(uri_)).as_deref(), Some(uri_));
            assert_eq!(uri(uri_).as_deref(), Some(uri_));
        }
        assert_eq!(web_link("spotify:album:abc"), "https://open.spotify.com/album/abc");
        assert!(uri("youtube:track:../x").is_none());
        assert!(uri("https://music.youtube.com.evil.org/channel/UCabc").is_none());
    }
    #[test]
    fn tells_recordings_apart() {
        let a = song("spotify:track:a", "Get Lucky (feat. Pharrell Williams)", "Daft Punk, Pharrell Williams", 248);
        assert!(same_recording(&a, &song("y", "Get Lucky", "Daft Punk", 249)));
        assert!(!same_recording(&a, &song("y", "Get Lucky (Live)", "Daft Punk", 248)));
        assert!(!same_recording(&a, &song("y", "Get Lucky", "Halestorm", 248)));
        assert!(!same_recording(&a, &song("y", "Get Lucky", "Daft Punk", 369)));
    }
    #[test]
    fn likes_join_without_repeats() {
        let dated = |mut t: Track, d: &str| {
            t.added_at = d.into();
            t
        };
        let mut page = PlaylistPage {
            tracks: vec![dated(song("s1", "Uno", "A", 100), "2026-02"), dated(song("s2", "Dos", "B", 100), "2026-01")],
            uids: vec!["1".into(), "2".into()],
            ..Default::default()
        };
        merge_likes(&mut page, vec![song("y1", "Dos", "B", 101), song("y2", "Tres", "C", 100)]);
        let uris: Vec<_> = page.tracks.iter().map(|t| t.uri.as_str()).collect();
        assert_eq!(uris, ["s1", "y2", "s2"]);
        assert_eq!((page.uids.len(), page.total_tracks), (3, 3));
        let order = playlist_sort_order(&page.tracks, PlaylistSortSetting::new(PlaylistSort::Added));
        assert_eq!(order, [0, 1, 2]);
    }
    #[test]
    fn library_joins_without_repeats() {
        let item = |uri: &str, kind, name: &str, by: &str| LibraryItem {
            uri: uri.into(),
            kind,
            name: name.into(),
            subtitle: by.into(),
            ..Default::default()
        };
        use LibraryKind::*;
        let mut lib = LibraryV3 {
            items: vec![item("s1", Artist, "Björk", ""), item("s2", Album, "Homogenic", "Björk"), item("s3", Playlist, "Mix", "You")],
            total_count: 3,
        };
        merge_library(
            &mut lib,
            vec![item("y1", Artist, "björk", ""), item("y2", Album, "Homogenic", "YouTube Music · Björk"), item("y3", Playlist, "Mix", ""), item("y4", Album, "Homogenic", "Otra")],
        );
        let uris: Vec<_> = lib.items.iter().map(|i| i.uri.as_str()).collect();
        assert_eq!(uris, ["s1", "s2", "y3", "s3", "y4"]);
    }
}
