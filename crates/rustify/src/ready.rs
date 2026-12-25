//! Pages seen before, kept on disk: they open at once and put themselves up to date behind.
//! And those pointed at, asked for before they're pressed.
use super::*;
use rustify_core::catalog::{AlbumPage, ArtistPage, PlaylistPage};
use std::path::Path;
use std::sync::Mutex;

/// What they may take before the ones not seen for longest go.
const MOST: u64 = 60 * 1024 * 1024;
/// Longer lists take about as long to read as to ask for.
const LONGEST: usize = 4000;

static ACCOUNT: Mutex<String> = Mutex::new(String::new());

#[derive(serde::Serialize, serde::Deserialize)]
enum Kept {
    List(PlaylistPage),
    Album(AlbumPage),
    Artist(ArtistPage),
    Library(LibraryV3),
}
fn dir() -> PathBuf {
    user_data::data_dir().join("cache").join("pages")
}
/// Whose they are: each account has its own.
pub fn of(account: &str) {
    if let Ok(mut a) = ACCOUNT.lock() {
        *a = account.to_owned();
    }
    std::thread::spawn(|| covers::tidy(&dir(), MOST));
}
/// The account changed, and what it sees with it.
pub fn forget() {
    let _ = std::fs::remove_dir_all(dir());
}
/// What a page is kept as, if it's of those that are.
fn name(r: &Route) -> Option<String> {
    let kept = match r {
        Route::Library(f) => f.is_empty(),
        Route::Item(u, 0) => !lists::is_mixed(u) && (u == LIKED || matches!(u.split(':').nth(1), Some("playlist" | "album" | "artist"))),
        _ => false,
    };
    kept.then(|| format!("{}|{r:?}", ACCOUNT.lock().map(|a| a.clone()).unwrap_or_default()))
}
/// The lists the services make change by themselves: an old one would be another list.
fn passing_list(uri: &str) -> bool {
    uri.starts_with("spotify:playlist:37i9") || uri.starts_with("youtube:playlist:RD") || uri.starts_with("youtube:playlist:LRYR")
}
fn read(dir: &Path, r: &Route) -> Option<Page> {
    let name = name(r)?;
    if passing_list(r.uri()) {
        let made = std::fs::metadata(covers::place(dir, &name)).ok()?.modified().ok()?;
        if made.elapsed().map_or(true, |t| t > Duration::from_secs(4 * 3600)) {
            return None;
        }
    }
    Some(match serde_json::from_slice(&covers::get(dir, &name)?).ok()? {
        Kept::List(p) => Page::List(p),
        Kept::Album(p) => Page::Album(p),
        Kept::Artist(p) => Page::Artist(p),
        Kept::Library(p) => Page::Library(p),
    })
}
fn write(dir: &Path, r: &Route, page: &Page) {
    let Some(name) = name(r) else { return };
    let kept = match page {
        Page::List(p) if p.tracks.is_empty() || p.tracks.len() > LONGEST => return covers::drop_one(dir, &name),
        Page::List(p) => Kept::List(p.clone()),
        Page::Album(p) => Kept::Album(p.clone()),
        Page::Artist(p) => Kept::Artist(p.clone()),
        Page::Library(p) => Kept::Library(p.clone()),
        _ => return,
    };
    if let Ok(data) = serde_json::to_vec(&kept) {
        covers::put(dir, &name, &data);
    }
}
/// The page as it was the last time.
pub async fn get(r: &Route) -> Option<Page> {
    if cfg!(test) || name(r).is_none() {
        return None;
    }
    let r = r.clone();
    tokio::task::spawn_blocking(move || read(&dir(), &r)).await.ok().flatten()
}
pub fn put(r: &Route, page: &Arc<Page>) {
    if cfg!(test) || name(r).is_none() {
        return;
    }
    let (r, page) = (r.clone(), page.clone());
    tokio::task::spawn_blocking(move || write(&dir(), &r, &page));
}

fn tryouts() -> String {
    format!("{}|tryouts", ACCOUNT.lock().map(|a| a.clone()).unwrap_or_default())
}
/// The last songs found to try, to begin with the next time.
pub fn put_tryouts(songs: Vec<Track>) {
    if cfg!(test) {
        return;
    }
    tokio::task::spawn_blocking(move || {
        if let Ok(data) = serde_json::to_vec(&songs) {
            covers::put(&dir(), &tryouts(), &data);
        }
    });
}
pub fn get_tryouts() -> Vec<Track> {
    if cfg!(test) {
        return Vec::new();
    }
    covers::get(&dir(), &tryouts()).and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

impl Desk {
    /// Asks for the page of what the pointer is on, before it's pressed.
    pub fn warm_page(&mut self, ctx: &mut Context) {
        /// Passing over things on the way to another isn't pointing at them.
        const STILL: f64 = 0.11;
        if self.fingers() {
            return;
        }
        let target = ctx.input.pointer.filter(|_| ctx.input.focused).and_then(|p| {
            // The one drawn last is the one on top.
            let (_, menu) = self.v.right_targets.iter().rev().find(|(a, _)| a.contains(p))?;
            let uri = match menu {
                menus::Menu::Artist { uri, .. } => uri,
                menus::Menu::Library(i) => &i.uri,
                menus::Menu::Details(uri, ..) => uri,
                _ => return None,
            };
            let r = Route::item(uri);
            (name(&r).is_some() && uri != rustify_core::dj::URI).then_some(r)
        });
        let Some(r) = target else {
            self.v.pointed = None;
            return;
        };
        if self.pages.contains_key(&r) || self.loading.contains_key(&r) || self.errors.contains_key(&r) {
            return;
        }
        let since = match &self.v.pointed {
            Some((old, at)) if *old == r => *at,
            _ => {
                self.v.pointed = Some((r.clone(), ctx.time));
                ctx.time
            }
        };
        // The page being opened goes first.
        if self.loading.len() > 3 && !ctx.input.pressed {
            return;
        }
        if ctx.time - since >= STILL || ctx.input.pressed {
            self.ensure(&r);
        } else {
            ctx.request_repaint_after(Duration::from_secs_f64((STILL - (ctx.time - since)).max(0.01)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_page_comes_back_as_it_was() {
        let dir = std::env::temp_dir().join(format!("rustifyt-pages-{}", std::process::id()));
        let r = Route::item("spotify:playlist:abc");
        let song = Track { uri: "spotify:track:1".into(), title: "Una".into(), ..Default::default() };
        let page = PlaylistPage { uri: "spotify:playlist:abc".into(), title: "Mía".into(), uids: vec!["u1".into()], tracks: vec![song], ..Default::default() };
        write(&dir, &r, &Page::List(page.clone()));
        let Some(Page::List(back)) = read(&dir, &r) else { panic!("it wasn't kept") };
        assert_eq!((back.title, back.uids, back.tracks[0].title.as_str()), (page.title.clone(), page.uids.clone(), "Una"));
        assert!(read(&dir, &Route::item("spotify:playlist:other")).is_none());
        // One left empty isn't brought back full.
        write(&dir, &r, &Page::List(PlaylistPage { tracks: vec![], ..page }));
        assert!(read(&dir, &r).is_none());
        // Neither searches, nor the lists made here, which are on disk already.
        assert!(name(&Route::Search("x".into())).is_none() && name(&Route::item("rustify:list:1")).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
