//! How well it chooses, against what each service would play by itself. Lists made by people
//! are cut in two: from ten of their songs it has to find the ones that were hidden.
use super::*;
use rustify_core::catalog::{fetch_graphql_playlist_page, load_search_page, SearchGroup};

#[derive(serde::Serialize, serde::Deserialize)]
struct Case {
    name: String,
    seen: Vec<Track>,
    hidden: Vec<Track>,
    /// What Spotify and YouTube play after each of the seen ones.
    after: Vec<[Vec<Track>; 2]>,
}
const ABOUT: [&str; 20] = [
    "vocaloid", "rock en español", "phonk", "j-pop", "lofi hip hop", "corridos tumbados", "indie pop", "reggaeton viejo", "metalcore", "city pop", "synthwave", "baladas en español", "k-pop",
    "jazz", "edm", "anime openings", "salsa", "hip hop 90s", "shoegaze", "hyperpop",
];
fn kept() -> PathBuf {
    PathBuf::from(std::env::var_os("RUSTIFY_TRIAL").expect("RUSTIFY_TRIAL, a file"))
}

/// Asks the services once, so the choosing can be tried many times without them.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read public lists"]
async fn gather_lists() {
    let session = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&session);
    let limit = Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks = tokio::task::JoinSet::new();
    for name in ABOUT {
        let (api, limit) = (api.clone(), limit.clone());
        tasks.spawn(async move {
            let found = {
                let _one = limit.acquire().await.ok()?;
                load_search_page(&Pathfinder::new(api.clone()), name, SearchGroup::Playlists, 0).await.ok()?
            };
            let j = Jobs {
                api: api.clone(),
                user: String::new(),
                guest: false,
                tx: mpsc::channel().0,
                limit: Arc::new(tokio::sync::Semaphore::new(1)),
                decoding: Arc::new(tokio::sync::Semaphore::new(1)),
                tracks: Default::default(),
                show_sort: Default::default(),
            };
            for card in found.playlists.into_iter().take(4) {
                let page = {
                    let _one = limit.acquire().await.ok()?;
                    j.read(&Route::item(&card.uri)).await
                };
                let Ok(Page::List(l)) = page else { continue };
                let mut names = HashSet::new();
                let songs: Vec<Track> = l.tracks.into_iter().filter(|t| t.playable && names.insert(song_key(t))).take(80).collect();
                if songs.len() < 35 {
                    continue;
                }
                // One of each three is seen, up to ten.
                let (mut seen, mut hidden) = (Vec::new(), Vec::new());
                for (i, t) in songs.into_iter().enumerate() {
                    if i % 3 == 0 && seen.len() < 10 { seen.push(t) } else { hidden.push(t) }
                }
                let after = futures_util::future::join_all(seen.iter().map(|t| {
                    let (api, limit, t) = (api.clone(), limit.clone(), t.clone());
                    async move {
                        let _one = limit.acquire().await;
                        let (a, b) = tokio::join!(after_spotify(&api, &t), after_youtube(&api, &t));
                        [a.unwrap_or_default(), b.unwrap_or_default()]
                    }
                }))
                .await;
                return Some(Case { name: name.into(), seen, hidden, after });
            }
            None
        });
    }
    let mut all = Vec::new();
    while let Some(c) = tasks.join_next().await {
        all.extend(c.unwrap());
    }
    all.sort_by(|a, b| a.name.cmp(&b.name));
    for c in &all {
        let n = |s: usize| c.after.iter().filter(|a| !a[s].is_empty()).count();
        println!("{}: {} hidden, {} and {} lists", c.name, c.hidden.len(), n(0), n(1));
    }
    std::fs::write(kept(), serde_json::to_vec(&all).unwrap()).unwrap();
}
/// Who is in the many lists people made about each thing: what "it's of that kind" means.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read public lists"]
async fn gather_kinds() {
    let session = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&session);
    let limit = Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks = tokio::task::JoinSet::new();
    for name in ABOUT {
        let (api, limit) = (api.clone(), limit.clone());
        tasks.spawn(async move {
            let pf = Pathfinder::new(api);
            let found = {
                let _one = limit.acquire().await.unwrap();
                load_search_page(&pf, name, SearchGroup::Playlists, 0).await.map(|p| p.playlists).unwrap_or_default()
            };
            let lists = futures_util::future::join_all(found.into_iter().take(14).map(|c| {
                let (pf, limit) = (pf.clone(), limit.clone());
                async move {
                    let _one = limit.acquire().await.unwrap();
                    fetch_graphql_playlist_page(&pf, &c.uri).await.map(|p| p.tracks).unwrap_or_default()
                }
            }))
            .await;
            let who: HashSet<String> = lists.iter().flatten().map(first).collect();
            println!("{name}: {} lists, {} artists", lists.iter().filter(|l| !l.is_empty()).count(), who.len());
            (name.to_owned(), who)
        });
    }
    let mut all: HashMap<String, HashSet<String>> = HashMap::new();
    while let Some(k) = tasks.join_next().await {
        all.extend([k.unwrap()]);
    }
    std::fs::write(kept().with_extension("kinds"), serde_json::to_vec(&all).unwrap()).unwrap();
}
/// Only the names of what there is, to try ideas on outside.
#[test]
#[ignore = "needs what gather_lists wrote"]
fn names_of_lists() {
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    let keys = |l: &[Track]| l.iter().map(song_key).collect::<Vec<_>>();
    let all: Vec<_> = cases.iter().map(|c| serde_json::json!({ "name": c.name, "seen": keys(&c.seen), "hidden": keys(&c.hidden), "after": c.after.iter().map(|a| [keys(&a[0]), keys(&a[1])]).collect::<Vec<_>>() })).collect();
    std::fs::write(kept().with_extension("names"), serde_json::to_vec(&all).unwrap()).unwrap();
}

fn first(t: &Track) -> String {
    youtube::artists(t).into_iter().next().unwrap_or_default()
}
/// Songs guessed, those by an artist of the hidden part, and those of its kind, each hundred.
fn mark(c: &Case, kinds: &HashMap<String, HashSet<String>>, got: &[Track]) -> [f32; 3] {
    let songs: HashSet<String> = c.hidden.iter().map(song_key).collect();
    let names: HashSet<String> = c.hidden.iter().map(first).collect();
    let kind = &kinds[&c.name];
    let part = |n: usize| n as f32 * 100. / got.len().max(1) as f32;
    [part(got.iter().filter(|t| songs.contains(&song_key(t))).count()), part(got.iter().filter(|t| names.contains(&first(t))).count()), part(got.iter().filter(|t| names.contains(&first(t)) || kind.contains(&first(t))).count())]
}
const N: usize = 12;

#[test]
#[ignore = "needs what gather_lists wrote"]
fn against_the_originals() {
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    let kinds: HashMap<String, HashSet<String>> = serde_json::from_slice(&std::fs::read(kept().with_extension("kinds")).unwrap()).unwrap();
    let mut table: Vec<(&str, Vec<[f32; 3]>)> = Vec::new();
    let mut put = |name: &'static str, m: [f32; 3]| match table.iter_mut().find(|(n, _)| *n == name) {
        Some((_, all)) => all.push(m),
        None => table.push((name, vec![m])),
    };
    for c in &cases {
        let skip: HashSet<String> = c.seen.iter().map(song_key).collect();
        // Each service by itself, after three of the songs, in turns.
        let turns = |s: usize, seeds: &[usize]| {
            let mut had = skip.clone();
            let mut out: Vec<Track> = Vec::new();
            for rank in 0..60 {
                for i in seeds {
                    if let Some(t) = c.after[*i][s].get(rank) {
                        if out.len() < N && had.insert(song_key(t)) {
                            out.push(t.clone());
                        }
                    }
                }
            }
            out
        };
        let three = [9, 4, 0].map(|i: usize| i.min(c.seen.len() - 1));
        put("Spotify", mark(c, &kinds, &turns(0, &three)));
        put("YouTube", mark(c, &kinds, &turns(1, &three)));
        put("Spotify, with the ten", mark(c, &kinds, &turns(0, &(0..c.seen.len()).collect::<Vec<_>>())));
        put("YouTube, with the ten", mark(c, &kinds, &turns(1, &(0..c.seen.len()).collect::<Vec<_>>())));
        let mut taste = Taste::default();
        let at = 100 * DAY as u64;
        for t in &c.seen {
            taste.learn(t, 1., false, at);
        }
        let session: Vec<String> = c.seen.iter().rev().take(5).map(first).collect();
        let lists: Vec<Vec<Track>> = three.iter().flat_map(|i| c.after[*i].clone()).filter(|l| !l.is_empty()).collect();
        let mix = Mix { share: 1, bold: 1, session, ..Default::default() };
        // As it is now: from more of them.
        let some: Vec<Vec<Track>> = (0..c.seen.len().min(8)).flat_map(|i| c.after[i].clone()).filter(|l| !l.is_empty()).collect();
        put("RustifYT", mark(c, &kinds, &pick(&taste, &some, &skip, &mix, N, at + 600)));
        let all: Vec<Vec<Track>> = c.after.iter().flatten().filter(|l| !l.is_empty()).cloned().collect();
        put("RustifYT, with the ten", mark(c, &kinds, &pick(&taste, &all, &skip, &mix, N, at + 600)));
        let fresh = pick(&taste, &some, &skip, &Mix { bold: 3, ..mix.clone() }, N, at + 600);
        assert!(fresh.iter().all(|t| !taste.knows(&first(t))) || fresh.len() < 3);
        put("Only new, most alike", mark(c, &kinds, &fresh));
        put("RustifYT, the first 3", mark(c, &kinds, &pick(&taste, &some, &skip, &mix, 3, at + 600)));
        put("RustifYT, from three", mark(c, &kinds, &pick(&taste, &lists, &skip, &mix, N, at + 600)));
    }
    for (name, all) in &table {
        let n = all.len() as f32;
        println!("{name:24} songs {:5.1} %   artists {:5.1} %   of its kind {:5.1} %", all.iter().map(|m| m[0]).sum::<f32>() / n, all.iter().map(|m| m[1]).sum::<f32>() / n, all.iter().map(|m| m[2]).sum::<f32>() / n);
    }
}

/// What Spotify answers when it's asked calmly.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read"]
async fn spotify_answers() {
    let session = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&session);
    let sp = SpClient::new(api.clone());
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    for c in cases.iter().take(8) {
        let t = &c.seen[0];
        let start = Instant::now();
        let context = sp.autoplay_context(&t.uri, &t.uri).await.map(|c| (c.uri, c.tracks.len())).map_err(|e| e.to_string());
        println!("{} | {context:?} {:.0?}", t.title, start.elapsed());
        let start = Instant::now();
        let songs = load_autoplay(&sp, &api, &t.uri, &t.uri).await.map(|l| l.len()).map_err(|e| e.to_string());
        println!("     songs {songs:?} {:.0?}", start.elapsed());
    }
}
/// From wanting songs to having them: the first time, and the next.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read"]
async fn how_long_it_takes() {
    let session = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&session);
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    for c in [&cases[3], &cases[15]] {
        for when in ["first", "again"] {
            let start = Instant::now();
            let lists = recommended(api.clone(), c.seen[..8].to_vec()).await;
            let found = start.elapsed();
            let songs = pick(&Taste::default(), &lists, &HashSet::new(), &Mix::default(), N, now());
            println!("{} {when}: {} lists in {found:.0?}, {} songs chosen in {:.1?}", c.name, lists.len(), songs.len(), start.elapsed() - found);
        }
    }
    let around = cases[15].seen.clone();
    let start = Instant::now();
    let on = go_on(api, Default::default(), Mix::default(), Vec::new(), around).await;
    println!("after a list: {} in {:.0?}: {}", on.len(), start.elapsed(), on.iter().take(8).map(|t| format!("{} · {}", t.title, t.artist_names)).collect::<Vec<_>>().join(" | "));
}
/// From pressing next to hearing it, when the order has just changed and when skipping fast.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "plays with the accounts of this computer, at no volume"]
async fn how_soon_the_next_one_sounds() {
    let session = AuthSession::from_default().await.ok().expect("session");
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    let dir = std::env::temp_dir().join(format!("rustifyt-next-{}", std::process::id()));
    let player = Player::spawn_with(session, AudioCache::new(dir.clone(), 256 << 20));
    player.set_volume(0.);
    let sounds = |p: &Player, not: &str| {
        let s = p.snapshot();
        s.is_playing() && s.position_ms > 0 && s.now_playing.as_ref().is_some_and(|t| t.uri != not)
    };
    let wait = |not: String| {
        let player = &player;
        async move {
            let start = Instant::now();
            while !sounds(player, &not) {
                assert!(start.elapsed().as_secs() < 25, "{:?}", player.snapshot().error);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            start.elapsed()
        }
    };
    let now = |p: &Player| p.snapshot().now_playing.as_ref().map(|t| t.uri.clone()).unwrap_or_default();
    // As the app does with these accounts: the copy that sounds best.
    player.send(PlayerCommand::Prefer(rustify_player::copies::Choice { auto: true, spotify: 160., youtube: 282., always: None, picks: Default::default() }));
    player.play_context("Prueba".into(), "rustify:mix".into(), cases[15].hidden[..30].to_vec(), 0);
    println!("the first one: {:.0?}", wait(String::new()).await);
    tokio::time::sleep(Duration::from_secs(6)).await;
    player.set_shuffle(true);
    tokio::time::sleep(Duration::from_secs(6)).await;
    for name in ["after changing the order", "right after", "and another", "and another"] {
        let not = now(&player);
        player.next();
        println!("{name}: {:.0?}", wait(not).await);
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    player.stop();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = std::fs::remove_dir_all(dir);
}
/// How long each kind of page keeps one waiting, with nothing asked before and right after.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read"]
async fn how_long_pages_take() {
    let session = AuthSession::from_default().await.ok().expect("session");
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    let (tx, _events) = std::sync::mpsc::channel();
    let j = Jobs {
        api: ApiClient::from_session(&session),
        user: String::new(),
        guest: false,
        tx,
        limit: Arc::new(tokio::sync::Semaphore::new(4)),
        decoding: Arc::new(tokio::sync::Semaphore::new(1)),
        tracks: Default::default(),
        show_sort: Default::default(),
    };
    let mut asked = vec![("home", Route::home()), ("library", Route::library()), ("liked", Route::item(LIKED)), ("recents", Route::Recents(0)), ("browse", Route::Search(String::new()))];
    if let Ok(Page::Library(l)) = j.read(&Route::library()).await {
        for (name, start) in [("Spotify list", "spotify:playlist:"), ("YouTube list", "youtube:playlist:")] {
            asked.extend(l.items.iter().filter(|i| i.uri.starts_with(start)).take(3).map(|i| (name, Route::item(&i.uri))));
        }
    }
    for c in [3, 15, 22] {
        let t = cases[c % cases.len()].seen.iter().find(|t| t.uri.starts_with("spotify:track:") && !t.artists.is_empty() && t.album.is_some()).cloned();
        let Some(t) = t else { continue };
        asked.push(("search", Route::Search(t.title.clone())));
        asked.push(("album", Route::item(&t.album.as_ref().unwrap().uri)));
        asked.push(("artist", Route::item(&t.artists[0].uri)));
    }
    for (name, r) in asked {
        let mut took = Vec::new();
        let mut size = 0;
        for _ in 0..2 {
            let start = Instant::now();
            let page = tokio::time::timeout(Duration::from_secs(20), j.read(&r)).await;
            took.push(start.elapsed());
            size = page.ok().and_then(Result::ok).map_or(0, |p| p.playback().map_or(1, |(_, _, t)| t.len()));
        }
        let episodes = r.uri().ends_with(rustify_core::catalog::YOUR_EPISODES_PLAYLIST_ID);
        println!("{name}: {took:.2?}, {size} songs{}", if episodes { " (episodes)" } else { "" });
    }
}
/// With everything from Spotify, a song nobody made ready begins at once and goes on with its copy.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "plays with the accounts of this computer, at no volume"]
async fn spotify_does_not_keep_waiting() {
    use rustify_player::twin::Service;
    let session = AuthSession::from_default().await.ok().expect("session");
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    let dir = std::env::temp_dir().join(format!("rustifyt-lead-{}", std::process::id()));
    let player = Player::spawn_with(session, AudioCache::new(dir.clone(), 256 << 20));
    player.set_volume(0.);
    player.send(PlayerCommand::Prefer(rustify_player::copies::Choice { auto: true, spotify: 320., youtube: 282., always: Some(Service::Spotify), picks: Default::default() }));
    tokio::time::sleep(Duration::from_secs(6)).await;
    let mut dice = now() as usize;
    for _ in 0..6 {
        dice = dice.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let c = &cases[(dice >> 33) % cases.len()];
        let t = c.hidden[(dice >> 40) % c.hidden.len()].clone();
        let start = Instant::now();
        player.play_context("Prueba".into(), "rustify:mix".into(), vec![t.clone()], 0);
        let (mut began, mut first, mut last, mut gap) = (None, String::new(), (0, start), 0);
        while start.elapsed().as_secs() < 13 {
            let s = player.snapshot();
            if s.is_playing() && s.position_ms > 0 && s.now_playing.as_ref().is_some_and(|n| n.uri == t.uri) {
                if began.is_none() {
                    (began, first) = (Some(start.elapsed()), s.opened.clone());
                }
                if s.position_ms != last.0 {
                    gap = gap.max(if last.0 > 0 { last.1.elapsed().as_millis() } else { 0 });
                    last = (s.position_ms, Instant::now());
                }
                if Service::of(&s.opened) == Some(Service::Spotify) && s.position_ms > 0 && start.elapsed() > began.unwrap() + Duration::from_millis(1500) {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let s = player.snapshot();
        let off = s.position_ms as i64 - (start.elapsed() - began.unwrap_or_default()).as_millis() as i64;
        println!("{}: begins in {began:.0?} with {:?}; at {:.0?} {:?} {}, longest stop {gap} ms, {off} ms off, {:?}", t.title, Service::of(&first), start.elapsed(), Service::of(&s.opened), s.format_label, s.error);
    }
    player.stop();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = std::fs::remove_dir_all(dir);
}
/// Where the time goes when a song nobody asked for before is played.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read"]
async fn where_the_wait_goes() {
    use rustify_player::twin;
    let session = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&session);
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    let cache = AudioCache::new(std::env::temp_dir().join(format!("rustifyt-wait-{}", std::process::id())), 256 << 20);
    let engine = rustify_youtube::engine();
    println!("premium {}", engine.is_premium());
    tokio::time::sleep(Duration::from_secs(8)).await;
    let mut dice = now() as usize;
    for _ in 0..10 {
        dice = dice.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let c = &cases[(dice >> 33) % cases.len()];
        let t = &c.hidden[(dice >> 40) % c.hidden.len()];
        let fresh = twin::known(&t.uri).is_none();
        let start = Instant::now();
        let twin = twin::find(&api, t).await;
        let found = start.elapsed();
        let Some(id) = twin.as_ref().and_then(|w| rustify_youtube::convert::track_id(&w.uri)) else { println!("no twin {} in {found:.0?}", t.title); continue };
        let start = Instant::now();
        let info = engine.sound(id, &cache).await;
        let asked = start.elapsed();
        let start = Instant::now();
        let ok = engine.open(id, &cache).await.is_ok();
        println!("fresh {fresh}: twin {found:.0?}, link {asked:.0?}, start {:.0?} {ok} {:?}", start.elapsed(), info.map(|i| i.label()));
    }
    let _ = std::fs::remove_dir_all(cache.dir());
}
/// The same right after opening the app, with nothing warmed up.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, only to read"]
async fn where_the_first_wait_goes() {
    use rustify_player::twin;
    let start = Instant::now();
    let session = AuthSession::from_default().await.ok().expect("session");
    println!("session {:.0?}", start.elapsed());
    let api = ApiClient::from_session(&session);
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    let cache = AudioCache::new(std::env::temp_dir().join(format!("rustifyt-first-{}", std::process::id())), 256 << 20);
    let t = &cases[now() as usize % cases.len()].hidden[now() as usize / 7 % 20];
    let start = Instant::now();
    let engine = rustify_youtube::engine();
    println!("engine {:.0?}", start.elapsed());
    let twin = twin::find(&api, t).await;
    println!("twin at {:.0?}", start.elapsed());
    let id = twin.as_ref().and_then(|w| rustify_youtube::convert::track_id(&w.uri)).expect("twin").to_owned();
    let info = engine.sound(&id, &cache).await;
    println!("link at {:.0?} {:?}", start.elapsed(), info.map(|i| i.label()));
    let ok = engine.open(&id, &cache).await.is_ok();
    println!("sounds at {:.0?} {ok}", start.elapsed());
    let _ = std::fs::remove_dir_all(cache.dir());
}
/// Downloads some songs, cuts the network off for the app and plays them.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the accounts of this computer, and a folder of its own"]
async fn songs_are_kept_and_play_offline() {
    use rustify_core::offline;
    let session = AuthSession::from_default().await.ok().expect("session");
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(kept()).unwrap()).unwrap();
    println!("premium {}", rustify_youtube::engine().is_premium());
    let (tx, _events) = std::sync::mpsc::channel();
    let j = Jobs {
        api: ApiClient::from_session(&session),
        user: String::new(),
        guest: false,
        tx,
        limit: Arc::new(tokio::sync::Semaphore::new(4)),
        decoding: Arc::new(tokio::sync::Semaphore::new(1)),
        tracks: Default::default(),
        show_sort: Default::default(),
    };
    let songs: Vec<Track> = cases[now() as usize % cases.len()].hidden[..5].to_vec();
    offline::allow(true);
    let start = Instant::now();
    offline::keep_list(offline::List { uri: "rustify:trial".into(), title: "Prueba".into(), tracks: songs.clone(), ..Default::default() });
    j.downloads();
    while offline::sum(&songs).here + offline::sum(&songs).never < songs.len() && start.elapsed().as_secs() < 50 {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let sum = offline::sum(&songs);
    println!("{} of {} in {:.0?}, {}", sum.here, sum.all, start.elapsed(), downloads::weight(sum.bytes));
    for t in &songs {
        println!("  {:?} {:?}", offline::state(&t.uri), offline::copy(&t.uri).map(|c| (c.kbps, c.format, c.bytes)));
    }
    assert!(sum.here >= 3);
    // `downloads` would notice that there's network after all: this player asks nobody.
    let dir = std::env::temp_dir().join(format!("rustifyt-offline-{}", std::process::id()));
    let player = Player::spawn_with(session, AudioCache::new(dir.clone(), 256 << 20));
    player.set_volume(0.);
    offline::network(false);
    player.play_context("Prueba".into(), "rustify:trial".into(), songs.clone(), songs.iter().position(|t| offline::here(&t.uri)).unwrap());
    for _ in 0..2 {
        let (before, start) = (player.snapshot().now_playing.as_ref().map(|t| t.uri.clone()), Instant::now());
        loop {
            offline::network(false);
            let s = player.snapshot();
            if s.is_playing() && s.position_ms > 0 && s.now_playing.as_ref().is_some_and(|t| offline::here(&t.uri) && Some(&t.uri) != before.as_ref()) {
                println!("sounds in {:.0?}: {}", start.elapsed(), s.format_label);
                break;
            }
            assert!(start.elapsed().as_secs() < 5, "{:?} loading {} playing {} at {} of {:?}, here {:?}, no network {}", s.error, s.audio_loading, s.playing, s.position_ms, s.now_playing.as_ref().map(|t| &t.uri), s.now_playing.as_ref().map(|t| offline::here(&t.uri)), offline::no_network());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // The app itself would notice that there's a network after all.
        for _ in 0..160 {
            offline::network(false);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        player.next();
    }
    player.stop();
    offline::drop_all();
    assert_eq!(offline::total().here, 0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(offline::dir());
}
