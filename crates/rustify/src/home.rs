//! Home: what both services propose, as one page, and at once from the last time.
use super::*;
use rustify_core::catalog::HomeSection;
use rustify_core::same::fold;
use rustify_youtube::{convert, engine, model::ShelfKind, ytm};

#[derive(Default)]
pub struct Homes {
    spotify: Option<HomeData>,
    youtube: Vec<HomeSection>,
    /// What's chosen here for the listener, when it was looked for and the seconds until
    /// the next time.
    pub mine: Vec<Card>,
    /// By who isn't known, and most like what is.
    pub fresh: Vec<Card>,
    pub sought: Option<(Instant, u64)>,
    /// The listener's own playlists as they were last shown, the most played first.
    own: Vec<Card>,
    account: String,
    /// The page shown is from the last time the app was open.
    old: bool,
    /// How far the page is scrolled.
    pub scrolled: f32,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Kept {
    account: String,
    spotify: HomeData,
    youtube: Vec<HomeSection>,
    #[serde(default)]
    mine: Vec<Card>,
    #[serde(default)]
    fresh: Vec<Card>,
}
fn path() -> PathBuf {
    user_data::data_dir().join("cache").join("home.json")
}
/// What a shelf is about, for those both services have.
fn theme(title: &str) -> Option<u8> {
    const THEMES: [&[&str]; 5] = [
        &["volver a escuchar", "vuelve a", "vuelve al", "escuchar de nuevo", "escuchar otra vez", "listen again", "recently played", "recientemente", "jump back", "retoma"],
        &["hecho para", "made for", "mezclas para ti", "mezclado para ti", "tus mezclas", "supermezclas", "mixed for you", "your top mixes", "tus mixes"],
        &["nuevos lanzamientos", "new releases", "lanzamientos", "estrenos"],
        &["tus artistas", "artistas favoritos", "favorite artists", "favourite artists"],
        &["listas de exitos", "charts", "tendencias", "trending"],
    ];
    let title = fold(title);
    THEMES.iter().position(|words| words.iter().any(|w| title.contains(&fold(w)))).map(|i| i as u8)
}
fn name(c: &Card) -> String {
    let title = fold(&c.title);
    match (&c.track, c.kind) {
        (Some(t), _) => rustify_core::same::key(t),
        (_, EntityKind::Playlist) => c.uri.clone(),
        (_, kind) => format!("{kind:?}|{title}"),
    }
}
/// `a` with one of `b` after every `step`, each thing once.
fn weave(a: &[Card], b: &[Card], step: usize) -> Vec<Card> {
    let mut seen: HashSet<String> = a.iter().map(name).collect();
    let mut b = b.iter().filter(|c| seen.insert(name(c))).cloned().collect::<Vec<_>>().into_iter();
    let mut all = Vec::with_capacity(a.len() + b.len());
    for some in a.chunks(step) {
        all.extend_from_slice(some);
        all.extend(b.next());
    }
    all.extend(b);
    all
}
/// Shelves with the same name become one, and those of one or two things go together: a
/// page of near-empty rows can't be looked through.
fn gather(all: Vec<HomeSection>) -> Vec<HomeSection> {
    let mut out: Vec<HomeSection> = Vec::new();
    for (i, s) in all.into_iter().enumerate() {
        let same = (i > 0 && !s.title.is_empty()).then(|| out.iter().skip(1).position(|o| fold(&o.title) == fold(&s.title))).flatten();
        match same {
            Some(at) => {
                let own = std::mem::take(&mut out[at + 1].cards);
                out[at + 1].cards = weave(&own, &s.cards, usize::MAX);
            }
            None => out.push(s),
        }
    }
    let mut loose: Option<(usize, HomeSection)> = None;
    let mut kept: Vec<HomeSection> = Vec::new();
    for (i, s) in out.into_iter().enumerate() {
        if i == 0 || s.cards.len() > 2 {
            kept.push(s);
        } else if let Some((_, l)) = &mut loose {
            let own = std::mem::take(&mut l.cards);
            l.cards = weave(&own, &s.cards, usize::MAX);
            l.title = tr("Because of what you play").into();
        } else {
            loose = Some((kept.len(), s));
        }
    }
    if let Some((at, l)) = loose {
        kept.insert(at.min(kept.len()), l);
    }
    kept
}
/// The names YouTube gives to its shelves, which it only says in English here.
fn called(title: String) -> String {
    if crate::i18n::current() != Language::Spanish {
        return title;
    }
    let known = title.trim();
    if tr(known) != known {
        return tr(known).into();
    }
    title.strip_prefix("Similar to ").or_else(|| title.strip_prefix("More like ")).map_or(title.clone(), |who| tf("Más como {who}", &[("who", who)]))
}
/// Both homes as one: shelves about the same become one, the rest take turns.
pub fn merge(spotify: &[HomeSection], youtube: &[HomeSection]) -> Vec<HomeSection> {
    let mut ours: Vec<&HomeSection> = youtube.iter().filter(|s| !s.cards.is_empty()).collect();
    let mut all = Vec::new();
    for (i, s) in spotify.iter().filter(|s| !s.cards.is_empty()).enumerate() {
        let mut s = s.clone();
        if i == 0 {
            // The shortcuts on top have a few of what was heard on YouTube.
            if let Some(again) = ours.iter().find(|o| theme(&o.title) == Some(0)) {
                s.cards = weave(&s.cards, &again.cards[..again.cards.len().min(3)], 2);
            }
        } else if let Some(n) = theme(&s.title).and_then(|t| ours.iter().position(|o| theme(&o.title) == Some(t))) {
            s.cards = weave(&s.cards, &ours.remove(n).cards, 1);
        }
        all.push(s);
        if i > 0 && i % 2 == 1 && !ours.is_empty() {
            all.push(ours.remove(0).clone());
        }
    }
    if all.is_empty() && !ours.is_empty() {
        // The first is drawn as shortcuts, without its title.
        all.push(HomeSection { title: String::new(), subtitle: String::new(), cards: ours[0].cards.iter().take(8).cloned().collect() });
    }
    all.extend(ours.into_iter().cloned());
    gather(all)
}
fn song_card(t: Track) -> Card {
    Card {
        uri: t.uri.clone(),
        kind: EntityKind::Track,
        title: t.title.clone(),
        subtitle: t.artist_names.clone(),
        art: t.art.clone(),
        color: None,
        round: false,
        track: Some(t),
    }
}
/// How many of the shortcuts on top are the listener's own playlists.
const OWN: usize = 3;
/// The listener's own lists take turns with what the services put on top: on a phone, a column
/// for each.
fn with_own(mut first: Vec<Card>, own: &[Card]) -> Vec<Card> {
    let top = &own[..own.len().min(OWN)];
    first.retain(|c| !top.iter().any(|o| o.uri == c.uri));
    for (i, c) in top.iter().enumerate() {
        first.insert((i * 2).min(first.len()), c.clone());
    }
    first
}
/// The lists made by the listener, the mixed ones before the others that are played as much.
fn ranked(items: &[LibraryItem], played: &HashMap<String, f32>) -> Vec<Card> {
    let mut all: Vec<(f32, &LibraryItem)> = items
        .iter()
        .filter(|i| i.kind == LibraryKind::Playlist && i.count != Some(0))
        .filter_map(|i| {
            let mixed = lists::is_mixed(&i.uri);
            let heard = played.get(&i.uri).copied().unwrap_or(0.);
            let mine = mixed || i.subtitle == "You" || i.can_edit == Some(true) && !i.subtitle.eq_ignore_ascii_case("spotify");
            mine.then_some((heard + if mixed { 2. } else { 0. } + if i.pinned { 1. } else { 0. }, i))
        })
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.into_iter()
        .take(18)
        .map(|(_, i)| Card {
            uri: i.uri.clone(),
            kind: EntityKind::Playlist,
            title: i.name.clone(),
            subtitle: if lists::is_mixed(&i.uri) { tr("Playlist mixta").into() } else { tr("Playlist").into() },
            art: i.art.clone(),
            color: i.color,
            round: false,
            track: None,
        })
        .collect()
}
pub fn shelves(list: Vec<rustify_youtube::model::Shelf>) -> Vec<HomeSection> {
    list.into_iter()
        .map(|s| HomeSection {
            title: called(s.title),
            subtitle: String::new(),
            cards: match &s.kind {
                ShelfKind::Cards(cards) => convert::cards(cards),
                ShelfKind::Songs { tracks, .. } => convert::tracks(tracks).into_iter().map(song_card).collect(),
            },
        })
        .filter(|s: &HomeSection| !s.cards.is_empty())
        .collect()
}
#[cfg(windows)]
pub(crate) fn hour() -> Option<u16> {
    Some(unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wHour)
}
#[cfg(windows)]
pub(crate) fn hms() -> Option<(u16, u16, u16)> {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Some((t.wHour, t.wMinute, t.wSecond))
}
#[cfg(unix)]
pub(crate) fn hms() -> Option<(u16, u16, u16)> {
    let t = clock()?;
    Some((t.tm_hour as u16, t.tm_min as u16, t.tm_sec as u16))
}
#[cfg(unix)]
pub(crate) fn hour() -> Option<u16> {
    clock().map(|t| t.tm_hour as u16)
}
/// The time where the listener is.
#[cfg(unix)]
pub(crate) fn clock() -> Option<libc::tm> {
    // SAFETY: both only write what they are given, and all zeros is a time.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut t = std::mem::zeroed();
        (!libc::localtime_r(&now, &mut t).is_null()).then_some(t)
    }
}
/// The hour's greeting, in the languages of the app that have it here.
pub(crate) fn greeting() -> Option<&'static str> {
    let hour = hour()?;
    let part = match hour {
        5..=11 => 0,
        12..=19 => 1,
        _ => 2,
    };
    Some(tr(["Buenos días", "Buenas tardes", "Buenas noches"][part]))
}
/// What YouTube Music has on its home, the account's own if there's one.
pub async fn youtube_shelves() -> Result<Vec<HomeSection>, String> {
    let auth = engine().signed_in();
    let work = engine().run(async move {
        let mut page = ytm::home(engine().api(), None, auth, true).await?;
        if let Some(token) = page.continuation.take() {
            if let Ok(more) = ytm::home_more(engine().api(), &token, auth, true).await {
                page.shelves.extend(more.shelves);
            }
        }
        Ok(shelves(page.shelves))
    });
    tokio::time::timeout(Duration::from_secs(20), work).await.map_err(|_| "timed out".to_owned())?
}
impl Jobs {
    /// What YouTube Music has on its home, for the one here.
    pub fn youtube_home(&self) {
        if self.guest || !engine().signed_in() {
            return;
        }
        let jobs = self.clone();
        tokio::spawn(async move {
            if let Ok(list) = youtube_shelves().await {
                jobs.send(Event::YouTubeHome(list));
            }
        });
    }
}
impl Desk {
    /// Home as it was the last time, until today's arrives.
    pub fn last_home(&mut self, account: &str) {
        self.v.homes.account = account.to_owned();
        let kept = std::fs::read(path()).ok().and_then(|d| serde_json::from_slice::<Kept>(&d).ok());
        let Some(kept) = kept.filter(|k| k.account == account && !account.is_empty()) else { return };
        self.v.homes.spotify = Some(kept.spotify);
        if engine().signed_in() {
            self.v.homes.youtube = kept.youtube;
        }
        self.v.homes.mine = kept.mine;
        self.v.homes.fresh = kept.fresh;
        self.v.homes.old = true;
        self.show_home();
    }
    /// The YouTube account is another one, or none: its shelves go with it.
    pub fn renew_home(&mut self) {
        ready::forget();
        if self.jobs.guest {
            self.reload(Route::home());
            return;
        }
        self.v.homes.youtube.clear();
        self.keep_home();
        self.show_home();
        self.jobs.youtube_home();
    }
    fn own_lists(&mut self) -> Vec<Card> {
        let played = self.v.heard.played_from();
        let mut items = self.library().to_vec();
        for l in self.mixed_lists() {
            if !items.iter().any(|i| i.uri == l.uri) {
                items.push(l);
            }
        }
        ranked(&items, &played)
    }
    /// The library came or changed, or something was heard: Home puts the listener's lists up to
    /// date, unless that would move what's being looked at.
    pub fn home_lists(&mut self) {
        if self.v.homes.spotify.is_none() || !self.home_free() {
            return;
        }
        let own = self.own_lists();
        let said = |all: &[Card]| all.iter().map(|c| (c.uri.clone(), c.title.clone(), c.art.pick(300).map(|u| u.to_owned()))).collect::<Vec<_>>();
        if said(&own) != said(&self.v.homes.own) {
            self.show_home();
        }
    }
    /// The mixed list that's played most, to look for more like it.
    pub fn first_mixed(&mut self) -> Option<String> {
        self.own_lists().into_iter().map(|c| c.uri).find(|u| lists::is_mixed(u))
    }
    fn show_home(&mut self) {
        let own = self.own_lists();
        self.v.homes.own = own;
        let h = &self.v.homes;
        let Some(spotify) = &h.spotify else { return };
        let mut sections = merge(&spotify.sections, &h.youtube);
        if let Some(first) = sections.first_mut() {
            first.cards = with_own(std::mem::take(&mut first.cards), &h.own);
        }
        if h.own.len() > 2 && !sections.is_empty() {
            sections.insert(1, HomeSection { title: tr("Tus playlists").into(), subtitle: String::new(), cards: h.own.clone() });
        }
        if h.mine.len() > 4 && !sections.is_empty() {
            sections.insert(1, HomeSection { title: tr("Para ti ahora").into(), subtitle: String::new(), cards: h.mine.clone() });
        }
        if h.fresh.len() > 4 && sections.len() > 2 {
            sections.insert(4.min(sections.len()), HomeSection { title: tr("Nuevas para ti, con lo que te gusta").into(), subtitle: String::new(), cards: h.fresh.clone() });
        }
        let page = HomeData {
            greeting: greeting().map_or_else(|| spotify.greeting.clone(), str::to_owned),
            chips: spotify.chips.clone(),
            sections,
        };
        self.pages.insert(Route::home(), Arc::new(Page::Home(page)));
    }
    fn keep_home(&self) {
        let h = &self.v.homes;
        let (Some(spotify), false) = (&h.spotify, cfg!(test)) else { return };
        let kept = Kept { account: h.account.clone(), spotify: spotify.clone(), youtube: h.youtube.clone(), mine: h.mine.clone(), fresh: h.fresh.clone() };
        tokio::task::spawn_blocking(move || {
            static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _one = WRITING.lock();
            let tmp = path().with_extension("tmp");
            let _ = path().parent().map(std::fs::create_dir_all);
            if let Ok(data) = serde_json::to_vec(&kept) {
                if std::fs::write(&tmp, data).is_ok() {
                    let _ = std::fs::rename(tmp, path());
                }
            }
        });
    }
    /// Whether changing Home now wouldn't move what's being looked at.
    fn home_free(&self) -> bool {
        self.route != Route::home() || !self.pages.contains_key(&Route::home()) || self.v.homes.scrolled < 8.
    }
    /// Spotify's part arrived. Returns the page to show, or none to leave the one there.
    pub fn spotify_home(&mut self, h: &HomeData) -> Option<Arc<Page>> {
        let free = self.route != Route::home() || !self.pages.contains_key(&Route::home()) || (self.v.homes.old && self.home_free());
        self.v.homes.spotify = Some(h.clone());
        self.keep_home();
        if !free {
            return None;
        }
        self.v.homes.old = false;
        let before = self.pages.remove(&Route::home());
        self.show_home();
        let page = self.pages.remove(&Route::home());
        if let Some(before) = before {
            self.pages.insert(Route::home(), before);
        }
        page
    }
    /// Chooses the listener's own shelf among what goes with their songs.
    pub fn home_for_you(&mut self, mut lists: Vec<Vec<Track>>) {
        for l in &mut lists {
            l.retain(|t| !self.track_blocked(t) && !self.saved(&t.uri));
        }
        let songs = self.choose_songs(&lists, &HashSet::new(), 0, 14);
        if songs.len() < 5 {
            // The network wasn't there yet, or a service didn't answer.
            self.v.homes.sought = Some((Instant::now(), 20));
            return;
        }
        let shown = songs.iter().map(magic::key).collect();
        let fresh: Vec<Track> = self.choose_songs(&lists, &shown, 3, 14).into_iter().filter(|t| !self.knows_artist(t)).collect();
        self.v.homes.mine = songs.into_iter().map(song_card).collect();
        self.v.homes.fresh = fresh.into_iter().map(song_card).collect();
        self.keep_home();
        if self.home_free() {
            self.show_home();
        }
    }
    pub fn youtube_home(&mut self, list: Vec<HomeSection>) {
        self.v.homes.youtube = list;
        self.keep_home();
        if self.home_free() {
            self.show_home();
        }
    }
}

/// Whether a page waits as an outline of itself, instead of behind a spinner.
pub fn has_outline(route: &Route) -> bool {
    !matches!(route, Route::Settings | Route::Lyrics(_))
}
/// The outline of a page on its way, so what arrives falls into place.
pub fn outline(ui: &mut Ui, route: &Route, titled: bool) {
    let line = |ui: &mut Ui, x: f32, y: f32, w: f32, h: f32| skeleton(ui, rect(x, y, w, h), h * 0.5);
    let shelf = |ui: &mut Ui, round: bool| {
        let a = row(ui, 41.);
        line(ui, a.left(), a.top() + 11., 190., 19.);
        let (count, gap, w) = card_columns(a.width());
        let a = row(ui, w + 59.);
        for i in 0..count {
            let x = a.left() + i as f32 * (w + gap);
            skeleton(ui, rect(x, a.top(), w, w), if round { w * 0.5 } else { 17. });
            line(ui, x + 2., a.top() + w + 14., w * 0.74, 13.);
            line(ui, x + 2., a.top() + w + 37., w * 0.48, 11.);
        }
    };
    let songs = |ui: &mut Ui, n: usize| {
        for i in 0..n {
            let a = row(ui, 52.);
            if a.top() > ui.clip.bottom() {
                break;
            }
            skeleton(ui, sub(a, 6., 4., 44., 44.), 9.);
            let k = [0.34, 0.26, 0.4, 0.3][i % 4];
            line(ui, a.left() + 64., a.top() + 10., a.width() * k, 13.);
            line(ui, a.left() + 64., a.top() + 31., a.width() * k * 0.6, 11.);
            line(ui, a.right() - 52., a.top() + 20., 36., 11.);
        }
    };
    match route {
        Route::Home(_) => {
            if !titled {
                let a = row(ui, 52.);
                line(ui, a.left(), a.top() + 12., 260., 29.);
            }
            let width = ui.available_width();
            let cols = (width / 285.).floor().clamp(2., 4.);
            let w = (width + 12.) / cols - 12.;
            for _ in 0..2 {
                let b = row(ui, 65.);
                for i in 0..cols as usize {
                    skeleton(ui, sub(b, i as f32 * (w + 12.), 0., w, 65.), 17.);
                }
            }
            ui.space(5.);
            shelf(ui, false);
            shelf(ui, false);
        }
        Route::Library(_) | Route::Mixes | Route::User(_) => {
            let a = row(ui, 52.);
            line(ui, a.left(), a.top() + 12., 220., 27.);
            shelf(ui, false);
            shelf(ui, false);
        }
        Route::Item(u, _) if u.contains(":artist:") => {
            let z = (ui.available_width() * 0.22).clamp(136., 213.);
            let a = row(ui, z + 16.);
            skeleton(ui, sub(a, 3., 6., z, z), z * 0.5);
            line(ui, a.left() + z + 30., a.center().y - 30., a.width() * 0.34, 36.);
            line(ui, a.left() + z + 30., a.center().y + 24., a.width() * 0.2, 14.);
            songs(ui, 5);
            shelf(ui, false);
        }
        Route::Item(..) => {
            let z = (ui.available_width() * 0.22).clamp(136., 213.);
            let a = row(ui, z + 16.);
            skeleton(ui, sub(a, 3., 6., z, z), 24.);
            let x = a.left() + z + 30.;
            line(ui, x, a.center().y - 58., 70., 11.);
            line(ui, x, a.center().y - 30., a.width() * 0.4, 36.);
            line(ui, x, a.center().y + 34., a.width() * 0.24, 14.);
            let a = row(ui, 52.);
            for (i, w) in [52., 40., 40., 40.].into_iter().enumerate() {
                let x = a.left() + 4. + if i == 0 { 0. } else { 14. + i as f32 * 48. };
                line(ui, x, a.center().y - w * 0.5, w, w);
            }
            songs(ui, 14);
        }
        _ => {
            let a = row(ui, 52.);
            line(ui, a.left(), a.top() + 12., 220., 27.);
            songs(ui, 14);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shelf(title: &str, cards: &[(&str, &str)]) -> HomeSection {
        let card = |(uri, title): &(&str, &str)| Card {
            uri: (*uri).into(),
            kind: EntityKind::Album,
            title: (*title).into(),
            subtitle: String::new(),
            art: Default::default(),
            color: None,
            round: false,
            track: None,
        };
        HomeSection { title: title.into(), subtitle: String::new(), cards: cards.iter().map(card).collect() }
    }
    #[test]
    fn shelves_about_the_same_become_one() {
        let theirs = [shelf("", &[("s:1", "A"), ("s:2", "B")]), shelf("Escuchado recientemente", &[("s:3", "C"), ("s:4", "D")]), shelf("Jazz", &[("s:5", "E"), ("s:6", "H"), ("s:7", "I")])];
        let ours = [shelf("Volver a escuchar", &[("y:1", "c"), ("y:2", "F")]), shelf("Rock", &[("y:3", "G"), ("y:4", "J"), ("y:5", "K")])];
        let all = merge(&theirs, &ours);
        let titles: Vec<_> = all.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["", "Escuchado recientemente", "Rock", "Jazz"]);
        // C is on both, so it's there once.
        let uris: Vec<_> = all[1].cards.iter().map(|c| c.uri.as_str()).collect();
        assert_eq!(uris, ["s:3", "y:2", "s:4"]);
        assert_eq!(all[0].cards.len(), 4);
    }
    #[test]
    fn near_empty_rows_go_together() {
        let row = |t: &str, n: &str| shelf(t, &[(n, n)]);
        let all = [row("", "a"), row("Vídeos", "b"), row("Más como X", "c"), row("Vídeos", "d"), row("Vídeos", "e"), row("Para fans de Y", "f"), row("Vídeos", "b")];
        let out = merge(&all, &[]);
        let sizes: Vec<_> = out.iter().map(|s| (s.title.as_str(), s.cards.len())).collect();
        assert_eq!(sizes, [("", 1), ("Vídeos", 3), (tr("Because of what you play"), 2)]);
    }
    #[test]
    fn mixed_lists_are_offered_first() {
        let item = |uri: &str, by: &str| LibraryItem { uri: uri.into(), name: uri.into(), subtitle: by.into(), kind: LibraryKind::Playlist, count: Some(3), ..Default::default() };
        let lib = [item("spotify:playlist:theirs", "Spotify"), item("spotify:playlist:mine", "You"), item("rustify:list:ab-1", "You"), item("spotify:playlist:loved", "You")];
        let uris = |all: &[Card]| all.iter().map(|c| c.uri.clone()).collect::<Vec<_>>();
        // What a service makes isn't the listener's; and what's played a lot goes before all.
        let own = ranked(&lib, &HashMap::from([("spotify:playlist:loved".to_owned(), 5.)]));
        assert_eq!(uris(&own), ["spotify:playlist:loved", "rustify:list:ab-1", "spotify:playlist:mine"]);
        let first = shelf("", &[("s:1", "A"), ("rustify:list:ab-1", "B"), ("s:2", "C"), ("s:3", "D")]).cards;
        assert_eq!(uris(&with_own(first, &own)), ["spotify:playlist:loved", "s:1", "rustify:list:ab-1", "s:2", "spotify:playlist:mine", "s:3"]);
        assert_eq!(uris(&with_own(vec![], &own)).len(), 3);
    }
    #[test]
    fn one_service_is_enough() {
        let ours = [shelf("Rock", &[("y:3", "G")])];
        assert_eq!(merge(&[], &ours).len(), 2);
        assert_eq!(merge(&ours, &[]).len(), 1);
        assert!(merge(&[], &[]).is_empty());
    }
}
