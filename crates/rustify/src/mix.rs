//! Mi mezcla: one list of songs from both services, played by the app's own player.
use super::*;
use rustify_youtube::{convert, engine, ytm};
use std::fs;
use rustify_core::same::Song;
use youtube::{canonical, spotify_url, web_link};

pub fn root() -> PathBuf {
    user_data::data_dir().join("mix")
}

/// The songs to play, by position. A recording there from both services plays once, at its
/// first place and as the better copy. `picked` is the song clicked, which plays as is.
fn plan(tracks: &[Track], automatic: bool, youtube_better: bool, picked: Option<usize>) -> Vec<usize> {
    let mut queue: Vec<Option<usize>> = (0..tracks.len()).map(Some).collect();
    if !automatic {
        return (0..tracks.len()).collect();
    }
    // Each title is read once, and only songs as long as each other are compared.
    let songs: Vec<Song> = tracks.iter().map(Song::new).collect();
    // By length, so a long list isn't compared song by song.
    let mut near: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, t) in tracks.iter().enumerate().filter(|(_, t)| t.duration_ms > 0) {
        near.entry(t.duration_ms / 3000).or_default().push(i);
    }
    let youtube = |i: usize| youtube::is_youtube(&tracks[i].uri);
    let twins = |i: usize| -> Vec<usize> {
        let at = tracks[i].duration_ms / 3000;
        (at.saturating_sub(2)..=at + 2)
            .filter_map(|k| near.get(&k))
            .flatten()
            .copied()
            .filter(|&j| j != i && songs[i].same(&songs[j]))
            .collect()
    };
    // Only what both services have can be twice.
    let both = tracks.iter().any(|t| youtube::is_youtube(&t.uri)) && !tracks.iter().all(|t| youtube::is_youtube(&t.uri));
    for a in 0..if both { tracks.len() } else { 0 } {
        // Only a pair with no other candidate: anything else stays as it was put.
        let &[b] = twins(a).as_slice() else { continue };
        if b < a || youtube(a) == youtube(b) || twins(b).len() != 1 {
            continue;
        }
        let best = match picked {
            Some(p) if p == a || p == b => p,
            _ if youtube(a) == youtube_better => a,
            _ => b,
        };
        queue[a] = Some(best);
        queue[b] = None;
    }
    queue.into_iter().flatten().collect()
}

#[derive(Default)]
pub struct Mix {
    pub shelf_name: String,
    pub provider: usize,
    pub filter: String,
    pub editing: bool,
    /// What each link is, kept on disk so the list plays at once.
    songs: HashMap<String, Track>,
    loaded: bool,
    asked: HashSet<String>,
    /// Being looked up; the list plays when they're here if that was asked.
    pending: usize,
    waiting: Option<Option<usize>>,
}
impl Mix {
    fn load(&mut self) {
        if !std::mem::replace(&mut self.loaded, true) {
            if let Some(songs) = user_data::read_whole(&root().join("songs.json")) {
                self.songs = songs;
            }
        }
    }
    pub fn learn(&mut self, url: &str, t: &Track) {
        self.load();
        self.songs.insert(url.to_owned(), t.clone());
    }
    /// Saves what's known of the songs, off the render thread.
    pub fn keep(&self) {
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let songs = self.songs.clone();
        tokio::task::spawn_blocking(move || {
            let _one = WRITING.lock();
            if let Ok(data) = serde_json::to_vec(&songs) {
                let _ = user_data::write_whole(&root().join("songs.json"), &data);
            }
        });
    }
}
/// Looks up what `urls` are, on both services at once.
async fn look_up(api: ApiClient, urls: Vec<String>) -> Vec<(String, Track)> {
    let (spotify, videos): (Vec<_>, Vec<_>) =
        urls.into_iter().partition(|u| spotify_url(u).is_some());
    let uris: Vec<String> = spotify
        .iter()
        .filter_map(|u| Some(Route::link(u)?.uri().to_owned()))
        .collect();
    let theirs = async {
        if uris.is_empty() {
            return Vec::new();
        }
        load_tracks_at_once(&api, &uris).await
    };
    let ours = async {
        let slots = Arc::new(tokio::sync::Semaphore::new(6));
        let mut tasks = tokio::task::JoinSet::new();
        for url in videos {
            let Some(uri) = youtube::uri(&url) else { continue };
            let slots = slots.clone();
            tasks.spawn(async move {
                let _slot = slots.acquire_owned().await.ok()?;
                let id = convert::track_id(&uri)?.to_owned();
                let song = engine()
                    .run(async move { ytm::song(engine().api(), &id, false).await })
                    .await
                    .ok()??;
                Some(convert::track(&song))
            });
        }
        let mut out = Vec::new();
        while let Some(done) = tasks.join_next().await {
            out.extend(done.ok().flatten());
        }
        out
    };
    let (mut found, more) = tokio::join!(theirs, ours);
    found.extend(more);
    found
        .into_iter()
        .filter(|t| t.playable && t.title != "Unavailable track")
        .map(|t| (web_link(&t.uri), t))
        .collect()
}
fn item(url: &str) -> bool {
    spotify_url(url).is_some_and(|s| s.contains("/track/"))
        || canonical(url).is_some_and(|s| s.contains("/watch?"))
}
#[derive(serde::Deserialize)]
struct AeriSong {
    title: String,
    artists: Vec<String>,
    url: String,
}
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Imported {
    Local(Vec<(String, String)>),
    Aeri { tracks: Vec<AeriSong> },
}
fn parse_list(data: &[u8]) -> Result<Vec<(String, String)>, &'static str> {
    let raw = match serde_json::from_slice(data)
        .map_err(|_| "Selecciona una lista JSON guardada desde la app")?
    {
        Imported::Local(rows) => rows,
        Imported::Aeri { tracks } => tracks
            .into_iter()
            .map(|t| (format!("{} · {}", t.title, t.artists.join(", ")), t.url))
            .collect(),
    };
    raw.into_iter()
        .map(|(name, link)| {
            let url = spotify_url(&link)
                .or_else(|| canonical(&link))
                .ok_or("La playlist contiene un enlace no compatible")?;
            Ok((name, url))
        })
        .collect()
}
fn export(entries: &[(String, String)]) -> std::io::Result<PathBuf> {
    export_at(&root().join("exports"), entries)
}
fn export_at(base: &std::path::Path, entries: &[(String, String)]) -> std::io::Result<PathBuf> {
    let dir = base.join(uuid::Uuid::new_v4().to_string());
    fs::create_dir_all(&dir)?;
    let mut lists = [String::new(), String::new(), String::new()];
    for (name, link) in entries {
        let (i, url) = if let Some(url) = spotify_url(link) {
            (1, url)
        } else if let Some(url) = canonical(link) {
            (2, url)
        } else {
            continue;
        };
        let row = format!("#EXTINF:-1,{}\n{url}\n", name.replace(['\r', '\n'], " "));
        lists[0].push_str(&row);
        lists[i].push_str(&row);
    }
    for (name, list) in ["Mix", "Spotify", "YouTube Music"].into_iter().zip(lists) {
        fs::write(dir.join(format!("{name}.m3u8")), format!("#EXTM3U\n{list}"))?;
    }
    fs::write(dir.join("Mix.json"), serde_json::to_vec_pretty(entries)?)?;
    Ok(dir)
}

impl Desk {
    pub fn import_mix(&self, ctx: &mut Context, path: &std::path::Path) {
        let path = path.to_owned();
        let jobs = self.jobs.clone();
        ctx.toast(Some(Icon::Music), "Leyendo playlist…");
        tokio::task::spawn_blocking(move || {
            let result = fs::read(path)
                .map_err(|_| "No se pudo leer la playlist")
                .and_then(|data| parse_list(&data));
            jobs.send(Event::MixImport(result));
        });
    }
    pub fn mix_tools(&mut self, ui: &mut Ui) {
        self.mix_fill();
        let controls = row(ui, 46.);
        let half = (controls.width() * 0.5).min(175.);
        if pill(
            ui,
            "play-mix",
            sub(controls, 0., 3., half - 4., 38.),
            "Reproducir",
            Some(Icon::Play),
            !self.extra.youtube_links.is_empty(),
        ) {
            self.mix_play(ui.ctx, None);
        }
        if pill(
            ui,
            "add-mix",
            sub(controls, half + 4., 3., half - 4., 38.),
            if self.v.mix.editing {
                "Cerrar"
            } else {
                "Gestionar"
            },
            Some(if self.v.mix.editing { Icon::Close } else { Icon::Plus }),
            false,
        ) {
            self.v.mix.editing = !self.v.mix.editing;
        }
        if self.v.mix.editing {
            if self.setting_switch(ui, "Elegir la copia con mejor calidad", !self.extra.mix_manual) {
                self.extra.mix_manual = !self.extra.mix_manual;
                self.save();
            }
            para(ui,"Arrastra a la ventana el JSON de una playlist guardada para importar todas sus canciones.");
            let width = ui.available_width();
            ui.add(
                TextEdit::new(&mut self.v.mix.shelf_name)
                    .width(width)
                    .hint("Nombre de la nueva playlist"),
            );
            if ui.link("Guardar copia de la mezcla").clicked
                && !self.v.mix.shelf_name.trim().is_empty()
            {
                self.extra.mix_shelves.push((
                    self.v.mix.shelf_name.trim().to_owned(),
                    self.extra.youtube_links.clone(),
                ));
                self.v.mix.shelf_name.clear();
                self.save();
            }
        }
        if self.v.mix.editing {
            let mut add = None;
            for (i, (name, tracks)) in self.extra.mix_shelves.iter().enumerate() {
                if ui
                    .link(&tf("Añadir playlist · {name} ({n})", &[("name", name), ("n", &tracks.len().to_string())]))
                    .clicked
                {
                    add = Some(i);
                }
            }
            if let Some(i) = add {
                let mut seen: HashSet<_> = self
                    .extra
                    .youtube_links
                    .iter()
                    .map(|(_, u)| u.clone())
                    .collect();
                self.extra.youtube_links.extend(
                    self.extra.mix_shelves[i]
                        .1
                        .iter()
                        .filter(|(_, url)| seen.insert(url.clone()))
                        .cloned(),
                );
                self.save();
            }
            if ui.link("Exportar mezcla y playlists por servicio").clicked {
                let jobs = self.jobs.clone();
                let entries = self.extra.youtube_links.clone();
                tokio::task::spawn_blocking(move || jobs.send(Event::MixExport(export(&entries))));
            }
        }
    }
    /// Learns what the list's songs are, once each.
    pub fn mix_fill(&mut self) {
        let m = &mut self.v.mix;
        m.load();
        let missing: Vec<String> = self
            .extra
            .youtube_links
            .iter()
            .map(|(_, u)| u)
            .filter(|u| item(u) && !m.songs.contains_key(*u) && !m.asked.contains(*u))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        m.asked.extend(missing.iter().cloned());
        m.pending += 1;
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let found = tokio::time::timeout(
                Duration::from_secs(30),
                look_up(jobs.api.clone(), missing),
            )
            .await
            .unwrap_or_default();
            jobs.send(Event::MixSongs(found));
        });
    }
    pub fn mix_songs(&mut self, ctx: &mut Context, found: Vec<(String, Track)>) {
        let m = &mut self.v.mix;
        m.pending = m.pending.saturating_sub(1);
        if !found.is_empty() {
            m.songs.extend(found);
            m.keep();
        }
        if m.pending == 0 {
            if let Some(start) = m.waiting.take() {
                self.mix_play(ctx, start);
            }
        }
    }
    /// The songs of the mix that are already known.
    pub fn mix_known(&mut self) -> Vec<Track> {
        self.mix_fill();
        let songs = &self.v.mix.songs;
        self.extra.youtube_links.iter().filter(|(_, link)| item(link)).filter_map(|(_, link)| songs.get(link).cloned()).collect()
    }
    /// Plays the whole list, from the entry `start` or its beginning.
    pub fn mix_play(&mut self, ctx: &mut Context, start: Option<usize>) {
        if let Some((_, link)) = start.and_then(|i| self.extra.youtube_links.get(i)) {
            if !item(link) {
                if let Some(r) = Route::link(link) {
                    self.play_route(ctx, r);
                }
                return;
            }
        }
        self.mix_fill();
        if self.v.mix.pending > 0 {
            self.v.mix.waiting = Some(start);
            ctx.toast(Some(Icon::Clock), "Preparando tu mezcla…");
            return;
        }
        let mut picked = None;
        let mut tracks = Vec::new();
        for (i, (name, link)) in self.extra.youtube_links.iter().enumerate() {
            if !item(link) {
                continue;
            }
            if start == Some(i) {
                picked = Some(tracks.len());
            }
            tracks.push(self.v.mix.songs.get(link).cloned().unwrap_or_else(|| {
                // Not found now: the player still tries it by its address.
                let (title, artist) = name.split_once(" · ").unwrap_or((name, ""));
                Track {
                    uri: Route::link(link).map(|r| r.uri().to_owned()).unwrap_or_default(),
                    title: title.into(),
                    artist_names: artist.into(),
                    playable: true,
                    ..Default::default()
                }
            }));
        }
        if tracks.is_empty() {
            ctx.toast(Some(Icon::Info), "Añade una canción para empezar");
            return;
        }
        let queue = plan(&tracks, !self.extra.mix_manual, self.youtube_better(), picked);
        let at = picked
            .and_then(|p| queue.iter().position(|&i| i == p))
            .unwrap_or(0);
        let tracks: Vec<Track> = queue.into_iter().map(|i| tracks[i].clone()).collect();
        self.start("Mi mezcla", "rustify:mix", &tracks, at);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const SP: &str = "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8";
    const YT: &str = "https://music.youtube.com/watch?v=abcdefghijk";
    fn entries() -> Vec<(String, String)> {
        vec![
            ("Una canción".into(), SP.into()),
            ("Otra".into(), YT.into()),
        ]
    }
    fn song(uri: &str, title: &str, secs: u64) -> Track {
        Track {
            uri: uri.into(),
            title: title.into(),
            artist_names: "Banda".into(),
            duration_ms: secs * 1000,
            ..Default::default()
        }
    }
    #[test]
    fn plays_the_better_copy_once() {
        let list = [song("spotify:track:a", "Tema", 120), song("spotify:track:b", "Otro", 90), song("youtube:track:a", "Tema", 121)];
        assert_eq!(plan(&list, true, false, None), [0, 1]);
        assert_eq!(plan(&list, true, true, None), [2, 1]);
        assert_eq!(plan(&list, false, true, None), [0, 1, 2]);
        // The one clicked is the one that plays.
        assert_eq!(plan(&list, true, false, Some(2)), [2, 1]);
    }
    #[test]
    fn protects_exclusives_and_different_versions() {
        let a = song("spotify:track:a", "Tema", 120);
        for other in [song("youtube:track:a", "Tema (Live)", 120), song("youtube:track:a", "Tema", 125), song("spotify:track:b", "Tema", 120)] {
            assert_eq!(plan(&[a.clone(), other], true, true, None), [0, 1]);
        }
        let twice = [a.clone(), song("youtube:track:a", "Tema", 120), song("youtube:track:b", "Tema", 121)];
        assert_eq!(plan(&twice, true, true, None), [0, 1, 2]);
    }
    #[test]
    fn separate_exports_round_trip() {
        let path = export_at(&std::env::temp_dir(), &entries()).unwrap();
        let read = |name: &str| fs::read_to_string(path.join(name)).unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<(String, String)>>(&read("Mix.json")).unwrap(),
            entries()
        );
        assert!(read("Spotify.m3u8").contains(SP));
        assert!(!read("Spotify.m3u8").contains(YT));
        assert!(read("YouTube Music.m3u8").contains(YT));
        assert!(!read("YouTube Music.m3u8").contains(SP));
        assert_eq!(read("Mix.m3u8").matches("#EXTINF").count(), 2);
        for file in ["Mix.json", "Spotify.m3u8", "YouTube Music.m3u8", "Mix.m3u8"] {
            fs::remove_file(path.join(file)).unwrap();
        }
        fs::remove_dir(path).unwrap();
    }
    #[test]
    fn imports_aeri_and_rejects_untrusted_links() {
        let raw = serde_json::json!({"tracks":[{"title":"Tema","artists":["A","B"],"url":YT,"videoId":"abcdefghijk"}]});
        assert_eq!(
            parse_list(raw.to_string().as_bytes()).unwrap(),
            vec![("Tema · A, B".into(), YT.into())]
        );
        assert!(parse_list(br#"[[ "unsafe", "file:///bad" ]]"#).is_err());
    }
    #[test]
    fn queue_large_collection() {
        let list: Vec<_> = (0..10000)
            .map(|i| song(&format!("{}:track:{i}", ["spotify", "youtube"][i as usize % 2]), &format!("Track number {i}"), 60 + i % 400))
            .collect();
        let start = Instant::now();
        assert_eq!(plan(&list, true, true, None).len(), 10000);
        eprintln!("Planning 10000 tracks: {:?}", start.elapsed());
        assert!(start.elapsed().as_secs() < 20, "too slow even without optimizing");
    }
}
