//! Which copy of a song sounds best. What each one really is gets measured when it's opened
//! and remembered; until then it's what the account gets from that service.
use crate::twin::{self, Service};
use rustify_core::cache::AudioCache;
use rustify_core::catalog::Track;
use rustify_core::SpClient;
use rustify_audio::{align, StreamDecoder};
use rustify_youtube::convert::track_id;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

/// How a format sounds, on one scale: what Vorbis needs to sound the same, in kbps.
/// Opus does more with its bits, and AAC a little more.
pub fn score(label: &str) -> Option<f32> {
    if let Some(rest) = label.strip_prefix("FLAC") {
        return Some(if rest.contains("24") { 1100. } else { 1000. });
    }
    let rate = label.split(' ').filter_map(|w| w.parse::<f32>().ok()).find(|n| *n >= 32.)?;
    Some(if label.starts_with("Opus") {
        rate * 1.25
    } else if label.starts_with("AAC") {
        rate * 1.1
    } else {
        rate
    })
}
/// By how much YouTube's copy has to win. Spotify gets its music from the labels as they
/// made it, so when they're close it's the safe one.
const MARGIN: f32 = 1.12;

#[derive(Clone, Debug, Default)]
pub struct Choice {
    /// Play the best copy. If not, each song as it was chosen.
    pub auto: bool,
    /// What each service gives to its account, as `score` counts it.
    pub spotify: f32,
    pub youtube: f32,
    /// The service everything is heard from, whichever sounds best.
    pub always: Option<Service>,
    /// The songs for which the listener chose.
    pub picks: HashMap<String, Service>,
}
impl Choice {
    fn expected(&self, s: Service) -> f32 {
        if s == Service::Spotify { self.spotify } else { self.youtube }
    }
    /// How a copy sounds, as far as it's known.
    pub fn sound(&self, uri: &str) -> f32 {
        let Some(s) = Service::of(uri) else { return 0. };
        let expected = self.expected(s);
        let fresh = seen_now().lock().is_ok_and(|s| s.contains(uri));
        match label(uri).and_then(|l| score(&l)) {
            // Measured with these accounts, there's nothing to guess.
            Some(v) if fresh => v,
            // What was measured with another subscription doesn't count.
            Some(v) if s == Service::YouTube && (v > 240.) == (expected > 240.) => v,
            Some(v) if s == Service::Spotify && v >= expected => v,
            _ => expected,
        }
    }
    /// The one of these two copies that sounds best.
    pub fn best(&self, spotify: &str, youtube: &str) -> Service {
        // Nothing of YouTube's is above the most that Spotify gives.
        if self.sound(spotify) < 320. && self.sound(youtube) > self.sound(spotify) * MARGIN { Service::YouTube } else { Service::Spotify }
    }
    /// The one that plays by itself of a song chosen from `own`, with nothing said of it.
    pub fn plain(&self, own: Service, spotify: Option<&str>, youtube: Option<&str>) -> Service {
        match (self.always, spotify, youtube) {
            (Some(s), ..) => s,
            (None, Some(s), Some(y)) if self.auto => self.best(s, y),
            _ => own,
        }
    }
    /// Whether the other copy should play in place of this one, once found.
    pub fn swaps(&self, uri: &str, twin: &str) -> bool {
        let Some(own) = Service::of(uri) else { return false };
        match self.picks.get(uri).or(self.always.as_ref()) {
            Some(p) => *p != own,
            None if !self.auto => false,
            None if own == Service::Spotify => self.best(uri, twin) != own,
            None => self.best(twin, uri) != own,
        }
    }
    /// Whether a song may begin with one copy and go on with the other.
    pub fn leads(&self, t: &Track) -> bool {
        (self.auto || self.always.is_some() || self.picks.contains_key(&t.uri)) && t.narration.is_none() && (45_000..=900_000).contains(&t.duration_ms)
    }
    /// Whether it's worth looking for the other copy at all.
    pub fn looks(&self, t: &Track) -> bool {
        if t.duration_ms == 0 || t.duration_ms > 900_000 || t.narration.is_some() {
            return false;
        }
        match Service::of(&t.uri) {
            None => false,
            Some(own) => match self.picks.get(&t.uri).or(self.always.as_ref()) {
                Some(p) => *p != own,
                None => self.auto && match own {
                    Service::YouTube => self.sound(&t.uri) <= self.spotify * MARGIN,
                    Service::Spotify => self.sound(&t.uri) < 320. && self.youtube > self.sound(&t.uri) * MARGIN,
                },
            },
        }
    }
}

/// Writes down what happens with a song's copies, to know why one stayed as it was.
/// `copies.log`, only in this computer and of the last few hundred.
pub fn note(uri: &str, what: &str) {
    use std::io::Write;
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    let path = rustify_core::user_data::data_dir().join("copies.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 96_000) {
        if let Ok(all) = std::fs::read_to_string(&path) {
            let from = all.char_indices().map(|c| c.0).find(|i| *i >= all.len() / 2).unwrap_or(0);
            let _ = std::fs::write(&path, &all[from..]);
        }
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{now} {uri} {what}");
    }
}
/// The copies measured since the start.
fn seen_now() -> &'static Mutex<HashSet<String>> {
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SEEN.get_or_init(Mutex::default)
}
/// The account changed: what was measured with the other says nothing of this one.
pub fn forget_measures() {
    if let Ok(mut seen) = seen_now().lock() {
        seen.clear();
    }
}
type Labels = HashMap<String, String>;
fn path() -> std::path::PathBuf {
    rustify_core::user_data::data_dir().join("cache").join("sound.json")
}
fn labels() -> &'static Mutex<Labels> {
    static KNOWN: OnceLock<Mutex<Labels>> = OnceLock::new();
    KNOWN.get_or_init(|| Mutex::new(std::fs::read(path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()))
}
/// What this copy was when it was opened ("Opus 129 kbps").
pub fn label(uri: &str) -> Option<String> {
    labels().lock().ok()?.get(uri).cloned()
}
pub fn learn(uri: &str, label: &str) {
    let label = label.split(" · ").next().unwrap_or("");
    if Service::of(uri).is_none() || score(label).is_none() {
        return;
    }
    // Opened before the account's quality was ready, it says nothing of the song.
    if track_id(uri).is_some_and(|id| rustify_youtube::engine().rushed(id)) {
        return;
    }
    if let Ok(mut seen) = seen_now().lock() {
        seen.insert(uri.to_owned());
    }
    let Ok(mut all) = labels().lock() else { return };
    if all.get(uri).is_some_and(|l| l == label) {
        return;
    }
    if all.len() > 6000 {
        all.clear();
    }
    all.insert(uri.to_owned(), label.to_owned());
    let keep = all.clone();
    drop(all);
    std::thread::spawn(move || {
        static WRITING: Mutex<()> = Mutex::new(());
        let _one = WRITING.lock();
        let tmp = path().with_extension("tmp");
        let _ = path().parent().map(std::fs::create_dir_all);
        if serde_json::to_vec(&keep).is_ok_and(|d| std::fs::write(&tmp, d).is_ok()) {
            let _ = std::fs::rename(tmp, path());
        }
    });
}
/// Finds the other copy of a song and what it really is, without playing it.
pub async fn look(sp: &SpClient, t: &Track, cache: &AudioCache) {
    let Some(twin) = twin::find(sp.api(), t).await else { return };
    for uri in [&t.uri, &twin.uri] {
        let known = seen_now().lock().is_ok_and(|s| s.contains(uri.as_str()));
        if let Some(id) = track_id(uri).filter(|_| !known) {
            if let Ok(info) = rustify_youtube::engine().sound(id, cache).await {
                learn(uri, &info.label());
            }
        }
    }
}
/// Downloads Spotify's copy, unless it's one it won't give.
pub async fn bring(sp: &SpClient, uri: &str, cache: &AudioCache) -> Result<(u32, std::sync::Arc<Vec<u8>>), rustify_core::SpotifyError> {
    use rustify_core::SpotifyError::Status;
    if crate::pace::refused(uri) {
        return Err(Status { status: 403, body: "not for this account".into() });
    }
    // Two that want it at once ask once.
    let _coming = loop {
        match Coming::new(uri) {
            Some(c) => break c,
            None => tokio::time::sleep(std::time::Duration::from_millis(60)).await,
        }
    };
    let since = std::time::Instant::now();
    let got = sp.fetch_decrypted_ogg_cached(uri, Some(cache)).await;
    if got.is_ok() {
        crate::speed::took(Service::Spotify, since.elapsed());
    }
    crate::pace::answered(uri, got.is_ok(), matches!(got, Err(Status { status: 403, .. })));
    if matches!(got, Err(Status { status: 429, .. })) {
        crate::pace::told();
    }
    if let Err(e) = &got {
        note(uri, &format!("didn't come: {e}"));
    }
    got
}
/// A song on its way from Spotify.
struct Coming(String);
impl Coming {
    fn all() -> std::sync::MutexGuard<'static, HashSet<String>> {
        static ALL: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        ALL.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
    }
    fn new(uri: &str) -> Option<Self> {
        Self::all().insert(uri.to_owned()).then(|| Self(uri.to_owned()))
    }
}
impl Drop for Coming {
    fn drop(&mut self) {
        Self::all().remove(&self.0);
    }
}
/// The copy of the song that's being heard: it goes before any other, and it's asked for until
/// it comes, for as long as it's wanted. False if Spotify doesn't have it for this account.
pub async fn insist(sp: &SpClient, uri: &str, cache: &AudioCache, wanted: impl Fn() -> bool) -> bool {
    use std::time::Duration;
    let _first = crate::pace::first(uri);
    let mut tries = 0;
    while wanted() {
        if cache.open(uri).is_some() {
            return true;
        }
        if rustify_core::spclient::resting().is_some() {
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        }
        crate::pace::now();
        match bring(sp, uri, cache).await {
            Ok(_) => return true,
            Err(e) if e.is_passing() && tries < 12 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(700)).await;
            }
            Err(_) => return false,
        }
    }
    false
}
/// A copy ready to be read, downloaded if it wasn't.
pub async fn decoder(sp: &SpClient, uri: &str, cache: &AudioCache) -> Option<StreamDecoder> {
    if let Some(id) = track_id(uri) {
        return rustify_youtube::engine().open(id, cache).await.ok().map(|o| o.decoder);
    }
    if cache.open(uri).is_none() {
        bring(sp, uri, cache).await.ok()?;
    }
    cache.open(uri).and_then(|(_, f)| StreamDecoder::cached(f).ok())
}
/// A copy open to be heard, and what's known of it.
pub struct Copy {
    pub format: u32,
    /// What YouTube says it is.
    pub label: String,
    /// 0 when it isn't told.
    pub long: u64,
    pub decoder: StreamDecoder,
}
pub async fn open(sp: &SpClient, uri: &str, cache: &AudioCache) -> Option<Copy> {
    if let Some(id) = track_id(uri) {
        let o = rustify_youtube::engine().open(id, cache).await.ok()?;
        return Some(Copy { format: crate::YOUTUBE, label: o.info.label(), long: o.info.duration_ms, decoder: o.decoder });
    }
    if cache.open(uri).is_none() {
        bring(sp, uri, cache).await.ok()?;
    }
    let (format, file) = cache.open(uri)?;
    Some(Copy { format, label: String::new(), long: 0, decoder: StreamDecoder::cached(file).ok()? })
}
/// Gets the copy `to` ready and says how much further it is than `from`, in ms.
pub async fn beside(sp: &SpClient, from: &str, to: &str, cache: &AudioCache) -> Option<i64> {
    let b = decoder(sp, to, cache).await?;
    // Without the one that's playing at hand they're taken to start together.
    let a = if track_id(from).is_some() || cache.open(from).is_some() { decoder(sp, from, cache).await } else { None };
    let Some(a) = a else { return Some(0) };
    let work = move || {
        let (mut a, mut b) = (a, b);
        let other = std::thread::spawn(move || align::listen(&mut b, 50.));
        let a = align::listen(&mut a, 40.);
        align::together(&a, &other.join().ok()?, 9., 26., 8.)
    };
    // The one that's heard may still be coming, and slowly: the other doesn't wait for all of it.
    match tokio::time::timeout(std::time::Duration::from_secs(15), tokio::task::spawn_blocking(work)).await {
        Ok(found) => Some(found.ok()?.unwrap_or(0)),
        Err(_) => {
            note(to, "couldn't be compared in time");
            Some(0)
        }
    }
}
/// The times of a video for those of the song that's heard. Empty if it isn't in it.
pub async fn film_times(sp: &SpClient, heard: &str, video: &str, cache: &AudioCache) -> Vec<(u64, i64)> {
    if heard == video {
        return vec![(0, 0)];
    }
    let (Some(a), Some(b)) = (decoder(sp, heard, cache).await, decoder(sp, video, cache).await) else { return vec![] };
    let work = move || {
        let (mut a, mut b) = (a, b);
        let other = std::thread::spawn(move || align::onsets(&mut b, 1200.));
        let a = align::onsets(&mut a, 900.);
        align::map(&a, &other.join().unwrap_or_default())
    };
    tokio::task::spawn_blocking(work).await.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn choice(spotify: f32, youtube: f32) -> Choice {
        Choice { auto: true, spotify, youtube, ..Default::default() }
    }
    fn song(uri: &str) -> Track {
        Track { uri: uri.into(), duration_ms: 200_000, ..Default::default() }
    }
    const S: &str = "spotify:track:rate";
    const Y: &str = "youtube:track:rate";
    #[test]
    fn formats_on_one_scale() {
        let s = |l| score(l).unwrap();
        assert!(s("FLAC 24-bit") > s("FLAC 16-bit") && s("FLAC 16-bit") > s("Ogg Vorbis 320 kbps"));
        assert!(s("Ogg Vorbis 320 kbps") > s("AAC 256 kbps") && s("AAC 256 kbps") > s("Ogg Vorbis 160 kbps") * MARGIN);
        assert!(s("Opus 129 kbps") < s("Ogg Vorbis 160 kbps") * MARGIN);
        assert_eq!(score("Finding more music…"), None);
    }
    #[test]
    fn the_better_copy_plays_unless_the_listener_chose() {
        // Free on both: Spotify's, wherever it was chosen.
        let mut c = choice(160., 161.);
        assert!(c.looks(&song(Y)) && c.swaps(Y, S));
        assert!(!c.looks(&song(S)) && !c.swaps(S, Y));
        c.picks.insert(S.into(), Service::YouTube);
        c.picks.insert(Y.into(), Service::YouTube);
        assert!(c.looks(&song(S)) && c.swaps(S, Y));
        assert!(!c.looks(&song(Y)) && !c.swaps(Y, S));
        // Premium only on YouTube.
        let c = choice(160., 282.);
        assert!(c.swaps(S, Y) && !c.swaps(Y, S));
        // Premium on both, and each as it is.
        assert!(choice(320., 282.).swaps(Y, S));
        let own = Choice { auto: false, ..choice(320., 160.) };
        assert!(!own.looks(&song(Y)) && !own.leads(&song(S)) && choice(320., 282.).leads(&song(S)));
        // Everything from one of them, whichever sounds best; a song chosen by hand goes first.
        let mut c = Choice { always: Some(Service::Spotify), ..choice(160., 282.) };
        assert!(c.looks(&song(Y)) && c.swaps(Y, S) && !c.looks(&song(S)) && !c.swaps(S, Y));
        assert_eq!(c.plain(Service::YouTube, Some(S), Some(Y)), Service::Spotify);
        c.picks.insert(S.into(), Service::YouTube);
        assert!(c.swaps(S, Y));
    }
}
