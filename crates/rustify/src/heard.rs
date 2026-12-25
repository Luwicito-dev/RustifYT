//! What was listened to here, whichever service it came from: the songs, day by day, and
//! the lists, albums and artists they were played from.
use super::*;
use crate::menus::Menu;
use rustify_core::catalog::RecentItem;
use std::time::SystemTime;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Entry {
    pub track: Track,
    /// Seconds since 1970.
    pub at: u64,
    /// What it was played from.
    pub from: String,
    pub label: String,
}
#[derive(Default)]
pub struct Heard {
    list: Vec<Entry>,
    loaded: bool,
    /// The song being heard, for how long, and where it is.
    now: (String, u64, u64),
}
/// The context of what's played from here.
pub const URI: &str = "rustify:heard";
const MOST: usize = 600;
/// Less than this is passing by.
const ENOUGH: u64 = 8_000;

fn path() -> std::path::PathBuf {
    user_data::data_dir().join("heard.json")
}
pub fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
impl Heard {
    pub fn reload(&mut self) {
        self.loaded = false;
    }
    fn load(&mut self) {
        if !std::mem::replace(&mut self.loaded, true) && !cfg!(test) {
            self.list = user_data::read_whole(&path()).unwrap_or_default();
        }
    }
    fn keep(&self) {
        if cfg!(test) {
            return;
        }
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let list = self.list.clone();
        std::thread::spawn(move || {
            let _one = WRITING.lock();
            if let Ok(data) = serde_json::to_vec(&list) {
                let _ = user_data::write_whole(&path(), &data);
            }
        });
    }
    /// Counts what's really heard, and says when it's enough to be remembered.
    fn follow(&mut self, uri: &str, pos: u64, playing: bool) -> bool {
        let (song, heard, last) = &mut self.now;
        // The same one again from the start is another time.
        if song != uri || pos < 3_000 && *last > pos + 30_000 {
            self.now = (uri.to_owned(), 0, pos);
            return false;
        }
        let step = pos.saturating_sub(*last);
        *last = pos;
        let before = *heard;
        if playing && step < 2_500 {
            *heard += step;
        }
        before < ENOUGH && *heard >= ENOUGH
    }
    pub fn add(&mut self, e: Entry) {
        self.load();
        // Once a day is enough to find it.
        self.list.retain(|o| o.track.uri != e.track.uri || e.at.saturating_sub(o.at) > 12 * 3600);
        self.list.insert(0, e);
        self.list.truncate(MOST);
    }
    /// How many times a song is in what's remembered.
    pub fn times(&mut self, uri: &str) -> usize {
        self.load();
        self.list.iter().filter(|e| e.track.uri == uri).count()
    }
    /// One of the songs heard most lately, another each turn.
    pub fn favorite(&mut self, turn: usize) -> Option<Track> {
        self.load();
        let mut times: HashMap<&str, usize> = HashMap::new();
        for e in &self.list {
            *times.entry(&e.track.uri).or_default() += 1;
        }
        let mut seen = HashSet::new();
        let mut songs: Vec<&Track> = self.list.iter().map(|e| &e.track).filter(|t| youtube::is_track(&t.uri) && seen.insert(t.uri.as_str())).collect();
        songs.sort_by_key(|t| std::cmp::Reverse(times[t.uri.as_str()]));
        songs.truncate(40);
        (!songs.is_empty()).then(|| songs[turn * 7 % songs.len()].clone())
    }
    /// How much each list was played from, what's recent counting for more.
    pub fn played_from(&mut self) -> HashMap<String, f32> {
        self.load();
        let now = now();
        let mut all = HashMap::new();
        for e in self.list.iter().filter(|e| !e.from.is_empty()) {
            *all.entry(e.from.clone()).or_default() += 0.5f32.powf(now.saturating_sub(e.at) as f32 / (14. * 86_400.));
        }
        all
    }
    /// Songs not heard in three weeks.
    pub fn old(&mut self) -> Vec<Track> {
        self.load();
        let since = now().saturating_sub(21 * 86_400);
        self.list.iter().filter(|e| e.at < since && youtube::is_track(&e.track.uri)).map(|e| e.track.clone()).collect()
    }
    /// What's been heard in the last `secs`, the latest first.
    pub fn within(&mut self, secs: u64) -> Vec<Track> {
        self.load();
        let since = now().saturating_sub(secs);
        self.list.iter().filter(|e| e.at >= since).map(|e| e.track.clone()).collect()
    }
    /// The latest songs, to know what's liked now.
    pub fn lately(&mut self) -> Vec<Track> {
        self.load();
        self.list.iter().take(80).map(|e| e.track.clone()).collect()
    }
}

/// How far local time is from the world's, in seconds.
#[cfg(windows)]
pub fn local() -> i64 {
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    let (l, s) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let day = match (l.wDay as i64 - s.wDay as i64).signum() {
        d if (l.wDay as i64 - s.wDay as i64).abs() > 1 => -d,
        d => d,
    };
    let minutes = day * 1440 + (l.wHour as i64 - s.wHour as i64) * 60 + l.wMinute as i64 - s.wMinute as i64;
    // Zones go by quarters of an hour: a minute that passes in between doesn't count.
    (minutes as f64 / 15.).round() as i64 * 900
}
#[cfg(unix)]
pub fn local() -> i64 {
    home::clock().map_or(0, |t| t.tm_gmtoff as i64)
}
/// Year, month and day of a number of days since 1970.
fn date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    (yoe + era * 400 + (m <= 2) as i64, m as u32, d as u32)
}
fn day_name(day: i64, today: i64) -> String {
    const DAYS: [&str; 7] = ["Jueves", "Viernes", "Sábado", "Domingo", "Lunes", "Martes", "Miércoles"];
    const MONTHS: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    let (year, m, d) = date(day);
    match today - day {
        ..=0 => tr("Hoy").into(),
        1 => tr("Ayer").into(),
        2..=6 => tr(DAYS[day.rem_euclid(7) as usize]).into(),
        _ if year == date(today).0 => tf("{d} de {month}", &[("d", &d.to_string()), ("month", tr(MONTHS[m as usize - 1]))]),
        _ => tf("{d} de {month} de {year}", &[("d", &d.to_string()), ("month", tr(MONTHS[m as usize - 1])), ("year", &year.to_string())]),
    }
}
/// How long ago, in few words.
fn ago(at: u64, now: u64) -> String {
    match now.saturating_sub(at) {
        s if s < 90 => tr("ahora").into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86_400 => format!("{} h", s / 3600),
        s => format!("{} d", s / 86_400),
    }
}
pub fn iso(at: u64) -> String {
    let (y, m, d) = date((at / 86_400) as i64);
    let s = at % 86_400;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
/// The lists songs were played from, the latest first, with their own covers when known.
fn places(list: &[Entry]) -> Vec<RecentItem> {
    let mut seen = HashSet::new();
    list.iter()
        .filter(|e| !e.label.is_empty() && !youtube::is_track(&e.from) && Route::link(&e.from).is_some() && seen.insert(e.from.clone()))
        .map(|e| RecentItem {
            uri: e.from.clone(),
            kind: EntityKind::Other,
            title: e.label.clone(),
            subtitle: if lists::is_mixed(&e.from) { tr("Playlist mixta").into() } else { youtube::source(&e.from).into() },
            art: e.track.art.clone(),
            color: None,
            added_at: iso(e.at),
        })
        .collect()
}

impl Desk {
    pub fn heard_tick(&mut self) {
        let a = self.audio.clone();
        let Some(t) = a.now_playing.as_ref().filter(|t| t.narration.is_none() && !t.uri.is_empty()) else { return };
        if self.v.heard.follow(&t.uri, a.position_ms, a.is_playing()) {
            let from = if a.context_uri.starts_with(URI) { String::new() } else { a.context_uri.clone() };
            self.v.heard.add(Entry { track: t.clone(), at: now(), from, label: a.context_label.clone() });
            self.v.heard.keep();
            self.home_lists();
        }
    }
    /// The page: one side for the songs, the other for where they came from.
    pub fn recents_page(&mut self, ui: &mut Ui, route: &Route, page: Option<&Page>) {
        self.v.heard.load();
        let a = row(ui, 54.);
        text(ui, sub(a, 0., 0., a.width() - 170., 54.), tr("Recents"), 33., Weight::Bold, WHITE);
        let songs = self.v.recent_tab == 0;
        if songs && !self.v.heard.list.is_empty() && pill(ui, "forget-heard", sub(a, a.width() - 150., 8., 150., 38.), if self.v.forget { "¿Seguro? Borrar" } else { "Borrar historial" }, Some(Icon::Trash), self.v.forget) {
            if std::mem::replace(&mut self.v.forget, true) {
                self.v.forget = false;
                self.v.heard.list.clear();
                self.v.heard.keep();
            }
        }
        let a = row(ui, 46.);
        let w = a.width().min(430.);
        let names = [(Icon::Music, "Canciones"), (Icon::Layers, "Playlists y artistas")];
        let before = self.v.recent_tab;
        look::tabs(ui, "recent-tab", sub(a, 0., 0., w, 40.), &names, &mut self.v.recent_tab);
        if before != self.v.recent_tab {
            self.v.forget = false;
        }
        ui.space(12.);
        if songs {
            self.heard_songs(ui);
            return;
        }
        let first = matches!(route, Route::Recents(0));
        let mut items = if first { places(&self.v.heard.list) } else { vec![] };
        let mut next = None;
        match page {
            Some(Page::Recent(s)) => {
                let have: HashSet<&str> = s.items.iter().map(|i| i.uri.as_str()).collect();
                items.retain(|i| !have.contains(i.uri.as_str()));
                items.extend(s.items.iter().filter(|i| !i.title.is_empty()).cloned());
                items.sort_by(|a, b| b.added_at.cmp(&a.added_at));
                next = s.next_offset;
            }
            _ if self.errors.contains_key(route) => {
                if items.is_empty() {
                    empty(ui, Icon::Wifi, "No se pudo cargar lo de Spotify", "Aquí también saldrán las playlists que pongas en esta app.");
                }
                if action(ui, tr("Try again"), Icon::Repeat, items.is_empty()) {
                    self.reload(route.clone());
                }
            }
            _ => {
                let a = row(ui, 40.);
                spinner(ui, a.center(), 1.);
            }
        }
        for (n, item) in items.iter().enumerate() {
            self.recent_row(ui, n, item, 63.);
        }
        self.paging(ui, next, 50)
    }
    fn heard_songs(&mut self, ui: &mut Ui) {
        if self.v.heard.list.is_empty() {
            empty(ui, Icon::Clock, "Aún no hay nada", "Las canciones que escuches, de Spotify o de YouTube, saldrán aquí por días.");
            return;
        }
        let off = local();
        let day = |at: u64| (at as i64 + off).div_euclid(86_400);
        let today = day(now());
        let list = self.v.heard.list.clone();
        for group in list.chunk_by(|a, b| day(a.at) == day(b.at)) {
            let d = day(group[0].at);
            let name = day_name(d, today);
            heading(ui, &name);
            let songs: Vec<Track> = group.iter().map(|e| e.track.clone()).collect();
            self.tracks(ui, &tf("Recientes · {name}", &[("name", &name)]), &format!("{URI}:{d}"), &songs, None, None, None);
            ui.space(8.);
        }
    }
    /// Something played lately. A song plays; the rest opens.
    fn recent_row(&mut self, ui: &mut Ui, n: usize, item: &RecentItem, h: f32) {
        let a = row(ui, h);
        if !a.intersects(&ui.clip) {
            return;
        }
        let artist = item.kind == EntityKind::Artist || youtube::is_artist(&item.uri);
        let menu = if artist {
            Menu::artist(ArtistRef { uri: item.uri.clone(), name: item.title.clone() })
        } else {
            Menu::Details(item.uri.clone(), item.title.clone(), false)
        };
        self.v.right_targets.push((a, menu.clone()));
        let (r, hot) = hit(ui, ("recent", n, &item.uri), a, &item.title);
        ui.painter().fill(a, 14., Color::white(0.08 * hot));
        let c = h - 12.;
        self.cover(ui, sub(a, 6., 6., c, c), &item.art, artist, Icon::Music);
        let wide = a.width() > 420.;
        let x = c + 21.;
        let w = a.width() - x - if wide { 190. } else { 8. };
        text(ui, sub(a, x, h * 0.5 - 26., w, 27.), &item.title, if wide { 16. } else { 15. }, Weight::Semibold, WHITE);
        text(ui, sub(a, x, h * 0.5 + 1., w, 22.), shelf::said(&item.subtitle), 13.5, Weight::Regular, MUTED);
        let mut played = false;
        if wide {
            text(ui, sub(a, a.width() - 171., 0., 106., h), item.added_at.split('T').next().unwrap_or(""), 13., Weight::Medium, MUTED);
            let b = sub(a, a.width() - 47., (h - 38.) * 0.5, 38., 38.);
            played = play(ui, ("recent-play", n), b, self.playing(&item.uri), false);
        }
        if played || r.clicked() && youtube::is_track(&item.uri) {
            if let Some(r) = Route::link(&item.uri) {
                self.play_route(ui.ctx, r)
            }
        } else if r.clicked() {
            self.open(ui.ctx, &item.uri)
        }
        if r.secondary_clicked {
            self.popup(ui.ctx, menu)
        }
    }
    /// Beside the queue: the songs just heard, ready to go back to.
    pub fn recent_drawer(&mut self, ui: &mut Ui) {
        self.v.heard.load();
        // Cloned only what's shown beside the queue.
        let list: Vec<Entry> = self.v.heard.list.iter().take(120).cloned().collect();
        ScrollArea::new().id("recent").fade(6., 24.).grip(self.v.phone).show(ui, |ui| {
            ui.spacing = 2.;
            if list.is_empty() {
                empty(ui, Icon::Clock, "Aún no hay nada", "Aquí saldrá lo que vayas escuchando.");
            }
            let now = now();
            let mut chosen = None;
            for (n, e) in list.iter().enumerate() {
                let b = row(ui, 52.);
                if !ui.clip.intersects(&b) {
                    continue;
                }
                let menu = Menu::track(e.track.clone(), None);
                self.v.right_targets.push((b, menu.clone()));
                let (r, h) = hit(ui, ("heard", n), b, &e.track.title);
                let on = self.current(&e.track.uri);
                ui.painter().fill(b, 14., Color::white(h * 0.08 + if on { 0.06 } else { 0. }));
                self.cover(ui, sub(b, 5., 5., 42., 42.), &e.track.art, false, Icon::Music);
                let w = b.width() - 112.;
                text(ui, sub(b, 57., 3., w, 24.), &e.track.title, 14.5, Weight::Semibold, if on { accent_color() } else { WHITE });
                text(ui, sub(b, 57., 26., w, 20.), &e.track.artist_names, 12.5, Weight::Regular, MUTED);
                let when = ago(e.at, now);
                let tw = ui.ctx.measure(&when, 11.5, Weight::Medium).x;
                text(ui, sub(b, b.width() - tw - 10., 0., tw + 4., 52.), &when, 11.5, Weight::Medium, MUTED);
                if r.clicked() {
                    chosen = Some(e.track.clone());
                }
                if r.secondary_clicked {
                    self.popup(ui.ctx, menu);
                }
            }
            if let Some(t) = chosen {
                if self.current(&t.uri) { self.toggle() } else { self.single(&t) }
            }
            ui.space(6.);
            if action(ui, "Ver todo por días", Icon::Clock, false) {
                self.v.pane = Pane::None;
                self.v.recent_tab = 0;
                self.go(Route::Recents(0));
            }
        })
    }
    /// Goes to where the song that's playing comes from.
    pub fn open_context(&mut self, ctx: &mut Context) {
        let a = self.audio.clone();
        let Some(t) = &a.now_playing else { return };
        let uri = a.context_uri.as_str();
        if uri == "rustify:mix" {
            self.go(Route::library());
            self.v.show_mix = true;
        } else if uri.starts_with(URI) {
            self.v.recent_tab = 0;
            self.go(Route::Recents(0));
        } else if Route::link(uri).is_some() && !youtube::is_track(uri) || uri == LOCAL || uri == rustify_core::dj::URI {
            self.open(ctx, uri);
        } else if let Some(al) = t.album.as_ref().filter(|al| Route::link(&al.uri).is_some()) {
            // A song on its own comes from its album.
            self.open(ctx, &al.uri);
        } else if Route::link(&t.uri).is_some() {
            self.open(ctx, &t.uri);
        } else {
            self.v.pane = Pane::Queue;
        }
    }
}

/// Some songs for the pictures of the tests.
#[cfg(test)]
pub fn some(d: &mut Desk, songs: &[Track]) {
    d.v.heard.loaded = true;
    for (i, t) in songs.iter().enumerate().rev() {
        let at = now() - [200, 2_000, 9_000, 95_000, 99_000, 400_000][i % 6];
        d.v.heard.list.insert(0, Entry { track: t.clone(), at, from: "youtube:playlist:PLx".into(), label: "Para la noche".into() });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_what_is_heard_is_remembered() {
        let mut h = Heard { loaded: true, ..Default::default() };
        assert!(!h.follow("a", 0, true));
        for i in 1..8 {
            assert!(!h.follow("a", i * 1000, true));
        }
        assert!(h.follow("a", 8_000, true) && !h.follow("a", 9_000, true));
        // A jump isn't listening.
        h.follow("b", 0, true);
        assert!(!h.follow("b", 60_000, true) && !h.follow("b", 61_000, false));
        // Once a day, and the latest first.
        let e = |uri: &str, at| Entry { track: Track { uri: uri.into(), ..Default::default() }, at, ..Default::default() };
        for x in [e("a", 1_000), e("b", 2_000), e("a", 3_000), e("a", 200_000)] {
            h.add(x);
        }
        assert_eq!(h.list.iter().map(|e| (e.track.uri.as_str(), e.at)).collect::<Vec<_>>(), [("a", 200_000), ("a", 3_000), ("b", 2_000)]);
    }
    #[test]
    fn days_have_names() {
        assert_eq!((date(0), date(20_445)), ((1970, 1, 1), (2025, 12, 23)));
        let today = 20_445;
        assert_eq!([0, 1, 2, 30, 400].map(|n| day_name(today - n, today)), ["Today", "Yesterday", "Sunday", "November 23", "November 18, 2024"]);
        assert_eq!(iso(86_400 + 3_661), "1970-01-02T01:01:01");
        assert_eq!([ago(100, 150), ago(0, 600), ago(0, 7_300), ago(0, 200_000)], ["now", "10 min", "2 h", "2 d"]);
    }
    #[test]
    fn links_go_where_they_say() {
        let item = |u: &str| Some(Route::item(u));
        assert_eq!(Route::link("spotify:user:ana:collection"), item(LIKED));
        assert_eq!(Route::link("spotify:user:ana:playlist:abc"), item("spotify:playlist:abc"));
        assert_eq!(Route::link("spotify:user:ana"), Some(Route::User("spotify:user:ana".into())));
        assert_eq!(Route::link("spotify:search:queen"), Some(Route::Search("queen".into())));
    }
}
