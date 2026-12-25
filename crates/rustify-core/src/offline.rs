//! What's downloaded to be heard with no connection: the songs asked for, one by one or as whole
//! lists, and the file of each. The files belong to the app and to the account they came with:
//! they only play while [`allow`] says that account still takes music offline.
use crate::catalog::{ImageSet, Track};
use crate::user_data;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

/// The file that plays when a song is asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Copy {
    /// The song it's really from, which may be the other service's copy.
    pub from: String,
    pub format: u32,
    pub bytes: u64,
    pub kbps: u32,
}
/// A list downloaded whole.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct List {
    pub uri: String,
    pub title: String,
    pub by: String,
    pub art: ImageSet,
    pub album: bool,
    pub tracks: Vec<Track>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    lists: Vec<List>,
    /// Songs asked for by themselves, the latest first.
    songs: Vec<Track>,
    have: HashMap<String, Copy>,
    paused: bool,
}
/// How a song is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// Nobody asked for it.
    No,
    Waiting,
    /// On its way: how much of it is here.
    Coming(f32),
    Here,
    /// There's no copy of it that can be downloaded.
    Never,
}
/// How a list is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sum {
    pub all: usize,
    pub here: usize,
    pub never: usize,
    pub bytes: u64,
}
impl Sum {
    /// Everything that could come is here.
    pub fn whole(&self) -> bool {
        self.here > 0 && self.here + self.never >= self.all
    }
    pub fn part(&self) -> f32 {
        self.here as f32 / self.all.saturating_sub(self.never).max(1) as f32
    }
}

#[derive(Default)]
struct Store {
    saved: Saved,
    /// Every song asked for, whichever way.
    want: HashSet<String>,
    coming: HashMap<String, f32>,
    never: HashSet<String>,
    /// Failed for now: it waits, and is tried again after a while.
    later: HashSet<String>,
}
static STORE: Mutex<Option<Store>> = Mutex::new(None);
static REVISION: AtomicU64 = AtomicU64::new(1);
static ALLOWED: AtomicBool = AtomicBool::new(false);
static DOWN: AtomicBool = AtomicBool::new(false);

pub fn dir() -> PathBuf {
    // Each test program has its own.
    if cfg!(test) || std::env::var_os("RUSTIFY_OFFLINE").is_some() {
        return std::env::var_os("RUSTIFY_OFFLINE").map_or_else(|| std::env::temp_dir().join(format!("rustify-offline-{}", std::process::id())), PathBuf::from);
    }
    user_data::data_dir().join("offline")
}
fn index() -> PathBuf {
    dir().join("index.json")
}
fn file(from: &str) -> PathBuf {
    let raw = from.strip_prefix("spotify:track:").unwrap_or(from);
    let name: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect();
    dir().join(format!("{name}.song"))
}
fn open_store() -> MutexGuard<'static, Option<Store>> {
    let mut all = STORE.lock().unwrap_or_else(|e| e.into_inner());
    if all.is_none() {
        let mut saved: Saved = user_data::read_whole(&index()).unwrap_or_default();
        // A file that's gone, or cut short, is downloaded again.
        saved.have.retain(|_, c| fs::metadata(file(&c.from)).is_ok_and(|m| m.len() == c.bytes));
        let mut store = Store { saved, ..Default::default() };
        store.count();
        *all = Some(store);
    }
    all
}
fn with<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    f(open_store().as_mut().expect("just opened"))
}
/// Local files are always here.
fn own(uri: &str) -> bool {
    crate::local_files::is_local_uri(uri)
}
/// Whether it's something that can be downloaded at all.
fn song(t: &Track) -> bool {
    t.narration.is_none() && t.playable && !t.uri.is_empty() && !own(&t.uri)
}

impl Store {
    fn count(&mut self) {
        self.want = self.saved.lists.iter().flat_map(|l| &l.tracks).chain(&self.saved.songs).filter(|t| song(t)).map(|t| t.uri.clone()).collect();
    }
    /// Lets go of the files nothing asks for any more.
    fn sweep(&mut self) {
        let want = &self.want;
        self.saved.have.retain(|uri, _| want.contains(uri));
        let used: HashSet<PathBuf> = self.saved.have.values().map(|c| file(&c.from)).collect();
        for f in fs::read_dir(dir()).into_iter().flatten().flatten() {
            let path = f.path();
            if path.extension().is_some_and(|e| e == "song") && !used.contains(&path) {
                // One that's playing goes the next time.
                let _ = fs::remove_file(path);
            }
        }
    }
    fn changed(&mut self) {
        self.count();
        self.save();
    }
    fn save(&self) {
        REVISION.fetch_add(1, Relaxed);
        static TURN: AtomicU64 = AtomicU64::new(0);
        static WRITTEN: Mutex<u64> = Mutex::new(0);
        let Ok(data) = serde_json::to_vec(&self.saved) else { return };
        let turn = TURN.fetch_add(1, Relaxed) + 1;
        let write = move || {
            let mut last = WRITTEN.lock().unwrap_or_else(|e| e.into_inner());
            if *last < turn {
                match user_data::write_whole(&index(), &data) {
                    Ok(()) => *last = turn,
                    Err(e) => eprintln!("offline: couldn't save the list: {e}"),
                }
            }
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) if !cfg!(test) => drop(rt.spawn_blocking(write)),
            _ => write(),
        }
    }
    fn state(&self, uri: &str) -> State {
        if self.saved.have.contains_key(uri) {
            State::Here
        } else if !self.want.contains(uri) {
            State::No
        } else if let Some(&part) = self.coming.get(uri) {
            State::Coming(part)
        } else if self.never.contains(uri) {
            State::Never
        } else {
            State::Waiting
        }
    }
    fn sum(&self, tracks: &[Track]) -> Sum {
        let mut out = Sum::default();
        let mut seen = HashSet::new();
        for t in tracks.iter().filter(|t| seen.insert(t.uri.as_str())) {
            out.all += 1;
            match self.saved.have.get(&t.uri) {
                Some(c) => {
                    out.here += 1;
                    out.bytes += c.bytes;
                }
                None if own(&t.uri) => out.here += 1,
                None if !song(t) || self.never.contains(&t.uri) => out.never += 1,
                None => (),
            }
        }
        out
    }
}

/// Changes with anything downloaded, asked for or removed.
pub fn revision() -> u64 {
    REVISION.load(Relaxed)
}
/// Clears what was left over. Once each time the app is opened.
pub fn tidy() {
    with(|s| s.sweep());
}
/// Whether the account the files came with still takes music offline.
pub fn allow(on: bool) {
    if ALLOWED.swap(on, Relaxed) != on {
        REVISION.fetch_add(1, Relaxed);
    }
}
pub fn allowed() -> bool {
    ALLOWED.load(Relaxed)
}
/// Whether there's a connection, as far as anyone has seen.
pub fn network(on: bool) {
    if DOWN.swap(!on, Relaxed) == on {
        REVISION.fetch_add(1, Relaxed);
    }
}
pub fn no_network() -> bool {
    DOWN.load(Relaxed)
}
pub fn state(uri: &str) -> State {
    with(|s| s.state(uri))
}
/// Whether it can be heard with no connection.
pub fn here(uri: &str) -> bool {
    own(uri) || copy(uri).is_some()
}
/// What plays in place of `uri`, if it's downloaded.
pub fn copy(uri: &str) -> Option<Copy> {
    if !allowed() {
        return None;
    }
    with(|s| s.saved.have.get(uri).cloned())
}
/// The file downloaded from `from` itself.
pub fn open(from: &str) -> Option<(u32, File)> {
    if !allowed() {
        return None;
    }
    let format = with(|s| s.saved.have.values().find(|c| c.from == from).map(|c| c.format))?;
    Some((format, File::open(file(from)).ok()?))
}
/// The file from `from` can't be read: it has to be downloaded again.
pub fn broken(from: &str) {
    with(|s| {
        let had = s.saved.have.len();
        s.saved.have.retain(|_, c| c.from != from);
        if s.saved.have.len() != had {
            let _ = fs::remove_file(file(from));
            s.save();
        }
    });
}
pub fn lists() -> Vec<List> {
    with(|s| s.saved.lists.clone())
}
pub fn list(uri: &str) -> Option<List> {
    with(|s| s.saved.lists.iter().find(|l| l.uri == uri).cloned())
}
pub fn has_list(uri: &str) -> bool {
    with(|s| s.saved.lists.iter().any(|l| l.uri == uri))
}
/// The songs asked for by themselves.
pub fn songs() -> Vec<Track> {
    with(|s| s.saved.songs.clone())
}
/// Every downloaded song once, the ones asked for by themselves first.
pub fn all_here() -> Vec<Track> {
    with(|s| {
        let mut seen = HashSet::new();
        s.saved.songs.iter().chain(s.saved.lists.iter().flat_map(|l| &l.tracks)).filter(|t| s.saved.have.contains_key(&t.uri) && seen.insert(t.uri.clone())).cloned().collect()
    })
}
pub fn sum(tracks: &[Track]) -> Sum {
    with(|s| s.sum(tracks))
}
/// All of it: how many songs were asked for, how many are here, and what they take.
pub fn total() -> Sum {
    with(|s| {
        let mut out = Sum { all: s.want.len(), here: s.saved.have.len(), never: s.want.iter().filter(|u| s.never.contains(*u)).count(), bytes: 0 };
        let mut seen = HashSet::new();
        out.bytes = s.saved.have.values().filter(|c| seen.insert(c.from.as_str())).map(|c| c.bytes).sum();
        out
    })
}
pub fn paused() -> bool {
    with(|s| s.saved.paused)
}
pub fn pause(on: bool) {
    with(|s| {
        s.saved.paused = on;
        s.save();
    });
}
/// Asks for a list, or brings one up to date: what's new in it will come, what left goes.
pub fn keep_list(list: List) {
    with(|s| {
        for t in &list.tracks {
            s.later.remove(&t.uri);
        }
        match s.saved.lists.iter_mut().find(|l| l.uri == list.uri) {
            Some(old) => *old = list,
            None => s.saved.lists.insert(0, list),
        }
        s.changed();
        s.sweep();
    });
}
pub fn drop_list(uri: &str) {
    with(|s| {
        s.saved.lists.retain(|l| l.uri != uri);
        s.changed();
        s.sweep();
    });
}
pub fn keep_song(t: &Track) {
    with(|s| {
        s.never.remove(&t.uri);
        s.later.remove(&t.uri);
        if song(t) && !s.saved.songs.iter().any(|x| x.uri == t.uri) {
            s.saved.songs.insert(0, t.clone());
        }
        s.changed();
    });
}
/// False if it goes on being part of a downloaded list.
pub fn drop_song(uri: &str) -> bool {
    with(|s| {
        s.saved.songs.retain(|x| x.uri != uri);
        s.changed();
        s.sweep();
        !s.want.contains(uri)
    })
}
pub fn drop_all() {
    with(|s| {
        s.saved.lists.clear();
        s.saved.songs.clear();
        s.changed();
        s.sweep();
    });
}
/// Tries again with what couldn't come.
pub fn again() {
    with(|s| {
        s.never.clear();
        s.later.clear();
    });
    REVISION.fetch_add(1, Relaxed);
}
/// The ones that failed for a moment get another turn.
pub fn retry_later() {
    with(|s| s.later.clear());
    REVISION.fetch_add(1, Relaxed);
}
/// The next song to download, taken so that nobody else brings it too.
pub fn take() -> Option<Track> {
    with(|s| {
        if s.saved.paused {
            return None;
        }
        let next = s.saved.songs.iter().chain(s.saved.lists.iter().flat_map(|l| &l.tracks)).find(|t| song(t) && !s.later.contains(&t.uri) && s.state(&t.uri) == State::Waiting).cloned()?;
        s.coming.insert(next.uri.clone(), 0.);
        REVISION.fetch_add(1, Relaxed);
        Some(next)
    })
}
/// A file that's here already because another song plays from it.
pub fn shared(uri: &str, from: &str) -> bool {
    with(|s| {
        let Some(c) = s.saved.have.values().find(|c| c.from == from).cloned() else { return false };
        s.coming.remove(uri);
        s.saved.have.insert(uri.to_owned(), c);
        s.save();
        true
    })
}
pub fn progress(uri: &str, part: f32) {
    with(|s| {
        if let Some(p) = s.coming.get_mut(uri) {
            *p = part;
        }
    });
}
/// Whether it's still wanted, while it comes.
pub fn wanted(uri: &str) -> bool {
    with(|s| s.want.contains(uri) && !s.saved.paused)
}
/// Its file is whole: it's kept.
pub fn put(uri: &str, copy: Copy, data: &[u8]) -> std::io::Result<()> {
    let path = file(&copy.from);
    fs::create_dir_all(dir())?;
    let tmp = path.with_extension(format!("{}.tmp", REVISION.fetch_add(1, Relaxed)));
    let done = fs::write(&tmp, data).and_then(|()| fs::rename(&tmp, &path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done?;
    with(|s| {
        s.coming.remove(uri);
        if s.want.contains(uri) {
            s.saved.have.insert(uri.to_owned(), Copy { bytes: data.len() as u64, ..copy });
            s.save();
        } else {
            s.sweep();
        }
    });
    Ok(())
}
/// It didn't come: for good if there's no copy of it, or only for now.
pub fn missed(uri: &str, forever: bool) {
    with(|s| {
        s.coming.remove(uri);
        if forever {
            s.never.insert(uri.to_owned());
        } else {
            s.later.insert(uri.to_owned());
        }
    });
    REVISION.fetch_add(1, Relaxed);
}
/// Its turn is given back untouched.
pub fn put_back(uri: &str) {
    with(|s| s.coming.remove(uri));
    REVISION.fetch_add(1, Relaxed);
}

#[test]
fn a_list_is_kept_and_let_go() {
    let _ = fs::remove_dir_all(dir());
    let t = |u: &str| Track { uri: format!("spotify:track:{u}"), playable: true, ..Default::default() };
    let l = |ts: &[&str]| List { uri: "l".into(), tracks: ts.iter().map(|u| t(u)).collect(), ..Default::default() };
    let put_one = |u: &str, from: &str| put(&t(u).uri, Copy { from: from.into(), format: 774, kbps: 256, bytes: 0 }, &[7; 900]).unwrap();
    allow(true);
    keep_list(l(&["a", "b", "c"]));
    keep_song(&t("a"));
    assert_eq!(take().unwrap().uri, t("a").uri);
    assert_eq!(state(&t("a").uri), State::Coming(0.));
    put_one("a", "youtube:track:aa");
    assert!(here(&t("a").uri) && open("youtube:track:aa").is_some());
    // Without the account that brought them, they wait.
    allow(false);
    assert!(!here(&t("a").uri) && open("youtube:track:aa").is_none());
    allow(true);
    let b = take().unwrap();
    // A failure of the moment isn't the end of the song, nor does it pass for downloaded.
    missed(&b.uri, false);
    assert_eq!(state(&b.uri), State::Waiting);
    assert!(!sum(&l(&["a", "b", "c"]).tracks).whole());
    retry_later();
    assert_eq!(take().unwrap().uri, b.uri);
    missed(&b.uri, true);
    assert_eq!(state(&b.uri), State::Never);
    let c = take().unwrap();
    assert!(shared(&c.uri, "youtube:track:aa") && take().is_none());
    let sum = sum(&l(&["a", "b", "c"]).tracks);
    assert!(sum.whole() && sum.here == 2 && sum.never == 1);
    assert_eq!(total().bytes, 900);
    // It's still asked for by itself.
    drop_list("l");
    assert!(here(&t("a").uri) && !here(&c.uri));
    assert!(drop_song(&t("a").uri) && open("youtube:track:aa").is_none());
    assert!(!file("youtube:track:aa").exists());
    // Kept through a restart, and a file that went is asked for again.
    keep_list(l(&["a"]));
    take().unwrap();
    put_one("a", "youtube:track:aa");
    *STORE.lock().unwrap() = None;
    assert!(here(&t("a").uri));
    fs::remove_file(file("youtube:track:aa")).unwrap();
    *STORE.lock().unwrap() = None;
    assert_eq!(state(&t("a").uri), State::Waiting);
    let _ = fs::remove_dir_all(dir());
}
