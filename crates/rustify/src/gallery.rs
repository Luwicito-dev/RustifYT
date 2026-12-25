//! Renders every screen with invented music, to look at. No network, no account.
use super::*;
use rust_glass::headless::Headless;
use rustify_player::{UpcomingItem, UpcomingSource};

/// What tests asked for outside the program: folders, pickers, sign-in windows.
pub static OUTSIDE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
struct Show(Desk, ImageId);
impl App for Show {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.0.dress(ctx);
        self.0.shell(ctx, self.1);
    }
}
const SONGS: [(&str, &str, &str); 12] = [
    ("Ceniza en el sol", "Vera Lunar", "Costa norte"),
    ("Neón", "Los Faros", "Ciudad dormida"),
    ("Volver a octubre", "Marta Ríos", "Octubre"),
    ("Paper Boats", "Hollow Pines", "Small Rivers"),
    ("Marea alta", "Coral & Sal", "Marea alta"),
    ("Night Drive", "Velvet Motel", "After Hours Club"),
    ("Tierra", "Vera Lunar", "Costa norte"),
    ("Lo que queda de nosotros cuando se apaga la ciudad", "Los Faros, Marta Ríos", "Ciudad dormida"),
    ("Kite", "Hollow Pines", "Small Rivers"),
    ("Azul eléctrico", "Neblina", "Pulso"),
    ("Sin gravedad", "Neblina", "Pulso"),
    ("Slow Honey", "Velvet Motel", "After Hours Club"),
];
fn art(i: usize) -> ImageSet {
    ImageSet {
        sources: vec![rustify_core::catalog::ImageSource { url: format!("test:{}", i % 12), width: Some(300), height: Some(300) }],
    }
}
pub fn song(i: usize) -> Track {
    let (title, by, album) = SONGS[i % 12];
    let service = if i % 3 == 1 { "youtube" } else { "spotify" };
    Track {
        uri: format!("{service}:track:song{i:07}"),
        title: title.into(),
        artist_names: by.into(),
        album: Some(rustify_core::catalog::AlbumRef { uri: format!("{service}:album:{i}"), name: album.into(), ..Default::default() }),
        duration_ms: 172_000 + i as u64 * 9_300,
        art: art(i),
        playable: true,
        explicit: i % 5 == 2,
        ..Default::default()
    }
}
/// Covers of soft shapes, each with its own colors.
fn paint(ctx: &mut Context, desk: &mut Desk) {
    const INKS: [(u32, u32, u32); 12] = [
        (0xff7a59, 0x5b1a4a, 0xffd9a0), (0x2e1a6b, 0xe04bd8, 0x63f0ff), (0xc96f3b, 0x3b1f16, 0xf4c98a),
        (0x9fc6b5, 0x2f5d62, 0xf6f1dc), (0x0f4c75, 0x35b0ab, 0xf9f871), (0x1b1030, 0xb6245f, 0xff9a5a),
        (0x6b8f3c, 0x1f2d16, 0xe6e07a), (0x22306b, 0x8a5bd6, 0xffb3c7), (0xe8c7a0, 0xa3543c, 0xffffff),
        (0x0a1a3f, 0x2f7bff, 0xa9f1ff), (0x303a52, 0x9e7bb5, 0xffe8c9), (0x7a2f1d, 0xe0a63b, 0xfff0c2),
    ];
    for (n, (a, b, c)) in INKS.into_iter().enumerate() {
        let make = |size: u32| -> Vec<u8> {
            let part = |c: u32, i: u32| ((c >> (16 - 8 * i)) & 255) as f32;
            let mut out = Vec::with_capacity((size * size * 4) as usize);
            for y in 0..size {
                for x in 0..size {
                    let (u, v) = (x as f32 / size as f32, y as f32 / size as f32);
                    let wave = (v + 0.12 * (u * 7. + n as f32).sin()).clamp(0., 1.);
                    let spot = 0.18 + 0.02 * n as f32;
                    let (dx, dy) = (u - 0.3 - 0.035 * n as f32, v - 0.36);
                    let sun = ((spot - (dx * dx + dy * dy).sqrt()) * 60.).clamp(0., 1.);
                    for i in 0..3 {
                        let base = part(a, i) * (1. - wave) + part(b, i) * wave;
                        out.push((base * (1. - sun) + part(c, i) * sun) as u8);
                    }
                    out.push(255);
                }
            }
            out
        };
        desk.art.insert(ctx, format!("test:{n}"), Some((300, 300, make(300), b, make(80))));
    }
}
/// A song with two verses, two choruses and an end, as loud as each is.
fn some_star(at: u64) -> peaks::Star {
    let part = |i: usize| {
        let x = i as f32 / 240.;
        let base = [0.35, 0.55, 0.92, 0.5, 0.95, 0.7, 1., 0.4][((x * 8.) as usize).min(7)];
        (base * (0.78 + 0.22 * (i as f32 * 2.4).sin() * (i as f32 * 0.7).cos()) * 255.) as u8
    };
    peaks::Star { at, long: 30_000, by: Some(peaks::By::Label), exact: true, wave: (0..240).map(part).collect(), for_now: false }
}
fn sung() -> lyrics::Lyrics {
    let lines = [
        "I left my shadow on the shore", "And the tide came asking for more", "", "Hold the light a little longer",
        "Every wave is getting stronger", "We were ashes in the sun", "We were ashes, we were one", "Sing it back to me tonight",
        "Till the morning gets it right", "Hold the light a little longer",
    ];
    lyrics::Lyrics {
        sync_type: "LINE_SYNCED".into(),
        provider_display_name: Some("Musixmatch".into()),
        language: Some("en".into()),
        lines: lines
            .iter()
            .enumerate()
            .map(|(i, l)| lyrics::LyricLine { start_ms: 42_000 + i as u64 * 4_000, words: (*l).into(), ..Default::default() })
            .collect(),
        ..Default::default()
    }
}
/// Two lists, one whole and the other halfway.
fn some_downloads(d: &mut Desk) {
    use rustify_core::offline;
    offline::allow(true);
    let list = |uri: &str, name: &str, n: std::ops::Range<usize>| offline::List { uri: uri.into(), title: name.into(), art: song(n.start).art, tracks: n.map(song).collect(), ..Default::default() };
    offline::keep_list(list("spotify:playlist:night", "Viaje nocturno", 0..3));
    offline::keep_list(list("spotify:playlist:cook", "Para cocinar", 0..12));
    let own = d.pages.get(&Route::item("spotify:playlist:l3")).and_then(|p| downloads::list_of(p));
    own.into_iter().for_each(offline::keep_list);
    for n in 0..5 {
        let Some(t) = offline::take() else { break };
        if n < 3 {
            let copy = offline::Copy { from: format!("youtube:track:{n}"), format: 774, kbps: 256, bytes: 0 };
            offline::put(&t.uri, copy, &vec![1; 4_800_000]).unwrap();
        } else {
            offline::progress(&t.uri, 0.3 * (n - 2) as f32);
        }
    }
    let mut ctx = Context::default();
    d.downloads_tick(&mut ctx);
}
fn card(i: usize, kind: EntityKind) -> Card {
    let t = song(i);
    let (title, subtitle) = match kind {
        EntityKind::Artist => (t.artist_names.clone(), tr("Artist").to_owned()),
        EntityKind::Playlist => (["Para concentrarse", "Viaje nocturno", "Domingo lento", "Correr"][i % 4].to_owned(), "Lista hecha para ti".into()),
        _ => (t.album.as_ref().unwrap().name.clone(), t.artist_names.clone()),
    };
    let service = t.uri.split(':').next().unwrap();
    Card {
        uri: format!("{service}:{}:c{i}", match kind { EntityKind::Artist => "artist", EntityKind::Playlist => "playlist", _ => "album" }),
        round: kind == EntityKind::Artist,
        kind,
        title,
        subtitle,
        art: art(i),
        color: None,
        track: None,
    }
}
/// Presses everything that can be pressed on a screen, each on a new one, and says what did
/// nothing at all or is under something else.
async fn press_all(host: &mut Headless, g: ImageId, name: &str, set: fn(&mut Desk), done: &mut HashSet<String>) {
    use rust_glass::accessibility::Role;
    use rust_glass::input::Event::{PointerDown, PointerMoved, PointerUp};
    host.ctx.set_accessibility(true);
    let (w, h) = (host.ctx.screen.width(), host.ctx.screen.height());
    async fn quiet(host: &mut Headless, g: ImageId, set: fn(&mut Desk)) -> Show {
        let mut app = Show(desk(&mut host.ctx).await, g);
        let d = &mut app.0;
        (d.extra.reduce, d.extra.calm) = (true, true);
        d.extra.style.waves = Default::default();
        Arc::make_mut(&mut d.audio).playing = false;
        host.step(&mut app, 0.02, &[PointerMoved(vec2(2., 2.))]);
        set(&mut app.0);
        app.0.v.stage.reset = app.0.v.expanded && !app.0.v.stage.jump;
        host.settle(&mut app, 0.7);
        app
    }
    quiet(host, g, set).await;
    let all: Vec<_> = host.ctx.access_nodes().to_vec();
    for n in &all {
        let c = n.rect.center();
        if matches!(n.role, Role::Label | Role::Heading | Role::TabList | Role::ProgressIndicator | Role::Meter | Role::Image)
            || n.disabled || c.x < 2. || c.y < 2. || c.x > w - 2. || c.y > h - 2.
        {
            continue;
        }
        // The same button in another place is pressed once.
        let key = format!("{:?} {} {}x{}", n.role, n.label, n.rect.width() as i32, n.rect.height() as i32);
        if !done.insert(key.clone()) {
            continue;
        }
        let mut app = quiet(host, g, set).await;
        // Off its middle: where a slider already is, a press changes nothing.
        let c = vec2(n.rect.left() + n.rect.width() * if n.role == Role::Slider { 0.23 } else { 0.5 }, if n.rect.height() > 90. { n.rect.top() + n.rect.height() * 0.3 } else { c.y });
        host.step(&mut app, 0.02, &[PointerMoved(c)]);
        host.settle(&mut app, 0.35);
        let over = host.ctx.under_pointer();
        let before = host.pixels();
        let count = |app: &Show| (app.0.loading.len(), OUTSIDE.load(std::sync::atomic::Ordering::Relaxed), app.0.pages.len());
        let was = count(&app);
        host.ctx.host_commands.clear();
        host.step(&mut app, 0.02, &[PointerDown]);
        host.step(&mut app, 0.02, &[PointerUp]);
        host.settle(&mut app, 0.5);
        let sent = !host.ctx.host_commands.is_empty() || was != count(&app);
        let after = host.pixels();
        let changed = before.chunks(4).zip(after.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 10)).count();
        if changed < 12 && !sent {
            println!("{} {name}: {key} at {:.0},{:.0}", if over == Some(n.id) { "DEAD" } else { "UNDER" }, c.x, c.y);
        }
        if n.label.trim().is_empty() {
            println!("NAMELESS {name}: {key} at {:.0},{:.0}", c.x, c.y);
        }
    }
    println!("SCREEN {name}: {} controls", all.len());
}

pub async fn desk(ctx: &mut Context) -> Desk {
    let mut d = Desk::new(AuthSession::from_default().await.ok().unwrap());
    paint(ctx, &mut d);
    d.news = None;
    d.v.plan = "premium".into();
    d.extra.language = Some(Language::Spanish);
    i18n::set(Language::Spanish);
    d.extra.youtube_me = Some(("Alex Mora".into(), "test:4".into()));
    d.extra.accounts_asked = true;
    let mut who = rustify_core::actions::UserProfile::default();
    who.display_name = "alexmora".into();
    who.avatar = art(8);
    d.pages.insert(Route::Profile, Arc::new(Page::Profile(who)));
    let now = song(3);
    d.pages.insert(Route::Lyrics(now.uri.clone()), Arc::new(Page::Lyrics(sung())));
    let said = [
        "Dejé mi sombra en la orilla", "Y vino la marea pidiendo más", "", "Sostén la luz un poco más",
        "Cada ola se hace más fuerte", "Éramos cenizas al sol", "Éramos cenizas, éramos uno", "Cántamelo esta noche",
        "Hasta que la mañana lo arregle", "Sostén la luz un poco más",
    ];
    d.v.said.insert(now.uri.clone(), words::Said::Ready(Arc::new(said.map(String::from).to_vec())));
    let audio = Arc::make_mut(&mut d.audio);
    audio.now_playing = Some(now.clone());
    audio.playing = true;
    audio.shuffle = true;
    audio.magic = true;
    audio.duration_ms = 214_000;
    audio.position_ms = 67_400;
    audio.volume = 0.7;
    audio.format_label = "Ogg Vorbis 320 kbps · 44.1 kHz".into();
    audio.context_label = "Viaje nocturno".into();
    audio.suggested = Arc::new([song(6).uri].into());
    audio.upcoming = Arc::new((4..12).map(|i| UpcomingItem { source: UpcomingSource::Context(i), track: song(i) }).collect());
    for t in audio.upcoming.iter().map(|u| &u.track).chain([&now]) {
        peaks::put(&t.uri, some_star(t.duration_ms * 56 / 100));
    }
    d.peaks_tick();
    facts::put(&now.uri, rustify_player::Facts { bpm: Some(126.3), loud: Some(-8.2), key: Some((9, true)), secs: 90. });
    let item = |i: usize, kind, name: &str, by: &str| LibraryItem {
        uri: format!("{}:{}:l{i}", if i % 3 == 1 { "youtube" } else { "spotify" }, match kind { LibraryKind::Artist => "artist", LibraryKind::Album => "album", _ => "playlist" }),
        kind,
        name: name.into(),
        subtitle: if i % 3 == 1 { format!("YouTube Music · {by}") } else { by.into() },
        art: art(i),
        ..Default::default()
    };
    let mut items = vec![
        item(0, LibraryKind::Artist, "Vera Lunar", ""),
        item(1, LibraryKind::Playlist, "Viaje nocturno", "Alex Mora"),
        item(2, LibraryKind::Album, "Octubre", "Marta Ríos"),
        item(3, LibraryKind::Playlist, "Rock en español de los noventa", "alexmora"),
        item(5, LibraryKind::Playlist, "Para cocinar", "alexmora"),
        item(4, LibraryKind::Album, "Marea alta", "Coral & Sal"),
        item(7, LibraryKind::Playlist, "Directos", "Alex Mora"),
        item(9, LibraryKind::Artist, "Neblina", ""),
        item(11, LibraryKind::Playlist, "After Hours", "alexmora"),
    ];
    items.sort_by_key(panels::library_rank);
    d.pages.insert(Route::library(), Arc::new(Page::Library(LibraryV3 { items, ..Default::default() })));
    let shelf = |title: &str, from: usize, kind: EntityKind| rustify_core::catalog::HomeSection {
        title: title.into(),
        subtitle: String::new(),
        cards: (from..from + 9).map(|i| card(i, kind)).collect(),
    };
    d.pages.insert(
        Route::home(),
        Arc::new(Page::Home(HomeData {
            greeting: "Buenas noches".into(),
            chips: vec![],
            sections: vec![shelf("Hecho para ti", 0, EntityKind::Playlist), shelf("Tus artistas", 2, EntityKind::Artist), shelf("Vuelve a escuchar", 4, EntityKind::Album)],
        })),
    );
    let genres = ["Pop", "Latina", "Rock", "Hip-hop", "Electrónica", "Para dormir", "Fiesta", "Entrenamiento", "Indie", "Jazz", "Hecho para ti", "Novedades"];
    let genres = genres.iter().enumerate().map(|(i, g)| rustify_core::catalog::BrowseCard {
        uri: format!("spotify:genre:{i}"),
        title: (*g).into(),
        color: [0xdc148c, 0x1e3264, 0xe8115b, 0xba5d07, 0x537aa1, 0x503750, 0x8d67ab, 0x777777, 0x608108, 0x1e3264, 0x4b917d, 0x148a08][i],
        art: art(i),
    });
    d.pages.insert(Route::Search(String::new()), Arc::new(Page::Browse(genres.collect())));
    let tracks: Vec<Track> = (0..12).map(song).collect();
    let list = PlaylistPage {
        uri: "spotify:playlist:l3".into(),
        title: "Rock en español de los noventa".into(),
        owner: "alexmora".into(),
        description: "Lo que sonaba en el coche.".into(),
        art: art(5),
        total_tracks: 12,
        total_ms: tracks.iter().map(|t| t.duration_ms).sum(),
        uids: (0..12).map(|i| i.to_string()).collect(),
        tracks,
        ..Default::default()
    };
    d.pages.insert(Route::item("spotify:playlist:l3"), Arc::new(Page::List(list)));
    d
}

fn words(d: &mut Desk, style: usize, color: usize) {
    d.v.expanded = true;
    d.v.stage.mode = 1;
    d.extra.lyric_style = style;
    d.extra.lyric_color = color;
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn gallery() {
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    assert!(mix::root().starts_with(&dir));
    let only = std::env::var("ONLY").unwrap_or_default();
    let _ = rust_glass::text::IN_WORDS.set(i18n::literal);
    let wide = std::env::var("SMALL").is_err();
    let (w, h) = if wide { (1340, 844) } else { (760, 540) };
    // SIZE=1100x700 draws them in a window of that size, TONGUE=2 in that language, PART=0/3 only a third.
    let asked = std::env::var("SIZE").ok().and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))));
    let (w, h): (u32, u32) = asked.unwrap_or((w, h));
    let tongue = std::env::var("TONGUE").ok().and_then(|n| n.parse().ok()).map(Language::from_index);
    let part: Option<(usize, usize)> = std::env::var("PART").ok().and_then(|s| s.split_once('/').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))));
    if w < 700 {
        // What a phone keeps for its clock and its gestures.
        phone::set_edges([0., 32., 0., 24., 0.]);
    }
    let mut host = Headless::new(w, h, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.accent = accent_color();
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let g = glow(&mut host.ctx);
    type Set = fn(&mut Desk);
    let shots: &[(&str, Set)] = &[
        ("home", |d| {
            // As it comes from the services, with a mixed list in the library.
            let Some(Page::Home(h)) = d.pages.remove(&Route::home()).map(|p| p.as_ref().clone()) else { return };
            if let Some(Page::Library(l)) = d.pages.get_mut(&Route::library()).map(Arc::make_mut) {
                for (i, name) in ["Mi mixta de siempre", "Viajes en carro"].into_iter().enumerate() {
                    l.items.push(LibraryItem { uri: format!("rustify:list:a{i}"), name: name.into(), subtitle: "You".into(), kind: LibraryKind::Playlist, art: art(6 + i), count: Some(40), ..Default::default() });
                }
            }
            let page = d.spotify_home(&h).unwrap();
            d.pages.insert(Route::home(), page);
        }),
        // Little battery left: the waves are still there, and Personalizar says why they don't move.
        ("still", |d| {
            waves_all(d);
            phone::set_low(2);
        }),
        ("still_said", |d| {
            waves_all(d);
            (d.v.pane, d.v.studio.zone) = (Pane::Studio, 4);
        }),
        ("still_big", |d| {
            waves_all(d);
            d.v.expanded = true;
        }),
        ("loading", |d| {
            d.pages.remove(&Route::home());
            d.loading.insert(Route::home(), 1);
        }),
        ("loading-list", |d| {
            let r = Route::item("spotify:playlist:none");
            d.loading.insert(r.clone(), 1);
            d.go(r);
        }),
        ("browse", |d| d.go(Route::Search(String::new()))),
        ("library", |d| d.go(Route::library())),
        ("moments", |d| {
            d.go(Route::Moments);
            let songs: Vec<Track> = d.audio.upcoming.iter().map(|u| u.track.clone()).chain(d.audio.now_playing.clone()).collect();
            d.tryouts_found(vec![songs]);
        }),
        ("sleep", |d| {
            (d.v.pane, d.v.dial.secs) = (Pane::Sleep, 1043.);
        }),
        ("sleep-on", |d| {
            d.v.sleep = Some(SleepTimer::Time { until: std::time::Instant::now() + std::time::Duration::from_secs(3823), long: 4000 });
            (d.v.pane, d.v.expanded) = (Pane::Sleep, true);
        }),
        ("sleep-songs", |d| {
            (d.v.pane, d.v.dial.songs, d.v.dial.kind) = (Pane::Sleep, 7., 1);
        }),
        ("my-star", |d| {
            let t = d.audio.now_playing.clone().unwrap();
            d.put_my_star(&t, 83_456);
            d.peaks_tick();
            (d.v.pane, d.extra.style.line) = (Pane::Star, 2);
        }),
        ("mark-1", |d| (d.extra.style.line, d.extra.style.star_mark) = (2, 1)),
        ("mark-2", |d| (d.extra.style.line, d.extra.style.star_mark, d.extra.style.star_finish) = (3, 2, 3)),
        ("mark-3", |d| (d.extra.style.line, d.extra.style.star_mark, d.extra.style.star_ink) = (7, 3, 1)),
        ("moments-wait", |d| {
            d.go(Route::Moments);
            let mut t = song(3);
            t.uri = "spotify:track:never-heard".into();
            d.tryouts_found(vec![vec![t, song(4)]]);
        }),
        ("line-2", |d| d.extra.style.line = 2),
        ("line-4", |d| d.extra.style.line = 4),
        ("line-5", |d| d.extra.style.line = 5),
        ("line-6", |d| d.extra.style.line = 6),
        ("line-7", |d| d.extra.style.line = 7),
        ("moments-on", |d| {
            d.go(Route::Moments);
            let songs: Vec<Track> = d.audio.upcoming.iter().map(|u| u.track.clone()).chain(d.audio.now_playing.clone()).collect();
            d.tryouts_found(vec![songs]);
            d.clip_shown();
        }),
        ("stage-down", |d| {
            d.v.expanded = true;
            d.v.stage.jump = true;
        }),
        ("back-video", |d| {
            film(d, 854, 480);
            d.v.expanded = false;
            d.extra.style.back = style::FILM_BACK;
        }),
        ("studio-back", |d| {
            d.v.pane = Pane::Studio;
            d.v.studio.zone = 4;
            d.extra.style.waves[0].kind = 17;
        }),
        ("studio-waves", |d| {
            mixed(d, 0);
            (d.v.pane, d.v.studio.zone, d.v.studio.place, d.v.studio.family) = (Pane::Studio, 4, 1, 3);
        }),
        ("studio-song-low", |d| {
            mixed(d, 1);
            d.extra.style.waves[0].with_music = true;
            (d.v.pane, d.v.studio.zone) = (Pane::Studio, 4);
        }),
        ("mini-card", |d| { mixed(d, 0); d.extra.style.bar_phone = 0; d.extra.style.line = 0 }),
        ("mini-wave", |d| { mixed(d, 1); d.extra.style.bar_phone = 0; d.extra.style.line = 2 }),
        ("mini-capsule", |d| d.extra.style.bar_phone = 1),
        ("mini-whole", |d| { mixed(d, 0); d.extra.style.bar_phone = 2 }),
        ("studio-bar-phone", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6)),
        ("studio-waves-low", |d| {
            mixed(d, 1);
            (d.v.pane, d.v.studio.zone) = (Pane::Studio, 4);
        }),
        ("studio-floats-low", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 8)),
        ("studio-bar-low", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6)),
        ("mix-0", |d| mixed(d, 0)),
        ("mix-1", |d| mixed(d, 1)),
        ("mix-2", |d| mixed(d, 2)),
        ("mix-3", |d| mixed(d, 3)),
        ("mix-4", |d| mixed(d, 4)),
        ("mix-5", |d| (d.extra.style = style::Style::surprise(77_123), d.v.pane = Pane::Queue).0),
        ("mix-6", |d| d.extra.style = style::Style::surprise(4_501_377)),
        ("mix-7", |d| d.extra.style = style::Style::surprise(990_017)),
        ("mix-8", |d| (d.extra.style = style::Style::surprise(31_337_421), d.v.expanded = true).0),
        ("mix-9", |d| d.extra.style = style::Style::surprise(8_675_309)),
        ("list", |d| d.go(Route::item("spotify:playlist:l3"))),
        ("find", |d| {
            d.go(Route::item("spotify:playlist:l3"));
            d.find_here();
            d.v.find.text = "a".into();
        }),
        ("find-none", |d| {
            d.go(Route::item("spotify:playlist:l3"));
            d.find_here();
            d.v.find.text = "algo que no está".into();
        }),
        ("mine", |d| {
            let r = Route::item("spotify:playlist:l3");
            if let Some(Page::List(l)) = d.pages.get_mut(&r).map(Arc::make_mut) {
                l.owner = "You".into();
                (l.tracks.truncate(3), l.uids.truncate(3));
            }
            d.others_found("spotify:playlist:l3".into(), (20..32).map(|i| card(i, EntityKind::Playlist)).collect());
            d.go(r);
        }),
        ("edit", |d| {
            let r = Route::item("spotify:playlist:l3");
            d.go(r);
            d.v.menu = Some(menus::Menu::Edit { uri: "spotify:playlist:l3".into(), name: "Rock en español de los noventa".into(), desc: "Lo que sonaba en el coche.".into(), photo: None, folder: false });
        }),
        ("facts", |d| {
            d.v.expanded = true;
            d.v.stage.jump = true;
            d.extra.facts_line = true;
        }),
        ("facts-pick", |d| {
            d.v.expanded = true;
            d.v.stage.jump = true;
            d.v.facts_open = true;
        }),
        ("list-big", |d| {
            let r = Route::item("spotify:playlist:l3");
            let Some(Page::List(mut l)) = d.pages.get(&r).map(|p| p.as_ref().clone()) else { unreachable!() };
            l.tracks = (0..4000).map(|i| Track { uri: format!("spotify:track:big{i}"), title: format!("Canción {}", i * 7919 % 4000), ..song(i % 12) }).collect();
            l.total_tracks = 4000;
            d.pages.insert(r.clone(), Arc::new(Page::List(l)));
            d.extra.playlist_sort.insert(r.uri().into(), PlaylistSortSetting::new(PlaylistSort::Title));
            d.go(r);
        }),
        ("keep", |d| {
            if let Some(Page::Library(l)) = d.pages.get_mut(&Route::library()).map(Arc::make_mut) {
                l.items.iter_mut().filter(|i| i.subtitle == "alexmora").for_each(|i| i.can_edit = Some(true));
            }
            d.v.menu = Some(menus::Menu::Keep(Box::new(song(3))));
            d.v.menu_pos = vec2(300., 200.);
        }),
        ("keep-stage", |d| {
            d.v.expanded = true;
            d.v.menu = Some(menus::Menu::Keep(Box::new(Track { uri: "youtube:track:abcdefghijk".into(), ..song(3) })));
            d.v.menu_pos = vec2(700., 60.);
        }),
        ("dj-own", |d| {
            d.dj_access = Some(false);
            d.open_dj();
        }),
        ("dj-own-set", |d| {
            d.dj_access = Some(false);
            Arc::make_mut(&mut d.audio).context_uri = rustify_core::dj::URI.into();
            d.dj.pretend("jazz tranquilo");
            d.open_dj();
        }),
        ("create", |d| {
            d.v.menu = Some(menus::Menu::Edit { uri: lists::NEW.into(), name: String::new(), desc: String::new(), photo: None, folder: false });
        }),
        ("settings", |d| d.go(Route::Settings)),
        ("set-sound", |d| {
            d.v.settings_tab = 0;
            d.go(Route::Settings);
        }),
        ("set-playing", |d| {
            d.v.settings_tab = 1;
            d.go(Route::Settings);
        }),
        ("set-system", |d| {
            d.v.settings_tab = 4;
            d.go(Route::Settings);
        }),
        ("set-look", |d| {
            d.v.settings_tab = 2;
            d.go(Route::Settings);
        }),
        ("set-words", |d| {
            d.v.settings_tab = 3;
            d.go(Route::Settings);
        }),
        ("set-system", |d| {
            d.v.settings_tab = 4;
            d.go(Route::Settings);
        }),
        ("set-accounts", |d| {
            d.v.settings_tab = 5;
            d.go(Route::Settings);
        }),
        ("set-about", |d| {
            d.v.settings_tab = 6;
            d.go(Route::Settings);
        }),
        ("home-cover", |d| d.extra.style.accent = 0),
        ("home-green", |d| (d.extra.style.accent, d.extra.style.veil, d.extra.style.milk) = (4, 0.66, 0.1)),
        ("accounts", |d| d.toggle_pop(panels::Pop::Accounts, rect(d.v.search_rect.right() + 200., 50., 86., 42.))),
        ("sound", |d| d.toggle_pop(panels::Pop::Sound, rect(110., d.v.search_rect.top() + 735., 100., 20.))),
        ("queue", |d| d.v.pane = Pane::Queue),
        ("queue-side", |d| (d.v.pane, d.extra.style.panes) = (Pane::Queue, 1)),
        ("drop-choice", |d| {
            d.v.settings_tab = 0;
            d.go(Route::Settings)
        }),
        ("carry", |d| my_list(d)),
        ("carry-drop", |d| my_list(d)),
        ("carry-queue", |d| d.v.pane = Pane::Queue),
        ("chosen", |d| twice(d)),
        ("copies", |d| {
            twice(d);
            d.toggle_pop(panels::Pop::Sound, rect(130., 800., 110., 20.));
        }),
        ("full-chosen", |d| {
            twice(d);
            d.v.expanded = true;
        }),
        ("recents", |d| {
            let songs: Vec<Track> = d.audio.upcoming.iter().map(|u| u.track.clone()).take(8).collect();
            heard::some(d, &songs);
            d.go(Route::Recents(0));
        }),
        ("recents-menu", |d| {
            let songs: Vec<Track> = d.audio.upcoming.iter().map(|u| u.track.clone()).take(8).collect();
            heard::some(d, &songs);
            d.go(Route::Recents(0));
        }),
        ("recents-drawer", |d| {
            let songs: Vec<Track> = d.audio.upcoming.iter().map(|u| u.track.clone()).take(8).collect();
            heard::some(d, &songs);
            (d.v.pane, d.v.history_tab) = (Pane::Queue, 1);
        }),
        ("over", |d| {
            d.v.expanded = true;
            d.v.pane = Pane::Tempo;
        }),
        ("over-side", |d| {
            d.v.expanded = true;
            (d.v.pane, d.extra.style.panes) = (Pane::Tempo, 1);
        }),
        ("lyrics", |d| d.v.pane = Pane::Lyrics),
        ("lyrics-look", |d| {
            d.v.pane = Pane::Lyrics;
            d.toggle_pop(panels::Pop::Lyrics, rect(1180., 120., 36., 36.));
        }),
        ("waiting", |d| {
            let uri = d.audio.now_playing.as_ref().unwrap().uri.clone();
            d.pages.remove(&Route::Lyrics(uri.clone()));
            d.loading.insert(Route::Lyrics(uri), 1);
            d.v.pane = Pane::Lyrics;
        }),
        ("karaoke", |d| words(d, 1, 1)),
        ("blur", |d| words(d, 2, 0)),
        ("focus", |d| words(d, 3, 1)),
        ("page", |d| words(d, 4, 2)),
        ("rise", |d| words(d, 5, 1)),
        ("neon", |d| words(d, 6, 0)),
        ("unsung", |d| {
            let r = Route::Lyrics(d.audio.now_playing.as_ref().unwrap().uri.clone());
            d.pages.remove(&r);
            d.errors.insert(r, "x");
            d.v.pane = Pane::Lyrics;
        }),
        ("studio", |d| d.v.pane = Pane::Studio),
        ("studio-styles", |d| {
            (d.v.pane, d.v.studio.zone) = (Pane::Studio, 1);
            d.extra.styles = (0..3).map(|n| (format!("Personalizado {}", n + 1), style::Style::surprise(n * 77 + 5))).collect();
        }),
        ("studio-color", |d| { (d.v.pane, d.v.studio.zone) = (Pane::Studio, 2); (d.extra.style.accent, d.extra.style.own, d.extra.style.second) = (style::OWN, 0xffa6c4, Some(0xffd2b0)) }),
        ("studio-glass", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 5)),
        ("studio-bar", |d| { (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6); d.extra.style.bar_hide = 0b10011; d.extra.style.bar_skin = style::Skin { own: true, panel: 1, edge: 2, round: 0.3, ..Default::default() } }),
        ("studio-side", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 7)),
        ("studio-floats", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 8)),
        ("studio-stage", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 9)),
        ("studio-text", |d| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 11)),
        ("eq-song", |d| {
            (d.v.expanded, d.v.pane) = (true, Pane::Equalizer);
        }),
        ("tempo", |d| {
            d.v.pane = Pane::Tempo;
            if let Some(t) = &d.audio.now_playing {
                let tune = rustify_player::Tune { speed: 1.15, pitch: -1., space: 0.2, ..Default::default() };
                d.extra.tunes.insert(t.uri.clone(), tempo::Kept::new(tune, Some(t.clone())));
            }
            d.v.sleep = Some(SleepTimer::Time { until: std::time::Instant::now() + std::time::Duration::from_secs(1043), long: 1800 });
        }),
        ("cut-bar", |d| { d.extra.style.bar_cut = 1; d.extra.style.order = 2; d.extra.style.head = 1; d.extra.style.shelves = 1 }),
        ("faces-logos", |d| { d.extra.style.faces = 2; d.toggle_pop(panels::Pop::Accounts, rect(d.v.search_rect.right() + 200., 50., 86., 42.)) }),
        ("faces-none", |d| {
            d.jobs.guest = true;
            d.extra.youtube_me = None;
            d.toggle_pop(panels::Pop::Accounts, rect(d.v.search_rect.right() + 200., 50., 86., 42.))
        }),
        ("faces-photos", |d| d.extra.style.faces = 1),
        ("faces-cards", |d| {
            d.jobs.guest = true;
            d.extra.youtube_me = None;
            d.route = Route::Settings;
            d.v.settings_tab = 5;
        }),
        ("sift", |d| {
            d.route = Route::Settings;
            d.v.sift = "esquinas".into();
        }),
        ("sift-studio", |d| (d.v.pane, d.v.sift) = (Pane::Studio, "logo cuentas".into())),
        ("joins", |d| {
            d.route = Route::Settings;
            d.v.settings_tab = 1;
        }),
        ("part", |d| {
            d.v.pane = Pane::Tempo;
            let mut a = (*d.audio).clone();
            a.part = Some((a.duration_ms / 4, a.duration_ms / 2));
            d.audio = Arc::new(a);
        }),
        ("grown", |d| (d.extra.style.grow, d.extra.style.grow_at) = (1, 1100.)),
        ("grown-song", |d| { d.extra.style.grow_at = 1100.; d.extra.style.grow = 2 }),
        ("grown-off", |d| d.extra.style.grow = 0),
        ("studio-paint", |d| { d.v.pane = Pane::Studio; d.v.studio.zone = 2; d.extra.style.paint = [None, None, None, Some(0x14323c), None, Some(0x2b6f80), Some(0x2b6f80), None, None, None, Some(0xffd36e), None] }),
        ("cut-isle", |d| { d.extra.style.bar_cut = 1; d.extra.style.bar = 2; d.extra.style.boxed = true; d.extra.style.side_cut = 1 }),
        ("st-disc", |d| { d.v.expanded = true; d.extra.style.stage = 1 }),
        ("st-whole", |d| { d.v.expanded = true; d.extra.style.stage = 2 }),
        ("st-split", |d| { d.v.expanded = true; d.extra.style.stage = 3 }),
        ("st-min", |d| { d.v.expanded = true; d.extra.style.stage = 4 }),
        ("search", |d| search(d, "marea", &["marea alta", "marea alta letra", "marea en vivo", "marea la cabra"], None)),
        ("search-typo", |d| search(d, "coral y sla", &["coral y sal", "corales"], Some("coral y sal"))),
        ("search-order", |d| search(d, "30 minutos", &["30 minutos de relajación"], None)),
        ("stage", |d| d.v.expanded = true),
        ("video", |d| film(d, 854, 480)),
        ("video-tall", |d| film(d, 360, 640)),
        ("video-small", |d| { film(d, 854, 480); d.extra.small_film = true }),
        ("video-small-lyrics", |d| { film(d, 854, 480); d.extra.small_film = true; d.extra.film_at = Some((1., 0.1)); d.v.stage.mode = 1 }),
        ("video-small-none", |d| { film(d, 854, 480); d.extra.small_film = true; d.movie.reel = None; d.movie.available = Some(false) }),
        ("video-out", |d| { film(d, 854, 480); d.v.expanded = false; d.v.square.out = true }),
        ("video-out-dj", |d| { film(d, 854, 480); d.v.expanded = false; d.v.square.out = true; d.v.pane = Pane::Lyrics; d.extra.film_at = Some((0.2, 0.4)) }),
        ("video-panel", |d| { film(d, 854, 480); d.v.expanded = false; d.v.square.out = true; d.v.pane = Pane::Lyrics }),
        ("video-panel-queue", |d| { film(d, 854, 480); d.v.expanded = false; d.v.square.out = true; d.v.pane = Pane::Queue }),
        ("studio-mark-mid", |d| { (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6); d.extra.style.star_mark = 1 }),
        ("studio-mark-top-mid", |d| { (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6); (d.extra.style.star_mark, d.extra.style.star_shape) = (2, 1) }),
        ("marks-bars-1", |d| (d.extra.style.line, d.extra.style.star_mark) = (2, 4)),
        ("marks-bars-2", |d| (d.extra.style.line, d.extra.style.star_mark) = (2, 5)),
        ("marks-bars-3", |d| (d.extra.style.line, d.extra.style.star_mark) = (2, 6)),
        ("marks-bars-4", |d| (d.extra.style.line, d.extra.style.star_mark) = (2, 7)),
        ("marks-bars-5", |d| (d.extra.style.line, d.extra.style.star_mark, d.extra.style.star_stick, d.extra.style.star_rim) = (2, 1, 2, 1)),
        ("marks-line-0", |d| (d.extra.style.line, d.extra.style.star_mark) = (0, 4)),
        ("marks-line-1", |d| (d.extra.style.line, d.extra.style.star_mark) = (1, 4)),
        ("marks-line-4", |d| (d.extra.style.line, d.extra.style.star_mark) = (4, 4)),
        ("marks-line-5", |d| (d.extra.style.line, d.extra.style.star_mark) = (5, 4)),
        ("marks-line-6", |d| (d.extra.style.line, d.extra.style.star_mark) = (6, 4)),
        ("marks-line-7", |d| (d.extra.style.line, d.extra.style.star_mark) = (7, 4)),
        ("marks-studio", |d| { (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6); (d.extra.style.line, d.extra.style.star_mark) = (2, 4) }),
        ("marks-studio-mid", |d| { (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6); (d.extra.style.line, d.extra.style.star_mark) = (2, 1) }),
        ("mark-soft", |d| (d.extra.style.star_mark, d.extra.style.star_edge, d.extra.style.star_strong, d.extra.style.star_glow) = (1, 0., 0.45, 0.3)),
        ("video-place", |d| { film(d, 854, 480); d.extra.video_place = 1 }),
        ("video-tall-place", |d| { film(d, 360, 640); d.extra.video_place = 1 }),
        ("video-lyrics", |d| { film(d, 854, 480); d.v.stage.mode = 1 }),
        ("video-details", |d| { film(d, 360, 640); d.v.expanded = false; d.v.pane = Pane::Details }),
        ("stage-lyrics", |d| {
            d.v.expanded = true;
            d.v.stage.mode = 1;
        }),
        ("lyrics-glass", |d| {
            words(d, 7, 0);
        }),
        ("lyrics-long", |d| {
            words(d, 0, 1);
            (d.extra.lyric_size, d.extra.lyric_high) = (3, true);
        }),
        ("offline-free", |d| {
            rustify_core::offline::allow(false);
            d.go(Route::Downloads);
        }),
        ("offline-out", |d| {
            rustify_core::offline::allow(false);
            d.extra.youtube_me = None;
            d.go(Route::Downloads);
        }),
        ("offline-none", |d| {
            rustify_core::offline::allow(true);
            d.go(Route::Downloads);
        }),
        ("offline", |d| {
            some_downloads(d);
            d.go(Route::Downloads);
        }),
        ("offline-list", |d| {
            some_downloads(d);
            d.go(Route::item("spotify:playlist:l3"));
        }),
    ];
    let mut pressed = HashSet::new();
    for (nth, (name, set)) in shots.iter().enumerate() {
        if part.is_some_and(|(k, of)| nth % of != k) {
            continue;
        }
        if !only.is_empty() && !only.split(',').any(|o| o == *name) {
            continue;
        }
        if std::env::var("CLICKS").is_ok() {
            press_all(&mut host, g, name, *set, &mut pressed).await;
            continue;
        }
        let mut app = Show(desk(&mut host.ctx).await, g);
        if let Some(t) = tongue {
            app.0.extra.language = Some(t);
            i18n::set(t);
        }
        host.step(&mut app, 0.02, &[rust_glass::input::Event::Focus(true)]);
        host.settle(&mut app, 0.4);
        set(&mut app.0);
        app.0.v.stage.reset = app.0.v.expanded && !app.0.v.stage.jump;
        host.settle(&mut app, if name.starts_with("video") { 3. } else { 1.2 });
        if name.ends_with("-mid") {
            use rust_glass::input::Event::{PointerMoved, Scroll};
            let at = app.0.v.pane_rect.center();
            host.step(&mut app, 0.02, &[PointerMoved(at), Scroll(vec2(0., -430.))]);
            host.settle(&mut app, 1.2);
        }
        if name.ends_with("-down") || name.ends_with("-low") {
            use rust_glass::input::Event::{PointerMoved, Scroll};
            let at = if name.ends_with("-low") { app.0.v.pane_rect.center() } else { vec2(w as f32 * 0.5, h as f32 * 0.5) };
            host.step(&mut app, 0.02, &[PointerMoved(at), Scroll(vec2(0., -1500.))]);
            host.settle(&mut app, 1.2);
        }
        // What drops down: the choices of a setting, the menu of a song and what it opens.
        {
            use rust_glass::input::Event::{PointerDown, PointerMoved, PointerUp, SecondaryDown};
            match *name {
                "drop-choice" if w == 1340 => {
                    host.step(&mut app, 0.02, &[PointerMoved(vec2(1240., 394.))]);
                    host.step(&mut app, 0.02, &[PointerDown]);
                    host.step(&mut app, 0.02, &[PointerUp]);
                    host.settle(&mut app, 0.9);
                    host.step(&mut app, 0.02, &[PointerMoved(vec2(1240., 470.))]);
                    host.settle(&mut app, 0.5);
                }
                "recents-menu" if w == 1340 => {
                    host.step(&mut app, 0.02, &[PointerMoved(vec2(620., 372.))]);
                    host.step(&mut app, 0.02, &[SecondaryDown]);
                    host.settle(&mut app, 0.6);
                    let at = app.0.v.menu_pos + vec2(60., 90.);
                    host.step(&mut app, 0.02, &[PointerMoved(at)]);
                    host.settle(&mut app, 0.8);
                }
                _ => {}
            }
        }
        // A song held, and taken three places down.
        if let Some(from) = match *name {
            "carry" | "carry-drop" if w == 1340 => Some(vec2(620., 560.)),
            _ if w != 1340 => None,
            "carry-queue" => Some(vec2(1160., 330.)),
            _ => None,
        } {
            use rust_glass::input::Event::{PointerDown, PointerMoved, PointerUp};
            host.step(&mut app, 0.02, &[PointerMoved(from)]);
            host.step(&mut app, 0.02, &[PointerDown]);
            host.settle(&mut app, 0.4);
            for i in 1..12 {
                host.step(&mut app, 0.016, &[PointerMoved(from + vec2(3., 11.) * i as f32)]);
            }
            host.settle(&mut app, 0.5);
            assert!(app.0.v.carry.is_some());
            if name.ends_with("drop") {
                host.step(&mut app, 0.016, &[PointerUp]);
                for _ in 0..6 {
                    host.step(&mut app, 0.016, &[]);
                }
            }
        }
        if name.starts_with("search") {
            use rust_glass::input::{Event, Key as K};
            host.step(&mut app, 0.02, &[Event::Key(K::End)]);
            host.step(&mut app, 0.02, &[Event::Text("x".into())]);
            host.step(&mut app, 0.02, &[Event::Key(K::Backspace)]);
            app.0.v.search_at = None;
            if *name != "search-typo" {
                host.step(&mut app, 0.02, &[Event::Key(K::Down)]);
            }
            host.settle(&mut app, 0.3);
        }
        let shot = image::RgbaImage::from_raw(w, h, host.pixels()).unwrap();
        shot.save(dir.join(format!("g-{name}-{w}.png"))).unwrap();
        // What each frame costs, with everything drawn again.
        host.set_full_redraw(true);
        let mut all: Vec<[f32; 3]> = (0..24)
            .map(|_| {
                host.step(&mut app, 1. / 60., &[]);
                let i = host.info().last;
                [i.ui_ms, i.encode_ms, i.gpu_ms.unwrap_or(0.)]
            })
            .collect();
        host.set_full_redraw(false);
        let [ui, sent, gpu] = [0, 1, 2].map(|k| {
            all.sort_by(|a, b| a[k].total_cmp(&b[k]));
            all[12][k]
        });
        println!("COST {name}: window {ui:.2} ms, sent {sent:.2} ms, card {gpu:.2} ms");
    }
}

/// A phone as big as the ones people have, with what the system keeps of it.
#[cfg(test)]
async fn phone_host() -> (Headless, Show) {
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    assert!(mix::root().starts_with(&dir));
    phone::set_edges([0., 84., 0., 63., 0.]);
    let mut host = Headless::new(1080, 2340, 2.625).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.accent = accent_color();
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let g = glow(&mut host.ctx);
    let mut app = Show(desk(&mut host.ctx).await, g);
    app.0.extra.style.waves = style::Wave::usual_phone();
    host.step(&mut app, 0.02, &[rust_glass::input::Event::Focus(true)]);
    host.settle(&mut app, 0.6);
    (host, app)
}

/// What each frame costs while a finger moves a page of a phone.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn scroll_cost() {
    use rust_glass::input::{Event::Touch, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    let many = Route::item("spotify:playlist:l3");
    let Some(Page::List(mut l)) = app.0.pages.get(&many).map(|p| p.as_ref().clone()) else { unreachable!() };
    l.tracks = (0..500).map(|i| Track { uri: format!("spotify:track:big{i}"), ..song(i % 12) }).collect();
    app.0.pages.insert(many.clone(), Arc::new(Page::List(l)));
    for (name, r) in [("home", Route::home()), ("list", many), ("library", Route::library()), ("browse", Route::Search(String::new())), ("settings", Route::Settings)] {
        app.0.go(r);
        host.settle(&mut app, 1.);
        let (mut all, mut px, mut runs) = (vec![], [0u64; 3], 0);
        for _ in 0..3 {
            host.step(&mut app, 0.008, &[Touch(Down, vec2(200., 700.))]);
            for i in 0..50 {
                let y = 700. - 9. * i as f32;
                host.step(&mut app, 0.008, &[if i < 49 { Touch(Move, vec2(200., y)) } else { Touch(Up, vec2(200., y)) }]);
                let (t, f) = (host.info().last, host.info().gpu);
                all.push([t.ui_ms, t.encode_ms, t.gpu_ms.unwrap_or(0.)]);
                px = [f.passes as u64, f.redrawn_px / 1000, f.captured_px / 1000];
                runs += host.ctx.touch_moving() as u32;
            }
        }
        let say = [0, 1, 2].map(|k| {
            all.sort_by(|a, b| a[k].total_cmp(&b[k]));
            format!("{:.2}/{:.2}", all[75][k], all[146][k])
        });
        println!("SCROLL {name}: window {} sent {} card {} ms (half/worst), {} passes, {} kpx drawn, {} kpx read, moving {runs}", say[0], say[1], say[2], px[0], px[1], px[2]);
    }
}

/// What a finger does on a phone: it carries the song it stays on, and writes to the DJ.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_finger_carries_songs_and_writes_to_the_dj() {
    use rust_glass::input::{Event::{Edit, Touch}, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    my_list(&mut app.0);
    host.settle(&mut app, 1.);
    // The second song of the list, wherever it is.
    let songs: Vec<Rect> = app.0.v.right_targets.iter().filter(|(a, m)| a.height() > 40. && matches!(m, menus::Menu::Song(..))).map(|t| t.0).collect();
    let at = vec2(150., songs[1].center().y);
    host.step(&mut app, 0.016, &[Touch(Down, at)]);
    for _ in 0..50 {
        host.step(&mut app, 0.016, &[]);
    }
    assert!(app.0.v.menu.is_none(), "the menu is behind the three dots");
    assert!(app.0.v.carry.is_some(), "the song is in the air");
    host.step(&mut app, 0.016, &[Touch(Up, at)]);
    host.settle(&mut app, 1.);
    assert!(app.0.v.menu.is_none() && app.0.v.carry.is_none());

    app.0.open_dj();
    host.settle(&mut app, 1.);
    let b = app.0.dj.bounds;
    let mut y = b.bottom() - 6.;
    while host.ctx.ime_area.is_none() && y > b.top() {
        host.step(&mut app, 0.016, &[Touch(Down, vec2(120., y))]);
        host.step(&mut app, 0.05, &[Touch(Up, vec2(120., y))]);
        host.settle(&mut app, 0.1);
        y -= 12.;
    }
    assert!(host.ctx.ime_area.is_some(), "no field in {b:?}");
    // As a keyboard that corrects does: the word grows, is replaced and goes on.
    for (back, text) in [(0, "p"), (0, "on"), (3, "pon algo"), (0, " alegre")] {
        host.step(&mut app, 0.016, &[Edit(back, text.into())]);
        host.step(&mut app, 0.016, &[]);
    }
    assert_eq!(app.0.dj.draft, "pon algo alegre");
    // The keyboard is up and the arrow is pressed.
    phone::set_edges([0., 84., 0., 63., 900.]);
    host.settle(&mut app, 0.8);
    assert_eq!(app.0.dj.draft, "pon algo alegre");
    let field = host.ctx.ime_area.expect("still writing");
    let b = app.0.dj.bounds;
    assert!(app.0.dj.open && field.bottom() < 891. - 900. / 2.625 + 1., "behind the keyboard: {field:?}");
    let mut x = b.right() - 8.;
    while !app.0.dj.draft.is_empty() && x > b.right() - 60. {
        let p = vec2(x, field.center().y);
        host.step(&mut app, 0.016, &[Touch(Down, p)]);
        host.step(&mut app, 0.05, &[Touch(Up, p)]);
        host.step(&mut app, 0.016, &[]);
        x -= 8.;
    }
    assert!(app.0.dj.draft.is_empty(), "it wasn't sent");
    phone::set_edges([0.; 5]);
}

/// A finger that does anything at all, for a while: nothing may break or be left stuck.
/// MONKEY is where it begins, to do the same again.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_finger_that_does_anything() {
    use rust_glass::input::{Event, Event::Touch, TouchPhase::*};
    let mut seed: u64 = std::env::var("MONKEY").ok().and_then(|n| n.parse().ok()).unwrap_or(1) * 0x9E37_79B9_7F4A_7C15;
    let mut dice = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    let (mut host, mut app) = phone_host().await;
    let (w, h) = (host.ctx.screen.width(), host.ctx.screen.height());
    let end = Instant::now() + Duration::from_secs(45);
    let (mut did, mut seen, mut slow) = (0, HashSet::new(), (0f32, String::new()));
    while Instant::now() < end {
        let a = vec2(dice(w as usize) as f32, dice(h as usize) as f32);
        let what = dice(20);
        // Said first: if it breaks, it's known where.
        let place = format!("{:?} expanded {} pane {:?}", app.0.route, app.0.v.expanded, app.0.v.pane as u8);
        let line = format!("{did}: {what} at {:.0},{:.0} in {place}", a.x, a.y);
        std::fs::write(PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap()).join("last.txt"), &line).unwrap();
        match what {
            0..=9 => {
                host.step(&mut app, 0.016, &[Touch(Down, a)]);
                host.step(&mut app, 0.05, &[Touch(Up, a)]);
            }
            10..=15 => {
                let to = vec2(dice(w as usize) as f32, dice(h as usize) as f32);
                let n = 2 + dice(12);
                host.step(&mut app, 0.016, &[Touch(Down, a)]);
                for i in 1..=n {
                    host.step(&mut app, 0.016, &[Touch(Move, a + (to - a) * (i as f32 / n as f32))]);
                }
                host.step(&mut app, 0.016, &[Touch(Up, to)]);
            }
            16 => {
                host.step(&mut app, 0.016, &[Touch(Down, a)]);
                host.settle(&mut app, 0.7);
                if dice(3) > 0 {
                    let x = if dice(2) == 0 { w - 10. } else { dice(w as usize) as f32 };
                    host.step(&mut app, 0.016, &[Event::Second(Down, vec2(x, dice(h as usize) as f32))]);
                    for _ in 0..dice(12) {
                        host.step(&mut app, 0.016, &[Event::Second(Move, vec2(x, dice(h as usize) as f32))]);
                    }
                    if dice(2) == 0 {
                        host.step(&mut app, 0.016, &[Event::Second(Up, a)]);
                    }
                }
                host.step(&mut app, 0.016, &[Touch(Up, a), Event::Second(Up, a)]);
            }
            17 => {
                host.step(&mut app, 0.016, &[Event::Edit(dice(3), "ñu 🎵".into())]);
            }
            _ => {
                host.step(&mut app, 0.016, &[Event::Back]);
            }
        }
        for _ in 0..dice(14) {
            host.step(&mut app, 0.016, &[]);
            let ms = host.info.ui_ms;
            if ms > slow.0 {
                slow = (ms, line.clone());
            }
        }
        for (r, y) in &app.0.v.scrolls {
            assert!(y.is_finite(), "{r:?} is nowhere after {line}");
        }
        seen.insert(place);
        did += 1;
        // What the test has no network for doesn't pile up.
        host.ctx.host_commands.clear();
        if app.0.route != Route::home() && dice(60) == 0 {
            app.0.go(Route::home());
        }
    }
    // After all that a tap still opens a place.
    app.0.v.menu = None;
    println!("MONKEY {did} things in {} places, the slowest frame {:.0} ms at {}", seen.len(), slow.0, slow.1);
}

/// The listener's mixed lists are the first shortcuts of Home, and a tap opens them.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_mixed_list_opens_from_home() {
    use rust_glass::input::{Event::Touch, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    let Some(Page::Home(h)) = app.0.pages.get(&Route::home()).map(|p| p.as_ref().clone()) else { unreachable!() };
    app.0.pages.remove(&Route::home());
    let page = app.0.spotify_home(&h).unwrap();
    app.0.pages.insert(Route::home(), page);
    // It's made afterwards: Home knows as soon as the library does.
    if let Some(Page::Library(l)) = app.0.pages.get_mut(&Route::library()).map(Arc::make_mut) {
        l.items.push(LibraryItem { uri: "rustify:list:a1".into(), name: "Mi mixta".into(), kind: LibraryKind::Playlist, count: Some(2), ..Default::default() });
    }
    app.0.home_lists();
    let r = Route::item("rustify:list:a1");
    let list = PlaylistPage { uri: "rustify:list:a1".into(), title: "Mi mixta".into(), owner: "You".into(), tracks: vec![song(0), song(1)], uids: vec!["a".into(), "b".into()], total_tracks: 2, ..Default::default() };
    app.0.pages.insert(r.clone(), Arc::new(Page::List(list)));
    app.0.go(Route::home());
    host.settle(&mut app, 1.);
    let at = app.0.v.right_targets.iter().find(|(_, m)| matches!(m, menus::Menu::Details(u, ..) if u == "rustify:list:a1")).map(|t| t.0).expect("it isn't in Home");
    assert!(at.top() < 300. && at.left() < 60., "it isn't the first: {at:?}");
    host.step(&mut app, 0.016, &[Touch(Down, at.center())]);
    host.step(&mut app, 0.05, &[Touch(Up, at.center())]);
    host.settle(&mut app, 1.);
    assert_eq!(app.0.route, r);
}

/// Names as varied as a real list's: long ones, Japanese ones, none twice.
fn varied(i: usize) -> Track {
    let kana: Vec<char> = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをんアイウエオカキクケコサシスセソ夜空花火恋雨星月光夢歌声心涙春夏秋冬風海街道朝昼君僕私世界時間永遠明日昨日今日調査隊高橋李依".chars().collect();
    let words = ["Believer", "Intruso", "Caramelo", "Paradise", "Mundo", "Outside", "Kaikai", "Stay", "Alive", "Más", "Vida", "Noche", "Eres", "Para", "Mí", "Theme", "Words", "Than", "You", "Die"];
    let pick = |k: usize| (i * 7919 + k * 104_729 + i * i * 31) % 100_003;
    let title = match i % 4 {
        0 => (0..9 + i % 9).map(|k| kana[pick(k) % kana.len()]).collect::<String>() + " (feat. 初音ミク)",
        1 => format!("{} {} {i}", words[pick(1) % 20], words[pick(2) % 20]),
        _ => (0..4 + i % 6).map(|k| words[pick(k) % 20]).collect::<Vec<_>>().join(" ") + &format!(" {i}"),
    };
    let by = if i % 4 == 0 { (0..14).map(|k| kana[pick(k + 40) % kana.len()]).collect::<String>() } else { format!("{} {} {i}, {} & {}", words[pick(5) % 20], words[pick(6) % 20], words[pick(7) % 20], words[pick(8) % 20]) };
    Track { uri: format!("spotify:track:varied{i}"), title, artist_names: by, ..song(i % 12) }
}
/// What each frame costs while the bar takes a long list of real-looking names from end to end.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn bar_cost() {
    use rust_glass::input::{Event::Touch, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    let r = Route::item("spotify:playlist:l3");
    let Some(Page::List(mut l)) = app.0.pages.get(&r).map(|p| p.as_ref().clone()) else { unreachable!() };
    l.tracks = (0..529).map(varied).collect();
    l.uids = (0..529).map(|i| format!("u{i}")).collect();
    l.total_tracks = 529;
    app.0.pages.insert(r.clone(), Arc::new(Page::List(l)));
    app.0.go(r.clone());
    host.settle(&mut app, 1.);
    let mid = vec2(120., 500.);
    host.step(&mut app, 0.016, &[Touch(Down, mid)]);
    for n in 1..8 {
        host.step(&mut app, 0.016, &[Touch(Move, mid - vec2(0., n as f32 * 9.))]);
    }
    host.step(&mut app, 0.016, &[Touch(Up, mid)]);
    host.step(&mut app, 0.016, &[]);
    let (x, y) = (host.ctx.screen.right() - 8., app.0.v.frame.body.top() + 34.);
    for turn in ["first", "again"] {
        host.step(&mut app, 0.016, &[Touch(Down, vec2(x, y))]);
        let mut all = Vec::new();
        for n in 1..=180 {
            host.step(&mut app, 0.016, &[Touch(Move, vec2(x, y + n as f32 * 3.))]);
            let t = host.info().last;
            all.push([t.ui_ms, t.encode_ms]);
        }
        let say = [0, 1].map(|k| {
            let mut v: Vec<f32> = all.iter().map(|a| a[k]).collect();
            v.sort_by(f32::total_cmp);
            format!("half {:.2} nine of ten {:.2} worst {:.2}", v[90], v[162], v[179])
        });
        println!("BAR {turn}: build {} | send {} | at {:.0}, layouts {}", say[0], say[1], app.0.v.scrolls.get(&r).copied().unwrap_or(0.), host.ctx.text.cached_layouts());
        for n in (0..180).rev().step_by(6) {
            host.step(&mut app, 0.016, &[Touch(Move, vec2(x, y + n as f32 * 3.))]);
        }
        host.step(&mut app, 0.016, &[Touch(Up, vec2(x, y))]);
        host.step(&mut app, 0.016, &[]);
    }
}

/// What moves by itself on a phone that saves its battery, in what each of its frames costs.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn moving_cost() {
    let (mut host, mut app) = phone_host().await;
    phone::set_low(1);
    let measure = |host: &mut Headless, app: &mut Show, what: &str| {
        host.settle(app, 1.);
        let mut all: Vec<[f32; 2]> = (0..90)
            .map(|_| {
                host.step(app, 0.016, &[]);
                let t = host.info().last;
                [t.ui_ms, t.encode_ms]
            })
            .collect();
        all.sort_by(|a, b| a[0].total_cmp(&b[0]));
        println!("MOVES {what}: build half {:.2} worst {:.2} | send {:.2} | redrawn {} k", all[45][0], all[89][0], all[45][1], host.info().gpu.redrawn_px / 1000);
    };
    measure(&mut host, &mut app, "home");
    app.0.audio = Arc::new(PlayerState { audio_loading: true, ..(*app.0.audio).clone() });
    app.0.v.expanded = true;
    measure(&mut host, &mut app, "song that loads");
    app.0.v.expanded = false;
    app.0.v.pane = Pane::Studio;
    app.0.v.studio.zone = 4;
    measure(&mut host, &mut app, "Personalizar, waves");
    phone::set_low(0);
}

/// With a song in the hand, the edge of the screen is the bar: the page goes where the finger
/// says, from end to end, and the song is left there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_carried_song_takes_the_bar() {
    use rust_glass::input::{Event::Touch, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    my_list(&mut app.0);
    let r = app.0.route.clone();
    let Some(Page::List(mut l)) = app.0.pages.get(&r).map(|p| p.as_ref().clone()) else { unreachable!() };
    l.tracks = (0..400).map(varied).collect();
    l.uids = (0..400).map(|i| format!("u{i}")).collect();
    l.total_tracks = 400;
    app.0.pages.insert(r.clone(), Arc::new(Page::List(l)));
    host.settle(&mut app, 1.);
    let songs: Vec<Rect> = app.0.v.right_targets.iter().filter(|(a, m)| a.height() > 40. && matches!(m, menus::Menu::Song(..))).map(|t| t.0).collect();
    let at = vec2(150., songs[1].center().y);
    host.step(&mut app, 0.016, &[Touch(Down, at)]);
    for _ in 0..50 {
        host.step(&mut app, 0.016, &[]);
    }
    assert!(app.0.v.carry.is_some(), "the song is in the air");
    let was = |app: &Show| app.0.v.scrolls.get(&r).copied().unwrap_or(0.);
    let x = host.ctx.screen.right() - 10.;
    let go = |host: &mut Headless, app: &mut Show, from: Vec2, to: Vec2| {
        for n in 1..=30 {
            host.step(app, 0.016, &[Touch(Move, from + (to - from) * (n as f32 / 30.))]);
        }
        for _ in 0..12 {
            host.step(app, 0.016, &[]);
        }
    };
    let bar = |app: &Show| app.0.v.carry.as_ref().is_some_and(|c| c.bar());
    let begin = was(&app);
    go(&mut host, &mut app, at, vec2(x, at.y));
    let there = was(&app);
    assert!((there - begin).abs() < 700., "it jumped on getting to the bar: {begin} {there}");
    let low = vec2(x, app.0.v.frame.body.bottom() + 40.);
    go(&mut host, &mut app, vec2(x, at.y), low);
    assert!(bar(&app) && was(&app) > there + 2_000., "slow: {}", was(&app));
    for _ in 0..120 {
        host.step(&mut app, 0.016, &[]);
    }
    let end = was(&app);
    assert!(end > 20_000., "the page doesn't follow: {end}");
    assert!(app.0.v.carry.is_some(), "it fell");
    go(&mut host, &mut app, low, vec2(x, 500.));
    let half = was(&app);
    assert!(half > end * 0.2 && half < end * 0.9, "half way is {half} of {end}");
    // Away from the edge it's only a carried song again: it stays there.
    let mid = vec2(150., 500.);
    go(&mut host, &mut app, vec2(x, 500.), mid);
    assert!((was(&app) - half).abs() < 400., "it went on by itself");
    let slot = app.0.v.carry.as_ref().unwrap().slot();
    assert!(slot > 60 && slot < 370, "left at {slot}");
    host.step(&mut app, 0.016, &[Touch(Up, mid)]);
}

/// One finger holds the song and another moves the page: by its bar from end to end, or by the
/// page itself. The song stays under the first one all the time.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_second_finger_takes_the_bar() {
    use rust_glass::input::{Event::{Second, Touch}, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    my_list(&mut app.0);
    let r = app.0.route.clone();
    let Some(Page::List(mut l)) = app.0.pages.get(&r).map(|p| p.as_ref().clone()) else { unreachable!() };
    l.tracks = (0..500).map(varied).collect();
    l.uids = (0..500).map(|i| format!("u{i}")).collect();
    l.total_tracks = 500;
    app.0.pages.insert(r.clone(), Arc::new(Page::List(l)));
    host.settle(&mut app, 1.);
    let at = app.0.v.right_targets.iter().filter(|(a, m)| a.height() > 40. && matches!(m, menus::Menu::Song(..))).map(|t| vec2(150., t.0.center().y)).nth(1).unwrap();
    host.step(&mut app, 0.016, &[Touch(Down, at)]);
    for _ in 0..50 {
        host.step(&mut app, 0.016, &[]);
    }
    assert!(app.0.v.carry.is_some(), "the song is in the air");
    let was = |app: &Show| app.0.v.scrolls.get(&r).copied().unwrap_or(0.);
    let slot = |app: &Show| app.0.v.carry.as_ref().expect("it fell").slot();
    let go = |host: &mut Headless, app: &mut Show, x: f32, from: f32, to: f32| {
        host.step(app, 0.016, &[Second(Down, vec2(x, from))]);
        for n in 1..=40 {
            host.step(app, 0.016, &[Second(Move, vec2(x, from + (to - from) * n as f32 / 40.))]);
        }
        for _ in 0..15 {
            host.step(app, 0.016, &[]);
        }
    };
    let x = host.ctx.screen.right() - 12.;
    let low = host.ctx.screen.bottom() - 90.;
    go(&mut host, &mut app, x, 200., low);
    let end = was(&app);
    assert!(end > 25_000. && slot(&app) > 480, "it didn't get to the end: {end} {}", slot(&app));
    host.step(&mut app, 0.016, &[Second(Up, vec2(x, low))]);
    for _ in 0..20 {
        host.step(&mut app, 0.016, &[]);
    }
    assert!((was(&app) - end).abs() < 1., "it went on by itself");
    // In the middle of the bar, without having held it first.
    go(&mut host, &mut app, x, 450., 451.);
    let half = was(&app);
    assert!(half > end * 0.2 && half < end * 0.8, "{half} of {end}");
    host.step(&mut app, 0.016, &[Second(Up, vec2(x, 451.))]);
    // By the page: as far as the finger goes.
    go(&mut host, &mut app, 250., 600., 400.);
    assert!((was(&app) - half - 200.).abs() < 8., "the page went {}", was(&app) - half);
    host.step(&mut app, 0.016, &[Second(Up, vec2(250., 400.))]);
    let left = slot(&app);
    assert!(left > 100 && left < 400, "left at {left}");
    host.step(&mut app, 0.016, &[Touch(Up, at)]);
    for _ in 0..90 {
        host.step(&mut app, 0.016, &[]);
    }
    assert!(app.0.v.carry.is_none(), "it stays in the air");
}

/// The little player: a flick is another song, seen at once, and up opens it and nothing else.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_finger_turns_the_little_player() {
    use rust_glass::input::{Event::Touch, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    let songs: Vec<Track> = (0..6).map(|i| Track { uri: format!("spotify:track:clip{i}"), title: format!("Clip {i}"), ..song(i) }).collect();
    app.0.v.tryouts.for_you = Arc::new(songs.clone());
    app.0.go(Route::Moments);
    host.settle(&mut app, 0.6);
    app.0.clip_pressed(&songs, &songs[1], false);
    host.step(&mut app, 0.016, &[]);
    let bar = app.0.v.bar_cover;
    let from = vec2(host.ctx.screen.center().x, bar.center().y - 10.);
    let now = |app: &Show| app.0.clip_song().map(|t| t.title);
    assert_eq!(now(&app).as_deref(), Some("Clip 1"));
    // How a finger goes: slow and short, quick, all in one frame, and with a stop in the middle.
    let mut flick = |app: &mut Show, by: &[Vec2], once: bool| {
        let mut ev = vec![Touch(Down, from)];
        ev.extend(by.iter().map(|b| Touch(Move, from + *b)));
        ev.push(Touch(Up, from + by[by.len() - 1]));
        if once {
            host.step(app, 0.016, &ev);
        } else {
            for e in ev {
                host.step(app, 0.016, &[e]);
            }
        }
        for _ in 0..3 {
            host.step(app, 0.016, &[]);
        }
    };
    flick(&mut app, &[vec2(-20., 3.), vec2(-40., 6.)], false);
    assert_eq!(now(&app).as_deref(), Some("Clip 2"));
    assert_eq!(app.0.clip_coming().map(|t| t.title).as_deref(), Some("Clip 2"), "it shows what's coming");
    flick(&mut app, &[vec2(-25., 0.), vec2(-45., 0.)], true);
    assert_eq!(now(&app).as_deref(), Some("Clip 3"));
    flick(&mut app, &[vec2(-20., 18.), vec2(-60., 50.)], false);
    assert_eq!(now(&app).as_deref(), Some("Clip 4"), "a thumb goes in an arc");
    flick(&mut app, &[vec2(30., 0.), vec2(60., 0.)], false);
    assert_eq!(now(&app).as_deref(), Some("Clip 3"), "back is the one before");
    assert!(!app.0.v.expanded);
    let up: Vec<Vec2> = (1..=14).map(|n| vec2(0., -20. * n as f32)).collect();
    flick(&mut app, &up, false);
    assert!(app.0.v.expanded && app.0.v.pane == Pane::None, "it opened more than the player");
}

/// The bar at the edge comes while the page moves, and takes it as far as the finger goes.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_finger_takes_the_bar() {
    use rust_glass::input::{Event::Touch, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    let r = Route::item("spotify:playlist:l3");
    let Some(Page::List(mut l)) = app.0.pages.get(&r).map(|p| p.as_ref().clone()) else { unreachable!() };
    l.tracks = (0..516).map(|i| Track { uri: format!("spotify:track:big{i}"), title: format!("Canción {i}"), ..song(i % 12) }).collect();
    l.total_tracks = 516;
    app.0.pages.insert(r.clone(), Arc::new(Page::List(l)));
    app.0.go(r.clone());
    host.settle(&mut app, 1.);
    let shot = |host: &Headless, name: &str| {
        let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
        image::RgbaImage::from_raw(1080, 2340, host.pixels()).unwrap().save(dir.join(name)).unwrap();
    };
    let at = |app: &Show| app.0.v.scrolls.get(&r).copied().unwrap_or(0.);
    let x = host.ctx.screen.right() - 8.;
    // At rest there's nothing there: the page is what moves, and the bar comes.
    let mid = vec2(120., 500.);
    host.step(&mut app, 0.016, &[Touch(Down, mid)]);
    for n in 1..8 {
        host.step(&mut app, 0.016, &[Touch(Move, mid - vec2(0., n as f32 * 9.))]);
    }
    for _ in 0..8 {
        host.step(&mut app, 0.016, &[Touch(Move, mid - vec2(0., 63.))]);
    }
    host.step(&mut app, 0.016, &[Touch(Up, mid - vec2(0., 63.))]);
    let from = at(&app);
    assert!(from > 20. && from < 200., "{from}");
    for _ in 0..12 {
        host.step(&mut app, 0.016, &[]);
    }
    host.ctx.toast(Some(Icon::Headphones), "Sobra");
    host.ctx.toast(Some(Icon::Queue), "Apuntada. Esta cuenta de YouTube no tiene Premium: entra con la que sí lo tiene");
    shot(&host, "bar-0.png");
    // The bar is at the top of the page still.
    let y = app.0.v.frame.body.top() + 34.;
    host.step(&mut app, 0.016, &[Touch(Down, vec2(x, y))]);
    for n in 1..20 {
        host.step(&mut app, 0.016, &[Touch(Move, vec2(x, y + n as f32 * 12.))]);
    }
    for _ in 0..30 {
        host.step(&mut app, 0.016, &[]);
    }
    shot(&host, "bar-1.png");
    let far = at(&app);
    assert!(far > 8000., "{far}");
    assert!(app.0.route == r && app.0.v.carry.is_none());
    host.step(&mut app, 0.016, &[Touch(Up, vec2(x, y + 228.))]);
    host.settle(&mut app, 3.);
    assert!((at(&app) - far).abs() < 2., "it stays where it was left");
    shot(&host, "bar-2.png");
}

/// A shelf goes with the finger and rests on whole cards, with no arrows to press.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn a_finger_slides_a_shelf() {
    use rust_glass::input::{Event::Touch, TouchPhase::*};
    let (mut host, mut app) = phone_host().await;
    app.0.go(Route::home());
    host.settle(&mut app, 1.);
    let cards = |app: &Show| -> Vec<Rect> { app.0.v.right_targets.iter().map(|t| t.0).filter(|r| r.width() > 150. && r.height() > 200.).collect() };
    let before = cards(&app);
    let at = before[0].center();
    let row = |v: Vec<Rect>| -> Vec<f32> { v.iter().filter(|r| (r.center().y - at.y).abs() < 2.).map(|r| r.left().round()).collect() };
    let page = app.0.route.clone();
    host.step(&mut app, 0.016, &[Touch(Down, at)]);
    for n in 1..10 {
        host.step(&mut app, 0.016, &[Touch(Move, at - vec2(n as f32 * 14., 0.))]);
    }
    let held = row(cards(&app));
    host.step(&mut app, 0.016, &[Touch(Up, at - vec2(126., 0.))]);
    let mut furthest = 0f32;
    for _ in 0..60 {
        host.step(&mut app, 0.016, &[]);
        furthest = row(cards(&app)).into_iter().fold(furthest, f32::min);
    }
    let after = row(cards(&app));
    assert!(app.0.route == page, "sliding isn't pressing");
    assert!(held.iter().any(|x| *x < 0.), "it goes with the finger");
    assert!(furthest < -160. && after == row(before), "whole cards, further on");
}

/// What each frame costs while a panel is carried around, on a big screen.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn drag_cost() {
    use rust_glass::input::Event::{Focus, PointerDown, PointerMoved, PointerUp};
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    assert!(mix::root().starts_with(&dir));
    let mut host = Headless::new(2560, 1600, 1.5).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.accent = accent_color();
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let g = glow(&mut host.ctx);
    println!("on {}", host.describe());
    for pane in [Pane::None, Pane::Studio, Pane::Queue, Pane::Lyrics, Pane::Tempo, Pane::Equalizer, Pane::Sleep, Pane::Details, Pane::Connect, Pane::AudioOutput] {
        let mut app = Show(desk(&mut host.ctx).await, g);
        app.0.extra.style.waves[0] = style::Wave { kind: 32, power: 0.6, height: 0.15, zoom: 1.5, ..Default::default() };
        host.ctx.quality = rust_glass::Quality::Reduced;
        host.step(&mut app, 0.02, &[Focus(true)]);
        host.settle(&mut app, 0.4);
        app.0.v.pane = pane;
        (app.0.v.studio.zone, app.0.v.studio.family) = (std::env::var("ZONE").ok().and_then(|z| z.parse().ok()).unwrap_or(4), 4);
        (app.0.extra.style.line, app.0.extra.style.star_mark) = (2, stars::MELT);
        host.settle(&mut app, 1.2);
        let r = app.0.v.pane_rect;
        let from = if pane == Pane::None { vec2(800., 400.) } else { vec2(r.left() + 150., r.top() + 12.) };
        let measure = |host: &mut Headless, app: &mut Show, name: &str, moving: bool| {
            let (mut all, mut late, mut px) = (vec![], 0f32, [0u64; 3]);
            for i in 0..90 {
                let p = from + if moving { vec2(-4. * i as f32, 90. * (i as f32 * 0.07).sin().abs()) } else { vec2(0., 0.) };
                host.step(app, 1. / 240., &[PointerMoved(p)]);
                let (t, f) = (host.info().last, host.info().gpu);
                all.push([t.ui_ms, t.encode_ms, t.gpu_ms.unwrap_or(0.)]);
                px = [f.passes as u64, f.redrawn_px / 1000, f.captured_px / 1000];
                if moving && i > 10 && pane != Pane::None {
                    let r = app.0.v.pane_rect;
                    late = late.max((r.left() + 150. - p.x).abs());
                }
            }
            let say = [0, 1, 2].map(|k| {
                all.sort_by(|a, b| a[k].total_cmp(&b[k]));
                format!("{:.2}/{:.2}", all[45][k], all[88][k])
            });
            println!("DRAG {pane:?} {name}: window {} sent {} card {} ms (half/worst), {} passes, {} kpx drawn, {} kpx read, behind {late:.0} pt", say[0], say[1], say[2], px[0], px[1], px[2]);
        };
        measure(&mut host, &mut app, "still", false);
        host.step(&mut app, 0.004, &[PointerDown]);
        measure(&mut host, &mut app, "moving", true);
        host.step(&mut app, 0.004, &[PointerUp]);
    }
}

/// What's moved stays where it's left, and two presses of the other button take it back.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn what_floats_stays_and_comes_back() {
    use rust_glass::input::Event::{Focus, PointerDown, PointerMoved, PointerUp, SecondaryDown};
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert!(mix::root().starts_with(&dir));
    let mut host = Headless::new(1340, 844, 1.).unwrap();
    host.ctx.theme.dark = true;
    let g = glow(&mut host.ctx);
    let mut app = Show(desk(&mut host.ctx).await, g);
    let drag = |host: &mut Headless, app: &mut Show, from: Vec2, to: Vec2| {
        host.step(app, 0.02, &[PointerMoved(from)]);
        host.step(app, 0.02, &[PointerDown]);
        for i in 1..=10 {
            host.step(app, 0.02, &[PointerMoved(from.lerp(to, i as f32 / 10.))]);
        }
        host.step(app, 0.02, &[PointerUp]);
        host.settle(app, 1.);
    };
    let back = |host: &mut Headless, app: &mut Show, at: Vec2| {
        host.step(app, 0.5, &[PointerMoved(at)]);
        host.step(app, 0.05, &[SecondaryDown]);
        host.step(app, 0.12, &[SecondaryDown]);
        host.settle(app, 1.5);
    };
    let near = |a: Rect, b: Rect| (a.min - b.min).length() < 1.5 && (a.max - b.max).length() < 1.5;
    host.step(&mut app, 0.02, &[Focus(true)]);
    film(&mut app.0, 854, 480);
    app.0.extra.small_film = true;
    host.settle(&mut app, 1.5);
    let home = app.0.v.square.at.expect("in the view");
    // The view goes down: it stays, in the same place.
    app.0.v.expanded = false;
    host.settle(&mut app, 1.5);
    assert!(near(app.0.v.square.at.expect("outside"), home));
    drag(&mut host, &mut app, home.center(), home.center() - vec2(420., 230.));
    let left = app.0.v.square.at.unwrap();
    assert!(near(left, home.translate(vec2(-420., -230.))), "{left:?} {home:?}");
    // Stretched by a corner, the opposite one doesn't move.
    drag(&mut host, &mut app, left.max - vec2(6., 6.), left.max + vec2(80., 40.));
    let big = app.0.v.square.at.unwrap();
    assert!(big.width() > left.width() + 50. && (big.min - left.min).length() < 1.5, "{big:?}");
    app.0.v.expanded = true;
    host.settle(&mut app, 1.5);
    assert!(near(app.0.v.square.at.unwrap(), big), "the same in the view");
    back(&mut host, &mut app, big.center());
    assert!(near(app.0.v.square.at.unwrap(), home));
    // A panel that opens on it pushes it aside whole, and gives it its place back on closing.
    app.0.v.expanded = false;
    host.settle(&mut app, 1.);
    for pane in [Pane::Lyrics, Pane::Queue, Pane::Connect] {
        app.0.v.pane = pane;
        host.settle(&mut app, 2.);
        let (at, panel) = (app.0.v.square.at.unwrap(), app.0.v.pane_rect);
        assert!(panel.intersects(&home), "{pane:?} opens where it was");
        assert!(!at.intersects(&panel) && (at.size() - home.size()).length() < 1.5, "{pane:?} {at:?} {panel:?}");
        assert!(app.0.extra.film_at.is_none(), "that isn't its place");
        app.0.v.pane = Pane::None;
        host.settle(&mut app, 2.);
        assert!(near(app.0.v.square.at.unwrap(), home), "{pane:?} gives it back");
    }
    // Its close button takes it away outside, and nothing else.
    let x = vec2(home.right() - 23., home.top() + 23.);
    drag(&mut host, &mut app, x, x);
    assert!(app.0.v.square.at.is_none() && app.0.extra.canvas && !app.0.v.expanded);
    for pane in [Pane::Lyrics, Pane::Queue, Pane::Details, Pane::Connect] {
        app.0.v.pane = pane;
        host.settle(&mut app, 1.5);
        let first = app.0.v.pane_rect;
        let grab = first.min + vec2(if pane == Pane::Queue { first.width() - 106. } else { 150. }, 12.);
        drag(&mut host, &mut app, grab, grab - vec2(300., 0.));
        let moved = app.0.v.pane_rect;
        assert!(!near(moved, first), "{pane:?} moves");
        // Closed and opened again, it's there.
        app.0.v.pane = Pane::None;
        host.settle(&mut app, 1.);
        app.0.v.pane = pane;
        host.settle(&mut app, 1.5);
        assert!(near(app.0.v.pane_rect, moved), "{pane:?} stays");
        // Two of the usual button don't take it back.
        let at = moved.min + (grab - first.min);
        for _ in 0..2 {
            host.step(&mut app, 0.06, &[PointerMoved(at), PointerDown]);
            host.step(&mut app, 0.06, &[PointerUp]);
        }
        host.settle(&mut app, 1.);
        assert!(near(app.0.v.pane_rect, moved), "{pane:?} stays with the usual button");
        back(&mut host, &mut app, at);
        assert!(near(app.0.v.pane_rect, first), "{pane:?} comes back: {:?} {first:?}", app.0.v.pane_rect);
        app.0.v.pane = Pane::None;
        host.settle(&mut app, 1.);
    }
}

/// The player's buttons say their name under the pointer only for whoever asks for it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn buttons_keep_their_names_to_themselves() {
    use rust_glass::input::Event::{Focus, PointerMoved};
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert!(mix::root().starts_with(&dir));
    let mut host = Headless::new(1340, 844, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.set_accessibility(true);
    let g = glow(&mut host.ctx);
    let mut app = Show(desk(&mut host.ctx).await, g);
    host.step(&mut app, 0.02, &[Focus(true)]);
    for open in [false, true] {
        app.0.v.expanded = open;
        host.settle(&mut app, 2.);
        let named = |ctx: &Context| ctx.access_nodes().iter().rev().find(|n| n.label == tr("Next")).map(|n| n.rect);
        let next = named(&host.ctx).expect("the button is there");
        let mut seen = Vec::new();
        for tips in [false, true] {
            app.0.extra.tips = tips;
            host.step(&mut app, 0.02, &[PointerMoved(vec2(2., 400.))]);
            host.settle(&mut app, 1.);
            host.step(&mut app, 0.02, &[PointerMoved(next.center())]);
            for _ in 0..60 {
                host.step(&mut app, 0.02, &[]);
            }
            seen.push(host.ctx.drawn_layer("tooltip"));
        }
        assert_eq!(seen, [false, true], "expanded: {open}");
    }
}

/// The same in a real window, with a mouse of a thousand moves a second. `RUST_GLASS_TRACE`
/// says where each frame goes.
#[cfg(windows)]
struct Real {
    desk: Option<Desk>,
    glow: Option<ImageId>,
    window: Option<Arc<Window>>,
    pane: Pane,
    header: Arc<std::sync::Mutex<Option<Vec2>>>,
}
#[cfg(windows)]
impl App for Real {
    fn decorations(&self) -> bool {
        false
    }
    fn host_window(&mut self, w: Arc<Window>) {
        w.set_maximized(true);
        self.window = Some(w);
    }
    fn setup(&mut self, ctx: &mut Context) {
        ctx.theme.dark = true;
        ctx.theme.accent = accent_color();
        ctx.theme.glass_tint = 0.22;
        ctx.theme.thick.blur = 32.;
        self.glow = Some(glow(ctx));
    }
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        if self.desk.is_none() {
            let mut d = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(desk(ctx)));
            d.extra.style.waves[0] = style::Wave { kind: 32, power: 0.6, height: 0.15, zoom: 1.5, ..Default::default() };
            (d.v.studio.zone, d.v.studio.family) = (4, 4);
            self.desk = Some(d);
        }
        let d = self.desk.as_mut().unwrap();
        ctx.quality = rust_glass::Quality::Reduced;
        if ctx.time > 1. && d.v.last_pane != self.pane {
            d.v.pane = self.pane;
        }
        d.dress(ctx);
        d.shell(ctx, self.glow.unwrap());
        if ctx.time > 2.5 {
            let r = d.v.pane_rect;
            let mut at = self.header.lock().unwrap();
            if at.is_none() {
                *at = Some(vec2(r.left() + 150., r.top() + 12.) * ctx.pixels_per_point);
            }
        }
    }
}
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a window, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn drag_real() {
    use windows::{Win32::Foundation::{LPARAM, WPARAM}, Win32::UI::WindowsAndMessaging::*, core::w};
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    assert!(mix::root().starts_with(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap()));
    let header = Arc::new(std::sync::Mutex::new(None));
    let seen = header.clone();
    std::thread::spawn(move || {
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        let start = loop {
            wait(50);
            let at: Option<Vec2> = *seen.lock().unwrap();
            if let Some(at) = at { break at }
        };
        let h = unsafe { FindWindowW(None, w!("RustifYT drag")) }.unwrap();
        let send = |m: u32, k: usize, p: Vec2| unsafe {
            let _ = PostMessageW(Some(h), m, WPARAM(k), LPARAM(((p.y as i32) << 16 | (p.x as i32 & 0xffff)) as isize));
        };
        send(WM_MOUSEMOVE, 0, start);
        wait(300);
        send(WM_LBUTTONDOWN, 1, start);
        let began = std::time::Instant::now();
        let mut n = 0u64;
        while began.elapsed().as_secs_f32() < 4. {
            n += 1;
            while (began.elapsed().as_micros() as u64) < n * 1000 { std::thread::yield_now(); }
            let t = began.elapsed().as_secs_f32();
            send(WM_MOUSEMOVE, 1, start + vec2(-500. * (t * 1.6).sin().abs(), 260. * (t * 2.3).sin().abs()));
        }
        send(WM_LBUTTONUP, 0, start);
        wait(200);
        send(WM_CLOSE, 0, start);
    });
    let pane = if std::env::var("ONLY").is_ok_and(|p| p == "queue") { Pane::Queue } else { Pane::Studio };
    let app = Real { desk: None, glow: None, window: None, pane, header };
    tokio::task::block_in_place(|| {
        run(rust_glass::app::Options { title: "RustifYT drag".into(), size: (1340., 844.), scripted: true, ..Default::default() }, app).unwrap()
    });
}

/// The mini player in a real window: each press on it takes it, however short the one before was.
#[cfg(windows)]
struct Loose(Option<Desk>);
#[cfg(windows)]
impl App for Loose {
    fn floats(&self) -> Vec<rust_glass::Float> {
        self.0.as_ref().map(|d| d.float_list()).unwrap_or_default()
    }
    fn float_window(&mut self, key: u32, w: Arc<Window>) {
        self.0.as_mut().unwrap().float_window(key, w);
    }
    fn update_float(&mut self, key: u32, ctx: &mut Context) {
        self.0.as_mut().unwrap().draw_float(key, ctx);
    }
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        if self.0.is_none() {
            let mut d = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(desk(ctx)));
            d.toggle_float(floats::Kind::Mini);
            self.0 = Some(d);
        }
    }
}
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a window, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn the_mini_player_can_always_be_moved() {
    use windows::{core::PCWSTR, Win32::Foundation::{LPARAM, RECT, WPARAM}, Win32::UI::WindowsAndMessaging::*};
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    assert!(mix::root().starts_with(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap()));
    let clicks = std::thread::spawn(|| {
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        wait(4000);
        let find = |t: &str| {
            let t: Vec<u16> = t.encode_utf16().chain([0]).collect();
            unsafe { FindWindowW(None, PCWSTR(t.as_ptr())) }
        };
        let h = find("RustifYT · Mini reproductor").unwrap();
        let send = |m, k| unsafe {
            let _ = PostMessageW(Some(h), m, WPARAM(k), LPARAM(8 << 16 | 200));
        };
        let place = || {
            let mut r = RECT::default();
            unsafe { GetWindowRect(h, &mut r).unwrap() };
            (r.left, r.top)
        };
        let to = |x, y| *moving::POINTER.lock().unwrap() = Some((x, y));
        let mut moved = 0;
        for _ in 0..4 {
            let from = place();
            to(from.0 + 200, from.1 + 8);
            send(WM_MOUSEMOVE, 0);
            wait(60);
            // Too short for the window to notice before it ends.
            send(WM_LBUTTONDOWN, 1);
            send(WM_LBUTTONUP, 0);
            wait(200);
            send(WM_LBUTTONDOWN, 1);
            wait(80);
            for step in 1..=10 {
                to(from.0 + 200 + step * 4, from.1 + 8 + step * 2);
                send(WM_MOUSEMOVE, 1);
                wait(8);
            }
            send(WM_LBUTTONUP, 0);
            wait(300);
            moved += (place() == (from.0 + 40, from.1 + 20)) as u32;
        }
        let main = find("RustifYT loose").unwrap();
        unsafe {
            let _ = PostMessageW(Some(main), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        moved
    });
    tokio::task::block_in_place(|| {
        run(rust_glass::app::Options { title: "RustifYT loose".into(), size: (600., 400.), scripted: true, ..Default::default() }, Loose(None)).unwrap()
    });
    assert_eq!(clicks.join().unwrap(), 4);
}

/// Every choice of the appearance, drawn: one that changes nothing anywhere, or draws the same
/// as another, is a phantom.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn every_choice_shows() {
    use serde_json::{json, Value};
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    let part = std::env::var("PART").unwrap_or("0/1".into());
    let (mine, of) = part.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    let mut host = Headless::new(1100, 700, 1.).unwrap();
    let mut small = Headless::new(372, 116, 1.).unwrap();
    for h in [&mut host, &mut small] {
        h.ctx.theme.dark = true;
        h.ctx.theme.accent = accent_color();
    }
    let g = glow(&mut host.ctx);
    let scenes: [fn(&mut Desk); 6] = [
        |_| (),
        |d| d.go(Route::item("spotify:playlist:l3")),
        |d| d.go(Route::library()),
        |d| d.v.expanded = true,
        |d| (d.v.pane, d.extra.style.panes) = (Pane::Lyrics, 1),
        |d| (d.v.expanded, d.v.stage.mode) = (true, 1),
    ];
    let plain = style::Style { accent: style::OWN, second: Some(0xffd2b0), waves: Default::default(), ..Default::default() };
    let rich = style::Style { star_mark: 1, star_ink: 2, line: 2, edge: 1, side_cut: 1, bar_cut: 1, order: 2, boxed: true, bar_cover: 1, ..plain.clone() };
    let read = |v: &Value| serde_json::from_value::<style::Style>(v.clone()).ok().map(style::Style::sane);
    // What each choice can be, as it's kept: the numbers that `sane` leaves alone, both ends of a slider.
    let base = serde_json::to_value(&plain).unwrap();
    let mut all: Vec<(String, Vec<Value>)> = Vec::new();
    let at = |v: &Value, path: &str| v.pointer(path).cloned().unwrap_or(Value::Null);
    let mut paths = Vec::new();
    for (k, v) in base.as_object().unwrap() {
        match v {
            Value::Object(o) => paths.extend(o.keys().filter(|k| *k != "own").map(|x| format!("/{k}/{x}"))),
            Value::Array(_) => (),
            // These are how it moves.
            _ if ["speed", "bounce", "enter", "open"].contains(&k.as_str()) => (),
            _ => paths.push(format!("/{k}")),
        }
    }
    for path in paths {
        let tried = match (path.as_str(), at(&base, &path)) {
            ("/mini_hide", _) => (0..style::MINI_PARTS.len()).map(|n| json!(1 << n)).collect(),
            ("/bar_hide", _) => (0..style::BAR_PARTS.len()).map(|n| json!(1 << n)).collect(),
            ("/own" | "/second" | "/star_own" | "/star_mine", _) => vec![json!(0x40ff90)],
            ("/body" | "/title" | "/verse", _) => vec![json!("Georgia")],
            (_, Value::Bool(b)) => vec![json!(!b)],
            (_, Value::Number(n)) if n.is_u64() => (0..80).map(|n| json!(n)).collect(),
            _ => vec![json!(-1e6), json!(1e6)],
        };
        all.push((path, tried));
    }
    let same = |a: &[u8], b: &[u8]| a.len() == b.len() && a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 6)).count() < 12;
    // ONLY=float_skin looks at those alone.
    let only = std::env::var("ONLY").unwrap_or_default();
    all.retain(|(p, _)| only.is_empty() || only.split(',').any(|o| p.contains(o)));
    for (_, (path, tried)) in all.iter().enumerate().filter(|(n, _)| n % of == mine) {
        let mut seen: Vec<(Value, Vec<Vec<u8>>)> = Vec::new();
        let first = at(&base, path);
        for want in std::iter::once(&first).chain(tried) {
            let mut shots = Vec::new();
            let mut fits = true;
            for style in [&plain, &rich] {
                let mut v = serde_json::to_value(style).unwrap();
                let Some(place) = v.pointer_mut(path) else { continue };
                *place = want.clone();
                if let Some((part, _)) = path[1..].split_once('/') {
                    v[part]["own"] = json!(true);
                    if path.contains("/edge_") {
                        v[part]["edge"] = json!(1);
                    }
                }
                let Some(style) = read(&v) else { fits = false; break };
                let got = at(&serde_json::to_value(&style).unwrap(), path);
                if want.is_u64() && got != *want {
                    fits = false;
                    break;
                }
                let still = |d: &mut Desk| {
                    (d.extra.reduce, d.extra.calm) = (true, true);
                    d.extra.style = style.clone();
                    Arc::make_mut(&mut d.audio).playing = false;
                };
                for set in scenes {
                    let mut app = Show(desk(&mut host.ctx).await, g);
                    still(&mut app.0);
                    set(&mut app.0);
                    app.0.v.stage.reset = app.0.v.expanded;
                    host.settle(&mut app, 0.5);
                    shots.push(host.pixels());
                }
                let mut app = Small(desk(&mut small.ctx).await, floats::Kind::Mini as u32);
                still(&mut app.0);
                app.0.toggle_float(floats::Kind::Mini);
                small.settle(&mut app, 0.5);
                shots.push(small.pixels());
            }
            if !fits {
                continue;
            }
            if let Some((twin, _)) = seen.iter().find(|(v, s)| *v != *want && s.iter().zip(&shots).all(|(a, b)| same(a, b))) {
                println!("PHANTOM {path}: {want} looks like {twin}");
            }
            if !seen.iter().any(|s| s.0 == *want) {
                seen.push((want.clone(), shots));
            }
        }
        println!("CHOICE {path}: {}", seen.len());
    }
}

struct Small(Desk, u32);
impl App for Small {
    fn update(&mut self, ctx: &mut Context, _: &rust_glass::FrameInfo) {
        self.0.dress(ctx);
        self.0.draw_float(self.1, ctx);
    }
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn small_windows() {
    use floats::Kind;
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    for (name, kind, w, h, over) in [
        ("mini", Kind::Mini, 372, 116, false),
        ("mini-over", Kind::Mini, 372, 116, true),
        ("mini-press", Kind::Mini, 372, 116, true),
        ("mini-least", Kind::Mini, 290, 108, true),
        ("mini-tall", Kind::Mini, 300, 400, true),
        ("mini-wave", Kind::Mini, 372, 116, false),
        ("mini-bare", Kind::Mini, 372, 116, false),
        ("mini-cover", Kind::Mini, 116, 116, false),
        ("mini-cover-over", Kind::Mini, 116, 116, true),
        ("mini-cover-big", Kind::Mini, 220, 220, true),
        ("mini-cover-round", Kind::Mini, 116, 116, true),
        ("mini-cover-least", Kind::Mini, 84, 84, true),
        ("float-lyrics", Kind::Lyrics, 400, 460, true),
        ("float-queue", Kind::Queue, 360, 460, false),
    ] {
        let mut host = Headless::new(w * 3 / 2, h * 3 / 2, 1.5).unwrap();
        host.ctx.theme.dark = true;
        host.ctx.theme.accent = accent_color();
        let mut d = desk(&mut host.ctx).await;
        let s = &mut d.extra.style;
        s.mini = name.contains("cover") as usize;
        s.float_cover = name.contains("round") as usize;
        s.line = if name == "mini" { 0 } else { 2 };
        s.mini_hide = if name == "mini-bare" { 0b110010001 } else { 0 };
        d.toggle_float(kind);
        let art = std::mem::take(&mut d.art);
        d.floats[0].art = art;
        let mut app = Small(d, kind as u32);
        if over {
            host.step(&mut app, 0.02, &[rust_glass::input::Event::PointerMoved(if name == "mini-press" { vec2(58., 58.) } else { vec2(w as f32 * 0.5, 4.) })]);
        }
        host.settle(&mut app, 1.2);
        let shot = image::RgbaImage::from_raw(w * 3 / 2, h * 3 / 2, host.pixels()).unwrap();
        shot.save(dir.join(format!("f-{name}.png"))).unwrap();
        // Its close button closes it.
        assert!(app.0.floating(kind));
        host.step(&mut app, 0.02, &[rust_glass::input::Event::Key(Key::Escape)]);
        assert!(!app.0.floating(kind));
    }
}
/// A small window is drawn at any size: while it takes its other form, it still has the one before.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn small_windows_at_any_size() {
    use floats::Kind;
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(), "mix-fixture");
    let mut bad = vec![];
    for (w, h) in [(180u32, 180u32), (84, 84), (20, 20), (140, 260), (190, 60), (600, 24), (372, 116)] {
        let mut host = Headless::new(w, h, 1.).unwrap();
        host.ctx.theme.dark = true;
        for (kind, form) in [(Kind::Mini, 0), (Kind::Mini, 1), (Kind::Lyrics, 0), (Kind::Queue, 0)] {
            for line in [0, 2] {
                let mut d = desk(&mut host.ctx).await;
                (d.extra.style.mini, d.extra.style.line) = (form, line);
                d.toggle_float(kind);
                d.floats[0].art = std::mem::take(&mut d.art);
                let mut app = Small(d, kind as u32);
                let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let over = rust_glass::input::Event::PointerMoved(vec2(w as f32 * 0.5, 4.));
                    host.step(&mut app, 0.02, &[over]);
                    host.settle(&mut app, 0.3);
                }));
                if drawn.is_err() {
                    bad.push((w, h, kind as u32, form, line));
                    host = Headless::new(w, h, 1.).unwrap();
                    host.ctx.theme.dark = true;
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
    // On the little square, what goes on to the next song doesn't pause this one.
    use rust_glass::input::Event::*;
    let mut host = Headless::new(116, 116, 1.).unwrap();
    let mut d = desk(&mut host.ctx).await;
    d.extra.style.mini = 1;
    d.toggle_float(Kind::Mini);
    d.floats[0].art = std::mem::take(&mut d.art);
    let on = d.audio.is_on();
    let mut app = Small(d, Kind::Mini as u32);
    host.step(&mut app, 0.02, &[PointerMoved(vec2(76., 58.))]);
    host.settle(&mut app, 0.5);
    host.step(&mut app, 0.02, &[PointerDown]);
    host.step(&mut app, 0.02, &[PointerUp]);
    assert_eq!((app.0.v.stage.requested, app.0.audio.is_on()), (1, on));
}
struct Waves(style::Wave, f32, f32);
impl App for Waves {
    fn update(&mut self, ctx: &mut Context, _: &rust_glass::FrameInfo) {
        let (w, h, screen) = (self.1, self.2, ctx.screen);
        ctx.clear_color = Color::hex(0x07060d);
        let columns = (screen.width() / (w + 8.)) as usize;
        for n in 1..style::SCENES.len() {
            let i = n - 1;
            let a = rect(4. + (w + 8.) * (i % columns) as f32, 4. + (h + 8.) * (i / columns) as f32, w, h);
            let one = rust_glass::Scene {
                bands: std::array::from_fn(|i| 0.5 + 0.3 * (i as f32 * 1.7).sin()),
                beat: 0.4,
                time: 23.,
                ..look::wave_scene(&style::Wave { kind: n, power: 1., ..self.0 }, 0, 1.)
            };
            ctx.background().scene(a, &one);
        }
    }
}
struct Leaving(std::ops::Range<usize>, f32, f32);
impl App for Leaving {
    fn update(&mut self, ctx: &mut Context, _: &rust_glass::FrameInfo) {
        ctx.clear_color = Color::hex(0x07060d);
        for (row, n) in self.0.clone().enumerate() {
            for (i, life) in [1., 0.82, 0.64, 0.46, 0.28, 0.1, 0.0002].into_iter().enumerate() {
                let a = rect((self.1 + 6.) * i as f32, (self.2 + 6.) * row as f32, self.1, self.2);
                let one = rust_glass::Scene {
                    bands: std::array::from_fn(|i| 0.5 + 0.3 * (i as f32 * 1.7).sin()),
                    beat: 0.4,
                    time: 23. + (1. - life) * 2.,
                    life,
                    ..look::wave_scene(&style::Wave { kind: n, power: 1., height: 0.7, ..Default::default() }, 0, 1.)
                };
                ctx.background().scene(a, &one);
            }
        }
    }
}
/// How each wave leaves, from all of it to nothing. Something is left until near the end, and
/// nothing at it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE"]
async fn waves_leave() {
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    let (w, h) = (200u32, 112u32);
    let mut wrong = vec![];
    for part in 0..5 {
        let range = 1 + part * 11..12 + part * 11;
        let (all_w, all_h) = ((w + 6) * 7, (h + 6) * 11);
        let mut host = Headless::new(all_w, all_h, 1.).unwrap();
        host.step(&mut Leaving(range.clone(), w as f32, h as f32), 0.02, &[]);
        let shot = image::RgbaImage::from_raw(all_w, all_h, host.pixels()).unwrap();
        shot.save(dir.join(format!("leave-{part}.png"))).unwrap();
        for (row, n) in range.enumerate() {
            let light = |i: u32| -> f32 {
                let all: u32 = (0..w).flat_map(|x| (0..h).map(move |y| (x, y))).map(|(x, y)| shot.get_pixel(x + i * (w + 6), y + row as u32 * (h + 6)).0[..3].iter().map(|c| *c as u32).sum::<u32>().saturating_sub(26)).sum();
                all as f32 / (w * h) as f32
            };
            let all: Vec<f32> = (0..7).map(light).collect();
            if all[6] > 0.6 || all[3] < all[0] * 0.03 || all[5] > all[0] * 0.6 {
                wrong.push(format!("{}: {all:.1?}", style::SCENES[n]));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
/// What only plays with the music leaves when it's paused, nothing is drawn after that, and it
/// comes back with it. The others stay.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn waves_come_and_go_with_the_music() {
    let mut host = Headless::new(1100, 700, 1.).unwrap();
    let mut d = desk(&mut host.ctx).await;
    let wave = style::Wave { kind: 45, with_music: true, ..Default::default() };
    d.extra.style.waves = [wave; style::PLACES.len()];
    d.extra.style.waves[1].with_music = false;
    let g = glow(&mut host.ctx);
    let mut app = Show(d, g);
    let mut play = |app: &mut Show, on: bool, secs: f32| {
        let a = Arc::make_mut(&mut app.0.audio);
        (a.playing, a.paused) = (on, !on);
        for _ in 0..(secs / 0.05) as usize {
            host.step(app, 0.05, &[]);
        }
        look::pulse()
    };
    assert_eq!(play(&mut app, true, 4.).gone, [0.; 6]);
    let half = play(&mut app, false, 1.4).gone;
    assert!(half[0] > 0.3 && half[0] < 0.7 && half[1] == 0., "{half:?}");
    let off = play(&mut app, false, 3.);
    assert_eq!(off.gone, [1., 0., 1., 1., 1., 1.]);
    assert_eq!(play(&mut app, false, 1.).times, off.times, "it stands still once it's gone");
    // Shown while it's paused, it comes and leaves again.
    app.0.v.pane = Pane::Studio;
    (app.0.v.studio.zone, app.0.v.studio.show) = (4, Some((0, host_time(&app))));
    let shown = play(&mut app, false, 2.6);
    assert!(shown.gone[0] < 0.05 && shown.show == Some(0), "{:?}", shown.gone);
    let after = play(&mut app, false, 5.);
    assert!(after.gone[0] == 1. && after.show.is_none(), "{:?}", after.gone);
    assert_eq!(play(&mut app, true, 4.).gone, [0.; 6]);
}
fn host_time(app: &Show) -> f64 {
    app.0.v.felt_at
}
/// Every wave, large and in a bar, as it comes and with everything moved. None can leave a part
/// of its width without anything.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn waves() {
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    let plain = style::Wave { height: 0.7, ..Default::default() };
    let mut bare = vec![];
    for (name, wave, w, h, columns) in [
        ("plain", plain, 260u32, 164u32, 6u32),
        ("moved", style::Wave { up: 0.7, middle: 0.12, zoom: 1.7, ink: 3, ..plain }, 260, 164, 6),
        ("small", style::Wave { up: -0.5, middle: 0.85, zoom: 0.6, height: 0.4, ink: 6, ..plain }, 260, 164, 6),
        ("flip", style::Wave { turn: 1, rainbow: true, height: 1., ..plain }, 260, 164, 6),
        ("bar", plain, 520, 40, 3),
        ("side", plain, 90, 300, 13),
    ] {
        let rows = (style::SCENES.len() as u32 - 1).div_ceil(columns);
        let (all_w, all_h) = ((w + 8) * columns + 8, (h + 8) * rows + 8);
        let mut host = Headless::new(all_w, all_h, 1.).unwrap();
        host.step(&mut Waves(wave, w as f32, h as f32), 0.02, &[]);
        let shot = image::RgbaImage::from_raw(all_w, all_h, host.pixels()).unwrap();
        shot.save(dir.join(format!("w-{name}.png"))).unwrap();
        for n in 1..style::SCENES.len() as u32 {
            let (x0, y0) = (4 + (w + 8) * ((n - 1) % columns), 4 + (h + 8) * ((n - 1) / columns));
            // Its brightest point in each part of its width, or of its height when it is on a side.
            let parts = (w / 26).min(10);
            let lit: Vec<u32> = (0..parts)
                .map(|k| (0..w / parts).flat_map(|x| (0..h).map(move |y| (x, y))).map(|(x, y)| if wave.turn % 2 == 0 { (k * w / parts + x, y) } else { (y * w / h, (k * w / parts + x) * h / w) })
                    .map(|(x, y)| shot.get_pixel(x0 + x, y0 + y).0[..3].iter().map(|c| *c as u32).max().unwrap()).max().unwrap())
                .collect();
            if lit.iter().any(|l| *l < 45) {
                bare.push(format!("{name} {}: {lit:?}", style::SCENES[n as usize]));
            }
        }
    }
    assert!(bare.is_empty(), "with nothing in a part:\n{}", bare.join("\n"));
}
/// Each place with waves of its own, moved and sized in every way.
fn mixed(d: &mut Desk, n: usize) {
    use style::Wave;
    let w = |kind, ink, power, height, zoom, up, middle, turn| Wave { kind, ink, power, height, zoom, up, middle, turn, ..Wave::default() };
    let s = &mut d.extra.style;
    s.waves = match n {
        0 => [w(1, 0, 0.6, 0.6, 1., 0.2, 0.5, 0), w(20, 2, 0.4, 0.7, 0.6, 0., 0.5, 1), w(16, 0, 0.6, 0.8, 1., 0., 0.5, 1), w(24, 0, 0.4, 0.7, 1., 0., 0.5, 0), w(32, 0, 0.6, 0.6, 1., 0., 0.5, 0), w(28, 0, 0.8, 0.7, 1., 0., 0.5, 0)],
        1 => [w(35, 0, 0.7, 0.8, 1.4, 0.3, 0.8, 0), w(7, 3, 0.7, 0.8, 1., 0., 0.5, 0), w(0, 0, 0.5, 0.5, 1., 0., 0.5, 0), w(30, 0, 0.35, 0.7, 1., 0., 0.5, 0), w(23, 0, 0.7, 0.7, 1., 0., 0.5, 0), w(17, 0, 0.8, 0.9, 1., 0., 0.5, 0)],
        2 => [w(33, 0, 0.7, 0.8, 1., 0., 0.5, 0), w(34, 0, 0.5, 0.9, 1., 0., 0.5, 0), w(19, 5, 0.6, 0.6, 1., 0., 0.5, 0), w(0, 0, 0.35, 0.7, 1., 0., 0.5, 0), w(0, 0, 0.6, 0.5, 1., 0., 0.5, 0), w(1, 0, 0.7, 0.5, 1., 0., 0.5, 0)],
        3 => [w(37, 0, 0.6, 0.7, 1., 0., 0.5, 0), w(37, 0, 0.5, 0.7, 1., 0., 0.5, 0), w(1, 0, 0.5, 0.7, 1., 0., 0.5, 2), w(0, 0, 0.35, 0.7, 1., 0., 0.5, 0), w(0, 0, 0.6, 0.5, 1., 0., 0.5, 0), w(1, 0, 0.7, 0.5, 1., 0., 0.5, 0)],
        _ => [w(39, 1, 0.8, 0.8, 1.3, 0.5, 0.2, 0), w(2, 6, 0.6, 1., 0.8, 0., 0.5, 0), w(30, 0, 0.5, 0.7, 1., 0., 0.5, 0), w(0, 0, 0.35, 0.7, 1., 0., 0.5, 0), w(0, 0, 0.6, 0.5, 1., 0., 0.5, 0), w(1, 0, 0.7, 0.5, 1., 0., 0.5, 0)],
    };
}
/// Something like a video: hills under a sunset.
fn film(d: &mut Desk, w: u32, h: u32) {
    d.v.expanded = true;
    d.extra.canvas = true;
    let mut data = vec![];
    for y in 0..h {
        for x in 0..w {
            let hill = 0.62 + 0.1 * (x as f32 / w as f32 * 9.).sin() + 0.05 * (x as f32 / w as f32 * 23.).cos();
            let v = y as f32 / h as f32;
            data.push(if v > hill { 28. + 60. * (1. - v) } else { 90. + 120. * v } as u8);
        }
    }
    for y in 0..h / 2 {
        for _ in 0..w / 2 {
            let v = y as f32 / h as f32 * 2.;
            data.extend([(150. - 60. * v) as u8, (130. + 50. * v) as u8]);
        }
    }
    let p = native::Picture { w, h, data: Arc::new(data), full: false };
    d.movie.uri = d.audio.now_playing.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
    d.movie.available = Some(true);
    d.movie.reel = Some(reel::Reel::still(p));
}
fn waves_all(d: &mut Desk) {
    phone::set_low(0);
    for (n, w) in d.extra.style.waves.iter_mut().enumerate() {
        *w = style::Wave { kind: [1, 2, 7, 4, 20, 1][n], power: 0.8, ..Default::default() };
    }
}
fn my_list(d: &mut Desk) {
    let r = Route::item("spotify:playlist:l3");
    let Some(Page::List(mut l)) = d.pages.get(&r).map(|p| p.as_ref().clone()) else { unreachable!() };
    l.owner = "You".into();
    d.pages.insert(r.clone(), Arc::new(Page::List(l)));
    d.go(r);
}
/// A song magic shuffle chose, which both services have.
fn twice(d: &mut Desk) {
    d.v.plan = "free".into();
    let audio = Arc::make_mut(&mut d.audio);
    let uri = audio.now_playing.as_ref().unwrap().uri.clone();
    audio.suggested = Arc::new([uri.clone()].into());
    audio.format_label = "Opus 98 kbps · 48.0 kHz".into();
    audio.opened = if youtube::is_youtube(&uri) { "spotify:track:twin" } else { "youtube:track:twin" }.into();
    rustify_player::copies::learn(&audio.opened, &audio.format_label);
    rustify_player::copies::learn(&uri, "Ogg Vorbis 160 kbps");
}
fn search(d: &mut Desk, query: &str, words: &[&str], meant: Option<&str>) {
    let route = Route::Search(query.into());
    let list = PlaylistPage { tracks: (0..40).map(song).collect(), ..Default::default() };
    d.pages.insert(Route::item("spotify:playlist:mine"), Arc::new(Page::List(list)));
    let found = SearchData {
        query: query.into(),
        tracks: vec![song(4), song(0), song(6), song(9)],
        artists: vec![card(4, EntityKind::Artist), card(0, EntityKind::Artist)],
        albums: (0..6).map(|i| card(i, EntityKind::Album)).collect(),
        ..Default::default()
    };
    d.pages.insert(route.clone(), Arc::new(Page::Search(found, vec![])));
    d.pretend_found(query, vec![song(1), song(10)], words, meant);
    d.route = route;
    d.v.query = query.into();
    d.v.focus_search = true;
}
/// The slowest frames after opening each thing, the first time and the next.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "GPU gallery, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn opening() {
    let mut host = Headless::new(1340, 844, 1.).unwrap();
    host.ctx.theme.dark = true;
    let g = glow(&mut host.ctx);
    let mut app = Show(desk(&mut host.ctx).await, g);
    host.settle(&mut app, 1.);
    host.set_full_redraw(true);
    let doing: &[(&str, fn(&mut Desk))] = &[
        ("studio", |d| d.v.pane = Pane::Studio),
        ("colors", |d| d.v.studio.zone = 2),
        ("waves", |d| d.v.studio.zone = 4),
        ("letters", |d| d.v.studio.zone = 11),
        ("queue", |d| (d.v.pane, d.v.studio.zone) = (Pane::Queue, 0)),
        ("lyrics", |d| d.v.pane = Pane::Lyrics),
        ("none", |d| d.v.pane = Pane::None),
        ("expand", |d| d.expand_player(0.)),
        ("tempo", |d| d.v.pane = Pane::Tempo),
        ("eq-song", |d| d.v.pane = Pane::Equalizer),
        ("shrink", |d| d.expand_player(0.)),
        ("settings", |d| d.go(Route::Settings)),
        ("look", |d| d.v.settings_tab = 2),
        ("moments", |d| d.go(Route::Moments)),
        ("home", |d| d.go(Route::home())),
    ];
    for turn in 0..2 {
        for (name, act) in doing {
            act(&mut app.0);
            let all: Vec<f32> = (0..36)
                .map(|_| {
                    let t = Instant::now();
                    host.step(&mut app, 1. / 60., &[]);
                    t.elapsed().as_secs_f32() * 1000.
                })
                .collect();
            let worst = (0..36).max_by(|a, b| all[*a].total_cmp(&all[*b])).unwrap();
            let slow = all.iter().filter(|t| **t > 8.).count();
            println!("COST {turn} {name}: worst {:.1} ms (frame {worst}), {slow} over 8 ms, usual {:.1}", all[worst], all[20]);
        }
    }
}
