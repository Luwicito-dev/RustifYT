//! YouTube Music inside RustifYT: search, library and streams, played by the same player.
//!
//! Ported from Aeri (ytm-rs, GPL-3.0-only). Everything runs in this process, on a small
//! runtime of its own that keeps connections warm; see `docs/UNIFICACION.md`.

pub mod backend;
mod buffer;
mod cache;
pub mod convert;
mod innertube;
mod jsc;
mod link;
mod locale;
#[cfg(any(windows, target_os = "macos"))]
pub mod login;
mod media;
pub mod model;
mod proxy;
pub mod text;
mod vault;
mod webmusic;
pub mod ytm;
pub mod ytmapi;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rustify_audio::StreamDecoder;
use rustify_core::AudioCache;
use rustify_core::catalog::Track;

use buffer::{Buffer, Media, Refresh, Whole};
use innertube::{Refused, Want};
use jsc::Script;
use ytmapi::Api;

pub(crate) fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub(crate) fn unix_secs() -> u64 {
    unix_ms() / 1000
}

/// Android hands every new thread the priority of the one that draws. The threads that bring
/// things go back to the normal one, so a long download doesn't take the screen's turn.
pub fn behind_the_screen() {
    #[cfg(target_os = "android")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        // SAFETY: zero is this very thread, and it only changes its own turn.
        unsafe { setpriority(0, 0, 0) };
    }
}

/// What a song's stream is, for the player's quality label.
#[derive(Clone, Copy, Debug)]
pub struct Info {
    pub opus: bool,
    pub kbps: u32,
    pub duration_ms: u64,
}

impl Info {
    pub fn label(&self) -> String {
        format!("{} {} kbps", if self.opus { "Opus" } else { "AAC" }, self.kbps)
    }
}

pub struct Opened {
    pub decoder: StreamDecoder,
    pub info: Info,
}

/// Where a stream comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    /// The signed-in web player: 256 kbps, for Premium accounts.
    Premium,
    /// The anonymous player's file.
    File,
    /// Its HLS segments, on networks where YouTube cuts the file short.
    Hls,
    /// What plays Made for Kids songs.
    Kids,
}

struct Prepared {
    buffer: Buffer,
    starts: Option<Vec<f64>>,
    info: Info,
    itag: u32,
}

struct Song {
    made: Instant,
    /// Asked for before the account or the network's limits changed.
    epoch: u64,
    prepared: tokio::sync::OnceCell<Prepared>,
}

/// Songs kept ready or playing: each is a few MB.
const KEPT: usize = 8;
/// A stream's URL works for about six hours.
const LASTS: Duration = Duration::from_secs(4 * 3600);
/// Blocks fetched of a song only pointed at (about 15 s of it).
const AHEAD: usize = 2;
/// The longest a song waits for Premium's audio to be ready.
const WAIT: Duration = Duration::from_secs(5);

const UNKNOWN: u8 = 0;
const FREE: u8 = 1;
const PREMIUM: u8 = 2;

pub struct Engine {
    rt: tokio::runtime::Runtime,
    api: Api,
    solver: jsc::Solver,
    dir: PathBuf,
    premium: AtomicU8,
    /// The account was asked about in this session. Until then what it was last time holds.
    checked: AtomicBool,
    asking: AtomicBool,
    /// Google signed the session out. What the account has is still known, but there's nothing
    /// it can be asked for until the person signs in again.
    lapsed: AtomicBool,
    /// YouTube refused this network the rest of a file: songs come as HLS segments.
    cut: AtomicBool,
    songs: Mutex<Vec<(String, Arc<Song>)>>,
    /// Songs opened as a free account's because Premium's audio wasn't ready yet.
    rushed: Mutex<Vec<String>>,
    /// Changes with the account and what's known of it.
    revision: AtomicU64,
}

/// The one engine, started on first use.
pub fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let engine = ENGINE.get_or_init(|| Engine::new(rustify_core::user_data::data_dir().join("youtube")));
    STARTED.call_once(|| engine.start());
    engine
}

/// Whether the account can keep music offline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// There's no account.
    Out,
    /// It hasn't answered yet.
    Asking,
    Free,
    Premium,
    /// Its session ended on this device, whatever it has: it has to sign in again.
    Lapsed,
}

impl Engine {
    fn new(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .on_thread_start(behind_the_screen)
            .thread_name("youtube")
            .enable_all()
            .build()
            .expect("youtube runtime");
        let api = Api::new(&dir);
        // Known from the last time, for as long as the service lets music go without asking.
        let lately = dir.join("premium").metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().map_or(true, |e| e < Duration::from_secs(30 * 86_400)));
        let before = if api.account().is_some() && lately { PREMIUM } else { UNKNOWN };
        rustify_core::offline::allow(before == PREMIUM);
        Self {
            rt,
            api,
            solver: jsc::Solver::new(&dir),
            dir,
            premium: AtomicU8::new(before),
            checked: AtomicBool::new(false),
            asking: AtomicBool::new(false),
            lapsed: AtomicBool::new(false),
            cut: AtomicBool::new(false),
            songs: Mutex::default(),
            rushed: Mutex::default(),
            revision: AtomicU64::new(1),
        }
    }

    /// Gets ready ahead of the first search or song, and keeps the session alive.
    fn start(&'static self) {
        // An account that had Premium last time gets its audio ready before anything else.
        if self.is_premium() {
            self.rt.spawn(async { self.solver.warm(&proxy::http(), Script::Web).await.map_err(|e| log::warn!("solver: {e:#}")) });
        }
        self.rt.spawn(async move {
            // Reads the client's version and visitor ID, and opens the first connection.
            let _ = self.api.visitor_data(false).await;
            loop {
                if self.api.account().is_some() {
                    self.api.ensure_visitor().await;
                    match self.api.rotate().await {
                        Err(e) if e.is::<webmusic::Revoked>() => self.lapse(),
                        Err(e) => log::info!("refreshing the YouTube session failed: {e:#}"),
                        Ok(()) => (),
                    }
                    // Answered as nobody meanwhile, or signed out before: it's looked at again.
                    if self.api.take_signed_out() || self.lapsed() {
                        self.checked.store(false, Relaxed);
                    }
                    // One failed answer can't leave the account without its quality for long.
                    for wait in [0, 4, 15, 40] {
                        tokio::time::sleep(Duration::from_secs(wait)).await;
                        if self.checked.load(Relaxed) || self.api.account().is_none() {
                            break;
                        }
                        self.check_premium().await;
                        if self.lapsed() {
                            break;
                        }
                    }
                }
                // Behind other apps the phone isn't woken for it so often.
                let away = cfg!(target_os = "android") && rustify_core::data::is_away();
                tokio::time::sleep(Duration::from_secs(if away { 1200 } else { 300 })).await;
            }
        });
    }

    pub fn api(&self) -> &Api {
        &self.api
    }

    /// Runs `work` on the engine's own runtime, where its connections live. The error is
    /// fit to show.
    pub async fn run<T: Send + 'static>(&self, work: impl Future<Output = anyhow::Result<T>> + Send + 'static) -> Result<T, String> {
        match self.rt.spawn(work).await {
            Ok(r) => r.map_err(|e| format!("{e:#}")),
            Err(e) => Err(e.to_string()),
        }
    }

    // ------------------------------------------------------------------ account

    pub fn signed_in(&self) -> bool {
        self.api.account().is_some()
    }

    pub fn is_premium(&self) -> bool {
        self.premium.load(Relaxed) == PREMIUM && !self.lapsed()
    }

    /// Google signed this session out: the person has to sign in again.
    pub fn lapsed(&self) -> bool {
        self.lapsed.load(Relaxed) && self.signed_in()
    }

    fn lapse(&self) {
        if !self.lapsed.swap(true, Relaxed) {
            log::warn!("the YouTube session is over");
            self.revision.fetch_add(1, Relaxed);
        }
    }

    /// What is known of the account.
    pub fn standing(&self) -> Standing {
        match self.premium.load(Relaxed) {
            _ if !self.signed_in() => Standing::Out,
            _ if self.lapsed() => Standing::Lapsed,
            PREMIUM => Standing::Premium,
            FREE => Standing::Free,
            _ => Standing::Asking,
        }
    }

    /// Asks again what the account has, until there's an answer. One question at a time.
    pub fn recheck(&'static self) {
        if self.standing() == Standing::Premium || self.asking.swap(true, Relaxed) {
            return;
        }
        self.checked.store(false, Relaxed);
        self.rt.spawn(async move {
            for wait in [0, 2, 5, 10, 20, 40, 60, 120] {
                tokio::time::sleep(Duration::from_secs(wait)).await;
                if self.checked.load(Relaxed) || !self.signed_in() {
                    break;
                }
                self.check_premium().await;
                if self.lapsed() {
                    break;
                }
            }
            self.asking.store(false, Relaxed);
        });
    }

    /// Changes with each sign-in, sign-out and what's learned of the account.
    pub fn revision(&self) -> u64 {
        self.revision.load(Relaxed)
    }

    /// The sign-in window's own browser profile.
    pub fn login_profile(&self) -> PathBuf {
        self.dir.join("webview-login")
    }

    /// Signs in with the cookies the sign-in window handed over, once YouTube takes them.
    pub async fn sign_in(&'static self, cookie: String) -> Result<(), String> {
        self.run(async move {
            let session = self.api.session_from_cookie(&cookie).await?;
            anyhow::ensure!(self.api.sign_in(session), "the credential store refused the session");
            self.account_changed();
            self.check_premium().await;
            self.recheck();
            Ok(())
        })
        .await
    }

    /// A new session of the account there is, whose own ended. Another account's isn't taken.
    pub async fn renew(&'static self, cookie: String) -> Result<(), String> {
        self.run(async move {
            let session = self.api.session_from_cookie(&cookie).await?;
            let here = self.api.account().filter(|_| self.lapsed()).ok_or_else(|| anyhow::anyhow!("nothing to renew"))?;
            anyhow::ensure!(here.user.is_some() && here.user == session.user, "it's another account");
            anyhow::ensure!(self.api.sign_in(session.acting_as(&here)), "the credential store refused the session");
            self.account_changed();
            self.check_premium().await;
            self.recheck();
            Ok(())
        })
        .await
    }

    /// The account as it is here, for the person's own phone: it goes sealed over their network.
    pub fn export_account(&self) -> Option<String> {
        serde_json::to_string(&*self.api.account()?).ok()
    }

    /// Takes the account that came from the computer.
    pub async fn import_account(&'static self, account: String) -> Result<(), String> {
        self.run(async move {
            let session: webmusic::Session = serde_json::from_str(&account)?;
            // The same account, signed in here by itself: two devices on one session end up
            // signing each other out, so the copy isn't taken when there's no need.
            if self.is_premium()
                && let Some(here) = self.api.account()
                && here.user.is_some() && here.user == session.user
                && here.premium(&proxy::http()).await.is_ok_and(|p| p.is_some())
            {
                return Ok(());
            }
            anyhow::ensure!(self.api.sign_in(session), "the credential store refused the session");
            self.account_changed();
            self.check_premium().await;
            self.recheck();
            Ok(())
        })
        .await
    }

    /// The sign-in page forgets who was here, so that it asks which account.
    #[cfg(any(windows, target_os = "macos"))]
    pub fn forget_page(&self) {
        login::forget(&self.login_profile());
    }

    pub fn sign_out(&'static self) {
        self.api.sign_out();
        self.account_changed();
        #[cfg(any(windows, target_os = "macos"))]
        self.rt.spawn_blocking(move || login::forget(&self.login_profile()));
    }

    fn account_changed(&self) {
        self.lapsed.store(false, Relaxed);
        self.premium.store(UNKNOWN, Relaxed);
        rustify_core::offline::allow(false);
        self.checked.store(false, Relaxed);
        let _ = std::fs::remove_file(self.dir.join("premium"));
        self.songs.lock().unwrap().clear();
        self.revision.fetch_add(1, Relaxed);
    }

    async fn check_premium(&self) {
        let Some(session) = self.api.account() else { return };
        let mut answer = session.premium(&proxy::http()).await;
        if answer.as_ref().is_err_and(|e| e.is::<ytmapi::NotSignedIn>()) {
            // Its short-lived cookies may be old, which is mended by asking for new ones.
            if !self.api.rotate().await.is_err_and(|e| e.is::<webmusic::Revoked>())
                && let Some(session) = self.api.account()
            {
                answer = session.premium(&proxy::http()).await;
            }
            if answer.as_ref().is_err_and(|e| e.is::<ytmapi::NotSignedIn>()) {
                return self.lapse();
            }
        }
        // The menus say no: what counts is the sound it's given.
        if matches!(answer, Ok(None))
            && let Some(session) = self.api.account()
        {
            match session.hears_best(&proxy::http(), &self.solver).await {
                Ok(true) => answer = Ok(Some(webmusic::PremiumFrom::Music)),
                Ok(false) => (),
                Err(e) => log::info!("couldn't ask for the best sound: {e:#}"),
            }
        }
        match answer {
            Ok(found) => {
                self.lapsed.store(false, Relaxed);
                self.premium.store(if found.is_some() { PREMIUM } else { FREE }, Relaxed);
                rustify_core::offline::allow(found.is_some());
                self.checked.store(true, Relaxed);
                let mark = self.dir.join("premium");
                let _ = if found.is_some() { std::fs::write(mark, "1") } else { std::fs::remove_file(mark) };
                self.revision.fetch_add(1, Relaxed);
                if found.is_some()
                    && let Err(e) = self.solver.warm(&proxy::http(), Script::Web).await
                {
                    log::warn!("high quality isn't ready: {e:#}");
                }
            }
            Err(e) => log::info!("couldn't check for Premium: {e:#}"),
        }
    }

    // ------------------------------------------------------------------ streams

    /// `id`'s entry, new when there's none or it no longer serves.
    fn song(&self, id: &str) -> Arc<Song> {
        let epoch = self.api.epoch();
        let mut songs = self.songs.lock().unwrap();
        if self.solver.ready(Script::Web) {
            // Asked for again, the ones that couldn't wait now get their real sound.
            let mut rushed = self.rushed.lock().unwrap();
            if let Some(at) = rushed.iter().position(|r| r == id) {
                rushed.remove(at);
                songs.retain(|(i, _)| i != id);
            }
        }
        songs.retain(|(_, s)| s.made.elapsed() < LASTS && s.epoch == epoch && !s.prepared.get().is_some_and(|p| p.buffer.failed()));
        let song = match songs.iter().position(|(i, _)| i == id) {
            Some(at) => songs.remove(at).1,
            None => Arc::new(Song { made: Instant::now(), epoch, prepared: Default::default() }),
        };
        songs.push((id.to_owned(), song.clone()));
        let extra = songs.len().saturating_sub(KEPT);
        songs.drain(..extra);
        song
    }

    async fn prepare_now(&'static self, id: &str, cache: &AudioCache) -> anyhow::Result<Arc<Song>> {
        let song = self.song(id);
        song.prepared.get_or_try_init(|| self.fetch(id.to_owned(), cache.clone())).await?;
        Ok(song)
    }

    /// Gets `id` ready to start at once: found and its first seconds fetched, or `whole`.
    pub fn prepare(&'static self, id: &str, whole: bool, cache: &AudioCache) {
        let (id, cache) = (id.to_owned(), cache.clone());
        self.rt.spawn(async move {
            match self.prepare_now(&id, &cache).await {
                Ok(song) if whole => song.prepared.get().unwrap().buffer.fill(),
                Ok(_) => {}
                Err(e) => log::info!("{id}: not ready ahead: {e:#}"),
            }
        });
    }

    /// What's known of how `id` sounds isn't what it's really like: it was opened in a hurry.
    pub fn rushed(&self, id: &str) -> bool {
        self.rushed.lock().unwrap().iter().any(|r| r == id)
    }

    /// What `id`'s audio is, with only its start fetched.
    pub async fn sound(&'static self, id: &str, cache: &AudioCache) -> Result<Info, String> {
        let (id, cache) = (id.to_owned(), cache.clone());
        self.run(async move { Ok(self.prepare_now(&id, &cache).await?.prepared.get().unwrap().info) }).await
    }
    /// `id`'s audio, playable as soon as its first block is here.
    pub async fn open(&'static self, id: &str, cache: &AudioCache) -> Result<Opened, String> {
        let (id, cache) = (id.to_owned(), cache.clone());
        self.run(async move {
            for (other, song) in self.songs.lock().unwrap().iter() {
                if *other != id && let Some(p) = song.prepared.get() {
                    p.buffer.hold(AHEAD);
                }
            }
            let song = self.prepare_now(&id, &cache).await?;
            tokio::task::spawn_blocking(move || {
                let p = song.prepared.get().unwrap();
                p.buffer.fill();
                let decoder = match &p.starts {
                    Some(starts) => media::segments(&p.buffer, starts.clone()),
                    None => media::file(&p.buffer),
                };
                Ok(Opened { decoder: decoder.map_err(anyhow::Error::msg)?, info: p.info })
            })
            .await?
        })
        .await
    }

    /// `id` isn't heard any more: no more of it is fetched unless it's opened again.
    pub fn rest(&self, id: &str) {
        if let Some((_, song)) = self.songs.lock().unwrap().iter().find(|(i, _)| i == id)
            && let Some(p) = song.prepared.get()
        {
            p.buffer.hold(0);
        }
    }
    /// While a better copy of `id` is on its way, `only` what's about to be heard is fetched.
    pub fn enough(&self, id: &str, only: bool) {
        /// Some 45 s, which is what comparing two copies takes.
        const ABOUT: usize = 6;
        if let Some((_, song)) = self.songs.lock().unwrap().iter().find(|(i, _)| i == id)
            && let Some(p) = song.prepared.get()
        {
            if only { p.buffer.hold(ABOUT) } else { p.buffer.fill() }
        }
    }
    /// A light copy of `id`, of about 1 MB, to know how it goes. Nothing else waits for it.
    pub async fn light(&'static self, id: &str) -> Result<StreamDecoder, String> {
        let id = id.to_owned();
        self.run(async move {
            anyhow::ensure!(!self.cut.load(Relaxed), "files come short on this network");
            let http = proxy::http();
            let s = innertube::audio_stream(&http, &id, &self.api.visitor_data(false).await?, Want::Light).await?;
            let buffer = Buffer::start(http, Media::File { url: s.url, size: s.size }, innertube::UA, AHEAD, None, None);
            tokio::task::spawn_blocking(move || {
                buffer.fill();
                media::file(&buffer).map_err(anyhow::Error::msg)
            })
            .await?
        })
        .await
    }

    /// `id` as it's played, to be listened to whole behind another that goes on playing.
    pub async fn aside(&'static self, id: &str, cache: &AudioCache) -> Result<StreamDecoder, String> {
        let (id, cache) = (id.to_owned(), cache.clone());
        self.run(async move {
            let song = self.prepare_now(&id, &cache).await?;
            tokio::task::spawn_blocking(move || {
                let p = song.prepared.get().unwrap();
                p.buffer.fill();
                match &p.starts {
                    Some(starts) => media::segments(&p.buffer, starts.clone()),
                    None => media::file(&p.buffer),
                }
                .map_err(anyhow::Error::msg)
            })
            .await?
        })
        .await
    }

    /// The whole file of `id` as the account's Premium gives it, to be kept offline. `part`
    /// hears how much of it is here, and stops it by answering no.
    pub async fn whole(&'static self, id: &str, cache: &AudioCache, part: impl Fn(f32) -> bool + Send + 'static) -> Result<(u32, u32, Vec<u8>), String> {
        let (id, cache) = (id.to_owned(), cache.clone());
        self.run(async move {
            anyhow::ensure!(self.is_premium(), "downloading is for Premium accounts, with their session alive");
            let uri = format!("{}{id}", convert::TRACK);
            let kept = tokio::task::spawn_blocking({
                let uri = uri.clone();
                move || cache.get(&uri).filter(|(itag, _)| high(*itag))
            });
            if let Some((itag, data)) = kept.await? {
                return Ok((itag, nominal(itag), data));
            }
            self.solver.warm(&proxy::http(), Script::Web).await?;
            let p = self.fetch_from(Source::Premium, &id, &uri, None).await?;
            p.buffer.fill();
            // Not every song has the best one: the best it has is what's kept.
            let (itag, kbps) = (p.itag, p.info.kbps);
            let data = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
                use std::io::Read;
                let mut from = p.buffer.reader();
                let size = symphonia::core::io::MediaSource::byte_len(&from).unwrap_or_default();
                let mut data = Vec::with_capacity(size as usize);
                let mut piece = vec![0; 128 << 10];
                loop {
                    let n = from.read(&mut piece)?;
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&piece[..n]);
                    anyhow::ensure!(part(data.len() as f32 / size.max(1) as f32), "not wanted any more");
                }
                anyhow::ensure!(data.len() as u64 == size && size > 64, "the file came short");
                Ok(data)
            })
            .await??;
            Ok((itag, kbps, data))
        })
        .await
    }

    /// `id` stopped partway: its next [`Engine::open`] starts over, as segments when YouTube
    /// refused the file.
    pub fn stopped(&self, id: &str) {
        let mut songs = self.songs.lock().unwrap();
        if let Some(at) = songs.iter().position(|(i, _)| i == id) {
            let (_, song) = songs.remove(at);
            if song.prepared.get().is_some_and(|p| p.starts.is_none() && p.buffer.refused()) {
                log::warn!("YouTube cuts files short on this network: playing segments");
                self.cut.store(true, Relaxed);
            }
        }
    }

    async fn fetch(&'static self, id: String, cache: AudioCache) -> anyhow::Result<Prepared> {
        let uri = format!("{}{id}", convert::TRACK);
        // The itag it was saved as. A standard one doesn't stand in for Premium's.
        if let Some((itag, data)) = cache.get(&uri)
            && (!self.is_premium() || high(itag) || rustify_core::offline::open(&uri).is_some())
        {
            let size = data.len() as u64;
            let (buffer, opus) = (Buffer::whole(data), matches!(itag, 251 | 774));
            return Ok(Prepared { buffer, starts: None, info: Info { opus, kbps: nominal(itag), duration_ms: 0 }, itag }).inspect(|_| log::debug!("{id}: {size} bytes from disk"));
        }
        let mut last = None;
        let mut ready = self.is_premium() && self.solver.ready(Script::Web);
        if self.is_premium() && !ready {
            // Right after opening the app: the good sound is worth a moment's wait.
            let warm = self.rt.spawn(async { self.solver.warm(&proxy::http(), Script::Web).await.map_err(|e| log::warn!("solver: {e:#}")) });
            let _ = tokio::time::timeout(WAIT, warm).await;
            ready = self.solver.ready(Script::Web);
            if !ready {
                self.rushed.lock().unwrap().push(id.clone());
            }
        }
        let order: &[Source] = match (ready, self.cut.load(Relaxed)) {
            (true, true) => &[Source::Premium, Source::Hls, Source::File, Source::Kids],
            (true, false) => &[Source::Premium, Source::File, Source::Hls, Source::Kids],
            (false, true) => &[Source::Hls, Source::File, Source::Kids],
            (false, false) => &[Source::File, Source::Hls, Source::Kids],
        };
        for &source in order {
            // Only a song the others say isn't there is asked for as one for children.
            if source == Source::Kids && !last.as_ref().is_some_and(unavailable) {
                continue;
            }
            match self.fetch_from(source, &id, &uri, Some(&cache)).await {
                Ok(p) => return Ok(p),
                Err(e) => {
                    log::info!("{id}: {source:?}: {e:#}");
                    // The first answer says why; later ones only that they can't either.
                    if last.is_none() || source == Source::File {
                        last = Some(e);
                    }
                }
            }
        }
        let e = last.unwrap_or_else(|| anyhow::anyhow!("no stream"));
        Err(match e.downcast_ref::<Refused>() {
            Some(r) if r.reason.to_ascii_lowercase().contains("not a bot") => anyhow::anyhow!(tr!("backend-bot-check")),
            Some(r) if r.status == "LOGIN_REQUIRED" && !self.signed_in() => anyhow::anyhow!(tr!("sign-in-to-play")),
            Some(r) if r.status == "LOGIN_REQUIRED" || r.reason.contains("Premium") => anyhow::anyhow!(tr!("needs-premium")),
            _ => e,
        })
    }

    async fn find(&'static self, source: Source, id: &str) -> anyhow::Result<innertube::Stream> {
        let http = proxy::http();
        match source {
            Source::Premium => {
                let session = self.api.account().ok_or_else(|| anyhow::anyhow!("signed out"))?;
                match session.audio_stream(&http, &self.solver, id, Want::Play).await? {
                    webmusic::Audio::YouTube(s) => Ok(s),
                    webmusic::Audio::Feed(_) => anyhow::bail!("a podcast's own file"),
                }
            }
            Source::Kids => innertube::ios_producer_audio_stream(&http, id, &self.api.visitor_data(false).await?).await,
            _ => {
                let first = innertube::audio_stream(&http, id, &self.api.visitor_data(false).await?, Want::Play).await;
                match first {
                    // A stale visitor ID, or a passing failure: once more with a new one.
                    Err(e) if !e.is::<Refused>() => innertube::audio_stream(&http, id, &self.api.visitor_data(true).await?, Want::Play).await,
                    done => done,
                }
            }
        }
    }

    async fn fetch_from(&'static self, source: Source, id: &str, uri: &str, cache: Option<&AudioCache>) -> anyhow::Result<Prepared> {
        let http = proxy::http();
        if source == Source::Hls {
            let s = innertube::hls_audio(&http, id, &self.api.visitor_data(false).await?).await?;
            let (starts, urls) = s.segments.into_iter().unzip();
            let buffer = Buffer::start(http, Media::Segments(urls), innertube::UA, AHEAD, None, None);
            return Ok(Prepared { buffer, starts: Some(starts), info: Info { opus: false, kbps: 128, duration_ms: s.duration_ms }, itag: 234 });
        }
        let s = self.find(source, id).await?;
        let ua = match source {
            Source::Premium => webmusic::UA,
            Source::Kids => innertube::IOS_PRODUCER_UA,
            _ => innertube::UA,
        };
        let (again, size, itag) = (id.to_owned(), s.size, s.itag);
        let refresh: Refresh = Arc::new(move || {
            let id = again.clone();
            Box::pin(async move {
                let s = self.find(source, &id).await?;
                anyhow::ensure!(s.size == size && s.itag == itag, "the stream changed");
                Ok(s.url)
            })
        });
        let whole = cache.map(|cache| {
            let (uri, cache) = (uri.to_owned(), cache.clone());
            Box::new(move |data: Vec<u8>| {
                if let Err(e) = cache.put(&uri, itag, &data) {
                    log::info!("couldn't keep {uri} on disk: {e}");
                }
            }) as Whole
        });
        let bps = s.bitrate.unwrap_or_else(|| s.size * 8000 / s.duration_ms.max(1));
        let info = Info { opus: s.opus, kbps: ((bps + 500) / 1000) as u32, duration_ms: s.duration_ms };
        let buffer = Buffer::start(http, Media::File { url: s.url, size: s.size }, ua, AHEAD, Some(refresh), whole);
        Ok(Prepared { buffer, starts: None, info, itag })
    }

    // ------------------------------------------------------------------ music

    /// Songs that go with `id`, as YouTube Music's radio picks them, itself left out.
    /// The picture of a video, in pieces: when each starts, in seconds, and where it is.
    pub async fn film(&'static self, id: &str, height: u32) -> Result<Vec<(f64, String)>, String> {
        let id = id.to_owned();
        self.run(async move {
            let http = proxy::http();
            innertube::hls_video(&http, &id, &self.api.visitor_data(false).await?, height).await
        })
        .await
    }
    /// One of those pieces.
    pub async fn film_piece(&'static self, url: &str) -> Result<Vec<u8>, String> {
        let url = url.to_owned();
        self.run(async move {
            let r = proxy::http().get(url).header("User-Agent", innertube::UA).timeout(std::time::Duration::from_secs(20)).send().await?.error_for_status()?;
            Ok(r.bytes().await?.to_vec())
        })
        .await
    }
    /// How much each part of a video is replayed; see [`innertube::heat`].
    pub async fn heat(&'static self, id: &str) -> Result<Vec<(u64, f32)>, String> {
        let id = id.to_owned();
        self.run(async move { innertube::heat(&proxy::http(), &id).await }).await
    }
    /// The video of a song among what a search finds: the same recording with the same
    /// length, so that the picture goes with the sound.
    pub async fn videos(&'static self, query: &str) -> Result<Vec<Track>, String> {
        let query = query.to_owned();
        self.run(async move {
            let found = ytm::search_videos(&self.api, &query, false).await?;
            let mut all = convert::tracks(&found);
            // How much it was seen is what tells the good ones apart.
            for t in &mut all {
                t.playcount = found.iter().find(|v| t.uri.ends_with(&v.id)).and_then(|v| v.views.or(v.plays));
            }
            Ok(all)
        })
        .await
    }

    /// Makes a JPEG the cover of one of the account's playlists.
    pub async fn set_photo(&self, list: &str, jpeg: Vec<u8>) -> anyhow::Result<()> {
        let account = self.api.account().ok_or_else(|| anyhow::anyhow!("not signed in"))?;
        let blob = account.upload_playlist_cover(&proxy::http(), list, jpeg).await?;
        ytm::set_playlist_cover(&self.api, list, &blob).await
    }

    pub async fn radio(&'static self, id: &str, limit: usize) -> Result<Vec<Track>, String> {
        self.radio_as(id, limit, self.signed_in()).await
    }

    /// A song's radio as anyone gets it: the account's leans towards what it usually hears,
    /// even far from the song.
    pub async fn plain_radio(&'static self, id: &str, limit: usize) -> Result<Vec<Track>, String> {
        self.radio_as(id, limit, false).await
    }

    async fn radio_as(&'static self, id: &str, limit: usize, auth: bool) -> Result<Vec<Track>, String> {
        let id = id.to_owned();
        self.run(async move {
            let found = ytm::radio(&self.api, &id, None, auth, limit).await?;
            Ok(convert::tracks(&found).into_iter().filter(|t| convert::track_id(&t.uri) != Some(&id)).collect())
        })
        .await
    }

    /// Tells the account's history of a play, as YouTube Music's own player does; its
    /// recommendations learn from it. Keep what it returns while the song plays.
    pub fn listening(&'static self, id: &str) -> Option<Listening> {
        self.api.account()?;
        let (id, epoch) = (id.to_owned(), self.api.epoch());
        let position = Arc::new(AtomicU64::new(0));
        let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
        let at = position.clone();
        self.rt.spawn(async move {
            // Skipped past at once: that one doesn't count.
            if tokio::time::timeout(Duration::from_secs(5), &mut stopped).await.is_ok() {
                return;
            }
            let sts = self.solver.player(&proxy::http(), Script::Web).await.ok().map(|p| p.sts);
            let w = match ytm::report_play(&self.api, &id, sts).await {
                Ok(w) => w,
                Err(e) => return log::info!("couldn't note the play of {id}: {e:#}"),
            };
            let (began, mut from) = (Instant::now(), 0.0);
            let mut schedule = w.flush_at.iter().copied();
            loop {
                let due = schedule.next().map_or_else(|| Duration::from_secs(w.flush_every), |s| Duration::from_secs(s).saturating_sub(began.elapsed()));
                let last = tokio::time::timeout(due, &mut stopped).await.is_ok();
                let to = at.load(Relaxed) as f64 / 1000.0;
                // A jump back or a pause: nothing new was heard.
                if to > from || last {
                    if self.api.epoch() != epoch {
                        return;
                    }
                    let _ = ytm::report_watchtime(&self.api, &w, from.min(to), to, began.elapsed().as_secs_f64(), last).await;
                }
                from = to;
                if last {
                    return;
                }
            }
        });
        Some(Listening { position, _stop: stop })
    }
}

/// A play being noted in the account's history, until dropped.
pub struct Listening {
    position: Arc<AtomicU64>,
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl Listening {
    pub fn at(&self, position_ms: u64) {
        self.position.store(position_ms, Relaxed);
    }
}

/// Premium's streams.
fn high(itag: u32) -> bool {
    matches!(itag, 141 | 774)
}

fn nominal(itag: u32) -> u32 {
    match itag {
        141 | 774 => 256,
        251 => 160,
        139 => 48,
        _ => 128,
    }
}

fn unavailable(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Refused>().is_some_and(|r| matches!(r.status.as_str(), "ERROR" | "UNPLAYABLE"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session that ended says nothing of what the account has: with Premium known, it's still
    /// known after, and nothing is asked with it meanwhile.
    #[test]
    fn an_ended_session_is_not_an_account_without_premium() {
        let dir = std::env::temp_dir().join(format!("rustifyt-lapse-{}", std::process::id()));
        let engine = Engine::new(dir.clone());
        assert_eq!(engine.standing(), Standing::Out);
        engine.lapse();
        // Without an account there's no session to end.
        assert!(!engine.lapsed() && engine.standing() == Standing::Out);
        let account = serde_json::json!({"cookie": "SAPISID=x; __Secure-3PAPISID=x", "session_index": 0});
        engine.api.sign_in_for_tests(serde_json::from_value(account).unwrap());
        engine.premium.store(PREMIUM, Relaxed);
        assert_eq!(engine.standing(), Standing::Lapsed);
        assert!(!engine.is_premium());
        engine.lapsed.store(false, Relaxed);
        assert!(engine.is_premium() && engine.standing() == Standing::Premium);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What the Premium checks hear with this computer's account, whole and with cookies
    /// missing or stale. It prints yes and no, never the account.
    #[test]
    #[ignore = "asks YouTube with this computer's account, only to read"]
    fn what_premium_checks_hear() {
        let api = Api::new(&rustify_core::user_data::data_dir().join("youtube"));
        let session = api.account().expect("signed in");
        let wait = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        for (name, s) in session.worn() {
            println!("{name}: {}", wait.block_on(s.hears(&proxy::http())));
            // Whether a session with its short-lived cookie lost gets a new one by asking.
            if name == "no TS" {
                let got = wait.block_on(s.rotate(&proxy::http()));
                println!("asked for new ones: {:?}", got.as_ref().map(|l| l.iter().filter_map(|c| c.split('=').next()).collect::<Vec<_>>()).map_err(|e| e.to_string()));
                if let Some(fresh) = got.ok().and_then(|l| s.updated(l.iter().map(String::as_str))) {
                    println!("with the new ones: {}", wait.block_on(fresh.hears(&proxy::http())));
                }
            }
        }
    }

    /// Which of this sign-in's channels and accounts has Premium. Yes and no, never who.
    #[test]
    #[ignore = "asks YouTube with this computer's account, only to read"]
    fn who_has_premium() {
        let api = Api::new(&rustify_core::user_data::data_dir().join("youtube"));
        let s = api.account().expect("signed in");
        let wait = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        for (n, c) in wait.block_on(ytm::channels(&api)).unwrap().iter().enumerate() {
            println!("channel {n} brand {}: {}", c.page_id.is_some(), wait.block_on(s.on_channel(c.page_id.clone()).hears(&proxy::http())));
        }
        for n in 0..3 {
            println!("account {n}: {}", wait.block_on(s.at_index(n).hears(&proxy::http())));
        }
        println!("given the best sound: {:?}", wait.block_on(s.hears_best(&proxy::http(), &engine().solver)).map_err(|e| e.to_string()));
        println!("nobody is given it: {:?}", wait.block_on(webmusic::Session::new("SAPISID=x".into(), 0, None).hears_best(&proxy::http(), &engine().solver)).map_err(|e| e.to_string()));
        // Whether the picture the app shows is the account's own now: only told if it's the same.
        if let Ok(shown) = std::env::var("RUSTIFY_FACE") {
            let now = wait.block_on(ytm::account(&api)).unwrap().1.unwrap_or_default();
            println!("account photo is the same: {}", shown == now);
        }
    }

    /// Network: finds, opens and decodes a song, and jumps through it.
    #[test]
    #[ignore = "asks YouTube"]
    fn live_song() {
        let dir = std::env::temp_dir().join(format!("rustifyt-live-{}", std::process::id()));
        let engine: &'static Engine = Box::leak(Box::new(Engine::new(dir.join("youtube"))));
        let cache = AudioCache::new(dir.join("audio"), 64 << 20);
        let wait = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let t = Instant::now();
        let found = wait.block_on(engine.run(async { ytm::search_songs(&engine.api, "Daft Punk Get Lucky", false).await })).unwrap();
        eprintln!("search: {:?}, {} songs, first {:?}", t.elapsed(), found.len(), found[0].title);
        let id = found[0].id.clone();
        for name in ["file", "segments", "disk"] {
            engine.cut.store(name == "segments", Relaxed);
            engine.songs.lock().unwrap().clear();
            let empty = AudioCache::new(dir.join("none"), 64 << 20);
            let t = Instant::now();
            let o = wait.block_on(engine.open(&id, if name == "segments" { &empty } else { &cache })).unwrap();
            eprintln!("{name}: opened in {:?}, {} at {} Hz", t.elapsed(), o.info.label(), o.decoder.sample_rate());
            let audio = o.decoder.decode_all().unwrap();
            let secs = audio.samples.len() as f64 / audio.channels as f64 / audio.sample_rate as f64;
            let loud = audio.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
            eprintln!("{name}: {secs:.2} s decoded in {:?}, peak {loud:.2}", t.elapsed());
            assert!(secs > 200.0 && loud > 0.1);
            std::thread::sleep(Duration::from_millis(300));
        }
        let radio = wait.block_on(engine.radio(&id, 20)).unwrap();
        eprintln!("radio: {} songs", radio.len());
        assert!(radio.len() > 5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
