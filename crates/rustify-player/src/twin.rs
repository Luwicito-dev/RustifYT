//! The same recording on the other service: what plays when one doesn't, or sounds better.
use rustify_core::catalog::{self, Track};
use rustify_core::same::Song;
use rustify_core::{ApiClient, Pathfinder};
use rustify_youtube::{convert, engine, ytm};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Service {
    Spotify,
    YouTube,
}
impl Service {
    pub fn of(uri: &str) -> Option<Self> {
        if convert::is_youtube(uri) {
            Some(Self::YouTube)
        } else {
            uri.starts_with("spotify:track:").then_some(Self::Spotify)
        }
    }
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Twin {
    pub uri: String,
    /// It's the very same recording beyond doubt, so one can play in place of the other.
    pub exact: bool,
}
type Known = HashMap<String, Option<Twin>>;

fn path() -> PathBuf {
    rustify_core::user_data::data_dir().join("cache").join("twins.json")
}
fn known_ones() -> &'static Mutex<Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let mut saved: Known = std::fs::read(path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        // Those there were doubts about are looked for again.
        saved.retain(|_, t| t.as_ref().is_some_and(|t| t.exact));
        Mutex::new(saved)
    })
}
/// Songs that weren't on the other service, and when that was seen.
fn missing() -> &'static Mutex<HashMap<String, Instant>> {
    static MISSING: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    MISSING.get_or_init(Mutex::default)
}
/// How long a song that wasn't found is taken not to be there.
const GIVEN_UP: Duration = Duration::from_secs(15 * 60);
/// What's known of a song's twin: nothing yet, that it has none, or which it is.
pub fn known(uri: &str) -> Option<Option<Twin>> {
    if let Some(found) = known_ones().lock().ok()?.get(uri) {
        return Some(found.clone());
    }
    missing().lock().ok()?.get(uri).is_some_and(|at| at.elapsed() < GIVEN_UP).then_some(None)
}
/// Forgets that a song wasn't found, to look for it again.
pub fn again(uri: &str) {
    if let Ok(mut all) = missing().lock() {
        all.remove(uri);
    }
}
fn learn(uri: &str, twin: Option<Twin>) {
    let Some(twin) = twin else {
        if let Ok(mut all) = missing().lock() {
            all.retain(|_, at| at.elapsed() < GIVEN_UP);
            all.insert(uri.to_owned(), Instant::now());
        }
        return;
    };
    let Ok(mut all) = known_ones().lock() else { return };
    if all.len() > 12_000 {
        all.clear();
    }
    // Each is the other's: found from one side, it's known from both.
    all.insert(twin.uri.clone(), Some(Twin { uri: uri.to_owned(), exact: twin.exact }));
    all.insert(uri.to_owned(), Some(twin));
    let keep = all.clone();
    drop(all);
    let write = move || {
        static WRITING: Mutex<()> = Mutex::new(());
        let _one = WRITING.lock();
        let (path, tmp) = (path(), path().with_extension("tmp"));
        let _ = path.parent().map(std::fs::create_dir_all);
        if let Ok(data) = serde_json::to_vec(&keep) {
            if std::fs::write(&tmp, data).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    };
    match tokio::runtime::Handle::try_current() {
        Ok(rt) => drop(rt.spawn_blocking(write)),
        Err(_) => write(),
    }
}
/// The closest of `found` that is the same recording as `t`.
pub fn choose(t: &Track, found: &[Track]) -> Option<Twin> {
    let readings = Song::readings(t);
    let mut best: Option<(bool, bool, u64, &str)> = None;
    for f in found.iter().filter(|f| f.playable && !f.uri.is_empty()) {
        if t.duration_ms.abs_diff(f.duration_ms) > 4500 {
            continue;
        }
        let others = Song::readings(f);
        let Some((song, other)) = readings.iter().find_map(|a| others.iter().find(|b| a.same(b)).map(|b| (a, b))) else { continue };
        let gap = song.length.abs_diff(other.length);
        // The one with its words cut can't stand for the whole one.
        let whole = f.explicit || !t.explicit;
        let exact = gap <= 2500 && song.title.called_like(&other.title) && song.title.versions == other.title.versions && whole;
        let alike = f.explicit == t.explicit;
        if best.is_none_or(|(e, l, g, _)| (exact, alike, std::cmp::Reverse(gap)) > (e, l, std::cmp::Reverse(g))) {
            best = Some((exact, alike, gap, &f.uri));
        }
    }
    best.map(|(exact, _, _, uri)| Twin { uri: uri.to_owned(), exact })
}
/// What to ask for, from what names the song best to what's only a try.
pub fn questions(t: &Track) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut ask = |q: String| {
        let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
        if q.chars().count() > 1 && !out.iter().any(|o| o.eq_ignore_ascii_case(&q)) {
            out.push(q);
        }
    };
    let song = Song::new(t);
    let title = &song.title;
    let by = t.artists.first().map_or_else(|| t.artist_names.split(',').next().unwrap_or(""), |a| a.name.as_str());
    // "Name (CV. Singer)" and "Someone - Topic" are asked for by their name.
    let by = by.split(['(', '（']).next().unwrap_or("").trim().trim_end_matches("- Topic").trim();
    ask(format!("{by} {}", title.shown));
    ask(title.shown.clone());
    if let Some(alias) = &title.alias {
        ask(format!("{by} {}", alias.shown));
        ask(alias.shown.clone());
    }
    let kinds = title.versions.join(" ");
    if !kinds.is_empty() {
        ask(format!("{by} {} {kinds}", title.shown));
    }
    if let Some(album) = t.album.as_ref().filter(|a| !a.name.is_empty()) {
        ask(format!("{} {}", title.shown, album.name));
    }
    if let Some(second) = t.artists.get(1) {
        ask(format!("{} {}", second.name.split(['(', '（']).next().unwrap_or(""), title.shown));
    }
    ask(t.title.clone());
    out
}
/// The answers to some searches at once. None if none of them came back.
async fn ask(api: &ApiClient, to: Service, questions: &[String], videos: bool, enough: impl Fn(&[Track]) -> bool) -> Option<Vec<Track>> {
    let mut work = tokio::task::JoinSet::new();
    for q in questions.iter().cloned() {
        let api = api.clone();
        work.spawn(async move {
            let found = match to {
                Service::Spotify => catalog::load_search(&Pathfinder::new(api), &q).await.map(|f| f.tracks).map_err(|e| e.to_string()),
                Service::YouTube if videos => engine().run(async move { ytm::search_videos(engine().api(), &q, false).await }).await.map(|f| convert::tracks(&f)),
                Service::YouTube => engine().run(async move { ytm::search_songs_in_english(engine().api(), &q, false).await }).await.map(|f| convert::tracks(&f)),
            };
            found.map_err(|e| eprintln!("twin search: {e}")).ok()
        });
    }
    let (mut out, mut answered) = (Vec::new(), false);
    while let Some(found) = work.join_next().await {
        if let Ok(Some(found)) = found {
            answered = true;
            out.extend(found);
            // The others would only say it again.
            if enough(&out) {
                break;
            }
        }
    }
    answered.then_some(out)
}
/// What both services have under these names.
pub async fn named(api: &ApiClient, names: &[String]) -> Vec<Track> {
    let (a, b) = tokio::join!(ask(api, Service::YouTube, names, false, |_| false), ask(api, Service::Spotify, names, false, |_| false));
    a.into_iter().chain(b).flatten().collect()
}
/// Looks for the song on the other service. What's found is remembered.
pub async fn find(api: &ApiClient, t: &Track) -> Option<Twin> {
    if let Some(known) = known(&t.uri) {
        return known;
    }
    // Whoever asks for it while it's being looked for waits for that answer.
    static LOOKING: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let turn = LOOKING.get_or_init(Mutex::default).lock().ok()?.entry(t.uri.clone()).or_default().clone();
    let _turn = turn.lock().await;
    if let Some(known) = known(&t.uri) {
        return known;
    }
    let found = search(api, t).await;
    if let Some(Ok(mut all)) = LOOKING.get().map(|l| l.lock()) {
        all.remove(&t.uri);
    }
    let twin = found?;
    learn(&t.uri, twin.clone());
    twin
}
/// None if the service didn't answer: that says nothing of the song.
async fn search(api: &ApiClient, t: &Track) -> Option<Option<Twin>> {
    let to = if Service::of(&t.uri)? == Service::YouTube { Service::Spotify } else { Service::YouTube };
    let questions = questions(t);
    let (first, rest) = questions.split_at(questions.len().min(2));
    let sure = |twin: &Option<Twin>| twin.as_ref().is_some_and(|t| t.exact);
    // One with the very same length and words can't be bettered by the next answer.
    let spot = |found: &[Track]| choose(t, found).filter(|w| w.exact).and_then(|w| found.iter().find(|f| f.uri == w.uri)).is_some_and(|f| f.explicit == t.explicit && f.duration_ms.abs_diff(t.duration_ms) <= 1500);
    let mut seen = ask(api, to, first, false, spot).await?;
    let mut twin = choose(t, &seen);
    if !sure(&twin) && !rest.is_empty() {
        seen.extend(ask(api, to, &rest[..rest.len().min(4)], false, spot).await.unwrap_or_default());
        twin = choose(t, &seen);
    }
    if twin.is_none() && to == Service::YouTube {
        // The artist's own videos, for what isn't there as a song.
        let videos = ask(api, to, first, true, |_| false).await.unwrap_or_default();
        twin = choose(t, &videos).map(|twin| Twin { exact: false, ..twin });
    }
    Some(twin)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(uri: &str, title: &str, secs: u64, explicit: bool) -> Track {
        Track { uri: uri.into(), title: title.into(), artist_names: "Ana".into(), duration_ms: secs * 1000, playable: true, explicit, ..Default::default() }
    }
    #[test]
    fn takes_the_closest_and_doubts_the_rest() {
        let t = song("youtube:track:a", "Uno (Official Video)", 200, false);
        let found = [song("s:far", "Uno", 204, false), song("s:live", "Uno (Live)", 200, false), song("s:near", "Uno", 201, false)];
        let twin = choose(&t, &found).unwrap();
        assert!(twin.uri == "s:near" && twin.exact);
        assert!(!choose(&t, &found[..1]).unwrap().exact);
        assert!(choose(&t, &found[1..2]).is_none());
        // A cut one doesn't stand for the whole song; the other way around it does.
        assert!(!choose(&song("youtube:track:a", "Uno", 200, true), &[song("s:x", "Uno", 200, false)]).unwrap().exact);
        assert_eq!(choose(&t, &[song("s:x", "Uno", 200, true), song("s:y", "Uno", 201, false)]).unwrap().uri, "s:y");
    }
    #[test]
    fn asks_in_several_ways() {
        let t = Track { title: "ゆるゆるSAMBA - YURUYURU SAMBA".into(), artist_names: "Silence Suzuka (CV: Marika Kohno), Inari One".into(), ..Default::default() };
        assert_eq!(questions(&t)[..3], ["Silence Suzuka ゆるゆるSAMBA", "ゆるゆるSAMBA", "Silence Suzuka YURUYURU SAMBA"]);
    }
}
