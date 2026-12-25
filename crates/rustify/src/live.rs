//! What changes elsewhere shows here by itself: a list made on the phone, a song saved on the
//! web. Spotify tells when something of the account changes. YouTube Music doesn't, so it's
//! looked at now and then, and as soon as the window is back in front.
use super::*;

/// The least there is between two looks when the window comes back.
const SOON: f64 = 8.;
/// How often it's looked at whether the plan changed: sooner for who could have just paid.
const PLAN: [f64; 2] = [240., 1800.];

/// What a page is made of, to tell whether it changed. The library's order changes just by
/// listening, so it isn't part of it.
pub(super) fn print(p: &Page) -> Vec<String> {
    match p {
        Page::Library(l) => {
            let mut all: Vec<_> = l.items.iter().map(|i| format!("{}|{}|{}|{:?}", i.uri, i.name, i.pinned, i.count)).collect();
            all.sort_unstable();
            all
        }
        Page::List(l) => [&l.title, &l.description].into_iter().chain(l.tracks.iter().map(|t| &t.uri)).cloned().collect(),
        _ => Vec::new(),
    }
}
/// Whether nothing would be seen to change from one to the other.
pub(super) fn same(old: &Page, new: &Page) -> bool {
    match (old, new) {
        (Page::Album(a), Page::Album(b)) => a.title == b.title && a.tracks.iter().map(|t| &t.uri).eq(b.tracks.iter().map(|t| &t.uri)),
        // In the order things were heard, which is what's seen.
        (Page::Library(a), Page::Library(b)) => print(old) == print(new) && a.items.iter().map(|i| &i.uri).eq(b.items.iter().map(|i| &i.uri)),
        // The same song put back is another row, and it's by its row that it's taken out.
        (Page::List(a), Page::List(b)) => print(old) == print(new) && a.uids == b.uids && a.art.sources.first().map(|s| &s.url) == b.art.sources.first().map(|s| &s.url),
        _ => false,
    }
}
/// The page a notice of Spotify's is about, besides the library.
fn about(of: &str) -> Option<Route> {
    if of.starts_with("hm://collection/") {
        return Some(Route::item(LIKED));
    }
    let id = of.strip_prefix("hm://playlist/v2/playlist/")?.split(['/', '?']).next()?;
    (!id.is_empty()).then(|| Route::item(&format!("spotify:playlist:{id}")))
}

impl Desk {
    pub fn live_tick(&mut self, ctx: &mut Context) {
        if cfg!(test) {
            return;
        }
        if rustify_core::data::is_away() {
            // Nobody sees what changes: it's all looked at on coming back.
            self.v.was_here = false;
            return;
        }
        let here = ctx.input.focused;
        let back = here && !self.v.was_here;
        self.v.was_here = here;
        if !self.jobs.guest {
            let paid = copies::premium(&self.v.plan);
            let wait = if back && !paid { 15. } else { PLAN[paid as usize] };
            if ctx.time - self.v.plan_asked > wait {
                self.v.plan_asked = ctx.time;
                self.jobs.plan();
            }
        }
        let mut wanted = vec![Route::library()];
        if !lists::is_mixed(self.route.uri()) && matches!(self.pages.get(&self.route).map(AsRef::as_ref), Some(Page::List(_))) {
            wanted.push(self.route.clone());
        }
        wanted.extend(self.v.nudged.iter().filter(|r| **r != self.route).cloned());
        for r in wanted {
            let Some(page) = self.pages.get(&r) else {
                self.v.nudged.remove(&r);
                continue;
            };
            if self.pending.is_some() || self.loading.contains_key(&r) {
                continue;
            }
            let every = match () {
                _ if r == Route::library() => if here { 40. } else { 90. },
                _ if youtube::is_youtube(r.uri()) => if here { 60. } else { 180. },
                _ => 240.,
            };
            // A phone pays for each look with battery and data. Spotify tells by itself what
            // changes, and coming back to the app looks again.
            let every = if self.fingers() { every * if here { 6. } else { 30. } } else { every };
            let (last, at) = self.v.looks.entry(r.clone()).or_insert((ctx.time, ctx.time + every));
            if back && ctx.time - *last > SOON {
                *at = ctx.time;
            }
            if ctx.time < *at {
                ctx.request_repaint_after(Duration::from_secs_f64((*at - ctx.time).clamp(0.05, 60.)));
                continue;
            }
            (*last, *at) = (ctx.time, ctx.time + every);
            self.jobs.look(r.clone(), page.clone(), self.v.revision);
            self.v.nudged.remove(&r);
        }
    }
    /// Spotify says something changed: it's looked at once it has settled.
    pub fn nudge(&mut self, ctx: &mut Context, of: &str) {
        let at = ctx.time + 1.2;
        let mut soon = |r: Route| {
            let look = self.v.looks.entry(r.clone()).or_insert((ctx.time, at));
            look.1 = look.1.min(at);
            self.v.nudged.insert(r);
        };
        if let Some(r) = about(of) {
            soon(r);
        }
        soon(Route::library());
        ctx.request_repaint_after(Duration::from_millis(1250));
    }
    /// Puts the new page in the place of the old one, and says which lists are new.
    pub fn freshen(&mut self, ctx: &mut Context, r: Route, revision: u64, page: Arc<Page>) {
        if self.loading.contains_key(&r) {
            return;
        }
        // Something was changed here meanwhile: what came may be from before that. It's looked at
        // again in a while, as the page there may be an old one.
        let changes = matches!(*page, Page::List(_) | Page::Library(_));
        if changes && (revision != self.v.revision || self.pending.is_some()) {
            self.v.looks.insert(r.clone(), (ctx.time, ctx.time + 2.));
            self.v.nudged.insert(r);
            ctx.request_repaint_after(Duration::from_secs(2));
            return;
        }
        let Some(old) = self.pages.get(&r).cloned() else { return };
        if let (Page::Library(old), Page::Library(new)) = (old.as_ref(), page.as_ref()) {
            let had: HashSet<&str> = old.items.iter().map(|i| i.uri.as_str()).collect();
            let fresh: Vec<_> = new.items.iter().filter(|i| i.kind == LibraryKind::Playlist && !had.contains(i.uri.as_str())).collect();
            if let [one] = fresh[..] {
                ctx.toast(Some(Icon::Check), tf("«{name}» ya está en tu biblioteca", &[("name", &one.name)]));
            }
            // They say it themselves now.
            for u in new.items.iter().map(|i| &i.uri).chain(old.items.iter().map(|i| &i.uri)) {
                self.v.membership.remove(u);
            }
        }
        if let Page::List(l) = page.as_ref() {
            if r.uri() == LIKED {
                self.likes = l.tracks.iter().map(|t| t.uri.clone()).chain(youtube::liked()).collect();
            }
        }
        downloads::follow(&page);
        let library = matches!(r, Route::Library(_) | Route::Mixes);
        self.pages.insert(r, page);
        if library {
            self.home_lists();
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tells_what_changed() {
        let item = |uri: &str| LibraryItem { uri: uri.into(), name: uri.into(), ..Default::default() };
        let lib = |all: &[&str]| Page::Library(LibraryV3 { items: all.iter().map(|u| item(u)).collect(), total_count: 0 });
        assert_eq!(print(&lib(&["a", "b"])), print(&lib(&["b", "a"])));
        assert_ne!(print(&lib(&["a", "b"])), print(&lib(&["a", "b", "c"])));
        let list = |uid: &str| Page::List(PlaylistPage { tracks: vec![Track { uri: "a".into(), ..Default::default() }], uids: vec![uid.into()], ..Default::default() });
        assert!(same(&list("1"), &list("1")) && !same(&list("1"), &list("2")));
        assert!(!same(&lib(&["a", "b"]), &lib(&["b", "a"])));
        assert_eq!(about("hm://playlist/v2/playlist/37i9dQ"), Some(Route::item("spotify:playlist:37i9dQ")));
        assert_eq!(about("hm://collection/collection/ana/json"), Some(Route::item(LIKED)));
        assert_eq!(about("hm://playlist/v2/user/ana/rootlist"), None);
    }
    /// Only reads. Two looks in a row have to be alike, or the page would never rest.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses the accounts of this computer and the network"]
    async fn live_look() {
        let api = ApiClient::from_session(&AuthSession::from_default().await.ok().expect("session"));
        let look = || async {
            let mut l = load_library_v3(&Pathfinder::new(api.clone()), None).await.ok().unwrap();
            l.items.extend(youtube::library().await);
            l
        };
        let (a, b) = tokio::join!(look(), look());
        let lists = |on: bool| a.items.iter().filter(move |i| i.kind == LibraryKind::Playlist && youtube::is_youtube(&i.uri) == on);
        println!("spotify {} · told {} · can {} · own {}", lists(false).count(), lists(false).filter(|i| i.can_edit.is_some()).count(), lists(false).filter(|i| i.can_edit == Some(true)).count(), lists(false).filter(|i| i.subtitle == "You").count());
        let open = youtube::open_lists("dQw4w9WgXcQ").await;
        println!("youtube {} · open {:?} · of those here {}", lists(true).count(), open.as_ref().map(Vec::len), lists(true).filter(|i| open.as_ref().is_some_and(|o| o.iter().any(|(u, _)| *u == i.uri))).count());
        assert!(open.is_some() || !rustify_youtube::engine().signed_in());
        assert_eq!(print(&Page::Library(a)), print(&Page::Library(b)));
    }
}
