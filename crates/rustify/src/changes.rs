//! Serialize dependent writes. Keep just the affected page Arcs for rollback.
use super::*;
use actions::{PlaylistPosition as Position, RootlistPosition as Root};
#[derive(Clone)]
pub enum Change {
    Like(Track, bool),
    Save(LibraryItem, bool),
    Follow(String, bool),
    Pin(String, bool),
    Create(String, bool),
    /// A playlist on YouTube Music.
    CreateThere(String),
    /// A list with songs of both services, kept on this computer.
    CreateMixed(String),
    /// Every song of a playlist or an album, into a mixed list.
    AddFrom(String, String),
    /// The name, the description and, when it's new, the photo.
    Edit(String, String, String, Option<PathBuf>),
    Public(String, bool),
    Delete(String),
    Add(String, Track),
    Remove(String, String),
    Move(String, String, Position),
    Place(String, Root),
}
use Change::*;
/// The song isn't in the service of that list.
const ALONE: &str = "Esta canción no está en ese servicio: no se guardó";
pub struct Undo {
    pages: Pages,
    keys: Vec<Route>,
    /// Pages that were loading: this change stopped them, so they're asked for again.
    stopped: Vec<Route>,
    delete: Option<String>,
    message: &'static str,
    membership: Option<(String, bool)>,
    change: Change,
}
impl Change {
    fn message(&self) -> &'static str {
        match self {
            Like(_, true) => "Added to Liked Songs",
            Like(_, false) => "Removed from Liked Songs",
            Save(i, true) if i.kind == LibraryKind::Artist => "Following",
            Save(i, false) if i.kind == LibraryKind::Artist => "Unfollowed",
            Save(_, true) => "Saved to Your Library",
            Save(_, false) => "Removed from Your Library",
            Follow(_, true) => "Following",
            Follow(_, false) => "Unfollowed",
            Pin(_, true) => "Pinned",
            Pin(_, false) => "Unpinned",
            Create(_, true) => "Folder created",
            Create(_, false) | CreateThere(_) => "Playlist created",
            Edit(..) => "Changes saved",
            Public(_, true) => "Made public",
            Public(_, false) => "Made private",
            Delete(_) => "Removed from library",
            CreateMixed(_) => "Playlist mixta creada",
            AddFrom(..) => "Canciones añadidas",
            Add(..) => "Added to playlist",
            Remove(..) => "Removed from playlist",
            Move(..) => "Track moved",
            Place(..) => "Playlist moved",
        }
    }
    /// What it's about: the service of that URI makes the change.
    pub fn target(&self) -> &str {
        match self {
            Like(t, _) => &t.uri,
            Save(i, _) => &i.uri,
            Follow(u, _) | Pin(u, _) | Edit(u, ..) | Public(u, _) | Delete(u) | Add(u, _)
            | Remove(u, _) | Move(u, ..) | Place(u, _) => u,
            AddFrom(u, _) => u,
            Create(..) | CreateMixed(..) => "",
            CreateThere(..) => "youtube:",
        }
    }
    /// A song liked with no account of its service: it's kept in this computer.
    fn stays_here(&self, guest: bool) -> bool {
        let Like(t, _) = self else { return false };
        if youtube::is_youtube(&t.uri) { !rustify_youtube::engine().signed_in() } else { guest }
    }
    async fn apply(self, j: &Jobs) -> Result<Option<String>, SpotifyError> {
        // A list only holds songs of its own service: the copy the song has there goes in.
        if let Add(u, t) = &self {
            if !lists::is_mixed(u) && youtube::is_youtube(u) != youtube::is_youtube(&t.uri) {
                let twin = rustify_player::twin::find(&j.api, t).await.ok_or_else(|| std::io::Error::other(ALONE))?;
                return Add(u.clone(), Track { uri: twin.uri, ..t.clone() }).make(j).await;
            }
        }
        self.make(j).await
    }
    async fn make(self, j: &Jobs) -> Result<Option<String>, SpotifyError> {
        if let Like(t, on) = &self {
            let here = self.stays_here(j.guest);
            // One kept before there was an account goes from both places.
            if here || !on {
                kept::set(t, *on)?;
            }
            if here {
                return Ok(None);
            }
        }
        if youtube::is_youtube(self.target()) {
            return youtube::apply(self)
                .await
                .map_err(|e| std::io::Error::other(e).into());
        }
        if matches!(self, CreateMixed(_)) || lists::is_mixed(self.target()) {
            let more = match &self {
                AddFrom(_, from) => lists::songs(j.read(&Route::item(from)).await?),
                _ => Vec::new(),
            };
            return Ok(lists::apply(self, more)?);
        }
        let a = &j.api;
        let user = &j.user;
        match self {
            Like(t, true) => actions::like_tracks(a, &[t.uri]).await?,
            Like(t, false) => actions::unlike_tracks(a, &[t.uri]).await?,
            Save(i, on) => match (i.kind, on) {
                (LibraryKind::Playlist, true) => {
                    actions::add_to_rootlist(a, user, &[i.uri], Root::Top).await?
                }
                (LibraryKind::Playlist, false) => {
                    actions::remove_from_rootlist(a, user, &[i.uri]).await?
                }
                (_, true) => actions::add_to_library(a, &[i.uri], None).await?,
                (_, false) => actions::remove_from_library(a, &[i.uri]).await?,
            },
            Follow(u, true) => actions::follow_users(a, &[u]).await?,
            Follow(u, false) => actions::unfollow_users(a, &[u]).await?,
            Pin(u, true) => actions::pin_library_item(a, &u).await?,
            Pin(u, false) => actions::unpin_library_item(a, &u).await?,
            Create(name, true) => {
                actions::create_folder(a, user, &name, Root::Top).await?;
            }
            Create(name, false) => {
                return Ok(Some(
                    actions::create_playlist(a, user, &name, Root::Top).await?,
                ))
            }
            Edit(u, n, ..) if u.contains(":folder:") => {
                actions::rename_folder(a, user, &u, &n).await?
            }
            Edit(u, n, d, photo) => {
                if let Some(photo) = photo {
                    actions::set_playlist_photo(a, &u, std::fs::read(photo)?).await?;
                }
                actions::update_playlist_metadata(
                    a,
                    &u,
                    actions::PlaylistMetadataUpdate {
                        name: Some(&n),
                        description: (!d.is_empty()).then_some(d.as_str()),
                        clear_description: d.is_empty(),
                    },
                )
                .await?
            }
            Public(u, on) => actions::set_playlist_public(a, user, &u, on).await?,
            Delete(u) if u.contains(":folder:") => actions::delete_folder(a, user, &u).await?,
            Delete(u) => actions::delete_playlist(a, user, &u).await?,
            Add(u, t) => actions::add_to_playlist(a, &u, &[t.uri], Position::Bottom, None).await?,
            Remove(u, id) => actions::remove_from_playlist(a, &u, &[id]).await?,
            Move(u, id, pos) => actions::move_playlist_items(a, &u, &[id], pos).await?,
            Place(u, pos) => actions::move_in_rootlist(a, user, &[u], pos).await?,
            CreateThere(_) | CreateMixed(_) | AddFrom(..) => (),
        }
        Ok(None)
    }
    fn keys(&self) -> Vec<Route> {
        match self {
            Follow(u, _) => vec![Route::User(u.clone())],
            Like(..) => vec![Route::item(LIKED), Route::library()],
            Add(u, _) | AddFrom(u, _) | Remove(u, _) | Move(u, ..) | Edit(u, ..) | Public(u, _)
                if !u.contains(":folder:") =>
            {
                vec![Route::item(u), Route::library()]
            }
            _ => vec![Route::library()],
        }
    }
    fn preview(&self, p: &mut Page, root: bool) {
        match p {
            Page::User(p) => {
                if let Follow(_, value) = self {
                    p.is_following = *value
                }
            }
            Page::Library(lib) => {
                let items = &mut lib.items;
                match self {
                    Save(i, true) if root => items.insert(0, i.clone()),
                    Save(i, false) => items.retain(|x| x.uri != i.uri),
                    Delete(u) => items.retain(|x| x.uri != *u),
                    Create(n, f) if root => items.insert(
                        0,
                        LibraryItem {
                            name: n.clone(),
                            kind: if *f {
                                LibraryKind::Folder
                            } else {
                                LibraryKind::Playlist
                            },
                            subtitle: tr("Saving…").into(),
                            ..Default::default()
                        },
                    ),
                    Edit(u, n, _, photo) => {
                        if let Some(i) = items.iter_mut().find(|x| x.uri == *u) {
                            i.name = n.clone();
                            if let Some(photo) = photo {
                                i.art = photo::art(photo);
                            }
                        }
                    }
                    Pin(u, val) => {
                        if let Some(i) = items.iter_mut().find(|x| x.uri == *u) {
                            i.pinned = *val
                        }
                        items.sort_by_key(|x| !x.pinned)
                    }
                    Place(u, pos) => {
                        if let Some(i) = items.iter().position(|x| x.uri == *u) {
                            let x = items.remove(i);
                            match pos {
                                Root::Top if root => items.insert(0, x),
                                Root::Bottom if root => items.push(x),
                                _ => (),
                            }
                        }
                    }
                    _ => (),
                }
            }
            Page::List(l) => {
                match self {
                    Like(t, true) => {
                        l.tracks.insert(0, t.clone());
                        l.uids.insert(0, String::new())
                    }
                    Like(t, false) => {
                        if let Some(i) = l.tracks.iter().position(|x| x.uri == t.uri) {
                            l.tracks.remove(i);
                            if i < l.uids.len() {
                                l.uids.remove(i);
                            }
                        }
                    }
                    Edit(_, n, d, photo) => {
                        l.title = n.clone();
                        l.description = d.clone();
                        if let Some(photo) = photo {
                            l.art = photo::art(photo);
                        }
                    }
                    Add(_, t) => {
                        l.tracks.push(t.clone());
                        l.uids.push(String::new())
                    }
                    Remove(_, id) | Move(_, id, _)
                        if !id.is_empty() && l.uids.len() == l.tracks.len() =>
                    {
                        if let Some(i) = l.uids.iter().position(|x| x == id) {
                            let t = l.tracks.remove(i);
                            let uid = l.uids.remove(i);
                            if let Move(_, _, pos) = self {
                                let dest = match pos {
                                    Position::Top => 0,
                                    Position::Bottom => l.uids.len(),
                                    Position::BeforeUid(k) => {
                                        l.uids.iter().position(|x| x == k).unwrap_or(i)
                                    }
                                    Position::AfterUid(k) => {
                                        l.uids.iter().position(|x| x == k).map_or(i, |j| j + 1)
                                    }
                                };
                                l.tracks.insert(dest, t);
                                l.uids.insert(dest, uid)
                            }
                        }
                    }
                    _ => (),
                }
                l.total_tracks = l.tracks.len() as u64;
                l.total_ms = l.tracks.iter().map(|t| t.duration_ms).sum()
            }
            _ => (),
        }
    }
}
impl Desk {
    pub fn change(&mut self, ctx: &mut Context, c: Change) {
        if self.pending.is_some() {
            // One at a time, in the order they were asked for. A heart tells at once.
            if let Like(t, on) = &c {
                if *on { self.likes.insert(t.uri.clone()) } else { self.likes.remove(&t.uri) };
            }
            self.v.afterwards.push_back(c);
            return;
        }
        if let Like(t, false) = &c {
            let t = t.clone();
            self.love(ctx, &t, false);
        }
        let c = match c {
            // YouTube places a song before another, or last.
            Move(u, id, to @ (Position::Top | Position::AfterUid(_))) if youtube::is_youtube(&u) => {
                let uids = match self.pages.get(&Route::item(&u)).map(AsRef::as_ref) {
                    Some(Page::List(l)) => l.uids.as_slice(),
                    _ => &[],
                };
                let next = match &to {
                    Position::AfterUid(k) => uids.iter().position(|x| x == k).map_or(0, |i| i + 1),
                    _ => 0,
                };
                let next = uids[next.min(uids.len())..].iter().find(|x| **x != id);
                let to = next.map_or(Position::Bottom, |x| Position::BeforeUid(x.clone()));
                Move(u, id, to)
            }
            c => c,
        };
        if youtube::is_youtube(c.target()) && !rustify_youtube::engine().signed_in() && !c.stays_here(self.jobs.guest) {
            self.v.create_add_track = None;
            ctx.toast(Some(Icon::Info), "Vincula YouTube Music en Ajustes para guardar cambios");
            return;
        }
        let mut keys = c.keys();
        if !matches!(c, Like(..) | Follow(..) | Add(..) | Remove(..) | Move(..)) {
            keys.extend(
                self.pages
                    .keys()
                    .filter(|r| matches!(r,Route::Library(u) if !u.is_empty()))
                    .cloned(),
            );
        }
        if matches!(c, CreateMixed(_)) || lists::is_mixed(c.target()) {
            keys.push(Route::Mixes);
        }
        let mut old = Pages::new();
        let mut stopped = Vec::new();
        for r in &keys {
            if self.loading.remove(r).is_some() {
                stopped.push(r.clone());
            }
            if let Some(p) = self.pages.get_mut(r) {
                old.insert(r.clone(), p.clone());
                c.preview(Arc::make_mut(p), matches!(r, Route::Mixes) || r == &Route::library())
            }
        }
        if let Like(t, val) = &c {
            if *val {
                self.likes.insert(t.uri.clone());
            } else {
                self.likes.remove(&t.uri);
            }
        }
        self.v.revision += 1;
        let membership = if let Save(i, value) = &c {
            Some((
                i.uri.clone(),
                self.v
                    .membership
                    .insert(i.uri.clone(), *value)
                    .unwrap_or(!value),
            ))
        } else {
            None
        };
        self.pending = Some(Undo {
            pages: old,
            keys,
            stopped,
            delete: if let Delete(u) = &c {
                Some(u.clone())
            } else {
                None
            },
            message: c.message(),
            membership,
            change: c.clone(),
        });
        let j = self.jobs.clone();
        tokio::spawn(async move {
            // An answer that never comes would leave every later change waiting.
            let result = tokio::time::timeout(Duration::from_secs(120), c.apply(&j))
                .await
                .unwrap_or_else(|_| Err(std::io::Error::other("no answer").into()))
                .map_err(|e| if e.to_string().contains(ALONE) { ALONE } else { "Couldn’t save changes. Refreshing." });
            j.send(Event::Changed(result));
        });
    }
    fn list_name(&self, u: &str) -> Option<String> {
        if let Some(Page::List(l)) = self.pages.get(&Route::item(u)).map(AsRef::as_ref) {
            return Some(l.title.clone());
        }
        self.library().iter().find(|i| i.uri == u).map(|i| i.name.clone())
    }
    pub fn finish_change(&mut self, ctx: &mut Context, res: Result<Option<String>, &'static str>) {
        let Some(undo) = self.pending.take() else {
            return;
        };
        let res_ok = res.is_ok();
        match res {
            Err(msg) => {
                self.v.create_add_track = None;
                self.v.create_add_from = None;
                self.v.create_more = None;
                if let Some((u, value)) = undo.membership {
                    self.v.membership.insert(u, value);
                }
                self.pages.extend(undo.pages);
                if let Some(Page::List(l)) = self.pages.get(&Route::item(LIKED)).map(AsRef::as_ref)
                {
                    self.likes = l
                        .tracks
                        .iter()
                        .map(|t| t.uri.clone())
                        .chain(youtube::liked())
                        .collect()
                }
                ctx.toast(Some(Icon::Warning), msg)
            }
            Ok(new) => {
                let said = match &undo.change {
                    Save(i, on) if i.kind != LibraryKind::Artist && !i.name.is_empty() => {
                        let words = if *on { "«{name}» ya está en tu biblioteca" } else { "«{name}» ya no está en tu biblioteca" };
                        tf(words, &[("name", &i.name)])
                    }
                    Add(u, _) => match self.list_name(u) {
                        Some(name) => tf("Guardada en «{name}»", &[("name", &name)]),
                        None => tr(undo.message).to_owned(),
                    },
                    _ => tr(undo.message).to_owned(),
                };
                ctx.toast(Some(Icon::Check), said);
                if let Some(u) = undo.delete {
                    self.pages.remove(&Route::item(&u));
                    self.pages.remove(&Route::Library(u.clone()));
                    if self.route.uri() == u {
                        self.go(Route::library())
                    }
                }
                if let Some(u) = new {
                    if let (Create(name, false) | CreateThere(name) | CreateMixed(name), Some((desc, photo))) = (&undo.change, self.v.create_more.take()) {
                        self.v.afterwards.push_back(Edit(u.clone(), name.clone(), desc, photo));
                    }
                    if let Some(track) = self.v.create_add_track.take() {
                        self.v.afterwards.push_back(Add(u, track));
                    } else {
                        if let Some(from) = self.v.create_add_from.take() {
                            self.v.afterwards.push_back(AddFrom(u.clone(), from));
                        }
                        self.go(Route::item(&u))
                    }
                }
            }
        }
        // A heart is already in its place. On a phone the whole list isn't asked for again each
        // time: once in a while, however many there were.
        let heart = matches!(undo.change, Like(..)) && res_ok && self.fingers();
        for k in undo.keys {
            if heart && k != self.route && !undo.stopped.contains(&k) {
                if let Some(p) = self.pages.get(&k).filter(|_| k != Route::library()) {
                    // If it's downloaded, the new one comes too.
                    downloads::follow(p);
                    self.v.looks.insert(k.clone(), (ctx.time, ctx.time + 90.));
                    self.v.nudged.insert(k);
                }
                continue;
            }
            if k == Route::library() || undo.stopped.contains(&k) || self.pages.contains_key(&k) {
                self.reload(k)
            }
        }
        if let Some(next) = self.v.afterwards.pop_front() {
            self.change(ctx, next);
        }
    }
    pub fn like(&mut self, ctx: &mut Context, t: &Track) {
        if t.uri.starts_with("spotify:episode:") {
            self.change(
                ctx,
                Save(
                    LibraryItem {
                        uri: t.uri.clone(),
                        name: t.title.clone(),
                        art: t.art.clone(),
                        ..Default::default()
                    },
                    !self.saved(&t.uri),
                ),
            )
        } else if youtube::is_track(&t.uri) {
            if !self.pages.contains_key(&Route::item(LIKED)) {
                self.reload(Route::item(LIKED));
                ctx.toast(Some(Icon::Clock), "Refreshing Liked Songs");
                return;
            }
            self.magic_liked(t, !self.saved(&t.uri));
            self.change(ctx, Like(t.clone(), !self.saved(&t.uri)))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_duplicates_uses_row_ids() {
        let t = Track {
            uri: "same".into(),
            ..Default::default()
        };
        let mut p = Page::List(PlaylistPage {
            tracks: vec![t.clone(), t.clone(), t],
            uids: vec!["a".into(), "b".into(), "c".into()],
            ..Default::default()
        });
        Move("p".into(), "a".into(), Position::AfterUid("b".into())).preview(&mut p, false);
        Remove("p".into(), "c".into()).preview(&mut p, false);
        let Page::List(l) = p else { panic!() };
        assert_eq!(l.uids, ["b", "a"]);
        assert_eq!(l.total_tracks, 2);
    }
}
