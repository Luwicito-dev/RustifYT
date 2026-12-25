//! What goes with what: each list a service recommended after a song is remembered, so
//! the next time there's nothing to wait for, and a suggestion can tell which song it
//! comes from. It stays in this computer.
use super::*;
use std::sync::Mutex;

/// After this long, in seconds, a list is asked for again.
const FRESH: u64 = 10 * DAY as u64;
/// Songs remembered, and how much of each list.
const SEEDS: usize = 160;
const LONG: usize = 40;

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Seed {
    title: String,
    /// When each service's list came, and its songs by their address.
    lists: [(u64, Vec<String>); 2],
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Near {
    seeds: HashMap<String, Seed>,
    songs: HashMap<String, Track>,
}
static NEAR: Mutex<Option<Near>> = Mutex::new(None);
fn path() -> PathBuf {
    user_data::data_dir().join("cache").join("near.json")
}
fn with<R>(f: impl FnOnce(&mut Near) -> R) -> R {
    let mut near = NEAR.lock().unwrap_or_else(|e| e.into_inner());
    let read = || if cfg!(test) { None } else { user_data::read_whole(&path()) };
    f(near.get_or_insert_with(|| read().unwrap_or_default()))
}
impl Near {
    fn put(&mut self, key: &str, title: &str, service: usize, list: &[Track], now: u64) {
        let list = &list[..list.len().min(LONG)];
        for t in list {
            self.songs.entry(t.uri.clone()).or_insert_with(|| t.clone());
        }
        let seed = self.seeds.entry(key.to_owned()).or_default();
        seed.title = title.to_owned();
        seed.lists[service] = (now, list.iter().map(|t| t.uri.clone()).collect());
        if self.seeds.len() > SEEDS {
            let mut ages: Vec<u64> = self.seeds.values().map(Seed::at).collect();
            ages.sort_unstable();
            let old = ages[SEEDS / 8];
            self.seeds.retain(|k, s| k == key || s.at() > old);
            let used: HashSet<&String> = self.seeds.values().flat_map(|s| s.lists.iter().flat_map(|l| &l.1)).collect();
            self.songs.retain(|u, _| used.contains(u));
        }
    }
    fn get(&self, key: &str, service: usize, oldest: u64) -> Option<Vec<Track>> {
        let (at, list) = &self.seeds.get(key)?.lists[service];
        (*at >= oldest && !list.is_empty()).then(|| list.iter().filter_map(|u| self.songs.get(u).cloned()).collect())
    }
    /// The title of the song, of those that `suit`, that most brings to `t`.
    fn from(&self, t: &Track, suit: impl Fn(&str) -> bool) -> Option<String> {
        let own = song_key(t);
        let same = |u: &String| u == &t.uri || self.songs.get(u).is_some_and(|s| s.duration_ms.abs_diff(t.duration_ms) < 5000 && song_key(s) == own);
        let place = |s: &Seed| s.lists.iter().filter_map(|l| l.1.iter().position(same)).min();
        let found = self.seeds.iter().filter(|(k, _)| **k != own && suit(k)).filter_map(|(k, s)| Some((place(s)?, k, s)));
        found.min_by_key(|(p, k, _)| (*p, *k)).map(|(_, _, s)| s.title.clone())
    }
}
impl Seed {
    fn at(&self) -> u64 {
        self.lists[0].0.max(self.lists[1].0)
    }
}
/// The list a service gave after a song: one of these days, or whichever there is.
pub fn list(t: &Track, service: usize, any: bool) -> Option<Vec<Track>> {
    let oldest = if any { 1 } else { now().saturating_sub(FRESH) };
    with(|n| n.get(&song_key(t), service, oldest))
}
pub fn keep(t: &Track, service: usize, list: &[Track]) {
    if list.is_empty() {
        return;
    }
    with(|n| n.put(&song_key(t), &t.title, service, list, now()));
    save();
}
/// Written a while after, as several come together.
fn save() {
    static WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::SeqCst;
    if cfg!(test) || WAITING.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        WAITING.store(false, SeqCst);
        if let Ok(data) = with(|n| serde_json::to_vec(n)) {
            let _ = user_data::write_whole(&path(), &data);
        }
    });
}
/// Which of the listener's songs brings to this one.
pub fn because(t: &Track, suit: impl Fn(&str) -> bool) -> Option<String> {
    // Whoever draws doesn't wait for the disk.
    NEAR.try_lock().ok()?.as_ref()?.from(t, suit)
}
pub fn forget() {
    with(|n| *n = Near::default());
    save();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(title: &str) -> Track {
        Track { uri: format!("spotify:track:{title}"), title: title.into(), artist_names: format!("De {title}"), duration_ms: 200_000, playable: true, ..Default::default() }
    }
    #[test]
    fn lists_are_remembered_and_the_oldest_leave() {
        let mut n = Near::default();
        for i in 0..SEEDS + 1 {
            n.put(&format!("seed{i}"), &format!("Título {i}"), i % 2, &[song(&format!("a{i}")), song("shared")], 1000 + i as u64);
        }
        assert!(n.seeds.len() < SEEDS && n.songs.len() == n.seeds.len() + 1);
        assert!(n.get("seed0", 0, 1).is_none());
        let last = format!("seed{SEEDS}");
        assert_eq!(n.get(&last, SEEDS % 2, 1).unwrap().len(), 2);
        assert!(n.get(&last, SEEDS % 2, 99_999).is_none(), "too old");
    }
    #[test]
    fn it_tells_which_song_brings_to_another() {
        let mut n = Near::default();
        n.put("far", "Lejos", 0, &[song("x"), song("y"), song("new")], 1);
        n.put("close", "Cerca", 1, &[song("new")], 1);
        assert_eq!(n.from(&song("new"), |_| true).as_deref(), Some("Cerca"));
        assert_eq!(n.from(&song("new"), |k| k == "far").as_deref(), Some("Lejos"));
        assert_eq!(n.from(&song("other"), |_| true), None);
    }
}
