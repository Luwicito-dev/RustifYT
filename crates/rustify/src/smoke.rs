use super::*;
use rust_glass::{headless::Headless, input::Event as E};

struct Demo(Desk, ImageId);
impl App for Demo {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.0.tick(ctx);
        self.0.shell(ctx, self.1);
    }
}

#[test]
#[ignore = "renders sign-in with a simulated pairing code on a GPU"]
fn login_screens() {
    let mut host = Headless::new(760, 540, 1.).unwrap();
    host.ctx.theme.dark = true;
    let mut app = Rustify {
        #[cfg(windows)]
        start_minimized: false,
        window: None,
        auth: Auth::Start("Connect your Spotify account to get started."),
        rx: mpsc::channel().1,
        task: None,
        desk: None,
        glow: Some(glow(&mut host.ctx)),
        login_since: None,
        css: css::CssWatcher::new(css::default_css_path()),
    };
    let save = |h: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("RUSTIFY_SETUP_SHOTS") {
            image::RgbaImage::from_raw(760, 540, h.pixels())
                .unwrap().save(PathBuf::from(dir).join(name)).unwrap();
        }
    };
    host.step(&mut app, 0.02, &[E::Focus(true)]);
    host.settle(&mut app, 0.6);
    save(&host, "login.png");
    app.auth = Auth::Waiting {
        code: "ABCD 1234".into(),
        url: "https://spotify.com/pair".into(),
        base: "spotify.com/pair".into(),
        end: Instant::now() + Duration::from_secs(180),
    };
    host.settle(&mut app, 0.3);
    save(&host, "pairing.png");
    host.step(&mut app, 0.04, &[E::Key(Key::Escape)]);
    assert!(matches!(app.auth, Auth::Start(_)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in session and a GPU to check the Home overlay"]
async fn live_home_news() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.v.restore = None;
    desk.news = Some(updater::News::default());
    let mut app = Demo(desk, glow(&mut host.ctx));
    let start = Instant::now();
    while !app.0.news.as_ref().unwrap().visible() {
        host.step(&mut app, 0.04, &[]);
        assert!(start.elapsed().as_secs() < 30, "Home did not load");
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert!(app.0.pages.contains_key(&Route::home()));
    host.settle(&mut app, 0.8);
    if let Some(dir) = std::env::var_os("RUSTIFY_SETUP_SHOTS") {
        let frame = image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap();
        image::imageops::crop_imm(&frame, 260, 145, 580, 470)
            .to_image().save(PathBuf::from(dir).join("home-news.png")).unwrap();
    }
    host.step(&mut app, 0.04, &[E::Key(Key::F11)]);
    assert!(!app.0.v.fullscreen);
    host.step(&mut app, 0.04, &[E::PointerMoved(vec2(550., 535.))]);
    host.step(&mut app, 0.04, &[E::PointerDown]);
    host.step(&mut app, 0.04, &[E::PointerUp]);
    host.settle(&mut app, 0.5);
    assert!(app.0.news.is_none());
    assert_eq!(app.0.route, Route::home());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a profile with a photo and a GPU; never calls login::logout"]
async fn live_profile_and_sign_out_dialog() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.focus_ring = false;
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.v.restore = None;
    desk.extra.reduce = false;
    desk.go(Route::Settings);
    // Block the ordinary art queue until the photo arrives.
    let limit = desk.jobs.limit.clone();
    let slots = limit.acquire_many(limit.available_permits() as u32).await.unwrap();
    let mut app = Demo(desk, glow(&mut host.ctx));
    let start = Instant::now();
    let mut profile_at = None;
    loop {
        host.step(&mut app, 0.04, &[]);
        if let Some(Page::Profile(p)) = app.0.pages.get(&Route::Profile).map(AsRef::as_ref) {
            let ready = profile_at.get_or_insert_with(Instant::now);
            assert!(p.avatar.pick(80).is_some(), "test account needs a photo");
            if app.0.art.color(&p.avatar).is_some() {
                eprintln!("profile photo ready {} ms after profile, cover slots occupied", ready.elapsed().as_millis());
                break;
            }
        }
        assert!(start.elapsed().as_secs() < 25, "missing profile photo");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    drop(slots);
    host.settle(&mut app, 0.6);
    let open = |host: &mut Headless, app: &mut Demo| {
        app.0.popup(&mut host.ctx, menus::Menu::Logout);
        host.settle(app, 0.35);
        assert!(matches!(app.0.v.menu, Some(menus::Menu::Logout)));
    };
    let click = |host: &mut Headless, app: &mut Demo, pos| {
        host.step(app, 0.03, &[E::PointerMoved(pos)]);
        host.step(app, 0.03, &[E::PointerDown]);
        host.step(app, 0.03, &[E::PointerUp]);
    };
    let finish_cancel = |host: &mut Headless, app: &mut Demo| {
        assert!(app.0.v.menu_exit.is_some());
        host.step(app, 0.06, &[E::Key(Key::F11)]);
        assert!(app.0.v.menu.is_some() && !app.0.v.fullscreen);
        host.settle(app, 0.2);
        assert!(app.0.v.menu.is_none() && !app.0.v.logout);
    };
    let dj = app.0.dj.anchor.center();
    open(&mut host, &mut app);
    if let Some(dir) = std::env::var_os("RUSTIFY_SETUP_SHOTS") {
        let frame = image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap();
        image::imageops::crop_imm(&frame, 230, 180, 640, 400)
            .to_image().save(PathBuf::from(&dir).join("sign-out.png")).unwrap();
        image::imageops::crop_imm(&frame, dj.x as u32 - 60, dj.y as u32 - 48, 120, 96)
            .to_image().save(PathBuf::from(dir).join("sign-out-dj.png")).unwrap();
    }
    host.step(&mut app, 0.03, &[E::Key(Key::F11)]);
    assert!(!app.0.v.fullscreen);
    click(&mut host, &mut app, vec2(430., 425.));
    assert!(app.0.v.menu_exit.is_some());
    host.step(&mut app, 0.085, &[]);
    assert!(app.0.v.menu.is_some());
    if let Some(dir) = std::env::var_os("RUSTIFY_SETUP_SHOTS") {
        let frame = image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap();
        image::imageops::crop_imm(&frame, 230, 180, 640, 400)
            .to_image().save(PathBuf::from(dir).join("sign-out-closing.png")).unwrap();
    }
    host.settle(&mut app, 0.2);
    assert!(app.0.v.menu.is_none() && !app.0.v.logout);
    open(&mut host, &mut app);
    click(&mut host, &mut app, dj);
    finish_cancel(&mut host, &mut app);
    assert!(!app.0.dj.open);
    open(&mut host, &mut app);
    host.step(&mut app, 0.03, &[E::Key(Key::Escape)]);
    finish_cancel(&mut host, &mut app);
    app.0.popup(&mut host.ctx, menus::Menu::Clear);
    host.settle(&mut app, 0.35);
    click(&mut host, &mut app, vec2(560., 441.));
    finish_cancel(&mut host, &mut app);
    open(&mut host, &mut app);
    click(&mut host, &mut app, vec2(660., 425.));
    assert!(!app.0.v.logout);
    host.settle(&mut app, 0.22);
    assert!(app.0.v.menu.is_none() && app.0.v.logout);
    app.0.v.logout = false;
    app.0.extra.reduce = true;
    open(&mut host, &mut app);
    click(&mut host, &mut app, vec2(430., 425.));
    assert!(app.0.v.menu.is_none() && !app.0.v.logout);
    app.0.v.expanded = true;
    host.settle(&mut app, 0.35);
    click(&mut host, &mut app, dj);
    assert!(app.0.dj.open);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in session with liked songs, cached audio and a GPU"]
async fn live_memory_navigation() {
    async fn settle(host: &mut Headless, app: &mut Demo) {
        let start = Instant::now();
        loop {
            host.step(app, 0.05, &[]);
            tokio::time::sleep(Duration::from_millis(40)).await;
            if start.elapsed().as_millis() > 900
                && app.0.loading.is_empty()
                && app.0.art.idle()
                && !app.0.movie.busy()
                && !app.0.audio.audio_loading
            {
                break;
            }
            assert!(start.elapsed().as_secs() < 30, "page load timed out");
        }
    }
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.v.restore = None;
    desk.extra.canvas = true;
    desk.player.set_auto_advance(false);
    desk.player.set_volume(0.);
    let mut app = Demo(desk, glow(&mut host.ctx));
    settle(&mut host, &mut app).await;
    eprintln!("home ready");
    let liked = Route::item(LIKED);
    let tracks = app.0.pages[&liked].playback().unwrap().2;
    let album = tracks
        .iter()
        .find_map(|t| t.album.as_ref())
        .unwrap()
        .uri
        .clone();
    let artist = tracks
        .iter()
        .find_map(|t| t.artists.first())
        .unwrap()
        .uri
        .clone();
    let cache = AudioCache::default_dir();
    let mut songs = tracks
        .iter()
        .filter(|t| cache.open(&t.uri).is_some())
        .take(3)
        .cloned()
        .collect::<Vec<_>>();
    if songs.is_empty() {
        for entry in std::fs::read_dir(cache.dir()).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "ogg") {
                let id = path.file_stem().unwrap().to_string_lossy();
                if id.len() == 22 {
                    songs.push(Track {
                        uri: format!("spotify:track:{id}"),
                        playable: true,
                        ..Default::default()
                    });
                }
                if songs.len() == 3 {
                    break;
                }
            }
        }
    }
    assert!(!songs.is_empty());
    for (i, song) in songs.into_iter().enumerate() {
        eprintln!("cached track {i}");
        app.0.player.play_track(song);
        settle(&mut host, &mut app).await;
        assert!(app.0.audio.is_playing() && app.0.audio.position_ms > 200);
        assert!(app.0.movie.reel.is_none());
    }
    for (label, route) in [
        ("liked", liked),
        ("album", Route::item(&album)),
        ("artist", Route::item(&artist)),
        ("home", Route::home()),
    ] {
        eprintln!("page {label}");
        app.0.go(route);
        settle(&mut host, &mut app).await;
        assert!(app.0.pages.contains_key(&app.0.route));
        for _ in 0..8 {
            host.step(
                &mut app,
                0.04,
                &[
                    E::PointerMoved(vec2(575., 410.)),
                    E::Scroll(vec2(0., -210.)),
                ],
            );
        }
        settle(&mut host, &mut app).await;
    }
    app.0.v.pane = Pane::Details;
    settle(&mut host, &mut app).await;
    eprintln!("details video={}", app.0.movie.picture.is_some());
    if app.0.movie.picture.is_none() {
        // Tracks without a video still exercise texture upload and cleanup.
        app.0.movie.available = Some(true);
        app.0.movie.picture = Some(native::Picture { w: 64, h: 64, data: Arc::new(vec![128; 64 * 96]), full: false });
        host.step(&mut app, 0.05, &[]);
    }
    let frame = Arc::downgrade(&app.0.movie.picture.as_ref().unwrap().data);
    app.0.v.pane = Pane::None;
    settle(&mut host, &mut app).await;
    settle(&mut host, &mut app).await;
    assert!(frame.upgrade().is_none());
    assert!(app.0.movie.reel.is_none() && !app.0.movie.busy());
    app.0.player.stop();
    settle(&mut host, &mut app).await;
    eprintln!("idle");
    tokio::time::sleep(Duration::from_secs(2)).await;
}

#[test]
#[ignore = "requires an audio output, GPU and synthetic cache fixtures"]
fn memory_playback() {
    let cache = AudioCache::new(std::env::var("RUSTIFY_RAM_DIR").unwrap(), 512 << 20);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let session = rt.block_on(AuthSession::from_default()).ok().unwrap();
    let player = Player::spawn_with(session, cache.clone());
    player.set_auto_advance(false);
    player.set_volume(0.);
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    wait(400);
    for (name, duration_ms) in [
        ("normal", 240000),
        ("vorbis", 240000),
        ("large", 420000),
        ("normal", 240000),
    ] {
        assert!(cache.dir().join(format!("{name}.ogg")).is_file());
        eprintln!("start {name}");
        player.play_track(Track {
            uri: format!("spotify:track:{name}"),
            duration_ms,
            playable: true,
            ..Default::default()
        });
        let until = Instant::now() + Duration::from_secs(30);
        while player.snapshot().position_ms < 220 {
            assert!(player.snapshot().error.is_none() && Instant::now() < until);
            wait(25);
        }
        eprintln!("playing {name}");
        wait(700);
        player.seek_ms(115000);
        wait(750);
        assert!((115150..117000).contains(&player.snapshot().position_ms));
        player.toggle_pause();
        wait(400);
        assert!(player.snapshot().paused);
        player.toggle_pause();
        wait(200);
        player.stop();
        wait(500);
        eprintln!("stopped {name}");
    }
    struct Gallery(Art, usize);
    impl App for Gallery {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            for _ in 0..4 {
                self.0.insert(
                    ctx,
                    self.1.to_string(),
                    Some((
                        600,
                        600,
                        vec![160; 600 * 600 * 4],
                        0,
                        vec![160; 80 * 80 * 4],
                    )),
                );
                self.1 += 1;
            }
        }
    }
    let mut host = rust_glass::headless::Headless::new(1100, 760, 1.).unwrap();
    let mut app = Gallery(Art::default(), 0);
    eprintln!("gallery");
    for _ in 0..50 {
        host.step(&mut app, 0.04, &[]);
    }
    wait(600);
    eprintln!("end");
    drop(host);
    player.set_repeat(RepeatMode::Track);
    player.set_auto_advance(true);
    for (name, duration_ms) in [("vorbis", 240000), ("normal", 240000), ("large", 420000)] {
        eprintln!("repeat {name}");
        let serial = player.snapshot().finished_serial;
        player.play_track(Track {
            uri: format!("spotify:track:{name}"),
            duration_ms,
            playable: true,
            ..Default::default()
        });
        player.seek_ms(duration_ms - 350);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let state = player.snapshot();
            if state.finished_serial > serial && (150..2000).contains(&state.position_ms) {
                assert_eq!(state.finished_serial, serial + 1);
                break;
            }
            assert!(
                state.error.is_none() && Instant::now() < until,
                "repeat failed: {name}, pos={}, loops={}",
                state.position_ms,
                state.finished_serial - serial
            );
            wait(25);
        }
        player.stop();
        wait(350);
    }
    player.set_auto_advance(false);
    let mp3 = std::fs::read(cache.dir().join("local.mp3")).unwrap();
    player.play_track(Track {
        narration: Some(rustify_core::dj::Clip::from_mp3(mp3, "Test".into())),
        duration_ms: 5000,
        playable: true,
        ..Default::default()
    });
    wait(700);
    let state = player.snapshot();
    assert!(state.is_playing() && state.position_ms > 200 && state.dj_level > 0.);
    player.stop();
}

/// Asked one thing after another, it never brings back what's been heard. With `OWN_DJ`, the
/// app's own is the one asked.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in Premium account, audio output and a GPU; sends a DJ request"]
async fn live_dj_doesnt_repeat() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.v.restore = None;
    desk.player.set_volume(0.);
    // The account's own answer decides which DJ it is.
    let api = desk.jobs.api.clone();
    let allowed = rustify_core::dj::available(&api).await.expect("answer");
    let own = std::env::var_os("OWN_DJ").is_some();
    desk.dj_access = Some(allowed && !own);
    desk.extra.skip_dj_speech = true;
    let mut app = Demo(desk, glow(&mut host.ctx));
    host.step(&mut app, 0.03, &[E::Focus(true)]);
    eprintln!("Spotify's DJ: {allowed}");
    let name = |t: &Track| rustify_core::same::key(t);
    let mut heard: Vec<String> = Vec::new();
    for said in ["Canciones de Coldplay", "Más de este artista", "Con más energía", "Más de este artista", "Más como esta", "Con más energía"] {
        let revision = app.0.audio.context_revision;
        let start = Instant::now();
        app.0.dj_ask(&mut host.ctx, said.into());
        let ready = |a: &Desk| a.audio.context_revision != revision && a.audio.is_playing() && a.audio.position_ms > 300 && a.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_none());
        while !ready(&app.0) && start.elapsed().as_secs() < 45 {
            host.step(&mut app, 0.05, &[]);
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert!(ready(&app.0), "{said}: nothing plays");
        host.settle(&mut app, 0.3);
        let set: Vec<Track> = app.0.audio.now_playing.iter().chain(app.0.audio.upcoming.iter().map(|u| &u.track)).filter(|t| t.narration.is_none()).cloned().collect();
        eprintln!("{said} ({:.1?}, {}): {}", start.elapsed(), set.len(), set.iter().take(6).map(|t| format!("{} · {}", t.title, t.artist_names)).collect::<Vec<_>>().join(" | "));
        assert!(set.len() > 3 && set.iter().all(|t| !heard.contains(&name(t))), "{said}: again");
        heard.push(name(&set[0]));
        // And one more, passed by.
        app.0.skip(1);
        for _ in 0..40 {
            host.step(&mut app, 0.05, &[]);
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let now = app.0.audio.now_playing.clone().expect("song");
        assert!(!heard.contains(&name(&now)));
        heard.push(name(&now));
    }
    app.0.player.stop();
}
/// With its voice skipped, the DJ goes straight to the music and what it says is read. Without,
/// what came with no voice gets it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in Premium account, audio output and a GPU; sends a DJ request"]
async fn live_dj_voice_switch() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.v.restore = None;
    desk.player.set_volume(0.);
    desk.extra.skip_dj_speech = false;
    let mut app = Demo(desk, glow(&mut host.ctx));
    fn click(h: &mut Headless, app: &mut Demo, at: Vec2) {
        h.step(app, 0.04, &[E::PointerMoved(at)]);
        h.step(app, 0.04, &[E::PointerDown]);
        h.step(app, 0.04, &[E::PointerUp]);
    }
    // Voices heard and songs, in order, for that long.
    async fn follow(h: &mut Headless, app: &mut Demo, secs: u64, until: impl Fn(&Demo) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed().as_secs() < secs {
            h.step(app, 0.05, &[]);
            if until(app) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        false
    }
    let voice = |a: &Demo| a.0.audio.is_playing() && a.0.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_some());
    let music = |a: &Demo| a.0.audio.is_playing() && a.0.audio.position_ms > 200 && a.0.audio.context_uri == rustify_core::dj::URI && a.0.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_none());
    host.step(&mut app, 0.03, &[E::Focus(true)]);
    app.0.open_dj();
    host.settle(&mut app, 0.6);
    let p = app.0.dj.place;
    let switch = vec2(p.right() - 97., p.top() + 31.);
    let shot = |h: &Headless, name: &str| {
        if let (Ok(dir), Some(f)) = (std::env::var("RUSTIFY_DJ_PREVIEW_DIR"), image::RgbaImage::from_raw(1100, 760, h.pixels())) {
            let _ = f.save(std::path::Path::new(&dir).join(name));
        }
    };
    shot(&host, "off.png");
    // On while it speaks: the music comes at once.
    app.0.dj_ask(&mut host.ctx, "Chill jazz".into());
    assert!(follow(&mut host, &mut app, 30, voice).await, "it speaks");
    click(&mut host, &mut app, switch);
    assert!(app.0.extra.skip_dj_speech);
    let from = Instant::now();
    assert!(follow(&mut host, &mut app, 12, music).await, "music after the switch");
    eprintln!("music {:.1?} after the switch", from.elapsed());
    // On from the start: never a voice, always its words.
    app.0.dj_ask(&mut host.ctx, "Late night synthwave".into());
    let from = Instant::now();
    let spoke = std::cell::Cell::new(false);
    let revision = app.0.audio.context_revision;
    assert!(follow(&mut host, &mut app, 30, |a| { spoke.set(spoke.get() || a.0.audio.context_revision != revision && voice(a)); a.0.audio.context_revision != revision && music(a) }).await);
    host.settle(&mut app, 0.6);
    shot(&host, "on.png");
    eprintln!("music in {:.1?}; it says {:?}", from.elapsed(), app.0.audio.dj_says);
    assert!(!spoke.get() && app.0.audio.dj_says.is_some());
    // Off again: the next thing it says is heard.
    click(&mut host, &mut app, switch);
    assert!(!app.0.extra.skip_dj_speech);
    let ready = |a: &Demo| a.0.audio.upcoming.iter().any(|u| u.track.narration.as_ref().is_some_and(|c| !c.silent()));
    let left = app.0.audio.upcoming.iter().filter(|u| u.track.narration.is_some()).count();
    if follow(&mut host, &mut app, 15, ready).await {
        let i = app.0.audio.upcoming.iter().position(|u| u.track.narration.as_ref().is_some_and(|c| !c.silent())).unwrap();
        app.0.player.play_upcoming(i);
        assert!(follow(&mut host, &mut app, 10, voice).await, "it speaks again");
        eprintln!("it speaks again");
    } else {
        eprintln!("nothing to say among the next ones ({left})");
    }
    app.0.player.stop();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in Premium account, audio output and a GPU; sends a DJ request"]
async fn live_ui_dj() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.v.restore = None;
    desk.player.set_volume(0.);
    desk.extra.skip_dj_speech = false;
    desk.player.send(PlayerCommand::SkipDjSpeech(false));
    let mut app = Demo(desk, glow(&mut host.ctx));
    fn preview(h: &Headless, name: &str) {
        let Ok(dir) = std::env::var("RUSTIFY_DJ_PREVIEW_DIR") else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        if let Some(frame) = image::RgbaImage::from_raw(1100, 760, h.pixels()) {
            let _ = frame.save(std::path::Path::new(&dir).join(name));
        }
    }
    fn click(h: &mut Headless, app: &mut Demo, x: f32, y: f32) {
        h.step(app, 0.04, &[E::PointerMoved(vec2(x, y))]);
        h.step(app, 0.04, &[E::PointerDown]);
        h.step(app, 0.04, &[E::PointerUp]);
    }
    fn advance(h: &mut Headless, app: &mut Demo, secs: f64) {
        for _ in 0..(secs * 60.).round() as usize {
            h.step(app, 1.0 / 60., &[]);
        }
    }
    async fn playing(h: &mut Headless, app: &mut Demo, voice: bool) {
        let start = Instant::now();
        loop {
            h.step(app, 0.06, &[]);
            let a = &app.0.audio;
            assert!(a.error.is_none(), "audio output failed: {:?}", a.error);
            if a.is_playing()
                && a.position_ms > 200
                && a.context_uri == rustify_core::dj::URI
                && a.now_playing
                    .as_ref()
                    .is_some_and(|t| t.narration.is_some() == voice)
            {
                return;
            }
            assert!(
                start.elapsed().as_secs() < 45,
                "DJ playback timed out (voice={voice})"
            );
            tokio::time::sleep(Duration::from_millis(70)).await;
        }
    }
    host.step(&mut app, 0.03, &[E::Focus(true)]);
    // Rapid toggles while the liquid is still moving must not drop a click.
    for i in 0..4 {
        click(&mut host, &mut app, 773., 699.);
        host.step(&mut app, 0.05, &[]);
        assert_eq!(app.0.dj.open, i % 2 == 0, "rapid DJ click {i}");
    }
    host.settle(&mut app, 0.5);
    assert!(!app.0.dj.open);
    click(&mut host, &mut app, 773., 699.);
    advance(&mut host, &mut app, 0.12);
    preview(&host, "opening.png");
    advance(&mut host, &mut app, 0.14);
    preview(&host, "opening2.png");
    advance(&mut host, &mut app, 0.16);
    preview(&host, "opening3.png");
    host.settle(&mut app, 0.55);
    assert!(app.0.dj.open && !app.0.audio.playing);
    preview(&host, "idle.png");
    click(&mut host, &mut app, 1092., 740.);
    assert!(!app.0.dj.open, "outside click should close DJ");
    click(&mut host, &mut app, 773., 699.);
    host.settle(&mut app, 0.55);
    assert!(app.0.dj.open);
    click(&mut host, &mut app, 616., 521.);
    advance(&mut host, &mut app, 0.27);
    assert!(app.0.dj.waiting());
    preview(&host, "thinking.png");
    advance(&mut host, &mut app, 0.35);
    preview(&host, "thinking2.png");
    playing(&mut host, &mut app, true).await;
    host.settle(&mut app, 0.4);
    preview(&host, "speech.png");
    click(&mut host, &mut app, 616., 521.);
    playing(&mut host, &mut app, false).await;
    click(&mut host, &mut app, 953., 264.);
    assert!(!app.0.dj.open);
    advance(&mut host, &mut app, 0.12);
    preview(&host, "closing.png");
    host.settle(&mut app, 0.55);
    click(&mut host, &mut app, 773., 699.);
    host.settle(&mut app, 0.55);
    click(&mut host, &mut app, 689., 598.);
    assert!(app.0.dj.editing);
    host.step(&mut app, 0.04, &[E::Text("Late night synthwave".into())]);
    host.settle(&mut app, 0.2);
    click(&mut host, &mut app, 960., 598.);
    assert!(app.0.dj.waiting());
    advance(&mut host, &mut app, 0.27);
    preview(&host, "sending.png");
    playing(&mut host, &mut app, true).await;
    host.settle(&mut app, 0.4);
    preview(&host, "reply.png");
    click(&mut host, &mut app, 905., 265.);
    assert!(app.0.extra.skip_dj_speech);
    playing(&mut host, &mut app, false).await;
    assert!(app
        .0
        .audio
        .upcoming
        .iter()
        .all(|u| u.track.narration.is_none()));
    host.step(&mut app, 0.04, &[E::Key(Key::Escape)]);
    assert!(!app.0.dj.open && app.0.audio.is_playing());
    host.settle(&mut app, 0.5);
    click(&mut host, &mut app, 60., 699.);
    host.settle(&mut app, 0.6);
    click(&mut host, &mut app, 773., 699.);
    host.settle(&mut app, 0.55);
    assert!(app.0.dj.open);
    click(&mut host, &mut app, 689., 598.);
    assert!(app.0.dj.editing);
    preview(&host, "over-player.png");
    click(&mut host, &mut app, 960., 598.);
    assert!(!app.0.dj.waiting(), "an empty request must not be sent");
    click(&mut host, &mut app, 689., 598.);
    host.step(&mut app, 0.04, &[E::Text("Chill jazz for cooking".into())]);
    host.step(&mut app, 0.04, &[E::Key(Key::Enter)]);
    assert!(app.0.dj.waiting(), "Enter should submit the request");
    host.step(&mut app, 0.04, &[E::Key(Key::Escape)]);
    assert!(!app.0.dj.open);
    app.0.player.stop()
}

// Run explicitly on a signed-in development machine. Never print server payloads.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the current Spotify session"]
async fn live_catalog() {
    let s = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&s);
    let pf = Pathfinder::new(api.clone());
    let (songs, spoken) = load_search_with_shows(&pf, "Lex Fridman")
        .await
        .ok()
        .expect("search");
    assert!(!spoken.is_empty() || songs.top.is_some());
    let (plan, country) = actions::account_summary(&api).await.ok().expect("summary");
    assert!(!plan.is_empty() && !country.is_empty());
    let show = podcast::load_show(&pf, "spotify:show:6SL7O7EJ83lk4ONyCCyWY7", 0, 10)
        .await
        .ok()
        .expect("book");
    assert!(show.show.is_audiobook && !show.episodes.is_empty());
    let ep = podcast::load_episode(&pf, "spotify:episode:7Cc2IgwpnRm2OS32OWIPqX")
        .await
        .ok()
        .expect("episode");
    assert!(!ep.show_uri.is_empty());
    let info = canvas::load_canvas(&pf, "spotify:track:3zOYmiNOuyDL0ClxJcEJ0T")
        .await
        .ok()
        .flatten()
        .expect("canvas");
    let bytes = canvas::download_canvas(&api, &info)
        .await
        .ok()
        .expect("clip");
    let mut frames = vec![];
    native::decode_video(&bytes, |_, p| {
        frames.push(p.data);
        frames.len() < 20
    })
    .expect("decoder");
    println!("{} frames", frames.len());
    assert!(frames.len() > 5 && frames[0] != frames[5]);
}

/// What the account of this computer has now, which is what the app goes by.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the current Spotify session"]
async fn live_plan() {
    let s = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&s);
    let (plan, market) = actions::account_summary(&api).await.ok().expect("summary");
    println!("{plan} in {market}, dj {:?}", rustify_core::dj::available(&api).await);
    // What the session's permit says is what the account pays for now.
    let state = api.get_json("https://spclient.wg.spotify.com/melody/v1/product_state?market=from_token").await.ok().expect("state");
    let paid = state["product"].as_str().unwrap_or_default().contains("premium");
    assert_eq!(copies::premium(&plan), paid);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in session and a GPU to scroll through search results"]
async fn live_search_scroll() {
    let mut host = Headless::new(1400, 900, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.v.restore = None;
    desk.news = None;
    let route = Route::Search("hello world".into());
    desk.go(route.clone());
    desk.v.search_filter = 3;
    let mut app = Demo(desk, glow(&mut host.ctx));
    let save = |h: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("RUSTIFY_SETUP_SHOTS") {
            image::RgbaImage::from_raw(1400, 900, h.pixels())
                .unwrap().save(PathBuf::from(dir).join(name)).unwrap();
        }
    };
    let cards = |app: &Demo| match app.0.pages.get(&route).map(AsRef::as_ref) {
        Some(Page::Search(s, _)) => s.playlists.iter().map(|c| c.uri.clone()).collect(),
        _ => Vec::new(),
    };
    let more = |app: &Demo| {
        matches!(app.0.pages.get(&route).map(AsRef::as_ref),
            Some(Page::Search(s, _)) if s.next.contains_key(&SearchGroup::Playlists))
    };
    let offset = |app: &Demo| {
        let key = (route.clone(), app.0.v.search_filter);
        app.0.v.search_scroll.get(&key).map_or(0., |p| p.y)
    };
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(800., 600.))]);
    let start = Instant::now();
    while cards(&app).len() <= 30 {
        host.step(&mut app, 0.03, &[]);
        assert!(start.elapsed().as_secs() < 30, "no second page");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    host.settle(&mut app, 1.);
    save(&host, "search-top.png");

    // Frame cost near the start and far down the list.
    let mut cost = Vec::new();
    let mut frames = Vec::new();
    while cards(&app).len() < 400 && more(&app) {
        host.step(&mut app, 1. / 60., &[E::Scroll(vec2(0., -60.))]);
        frames.push(host.info.last.ui_ms);
        if frames.len() == 60 {
            frames.sort_by(f32::total_cmp);
            cost.push((cards(&app).len(), frames[30], frames[57]));
            frames.clear();
        }
        assert!(start.elapsed().as_secs() < 60, "stuck at {} results", cards(&app).len());
        tokio::time::sleep(Duration::from_millis(4)).await;
    }
    for (n, mid, high) in &cost {
        println!("{n} results: ui {mid:.2} ms median, {high:.2} ms p95");
    }
    host.settle(&mut app, 1.5);
    save(&host, "search-deep.png");
    let (all, y) = (cards(&app), offset(&app));
    assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len(), "duplicates");
    assert!(y > 2000., "{y}");

    // Folding the sidebar fits more cards in a row. The same ones stay in view.
    let item = |app: &Demo| app.0.v.search_scroll[&(route.clone(), 3)].item;
    let first = item(&app);
    app.0.extra.compact = true;
    host.settle(&mut app, 1.);
    save(&host, "search-folded.png");
    assert!(offset(&app) < y - 500. && item(&app) == first);
    app.0.extra.compact = false;
    host.settle(&mut app, 1.);
    assert!((offset(&app) - y).abs() < 1. && item(&app) == first);
    // Another filter starts at its own top, and this one stays where it was.
    app.0.v.search_filter = 2;
    host.settle(&mut app, 0.5);
    save(&host, "search-albums.png");
    assert_eq!(offset(&app), 0.);
    app.0.v.search_filter = 3;
    host.settle(&mut app, 0.5);
    assert!((offset(&app) - y).abs() < 1., "{} {y}", offset(&app));

    // Opening a result and going back keeps the results and the position, even
    // after the scroll area itself is forgotten.
    app.0.go(Route::item(&all[0]));
    host.settle(&mut app, 1.);
    host.ctx.set_retention(Duration::ZERO);
    for _ in 0..1900 {
        host.step(&mut app, 1., &[]);
    }
    app.0.history_back();
    host.settle(&mut app, 1.);
    save(&host, "search-back.png");
    assert!(app.0.route == route);
    assert!(cards(&app).starts_with(&all));
    assert!((offset(&app) - y).abs() < 1., "{} {y}", offset(&app));
}

#[tokio::test(flavor="multi_thread")]
#[ignore="Isolated Mix GPU fixture, requires RUSTIFY_MIX_FIXTURE and synthetic credentials"]
async fn mix_preview(){
    let dir=PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").unwrap(),"mix-fixture");
    struct Preview(Desk,ImageId);
    impl App for Preview{
        fn update(&mut self,ctx:&mut Context,_:&FrameInfo){
            self.0.shell(ctx,self.1);
        }
    }
    for (w,h) in [(1120,740),(760,540)] {
        let mut host=Headless::new(w,h,1.).unwrap();
        host.ctx.theme.dark=true;
        host.ctx.theme.accent=accent_color();
        let mut desk=Desk::new(AuthSession::from_default().await.ok().unwrap());
        desk.route=Route::library();
        desk.pages.insert(Route::library(),Arc::new(Page::Library(Default::default())));
        desk.extra.youtube_links=vec![
            ("Horizonte · Luna".into(),"https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8".into()),
            ("Concierto de verano · Directo".into(),"https://music.youtube.com/watch?v=abcdefghijk".into()),
        ];
        desk.v.show_mix=true;
        assert!(mix::root().starts_with(&dir));
        desk.mix_songs(&mut host.ctx,vec![
            ("https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8".into(),Track{uri:"spotify:track:4PTG3Z6ehGkBFwjybzWkR8".into(),title:"Horizonte".into(),artist_names:"Luna".into(),duration_ms:200000,..Default::default()}),
            ("https://music.youtube.com/watch?v=abcdefghijk".into(),Track{uri:"youtube:track:abcdefghijk".into(),title:"Concierto de verano".into(),artist_names:"Directo".into(),duration_ms:205000,..Default::default()}),
        ]);
        desk.extra.reduce=true;
        desk.news=None;
        if std::env::var_os("MIX_LIVE_SEARCH").is_some(){
            desk.v.query=if w==1120{"Mikgazer vol.1: 02 - Parachute"}else{"The Weeknd Blinding Lights"}.into();
            desk.route=Route::Search(desk.v.query.clone());
            let mut results=SearchData::default();
            if w==760{results.tracks.push(Track{title:"Blinding Lights".into(),artist_names:"The Weeknd".into(),duration_ms:200040,uri:"spotify:track:4PTG3Z6ehGkBFwjybzWkR8".into(),..Default::default()});}
            desk.pages.insert(desk.route.clone(),Arc::new(Page::Search(results,vec![])));
            for _ in 0..240{
                desk.poll_global_search(&mut host.ctx);
                if desk.results_ready(){break;}
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(desk.results_ready());
        }
        let mut app=Preview(desk,glow(&mut host.ctx));
        host.step(&mut app,0.02,&[E::Focus(true)]);
        host.settle(&mut app,0.3);
        image::RgbaImage::from_raw(w,h,host.pixels()).unwrap().save(dir.join(format!("mix-{w}.png"))).unwrap();
        let item=|uri:&str,name:&str|LibraryItem{uri:uri.into(),name:name.into(),kind:LibraryKind::Playlist,subtitle:"You".into(),count:Some(12),..Default::default()};
        let lib=|items|Arc::new(Page::Library(LibraryV3{items,..Default::default()}));
        app.0.pages.insert(Route::Mixes,lib(vec![item("rustify:list:a1","Viaje al sur"),item("rustify:list:a2","Para correr por la mañana con Spotify y YouTube Music")]));
        app.0.pages.insert(Route::library(),lib(vec![item("spotify:playlist:x","Rock en español"),item("youtube:playlist:y","Directos")]));
        app.0.go(Route::Mixes);
        host.settle(&mut app,0.5);
        image::RgbaImage::from_raw(w,h,host.pixels()).unwrap().save(dir.join(format!("mixes-{w}.png"))).unwrap();
        app.0.v.ask_accounts=true;
        host.settle(&mut app,0.5);
        image::RgbaImage::from_raw(w,h,host.pixels()).unwrap().save(dir.join(format!("accounts-{w}.png"))).unwrap();
        // Left for later: it isn't asked again.
        host.step(&mut app,0.03,&[E::Key(Key::Escape)]);
        assert!(!app.0.asks_accounts()&&app.0.extra.accounts_asked);
    }
}

/// Plays YouTube Music's songs in the app itself, without an account and at no volume.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the network, a sound output and an empty profile"]
async fn youtube_end_to_end() {
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert!(mix::root().starts_with(&dir));
    let mut host = Headless::new(1340, 844, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.accent = accent_color();
    let mut desk = Desk::new(AuthSession::from_default().await.ok().unwrap());
    desk.player.set_volume(0.);
    desk.news = None;
    desk.extra.reduce = true;
    let query = "Daft Punk Get Lucky";
    desk.v.query = query.into();
    desk.route = Route::Search(query.into());
    let page = Arc::new(Page::Search(SearchData::default(), vec![]));
    desk.pages.insert(desk.route.clone(), page);
    let glow = glow(&mut host.ctx);
    let mut app = Demo(desk, glow);
    let save = |h: &Headless, name: &str| {
        let (w, h2) = (1340, 844);
        let shot = image::RgbaImage::from_raw(w, h2, h.pixels()).unwrap();
        shot.save(dir.join(name)).unwrap();
    };
    // Frames until `done`, or a panic naming what never happened.
    async fn until(host: &mut Headless, app: &mut Demo, what: &str, done: impl Fn(&Desk) -> bool) {
        let start = Instant::now();
        while !done(&app.0) {
            assert!(start.elapsed() < Duration::from_secs(25), "{what}: {:?}", app.0.player.snapshot().error);
            host.step(app, 0.03, &[]);
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        eprintln!("{what}: {:?}", start.elapsed());
    }
    until(&mut host, &mut app, "search", |d| d.results_ready()).await;
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        host.step(&mut app, 0.03, &[]);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    save(&host, "search.png");
    let api = rustify_youtube::engine().api();
    let found = rustify_youtube::engine()
        .run(async move { rustify_youtube::ytm::search_songs(api, "Daft Punk", false).await })
        .await
        .unwrap();
    let songs = rustify_youtube::convert::tracks(&found[..3]);
    app.0.start("Prueba", "rustify:mix", &songs, 0);
    let on = |i: usize| {
        let uri = songs[i].uri.clone();
        move |d: &Desk| {
            let s = d.player.snapshot();
            s.now_playing.as_ref().is_some_and(|t| t.uri == uri) && s.is_playing() && s.position_ms > 300
        }
    };
    until(&mut host, &mut app, "first song", on(0)).await;
    eprintln!("format: {}", app.0.player.snapshot().format_label);
    app.0.player.next();
    until(&mut host, &mut app, "next song", on(1)).await;
    app.0.player.toggle_pause();
    until(&mut host, &mut app, "pause", |d| d.player.snapshot().paused).await;
    app.0.player.toggle_pause();
    until(&mut host, &mut app, "resume", on(1)).await;
    // The end of a song leads into the next one by itself.
    let near = songs[1].duration_ms.saturating_sub(4000);
    app.0.player.seek_ms(near);
    until(&mut host, &mut app, "seek", move |d| d.player.snapshot().position_ms >= near).await;
    until(&mut host, &mut app, "following song", on(2)).await;
    save(&host, "playing.png");
    // Magic shuffle: suggestions among the songs of a list, which then play.
    let api = rustify_youtube::engine().api();
    let list = rustify_youtube::engine()
        .run(async move { rustify_youtube::ytm::search_songs(api, "Queen", false).await })
        .await
        .unwrap();
    let list = rustify_youtube::convert::tracks(&list);
    app.0.set_magic(true);
    app.0.start("Queen", "rustify:mix", &list, 0);
    app.0.v.pane = Pane::Queue;
    until(&mut host, &mut app, "suggestions", |d| d.audio.magic && !d.audio.suggested.is_empty()).await;
    let s = app.0.player.snapshot();
    let at = s.upcoming.iter().position(|u| s.suggested.contains(&u.track.uri)).unwrap();
    assert_eq!(at, 2);
    for u in s.upcoming.iter().filter(|u| s.suggested.contains(&u.track.uri)) {
        eprintln!("  suggested: {} · {}", u.track.title, u.track.artist_names);
    }
    let wanted = s.upcoming[at].track.uri.clone();
    app.0.player.play_upcoming(at);
    until(&mut host, &mut app, "suggestion plays", move |d| {
        d.audio.is_playing() && d.audio.position_ms > 300 && d.audio.now_playing.as_ref().is_some_and(|t| t.uri == wanted)
    })
    .await;
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        host.step(&mut app, 0.03, &[]);
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    save(&host, "magic.png");
    app.0.v.pane = Pane::None;
    let artist = songs[0].artists.iter().find(|a| youtube::is_artist(&a.uri)).unwrap();
    for (name, route) in [
        ("artist", Route::item(&artist.uri)),
        ("album", Route::item(&songs[0].album.as_ref().unwrap().uri)),
        ("lyrics", Route::Lyrics(list[0].uri.clone())),
        ("settings", Route::Settings),
    ] {
        app.0.go(route.clone());
        if name != "settings" {
            until(&mut host, &mut app, name, |d| d.pages.contains_key(&route)).await;
        }
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            host.step(&mut app, 0.03, &[]);
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        save(&host, &format!("{name}.png"));
    }
    // A mixed list that starts with an album's songs, then one of the other service.
    app.0.reload(Route::Mixes);
    app.0.v.create_add_from = Some(songs[0].album.as_ref().unwrap().uri.clone());
    app.0.change(&mut host.ctx, changes::Change::CreateMixed("Viaje al sur".into()));
    until(&mut host, &mut app, "mixed list", |d| {
        matches!(d.pages.get(&d.route).map(AsRef::as_ref), Some(Page::List(l)) if lists::is_mixed(&l.uri) && !l.tracks.is_empty())
    })
    .await;
    until(&mut host, &mut app, "saved", |d| d.pending.is_none() && d.mixed_lists().len() == 1).await;
    let uri = app.0.route.uri().to_owned();
    let other = Track {
        uri: "spotify:track:4PTG3Z6ehGkBFwjybzWkR8".into(),
        title: "Never Gonna Give You Up".into(),
        artist_names: "Rick Astley".into(),
        duration_ms: 213000,
        playable: true,
        ..Default::default()
    };
    app.0.change(&mut host.ctx, changes::Change::Add(uri.clone(), other));
    until(&mut host, &mut app, "other service", |d| d.pending.is_none()).await;
    let saved = lists::page(&uri).unwrap();
    assert!(youtube::is_youtube(&saved.tracks[0].uri));
    assert!(saved.tracks.last().unwrap().uri.starts_with("spotify:"));
    let route = Route::item(&uri);
    app.0.play_route(&mut host.ctx, route.clone());
    until(&mut host, &mut app, "mixed list plays", |d| d.audio.is_playing() && d.audio.context_uri == uri).await;
    for (name, route) in [("mixed", route), ("mixes", Route::Mixes)] {
        app.0.go(route);
        host.settle(&mut app, 2.);
        save(&host, &format!("{name}.png"));
    }
    app.0.popup(&mut host.ctx, menus::Menu::Mixed(songs[0].album.as_ref().unwrap().uri.clone(), "Álbum".into()));
    host.settle(&mut app, 0.5);
    save(&host, "mixed-menu.png");
    app.0.player.stop();
}

/// Both services together: one search, and one queue that goes from one to the other.
/// Uses a player of its own, so no Connect device is taken over.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the current Spotify session, the network, a sound output and a GPU"]
async fn live_both_services() {
    let mut host = Headless::new(1340, 844, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.accent = accent_color();
    let session = AuthSession::from_default().await.ok().expect("session");
    let mut desk = Desk::new(session.clone());
    desk.v.restore = None;
    desk.news = None;
    let query = "The Weeknd Blinding Lights";
    let route = Route::Search(query.into());
    desk.go(route.clone());
    let mut app = Demo(desk, glow(&mut host.ctx));
    let start = Instant::now();
    let mut seen = [false; 2];
    let mut settled = None;
    while settled.is_none_or(|t: Instant| t.elapsed() < Duration::from_secs(3)) {
        assert!(start.elapsed() < Duration::from_secs(30), "search");
        host.step(&mut app, 0.03, &[]);
        tokio::time::sleep(Duration::from_millis(15)).await;
        let now = [app.0.pages.contains_key(&route), app.0.results_ready()];
        for i in 0..2 {
            if now[i] && !seen[i] {
                seen[i] = true;
                println!("{}: {:?}", ["Spotify", "YouTube Music"][i], start.elapsed());
            }
        }
        if seen == [true; 2] && settled.is_none() {
            settled = Some(Instant::now());
        }
    }
    if let Some(dir) = std::env::var_os("RUSTIFY_SETUP_SHOTS") {
        let shot = image::RgbaImage::from_raw(1340, 844, host.pixels()).unwrap();
        shot.save(PathBuf::from(dir).join("both.png")).unwrap();
    }
    let (theirs, ours) = app.0.found_pair().expect("no song on both services");
    println!("pair: {} / {}", theirs.title, ours.title);
    let start = Instant::now();
    let lists = magic::recommended(ApiClient::from_session(&session), vec![theirs.clone()]).await;
    println!("recommended: {:?}, {:?} songs", start.elapsed(), lists.iter().map(Vec::len).collect::<Vec<_>>());
    assert_eq!(lists.len(), 2, "both services recommend");
    for t in magic::pick(&Default::default(), &lists, &HashSet::new(), &Default::default(), 3, 0) {
        println!("  {} · {} ({})", t.title, t.artist_names, youtube::source(&t.uri));
    }
    // What a mixed list brings from a list of the account.
    for from in [LIKED, &theirs.album.as_ref().unwrap().uri] {
        let page = app.0.jobs.read(&Route::item(from)).await.ok().expect("page");
        let songs = lists::songs(page);
        println!("{} songs", songs.len());
        assert!(songs.iter().all(|t| !t.uri.is_empty() && !t.title.is_empty()));
        assert!(from == LIKED || songs.iter().all(|t| t.art.pick(80).is_some() && t.album.is_some()));
    }
    let player = Player::spawn_with(session, AudioCache::new(std::env::temp_dir().join("rustify-both"), 64 << 20));
    player.set_volume(0.);
    let songs = [theirs.clone(), ours, theirs];
    player.play_context("Prueba".into(), "rustify:mix".into(), songs.to_vec(), 0);
    for (i, song) in songs.iter().enumerate() {
        let start = Instant::now();
        loop {
            let s = player.snapshot();
            let on = s.context_index == i && s.now_playing.as_ref().is_some_and(|t| t.uri == song.uri);
            if on && s.is_playing() && s.position_ms > 300 {
                println!("{}: {:?}, {}", song.uri, start.elapsed(), s.format_label);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(25), "{}: {:?}", song.uri, s.error);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Its own end leads to the next one.
        tokio::time::sleep(Duration::from_secs(3)).await;
        player.seek_ms(player.snapshot().duration_ms.saturating_sub(3000));
    }
    player.stop();
}
/// Home with what's chosen for this listener.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read; needs RUSTIFY_TRIAL"]
async fn live_home_for_you() {
    let mut host = Headless::new(1340, 844, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.accent = accent_color();
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.player.set_volume(0.);
    desk.v.restore = None;
    desk.news = None;
    let mut app = Demo(desk, glow(&mut host.ctx));
    let start = Instant::now();
    let title = tr("Para ti ahora");
    let songs = loop {
        host.step(&mut app, 0.03, &[]);
        tokio::time::sleep(Duration::from_millis(15)).await;
        if let Some(Page::Home(h)) = app.0.pages.get(&Route::home()).map(AsRef::as_ref) {
            if let Some(s) = h.sections.iter().find(|s| s.title == title) {
                break s.cards.clone();
            }
        }
        assert!(start.elapsed().as_secs() < 40, "nothing for this listener: {} chosen, {:?}, pages {:?}", app.0.v.homes.mine.len(), app.0.v.homes.sought, app.0.pages.keys().collect::<Vec<_>>());
    };
    println!("in {:.1?}, {} songs", start.elapsed(), songs.len());
    while app.0.v.homes.mine.is_empty() {
        host.step(&mut app, 0.03, &[]);
        tokio::time::sleep(Duration::from_millis(15)).await;
        assert!(start.elapsed().as_secs() < 40, "nothing for this listener");
    }
    host.step(&mut app, 0.03, &[]);
    if let Some(Page::Home(h)) = app.0.pages.get(&Route::home()).map(AsRef::as_ref) {
        println!("at {:.1?}: {:?}", start.elapsed(), h.sections.iter().map(|s| (&s.title, s.cards.len())).collect::<Vec<_>>());
    }
    let songs = app.0.v.homes.mine.clone();
    for c in &songs {
        println!("  {} · {}: {}", c.title, c.subtitle, dj::why(app.0.reason(c.track.as_ref().unwrap()), &c.title, &c.subtitle));
    }
    assert!(songs.len() > 7);
}
