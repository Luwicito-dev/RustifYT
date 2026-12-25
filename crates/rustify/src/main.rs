#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod artist_modal;
#[cfg(windows)]
mod autostart;
mod brand;
mod chrome;
mod connect;
mod credits;
mod floats;
mod css;
mod dj;
#[cfg(target_os = "android")]
mod droid;
mod equalizer;
mod i18n;
#[cfg(windows)]
mod identity;
mod instance;
mod media;
mod places;
mod model;
mod stage;
mod verse;
use rust_glass::winit::window::{Fullscreen, Window};
#[cfg(any(not(any(windows, target_os = "android")), test))]
mod canvas_codec;
#[cfg(target_os = "android")]
mod film;
mod changes;
mod last;
mod library;
mod shelf;
mod sift;
mod lists;
mod live;
mod kept;
mod ready;
mod look;
mod style;
mod frame;
mod ear;
mod moving;
mod studio;
mod heard;
mod hotkeys;
mod carry;
mod copies;
mod tempo;
mod menus;
mod native;
mod pages;
mod playback;
mod session;
#[cfg(windows)]
mod setup;
mod shell;
#[cfg(test)]
mod smoke;
#[cfg(test)]
mod gallery;
#[cfg(windows)]
mod taskbar;
mod youtube;
mod global_search;
mod home;
mod mix;
mod magic;
mod moments;
mod finder;
mod reel;
mod panels;
mod peaks;
mod stars;
mod pair;
mod phone;
mod headset;
mod photo;
mod facts;
mod find;
mod covers;
mod downloads;
mod others;
mod square;
mod tray;
mod ui_kit;
mod updater;
mod words;
mod worker;

use i18n::{tf, tr};
use model::*;
use rust_glass::{input::Key, prelude::*};
use rustify_core::{
    actions, canvas,
    catalog::*,
    discord, local_files, login, lyrics,
    podcast::{self, ShowPage},
    user_data::{self, Preferences},
    ApiClient, AudioCache, AuthSession, Pathfinder, SpClient, SpotifyError,
};
use rustify_player::{Player, PlayerCommand, PlayerState, RepeatMode, EQ_BANDS, EQ_MAX_DB};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
#[allow(unused_imports)]
use headset::{Ear, Headset, Heard, Mic};
use ui_kit::*;
use worker::{Event, Jobs};

enum Auth {
    Checking,
    Start(&'static str),
    Waiting {
        code: String,
        url: String,
        base: String,
        end: Instant,
    },
    Ready(AuthSession),
    Approved(login::StoredSession),
}
struct Rustify {
    #[cfg(windows)]
    start_minimized: bool,
    window: Option<Arc<Window>>,
    auth: Auth,
    rx: mpsc::Receiver<Auth>,
    task: Option<tokio::task::JoinHandle<()>>,
    desk: Option<Desk>,
    glow: Option<ImageId>,
    login_since: Option<f64>,
    css: css::CssWatcher,
}
/// Whether this is a test: those never open anything outside the program. They count it.
fn stays_in() -> bool {
    #[cfg(test)]
    gallery::OUTSIDE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    cfg!(test)
}
fn signed_out() -> PathBuf {
    user_data::data_dir().join("signed-out")
}
/// Says that the program is used without a Spotify account.
fn guest() -> PathBuf {
    user_data::data_dir().join("without-spotify")
}
impl Rustify {
    fn new() -> Self {
        Self {
            #[cfg(windows)]
            start_minimized: false,
            window: None,
            auth: Auth::Start(tr("Sign in to listen on this device.")),
            rx: mpsc::channel().1,
            task: None,
            desk: None,
            glow: None,
            login_since: None,
            css: css::CssWatcher::new(css::default_css_path()),
        }
    }
    fn poll_auth(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Auth::Ready(s) => {
                    self.desk = Some(Desk::new(s));
                    self.login_since = None;
                    self.auth = Auth::Checking;
                }
                Auth::Approved(s) => {
                    if login::save_stored_session(&s).is_ok() {
                        let _ = std::fs::remove_file(signed_out());
                        let _ = std::fs::remove_file(guest());
                        self.connect(false);
                    } else {
                        self.auth =
                            Auth::Start(tr("Can’t save the session. Check disk permissions."))
                    }
                }
                e => self.auth = e,
            }
        }
    }
    fn sync_tray_visibility(&self) {
        if let Some(w) = &self.window {
            let shown = w.is_visible() != Some(false) && w.is_minimized() != Some(true);
            tray::set_visible(shown);
        }
    }
    fn pump_tray(&mut self) {
        let mut show = false;
        let mut hide = false;
        let mut quit = false;
        while let Some(command) = tray::next() {
            match command {
                tray::Command::Show => show = true,
                tray::Command::Hide => hide = true,
                tray::Command::Quit => quit = true,
                tray::Command::Toggle => {
                    if let Some(d) = self.desk.as_mut() {
                        d.toggle()
                    }
                }
                tray::Command::Next => {
                    if let Some(d) = self.desk.as_mut() {
                        d.skip(1)
                    }
                }
                tray::Command::Previous => {
                    if let Some(d) = self.desk.as_mut() {
                        d.skip(-1)
                    }
                }
            }
        }
        if quit {
            self.shutdown();
            std::process::exit(0);
        }
        if show {
            if let Some(w) = &self.window {
                w.set_visible(true);
                w.set_minimized(false);
                w.focus_window();
                w.request_redraw();
            }
            tray::set_visible(true);
            if let Some(d) = self.desk.as_mut() {
                d.v.transition = Transition::Reveal;
                d.v.transition_at = -1.;
                d.v.entered = -1.;
                d.v.prev_route = None;
                d.v.prev_page = None;
                d.v.loading_done = None;
                d.v.loading_since = None;
            } else {
                self.login_since = None;
            }
        } else if hide {
            if let Some(w) = &self.window {
                w.set_visible(false);
            }
            tray::set_visible(false);
        }
    }
    fn shutdown(&mut self) {
        if let Some(d) = self.desk.as_mut() {
            d.save();
            d.connect.close();
            d.player.stop();
            if let Some(r) = &d.presence {
                r.clear()
            }
        }
        tray::shutdown();
    }
    fn connect(&mut self, device: bool) {
        if let Some(t) = self.task.take() {
            t.abort()
        }
        let (tx, rx) = mpsc::channel();
        self.rx = rx;
        self.auth = Auth::Checking;
        self.task = Some(tokio::spawn(async move {
            let event = if !device {
                match AuthSession::from_default().await {
                    Ok(s) => Auth::Ready(s),
                    Err(_) => Auth::Start(tr("Connect your Spotify account to get started.")),
                }
            } else {
                Self::pair(&tx).await
            };
            let _ = tx.send(event);
        }));
    }
    async fn pair(tx: &mpsc::Sender<Auth>) -> Auth {
        let Ok(d) = login::start_device_login(login::DEFAULT_SCOPES).await else {
            return Auth::Start(tr("Couldn’t request a code. Try again."));
        };
        let end = Instant::now() + Duration::from_secs(d.expires_in.min(3600));
        let _ = tx.send(Auth::Waiting {
            code: d.user_code,
            url: if d.verification_uri_complete.is_empty() {
                d.verification_uri.clone()
            } else {
                d.verification_uri_complete
            },
            base: d.verification_uri,
            end,
        });
        loop {
            tokio::time::sleep(Duration::from_secs(d.interval.clamp(1, 60))).await;
            if Instant::now() >= end {
                break;
            }
            match login::poll_device_token(&d.device_code).await {
                Ok(login::DevicePoll::Pending) => (),
                Ok(login::DevicePoll::Denied) => {
                    return Auth::Start(tr("Request declined. You can try again."))
                }
                Ok(login::DevicePoll::Expired) => break,
                Ok(login::DevicePoll::Approved(mut session)) => {
                    session.username = login::fetch_current_username(&session.access_token).await;
                    return Auth::Approved(session);
                }
                Err(_) => {
                    return Auth::Start(tr("Couldn’t verify this code. Check your connection."))
                }
            }
        }
        Auth::Start(tr("Your code expired. Request a new one."))
    }
    fn login_screen(&mut self, ctx: &mut Context) {
        use updater::{update_primary, update_secondary};
        let t = if ctx.theme.reduce_motion {
            1.
        } else {
            stage::phase(ctx.time, *self.login_since.get_or_insert(ctx.time), 0.36)
        };
        if t < 1. {
            ctx.request_repaint();
        }
        welcome_panel("sign", ctx.screen, t, 0.).show(ctx, |ui| {
            let a = ui.available();
            let w = a.width();
            let (primary, secondary) = welcome_buttons(a);
            match &self.auth {
                Auth::Waiting {
                    code,
                    url,
                    base,
                    end,
                } => {
                    welcome_header(
                        ui,
                        tr("Connect Spotify"),
                        tr("Enter this code on the Spotify pairing page."),
                        t,
                        false,
                    );
                    let side = if w < 420. { 24. } else { 80. };
                    let code_box = sub(a, side, 147., w - 2. * side, 68.);
                    surface(ui, code_box, 21., 0.25);
                    center(ui, code_box.shrink(8.), code, 36., Weight::Bold, accent_color());
                    center(
                        ui,
                        sub(a, 0., 222., w, 26.),
                        base,
                        14.,
                        Weight::Medium,
                        WHITE,
                    );
                    if update_primary(ui, primary, tr("Open in browser"), false, 0., false)
                        && url.starts_with("https://")
                    {
                        ui.ctx
                            .host_commands
                            .push(rust_glass::context::HostCommand::OpenUrl(url.clone()))
                    }
                    let secs = end.saturating_duration_since(Instant::now()).as_secs();
                    center(
                        ui,
                        sub(a, 0., 249., w, 28.),
                        &tf(
                            "Waiting for approval  ·  {time}",
                            &[("time", &format!("{}:{:02}", secs / 60, secs % 60))],
                        ),
                        14.,
                        Weight::Medium,
                        MUTED,
                    );
                    ui.ctx.request_repaint_after(Duration::from_millis(250));
                    if update_secondary(ui, secondary, tr("Cancel"))
                        || ui.ctx.input.take_key(Key::Escape)
                    {
                        if let Some(task) = self.task.take() {
                            task.abort()
                        }
                        self.rx = mpsc::channel().1;
                        self.auth = Auth::Start(tr("Sign in when you’re ready."));
                    }
                }
                Auth::Start(msg) => {
                    welcome_header(ui, tr("Welcome to RustifYT"), msg, t, false);
                    let retry = !signed_out().exists();
                    center(
                        ui,
                        sub(a, 0., 178., w, 32.),
                        tr("Sign in through your browser"),
                        18.,
                        Weight::Semibold,
                        WHITE,
                    );
                    center(
                        ui,
                        sub(a, 0., 213., w, 28.),
                        tr("Use a one-time code to link this device to Spotify."),
                        14.,
                        Weight::Regular,
                        MUTED,
                    );
                    let words = tr("No Spotify? Use only YouTube Music");
                    let wide = ui.ctx.measure(words, 14.5, Weight::Semibold).x + 34.;
                    let other = sub(a, (w - wide) * 0.5, 249., wide, 34.);
                    let (r, h) = hit(ui, "without-spotify", other, words);
                    ui.painter().fill(other, Corner::Capsule, Color::white(0.07 + 0.09 * h));
                    center(ui, other, words, 14.5, Weight::Semibold, WHITE);
                    if r.clicked() {
                        let _ = std::fs::create_dir_all(user_data::data_dir());
                        let _ = std::fs::write(guest(), b"");
                        let mut desk = Desk::new(AuthSession::guest());
                        if !cfg!(test) && !rustify_youtube::engine().signed_in() {
                            desk.youtube_sign_in();
                        }
                        self.desk = Some(desk);
                        self.login_since = None;
                        self.auth = Auth::Checking;
                        return;
                    }
                    // A phone with a computer at hand: everything comes from there.
                    #[cfg(target_os = "android")]
                    {
                        let words = tr("Escanear el código QR de tu PC");
                        let wide = ui.ctx.measure(words, 14.5, Weight::Semibold).x + 34.;
                        let scan = sub(a, (w - wide) * 0.5, 372., wide, 38.);
                        let (r, h) = hit(ui, "scan-first", scan, words);
                        ui.painter().fill(scan, Corner::Capsule, Color::white(0.1 + 0.09 * h));
                        center(ui, scan, words, 14.5, Weight::Semibold, WHITE);
                        if r.clicked() {
                            let _ = std::fs::create_dir_all(user_data::data_dir());
                            let _ = std::fs::write(guest(), b"");
                            self.desk = Some(Desk::new(AuthSession::guest()));
                            self.login_since = None;
                            self.auth = Auth::Checking;
                            droid::ask("scan", "");
                            return;
                        }
                    }
                    // A new computer with the old one at hand: everything comes from there.
                    #[cfg(not(target_os = "android"))]
                    {
                        let words = tr("Traer mis cosas de otra computadora");
                        let wide = ui.ctx.measure(words, 14.5, Weight::Semibold).x + 34.;
                        let bring = sub(a, (w - wide) * 0.5, 372., wide, 38.);
                        let (r, h) = hit(ui, "bring-first", bring, words);
                        ui.painter().fill(bring, Corner::Capsule, Color::white(0.07 + 0.09 * h));
                        center(ui, bring, words, 14.5, Weight::Semibold, WHITE);
                        if r.clicked() {
                            let _ = std::fs::create_dir_all(user_data::data_dir());
                            let _ = std::fs::write(guest(), b"");
                            let mut desk = Desk::new(AuthSession::guest());
                            desk.v.settings_tab = 5;
                            desk.go(Route::Settings);
                            self.desk = Some(desk);
                            self.login_since = None;
                            self.auth = Auth::Checking;
                            return;
                        }
                    }
                    let slot = if retry {
                        primary
                    } else {
                        sub(a, 0., 306., w, 58.)
                    };
                    if update_primary(ui, slot, tr("Sign in with Spotify"), false, 0., false) {
                        self.connect(true)
                    } else if retry && update_secondary(ui, secondary, tr("Retry")) {
                        self.connect(false)
                    }
                }
                _ => {
                    welcome_header(ui, tr("RustifYT"), tr("Connecting to Spotify…"), t, true);
                    ui.in_rect("busy", sub(a, w * 0.5 - 14., 210., 28., 28.), |ui| {
                        ui.spinner();
                    });
                    ui.ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
        });
    }
}
impl App for Rustify {
    fn decorations(&self) -> bool {
        // Windows uses the custom traffic-light title strip; other desktops
        // get their native window decorations for moving/closing the window.
        !cfg!(windows)
    }
    fn minimized_interval(&self) -> Option<Duration> {
        let small = self.desk.as_ref().is_some_and(|d| !d.floats.is_empty());
        // On a phone, away and quiet, it wakes as little as it can.
        let quiet = cfg!(target_os = "android") && !self.desk.as_ref().is_some_and(|d| d.audio.is_on());
        #[cfg(target_os = "android")]
        let quiet = quiet && !droid::lately();
        // Music alone, with nothing about to happen: the player goes on by itself, and this
        // only follows it.
        let steady = cfg!(target_os = "android") && self.desk.as_ref().is_some_and(Desk::steady);
        // A button of the card was pressed: it doesn't wait for the next look.
        #[cfg(target_os = "android")]
        if droid::just() {
            return Some(Duration::from_millis(60));
        }
        Some(Duration::from_millis(if small { 120 } else if quiet { 5000 } else if steady { 1000 } else { 500 }))
    }
    fn floats(&self) -> Vec<rust_glass::Float> {
        self.desk.as_ref().map_or_else(Vec::new, Desk::float_list)
    }
    fn float_window(&mut self, key: u32, window: Arc<Window>) {
        if let Some(d) = &mut self.desk {
            d.float_window(key, window)
        }
    }
    fn update_float(&mut self, key: u32, ctx: &mut Context) {
        if let Some(d) = &mut self.desk {
            d.dress(ctx);
            d.draw_float(key, ctx)
        }
    }
    fn float_closed(&mut self, key: u32) {
        if let Some(d) = &mut self.desk {
            d.close_float(key)
        }
    }
    fn minimized_update_with_context(&mut self, _ctx: &mut Context) {
        self.poll_auth();
        #[cfg(windows)]
        taskbar::sync(self.desk.as_mut(), _ctx);
        self.sync_tray_visibility();
        self.pump_tray();
        if let Some(d) = &mut self.desk {
            let a = d.player.snapshot();
            d.note_last(false);
            // Its hearts show outside the app too.
            #[cfg(target_os = "android")]
            d.tell_loved();
            if let Some(media) = &mut d.media {
                d.v.media_error = media.sync(&a).is_err();
            }
            if d.v.connect_remote.is_empty() {
                d.audio = a;
            }
            if d.floats.is_empty() && !cfg!(target_os = "android") {
                d.sleep_poll(None);
                d.moments_tick();
            } else {
                // The small windows live on what the whole app does.
                if !cfg!(target_os = "android") {
                    d.dress(_ctx);
                }
                d.tick(_ctx);
            }
            d.follow_eq(_ctx.frame);
            d.sync_discord();
            d.sync_tray();
        }
    }
    fn frame_limit(&self) -> Option<Duration> {
        self.desk.as_ref().and_then(|d| {
            if cfg!(target_os = "android") && phone::calm() {
                Some(Duration::from_millis(33))
            } else if d.eco() && !phone::touched() {
                // What saves is how seldom something moves by itself. What does, for the moment
                // that it lasts, is as smooth as ever.
                Some(d.extra.fps_limit.interval().unwrap_or_default().max(Duration::from_micros(if d.v.phone { 16666 } else { 33333 })))
            } else {
                d.extra.fps_limit.interval()
            }
        })
    }
    fn host_window(&mut self, w: Arc<Window>) {
        chrome::native_frame(&w, true);
        tray::init(w.clone());
        tray::set_visible(true);
        #[cfg(windows)]
        if self.start_minimized { chrome::show_minimized(&w); }
        self.css.set_window(w.clone());
        self.window = Some(w)
    }

    fn setup(&mut self, ctx: &mut Context) {
        ctx.theme.dark = true;
        ctx.theme.accent = ACCENT;
        ctx.theme.focus_ring = false;
        ctx.theme.body_size = 15.;
        ctx.theme.glass_tint = 0.22;
        ctx.theme.thick.blur = 32.;
        ctx.theme.regular.blur = 24.;
        ctx.quality = Quality::Reduced;
        self.css.poll();
        css::apply_to_context(ctx, ACCENT);
        self.glow = Some(glow(ctx));
    }
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo) {
        // To find what holds the window: RUSTIFYT_SLOW=20 says every frame over 20 ms.
        static SLOW: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
        let slow = *SLOW.get_or_init(|| std::env::var("RUSTIFYT_SLOW").ok()?.parse().ok());
        let began = Instant::now();
        if slow.is_some_and(|most| info.last.ui_ms + info.last.encode_ms > most) {
            eprintln!("SLOW frame: window {:.1} ms, sent {:.1} ms, at {:.1} s", info.last.ui_ms, info.last.encode_ms, ctx.time);
        }
        ctx.request_repaint_after(Duration::from_millis(if cfg!(target_os = "android") { 1500 } else { 400 }));
        #[cfg(target_os = "android")]
        {
            static TOUCHED: std::sync::Mutex<(f64, bool)> = std::sync::Mutex::new((0., false));
            let mut at = TOUCHED.lock().unwrap_or_else(|e| e.into_inner());
            if ctx.input.pressed || ctx.input.down || ctx.input.released || ctx.touch_moving() {
                at.0 = ctx.time;
            }
            // Left alone, what moves by itself is drawn half as often.
            phone::set_calm(ctx.time - at.0 > 15.);
            // Long enough for what was flung to stop.
            let fast = ctx.time - at.0 < 1.5 && at.0 > 0.;
            phone::set_touched(fast);
            if fast != at.1 {
                at.1 = fast;
                droid::ask("fast", if fast { "1" } else { "" });
            }
        }
        self.sync_tray_visibility();
        self.pump_tray();
        let trayed = began.elapsed().as_secs_f32() * 1000.;
        #[cfg(windows)]
        taskbar::sync(self.desk.as_mut(), ctx);
        let barred = began.elapsed().as_secs_f32() * 1000.;
        // The computer said yes: the phone starts again with its Spotify.
        if pair::spotify_came() {
            let _ = std::fs::remove_file(signed_out());
            let _ = std::fs::remove_file(guest());
            if let Some(mut d) = self.desk.take() {
                d.shutdown(ctx);
                ready::forget();
            }
            self.connect(false);
        }
        self.poll_auth();
        self.css
            .set_enabled(self.desk.as_ref().is_some_and(|d| d.extra.custom_css));
        self.css.poll();
        css::apply_to_context(ctx, ACCENT);
        chrome::corners(ctx, self.window.as_deref(), self.desk.as_ref().map_or(style::WINDOW, |d| d.extra.style.window));
        if let Some(d) = self.desk.as_mut() {
            let ready = began.elapsed().as_secs_f32() * 1000.;
            d.dress(ctx);
            let before = began.elapsed().as_secs_f32() * 1000.;
            d.tick(ctx);
            d.phone_back(ctx);
            let ticked = began.elapsed().as_secs_f32() * 1000.;
            if phone::small() {
                d.phone_small(ctx);
            } else {
                d.shell(ctx, self.glow.unwrap());
            }
            let drawn = began.elapsed().as_secs_f32() * 1000.;
            d.windows(self.window.as_deref());
            if slow.is_some_and(|most| began.elapsed().as_secs_f32() * 1000. > most) {
                let end = began.elapsed().as_secs_f32() * 1000.;
                eprintln!(
                    "SLOW parts: tray {trayed:.1}, taskbar {:.1}, css {:.1}, dress {:.1}, tick {:.1}, drawing {:.1}, windows {:.1} ms",
                    barred - trayed, ready - barred, before - ready, ticked - before, drawn - ticked, end - drawn
                );
            }
            if d.v.logout {
                let _ = std::fs::remove_file(guest());
                if std::fs::write(signed_out(), b"").is_ok() && login::logout().is_ok() {
                    rustify_core::dj::forget();
                    d.shutdown(ctx);
                    ready::forget();
                    self.desk = None;
                    self.auth = Auth::Start(tr("Sign in to listen on this device."));
                } else {
                    d.v.logout = false;
                    let _ = std::fs::remove_file(signed_out());
                    ctx.toast(Some(Icon::Warning), tr("Couldn’t sign out. Try again."))
                }
            }
        } else {
            background(ctx, self.glow.unwrap(), 0x8056fa);
            self.login_screen(ctx)
        }
        if let Some(w) = &self.window {
            chrome::controls(ctx, w)
        }
    }
    fn file_dropped(&mut self, ctx: &mut Context, p: &std::path::Path) {
        if let Some(d) = self.desk.as_mut() {
            if p.is_dir() {
                d.add_folder(p.to_string_lossy().into_owned());
                d.go(Route::Files)
            } else if p.extension().is_some_and(|e|e.eq_ignore_ascii_case("json")) {
                d.import_mix(ctx,p);
            } else {
                d.song_dropped(ctx, p);
            }
        }
    }
    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        let (minimize, restarting) = self
            .desk
            .as_ref()
            .map_or((true, false), |d| {
                (
                    d.extra.close_behavior == CloseBehavior::MinimizeToTray,
                    d.updater.restarting(),
                )
            });
        if !restarting && tray::enabled() && !tray::exiting() && minimize {
            ctx.hide_window();
            tray::set_visible(false);
            return false;
        }
        self.shutdown();
        true
    }
}
fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .on_thread_start(rustify_youtube::behind_the_screen)
        .build()
        .map_err(|e| e.to_string())
}

fn run_app() -> Result<(), String> {
    #[cfg(windows)]
    if let Some(result) = setup::startup() {
        return result;
    }
    #[cfg(windows)]
    identity::claim();
    let handoff = std::env::args_os()
        .skip(1)
        .any(|arg| arg.to_str() == Some("--replace-instance"));
    #[cfg(windows)]
    let startup = autostart::Mode::from_arg(std::env::args_os().nth(1).as_deref().and_then(std::ffi::OsStr::to_str));
    #[cfg(windows)]
    let background = startup != autostart::Mode::Off;
    #[cfg(not(windows))]
    let background = false;
    let instance = match instance::acquire(handoff, background) {
        instance::Start::First(guard) => guard,
        instance::Start::Existing => return Ok(()),
        instance::Start::Stuck => return Err(tr("RustifYT ya está abierto pero no responde. Ciérralo desde el Administrador de tareas y vuelve a abrirlo.").into()),
    };
    #[cfg(windows)]
    places::welcome();
    #[cfg(target_os = "android")]
    let (kept, playing) = droid::kept().map_or((None, None), |k| (Some(k.rt), k.playing));
    #[cfg(not(target_os = "android"))]
    let (kept, playing) = (None, None::<(AuthSession, Player)>);
    let rt = match kept {
        Some(rt) => rt,
        None => runtime()?,
    };
    let _enter = rt.enter();
    let mut app = Rustify::new();
    #[cfg(windows)]
    { app.start_minimized = startup == autostart::Mode::Minimized; }
    // Signing in goes on while the window gets ready.
    if let Some((session, _player)) = playing {
        #[cfg(target_os = "android")]
        droid::lend(_player);
        app.desk = Some(Desk::new(session));
    } else if guest().exists() {
        app.desk = Some(Desk::new(AuthSession::guest()));
    } else if !signed_out().exists() {
        app.connect(false);
    }
    #[cfg(target_os = "android")]
    use droid::run;
    let result = run(
        Options {
            #[cfg(windows)]
            visible: !app.start_minimized,
            title: "RustifYT".into(),
            icon: (!cfg!(target_os = "android")).then(brand::app_icon),
            size: (1340., 844.),
            min_size: (760., 540.),
            early: Some(Color::hex(0x17132a)),
            own_corners: true,
            ..Default::default()
        },
        app,
    );
    drop(instance);
    result
}

/// The program has no console: what breaks is written down in `crash.log`, with no names of
/// songs, accounts or folders of the listener's.
fn note_crashes() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if ONCE.is_completed() {
        return;
    }
    ONCE.call_once(|| ());
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let path = user_data::data_dir().join("crash.log");
        let big = std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024);
        if big {
            let _ = std::fs::remove_file(&path);
        }
        let _ = std::fs::create_dir_all(user_data::data_dir());
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let at = info.location().map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
            // The numbers of a broken range tell which one it was, and nobody's name is in them.
            let said = info.payload().downcast_ref::<String>().filter(|m| m.starts_with("min > max")).map_or("", |m| m);
            let thread = std::thread::current().name().unwrap_or("?").to_owned();
            let _ = writeln!(file, "{} v{} [{thread}] {at} {said}\n{}\n", session::now_ms() / 1000, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        }
        usual(info);
    }));
}

fn report_startup_error(error: &str) {
    let dir = user_data::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("startup-error.log"), format!("{error}\n"));
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let body: Vec<u16> = format!("{}\n\n{error}", tr("RustifYT no pudo abrirse:"))
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let title: Vec<u16> = tr("RustifYT").encode_utf16().chain(Some(0)).collect();
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(body.as_ptr()),
                PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(windows))]
    eprintln!("RustifYT couldn’t start: {error}");
}

#[cfg(not(target_os = "android"))]
fn main() {
    // Google's sign-in page runs as this same program, in a process of its own.
    #[cfg(any(windows, target_os = "macos"))]
    {
        use rustify_youtube::login::{child_main, Site, FLAG};
        let mut args = std::env::args_os().skip(1);
        if args.next().is_some_and(|a| a == FLAG) {
            if let Some(profile) = args.next() {
                rustify_youtube::text::set_spanish(args.next().is_some_and(|l| l == "es"));
                child_main(Site::Google, profile.into());
            }
            return;
        }
    }
    start()
}
fn start() {
    note_crashes();
    let _ = i18n::init_for_launch();
    session::use_proxy();
    if let Err(error) = run_app() {
        report_startup_error(&error);
    }
}

struct Desk {
    #[cfg(windows)]
    startup: Option<(Instant, autostart::Mode)>,
    #[cfg(windows)]
    setup_child: Option<std::process::Child>,
    dj: dj::PanelState,
    dj_access: Option<bool>,
    connect: connect::Receiver,
    media: Option<media::Media>,
    hotkeys: Option<hotkeys::Hotkeys>,
    jobs: Jobs,
    rx: mpsc::Receiver<Event>,
    player: Player,
    audio: Arc<PlayerState>,
    local: Arc<PlayerState>,
    prefs: Preferences,
    extra: Extras,
    presence: Option<discord::DiscordPresence>,
    route: Route,
    pages: Pages,
    loading: HashMap<Route, u64>,
    errors: HashMap<Route, &'static str>,
    serial: u64,
    likes: HashSet<String>,
    pending: Option<changes::Undo>,
    art: Art,
    floats: Vec<floats::Open>,
    movie: playback::Movie,
    updater: updater::Updater,
    news: Option<updater::News>,
    v: View,
}
