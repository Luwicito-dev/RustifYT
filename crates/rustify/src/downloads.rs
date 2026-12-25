//! Music kept to be heard with no connection: what brings it, its page, its button on the lists
//! and its mark on the songs. What's kept, and where, is `rustify_core::offline`'s.
use super::*;
use rustify_core::offline::{self, State, Sum};
use rustify_player::twin::{self, Service};
use rustify_youtube::Standing;
use menus::Menu;
use rust_glass::paint::Painter;

/// The context of what plays from the page itself.
pub const HERE: &str = "rustify:offline";
/// Songs brought at the same time.
const AT_ONCE: usize = 2;
const GREEN: Color = Color::hex(0x4be08a);

/// What the page shows, worked out again only when something changes.
#[derive(Default)]
pub struct Downloads {
    revision: u64,
    lists: Vec<(offline::List, Sum)>,
    songs: Arc<Vec<Track>>,
    total: Sum,
    coming: Vec<Track>,
    /// Lists on their way, to say so when they're whole.
    awaited: HashSet<String>,
    down: bool,
    /// When it was last worked out: a big list downloading changes many times a second.
    seen_at: Option<Instant>,
}

/// Whether the system has any network at all. It asks nobody outside.
fn wired() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "wininet")]
        extern "system" {
            fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
        }
        let mut flags = 0;
        // SAFETY: it only writes the flags it's given.
        unsafe { InternetGetConnectedState(&mut flags, 0) != 0 }
    }
    #[cfg(not(windows))]
    !rustify_core::data::gone()
}
async fn reaches() -> bool {
    let door = tokio::net::TcpStream::connect(("music.youtube.com", 443));
    tokio::time::timeout(Duration::from_secs(5), door).await.is_ok_and(|d| d.is_ok())
}
/// Downloads wait for a network that isn't paid by the amount.
fn waits() -> bool {
    rustify_core::data::frugal()
}
/// "1.4 GB", as people say it.
pub fn weight(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000. { format!("{:.1} GB", mb / 1000.) } else { format!("{mb:.0} MB") }
}
/// A song that couldn't come now, or that nobody has.
enum Miss {
    Never,
    Later,
    /// Its turn is given back: there's no network, or it's not wanted any more.
    Back,
}

/// What stands between the account and its downloads, and asks again in case it no longer does.
pub fn why_not() -> Option<&'static str> {
    let engine = rustify_youtube::engine();
    if !engine.lapsed() && (offline::allowed() || engine.is_premium()) {
        return None;
    }
    engine.recheck();
    Some(match engine.standing() {
        Standing::Out => "Vincula tu cuenta de YouTube Music en Ajustes para descargar",
        Standing::Asking => "Comprobando tu cuenta de YouTube. La descarga empieza sola",
        Standing::Lapsed => "Tu sesión de YouTube terminó en este aparato. Entra otra vez y la descarga empieza sola",
        _ => "Tu cuenta de YouTube no tiene Premium, y sin él no deja descargar",
    })
}

/// The app is in front again.
pub static BACK: tokio::sync::Notify = tokio::sync::Notify::const_new();

impl Jobs {
    /// Looks after the network and brings what's asked for, for as long as the app is open.
    pub fn downloads(&self) {
        tokio::task::spawn_blocking(offline::tidy);
        for n in 0..AT_ONCE {
            let j = self.clone();
            tokio::spawn(async move {
                let mut seen = 0;
                let mut tried = Instant::now();
                loop {
                    if n == 0 && tried.elapsed() > Duration::from_secs(45) {
                        tried = Instant::now();
                        offline::retry_later();
                    }
                    if n == 0 {
                        if !wired() {
                            offline::network(false);
                        } else if offline::no_network() && reaches().await {
                            offline::network(true);
                        }
                    }
                    let now = offline::revision();
                    let next = (now != seen && offline::allowed() && !rustify_youtube::engine().lapsed() && !offline::no_network() && !waits()).then(offline::take).flatten();
                    let Some(t) = next else {
                        seen = if offline::no_network() || waits() || rustify_youtube::engine().lapsed() { 0 } else { now };
                        // Behind other apps nobody asks for anything new: three of these waking all
                        // the time would be for nothing. Coming back wakes them.
                        let rest = match (cfg!(target_os = "android"), rustify_core::data::is_away()) {
                            (true, true) => 20_000,
                            (true, false) => 4_000,
                            _ => 1_500,
                        };
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_millis(rest)) => (),
                            _ = BACK.notified() => (),
                        }
                        continue;
                    };
                    match j.bring(&t).await {
                        Ok(()) => j.beside(&t).await,
                        Err(Miss::Never) => offline::missed(&t.uri, true),
                        Err(Miss::Later) => offline::missed(&t.uri, false),
                        Err(Miss::Back) => {
                            offline::put_back(&t.uri);
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                    }
                    // Whatever is playing goes first.
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
            });
        }
        // Songs added to a downloaded list come by themselves.
        let j = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            loop {
                for l in offline::lists() {
                    if offline::no_network() || waits() {
                        break;
                    }
                    if let Ok(Ok(page)) = tokio::time::timeout(Duration::from_secs(40), j.read(&Route::item(&l.uri))).await {
                        follow(&page);
                    }
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
                // On a phone it's looked at when they come back to the app, not behind.
                let looked = Instant::now();
                let rest = Duration::from_secs(if cfg!(target_os = "android") { 6 * 3600 } else { 1800 });
                while let Some(left) = rest.checked_sub(looked.elapsed()) {
                    tokio::select! {
                        _ = tokio::time::sleep(left) => break,
                        _ = BACK.notified() => if looked.elapsed() > Duration::from_secs(900) { break },
                    }
                }
            }
        });
    }
    async fn bring(&self, t: &Track) -> Result<(), Miss> {
        let from = if Service::of(&t.uri) == Some(Service::YouTube) {
            t.uri.clone()
        } else {
            match twin::find(&self.api, t).await {
                Some(w) if w.exact => w.uri,
                // Only the same recording takes the place of a song.
                Some(_) => return Err(Miss::Never),
                None if twin::known(&t.uri).is_some() => return Err(Miss::Never),
                None => return Err(if reaches().await { Miss::Later } else { Miss::Back }),
            }
        };
        if offline::shared(&t.uri, &from) {
            return Ok(());
        }
        let Some(id) = from.strip_prefix(rustify_youtube::convert::TRACK) else { return Err(Miss::Never) };
        let song = t.uri.clone();
        let part = move |p: f32| {
            offline::progress(&song, p);
            offline::wanted(&song)
        };
        let got = rustify_youtube::engine().whole(id, &AudioCache::default_dir(), part).await;
        let (format, kbps, data) = match got {
            Ok(got) => got,
            // The session ended halfway: the song isn't to blame, and waits for the next one.
            Err(_) if !offline::wanted(&t.uri) || rustify_youtube::engine().lapsed() => return Err(Miss::Back),
            Err(e) => {
                eprintln!("download: {e}");
                if reaches().await {
                    return Err(Miss::Later);
                }
                offline::network(false);
                return Err(Miss::Back);
            }
        };
        let (song, copy) = (t.uri.clone(), offline::Copy { from, format, kbps, bytes: 0 });
        let kept = tokio::task::spawn_blocking(move || offline::put(&song, copy, &data)).await;
        kept.ok().and_then(Result::ok).ok_or(Miss::Later)
    }
    /// What goes with a song: its cover, small and large, and its lyrics.
    async fn beside(&self, t: &Track) {
        for size in [80, 250, 640] {
            let Some(url) = t.art.pick(size) else { break };
            if let Some(data) = self.cover_file(&url).await {
                let _ = tokio::task::spawn_blocking(move || {
                    let dir = covers::dir();
                    if covers::get(&dir, &url).is_none() {
                        covers::put(&dir, &url, &data);
                    }
                })
                .await;
            }
        }
        let _ = tokio::time::timeout(Duration::from_secs(12), words::load(&self.api, &t.uri, Some(t.clone()), |_| {})).await;
    }
}

/// A page that can be downloaded, as it's kept.
pub fn list_of(page: &Page) -> Option<offline::List> {
    Some(match page {
        Page::List(p) => offline::List { uri: p.uri.clone(), title: p.title.clone(), by: p.owner.clone(), art: p.art.clone(), album: false, tracks: p.tracks.clone() },
        Page::Album(a) => offline::List { uri: a.uri.clone(), title: a.title.clone(), by: a.artist_names.clone(), art: a.art.clone(), album: true, tracks: a.tracks.clone() },
        _ => return None,
    })
}
/// A downloaded list as its page.
pub fn page_of(l: offline::List) -> Page {
    let total_ms = l.tracks.iter().map(|t| t.duration_ms).sum();
    if l.album {
        return Page::Album(AlbumPage { uri: l.uri, title: l.title, artists: l.tracks.first().map(|t| t.artists.clone()).unwrap_or_default(), artist_names: l.by, art: l.art, tracks: l.tracks, total_ms, ..Default::default() });
    }
    Page::List(PlaylistPage { uri: l.uri, title: l.title, owner: l.by, art: l.art, total_tracks: l.tracks.len() as u64, total_ms, tracks: l.tracks, ..Default::default() })
}
/// Brings a downloaded list up to date with its page.
pub fn follow(page: &Page) {
    let Some(new) = list_of(page).filter(|l| !l.tracks.is_empty()) else { return };
    let Some(old) = offline::list(&new.uri) else { return };
    let same = old.title == new.title && old.tracks.len() == new.tracks.len() && old.tracks.iter().zip(&new.tracks).all(|(a, b)| a.uri == b.uri);
    if !same {
        offline::keep_list(new);
    }
}
/// The page of a downloaded list, for when it can't be asked for.
pub fn page(r: &Route) -> Option<Page> {
    match r {
        Route::Item(u, _) => offline::list(u).map(page_of),
        Route::Library(f) if f.is_empty() => {
            let items: Vec<LibraryItem> = offline::lists().into_iter().map(|l| LibraryItem {
                kind: if l.uri == LIKED { LibraryKind::LikedSongs } else if l.album { LibraryKind::Album } else { LibraryKind::Playlist },
                count: Some(l.tracks.len() as u64),
                name: l.title,
                subtitle: l.by,
                art: l.art,
                uri: l.uri,
                ..Default::default()
            }).collect();
            (!items.is_empty()).then(|| Page::Library(LibraryV3 { total_count: items.len() as u64, items }))
        }
        _ => None,
    }
}

/// The mark of a song that's downloaded or on its way.
fn mark(p: &mut Painter, at: Vec2, size: f32, state: State) {
    let r = size * 0.5;
    match state {
        State::Here => {
            p.fill(Rect::from_center_size(at, vec2(size, size)), Corner::Capsule, GREEN);
            p.icon(at, size * 0.72, Icon::Check, Color::hex(0x0c2a1a));
        }
        State::Coming(part) => {
            p.arc(at, r, 2., 0., std::f32::consts::TAU, Color::white(0.2), Color::white(0.2));
            p.arc(at, r, 2., -std::f32::consts::FRAC_PI_2, std::f32::consts::TAU * part.clamp(0.04, 1.), GREEN, GREEN);
        }
        State::Waiting => p.arc(at, r, 1.6, 0., std::f32::consts::TAU, Color::white(0.24), Color::white(0.24)),
        State::Never => p.icon(at, size, Icon::Close, FAINT),
        State::No => (),
    }
}
/// A ring that fills, whole and bright once everything is here.
fn ring(p: &mut Painter, at: Vec2, r: f32, w: f32, part: f32) {
    let (from, to) = (GREEN, accent_color());
    p.arc(at, r, w, 0., std::f32::consts::TAU, Color::white(0.12), Color::white(0.12));
    if part > 0.002 {
        p.arc(at, r, w, -std::f32::consts::FRAC_PI_2, std::f32::consts::TAU * part.min(1.), from, if part >= 1. { from } else { to });
    }
}
/// "32 de 40  ·  210 MB"
fn count(s: &Sum) -> String {
    let n = |n: usize| n.to_string();
    let songs = if s.whole() { tf("{count} canciones", &[("count", &n(s.here))]) } else { tf("{here} de {all}", &[("here", &n(s.here)), ("all", &n(s.all))]) };
    if s.bytes > 0 { format!("{songs}  ·  {}", weight(s.bytes)) } else { songs }
}

impl Desk {
    pub fn downloads_tick(&mut self, ctx: &mut Context) {
        // A session that ended comes back by itself if it can, before anybody misses it.
        if rustify_youtube::engine().lapsed() && !offline::no_network() && self.v.renewed.is_none_or(|at| at.elapsed() > Duration::from_secs(1800)) {
            self.youtube_renew();
        }
        let down = offline::no_network();
        if down != self.v.downloads.down {
            self.v.downloads.down = down;
            let (icon, said) = if down { (Icon::Wifi, "Sin conexión: suena lo que tienes descargado") } else { (Icon::Check, "La conexión ha vuelto") };
            ctx.toast(Some(icon), said);
            if !down {
                // What couldn't be opened meanwhile.
                self.errors.clear();
                let here = self.route.clone();
                self.ensure(&here);
            }
        }
        let now = offline::revision();
        let soon = self.v.downloads.seen_at.is_some_and(|at| at.elapsed() < Duration::from_secs(1));
        if now == self.v.downloads.revision || soon {
            if soon || !self.v.downloads.coming.is_empty() {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
            return;
        }
        let d = &mut self.v.downloads;
        d.revision = now;
        d.seen_at = Some(Instant::now());
        d.lists = offline::lists().into_iter().map(|l| { let s = offline::sum(&l.tracks); (l, s) }).collect();
        d.songs = Arc::new(offline::all_here());
        d.total = offline::total();
        d.coming.clear();
        let singles = offline::songs();
        for t in singles.iter().chain(d.lists.iter().flat_map(|(l, _)| &l.tracks)) {
            if matches!(offline::state(&t.uri), State::Coming(_)) && !d.coming.iter().any(|x| x.uri == t.uri) {
                d.coming.push(t.clone());
            }
        }
        let mut done = Vec::new();
        for (l, s) in &d.lists {
            if !s.whole() {
                d.awaited.insert(l.uri.clone());
            } else if d.awaited.remove(&l.uri) {
                done.push(l.title.clone());
            }
        }
        for name in done {
            ctx.toast(Some(Icon::Check), tf("«{name}» ya está descargada", &[("name", &name)]));
        }
        ctx.request_repaint();
    }
    /// What to say of something asked for, or nothing when it just starts.
    /// Nobody is taken out of here for it: it's noted, and the page of downloads has what's
    /// missing, for whoever wants to press it.
    pub fn may_download(&mut self) -> &'static str {
        let Some(why) = why_not() else { return "" };
        match rustify_youtube::engine().standing() {
            // Still asking: it starts by itself.
            Standing::Asking => why,
            standing => {
                if standing == Standing::Lapsed {
                    self.youtube_renew();
                }
                self.v.expanded = false;
                self.go(Route::Downloads);
                match standing {
                    Standing::Out => "Apuntada. Se descarga en cuanto vincules YouTube Music",
                    Standing::Lapsed => "Apuntada. Se descarga en cuanto tu sesión de YouTube vuelva",
                    _ => "Apuntada. Esta cuenta de YouTube no tiene Premium: entra con la que sí lo tiene",
                }
            }
        }
    }
    pub fn download_list(&mut self, ctx: &mut Context, uri: &str) {
        if offline::has_list(uri) {
            self.popup(ctx, Menu::Drop(uri.to_owned()));
            return;
        }
        let note = self.may_download();
        if !note.is_empty() {
            ctx.toast(Some(Icon::Info), note);
        }
        match self.pages.get(&Route::item(uri)).and_then(|p| list_of(p)).filter(|l| !l.tracks.is_empty()) {
            Some(l) => {
                if note.is_empty() {
                    ctx.toast(Some(Icon::Download), tf("Descargando «{name}» a la máxima calidad", &[("name", &l.title)]));
                }
                offline::keep_list(l);
            }
            // Its songs aren't known yet: they're asked for first.
            None => {
                let (j, r) = (self.jobs.clone(), Route::item(uri));
                if note.is_empty() {
                    ctx.toast(Some(Icon::Download), "Preparando la descarga…");
                }
                tokio::spawn(async move {
                    match j.read(&r).await.ok().and_then(|p| list_of(&p)).filter(|l| !l.tracks.is_empty()) {
                        Some(l) => offline::keep_list(l),
                        None => j.send(Event::Failed("No se pudo leer la playlist")),
                    }
                });
            }
        }
    }
    pub fn download_song(&mut self, ctx: &mut Context, t: &Track) {
        if offline::state(&t.uri) != State::No {
            let gone = offline::drop_song(&t.uri);
            ctx.toast(Some(if gone { Icon::Trash } else { Icon::Info }), if gone { "Quitada de las descargas" } else { "Es de una playlist descargada: quita la playlist" });
        } else {
            let note = self.may_download();
            offline::keep_song(t);
            if note.is_empty() {
                ctx.toast(Some(Icon::Download), "Se descarga a la máxima calidad");
            } else {
                ctx.toast(Some(Icon::Info), note);
            }
        }
    }
    /// The mark of a song in a row, and how much room it takes from what follows.
    pub fn download_mark(&self, ui: &mut Ui, at: Vec2, uri: &str) -> f32 {
        let state = offline::state(uri);
        if state == State::No {
            return 0.;
        }
        mark(&mut ui.painter(), at + vec2(6.5, 0.), 13., state);
        19.
    }
    /// The button of a list: an arrow, its ring while it comes, and a check when it's here.
    pub fn download_button(&mut self, ui: &mut Ui, key: impl std::hash::Hash, a: Rect, uri: &str, ts: &[Track]) {
        let kept = offline::has_list(uri);
        let sum = if kept { self.v.downloads.lists.iter().find(|(l, _)| l.uri == uri).map_or_else(|| offline::sum(ts), |(_, s)| *s) } else { Sum::default() };
        let whole = kept && sum.whole();
        let label = match (kept, whole) {
            (false, _) => "Descargar para oírla sin conexión",
            (true, false) => "Descargando  ·  púlsalo para quitarla",
            (true, true) => "Descargada  ·  púlsalo para quitarla",
        };
        let (r, h) = hit(ui, key, a, label);
        let on = ui.ctx.animate_bool(r.id.with("on"), kept, Tuning::SMOOTH).clamp(0., 1.);
        let done = ui.ctx.animate_bool(r.id.with("done"), whole, Tuning::BOUNCY);
        let part = ui.ctx.animate(r.id.with("part"), sum.part(), Tuning::SMOOTH);
        let d = press(ui, &r);
        let mut p = ui.painter();
        p.fill(a.shrink(d * 2.), Corner::Capsule, Color::white(h * 0.1));
        if on > 0.01 {
            ring(&mut p, a.center(), 16., 2.2, part * on);
        }
        let c = muted_color().lerp(text_color(), h).lerp(GREEN, on);
        p.icon(a.center(), (21. - 5. * on) * (1. + 0.12 * done * (1. - done)), if whole { Icon::Check } else { Icon::Download }, c);
        if r.hovered {
            tooltip(ui.ctx, r.id, a, label);
        }
        if r.clicked() {
            // What didn't come gets another turn; a list that's kept asks before going.
            if kept {
                offline::again();
            }
            self.download_list(ui.ctx, uri);
        }
    }

    pub fn downloads_page(&mut self, ui: &mut Ui) {
        title(ui, "Sin conexión");
        para(ui, "Tu música guardada a la máxima calidad de tu cuenta. Suena aunque no haya internet.");
        ui.space(4.);
        self.downloads_hero(ui);
        let lists: Vec<(LibraryItem, Sum)> = self.v.downloads.lists.iter().map(|(l, s)| (LibraryItem {
            uri: l.uri.clone(), name: l.title.clone(), art: l.art.clone(), subtitle: l.by.clone(),
            kind: if l.uri == LIKED { LibraryKind::LikedSongs } else if l.album { LibraryKind::Album } else { LibraryKind::Playlist },
            ..Default::default()
        }, *s)).collect();
        let w = ui.available_width();
        let cols = ((w + 14.) / 290.).floor().clamp(1., 4.) as usize;
        if !lists.is_empty() {
            ui.space(8.);
            heading(ui, "Playlists y álbumes");
            self.download_cards(ui, &lists, cols, true);
        }
        // Only whole rows of what could be next.
        let mut more: Vec<LibraryItem> = Vec::new();
        if !offline::has_list(LIKED) {
            more.push(LibraryItem { uri: LIKED.into(), name: tr("Liked Songs").into(), kind: LibraryKind::LikedSongs, art: ImageSet { sources: Vec::new() }, ..Default::default() });
        }
        more.extend(self.library().iter().filter(|i| matches!(i.kind, LibraryKind::Playlist | LibraryKind::Album) && i.uri != LIKED && !i.uri.ends_with(rustify_core::catalog::YOUR_EPISODES_PLAYLIST_ID) && !offline::has_list(&i.uri)).cloned());
        let rows = (more.len() / cols).min(2);
        more.truncate(if rows == 0 { more.len() } else { rows * cols });
        if !more.is_empty() && !offline::no_network() {
            ui.space(8.);
            heading(ui, "Para llevarte contigo");
            let more: Vec<_> = more.into_iter().map(|i| (i, Sum::default())).collect();
            self.download_cards(ui, &more, cols, false);
        }
        let songs = self.v.downloads.songs.clone();
        if !songs.is_empty() {
            ui.space(8.);
            heading(ui, "Canciones descargadas");
            self.tracks(ui, "Sin conexión", HERE, &songs, None, None, None);
        }
    }
    fn downloads_hero(&mut self, ui: &mut Ui) {
        let (total, songs, coming) = (self.v.downloads.total, self.v.downloads.songs.clone(), self.v.downloads.coming.clone());
        let premium = offline::allowed() && !rustify_youtube::engine().lapsed();
        let standing = if premium { Standing::Premium } else { rustify_youtube::engine().standing() };
        #[cfg(test)]
        let standing = if standing == Standing::Out && self.linked() { Standing::Free } else { standing };
        let full = total.whole();
        let head = match (premium, total.all) {
            (false, n) if n == 0 || standing != Standing::Asking => tr(match standing {
                Standing::Asking => "Comprobando tu cuenta de YouTube…",
                Standing::Out => "Falta tu cuenta de YouTube Music",
                Standing::Lapsed => "Tu sesión de YouTube terminó",
                // Which one it is: people have several, and this may not be the one they think.
                _ if self.extra.youtube_me.as_ref().is_some_and(|m| !m.0.is_empty()) => "«{name}» no tiene Premium",
                _ => "Tu cuenta de YouTube no tiene Premium",
            })
            .replace("{name}", self.extra.youtube_me.as_ref().map_or("", |m| &m.0)),
            (_, 0) => tr("Aún no tienes nada descargado").to_owned(),
            (_, n) if full => tf("{count} canciones", &[("count", &n.saturating_sub(total.never).to_string())]),
            _ => tf("{here} de {all} canciones", &[("here", &total.here.to_string()), ("all", &total.all.to_string())]),
        };
        let about = if standing == Standing::Asking {
            tr("En cuanto responda, las descargas siguen solas.").to_owned()
        } else if standing == Standing::Lapsed {
            tr("Tu Premium sigue ahí. Entra otra vez en este aparato y todo continúa solo.").to_owned()
        } else if !premium {
            tr(if standing == Standing::Out {
                "Vincula esa cuenta. Las canciones de Spotify se guardan con su copia de allí."
            } else {
                "Es la cuenta de YouTube de este aparato. Entra con la que tiene Premium y lo apuntado empieza solo."
            })
            .to_owned()
        } else if total.all == 0 {
            tr("Elige una playlist de aquí abajo, o pulsa la flecha en cualquier playlist, álbum o canción.").to_owned()
        } else if offline::paused() {
            format!("{}  ·  {}", weight(total.bytes), tr("Descargas en pausa"))
        } else if waits() && !full {
            format!("{}  ·  {}", weight(total.bytes), tr("Esperan al wifi para no gastar tus datos"))
        } else if offline::no_network() {
            format!("{}  ·  {}", weight(total.bytes), tr("Seguirán cuando vuelva la conexión"))
        } else if let Some(t) = coming.first() {
            format!("{}  ·  {} — {}", weight(total.bytes), t.title, t.artist_names)
        } else {
            let best = songs.iter().filter_map(|t| offline::copy(&t.uri)).map(|c| c.kbps).max().unwrap_or(256);
            format!("{}  ·  {}", weight(total.bytes), tf("Hasta {kbps} kbps", &[("kbps", &best.to_string())]))
        };
        // What can be done now.
        let mut can: Vec<(&str, String, Icon, bool)> = Vec::new();
        let paused = offline::paused();
        match standing {
            Standing::Asking => (),
            Standing::Out | Standing::Lapsed => can.push(("downloads-enter", "Iniciar sesión".into(), Icon::User, true)),
            _ if !premium => {
                can.push(("downloads-other", "Entrar con otra cuenta".into(), Icon::User, true));
                can.push(("downloads-ask", "Comprobar otra vez".into(), Icon::Repeat, false));
            }
            _ => {
                if !songs.is_empty() {
                    can.push(("downloads-play", "Escuchar todo".into(), Icon::Play, true));
                }
                if total.all > 0 && !full {
                    can.push(("downloads-pause", if paused { "Seguir descargando" } else { "Pausar" }.into(), if paused { Icon::Download } else { Icon::Pause }, false));
                }
                if total.never > 0 {
                    can.push(("downloads-again", tf("Reintentar {count}", &[("count", &total.never.to_string())]), Icon::Repeat, false));
                }
                if total.all > 0 {
                    can.push(("downloads-clear", "Quitar todas".into(), Icon::Trash, false));
                }
            }
        }
        // Everything is said and can be pressed however narrow it is: what doesn't fit goes on
        // in the next line, never away.
        let slim = self.v.phone;
        let (wide, ring_at, r) = (ui.available_width(), if slim { 56. } else { 84. }, if slim { 36. } else { 52. });
        let x = if slim { 110. } else { 158. };
        let w = wide - x - 18.;
        let title = ui.layout_text(&head, &TextStyle::new(if slim { 20. } else { 24. }).weight(Weight::Bold).wrap(w));
        let said = ui.layout_text(&about, &TextStyle::new(if slim { 13.5 } else { 14. }).wrap(w));
        let words = title.size.y + 5. + said.size.y;
        let first = if slim { 18. } else { x };
        let mut spots = Vec::new();
        let (mut at, mut line) = (first, 0.);
        for (_, label, ..) in &can {
            let long = ui.ctx.measure(i18n::literal(label).unwrap_or(label), 14., Weight::Semibold).x + 51.;
            if at > first && at + long > wide - 14. {
                (at, line) = (first, line + 48.);
            }
            spots.push((at, line, long));
            at += long + 9.;
        }
        let buttons = if can.is_empty() { 0. } else { line + 40. };
        let tall = if slim {
            18. + words.max(r * 2. + 8.) + if buttons > 0. { 16. + buttons } else { 0. } + 18.
        } else {
            (words + if buttons > 0. { 16. + buttons } else { 0. } + 44.).max(168.)
        };
        let a = row(ui, tall);
        surface(ui, a, 26., 0.35);
        let top = if slim { 18. + (r * 2. + 8. - words).max(0.) * 0.5 } else { (tall - words - if buttons > 0. { 16. + buttons } else { 0. }) * 0.5 };
        let mid = vec2(a.left() + ring_at, if slim { a.top() + 18. + words.max(r * 2. + 8.) * 0.5 } else { a.center().y });
        let part = ui.ctx.animate(ui.make_id("downloads-part"), if total.all == 0 { 0. } else { total.part() }, Tuning::SMOOTH);
        let mut p = ui.painter();
        p.shadow(Rect::from_center_size(mid, vec2(70., 70.)), Corner::Capsule, 30., GREEN.lerp(accent_color(), 1. - part).fade(0.28));
        ring(&mut p, mid, r, if slim { 5.5 } else { 7. }, part);
        p.icon(mid - vec2(0., if total.all > 0 { if slim { 9. } else { 11. } } else { 0. }), if slim { 22. } else { 30. }, if full { Icon::Check } else { Icon::Download }, WHITE);
        p.text(vec2(a.left() + x, a.top() + top), &title, WHITE);
        p.text(vec2(a.left() + x, a.top() + top + title.size.y + 5.), &said, MUTED);
        drop(p);
        if total.all > 0 {
            center(ui, Rect::from_center_size(mid + vec2(0., if slim { 12. } else { 17. }), vec2(80., 20.)), &format!("{:.0} %", part * 100.), if slim { 12. } else { 14. }, Weight::Bold, WHITE);
        }
        let low = if slim { 18. + words.max(r * 2. + 8.) } else { top + words } + 16.;
        for ((key, label, icon, on), (at, line, long)) in can.iter().zip(spots) {
            if !pill(ui, *key, sub(a, at, low + line, long, 40.), label, Some(*icon), *on) {
                continue;
            }
            match *key {
                "downloads-enter" => self.youtube_sign_in(),
                "downloads-ask" => rustify_youtube::engine().recheck(),
                "downloads-other" => self.youtube_other(),
                "downloads-play" => self.start("Sin conexión", HERE, &songs, 0),
                "downloads-pause" => offline::pause(!paused),
                "downloads-again" => offline::again(),
                _ => self.popup(ui.ctx, Menu::Drop(String::new())),
            }
        }
    }
    fn download_cards(&mut self, ui: &mut Ui, items: &[(LibraryItem, Sum)], cols: usize, kept: bool) {
        const GAP: f32 = 14.;
        const TALL: f32 = 78.;
        let w = (ui.available_width() - GAP * (cols - 1) as f32) / cols as f32;
        // The last row is filled, so that none stays alone.
        let rows = items.len().div_ceil(cols);
        let area = row(ui, rows as f32 * (TALL + GAP) - GAP);
        for (n, (item, sum)) in items.iter().enumerate() {
            let last = n / cols == rows - 1;
            let left = items.len() - (rows - 1) * cols;
            let (w, x) = if last && left < cols {
                let w = (ui.available_width() - GAP * (left - 1) as f32) / left as f32;
                (w, (w + GAP) * (n % cols) as f32)
            } else {
                (w, (w + GAP) * (n % cols) as f32)
            };
            let b = sub(area, x, (n / cols) as f32 * (TALL + GAP), w, TALL);
            if !b.intersects(&ui.clip) {
                continue;
            }
            let (r, h) = hit(ui, ("download-card", kept, &item.uri), b, &item.name);
            surface(ui, b, 18., 0.1 + 0.5 * h);
            let art = sub(b, 9., 9., 60., 60.);
            if item.kind == LibraryKind::LikedSongs && item.art.sources.is_empty() {
                let mut p = ui.painter();
                p.gradient(art, 13., Color::hex(0xff5fa8), Color::hex(0x8a5cff), vec2(1., 1.));
                p.icon(art.center(), 26., Icon::Heart, WHITE);
            } else {
                self.cover(ui, art, &item.art, false, Icon::Music);
            }
            text(ui, sub(b, 82., 15., w - 140., 25.), &item.name, 15.5, Weight::Semibold, WHITE);
            let detail = if kept { count(sum) } else if item.kind == LibraryKind::Album { tr("Album").to_owned() } else { tr("Playlist").to_owned() };
            text(ui, sub(b, 82., 39., w - 140., 22.), &detail, 13., Weight::Regular, MUTED);
            self.v.right_targets.push((b, Menu::library_item(item)));
            let at = sub(b, w - 52., 19., 40., 40.);
            self.download_button(ui, ("download-card-button", kept, &item.uri), at, &item.uri, &[]);
            if r.secondary_clicked {
                self.popup(ui.ctx, Menu::library_item(item));
            } else if r.clicked() {
                self.go(Route::item(&item.uri));
            }
        }
    }
}

#[test]
fn a_list_comes_back_as_its_page() {
    let t = Track { uri: "spotify:track:a".into(), duration_ms: 1000, playable: true, ..Default::default() };
    for album in [false, true] {
        let l = offline::List { uri: "spotify:album:x".into(), title: "Uno".into(), by: "Ella".into(), album, tracks: vec![t.clone()], ..Default::default() };
        let back = list_of(&page_of(l.clone())).unwrap();
        assert_eq!((back.uri, back.title, back.by, back.album, back.tracks.len()), (l.uri, l.title, l.by, album, 1));
    }
    assert_eq!((weight(84_400_000), weight(1_440_000_000)), ("84 MB".into(), "1.4 GB".into()));
}
