//! The best moment of a song, as Shazam plays it: the half minute its label chose to show it,
//! which the stores give away as a clip. A clip doesn't say where in the song it's from, so
//! it's listened to and found inside the song by its wave, to the millisecond. Many labels
//! don't choose and the store cuts anywhere: then the song is listened to whole and its best
//! moment found by what it's like and what its listeners replay (see [`moment`]).
use crate::twin::{self, Service};
use rustify_audio::{align, moment, StreamDecoder};
use rustify_core::cache::AudioCache;
use rustify_core::catalog::Track;
use rustify_core::same::Song;
use rustify_core::{local_files, ApiClient};
use rustify_youtube::convert::track_id;
use serde_json::Value;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How alike the hits have to be to say that the clip is of that song when it was mixed
/// anew, and so the wave is another.
const SURE: f32 = 0.75;
/// The same, going by the wave: no other recording gets near.
const SAME: f32 = 0.3;

/// How long a moment lasts, in ms, when no clip says it.
pub const LONG: u64 = 30_000;
/// Into how many parts the drawing of a song's loudness is cut.
const PARTS: usize = 240;

/// Who chose it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum By {
    /// Its label: it's the clip that Shazam plays.
    Label,
    /// Us, listening to it.
    Ear,
}
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Moment {
    /// Where it starts and how long it lasts, in ms.
    pub at: u64,
    pub long: u64,
    /// `None` when it couldn't be known.
    pub by: Option<By>,
    /// Measured on the very copy that plays, and not on another of the same recording.
    pub exact: bool,
    /// How loud the song is all along.
    pub wave: Vec<u8>,
    /// The shop didn't answer, so its label may have chosen another: it's worth it only for now.
    #[serde(skip)]
    pub for_now: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shop {
    Apple,
    Deezer,
}
#[derive(Clone, Copy, Debug)]
struct Clip {
    at: f64,
    long: u64,
}
impl Clip {
    /// Whether someone chose it. Where nobody does, Deezer cuts at 48 seconds and Apple at 45
    /// or 30, always the same, or at the start.
    fn chosen(&self, shop: Shop) -> bool {
        // The silence that AAC and MP3 put before the sound.
        let cut = |s: f64, lead: f64| (self.at - (s * 1000. - lead)).abs() < 130.;
        self.at > 1_000. && match shop {
            Shop::Apple => !cut(45., 47.9) && !cut(30., 47.9),
            Shop::Deezer => !((47_000.0..48_400.).contains(&self.at) || (29_500.0..30_100.).contains(&self.at)),
        }
    }
}
/// The songs whose moment is being waited for: they go before the others.
static HURRIED: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub fn hurry(uri: &str) {
    let mut h = HURRIED.lock().unwrap_or_else(|e| e.into_inner());
    if !h.iter().any(|u| u == uri) {
        h.push(uri.to_owned());
        let extra = h.len().saturating_sub(8);
        h.drain(..extra);
    }
}
pub fn hurried(uri: &str) -> bool {
    HURRIED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|u| u == uri)
}

/// What's known of where songs start, for when they're heard from there.
#[derive(Default)]
struct Starts {
    /// The best moment of each song; `None` when it was looked for and there isn't one.
    known: std::collections::HashMap<String, Option<u64>>,
    /// Where the listener said, whatever's found.
    own: std::collections::HashMap<String, u64>,
    /// What was thought at first of the ones still being looked for.
    early: std::collections::HashMap<String, u64>,
    /// The song that starts there this time, whatever the others do.
    once: Option<String>,
    /// All of them do.
    all: bool,
}
fn starts() -> std::sync::MutexGuard<'static, Starts> {
    static STARTS: OnceLock<Mutex<Starts>> = OnceLock::new();
    STARTS.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}
/// Notes where the best moment of a song is, or that it has none.
pub fn note(uri: &str, at: Option<u64>) {
    let mut s = starts();
    s.early.remove(uri);
    s.known.insert(uri.to_owned(), at);
}
/// It's being looked for again: whoever starts it waits a little for the answer.
pub fn unsure(uri: &str) {
    let mut s = starts();
    if s.known.get(uri).is_some_and(Option::is_none) {
        s.known.remove(uri);
    }
}
/// Where the listener wants that song to start, or no longer.
pub fn own(uri: &str, at: Option<u64>) {
    let mut s = starts();
    match at {
        Some(at) => s.own.insert(uri.to_owned(), at),
        None => s.own.remove(uri),
    };
}
/// Notes where it seems to be, until it's known.
pub fn guess(uri: &str, at: u64) {
    let mut s = starts();
    if s.early.len() > 300 {
        s.early.clear();
    }
    s.early.insert(uri.to_owned(), at);
}
/// From now on songs start at their best moment, or at their beginning.
pub fn from_star(on: bool) {
    starts().all = on;
}
/// This song starts at its best moment the next time it's played.
pub fn once(uri: &str) {
    starts().once = Some(uri.to_owned());
}
/// Where a song starts, in ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    At(u64),
    /// It's still being looked for: where it seems to be, if anything is known.
    Soon(Option<u64>),
}
pub fn starts_at(uri: &str) -> Start {
    let s = starts();
    if !s.all && s.once.as_deref() != Some(uri) {
        return Start::At(0);
    }
    if let Some(at) = s.own.get(uri) {
        return Start::At(*at);
    }
    match s.known.get(uri) {
        Some(at) => Start::At(at.unwrap_or(0)),
        None => Start::Soon(s.early.get(uri).copied()),
    }
}
/// It began: the next time it's as the others.
pub fn started() {
    starts().once = None;
}

fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(12)).build().unwrap_or_default())
}
/// Apple lets each computer ask about twenty times a minute. What's being waited for has some
/// of them kept for it.
async fn turn(uri: &str) {
    const MOST: f32 = 14.;
    static LEFT: Mutex<Option<(f32, Instant)>> = Mutex::new(None);
    loop {
        {
            let mut left = LEFT.lock().unwrap_or_else(|e| e.into_inner());
            let (n, since) = left.unwrap_or((MOST, Instant::now()));
            let n = (n + since.elapsed().as_secs_f32() / 3.3).min(MOST);
            let take = n >= if hurried(uri) { 1. } else { 6. };
            *left = Some((n - if take { 1. } else { 0. }, Instant::now()));
            if take {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}
async fn json(request: reqwest::RequestBuilder) -> Option<Value> {
    request.send().await.ok()?.error_for_status().ok()?.json().await.ok()
}

struct Found {
    track: Track,
    clip: String,
    /// Its artist is the same too.
    same: bool,
}
/// What's found that is the song, going by its name, the likeliest first.
fn likely(t: &Track, found: Vec<Found>) -> Vec<Found> {
    let mine = Song::readings(t);
    let mut out: Vec<(bool, u64, Found)> = found
        .into_iter()
        .filter_map(|mut f| {
            let gap = f.track.duration_ms.abs_diff(t.duration_ms);
            let theirs = Song::readings(&f.track);
            let same = mine.iter().any(|a| theirs.iter().any(|b| a.same(b)));
            // The sound has the last word, so the name alone is worth a listen.
            let named = mine.iter().any(|a| theirs.iter().any(|b| a.title.called_like(&b.title) && a.title.versions == b.title.versions));
            f.same = same;
            // The stores give the best known first: only another length comes after.
            (same || named && gap < 5_000).then_some((!same, gap / 2_500, f))
        })
        .collect();
    out.sort_by_key(|(other, gap, _)| (*other, *gap));
    out.into_iter().map(|(_, _, f)| f).collect()
}
fn track(title: &Value, artist: &Value, ms: u64) -> Track {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Track { title: s(title), artist_names: s(artist), duration_ms: ms, ..Default::default() }
}
async fn apple(t: &Track) -> Option<Vec<Found>> {
    let questions = twin::questions(t);
    let japanese = t.title.chars().any(|c| ('\u{3040}'..'\u{a000}').contains(&c));
    let shops = if japanese { ["JP", "US"] } else { ["US", "MX"] };
    let ask = |q: String, shop: &'static str| async move {
        turn(&t.uri).await;
        let query = [("term", q.as_str()), ("media", "music"), ("entity", "song"), ("limit", "15"), ("country", shop)];
        let v = json(http().get("https://itunes.apple.com/search").query(&query)).await?;
        let songs = v["results"].as_array().cloned().unwrap_or_default();
        let one = |s: &Value| Some(Found { track: track(&s["trackName"], &s["artistName"], s["trackTimeMillis"].as_u64()?), clip: s["previewUrl"].as_str()?.to_owned(), same: false });
        Some(likely(t, songs.iter().filter_map(one).collect()))
    };
    let mut tries = vec![(0, 0), (0, 1), (1, 0)];
    tries.extend((2..questions.len().min(4)).map(|q| (q, 0)));
    let mut others = Vec::new();
    for (q, shop) in tries {
        let Some(q) = questions.get(q) else { continue };
        let (same, named): (Vec<_>, Vec<_>) = ask(q.clone(), shops[shop]).await?.into_iter().partition(|f| f.same);
        if !same.is_empty() {
            return Some(same);
        }
        others.extend(named);
    }
    Some(others)
}
async fn deezer(t: &Track) -> Option<Vec<Found>> {
    for q in twin::questions(t).into_iter().take(3) {
        let v = json(http().get("https://api.deezer.com/search").query(&[("q", q.as_str()), ("limit", "15")])).await?;
        let songs = v["data"].as_array().cloned().unwrap_or_default();
        let one = |s: &Value| Some(Found { track: track(&s["title"], &s["artist"]["name"], s["duration"].as_u64()? * 1000), clip: s["preview"].as_str().filter(|u| !u.is_empty())?.to_owned(), same: false });
        let found = likely(t, songs.iter().filter_map(one).collect());
        if !found.is_empty() {
            return Some(found);
        }
    }
    Some(Vec::new())
}
/// How a clip sounds, and how much of it is there only for the decoder, in ms. Apple cuts its
/// clips out of the song's own file, so they say at which sample they start to be heard.
async fn listen(url: &str) -> Option<(align::Sound, f64)> {
    let mut data = http().get(url).send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?.to_vec();
    let mp3 = url.contains(".mp3");
    if mp3 && data.starts_with(b"ID3") && data.len() > 10 {
        // An empty tag, which the decoder chokes on.
        let size = data[6..10].iter().fold(0usize, |n, b| n << 7 | (b & 0x7f) as usize);
        data.drain(..(10 + size).min(data.len()));
    }
    let work = move || {
        let skip = if mp3 { 0. } else { lead(&data).unwrap_or(0.) };
        let mut d = StreamDecoder::source(Box::new(std::io::Cursor::new(data)), if mp3 { "mp3" } else { "m4a" }).ok()?;
        Some((align::listen(&mut d, 40.), skip))
    };
    tokio::task::spawn_blocking(work).await.ok()?.filter(|(s, _)| s.secs() > 8.)
}
/// Where an MP4's edit list says that the sound starts, in ms.
fn lead(data: &[u8]) -> Option<f64> {
    let find = |name: &[u8]| data.windows(4).take(20_000).position(|w| w == name).map(|i| i + 4);
    let int = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let (edits, media) = (find(b"elst")?, find(b"mdhd")?);
    if data.get(edits)? != &0 || data.get(media)? != &0 {
        return None;
    }
    let (samples, rate) = (int(edits + 12)?, int(media + 12)?);
    (rate > 0 && samples < rate).then(|| samples as f64 * 1000. / rate as f64)
}
/// How the whole song sounds, and whether it's the copy that plays: it is if it's on the disk
/// or comes from YouTube. For the others, a light copy of the same recording does.
async fn whole(api: &ApiClient, t: &Track, cache: &AudioCache) -> Option<(align::Sound, bool)> {
    let on_disk = || cache.open(&t.uri).filter(|_| track_id(&t.uri).is_none()).and_then(|(_, f)| StreamDecoder::cached(f).ok());
    let kept = match local_files::path_for_uri(&t.uri) {
        Some(p) => StreamDecoder::file(&p).ok(),
        None => on_disk(),
    };
    if let Some(d) = kept {
        return hear(t, d).await.map(|s| (s, true));
    }
    let own = track_id(&t.uri).is_some();
    let id = match Service::of(&t.uri)? {
        Service::YouTube => Some(track_id(&t.uri)?.to_owned()),
        Service::Spotify => twin::find(api, t).await.and_then(|w| Some(track_id(&w.uri)?.to_owned())),
    };
    if let Some(id) = id {
        match rustify_youtube::engine().light(&id).await {
            Ok(d) => if let Some(s) = hear(t, d).await {
                return Some((s, own));
            },
            Err(e) => eprintln!("moment of {id}: {e}"),
        }
        // Some have no light copy, or it's cut short: then the one that's played, and if that's
        // cut short too, the way that isn't.
        for _ in 0..2 {
            if let Ok(d) = rustify_youtube::engine().aside(&id, cache).await {
                if let Some(s) = hear(t, d).await {
                    return Some((s, own));
                }
                rustify_youtube::engine().stopped(&id);
            }
        }
    }
    // It's nowhere else: its own copy is on its way if it's about to be heard.
    let since = Instant::now();
    while !own && hurried(&t.uri) && since.elapsed() < Duration::from_secs(40) {
        tokio::time::sleep(Duration::from_millis(300)).await;
        if let Some(d) = on_disk() {
            return hear(t, d).await.map(|s| (s, true));
        }
    }
    None
}
/// Listens to all of it. `None` if it isn't whole: what's best of a piece says nothing.
async fn hear(t: &Track, mut d: StreamDecoder) -> Option<align::Sound> {
    let sound = tokio::task::spawn_blocking(move || align::listen(&mut d, 1200.)).await.ok()?;
    let all = is_whole(sound.secs(), t.duration_ms);
    if !all {
        eprintln!("moment of {}: {:.0} s of {}", t.uri, sound.secs(), t.duration_ms / 1000);
    }
    all.then_some(sound)
}
fn is_whole(secs: f32, song_ms: u64) -> bool {
    secs > 6. && secs >= (song_ms as f32 / 1000.).min(1200.) * 0.8
}
/// Whether the copy that plays is on the disk, so that the moment can be told on it.
pub fn at_hand(uri: &str) -> bool {
    track_id(uri).is_none() && AudioCache::default_dir().open(uri).is_some()
}
/// A task that ends when nobody waits for it any more.
struct Side<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for Side<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl<T> Side<T> {
    async fn done(mut self) -> Option<T> {
        (&mut self.0).await.ok()
    }
}
fn aside<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> Side<T> {
    Side(tokio::spawn(work))
}
/// The clips of a song in a shop, listened to all at once, the likeliest first. `None` if the
/// shop didn't answer.
async fn clips(t: Track, shop: Shop) -> Option<Vec<(align::Sound, f64)>> {
    // They get slow when asked for much: it's better to come back another day.
    let found = async { if shop == Shop::Apple { apple(&t).await } else { deezer(&t).await } };
    let found = tokio::time::timeout(Duration::from_secs(4), found).await.ok()??;
    let all: Vec<_> = found.into_iter().take(4).map(|f| aside(async move { listen(&f.clip).await })).collect();
    let mut out = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(4);
    for one in all {
        out.extend(tokio::time::timeout_at(until, one.done()).await.ok().flatten().flatten());
    }
    Some(out)
}
/// Finds the best moment of a song. `heat` gives how much each part of it is replayed, and
/// `early` gets what's thought at first, with only the song heard. `None` if it couldn't be
/// listened to, which says nothing of the song.
pub async fn find(api: &ApiClient, t: &Track, cache: &AudioCache, heat: impl Future<Output = Option<Vec<f32>>> + Send + 'static, early: impl FnOnce(Moment)) -> Option<Moment> {
    // All of it at once: most of the time goes in waiting for somebody's answer.
    let shop = aside(clips(t.clone(), Shop::Apple));
    let other = aside(clips(t.clone(), Shop::Deezer));
    let heat = aside(heat);
    let (song, exact) = whole(api, t, cache).await?;
    let song = Arc::new(song);
    let tell = |song: Arc<align::Sound>, chosen: Option<Clip>, heat: Option<Vec<f32>>, for_now: bool| {
        let work = move || {
            let wave = moment::outline(&song, PARTS);
            let (at, long, by) = match chosen {
                Some(c) => (c.at, c.long, Some(By::Label)),
                // Without a clear moment there's still how it sounds, to draw it.
                None => moment::best(&song, heat.as_deref()).map_or((0., 0, None), |at| (at, LONG, Some(By::Ear))),
            };
            let end = (song.secs() * 1000.) as u64;
            let at = at.round() as u64;
            Some(Moment { at, long: long.min(end.saturating_sub(at)), by, exact, wave, for_now: for_now && by != Some(By::Label) })
        };
        async move { tokio::task::spawn_blocking(work).await.ok()? }
    };
    if let Some(m) = tell(song.clone(), None, None, true).await {
        early(m);
    }
    let first = shop.done().await.flatten();
    let silent = first.is_none();
    let mut chosen = inside(&song, first.unwrap_or_default(), Shop::Apple).await;
    if chosen.is_none() {
        chosen = inside(&song, other.done().await.flatten().unwrap_or_default(), Shop::Deezer).await;
    }
    let heat = if chosen.is_none() { heat.done().await.flatten() } else { None };
    tell(song, chosen, heat, silent).await
}
/// The clip among those found that is of this very song and that someone chose.
async fn inside(song: &Arc<align::Sound>, found: Vec<(align::Sound, f64)>, shop: Shop) -> Option<Clip> {
    for (sound, skip) in found {
        let song = song.clone();
        let long = (sound.secs() as f64 * 1000. - skip) as u64;
        let Ok(Some(p)) = tokio::task::spawn_blocking(move || align::place(&sound, &song)).await else { continue };
        let c = Clip { at: (p.ms + skip).max(0.), long };
        if (p.wave >= SAME || p.alike >= SURE) && c.chosen(shop) {
            return Some(c);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cut_nobody_chose_is_known() {
        let clip = |at| Clip { at, long: 30_000 };
        for at in [0., 44_952.1, 29_952.11] {
            assert!(!clip(at).chosen(Shop::Apple), "{at}");
        }
        assert!(clip(43_952.1).chosen(Shop::Apple) && clip(45_952.1).chosen(Shop::Apple) && clip(81_973.).chosen(Shop::Deezer));
        assert!(!clip(47_961.88).chosen(Shop::Deezer) && !clip(0.).chosen(Shop::Deezer));
    }
    #[test]
    fn a_piece_isnt_the_song() {
        assert!(is_whole(258., 258_613) && is_whole(230., 258_613) && is_whole(1200., 3_600_000) && is_whole(30., 0));
        assert!(!is_whole(41., 258_613) && !is_whole(3., 0));
    }
    #[test]
    fn looked_for_again_is_waited_for() {
        let uri = "spotify:track:unsure";
        from_star(true);
        note(uri, None);
        assert_eq!(starts_at(uri), Start::At(0));
        unsure(uri);
        assert_eq!(starts_at(uri), Start::Soon(None));
        note(uri, Some(9_000));
        unsure(uri);
        assert_eq!(starts_at(uri), Start::At(9_000));
        from_star(false);
    }
    #[test]
    fn a_clip_says_where_its_sound_starts() {
        let mut d = b"....elst".to_vec();
        for v in [0u32, 1, 30_001, 1008] {
            d.extend(v.to_be_bytes());
        }
        d.extend(b"mdhd");
        for v in [0u32, 0, 0, 44_100] {
            d.extend(v.to_be_bytes());
        }
        assert!((lead(&d).unwrap() - 22.857).abs() < 0.01);
        assert_eq!(lead(b"nothing"), None);
    }
}
