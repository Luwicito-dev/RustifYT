//! Mixed playlists: lists with songs of both services. No service can hold them, so they
//! live on this computer, one file each.
use super::*;
use changes::Change;
use menus::Menu;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path, time::{SystemTime, UNIX_EPOCH}};

const PREFIX: &str = "rustify:list:";
/// What the name dialog edits when the mixed list doesn't exist yet.
pub const NEW: &str = "rustify:new-list";

pub fn is_mixed(uri: &str) -> bool {
    id(uri).is_some()
}
/// The file's name. Only what `create` makes: a link can't point outside the folder.
fn id(uri: &str) -> Option<&str> {
    uri.strip_prefix(PREFIX)
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}
fn root() -> PathBuf {
    user_data::data_dir().join("lists")
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Song {
    id: String,
    track: Track,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct List {
    name: String,
    #[serde(default)]
    description: String,
    /// The name of its photo's file, beside this one.
    #[serde(default)]
    photo: String,
    created: u64,
    songs: Vec<Song>,
}
impl List {
    fn add(&mut self, mut track: Track) {
        track.added_at.clear();
        self.songs.push(Song {
            id: uuid::Uuid::new_v4().to_string(),
            track,
        });
    }
    fn art(&self, dir: &Path) -> ImageSet {
        // A list that came from the computer brings no photo: its first cover stands for it.
        if !self.photo.is_empty() && dir.join(&self.photo).is_file() {
            return photo::art(&dir.join(&self.photo));
        }
        self.songs
            .iter()
            .map(|s| &s.track.art)
            .find(|a| a.pick(80).is_some())
            .cloned()
            .unwrap_or_default()
    }
    fn page(self, dir: &Path, uri: &str) -> PlaylistPage {
        PlaylistPage {
            uri: uri.into(),
            art: self.art(dir),
            title: self.name,
            description: self.description,
            owner: "You".into(),
            total_tracks: self.songs.len() as u64,
            total_ms: self.songs.iter().map(|s| s.track.duration_ms).sum(),
            uids: self.songs.iter().map(|s| s.id.clone()).collect(),
            tracks: self.songs.into_iter().map(|s| s.track).collect(),
            ..Default::default()
        }
    }
}

fn file(dir: &Path, uri: &str) -> io::Result<PathBuf> {
    let id = id(uri).ok_or(io::ErrorKind::InvalidInput)?;
    Ok(dir.join(format!("{id}.json")))
}
fn read(dir: &Path, uri: &str) -> io::Result<List> {
    Ok(serde_json::from_slice(&fs::read(file(dir, uri)?)?)?)
}
fn write(dir: &Path, uri: &str, list: &List) -> io::Result<()> {
    user_data::write_whole(&file(dir, uri)?, &serde_json::to_vec(list)?)
}
fn all_in(dir: &Path) -> Vec<LibraryItem> {
    let mut lists: Vec<(u64, LibraryItem)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let uri = format!("{PREFIX}{}", name.strip_suffix(".json")?);
            let list = read(dir, &uri).ok()?;
            Some((
                list.created,
                LibraryItem {
                    uri,
                    kind: LibraryKind::Playlist,
                    art: list.art(dir),
                    count: Some(list.songs.len() as u64),
                    name: list.name,
                    subtitle: "You".into(),
                    ..Default::default()
                },
            ))
        })
        .collect();
    lists.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
    lists.into_iter().map(|(_, item)| item).collect()
}
pub fn all() -> Vec<LibraryItem> {
    all_in(&root())
}
pub fn page(uri: &str) -> io::Result<PlaylistPage> {
    Ok(read(&root(), uri)?.page(&root(), uri))
}
/// Puts them with the other playlists, after what's pinned.
pub fn merge(lib: &mut LibraryV3, lists: Vec<LibraryItem>) {
    let at = lib.items.iter().take_while(|i| i.pinned).count();
    lib.total_count += lists.len() as u64;
    lib.items.splice(at..at, lists);
}

/// Makes a change to a mixed list and returns the URI of a new one. `more` is what
/// `AddFrom` brings.
pub fn apply(change: Change, more: Vec<Track>) -> io::Result<Option<String>> {
    apply_in(&root(), change, more)
}
fn apply_in(dir: &Path, change: Change, more: Vec<Track>) -> io::Result<Option<String>> {
    // One change at a time: each one reads the file and writes it again.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock();
    use Change::*;
    if let CreateMixed(name) = change {
        let uri = format!("{PREFIX}{}", uuid::Uuid::new_v4());
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let list = List {
            name,
            created,
            ..Default::default()
        };
        write(dir, &uri, &list)?;
        return Ok(Some(uri));
    }
    let uri = change.target().to_owned();
    // Only a plain name inside the folder is ever taken away.
    let drop_photo = |name: &str| {
        if Path::new(name).file_name().is_some_and(|n| n == name) {
            let _ = fs::remove_file(dir.join(name));
        }
    };
    if let Delete(_) = change {
        let photo = read(dir, &uri).map(|l| l.photo).unwrap_or_default();
        fs::remove_file(file(dir, &uri)?)?;
        drop_photo(&photo);
        return Ok(None);
    }
    let mut list = read(dir, &uri)?;
    let find = |list: &List, id: &str| {
        list.songs
            .iter()
            .position(|s| s.id == id)
            .ok_or(io::ErrorKind::NotFound)
    };
    match change {
        Edit(_, name, description, photo) => {
            list.name = name;
            list.description = description;
            if let Some(from) = photo {
                let new = format!("{}.jpg", uuid::Uuid::new_v4());
                fs::copy(from, dir.join(&new))?;
                drop_photo(&std::mem::replace(&mut list.photo, new));
            }
        }
        Add(_, track) => list.add(track),
        AddFrom(..) => {
            let mut here: HashSet<String> = list.songs.iter().map(|s| s.track.uri.clone()).collect();
            for track in more {
                if here.insert(track.uri.clone()) {
                    list.add(track);
                }
            }
        }
        Remove(_, id) => {
            let i = find(&list, &id)?;
            list.songs.remove(i);
        }
        Move(_, id, to) => {
            let i = find(&list, &id)?;
            let song = list.songs.remove(i);
            let at = match to {
                actions::PlaylistPosition::Top => 0,
                actions::PlaylistPosition::Bottom => list.songs.len(),
                actions::PlaylistPosition::BeforeUid(id) => find(&list, &id)?,
                actions::PlaylistPosition::AfterUid(id) => find(&list, &id)? + 1,
            };
            list.songs.insert(at, song);
        }
        _ => return Err(io::ErrorKind::Unsupported.into()),
    }
    write(dir, &uri, &list)?;
    Ok(None)
}
/// The songs of a playlist, an album or the liked songs, each with its cover.
pub fn songs(page: Page) -> Vec<Track> {
    match page {
        Page::List(l) => l.tracks,
        Page::Album(a) => {
            let album = AlbumRef {
                uri: a.uri,
                name: a.title,
                ..Default::default()
            };
            a.tracks
                .into_iter()
                .map(|mut t| {
                    if t.art.pick(80).is_none() {
                        t.art = a.art.clone();
                    }
                    t.album.get_or_insert_with(|| album.clone());
                    t
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

impl Desk {
    pub fn mixed_lists(&self) -> Vec<LibraryItem> {
        match self.pages.get(&Route::Mixes).map(AsRef::as_ref) {
            Some(Page::Library(l)) => l.items.clone(),
            _ => self
                .library()
                .iter()
                .filter(|i| is_mixed(&i.uri))
                .cloned()
                .collect(),
        }
    }
    /// Asks for the name of a new mixed list.
    pub fn new_mixed(&mut self, ctx: &mut Context, name: String) {
        self.popup(
            ctx,
            Menu::Edit {
                uri: NEW.into(),
                name,
                desc: String::new(),
                photo: None,
                folder: false,
            },
        );
    }
    /// Makes a mixed list of some songs, without asking anything.
    pub fn save_songs(&mut self, name: &str, songs: &[Track]) -> bool {
        if songs.is_empty() {
            return false;
        }
        let made = apply(Change::CreateMixed(name.to_owned()), Vec::new()).and_then(|uri| {
            let uri = uri.unwrap_or_default();
            apply(Change::AddFrom(uri, String::new()), songs.to_vec())
        });
        for r in [Route::library(), Route::Mixes] {
            if self.pages.contains_key(&r) {
                self.reload(r);
            }
        }
        made.is_ok()
    }
    pub fn mixes_page(&mut self, ui: &mut Ui, lists: &LibraryV3) {
        let head = row(ui, 54.);
        let w = head.width();
        brand::mark(ui, vec2(head.left() + 16., head.center().y + 1.), global_search::On::Both, 30.);
        text(
            ui,
            sub(head, 44., 0., w - 264., 54.),
            "Playlists mixtas",
            33.,
            Weight::Bold,
            WHITE,
        );
        if pill(
            ui,
            "new-mixed",
            sub(head, w - 212., 7., 212., 40.),
            "Nueva playlist mixta",
            Some(Icon::Plus),
            true,
        ) {
            self.new_mixed(ui.ctx, String::new());
        }
        para(
            ui,
            "Junta canciones de Spotify y de YouTube Music en una misma playlist. Se guardan en este equipo.",
        );
        if lists.items.is_empty() {
            empty(
                ui,
                Icon::Music,
                "Aún no tienes playlists mixtas",
                "Crea una vacía o parte de una de tus playlists.",
            );
        }
        for item in &lists.items {
            let count = item.count.unwrap_or_default();
            let detail = if count == 1 {
                tr("1 canción").into()
            } else {
                tf("{count} canciones", &[("count", &count.to_string())])
            };
            let Some((b, clicked, secondary)) = self.mixed_row(ui, item, &detail) else {
                continue;
            };
            let w = b.width();
            let at = sub(b, w - 100., 16., 37., 37.);
            if play(ui, ("mixed-play", &item.uri), at, self.playing(&item.uri), false) {
                self.play_route(ui.ctx, Route::item(&item.uri));
            }
            let more = sub(b, w - 53., 14., 41., 41.);
            if icon(ui, ("mixed-more", &item.uri), more, Icon::Ellipsis, tr("Options"), false)
                || secondary
            {
                self.popup(ui.ctx, Menu::library_item(item));
            } else if clicked {
                self.go(Route::item(&item.uri));
            }
        }
        ui.space(10.);
        heading(ui, "Partir de tus playlists");
        if !rustify_youtube::engine().signed_in() {
            para(ui, "Vincula YouTube Music para ver aquí también las playlists de esa cuenta.");
            if !self.v.youtube_busy && action(ui, "Iniciar sesión con Google", Icon::Link, true) {
                self.youtube_sign_in();
            }
        }
        let library = self.pages.get(&Route::library()).cloned();
        let theirs = match library.as_deref() {
            Some(Page::Library(l)) => l.items.as_slice(),
            _ => &[],
        };
        for item in theirs.iter().filter(|i| {
            matches!(i.kind, LibraryKind::Playlist | LibraryKind::LikedSongs) && !is_mixed(&i.uri)
        }) {
            let uri = if item.kind == LibraryKind::LikedSongs { LIKED } else { &item.uri };
            let detail = if uri == LIKED {
                "De tus cuentas"
            } else if youtube::is_youtube(uri) {
                "YouTube Music"
            } else {
                "Spotify"
            };
            let Some((b, clicked, _)) = self.mixed_row(ui, item, detail) else {
                continue;
            };
            let at = sub(b, b.width() - 122., 16., 110., 37.);
            if pill(ui, ("mixed-from", uri), at, "Añadir a…", Some(Icon::Plus), false) {
                self.popup(ui.ctx, Menu::Mixed(uri.into(), item.name.clone()));
            } else if clicked {
                self.go(Route::item(uri));
            }
        }
        ui.space(10.);
        if action(ui, "Abrir Mi mezcla", Icon::Music, false) {
            self.go(Route::library());
            self.v.show_mix = true;
        }
    }
    /// A list's row, and whether it was clicked. None while it's out of view.
    fn mixed_row(&mut self, ui: &mut Ui, item: &LibraryItem, detail: &str) -> Option<(Rect, bool, bool)> {
        let b = row(ui, 69.);
        if !b.intersects(&ui.clip) {
            return None;
        }
        let (r, h) = hit(ui, ("mixed-row", &item.uri), b, &item.name);
        ui.painter().fill(b, 14., Color::white(0.035 + h * 0.075));
        self.cover(ui, sub(b, 9., 8., 53., 53.), &item.art, false, Icon::Music);
        let w = b.width() - 214.;
        text(ui, sub(b, 78., 8., w, 27.), &item.name, 16., Weight::Semibold, WHITE);
        text(ui, sub(b, 78., 35., w, 24.), detail, 14., Weight::Regular, MUTED);
        Some((b, r.clicked(), r.secondary_clicked))
    }

    /// Whether the start asks for the YouTube account, once Spotify's is in.
    pub fn asks_accounts(&self) -> bool {
        self.v.ask_accounts && !rustify_youtube::engine().signed_in() && !self.updater.visible()
    }
    pub fn accounts_step(&mut self, ctx: &mut Context) {
        use updater::{update_primary, update_secondary};
        let t = if ctx.theme.reduce_motion {
            1.
        } else {
            stage::phase(ctx.time, *self.v.ask_since.get_or_insert(ctx.time), 0.36)
        };
        if t < 1. {
            ctx.request_repaint();
        }
        let screen = ctx.screen;
        let layer = ctx.layer(Id::new("accounts-scrim"), Order::Modal);
        let top = if cfg!(windows) { 36. } else { 0. };
        let body = sub(screen, 0., top, screen.width(), screen.height() - top);
        ctx.interact(Id::new("accounts-block"), body, screen, layer, Sense::Click);
        ctx.painter(layer, screen).fill(body, 0., Color::black(0.6 * t));
        let mut later = ctx.input.take_key(Key::Escape);
        let busy = self.v.youtube_busy;
        let mut link = false;
        welcome_panel("accounts", screen, t, 0.)
            .order(Order::Popup)
            .show(ctx, |ui| {
                let a = ui.available();
                let w = a.width();
                let (main, secondary) = welcome_buttons(a);
                welcome_header(
                    ui,
                    "Tus dos cuentas",
                    "Une tus playlists, álbumes y favoritos en una sola biblioteca.",
                    t,
                    busy,
                );
                for (y, name, state, on) in [
                    (166., "Spotify", "Conectada", true),
                    (
                        222.,
                        "YouTube Music",
                        if busy { "Entra en la ventana de Google" } else { "Sin vincular" },
                        false,
                    ),
                ] {
                    let b = sub(a, 0., y, w, 48.);
                    surface(ui, b, 15., 0.25);
                    let mark = if on { Icon::Check } else { Icon::Link };
                    ui.painter()
                        .icon(sub(b, 14., 0., 24., 48.).center(), 18., mark, accent_color());
                    text(ui, sub(b, 52., 0., 150., 48.), name, 16., Weight::Semibold, WHITE);
                    let end = sub(b, 206., 0., w - 220., 48.);
                    text(ui, end, state, 14., Weight::Medium, MUTED);
                }
                later |= update_secondary(ui, secondary, "Ahora no");
                link = update_primary(ui, main, "Iniciar sesión con Google", false, 0., false);
            });
        if later {
            self.v.ask_accounts = false;
            self.extra.accounts_asked = true;
            self.save();
        } else if link && !busy {
            self.youtube_sign_in();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actions::PlaylistPosition as To;

    #[test]
    fn mixed_lists_keep_songs_of_both_services() {
        let dir = std::env::temp_dir().join(format!("rustify-lists-{}", uuid::Uuid::new_v4()));
        let run = |c: Change, more: Vec<Track>| apply_in(&dir, c, more);
        let song = |uri: &str| Track {
            uri: uri.into(),
            title: uri.into(),
            duration_ms: 1000,
            ..Default::default()
        };
        let (a, b, c) = ("spotify:track:a", "youtube:track:b", "spotify:track:c");
        let uri = run(Change::CreateMixed("Viaje".into()), vec![]).unwrap().unwrap();
        assert_eq!(Route::link(&uri), Some(Route::item(&uri)));
        run(Change::Add(uri.clone(), song(a)), vec![]).unwrap();
        // A song that's already there isn't brought again.
        let more = vec![song(a), song(b), song(c)];
        run(Change::AddFrom(uri.clone(), "youtube:playlist:x".into()), more).unwrap();
        let page = || read(&dir, &uri).unwrap().page(&dir, &uri);
        let titles = || page().tracks.into_iter().map(|t| t.title).collect::<Vec<_>>();
        assert_eq!(titles(), [a, b, c]);
        let ids = page().uids;
        run(Change::Move(uri.clone(), ids[2].clone(), To::Top), vec![]).unwrap();
        assert_eq!(titles(), [c, a, b]);
        run(Change::Move(uri.clone(), ids[2].clone(), To::AfterUid(ids[0].clone())), vec![]).unwrap();
        assert_eq!(titles(), [a, c, b]);
        run(Change::Remove(uri.clone(), ids[0].clone()), vec![]).unwrap();
        assert_eq!(titles(), [c, b]);
        let photo = dir.join("from.jpg");
        fs::write(&photo, b"photo").unwrap();
        for _ in 0..2 {
            run(Change::Edit(uri.clone(), "Otro".into(), "Notas".into(), Some(photo.clone())), vec![]).unwrap();
        }
        // The second photo took the place of the first, and saving without one keeps it.
        run(Change::Edit(uri.clone(), "Otro".into(), "Notas".into(), None), vec![]).unwrap();
        let photos: Vec<_> = fs::read_dir(&dir).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "jpg") && f.path() != photo).collect();
        assert_eq!(photos.len(), 1);
        assert_eq!(read(&dir, &uri).unwrap().photo.as_str(), photos[0].file_name());
        let found = all_in(&dir);
        assert_eq!((found[0].name.as_str(), found[0].count), ("Otro", Some(2)));
        assert_eq!((page().owner.as_str(), page().total_ms), ("You", 2000));
        run(Change::Delete(uri.clone()), vec![]).unwrap();
        assert!(all_in(&dir).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn only_its_own_files_are_lists() {
        assert!(!is_mixed("rustify:list:"));
        assert!(!is_mixed("rustify:list:../prefs"));
        assert!(!is_mixed("rustify:mix"));
        assert!(!is_mixed(NEW));
    }
}
