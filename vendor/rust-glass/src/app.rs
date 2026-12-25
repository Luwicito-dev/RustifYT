//! Window host: event loop, surface, clipboard, input method and the bridge
//! to screen readers. Draws only when something changes; an idle window uses
//! no CPU or GPU time.

use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, KeyCode, NamedKey, PhysicalKey};
use winit::window::Theme as WinitTheme;
use winit::window::{CursorIcon, Window, WindowId};

use crate::color::Color;
use crate::context::{Context, Cursor, HostCommand, Waker};
use crate::geometry::{Rect, vec2};
pub use crate::gpu::{FrameStats, Quality};
use crate::gpu::{Gpu, Renderer};
use crate::input::{Event, Key, Modifiers, TouchPhase};

/// Timings of recent frames, passed to [`App::update`].
///
/// `ui_ms`, `encode_ms`, `interval_ms` and `gpu.gpu_ms` are smoothed over
/// many frames, which suits a readout. To find a hitch, look at [`Self::last`]
/// and [`Self::peak`], or set the environment variable `RUST_GLASS_TRACE` to a
/// file name to have every frame written there.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    /// Time spent in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time spent sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// What the renderer did.
    pub gpu: FrameStats,
    /// Time between frames while animating, in milliseconds.
    pub interval_ms: f32,
    /// The last frame, not smoothed.
    pub last: FrameTimes,
    /// The slowest values of the frames in the last two seconds.
    pub peak: FrameTimes,
}

/// Timings of one frame, or the largest of several. See [`FrameInfo`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimes {
    /// Time in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// GPU time in milliseconds, where the GPU can measure it. The GPU
    /// reports it a frame or two late.
    pub gpu_ms: Option<f32>,
    /// Time since the frame before, in milliseconds. 0 after an idle gap.
    pub interval_ms: f32,
}

impl FrameTimes {
    fn max(self, o: FrameTimes) -> FrameTimes {
        FrameTimes {
            ui_ms: self.ui_ms.max(o.ui_ms),
            encode_ms: self.encode_ms.max(o.encode_ms),
            gpu_ms: match (self.gpu_ms, o.gpu_ms) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
            interval_ms: self.interval_ms.max(o.interval_ms),
        }
    }
}

/// The largest timings of the last two seconds.
#[derive(Default)]
pub(crate) struct Peaks(VecDeque<(f64, FrameTimes)>);

impl Peaks {
    pub(crate) fn add(&mut self, time: f64, t: FrameTimes) -> FrameTimes {
        self.0.push_back((time, t));
        while self.0.front().is_some_and(|(at, _)| time - at > 2.0) {
            self.0.pop_front();
        }
        self.0.iter().fold(FrameTimes::default(), |m, (_, t)| m.max(*t))
    }
}

/// Your application. [`run`] calls it to draw each frame.
pub trait App {
    /// Use native window frames unless the application draws its own.
    fn decorations(&self) -> bool { true }
    /// Minimum time between scheduled frames. None allows display refresh rate.
    fn frame_limit(&self) -> Option<Duration> { None }
    /// Opt in to servicing background work without drawing a minimized window.
    fn minimized_interval(&self) -> Option<Duration> { None }
    /// Service non-visual work at the interval requested above.
    fn minimized_update(&mut self) {}
    /// Process native commands that need UI state while the window is hidden.
    fn minimized_update_with_context(&mut self, _ctx: &mut Context) {
        self.minimized_update();
    }
    /// Retain the host window when native integration needs a live window handle.
    fn host_window(&mut self, window: Arc<Window>) { self.window_created(&window); }
    /// Called once, before the first frame. Load images here.
    fn setup(&mut self, _ctx: &mut Context) {}
    /// Describes the whole interface for this frame. Runs only when something
    /// changed or an animation is running.
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo);
    /// The small windows that should be open besides the main one. They appear
    /// and disappear with this list.
    fn floats(&self) -> Vec<Float> { Vec::new() }
    /// Retain a small window once it exists, before it is shown.
    fn float_window(&mut self, _key: u32, _window: Arc<Window>) {}
    /// Describes the interface of a small window, with a context of its own.
    fn update_float(&mut self, _key: u32, _ctx: &mut Context) {}
    /// The user closed a small window. Leave it out of [`App::floats`].
    fn float_closed(&mut self, _key: u32) {}
    /// Called when a file is dropped on the window.
    fn file_dropped(&mut self, _ctx: &mut Context, _path: &std::path::Path) {}
    /// Called when the user closes the window. Return `false` to keep the
    /// app running, for example after hiding the window with
    /// [`Context::hide_window`] to keep it in the tray.
    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        true
    }
    /// Called once with the window, after it is created and before it is
    /// shown. It gives the platform handle for calls rust-glass does not make
    /// itself, through `winit::raw_window_handle::HasWindowHandle`.
    fn window_created(&mut self, _window: &winit::window::Window) {}
}

/// An image for the window and the task bar, in RGBA order with 8 bits per
/// channel.
#[derive(Clone, Debug)]
pub struct WindowIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels, row by row.
    pub rgba: Vec<u8>,
}

/// A small window without a frame that floats beside the main one.
#[derive(Clone, Debug)]
pub struct Float {
    /// Tells the windows of the app apart.
    pub key: u32,
    /// Window title.
    pub title: String,
    /// Initial size in points.
    pub size: (f32, f32),
    /// Smallest size in points.
    pub min_size: (f32, f32),
    /// Where it was left, in pixels. Ignored when no screen is there now.
    pub at: Option<(i32, i32)>,
    /// Keep it above the windows of other apps. One that isn't has its button in the taskbar,
    /// or nobody could find it once another window covers it.
    pub on_top: bool,
}

/// Settings of the window opened by [`run`].
#[derive(Clone, Debug)]
pub struct Options {
    /// Window title.
    pub title: String,
    /// Initial size in points. The window is made smaller if the screen is.
    pub size: (f32, f32),
    /// Smallest size in points.
    pub min_size: (f32, f32),
    /// Wait for the display refresh before showing a frame.
    pub vsync: bool,
    /// Prefer the integrated GPU on machines with two. With `false` the system
    /// chooses. That is the default on Windows, where the first GPU is usually
    /// the one driving the main display and Settings > Display > Graphics can
    /// change it per app.
    pub low_power: bool,
    /// Show the window once the first frame is ready. With `false` the app
    /// starts hidden and shows it with [`Context::show_window`].
    pub visible: bool,
    /// Show the window in this color while the renderer gets ready, instead
    /// of waiting for the first frame.
    pub early: Option<Color>,
    /// The window has the corners of [`Context::window_corner`](crate::Context::window_corner),
    /// with what is behind it around them.
    pub own_corners: bool,
    /// Icon of the window and the task bar. Windows and X11 only.
    pub icon: Option<WindowIcon>,
    /// For measuring: the window may live outside the main thread, and its pointer is moved with
    /// messages, so that the real one being elsewhere doesn't matter.
    pub scripted: bool,
    /// The title bar follows [`Theme::dark`](crate::Theme::dark): a dark
    /// title bar on a dark theme.
    pub title_bar_follows_theme: bool,
    /// Title bar background for the light and the dark theme. Windows 11
    /// only; elsewhere the system draws the title bar.
    pub title_bar_colors: Option<[Color; 2]>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: "rust-glass".into(),
            size: (1180.0, 780.0),
            min_size: (480.0, 360.0),
            vsync: true,
            low_power: !cfg!(windows),
            visible: true,
            early: None,
            own_corners: false,
            icon: None,
            scripted: false,
            title_bar_follows_theme: true,
            title_bar_colors: None,
        }
    }
}

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub(crate) enum HostEvent {
    Access(accesskit_winit::Event),
    Wake,
    /// From the part of the app that the system runs, such as its keyboard.
    #[cfg(target_os = "android")]
    Input(Event),
}

impl From<accesskit_winit::Event> for HostEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        HostEvent::Access(e)
    }
}

/// What Android does for the window, as winit doesn't.
#[cfg(target_os = "android")]
pub trait System {
    /// Puts text on the clipboard.
    fn copy(&self, text: &str);
    /// The text of the clipboard.
    fn pasted(&self) -> Option<String>;
    /// Opens a web address.
    fn open(&self, url: &str);
    /// Shows the keyboard while a field is being written in.
    fn keyboard(&self, open: bool);
    /// What is before the caret of the field that is written in, when the keyboard didn't write it.
    fn typed(&self, before: &str);
    /// A short tap that is felt.
    fn buzz(&self);
}

#[cfg(target_os = "android")]
static POST: std::sync::OnceLock<EventLoopProxy<HostEvent>> = std::sync::OnceLock::new();

/// Hands the window something that happened outside it. From any thread.
#[cfg(target_os = "android")]
pub fn post(event: Event) {
    if let Some(p) = POST.get() {
        let _ = p.send_event(HostEvent::Input(event));
    }
}

/// Wakes the window. From any thread.
#[cfg(target_os = "android")]
pub fn wake() {
    if let Some(p) = POST.get() {
        let _ = p.send_event(HostEvent::Wake);
    }
}

/// The clipboard, opened when it's first needed.
#[derive(Default)]
struct Clipboard {
    #[cfg(not(target_os = "android"))]
    own: Option<arboard::Clipboard>,
    #[cfg(target_os = "android")]
    system: Option<std::sync::Arc<dyn System>>,
}
impl Clipboard {
    #[cfg(not(target_os = "android"))]
    fn open(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.own.is_none() {
            self.own = arboard::Clipboard::new().ok();
        }
        self.own.as_mut()
    }
    #[cfg(not(target_os = "android"))]
    fn copy(&mut self, s: String) {
        if let Some(cb) = self.open() {
            let _ = cb.set_text(s);
        }
    }
    #[cfg(not(target_os = "android"))]
    fn pasted(&mut self) -> Option<String> {
        self.open()?.get_text().ok()
    }
    #[cfg(target_os = "android")]
    fn copy(&mut self, s: String) {
        if let Some(system) = &self.system {
            system.copy(&s);
        }
    }
    #[cfg(target_os = "android")]
    fn pasted(&mut self) -> Option<String> {
        self.system.as_ref()?.pasted()
    }
}

/// Writes frames to the file named by `RUST_GLASS_TRACE`.
struct Trace {
    out: std::io::BufWriter<std::fs::File>,
    /// First input since the last frame, and what it was.
    input: Option<(Instant, &'static str)>,
}

impl Trace {
    fn open() -> Option<Self> {
        let path = std::env::var_os("RUST_GLASS_TRACE")?;
        match std::fs::File::create(&path) {
            Ok(f) => Some(Trace { out: std::io::BufWriter::new(f), input: None }),
            Err(e) => {
                log::warn!("cannot write the trace to {}: {e}", path.to_string_lossy());
                None
            }
        }
    }
}

/// Adds where the pointer is right now to what is about to be drawn, while something is held:
/// the messages that arrived may be some milliseconds old.
#[cfg(windows)]
fn follow_pointer(window: &Window, zoom: f32, down: bool, events: &mut Vec<Event>) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(p: *mut [i32; 2]) -> i32;
        fn ScreenToClient(hwnd: isize, p: *mut [i32; 2]) -> i32;
    }
    if !down || events.iter().any(|e| !matches!(e, Event::PointerMoved(_))) {
        return;
    }
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(win) = handle.as_raw() else { return };
    let mut p = [0i32; 2];
    // SAFETY: the live window owns the handle, and both calls only write the point.
    let known = unsafe { GetCursorPos(&mut p) != 0 && ScreenToClient(win.hwnd.get(), &mut p) != 0 };
    if known {
        let ppp = window.scale_factor() as f32 * zoom;
        events.push(Event::PointerMoved(vec2(p[0] as f32, p[1] as f32) / ppp));
    }
}
#[cfg(not(windows))]
fn follow_pointer(_: &Window, _: f32, _: bool, _: &mut Vec<Event>) {}

/// Runs one frame of UI code, again when sizes were guessed.
pub(crate) fn run_ui(
    ctx: &mut Context,
    app: &mut dyn App,
    info: &FrameInfo,
    size: crate::geometry::Vec2,
    ppp: f32,
    time: f64,
    events: &[Event],
) {
    ctx.begin_frame(size, ppp, time, events);
    app.update(ctx, info);
    ctx.end_frame();
    let mut tries = 0;
    while ctx.wants_relayout() && tries < 3 {
        tries += 1;
        ctx.begin_frame(size, ppp, time, &[]);
        app.update(ctx, info);
        ctx.end_frame();
    }
    if ctx.wants_relayout() {
        ctx.request_repaint();
    }
}

struct Live {
    window: Arc<Window>,
    gpu: Gpu,
    /// `None` while the system has taken the window away, as Android does behind other apps.
    surface: Option<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    renderer: Option<Renderer>,
    raster: Option<crate::raster::Raster>,
    cursor: Cursor,
    access: accesskit_winit::Adapter,
    /// Caret rectangle given to the input method, `None` while no field has focus.
    ime: Option<Rect>,
}

/// One of [`App::floats`], drawn with the device of the main window.
struct Aside {
    key: u32,
    on_top: bool,
    ctx: Context,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Option<Renderer>,
    raster: Option<crate::raster::Raster>,
    cursor: Cursor,
    events: Vec<Event>,
    redraw: bool,
    last: Instant,
    wake_at: Option<Instant>,
    /// Between two refreshes of its screen.
    refresh: Duration,
}

/// How often the screen where a window is shows something new.
fn refresh_of(window: &Window) -> Duration {
    let hertz = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).unwrap_or(60_000);
    Duration::from_secs_f64(1000.0 / hertz.clamp(30_000, 500_000) as f64)
}

impl Aside {
    fn frame(&mut self, app: &mut dyn App, gpu: &Gpu, start: Instant) {
        self.redraw = false;
        let PhysicalSize { width, height } = self.window.inner_size();
        if width == 0 || height == 0 {
            return;
        }
        if (width, height) != (self.config.width, self.config.height) {
            (self.config.width, self.config.height) = (width, height);
            if self.renderer.is_some() { self.surface.configure(&gpu.device, &self.config); }
        }
        let now = Instant::now();
        self.last = now;
        if let Some(r) = &mut self.renderer { self.ctx.apply_stats(r.poll_stats()); }
        let ppp = self.window.scale_factor() as f32 * self.ctx.zoom;
        let size = vec2(width as f32, height as f32) / ppp;
        let time = (now - start).as_secs_f64();
        let events = std::mem::take(&mut self.events);
        for turn in 0..4 {
            self.ctx.begin_frame(size, ppp, time, if turn == 0 { &events } else { &[] });
            app.update_float(self.key, &mut self.ctx);
            self.ctx.end_frame();
            if !self.ctx.wants_relayout() { break; }
        }
        self.redraw = self.ctx.wants_repaint() || self.ctx.wants_relayout();
        self.wake_at = self.ctx.repaint_deadline().map(|at| start + Duration::from_secs_f64(at.max(0.0)));
        if let Some(renderer) = &mut self.renderer {
            for u in self.ctx.uploads.drain(..) { renderer.upload_image(u); }
            for id in self.ctx.removed_images.drain(..) { renderer.remove_image(id); }
            renderer.upload_atlas(&mut self.ctx.text);
            use wgpu::CurrentSurfaceTexture as C;
            match self.surface.get_current_texture() {
                C::Success(t) | C::Suboptimal(t) => {
                    let view = t.texture.create_view(&Default::default());
                    renderer.render(&self.ctx.paint.data, &view, width, height);
                    self.window.pre_present_notify();
                    gpu.queue.present(t);
                }
                C::Outdated | C::Lost => {
                    self.surface.configure(&gpu.device, &self.config);
                    self.redraw = true;
                }
                _ => {}
            }
        } else if let Some(raster) = &mut self.raster {
            raster.upload(&mut self.ctx);
            #[cfg(windows)]
            {
                let pixels = raster.draw(&self.ctx, width as usize, height as usize);
                self.window.pre_present_notify();
                crate::raster::present(&self.window, pixels, width, height);
            }
        }
        if self.cursor != self.ctx.cursor {
            self.cursor = self.ctx.cursor;
            self.window.set_cursor(cursor_icon(self.cursor));
        }
    }

    /// When to come back, after asking for the frame that is due.
    fn pace(&mut self, limit: Option<Duration>, now: Instant) -> Option<Instant> {
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.redraw = true;
        }
        let mut soon = None;
        if let Some(r) = &self.renderer {
            self.redraw |= r.scene_arrived();
            soon = r.scene_pending().then(|| now + Duration::from_millis(30));
        }
        if !self.redraw {
            return self.wake_at.into_iter().chain(soon).min();
        }
        // The surface does not wait for the screen, so it never holds up the main window.
        let ready = self.last + limit.unwrap_or(self.refresh).max(self.refresh);
        if now < ready {
            return Some(ready);
        }
        self.window.request_redraw();
        None
    }
}

/// One plain frame, before there is a renderer to draw anything else.
fn fill(gpu: &Gpu, surface: &wgpu::Surface<'_>, color: Color) {
    let wgpu::CurrentSurfaceTexture::Success(frame) = surface.get_current_texture() else { return };
    let view = frame.texture.create_view(&Default::default());
    let [r, g, b, _] = color.to_array().map(f64::from);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("early"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    gpu.queue.submit([encoder.finish()]);
    gpu.queue.present(frame);
}

fn cursor_icon(c: Cursor) -> CursorIcon {
    match c {
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::Grab => CursorIcon::Default,
        Cursor::ResizeHorizontal => CursorIcon::EwResize,
        Cursor::ResizeNwse => CursorIcon::NwseResize,
        Cursor::ResizeNesw => CursorIcon::NeswResize,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
    }
}

/// Shortest time between frames that the GPU surface does not pace.
const UNPACED_INTERVAL: Duration = Duration::from_micros(16666);

/// Minimum time between frames. A frame that never reached the GPU surface
/// (software rendering, or a surface with nothing to present to) returns at
/// once, so an uncapped frame rate would spin the event loop. Explicit limits
/// (60/90 fps or Energy saver) are honored even when the surface is unpaced.
fn frame_interval(limit: Option<Duration>, paced: bool) -> Option<Duration> {
    if paced { limit } else { limit.or(Some(UNPACED_INTERVAL)) }
}

#[test]
fn frames_the_surface_does_not_pace_are_limited() {
    let eco = Duration::from_micros(33333);
    let fps90 = Duration::from_micros(11111);
    assert_eq!(frame_interval(None, true), None);
    assert_eq!(frame_interval(Some(eco), true), Some(eco));
    assert_eq!(frame_interval(None, false), Some(UNPACED_INTERVAL));
    assert_eq!(frame_interval(Some(eco), false), Some(eco));
    assert_eq!(frame_interval(Some(fps90), false), Some(fps90));
}

struct Host<A: App> {
    app: A,
    ctx: Context,
    options: Options,
    // Before the main window, whose device they use.
    asides: Vec<Aside>,
    live: Option<Live>,
    proxy: EventLoopProxy<HostEvent>,
    events: Vec<Event>,
    start: Instant,
    last: Instant,
    info: FrameInfo,
    clipboard: Clipboard,
    /// The finger that is followed; the others are left out.
    finger: Option<u64>,
    /// Another one that came while that one was down.
    second: Option<u64>,
    redraw: bool,
    was_animating: bool,
    woken: bool,
    /// The last frame reached the GPU surface, whose present mode paces the next.
    paced: bool,
    error: Option<String>,
    /// When the app asked for a frame with `request_repaint_after`.
    /// Until when the window may still be changing its size: a phone being turned tells of it
    /// before the new size can be drawn, and what was drawn meanwhile would stay stretched.
    turning: Option<Instant>,
    wake_at: Option<Instant>,
    peaks: Peaks,
    trace: Option<Trace>,
    window_dark: Option<bool>,
}

/// Opens a window and runs `app` until the window closes.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
pub fn run(options: Options, app: impl App + 'static) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut el = EventLoop::<HostEvent>::with_user_event();
    #[cfg(windows)]
    if options.scripted {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        el.with_any_thread(true);
    }
    run_on(el, options, app, Clipboard::default())
}

/// [`run`] for Android, with the app that `android_main` gets.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
#[cfg(target_os = "android")]
pub fn run_android(
    options: Options,
    app: impl App + 'static,
    android: winit::platform::android::activity::AndroidApp,
    system: std::sync::Arc<dyn System>,
) -> Result<(), String> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let mut el = EventLoop::<HostEvent>::with_user_event();
    el.with_android_app(android);
    run_on(el, options, app, Clipboard { system: Some(system) })
}

fn run_on(
    mut el: winit::event_loop::EventLoopBuilder<HostEvent>,
    options: Options,
    app: impl App + 'static,
    clipboard: Clipboard,
) -> Result<(), String> {
    let start = Instant::now();
    let el = el.build().map_err(|e| e.to_string())?;
    #[cfg(target_os = "android")]
    let _ = POST.set(el.create_proxy());
    let mut host = Host {
        app,
        ctx: Context::new(),
        options,
        asides: Vec::new(),
        live: None,
        proxy: el.create_proxy(),
        events: Vec::new(),
        start,
        last: Instant::now(),
        info: FrameInfo::default(),
        clipboard,
        finger: None,
        second: None,
        redraw: true,
        was_animating: false,
            woken: false,
        paced: false,
        error: None,
        turning: None,
        wake_at: None,
        peaks: Peaks::default(),
        trace: Trace::open(),
        window_dark: None,
    };
    el.run_app(&mut host).map_err(|e| e.to_string())?;
    match host.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl<A: App> Host<A> {
    fn create(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let o = &self.options;
        let attrs = Window::default_attributes()
            .with_decorations(self.app.decorations())
            .with_title(&o.title)
            .with_inner_size(LogicalSize::new(o.size.0, o.size.1))
            .with_min_inner_size(LogicalSize::new(o.min_size.0, o.min_size.1))
            .with_transparent(o.own_corners)
            // Shown after the first frame, so there is no flash.
            .with_visible(false);
        let attrs = match &o.icon {
            Some(i) => match winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height) {
                Ok(icon) => {
                    #[cfg(windows)]
                    let attrs = {
                        use winit::platform::windows::WindowAttributesExtWindows;
                        // winit sets only ICON_SMALL from with_window_icon; the
                        // taskbar button uses ICON_BIG and needs this as well.
                        // The one inside the program has every size, so it is preferred.
                        use winit::platform::windows::IconExtWindows;
                        let inside = |s: u32| winit::window::Icon::from_resource(1, Some(winit::dpi::PhysicalSize::new(s, s))).ok();
                        attrs
                            .with_window_icon(Some(inside(32).unwrap_or_else(|| icon.clone())))
                            .with_taskbar_icon(Some(inside(256).unwrap_or(icon)))
                    };
                    #[cfg(not(windows))]
                    let attrs = attrs.with_window_icon(Some(icon));
                    attrs
                }
                Err(e) => {
                    log::warn!("window icon: {e}");
                    attrs
                }
            },
            None => attrs,
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let proxy = self.proxy.clone();
        self.ctx.set_waker(Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        })));
        // Must exist before the window is shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        fit_on_screen(&window);
        let open = |instance: wgpu::Instance, software: bool| {
            let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
            let gpu = if software {
                Gpu::new_software(instance, Some(&surface), o.low_power)?
            } else {
                Gpu::new(instance, Some(&surface), o.low_power)?
            };
            Ok::<_, String>((gpu, surface))
        };
        // Prefer the native DX12 stack on Windows, then Vulkan, then WARP.
        // Some third-party Vulkan drivers crash while creating the device even
        // though DX12 works, so DX12 is the safer default.
        let (gpu, surface) = if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            let dx = open(Gpu::instance_for(wgpu::Backends::DX12), false);
            match dx {
                Ok((gpu, surface)) if gpu.adapter.get_info().device_type != wgpu::DeviceType::Cpu => {
                    (gpu, surface)
                }
                dx_soft => {
                    let vk = open(Gpu::instance_for(wgpu::Backends::VULKAN), false);
                    match vk {
                        Ok((gpu, surface))
                            if gpu.adapter.get_info().device_type != wgpu::DeviceType::Cpu =>
                        {
                            (gpu, surface)
                        }
                        vk_soft => dx_soft
                            .ok()
                            .or(vk_soft.ok())
                            .or_else(|| open(Gpu::instance_for(wgpu::Backends::DX12), true).ok())
                            .or_else(|| open(Gpu::instance_for(wgpu::Backends::VULKAN), true).ok())
                            .ok_or_else(|| {
                                "no usable Windows graphics adapter (DX12/Vulkan/WARP failed)"
                                    .to_string()
                            })?,
                    }
                }
            }
        } else {
            match open(Gpu::instance(), false) {
                Ok(gpu) => gpu,
                Err(_) => open(Gpu::instance(), true)?,
            }
        };
        let info = gpu.adapter.get_info();
        self.ctx.paint.software = info.device_type == wgpu::DeviceType::Cpu
            || info.name.contains("Microsoft Basic Render");
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the surface is not supported by the adapter")?;
        config.format = format;
        let cpu = cfg!(windows) && self.ctx.paint.software;
        config.present_mode =
            if o.vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        // On a fast screen the processor and the card work at the same time, or neither would be
        // done before the next refresh. On a slow one, a frame less in line is a whole frame sooner.
        let hertz = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).unwrap_or(60_000);
        config.desired_maximum_frame_latency = if hertz > 100_000 || cfg!(target_os = "android") { 2 } else { 1 };
        let clear = o.own_corners && !cpu && caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied);
        if clear {
            config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
        } else if o.own_corners {
            window.set_transparent(false);
        }
        self.ctx.see_through = clear;
        if !cpu { surface.configure(&gpu.device, &config); }
        if let Some(color) = o.early.filter(|_| !cpu && o.visible) {
            self.app.host_window(window.clone());
            fill(&gpu, &surface, color);
            window.set_visible(true);
        }
        let renderer = (!cpu).then(|| Renderer::new(&gpu, format));
        let raster = cpu.then(crate::raster::Raster::default);
        log::info!("rendering on {}", gpu.describe());
        Ok(Live { window, gpu, surface: Some(surface), config, renderer, raster, cursor: Cursor::Default, access, ime: None })
    }

    fn frame(&mut self) {
        let Some(live) = &mut self.live else { return };
        let Some(surface) = &live.surface else { return };
        let PhysicalSize { width, height } = live.window.inner_size();
        if width == 0 || height == 0 {
            return;
        }
        if (width, height) != (live.config.width, live.config.height) {
            live.config.width = width;
            live.config.height = height;
            if live.raster.is_none() { surface.configure(&live.gpu.device, &live.config); }
        }
        // The screen is waited for before anything is laid out. Afterwards, what was laid out
        // would be as old as the wait: whatever is dragged would trail behind the pointer.
        let ready = live.renderer.as_ref().map(|_| surface.get_current_texture());
        let mut lost = false;
        let ready = ready.and_then(|r| {
            use wgpu::CurrentSurfaceTexture as C;
            match r {
                C::Success(t) => Some(t),
                C::Suboptimal(t) => {
                    // Use it now, reconfigure on the next frame.
                    live.config.width = 0;
                    Some(t)
                }
                C::Outdated | C::Lost => {
                    surface.configure(&live.gpu.device, &live.config);
                    lost = true;
                    None
                }
                _ => None,
            }
        });
        if lost {
            self.redraw = true;
            return;
        }
        if self.trace.is_none() && !self.options.scripted {
            follow_pointer(&live.window, self.ctx.zoom, self.ctx.input.down, &mut self.events);
        }
        let now = Instant::now();
        let mut interval = 0.0;
        if self.was_animating {
            interval = (now - self.last).as_secs_f32() * 1000.0;
            self.info.interval_ms = if self.info.interval_ms == 0.0 {
                interval
            } else {
                self.info.interval_ms * 0.9 + interval * 0.1
            };
        }
        self.last = now;
        self.wake_at = None;
        self.paced = false;

        if let Some(renderer) = &mut live.renderer { self.ctx.apply_stats(renderer.poll_stats()); }
        let zoom = self.ctx.zoom;
        let ppp = live.window.scale_factor() as f32 * zoom;
        let size = vec2(width as f32, height as f32) / ppp;
        let events = std::mem::take(&mut self.events);
        let time = (now - self.start).as_secs_f64();
        run_ui(&mut self.ctx, &mut self.app, &self.info, size, ppp, time, &events);
        if self.ctx.accessibility() {
            let (ctx, title) = (&self.ctx, &self.options.title);
            live.access.update_if_active(|| ctx.access_update(title));
        }
        #[cfg(target_os = "android")]
        if let Some(system) = self.clipboard.system.as_ref() {
            if let Some(before) = self.ctx.ime_told.take() {
                system.typed(&before);
            }
            if std::mem::take(&mut self.ctx.ime_ask) && live.ime.is_some() && self.ctx.ime_area.is_some() {
                system.keyboard(true);
            }
        }
        if live.ime != self.ctx.ime_area {
            #[cfg(target_os = "android")]
            if let Some(system) = self.clipboard.system.as_ref().filter(|_| live.ime.is_some() != self.ctx.ime_area.is_some()) {
                system.keyboard(self.ctx.ime_area.is_some());
            }
            match self.ctx.ime_area {
                _ if cfg!(target_os = "android") => {}
                Some(r) => {
                    if live.ime.is_none() {
                        live.window.set_ime_allowed(true);
                    }
                    live.window.set_ime_cursor_area(
                        LogicalPosition::new(r.min.x * zoom, r.min.y * zoom),
                        LogicalSize::new(r.width().max(1.0) * zoom, r.height().max(1.0) * zoom),
                    );
                }
                None => live.window.set_ime_allowed(false),
            }
            live.ime = self.ctx.ime_area;
        }
        let ui_done = Instant::now();
        let smooth = |old: f32, new: f32| if old == 0.0 { new } else { old * 0.9 + new * 0.1 };
        let ui_ms = (ui_done - now).as_secs_f32() * 1000.0;
        self.info.ui_ms = smooth(self.info.ui_ms, ui_ms);

        if let Some(renderer) = &mut live.renderer {
            for u in self.ctx.uploads.drain(..) {
                renderer.upload_image(u);
            }
            for id in self.ctx.removed_images.drain(..) {
                renderer.remove_image(id);
            }
            renderer.upload_atlas(&mut self.ctx.text);
        } else if let Some(raster)=&mut live.raster {raster.upload(&mut self.ctx); }

        let enc;
        if let Some(renderer) = &mut live.renderer {
            let Some(frame) = ready else {
                // Nothing to draw on, as when it's covered whole.
                self.redraw = !live.window.is_minimized().unwrap_or(false);
                return;
            };
            enc = Instant::now();
            let view = frame.texture.create_view(&Default::default());
            renderer.render(&self.ctx.paint.data, &view, width, height);
            self.info.gpu = renderer.frame_stats;
            live.window.pre_present_notify();
            live.gpu.queue.present(frame);
            self.paced = true;
        } else {
            enc = Instant::now();
            #[cfg(windows)]
            if let Some(raster) = &mut live.raster {
                let pixels = raster.draw(&self.ctx, width as usize, height as usize);
                live.window.pre_present_notify();
                crate::raster::present(&live.window, pixels, width, height);
            }
        }
        let encode_ms = enc.elapsed().as_secs_f32() * 1000.0;
        self.info.encode_ms = smooth(self.info.encode_ms, encode_ms);

        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        if let Some(t) = &mut self.trace {
            let g = &self.info.gpu;
            let gpu = g.gpu_ms_last.map_or("-".into(), |ms| format!("{ms:.2}"));
            let _ = write!(
                t.out,
                "t={time:.3} frame ui {ui_ms:.2} encode {encode_ms:.2} gpu {gpu} interval {interval:.1} ms, \
                 {} passes, {} kpx redrawn, {} kpx captured",
                g.passes,
                g.redrawn_px / 1000,
                g.captured_px / 1000,
            );
            if let Some((at, what)) = t.input.take() {
                let _ = write!(t.out, ", {what} to present {:.1} ms", at.elapsed().as_secs_f32() * 1000.0);
            }
            let _ = writeln!(t.out);
            let _ = t.out.flush();
        }

        if live.cursor != self.ctx.cursor {
            live.cursor = self.ctx.cursor;
            live.window.set_cursor(cursor_icon(live.cursor));
        }
        self.was_animating = self.ctx.wants_repaint();
        self.redraw |= self.was_animating;
        self.wake_at =
            self.ctx.repaint_deadline().map(|at| self.start + Duration::from_secs_f64(at.max(0.0)));
        self.sync_window_theme();
    }

    /// A dark title bar on a dark theme, and the title bar colors of the
    /// options.
    fn sync_window_theme(&mut self) {
        let Some(live) = &self.live else { return };
        let dark = self.ctx.theme.dark;
        if !self.options.title_bar_follows_theme || self.window_dark == Some(dark) {
            return;
        }
        self.window_dark = Some(dark);
        live.window.set_theme(Some(if dark { WinitTheme::Dark } else { WinitTheme::Light }));
        #[cfg(target_os = "windows")]
        if let Some(colors) = self.options.title_bar_colors {
            use winit::platform::windows::{Color as WinColor, WindowExtWindows};
            let c = colors[dark as usize].to_array();
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let background = WinColor::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]));
            live.window.set_title_background_color(Some(background));
            let text = if dark { WinColor::from_rgb(255, 255, 255) } else { WinColor::from_rgb(0, 0, 0) };
            live.window.set_title_text_color(text);
        }
    }

    /// Opens and closes small windows until they match what the app wants.
    fn sync_asides(&mut self, el: &ActiveEventLoop) {
        let wanted = self.app.floats();
        self.asides.retain(|a| wanted.iter().any(|w| w.key == a.key));
        for w in wanted {
            if let Some(a) = self.asides.iter_mut().find(|a| a.key == w.key) {
                if a.on_top != w.on_top {
                    a.on_top = w.on_top;
                    a.window.set_window_level(level(w.on_top));
                    #[cfg(windows)]
                    {
                        use winit::platform::windows::WindowExtWindows;
                        a.window.set_skip_taskbar(w.on_top);
                    }
                }
                continue;
            }
            let key = w.key;
            match self.open_aside(el, w) {
                Ok(a) => self.asides.push(a),
                Err(e) => {
                    log::warn!("small window: {e}");
                    self.app.float_closed(key);
                }
            }
        }
    }

    fn open_aside(&mut self, el: &ActiveEventLoop, w: Float) -> Result<Aside, String> {
        let live = self.live.as_ref().ok_or("no main window")?;
        let attrs = Window::default_attributes()
            .with_decorations(false)
            .with_title(&w.title)
            .with_inner_size(LogicalSize::new(w.size.0, w.size.1))
            .with_min_inner_size(LogicalSize::new(w.min_size.0, w.min_size.1))
            .with_window_level(level(w.on_top))
            .with_visible(false);
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            // Its surface is all there is of it, so what isn't drawn can be seen through.
            let bare = live.renderer.is_some();
            use winit::platform::windows::IconExtWindows;
            let icon = |s: u32| winit::window::Icon::from_resource(1, Some(winit::dpi::PhysicalSize::new(s, s))).ok();
            attrs
                .with_window_icon(icon(32))
                .with_taskbar_icon(icon(256))
                .with_skip_taskbar(w.on_top)
                .with_transparent(bare)
                .with_no_redirection_bitmap(bare)
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let size = window.outer_size();
        // Enough of it must be on a screen to be seen and dragged.
        let seen = |(x, y): (i32, i32)| {
            let (cx, cy) = (x + size.width as i32 / 2, y + 20);
            window.available_monitors().any(|m| {
                let (p, s) = (m.position(), m.size());
                cx >= p.x && cy >= p.y && cx < p.x + s.width as i32 && cy < p.y + s.height as i32
            })
        };
        let at = w.at.filter(|at| seen(*at)).or_else(|| {
            let m = live.window.current_monitor().or_else(|| window.primary_monitor())?;
            let (p, s) = (m.position(), m.size());
            let gap = (24.0 * m.scale_factor()) as i32;
            // The corner above the clock, each a little further from it.
            let (x, y) = (
                p.x + s.width as i32 - size.width as i32 - gap,
                p.y + s.height as i32 - size.height as i32 - gap * 3 - w.key as i32 * gap * 2,
            );
            Some((x.max(p.x), y.max(p.y)))
        });
        if let Some((x, y)) = at {
            window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        let surface = live.gpu.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&live.gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the surface is not supported by the adapter")?;
        config.format = live.config.format;
        config.present_mode = wgpu::PresentMode::AutoNoVsync;
        config.desired_maximum_frame_latency = 1;
        let modes = surface.get_capabilities(&live.gpu.adapter).alpha_modes;
        let clear = modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied);
        if clear { config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied; }
        let cpu = live.renderer.is_none();
        if !cpu { surface.configure(&live.gpu.device, &config); }
        let mut ctx = self.ctx.sibling();
        ctx.see_through = clear && !cpu;
        let proxy = self.proxy.clone();
        ctx.set_waker(Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        })));
        let mut aside = Aside {
            key: w.key,
            on_top: w.on_top,
            ctx,
            surface,
            config,
            renderer: (!cpu).then(|| if clear {
                Renderer::see_through(&live.gpu, live.config.format)
            } else {
                Renderer::new(&live.gpu, live.config.format)
            }),
            raster: cpu.then(crate::raster::Raster::default),
            cursor: Cursor::Default,
            events: Vec::new(),
            redraw: true,
            last: Instant::now(),
            wake_at: None,
            refresh: refresh_of(&window),
            window,
        };
        self.app.float_window(w.key, aside.window.clone());
        aside.frame(&mut self.app, &live.gpu, self.start);
        aside.window.set_visible(true);
        aside.redraw = true;
        Ok(aside)
    }

    fn aside_event(&mut self, i: usize, ev: WindowEvent) {
        let ppp = self.asides[i].window.scale_factor() * self.asides[i].ctx.zoom as f64;
        let a = &mut self.asides[i];
        if let Some(dirty) = translate(&ev, ppp, &mut a.events) {
            a.redraw |= dirty;
            // What a click does there shows here as well.
            self.redraw |= matches!(ev, WindowEvent::MouseInput { .. });
            return;
        }
        match ev {
            WindowEvent::CloseRequested => {
                let key = a.key;
                self.app.float_closed(key);
            }
            WindowEvent::RedrawRequested => {
                if let Some(live) = &self.live { a.frame(&mut self.app, &live.gpu, self.start) }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let Some(k) = key(&event.logical_key, event.physical_key) {
                    a.events.push(if event.repeat { Event::Held(k) } else { Event::Key(k) });
                    a.redraw = true;
                }
            }
            WindowEvent::Focused(f) => {
                a.events.push(Event::Focus(f));
                a.redraw = true;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(false) => {
                a.redraw = true;
                a.refresh = refresh_of(&a.window);
            }
            _ => {}
        }
    }

    fn run_commands(&mut self, el: &ActiveEventLoop) {
        let mut commands = std::mem::take(&mut self.ctx.host_commands);
        for a in &mut self.asides {
            commands.append(&mut a.ctx.host_commands);
        }
        for c in commands {
            match c {
                HostCommand::Copy(s) => self.clipboard.copy(s),
                #[cfg(target_os = "android")]
                HostCommand::OpenUrl(u) => {
                    if let Some(system) = self.clipboard.system.as_ref().filter(|_| u.starts_with("http")) {
                        system.open(&u);
                    }
                }
                #[cfg(not(target_os = "android"))]
                HostCommand::OpenUrl(u) => open_url(&u),
                #[cfg(target_os = "android")]
                HostCommand::Buzz => {
                    if let Some(system) = &self.clipboard.system {
                        system.buzz();
                    }
                }
                #[cfg(not(target_os = "android"))]
                HostCommand::Buzz => {}
                HostCommand::Close => if self.app.close_requested(&mut self.ctx) { el.exit() },
                HostCommand::Hide => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(false);
                    }
                }
                HostCommand::Show => {
                    if let Some(l) = &self.live {
                        l.window.set_visible(true);
                        l.window.set_minimized(false);
                        l.window.focus_window();
                        self.redraw = true;
                    }
                }
            }
        }
    }

}

fn level(on_top: bool) -> winit::window::WindowLevel {
    if on_top { winit::window::WindowLevel::AlwaysOnTop } else { winit::window::WindowLevel::Normal }
}

    fn key(k: &WKey, physical: PhysicalKey) -> Option<Key> {
        Some(match k {
            WKey::Named(n) => match n {
                NamedKey::Enter => Key::Enter,
                NamedKey::BrowserBack | NamedKey::GoBack => return None,
                NamedKey::Escape => Key::Escape,
                NamedKey::Tab => Key::Tab,
                NamedKey::Space => Key::Space,
                NamedKey::Backspace => Key::Backspace,
                NamedKey::Delete => Key::Delete,
                NamedKey::ArrowLeft => Key::Left,
                NamedKey::ArrowRight => Key::Right,
                NamedKey::ArrowUp => Key::Up,
                NamedKey::ArrowDown => Key::Down,
                NamedKey::Home => Key::Home,
                NamedKey::End => Key::End,
                NamedKey::PageUp => Key::PageUp,
                NamedKey::PageDown => Key::PageDown,
                NamedKey::F11 => Key::F11,
                _ => return None,
            },
            WKey::Character(s) => Key::Char(shortcut_letter(s.chars().next()?, physical)),
            _ => return None,
        })
    }

/// Pointer events, the same in every window. `None` for any other, and whether
/// a frame is needed.
fn translate(ev: &WindowEvent, ppp: f64, out: &mut Vec<Event>) -> Option<bool> {
    match ev {
        WindowEvent::CursorMoved { position, .. } => {
            let p = position.to_logical::<f32>(ppp);
            out.push(Event::PointerMoved(vec2(p.x, p.y)));
        }
        WindowEvent::CursorLeft { .. } => out.push(Event::PointerLeft),
        WindowEvent::MouseInput { state, button, .. } => out.push(match (state, button) {
            (ElementState::Pressed, MouseButton::Left) => Event::PointerDown,
            (ElementState::Released, MouseButton::Left) => Event::PointerUp,
            (ElementState::Pressed, MouseButton::Right) => Event::SecondaryDown,
            (ElementState::Pressed, MouseButton::Back) => Event::Back,
            (ElementState::Pressed, MouseButton::Forward) => Event::Forward,
            _ => return Some(false),
        }),
        WindowEvent::MouseWheel { delta, .. } => out.push(Event::Scroll(match delta {
            MouseScrollDelta::LineDelta(x, y) => vec2(*x, *y) * 56.0,
            MouseScrollDelta::PixelDelta(p) => {
                let p = p.to_logical::<f32>(ppp);
                vec2(p.x, p.y)
            }
        })),
        WindowEvent::ModifiersChanged(m) => {
            let s = m.state();
            out.push(Event::Modifiers(Modifiers {
                shift: s.shift_key(),
                ctrl: s.control_key(),
                alt: s.alt_key(),
                command: if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() },
            }));
        }
        _ => return None,
    }
    Some(true)
}

// Preserve logical Latin shortcuts (e.g. AZERTY). With a non-Latin layout
// use the physical letter key for commands only. Text stays in event.text.
fn shortcut_letter(logical: char, physical: PhysicalKey) -> char {
    use KeyCode::*;
    if logical.is_ascii_alphabetic() {
        return logical.to_ascii_lowercase();
    }
    let PhysicalKey::Code(code) = physical else {
        return logical;
    };
    match code {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        _ => logical,
    }
}

#[test]
fn shortcut_letters_follow_non_latin_key_positions() {
    assert_eq!(shortcut_letter('ь', KeyCode::KeyM.into()), 'm');
    assert_eq!(shortcut_letter('А', KeyCode::KeyF.into()), 'f');
    assert_eq!(shortcut_letter('М', KeyCode::KeyV.into()), 'v');
    assert_eq!(shortcut_letter('Q', KeyCode::KeyA.into()), 'q');
}

impl<A: App> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, _: &ActiveEventLoop, ev: HostEvent) {
        use accesskit_winit::WindowEvent as W;
        let ev = match ev {
            HostEvent::Access(ev) => ev,
            HostEvent::Wake => {
                self.woken = true;
                self.redraw = true;
                self.asides.iter_mut().for_each(|a| a.redraw = true);
                return;
            }
            #[cfg(target_os = "android")]
            HostEvent::Input(ev) => {
                self.events.push(ev);
                self.redraw = true;
                return;
            }
        };
        match ev.window_event {
            W::InitialTreeRequested => self.ctx.set_accessibility(true),
            W::ActionRequested(req) => {
                if let Some((id, a)) = crate::accessibility::from_accesskit(&req) {
                    self.events.push(Event::Access(id, a));
                }
            }
            W::AccessibilityDeactivated => self.ctx.set_accessibility(false),
        }
        self.redraw = true;
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        // The system takes the window back as soon as this returns.
        if let Some(l) = &mut self.live {
            l.surface = None;
        }
        self.events.push(Event::Touch(TouchPhase::Cancel, crate::Vec2::ZERO));
        self.events.push(Event::Second(TouchPhase::Cancel, crate::Vec2::ZERO));
        (self.finger, self.second) = (None, None);
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(l) = &mut self.live {
            if l.surface.is_none() {
                match l.gpu.instance.create_surface(l.window.clone()) {
                    Ok(s) => {
                        let size = l.window.inner_size();
                        (l.config.width, l.config.height) = (size.width.max(1), size.height.max(1));
                        s.configure(&l.gpu.device, &l.config);
                        l.surface = Some(s);
                    }
                    Err(e) => log::warn!("the window came back without a surface: {e}"),
                }
                self.redraw = true;
            }
            return;
        }
        match self.create(el) {
            Ok(l) => {
                if self.options.early.is_none() || l.renderer.is_none() || !self.options.visible {
                    self.app.host_window(l.window.clone());
                }
                self.live = Some(l);
                self.app.setup(&mut self.ctx);
                self.frame();
                if let Some(l) = &self.live
                    && self.options.visible
                {
                    l.window.set_visible(true);
                }
                self.redraw = true;
                self.run_commands(el);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        if self.live.as_ref().is_some_and(|l| l.window.id() != id) {
            if let Some(i) = self.asides.iter().position(|a| a.window.id() == id) {
                self.aside_event(i, ev);
                self.run_commands(el);
            }
            return;
        }
        if let Some(l) = &mut self.live {
            l.access.process_event(&l.window, &ev);
        }
        let ppp = self.live.as_ref().map_or(1.0, |l| l.window.scale_factor()) * self.ctx.zoom as f64;
        if self.options.scripted && matches!(ev, WindowEvent::CursorLeft { .. }) {
            return;
        }
        let mut dirty = true;
        let label = match &ev {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => "press",
            WindowEvent::MouseInput { .. } => "release",
            WindowEvent::KeyboardInput { .. } => "key",
            WindowEvent::MouseWheel { .. } => "scroll",
            WindowEvent::CursorMoved { .. } => "move",
            _ => "input",
        };
        if let Some(d) = translate(&ev, ppp, &mut self.events) {
            dirty = d;
        } else { match ev {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(&mut self.ctx) {
                    el.exit();
                    return;
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw = false;
                self.frame();
                dirty = false;
            }
            WindowEvent::Touch(t) => {
                let p = t.location.to_logical::<f32>(ppp);
                use winit::event::TouchPhase as T;
                let phase = match t.phase {
                    T::Started => TouchPhase::Down,
                    T::Moved => TouchPhase::Move,
                    T::Ended => TouchPhase::Up,
                    T::Cancelled => TouchPhase::Cancel,
                };
                let (p, over) = (vec2(p.x, p.y), matches!(t.phase, T::Ended | T::Cancelled));
                if phase == TouchPhase::Down {
                    // One that was left on the screen doesn't take the place of the first.
                    if self.finger.is_none() {
                        self.finger = Some(t.id);
                    } else if self.second.is_none() && self.finger != Some(t.id) {
                        self.second = Some(t.id);
                    }
                }
                if self.finger == Some(t.id) {
                    self.events.push(Event::Touch(phase, p));
                    if over {
                        self.finger = None;
                        if self.second.take().is_some() {
                            self.events.push(Event::Second(TouchPhase::Up, p));
                        }
                    }
                } else if self.second == Some(t.id) {
                    self.events.push(Event::Second(phase, p));
                    if over {
                        self.second = None;
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. }
                if matches!(event.logical_key, WKey::Named(NamedKey::BrowserBack | NamedKey::GoBack)) =>
            {
                // When it's let go, as the system does.
                if event.state == ElementState::Released {
                    self.events.push(Event::Back);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                // A whole chord may arrive between redraws. Use the most
                // recent queued modifiers, not just the previous frame.
                let m = self.events.iter().rev().find_map(|e| match e {
                    Event::Modifiers(m) => Some(*m),
                    _ => None,
                }).unwrap_or(self.ctx.input.modifiers);
                if let Some(k) = key(&event.logical_key, event.physical_key) {
                    if k == Key::Char('v') && m.command {
                        if let Some(t) = self.clipboard.pasted() {
                            self.events.push(Event::Paste(t));
                        }
                    } else {
                        self.events.push(if event.repeat { Event::Held(k) } else { Event::Key(k) });
                    }
                }
                if !m.command
                    && let Some(t) = &event.text
                    && !t.chars().all(char::is_control)
                {
                    self.events.push(Event::Text(t.to_string()));
                }
            }
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.events.push(Event::Preedit(String::new(), None));
                self.events.push(Event::Text(t));
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.events.push(Event::Preedit(t, c)),
            WindowEvent::Ime(Ime::Disabled) => self.events.push(Event::Preedit(String::new(), None)),
            WindowEvent::Focused(f) => self.events.push(Event::Focus(f)),
            WindowEvent::DroppedFile(p) => self.app.file_dropped(&mut self.ctx, &p),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.turning = cfg!(target_os = "android").then(|| Instant::now() + Duration::from_millis(900));
            }
            WindowEvent::Occluded(false) | WindowEvent::ThemeChanged(_) => {}
            _ => dirty = false,
        } }
        self.redraw |= dirty;
        if dirty
            && let Some(t) = &mut self.trace
            && t.input.is_none()
        {
            t.input = Some((Instant::now(), label));
        }
        self.run_commands(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.run_commands(el);
        self.sync_asides(el);
        let now = Instant::now();
        let limit = self.app.frame_limit();
        let soon = self.asides.iter_mut().filter_map(|a| a.pace(limit, now)).min();
        let flow = self.pace(now);
        el.set_control_flow(match (flow, soon) {
            (ControlFlow::WaitUntil(a), Some(b)) => ControlFlow::WaitUntil(a.min(b)),
            (ControlFlow::Wait, Some(b)) => ControlFlow::WaitUntil(b),
            (flow, _) => flow,
        });
    }
}

impl<A: App> Host<A> {
    /// Asks for the next frame of the main window, or tells when it is due.
    fn pace(&mut self, now: Instant) -> ControlFlow {
        let Some(live) = &mut self.live else { return ControlFlow::Wait };
        if let Some(dt) = self.app.minimized_interval()
            && (live.surface.is_none()
                || live.window.is_minimized() == Some(true)
                || live.window.is_visible() == Some(false))
        {
            // Something came: it's seen to at once, though not more than ten times a second.
            let dt = if self.woken { dt.min(Duration::from_millis(100)) } else { dt };
            if now.duration_since(self.last) >= dt {
                self.woken = false;
                self.last = now;
                self.ctx.time = (now - self.start).as_secs_f64();
                self.app.minimized_update_with_context(&mut self.ctx);
            }
            self.was_animating = false;
            self.redraw = true;
            return ControlFlow::WaitUntil(self.last + dt);
        }
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.redraw = true;
        }
        if let Some(until) = self.turning {
            self.redraw = true;
            if now >= until {
                self.turning = None;
            }
        }
        if self.redraw {
            if let Some(dt) = frame_interval(self.app.frame_limit(), self.paced) {
                let ready = self.last + dt;
                if now < ready {
                    return ControlFlow::WaitUntil(ready);
                }
            }
            if cfg!(target_os = "android") {
                // Drawn here: winit doesn't ask for frames in a window that is seen but not in
                // front, such as the small one over other apps.
                self.redraw = false;
                self.frame();
                // Once more around: what is still on its way is looked at when there's nothing to draw.
                return ControlFlow::Poll;
            }
            live.window.request_redraw();
            return ControlFlow::Wait;
        }
        // Nothing to draw, but a backdrop or measurements may still be on their way.
        let mut until = self.wake_at;
        if let Some(renderer) = &live.renderer {
            if renderer.scene_arrived() {
                self.redraw = true;
                live.window.request_redraw();
            } else if renderer.scene_pending() {
                let soon = now + Duration::from_millis(30);
                until = Some(until.map_or(soon, |at| at.min(soon)));
            }
        }
        if let Some(renderer)=&mut live.renderer && renderer.stats_pending() {
            let stats = renderer.poll_stats();
            if self.ctx.apply_stats(stats) {
                self.redraw = cfg!(target_os = "android");
                live.window.request_redraw();
            }
            let soon = now + Duration::from_millis(8);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        match until {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        }
    }
}

/// Center the window on its monitor, smaller if it would not fit.
fn fit_on_screen(window: &Window) {
    let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) else { return };
    let (area, at) = (m.size(), m.position());
    // Room for a taskbar or dock and the title bar.
    let reserve = (96.0 * m.scale_factor()) as u32;
    let size = window.inner_size();
    let w = size.width.min(area.width.saturating_sub(reserve / 4));
    let h = size.height.min(area.height.saturating_sub(reserve));
    if (w, h) != (size.width, size.height) {
        let _ = window.request_inner_size(PhysicalSize::new(w, h));
    }
    let x = at.x + (area.width.saturating_sub(w) / 2) as i32;
    let y = at.y + (area.height.saturating_sub(h + reserve / 2) / 3) as i32;
    window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
}

#[cfg(target_os = "windows")]
fn open_url_windows(u: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let file: Vec<u16> = std::ffi::OsStr::new(u)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if result > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(target_os = "android"))]
fn open_url(u: &str) {
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return;
    }
    #[cfg(target_os = "windows")]
    let r = open_url_windows(u);
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open")
        .arg(u)
        .spawn()
        .map(|_| ());
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open")
        .arg(u)
        .spawn()
        .map(|_| ());
    if let Err(e) = r {
        log::warn!("could not open {u}: {e}");
    }
}
