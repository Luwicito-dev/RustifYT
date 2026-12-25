//! What Android does for the app: a name and a text go one way or the other. The other side is
//! `android/java/app/rustifyt/Bridge.java`.
use super::*;
use jni::{
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{Global, JClass, JString},
    EnvUnowned, JavaVM,
};
use rust_glass::winit::platform::android::activity::AndroidApp;
use std::sync::{Mutex, OnceLock};

static JAVA: OnceLock<Global<JClass<'static>>> = OnceLock::new();
/// What the controls outside the app act on.
static PLAYER: Mutex<Option<(Player, Arc<std::sync::atomic::AtomicI8>)>> = Mutex::new(None);
/// Who waits for something the person is choosing: a photo, the music folder, the session.
static WAITS: Mutex<Vec<(&'static str, mpsc::Sender<String>)>> = Mutex::new(Vec::new());
/// What the app does in its next frame.
static NEWS: Mutex<Vec<News>> = Mutex::new(Vec::new());

pub enum News {
    /// The heart and the shuffle of the notification.
    Love,
    /// The heart of the widget: like it, and once liked, love it or not.
    Heart,
    Mix,
    /// What the camera read off the computer's screen.
    Scanned(String),
    /// A link opened with the app, or shared with it.
    Link(String),
    Voice(Heard),
    Headset(Headset),
    /// What it was asked for them was answered.
    Asked,
    /// The app went behind others.
    Away,
}
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn news() -> Vec<News> {
    std::mem::take(&mut *lock(&NEWS))
}

/// Asks Android for something. Only the clipboard answers.
pub fn ask(what: &str, with: &str) -> Option<String> {
    let class = JAVA.get()?;
    JavaVM::singleton()
        .ok()?
        .attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
            let (a, b) = (JString::from_str(env, what)?, JString::from_str(env, with)?);
            let out = env
                .call_static_method(
                    class,
                    jni_str!("call"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                    &[(&a).into(), (&b).into()],
                )?
                .l()?;
            if out.is_null() {
                return Ok(None);
            }
            let out = env.cast_local::<JString>(out)?;
            Ok(Some(out.try_to_string(env)?))
        })
        .ok()
        .flatten()
}
/// Asks for something the person has to do, and waits for it. Not from the window's thread.
pub fn wait(what: &'static str, answer: &'static str) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    lock(&WAITS).push((answer, tx));
    ask(what, "");
    rx.recv().ok().filter(|s| !s.is_empty())
}

fn control(what: &str) {
    use std::sync::atomic::Ordering::Relaxed;
    let held = lock(&PLAYER).clone();
    let Some((player, way)) = held else { return };
    match what {
        "play" => player.set_paused(false),
        "pause" => player.set_paused(true),
        "next" => {
            way.store(1, Relaxed);
            player.next()
        }
        "back" => {
            way.store(-1, Relaxed);
            player.previous()
        }
        "love" => lock(&NEWS).push(News::Love),
        "heart" => lock(&NEWS).push(News::Heart),
        "magic" => lock(&NEWS).push(News::Mix),
        _ => {
            if let Some(ms) = what.strip_prefix("seek").and_then(|n| n.parse::<u64>().ok()) {
                player.seek_ms(ms.min(player.snapshot().duration_ms))
            }
        }
    }
}

/// The music with no window: a button of the widget starts the app only for that. When the window
/// opens it takes what's playing, and goes on from there.
static ALONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LEAVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// What was pressed, until there's a song to do it with.
static WANTED: Mutex<Option<String>> = Mutex::new(None);
static STIR: (Mutex<bool>, std::sync::Condvar) = (Mutex::new(false), std::sync::Condvar::new());
static KEPT: (Mutex<Option<Kept>>, std::sync::Condvar) = (Mutex::new(None), std::sync::Condvar::new());
static LENT: Mutex<Option<Player>> = Mutex::new(None);
static SOUND: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// What the window takes from the music that was on without it.
pub struct Kept {
    pub rt: tokio::runtime::Runtime,
    pub playing: Option<(AuthSession, Player)>,
}
fn stir() {
    *lock(&STIR.0) = true;
    STIR.1.notify_all();
}
/// The player that was already on, for the desk that is about to be made.
pub fn lent() -> Option<Player> {
    lock(&LENT).take()
}
pub fn lend(player: Player) {
    *lock(&LENT) = Some(player);
}
/// Ends what was on without a window, and hands it over.
pub fn kept() -> Option<Kept> {
    use std::sync::atomic::Ordering::SeqCst;
    if !ALONE.load(SeqCst) {
        return None;
    }
    LEAVE.store(true, SeqCst);
    stir();
    let held = KEPT.1.wait_timeout_while(lock(&KEPT.0), Duration::from_secs(8), |k| k.is_none());
    held.unwrap_or_else(|e| e.into_inner()).0.take()
}
/// Does what was pressed before there was a song to do it with. Whether it's still waiting.
fn grant(player: &Player) -> bool {
    if player.snapshot().now_playing.is_none() {
        return lock(&WANTED).is_some();
    }
    let press = lock(&WANTED).take();
    if let Some(press) = press {
        control(&press);
    }
    false
}
fn awaken(press: String) {
    *lock(&WANTED) = Some(press);
    if ALONE.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return stir();
    }
    rustify_core::data::away(true);
    let _ = std::thread::Builder::new().name("alone".into()).stack_size(8 << 20).spawn(|| {
        note_crashes();
        let _ = i18n::init_for_launch();
        session::use_proxy();
        let Ok(rt) = runtime() else { return };
        let playing = {
            let _in = rt.enter();
            alone(&rt)
        };
        *lock(&KEPT.0) = Some(Kept { rt, playing });
        KEPT.1.notify_all();
    });
}
fn alone(rt: &tokio::runtime::Runtime) -> Option<(AuthSession, Player)> {
    use std::sync::atomic::Ordering::SeqCst;
    let began = Instant::now();
    let session = if guest().exists() {
        Some(AuthSession::guest())
    } else if signed_out().exists() {
        None
    } else {
        let (tx, rx) = mpsc::channel();
        rt.spawn(async move { tx.send(AuthSession::from_default().await.ok()) });
        loop {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(s) => break s,
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(_) if LEAVE.load(SeqCst) => return None,
                Err(_) => (),
            }
        }
    };
    let Some(session) = session else {
        ask("asleep", "");
        return None;
    };
    let mut app = Rustify::new();
    let mut d = Desk::new(session.clone());
    d.media = Some(Media::start(&d.player, d.jobs.clone()));
    d.v.media_tried = true;
    let player = d.player.clone();
    app.desk = Some(d);
    let mut ctx = Context::new();
    while !LEAVE.load(SeqCst) {
        ctx.time = began.elapsed().as_secs_f64();
        rust_glass::app::App::minimized_update_with_context(&mut app, &mut ctx);
        let waiting = grant(&player);
        // The list takes its time to come, and the song is known: it doesn't wait for it.
        if waiting && began.elapsed() > Duration::from_millis(2500) {
            if let Some(d) = &mut app.desk {
                d.back_now();
            }
        }
        if waiting && began.elapsed() > Duration::from_secs(40) {
            // Nothing to go on with, or no way to it: the next press opens the app.
            *lock(&WANTED) = None;
            ask("asleep", "");
        }
        let rest = if waiting { Duration::from_millis(60) } else { rust_glass::app::App::minimized_interval(&app).unwrap_or(Duration::from_millis(500)) };
        let held = STIR.1.wait_timeout_while(lock(&STIR.0), rest, |on| !*on);
        *held.unwrap_or_else(|e| e.into_inner()).0 = false;
    }
    if let Some(mut d) = app.desk.take() {
        d.save();
        d.connect.close();
    }
    Some((session, player))
}

/// Something was asked for from outside a moment ago: what comes of it is waited for.
pub fn lately() -> bool {
    lock(&ASKED).is_some_and(|at| at.elapsed() < Duration::from_secs(5))
}
/// This very moment: what it does is told to the card as soon as it's done.
pub fn just() -> bool {
    lock(&ASKED).is_some_and(|at| at.elapsed() < Duration::from_millis(1500))
}
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);

fn event(what: &str, with: String) {
    *lock(&ASKED) = Some(Instant::now());
    use rust_glass::{app::post, input::Event as E};
    match what {
        "text" => post(E::Text(with)),
        "edit" => {
            let (back, text) = with.split_once(':').unwrap_or(("0", ""));
            post(E::Edit(back.parse().unwrap_or(0), text.to_owned()))
        }
        "key" => {
            let key = match with.as_str() {
                "enter" => Key::Enter,
                "delete" => Key::Delete,
                "left" => Key::Left,
                _ => Key::Right,
            };
            post(E::Key(key));
        }
        "insets" => {
            let n: Vec<f32> = with.split(',').filter_map(|n| n.parse().ok()).collect();
            if let Ok(n) = <[f32; 5]>::try_from(n) {
                phone::set_edges(n);
            }
        }
        "return" => post(E::Back),
        "small" => phone::set_small(!with.is_empty()),
        "net" => {
            rustify_core::data::network(with == "paid", with.is_empty());
            rustify_core::offline::network(!with.is_empty());
        }
        "saver" => {
            phone::set_low(with.parse().unwrap_or(0));
            rust_glass::app::wake();
        }
        "awaken" => awaken(with),
        // The window is about to have its own.
        "hello" => {
            if SOUND.swap(false, std::sync::atomic::Ordering::SeqCst) {
                unsafe { ndk_context::release_android_context() }
            }
        }
        "media" => {
            let mut wanted = lock(&WANTED);
            if wanted.is_some() {
                *wanted = Some(with);
            } else {
                drop(wanted);
                control(&with);
            }
            // Its card shows what was pressed at once.
            rust_glass::app::wake();
        }
        "cookie" | "renewed" | "photo" | "music" => {
            lock(&WAITS).retain(|(k, tx)| {
                let mine = *k == what;
                if mine {
                    let _ = tx.send(with.clone());
                }
                !mine
            });
        }
        "link" => lock(&NEWS).push(News::Link(with)),
        "scanned" => lock(&NEWS).push(News::Scanned(with)),
        "away" => {
            rustify_core::data::away(!with.is_empty());
            if !with.is_empty() {
                lock(&NEWS).push(News::Away)
            } else {
                downloads::BACK.notify_waiters();
            }
        }
        "codec" => lock(&NEWS).push(News::Headset(Headset::read(&with))),
        "headset" => lock(&NEWS).push(News::Asked),
        "bye" => lock(&NEWS).push(News::Away),
        "voice" => {
            let heard = match with.as_str() {
                "ready" => Heard::Ready,
                "no" => Heard::Denied,
                "none" => Heard::None,
                "offline" => Heard::Offline,
                "end" => Heard::End,
                s => match (s.get(..1), s.get(1..)) {
                    (Some("~"), Some(n)) => Heard::Loud(n.parse().unwrap_or(0.)),
                    (Some("?"), Some(t)) => Heard::Part(t.to_owned()),
                    (Some("="), Some(t)) => Heard::All(t.to_owned()),
                    _ => return,
                },
            };
            lock(&NEWS).push(News::Voice(heard))
        }
        _ => (),
    }
    rust_glass::app::wake();
    stir();
}

/// The app itself, for the sound to ask Android about its outputs with no window to do it with.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_rustifyt_Bridge_context<'a>(mut env: EnvUnowned<'a>, _class: JClass<'a>, app: jni::objects::JObject<'a>) {
    env.with_env(|env| -> jni::errors::Result<()> {
        if !SOUND.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let vm = env.get_java_vm()?;
            // Kept for as long as the process lives.
            let app = env.new_global_ref(&app)?.into_raw();
            unsafe { ndk_context::initialize_android_context(vm.get_raw().cast(), app.cast()) };
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_rustifyt_Bridge_event<'a>(mut env: EnvUnowned<'a>, class: JClass<'a>, what: JString<'a>, with: JString<'a>) {
    env.with_env(|env| -> jni::errors::Result<()> {
        if JAVA.get().is_none() {
            let _ = JAVA.set(env.new_global_ref(&class)?);
        }
        event(&what.try_to_string(env)?, with.try_to_string(env)?);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// One picture of the camera, as brightness only: what the square code in it says, if any.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_rustifyt_Bridge_qr<'a>(mut env: EnvUnowned<'a>, _class: JClass<'a>, seen: jni::objects::JByteArray<'a>, width: i32, height: i32, stride: i32) -> JString<'a> {
    env.with_env(|env| -> jni::errors::Result<JString<'a>> {
        let bytes = env.convert_byte_array(&seen)?;
        let (w, h, stride) = (width.max(0) as usize, height.max(0) as usize, stride.max(0) as usize);
        if w == 0 || h == 0 || stride < w || bytes.len() < stride * (h - 1) + w {
            return Ok(JString::default());
        }
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| bytes[y * stride + x]);
        match image.detect_grids().iter().find_map(|g| g.decode().ok()) {
            Some((_, text)) => JString::from_str(env, text),
            None => Ok(JString::default()),
        }
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

struct Phone;
impl rust_glass::app::System for Phone {
    fn copy(&self, text: &str) {
        ask("copy", text);
    }
    fn pasted(&self) -> Option<String> {
        ask("paste", "")
    }
    fn open(&self, url: &str) {
        ask("open", url);
    }
    fn keyboard(&self, open: bool) {
        ask("keyboard", if open { "1" } else { "" });
    }
    fn typed(&self, before: &str) {
        ask("typed", before);
    }
    fn buzz(&self) {
        ask("buzz", "");
    }
}

/// The app's icon is Android's here, so it has no window options but its colour.
pub fn run(options: Options, app: Rustify) -> Result<(), String> {
    let android = lock(&APP).take().ok_or("no window")?;
    rust_glass::app::run_android(options, app, android, Arc::new(Phone))
}
static APP: Mutex<Option<AndroidApp>> = Mutex::new(None);

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    // What the program says goes to Android's log.
    unsafe {
        let mut ends = [0; 2];
        if libc::pipe(ends.as_mut_ptr()) == 0 {
            libc::dup2(ends[1], 1);
            libc::dup2(ends[1], 2);
            std::thread::spawn(move || {
                use std::{io::BufRead, os::fd::FromRawFd};
                #[link(name = "log")]
                unsafe extern "C" {
                    fn __android_log_write(level: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
                }
                let read = std::io::BufReader::new(std::fs::File::from_raw_fd(ends[0]));
                for line in read.lines().map_while(Result::ok) {
                    if let Ok(line) = std::ffi::CString::new(line) {
                        __android_log_write(4, c"RustifYT".as_ptr(), line.as_ptr());
                    }
                }
            });
        }
    }
    *lock(&APP) = Some(app);
    start();
}

/// The notification, the lock screen, the headset and the watch.
pub struct Media {
    jobs: Jobs,
    pub loved: bool,
    /// One of the best loved.
    pub adored: bool,
    /// The same of the ones around it: its address, whether it's liked, and among the best loved.
    hearts: Vec<(String, bool, bool)>,
    /// What sounded before, the last one at the end, and what sounds.
    was: Vec<Track>,
    on: Option<Track>,
    last: String,
    at: (u64, Instant),
    /// Addresses of covers, and the files Android reads them from. Empty while they come.
    covers: Arc<Mutex<Vec<(String, String)>>>,
    pub direction: Arc<std::sync::atomic::AtomicI8>,
}
impl Drop for Media {
    fn drop(&mut self) {
        *lock(&PLAYER) = None;
    }
}
impl Media {
    pub fn start(player: &Player, jobs: Jobs) -> Self {
        let direction = Arc::<std::sync::atomic::AtomicI8>::default();
        *lock(&PLAYER) = Some((player.clone(), direction.clone()));
        Self { jobs, loved: false, adored: false, hearts: Vec::new(), was: Vec::new(), on: None, last: String::new(), at: (0, Instant::now()), covers: Arc::default(), direction }
    }
    fn picture(&self, art: &ImageSet) -> String {
        let Some(url) = art.pick(640) else { return String::new() };
        let mut held = lock(&self.covers);
        if let Some(n) = held.iter().position(|c| c.0 == url) {
            // The ones that are looked at stay.
            let one = held.remove(n);
            held.push(one.clone());
            return one.1;
        }
        if held.len() >= 8 {
            held.remove(0);
        }
        held.push((url.clone(), String::new()));
        let (covers, jobs) = (self.covers.clone(), self.jobs.clone());
        tokio::spawn(async move {
            let Some(data) = jobs.cover_file(&url).await else {
                // Without a network for a moment, the song isn't left grey to its end.
                tokio::time::sleep(Duration::from_secs(10)).await;
                lock(&covers).retain(|c| c.0 != url);
                return;
            };
            let _ = tokio::task::spawn_blocking(move || {
                let Some(jpeg) = photo::cover(&data, url.contains("ytimg.com/")) else { return };
                // Each has a name of its own, also after the app starts again: Android keeps the
                // ones it read by their names, and would show the picture of another song.
                static TURN: Mutex<(u128, std::collections::VecDeque<PathBuf>)> = Mutex::new((0, std::collections::VecDeque::new()));
                let dir = std::env::temp_dir();
                let path = {
                    let mut turn = lock(&TURN);
                    if turn.0 == 0 {
                        let mut old: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "jpg") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("cover"))).collect();
                        old.sort_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
                        turn.1.extend(old);
                    }
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                    turn.0 = now.max(turn.0 + 1);
                    let path = dir.join(format!("cover{}.jpg", turn.0));
                    turn.1.push_back(path.clone());
                    while turn.1.len() > 24 {
                        if let Some(old) = turn.1.pop_front() {
                            let _ = std::fs::remove_file(old);
                        }
                    }
                    path
                };
                if std::fs::write(&path, jpeg).is_ok() {
                    let mut held = lock(&covers);
                    if let Some(c) = held.iter_mut().find(|c| c.0 == url) {
                        c.1 = path.to_string_lossy().into_owned();
                        drop(held);
                        rust_glass::app::wake();
                        stir();
                    }
                }
            })
            .await;
        });
        String::new()
    }
    /// A song that may come, as its card shows it: whoever presses sees it at once, before
    /// it's here to be heard.
    fn brief(&self, t: &Track) -> serde_json::Value {
        let hearts = self.hearts.iter().find(|h| h.0 == t.uri).map_or((false, false), |h| (h.1, h.2));
        serde_json::json!({
            "from": if crate::youtube::is_youtube(&t.uri) { "youtube" } else if t.uri.starts_with("spotify:") { "spotify" } else { "" },
            "title": t.title, "by": t.artist_names, "album": t.album.as_ref().map_or("", |a| a.name.as_str()),
            "art": self.picture(&t.art), "long": t.duration_ms, "loved": hearts.0, "adored": hearts.1,
        })
    }
    /// The ones that may come next, and the one before.
    fn around(&self, a: &PlayerState) -> (Vec<Track>, Option<Track>) {
        let next = a.upcoming.iter().filter(|u| u.track.narration.is_none()).take(2).map(|u| u.track.clone()).collect();
        (next, self.was.last().cloned())
    }
    fn follow(&mut self, song: &Track) {
        if self.on.as_ref().is_some_and(|t| t.uri == song.uri) {
            return;
        }
        let old = self.on.replace(song.clone());
        if self.was.last().is_some_and(|t| t.uri == song.uri) {
            self.was.pop();
        } else if let Some(old) = old {
            self.was.push(old);
            if self.was.len() > 30 {
                self.was.remove(0);
            }
        }
    }
    pub fn sync(&mut self, a: &PlayerState) -> Result<(), ()> {
        // What was pressed with no app yet is on its way: until it's done, the card is right.
        if lock(&WANTED).is_some() {
            return Ok(());
        }
        let Some(song) = &a.now_playing else {
            return Ok(());
        };
        self.follow(song);
        // With paid data, and while songs are being passed by, only what's sure to be seen comes.
        let ahead = rustify_core::data::next_from(a.position_ms, a.duration_ms) || !rustify_core::data::frugal();
        let (next, back) = if ahead { self.around(a) } else { (Vec::new(), None) };
        let next: Vec<_> = next.iter().map(|t| self.brief(t)).collect();
        let back = back.map(|t| self.brief(&t));
        let on = a.is_on();
        // Where it sounds from, which may be the copy of the other service.
        let heard = if a.opened.is_empty() { &song.uri } else { &a.opened };
        let from = if crate::youtube::is_youtube(heard) { "youtube" } else if heard.starts_with("spotify:") { "spotify" } else { "" };
        let said = serde_json::json!({
            "from": from,
            "title": song.title, "by": song.artist_names, "album": song.album.as_ref().map_or("", |a| a.name.as_str()),
            "art": self.picture(&song.art), "long": a.duration_ms, "playing": on, "loading": a.audio_loading,
            "loved": self.loved, "adored": self.adored, "shuffle": a.shuffle, "magic": a.magic, "picked": a.magic && a.suggested.contains(&song.uri),
            "next": next, "back": back,
            "love": tr("Like"), "mix": tr(if a.magic { "Aleatorio mágico" } else { "Shuffle" }),
            "say_back": tr("Previous"), "say_next": tr("Next"), "say_play": tr("Play"), "say_pause": tr("Pause"),
        });
        let text = said.to_string();
        let since = self.at.1.elapsed();
        let hoped = self.at.0 + if on { since.as_millis() as u64 } else { 0 };
        if text != self.last {
            let mut said = said;
            said["at"] = a.position_ms.into();
            ask("media", &said.to_string());
            self.last = text;
        } else if a.position_ms.abs_diff(hoped) > 1200 || on && since > Duration::from_secs(20) {
            ask("place", &a.position_ms.to_string());
        } else {
            return Ok(());
        }
        self.at = (a.position_ms, Instant::now());
        Ok(())
    }
}

impl Desk {
    pub fn tell_loved(&mut self) {
        let loved = self.audio.now_playing.as_ref().is_some_and(|t| self.saved(&t.uri));
        let adored = loved && self.audio.now_playing.as_ref().is_some_and(|t| self.loved(t));
        if let Some(m) = &mut self.media {
            m.loved = loved;
            m.adored = adored;
        }
        let a = &self.audio;
        let (next, back) = self.media.as_ref().map_or_else(Default::default, |m| m.around(a));
        let hearts = next.iter().chain(&back).map(|t| {
            let on = self.saved(&t.uri);
            (t.uri.clone(), on, on && self.loved(t))
        });
        let hearts: Vec<_> = hearts.collect();
        if let Some(m) = &mut self.media {
            m.hearts = hearts;
        }
    }
    /// What came from outside since the last frame.
    pub fn droid_tick(&mut self, ctx: &mut Context) {
        // The window was opened before the widget's button was done with. If something was put
        // here meanwhile, that is what's wanted.
        if self.v.started {
            *lock(&WANTED) = None;
        } else {
            grant(&self.player);
        }
        if !std::mem::replace(&mut self.v.droid_on, true) {
            self.headset_start();
        }
        self.headset_tick();
        for n in news() {
            match n {
                News::Love => {
                    if let Some(t) = self.audio.now_playing.clone() {
                        self.like(ctx, &t)
                    }
                }
                News::Heart => {
                    if let Some(t) = self.audio.now_playing.clone() {
                        if self.saved(&t.uri) {
                            let on = !self.loved(&t);
                            self.love(ctx, &t, on)
                        } else {
                            self.like(ctx, &t)
                        }
                    }
                }
                News::Mix => self.toggle_shuffle_active(),
                News::Scanned(text) => {
                    self.v.expanded = false;
                    self.pair_link(&text, true)
                }
                News::Link(text) if text.starts_with("rustifyt://pair?") => {
                    self.v.expanded = false;
                    self.pair_link(&text, false)
                }
                News::Link(text) => {
                    // The shortcuts that come out of the icon when it's held.
                    if let Some(to) = text.strip_prefix("rustifyt://") {
                        ctx.set_focus(None);
                        (self.v.expanded, self.v.pane) = (false, Pane::None);
                        match to {
                            "dj" => self.open_dj(),
                            "search" => {
                                self.go(Route::Search(String::new()));
                                self.v.focus_search = true;
                            }
                            "liked" => self.go(Route::item(LIKED)),
                            "shazam" => self.go(Route::Moments),
                            _ => {}
                        }
                    } else if let Some(at) = text.find("https://") {
                        let link = text[at..].split_whitespace().next().unwrap_or_default().to_owned();
                        ctx.set_focus(None);
                        self.v.expanded = false;
                        self.go(Route::link(&link).unwrap_or(Route::Search(link)));
                    }
                }
                News::Voice(h) => self.mic_heard(ctx, h),
                News::Headset(h) => self.headset_said(ctx, h),
                News::Asked => self.headset_start(),
                News::Away => self.save(),
            }
        }
    }
}
