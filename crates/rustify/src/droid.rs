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

/// Something was asked for from outside a moment ago: what comes of it is waited for.
pub fn lately() -> bool {
    lock(&ASKED).is_some_and(|at| at.elapsed() < Duration::from_secs(5))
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
        "media" => {
            control(&with);
            // Its card shows what was pressed at once.
            rust_glass::app::wake();
        }
        "cookie" | "photo" | "music" => {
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
    last: String,
    at: (u64, Instant),
    /// The cover's address, and the file Android reads it from.
    cover: Arc<Mutex<(String, String)>>,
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
        Self { jobs, loved: false, adored: false, last: String::new(), at: (0, Instant::now()), cover: Arc::default(), direction }
    }
    fn picture(&self, art: &ImageSet) -> String {
        let Some(url) = art.pick(640) else { return String::new() };
        let mut held = lock(&self.cover);
        if held.0 == url {
            return held.1.clone();
        }
        *held = (url.clone(), String::new());
        let (cover, jobs) = (self.cover.clone(), self.jobs.clone());
        tokio::spawn(async move {
            let Some(data) = jobs.cover_file(&url).await else {
                // Without a network for a moment, the song isn't left grey to its end.
                tokio::time::sleep(Duration::from_secs(10)).await;
                let mut held = lock(&cover);
                if held.0 == url {
                    held.0.clear();
                }
                return;
            };
            let _ = tokio::task::spawn_blocking(move || {
                let Some(jpeg) = photo::cover(&data, url.contains("ytimg.com/")) else { return };
                // In turns, so the one that's being read isn't written.
                static TURN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let turn = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 24;
                let path = std::env::temp_dir().join(format!("cover{turn}.jpg"));
                if std::fs::write(&path, jpeg).is_ok() {
                    let mut held = lock(&cover);
                    if held.0 == url {
                        held.1 = path.to_string_lossy().into_owned();
                        rust_glass::app::wake();
                    }
                }
            })
            .await;
        });
        String::new()
    }
    pub fn sync(&mut self, a: &PlayerState) -> Result<(), ()> {
        let Some(song) = &a.now_playing else {
            return Ok(());
        };
        let on = a.is_on();
        // Where it sounds from, which may be the copy of the other service.
        let heard = if a.opened.is_empty() { &song.uri } else { &a.opened };
        let from = if crate::youtube::is_youtube(heard) { "youtube" } else if heard.starts_with("spotify:") { "spotify" } else { "" };
        let said = serde_json::json!({
            "from": from,
            "title": song.title, "by": song.artist_names, "album": song.album.as_ref().map_or("", |a| a.name.as_str()),
            "art": self.picture(&song.art), "long": a.duration_ms, "playing": on, "loading": a.audio_loading,
            "loved": self.loved, "adored": self.adored, "shuffle": a.shuffle, "magic": a.magic, "picked": a.magic && a.suggested.contains(&song.uri),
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
    }
    /// What came from outside since the last frame.
    pub fn droid_tick(&mut self, ctx: &mut Context) {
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
