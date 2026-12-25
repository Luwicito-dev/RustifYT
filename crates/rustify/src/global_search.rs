//! The search page's songs: Spotify's and YouTube Music's in one list, as each answers.
use super::*;
use rustify_core::same;
use rustify_youtube::{convert, engine, model, ytm};
use youtube::{normalized, same_recording};

/// A song or video YouTube Music found.
#[derive(Clone)]
struct Found {
    track: Track,
    video: bool,
}
impl Found {
    fn new(t: &model::Track) -> Self {
        Self {
            track: convert::track(t),
            video: t.has_video(),
        }
    }
    /// A channel's own upload names the artist in the title: "Artist - Title".
    fn matches(&self, t: &Track) -> bool {
        if same_recording(t, &self.track) {
            return true;
        }
        let title = &self.track.title;
        let Some((credit, name)) = title
            .split_once(" - ")
            .or_else(|| title.split_once(" – "))
            .filter(|_| self.video)
        else {
            return false;
        };
        let named = Track {
            title: name.into(),
            artist_names: credit.into(),
            duration_ms: self.track.duration_ms,
            ..Default::default()
        };
        same_recording(t, &named)
    }
}
#[derive(Clone, Default)]
struct Cards {
    artists: Vec<Card>,
    albums: Vec<Card>,
    playlists: Vec<Card>,
}
enum Part {
    Songs(Result<Vec<Found>, String>),
    Videos(Result<Vec<Found>, String>),
    Cards(Result<(Cards, Option<ytm::Spelling>), String>),
    /// Other searches that begin like this one.
    Words(Vec<String>),
}
/// One recording: what either service, or both, have of it.
#[derive(Clone, Default)]
pub(crate) struct Row {
    spotify: Option<Track>,
    youtube: Option<Track>,
}
/// Which services have something, for its logo.
#[derive(Clone, Copy, PartialEq)]
pub enum On {
    Spotify,
    YouTube,
    Both,
}

#[derive(Clone, Default)]
struct Answer {
    songs: Vec<Found>,
    videos: Vec<Found>,
    cards: Cards,
    words: Vec<String>,
    spelling: Option<ytm::Spelling>,
}
type Merged = (usize, usize, Arc<Vec<Card>>);
#[derive(Default)]
pub struct GlobalSearch {
    query: String,
    rx: Option<mpsc::Receiver<Part>>,
    waiting: usize,
    error: Option<String>,
    answer: Answer,
    /// Changes with each part that arrives.
    version: u64,
    /// The last searches, whose results are there again at once.
    past: Vec<(String, Answer)>,
    pub(crate) rows: Arc<Vec<Row>>,
    rows_for: (u64, usize, String),
    cards: HashMap<SearchGroup, Merged>,
    twins: HashSet<String>,
    expanded: bool,
    /// The first song of the results, made ready.
    ready: String,
}
impl Desk {
    #[cfg(test)]
    pub fn results_ready(&self) -> bool {
        !self.v.global_search.query.is_empty() && self.v.global_search.rx.is_none()
    }
    #[cfg(test)]
    pub fn pretend_found(&mut self, query: &str, songs: Vec<Track>, words: &[&str], meant: Option<&str>) {
        self.v.global_search = GlobalSearch {
            query: query.into(),
            version: 1,
            answer: Answer {
                songs: songs.into_iter().map(|track| Found { track, video: false }).collect(),
                words: words.iter().map(|w| w.to_string()).collect(),
                spelling: meant.map(|w| ytm::Spelling::DidYouMean(w.into())),
                ..Default::default()
            },
            ..Default::default()
        };
    }
    #[cfg(test)]
    pub fn found_pair(&self) -> Option<(Track, Track)> {
        let rows = &self.v.global_search.rows;
        rows.iter().find_map(|r| r.spotify.clone().zip(r.youtube.clone()))
    }
    pub fn poll_global_search(&mut self, ctx: &mut Context) {
        let state = &mut self.v.global_search;
        let q = match &self.route {
            Route::Search(q) => q.trim(),
            _ => "",
        };
        if state.query != q {
            let past = std::mem::take(&mut state.past);
            *state = GlobalSearch {
                query: q.to_owned(),
                past,
                version: state.version + 1,
                ..Default::default()
            };
            if q.is_empty() {
                return;
            }
            if let Some((_, answer)) = state.past.iter().find(|(p, _)| p == q) {
                state.answer = answer.clone();
                return;
            }
            let (tx, rx) = mpsc::channel();
            state.rx = Some(rx);
            state.waiting = 4;
            let auth = engine().signed_in();
            let api = engine().api();
            let found = |list: Vec<model::Track>| {
                list.iter().filter(|t| !t.id.is_empty()).map(Found::new).collect::<Vec<_>>()
            };
            let (query, out) = (q.to_owned(), tx.clone());
            tokio::spawn(async move {
                let typed = query.clone();
                let list = engine().run(async move { ytm::search_songs(api, &query, auth).await });
                let mut list = list.await.map(found);
                // "yuru yuru samba" is "ゆるゆるSAMBA", which nobody finds in Latin letters.
                let read = same::reading(&typed);
                let named = |f: &Found| same::reading(&f.track.title).contains(&read);
                if let Some(kana) = same::in_kana(&typed).filter(|_| read.len() > 3 && !list.as_ref().is_ok_and(|l| l.iter().any(named))) {
                    let more = engine().run(async move { ytm::search_songs(api, &kana, auth).await }).await;
                    if let (Ok(l), Ok(more)) = (&mut list, more) {
                        l.splice(..0, found(more).into_iter().filter(named));
                    }
                }
                let _ = out.send(Part::Songs(list));
            });
            let (query, out) = (q.to_owned(), tx.clone());
            tokio::spawn(async move {
                let list = engine().run(async move { ytm::search_videos(api, &query, auth).await });
                let _ = out.send(Part::Videos(list.await.map(found)));
            });
            let (query, out) = (q.to_owned(), tx.clone());
            tokio::spawn(async move {
                let found = engine().run(async move { ytm::suggestions(api, &query, auth).await });
                let words = found.await.map(|(w, _)| w.into_iter().map(|w| w.text).collect());
                let _ = out.send(Part::Words(words.unwrap_or_default()));
            });
            let query = q.to_owned();
            tokio::spawn(async move {
                let lead = engine().run(async move { ytm::search_lead(api, &query, auth).await });
                let _ = tx.send(Part::Cards(lead.await.map(|l| {
                    let cards = Cards {
                        artists: convert::cards(&l.artists),
                        albums: convert::cards(&l.albums),
                        playlists: convert::cards(&l.playlists),
                    };
                    (cards, l.spelling)
                })));
            });
        }
        let Some(rx) = &state.rx else { return };
        while let Ok(part) = rx.try_recv() {
            state.waiting = state.waiting.saturating_sub(1);
            state.version += 1;
            let failed = match part {
                Part::Songs(Ok(list)) => {
                    state.answer.songs = list;
                    None
                }
                Part::Videos(Ok(list)) => {
                    state.answer.videos = list;
                    None
                }
                Part::Words(words) => {
                    state.answer.words = words;
                    None
                }
                Part::Cards(Ok((cards, spelling))) => {
                    state.answer.cards = cards;
                    state.answer.spelling = spelling;
                    None
                }
                Part::Songs(Err(e)) | Part::Videos(Err(e)) | Part::Cards(Err(e)) => Some(e),
            };
            if failed.is_some() {
                state.error = failed;
            }
        }
        if state.waiting > 0 {
            ctx.request_repaint_after(Duration::from_millis(35));
            return;
        }
        state.rx = None;
        if state.error.is_none() {
            state.past.push((state.query.clone(), state.answer.clone()));
            if state.past.len() > 24 {
                state.past.remove(0);
            }
        }
    }
    pub fn search_words(&self) -> &[String] {
        &self.v.global_search.answer.words
    }
    /// The words YouTube Music thinks were meant, and whether it already looked for them.
    pub fn search_spelling(&self) -> Option<(String, bool)> {
        self.v.global_search.answer.spelling.as_ref().map(|s| match s {
            ytm::Spelling::ShowingFor(w) => (w.clone(), true),
            ytm::Spelling::DidYouMean(w) => (w.clone(), false),
        })
    }
    /// Plays the first of what was found.
    pub fn play_first(&mut self, ctx: &mut Context) -> bool {
        let first = self.v.global_search.rows.first().cloned();
        let Some(row) = first.filter(|_| self.v.global_search.query == self.v.query.trim()) else { return false };
        let best = if self.youtube_better() { row.youtube.or(row.spotify) } else { row.spotify.or(row.youtube) };
        if let Some(t) = &best {
            self.play_found(ctx, t);
        }
        best.is_some()
    }
    /// A group of Spotify's cards with YouTube's among them, one after every two. The
    /// ones both have show once.
    pub fn merged_cards(&mut self, group: SearchGroup, spotify: &[Card]) -> Arc<Vec<Card>> {
        let state = &mut self.v.global_search;
        let ours = match group {
            SearchGroup::Artists => &state.answer.cards.artists,
            SearchGroup::Albums => &state.answer.cards.albums,
            SearchGroup::Playlists => &state.answer.cards.playlists,
            _ => return Arc::new(spotify.to_vec()),
        };
        if let Some((a, b, list)) = state.cards.get(&group) {
            if (*a, *b) == (spotify.len(), ours.len()) {
                return list.clone();
            }
        }
        let mut fresh = Vec::new();
        for c in ours {
            let twin = spotify.iter().find(|s| {
                normalized(&s.title) == normalized(&c.title)
                    && match group {
                        SearchGroup::Artists => true,
                        SearchGroup::Albums => {
                            let (a, b) = (normalized(&s.subtitle), normalized(&c.subtitle));
                            // "Album • Björk • 1997" and "1997 • Björk" name the same artist.
                            s.subtitle
                                .split(['•', '·', ','])
                                .map(normalized)
                                .any(|p| p.chars().any(char::is_alphabetic) && b.contains(&p))
                                || (!a.is_empty() && b.contains(&a))
                        }
                        _ => false,
                    }
            });
            match twin {
                Some(s) => {
                    state.twins.insert(s.uri.clone());
                }
                None => fresh.push(c.clone()),
            }
        }
        let count = ours.len();
        let mut fresh = fresh.into_iter();
        let mut list = Vec::with_capacity(spotify.len() + fresh.len());
        for pair in spotify.chunks(2) {
            list.extend_from_slice(pair);
            list.extend(fresh.next());
        }
        list.extend(fresh);
        let list = Arc::new(list);
        state.cards.insert(group, (spotify.len(), count, list.clone()));
        list
    }
    /// Where a search result can be heard.
    pub fn found_on(&self, uri: &str) -> Option<On> {
        if !matches!(self.route, Route::Search(_)) && !(matches!(self.route, Route::Home(_)) && self.linked()) {
            None
        } else if youtube::is_youtube(uri) {
            Some(On::YouTube)
        } else if self.v.global_search.twins.contains(uri) {
            Some(On::Both)
        } else {
            uri.starts_with("spotify:").then_some(On::Spotify)
        }
    }
    fn play_found(&mut self, ctx: &mut Context, t: &Track) {
        if self.current(&t.uri) {
            self.toggle();
        } else if self.track_blocked(t) {
            ctx.toast(Some(Icon::Warning), tr("This artist is blocked."));
        } else {
            let q = self.v.global_search.query.clone();
            self.extra.remember(&q);
            self.remember_history(recent_item_from_track(t));
            self.single(t);
        }
    }
}

/// What a title says when it isn't the song itself, left for last unless it's asked for.
const COPIES: [&str; 8] = ["karaoke", "madepopular", "madefamous", "inthestyleof", "originallyperformed", "tributeto", "vocalversion", "instrumental"];
fn merge(tracks: &[Track], songs: &[Found], videos: &[Found], query: &str, own: &HashSet<String>) -> Vec<Row> {
    let mut rows: Vec<(usize, bool, Row)> = tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let row = Row {
                spotify: Some(t.clone()),
                youtube: None,
            };
            (i, false, row)
        })
        .collect();
    let mut place = 0;
    for f in songs.iter().chain(videos) {
        if let Some((_, _, row)) = rows
            .iter_mut()
            .find(|(_, _, r)| r.spotify.as_ref().is_some_and(|t| f.matches(t)))
        {
            row.youtube.get_or_insert_with(|| f.track.clone());
            continue;
        }
        // The video of a song that's there already.
        if f.video
            && rows
                .iter()
                .any(|(_, _, r)| r.youtube.as_ref().is_some_and(|t| f.matches(t)))
        {
            continue;
        }
        let row = Row {
            spotify: None,
            youtube: Some(f.track.clone()),
        };
        rows.push((place, f.video, row));
        place += 1;
    }
    let q = normalized(query);
    let read = same::reading(query);
    let words: Vec<String> = query
        .split_whitespace()
        .map(normalized)
        .filter(|w| !w.is_empty())
        .collect();
    rows.sort_by_cached_key(|(i, video, r)| {
        let (title, artist) = r
            .spotify
            .as_ref()
            .or(r.youtube.as_ref())
            .map(|t| (normalized(&t.title), normalized(&t.artist_names)))
            .unwrap_or_default();
        // Everything typed is in it, in the title or the artists.
        let whole = words.iter().all(|w| title.contains(w) || artist.contains(w));
        // Or it's called that in Japanese letters.
        let kana = !title.is_ascii() && read.len() > 3 && same::reading(&title).contains(&read);
        let whole = whole || kana;
        // Anyone can title a video like the song: only a song's own title counts.
        let exact = !video && (title == q || kana);
        // Karaokes carry the names of the song and its artist, so they'd go before it.
        let copy = COPIES.iter().any(|c| (title.contains(c) || artist.contains(c)) && !q.contains(c));
        let both = r.spotify.is_some() && r.youtube.is_some();
        // The listener's own goes before one that's called the same.
        let mine = [&r.spotify, &r.youtube].into_iter().flatten().any(|t| own.contains(&t.uri));
        (!whole, copy, !exact, !mine, !both, *video, *i, r.spotify.is_none())
    });
    rows.into_iter().map(|(_, _, r)| r).collect()
}

/// The logo of the service that has it. With both, a part of each.
pub fn logo(ui: &mut Ui, c: Vec2, on: On) {
    brand::mark(ui, c, on, 19.)
}
pub fn logo_sized(ui: &mut Ui, c: Vec2, on: On, size: f32) {
    brand::mark(ui, c, on, size)
}

impl Desk {
    pub fn mixed_results(&mut self, ui: &mut Ui, query: &str, data: Option<&SearchData>) {
        let tracks = data.map(|s| s.tracks.as_slice()).unwrap_or_default();
        let top = match data.and_then(|s| s.top.as_ref()) {
            Some(TopResult::Track(t)) if !tracks.iter().any(|v| v.uri == t.uri) => Some(t),
            _ => None,
        };
        self.finder(ui, query);
        let own = self.own_uris();
        let state = &mut self.v.global_search;
        let current = state.query == query.trim();
        let key = (state.version, tracks.len() + top.is_some() as usize, query.to_owned());
        if current && state.rows_for != key {
            let all: Vec<Track> = top.into_iter().chain(tracks).cloned().collect();
            state.rows = Arc::new(merge(&all, &state.answer.songs, &state.answer.videos, query, &own));
            state.rows_for = key;
        }
        let rows = state.rows.clone();
        let pending = !current || state.rx.is_some();
        let failed = current && !pending && state.error.is_some() && state.answer.songs.is_empty();
        let limit = if state.expanded || self.v.search_filter == 1 {
            rows.len()
        } else {
            8
        };
        if pending && state.answer.songs.is_empty() {
            para(ui, "Buscando en YouTube Music…");
        } else if failed && ui.link("YouTube Music no respondió · Reintentar").clicked {
            self.v.global_search.query.clear();
        }
        if data.is_none() && !self.errors.contains_key(&self.route) {
            para(ui, "Buscando en Spotify…");
        }
        if rows.is_empty() && !pending && data.is_some() && !failed {
            para(ui, "Sin canciones en Spotify ni YouTube Music");
        }
        let (mut hover, mut first) = (None, None);
        for (i, found) in rows.iter().take(limit).enumerate() {
            let a = row(ui, 68.);
            if !a.intersects(&ui.clip) {
                continue;
            }
            let w = a.width() - if self.v.phone { 0. } else { 10. };
            let (t, h) = (found.spotify.as_ref(), found.youtube.as_ref());
            let Some(shown) = t.or(h) else { continue };
            let best = match (t, h) {
                (Some(_), Some(video)) if self.youtube_better() => video,
                _ => shown,
            };
            if i == 0 {
                first = Some(best.clone());
            }
            let on = self.current(&best.uri) || self.current(&shown.uri);
            let title = shown.title.as_str();
            let area = sub(a, 0., 0., w - 86., 68.);
            let r = hit(ui, ("combined", i, title), area, title).0;
            ui.painter().fill(
                sub(a, 0., 0., w, 68.),
                13.,
                css::active()
                    .surface_bg
                    .unwrap_or_else(|| Color::white(if r.hovered { 0.12 } else { 0.052 })),
            );
            self.cover(ui, sub(a, 8., 8., 52., 52.), &shown.art, false, Icon::Music);
            text(
                ui,
                sub(a, 72., 7., w - 166., 25.),
                title,
                15.,
                Weight::Semibold,
                if on { accent_color() } else { text_color() },
            );
            let kind = match (t, h) {
                (Some(_), Some(_)) => On::Both,
                (Some(_), None) => On::Spotify,
                _ => On::YouTube,
            };
            // Each part of the logo plays its own service's copy.
            let mark = sub(a, 70., 33., 27., 27.);
            let (mut left, mut right) = (false, false);
            if kind == On::Both {
                let q = ui.ctx.input.pointer.unwrap_or(mark.center()) - mark.center();
                let theirs = q.x + q.y > 0.;
                let one = hit(ui, ("on-one", i), mark, if theirs { "YouTube Music" } else { "Spotify" }).0.clicked();
                (left, right) = (one && !theirs, one && theirs);
            }
            logo(ui, mark.center(), kind);
            text(
                ui,
                sub(a, 100., 33., (w - 190.).max(1.), 27.),
                &shown.artist_names,
                13.,
                Weight::Regular,
                muted_color(),
            );
            if r.hovered {
                hover = Some(best.clone());
            }
            self.v
                .right_targets
                .push((area, menus::Menu::track(best.clone(), None)));
            if r.secondary_clicked {
                self.popup(ui.ctx, menus::Menu::track(best.clone(), None));
            }
            let play = r.clicked()
                || icon(
                    ui,
                    ("mix-play-result", i),
                    sub(a, w - 83., 14., 38., 38.),
                    if on && self.audio.is_playing() {
                        Icon::Pause
                    } else {
                        Icon::Play
                    },
                    tr("Play"),
                    on,
                );
            let chosen = match (t, h) {
                (Some(t), _) if left => Some(t),
                (_, Some(h)) if right => Some(h),
                _ => play.then_some(if self.current(&shown.uri) { shown } else { best }),
            };
            if let Some(track) = chosen {
                self.play_found(ui.ctx, track);
            }
            if icon(
                ui,
                ("mix-add-result", i),
                sub(a, w - 43., 14., 38., 38.),
                Icon::Plus,
                "Añadir a Mi mezcla",
                false,
            ) {
                let both: Vec<Track> = t.into_iter().chain(h).cloned().collect();
                self.mix_tracks(ui.ctx, &both);
            }
        }
        if rows.len() > 8
            && self.v.search_filter == 0
            && ui
                .link(if self.v.global_search.expanded {
                    "Mostrar menos"
                } else {
                    "Ver todas las canciones"
                })
                .clicked
        {
            self.v.global_search.expanded = !self.v.global_search.expanded;
        }
        if let Some(t) = hover {
            self.warm(ui.ctx, &t);
        }
        // The first one is the likeliest: it waits ready.
        if let Some(t) = first.filter(|t| self.v.global_search.rx.is_none() && self.v.global_search.ready != t.uri) {
            self.v.global_search.ready.clone_from(&t.uri);
            if !cfg!(test) {
                self.player.point(&t);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn song(title: &str, artist: &str, secs: u64) -> Track {
        Track {
            uri: format!("{artist}:{title}"),
            title: title.into(),
            artist_names: artist.into(),
            duration_ms: secs * 1000,
            ..Default::default()
        }
    }
    #[test]
    fn a_song_in_japanese_letters_answers_to_its_reading() {
        let songs = [Found { track: song("ゆるゆるSAMBA", "Silence Suzuka", 227), video: false }];
        let videos = [Found { track: song("Yuru Yuru Samba full lyrics", "Someone", 95), video: true }];
        let rows = merge(&[], &songs, &videos, "yuru yuru samba", &HashSet::new());
        assert_eq!(rows[0].youtube.as_ref().unwrap().title, "ゆるゆるSAMBA");
    }
    #[test]
    fn songs_come_before_uploads_named_like_them() {
        let song = |t, a, video| Found { track: song(t, a, 200), video };
        let songs = [song("Got It", "Other", false), song("Tema", "Banda", false)];
        let videos = [song("Banda - Tema", "Someone", true)];
        let rows = merge(&[], &songs, &videos, "banda tema", &HashSet::new());
        let titles: Vec<_> = rows.iter().map(|r| r.youtube.as_ref().unwrap().title.as_str()).collect();
        assert_eq!(titles, ["Tema", "Got It"]);
        // Only a video has all of it.
        let rows = merge(&[], &songs, &[song("Vol. 1: Tema raro", "X", true)], "vol 1 tema raro", &HashSet::new());
        assert_eq!(rows[0].youtube.as_ref().unwrap().title, "Vol. 1: Tema raro");
    }
    #[test]
    fn the_song_goes_before_its_karaoke() {
        let found = |title: &str, by: &str| Found { track: song(title, by, 200), video: false };
        let songs = [found("Lights (Made Popular By Singer) [Vocal Version]", "Party"), found("Lights - Remix", "Singer")];
        let first = |q: &str| merge(&[], &songs, &[], q, &HashSet::new())[0].youtube.as_ref().unwrap().title.clone();
        assert_eq!(first("singer lights"), "Lights - Remix");
        assert!(first("singer lights vocal version").contains("Vocal"));
    }
    #[test]
    fn merges_only_same_recording() {
        let ours = song("Parachute", "Artist", 234);
        let found = |track, video| Found { track, video };
        let same = found(song("Parachute", "Artist", 234), false);
        let upload = found(song("Artist - Parachute", "Channel", 235), true);
        let live = found(song("Artist - Parachute Live", "Channel", 235), true);
        assert!(upload.matches(&ours));
        let rows = merge(&[ours.clone()], &[same], &[upload, live.clone()], "parachute", &HashSet::new());
        assert_eq!(rows.len(), 2);
        assert!(rows[0].spotify.is_some() && rows[0].youtube.is_some());
        let rows = merge(&[ours], &[live], &[], "parachute", &HashSet::new());
        assert_eq!(rows.len(), 2);
        assert!(rows[0].youtube.is_none() && rows[1].spotify.is_none());
    }
}
