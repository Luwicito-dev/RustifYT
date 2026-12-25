use super::*;

#[cfg(windows)]
use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(windows)]
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

#[cfg(windows)]
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        attr: u32,
        value: *const core::ffi::c_void,
        size: u32,
    ) -> i32;
}

#[cfg(windows)]
pub fn show_minimized(w: &Window) {
    if let Ok(handle) = w.window_handle() {
        if let RawWindowHandle::Win32(raw) = handle.as_raw() {
            unsafe {
                let _ = ShowWindow(HWND(raw.hwnd.get() as _), SW_SHOWMINNOACTIVE);
            }
            return;
        }
    }
    w.set_visible(true);
    w.set_minimized(true);
}

// Native non-client hit tests run before press/move events can be batched
// by the frame limiter. No Rust pointers are retained by the window.
#[cfg(windows)]
pub fn native_frame(w: &Window, enabled: bool) {
    if let Ok(handle) = w.window_handle() {
        if let RawWindowHandle::Win32(raw) = handle.as_raw() {
            let hwnd = HWND(raw.hwnd.get() as _);
            unsafe {
                if enabled {
                    crate::taskbar::attach(hwnd);
                    moving::attach(u32::MAX, raw.hwnd.get());
                    let _ = SetWindowSubclass(hwnd, Some(test_frame), 1, 0);
                    // Windows 11 DWM rounds the borderless window corners.
                    let corner: i32 = 2; // DWMWCP_ROUND
                    let _ = DwmSetWindowAttribute(
                        hwnd.0 as isize,
                        33, // DWMWA_WINDOW_CORNER_PREFERENCE
                        (&corner as *const i32).cast(),
                        std::mem::size_of::<i32>() as u32,
                    );
                } else {
                    let _ = RemoveWindowSubclass(hwnd, Some(test_frame), 1);
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub fn native_frame(_w: &Window, _enabled: bool) {}

static WHOLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether the window fills the screen.
pub fn maximized() -> bool {
    WHOLE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The most that the corners of the window are rounded, in points.
pub const ROUNDEST: f32 = 44.;
/// Gives the window its own corners, from straight at 0 to the roundest at 1, and the thin line
/// around it. One that fills the screen has neither.
pub fn corners(ctx: &mut Context, w: Option<&Window>, round: f32) {
    let Some(w) = w.filter(|_| ctx.see_through) else { return };
    let whole = w.is_maximized() || w.fullscreen().is_some();
    WHOLE.store(whole, std::sync::atomic::Ordering::Relaxed);
    let r = if whole { 0. } else { round * ROUNDEST / ctx.zoom };
    ctx.window_corner = r;
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
        static LAST: AtomicI32 = AtomicI32::new(0);
        // The system's own shape gives the shadow. Where ours is straighter it can't cut it.
        let corner: i32 = if r * ctx.zoom < 8. { 1 } else { 2 };
        if LAST.swap(corner, Relaxed) != corner {
            if let Ok(RawWindowHandle::Win32(raw)) = w.window_handle().map(|h| h.as_raw()) {
                let none: i32 = -2; // DWMWA_COLOR_NONE
                unsafe {
                    let _ = DwmSetWindowAttribute(raw.hwnd.get(), 33, (&corner as *const i32).cast(), 4);
                    let _ = DwmSetWindowAttribute(raw.hwnd.get(), 34, (&none as *const i32).cast(), 4);
                }
            }
        }
    }
    if !whole {
        let a = ctx.screen;
        let id = Id::new("window-edge");
        let layer = ctx.layer(id, Order::Tooltip);
        let mut ui = Ui::new(ctx, layer, id, a);
        ui.painter().stroke_gradient(a, r, 1., Color::white(0.3), Color::white(0.12));
    }
}

/// Edges that resize, for a small window. One that sees through draws its own corners, so
/// the system gives it none, and no line around.
#[cfg(windows)]
pub fn float_frame(w: &Window, key: u32, own: bool) {
    let Ok(handle) = w.window_handle() else { return };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else { return };
    let hwnd = HWND(raw.hwnd.get() as _);
    let corner: i32 = if own { 1 } else { 2 }; // DWMWCP_DONOTROUND, DWMWCP_ROUND
    let line: i32 = if own { -2 } else { -1 }; // DWMWA_COLOR_NONE, DWMWA_COLOR_DEFAULT
    unsafe {
        moving::attach(key, raw.hwnd.get());
        let _ = SetWindowSubclass(hwnd, Some(float_edges), 1, 0);
        let _ = DwmSetWindowAttribute(hwnd.0 as isize, 33, (&corner as *const i32).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd.0 as isize, 34, (&line as *const i32).cast(), 4);
    }
}

#[cfg(not(windows))]
pub fn float_frame(_w: &Window, _key: u32, _own: bool) {}

/// What the window procedure has to know of the style: how large everything is, and where the
/// window's buttons are.
#[cfg(windows)]
static SHAPE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x3f80_0000);
#[cfg(windows)]
pub fn shape(s: &crate::style::Style) {
    let word = (s.buttons as u64) << 32 | s.zoom.to_bits() as u64;
    SHAPE.store(word, std::sync::atomic::Ordering::Relaxed);
}
#[cfg(windows)]
fn shaped() -> (f32, usize) {
    let word = SHAPE.load(std::sync::atomic::Ordering::Relaxed);
    (f32::from_bits(word as u32), (word >> 32) as usize)
}

/// Pointer in points from the corner of the window, and the window's size.
#[cfg(windows)]
unsafe fn pointer_in(hwnd: HWND, lp: LPARAM) -> Option<(f32, f32, f32, f32)> {
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).ok()?;
    let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96. * shaped().0;
    let x = (lp.0 as i16 as i32 - r.left) as f32 / scale;
    let y = ((lp.0 >> 16) as i16 as i32 - r.top) as f32 / scale;
    Some((x, y, (r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale))
}

#[cfg(windows)]
fn edge_at(x: f32, y: f32, w: f32, h: f32, near: f32) -> Option<u32> {
    match (x < near, x > w - near, y < near, y > h - near) {
        (true, _, true, _) => Some(HTTOPLEFT),
        (true, _, _, true) => Some(HTBOTTOMLEFT),
        (_, true, true, _) => Some(HTTOPRIGHT),
        (_, true, _, true) => Some(HTBOTTOMRIGHT),
        (true, _, _, _) => Some(HTLEFT),
        (_, true, _, _) => Some(HTRIGHT),
        (_, _, true, _) => Some(HTTOP),
        (_, _, _, true) => Some(HTBOTTOM),
        _ => None,
    }
}

#[cfg(windows)]
unsafe extern "system" fn float_edges(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(float_edges), id);
    }
    if moving::breathe(hwnd, msg, wp) || moving::message(hwnd, msg, wp, lp) {
        return LRESULT(0);
    }
    if msg == WM_NCHITTEST {
        if let Some(code) = pointer_in(hwnd, lp).and_then(|(x, y, w, h)| edge_at(x, y, w, h, 5.)) {
            return LRESULT(code as isize);
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// The pointer takes a small window. Not with the system's own way, which stops the program
/// until it's let go.
#[cfg(windows)]
pub fn carry(w: &Window) {
    let Ok(handle) = w.window_handle() else { return };
    if let RawWindowHandle::Win32(raw) = handle.as_raw() {
        moving::carry(raw.hwnd.get());
    }
}
#[cfg(not(windows))]
pub fn carry(w: &Window) {
    let _ = w.drag_window();
}
/// Whether the last press moved its window.
pub fn dragged() -> bool {
    #[cfg(windows)]
    return moving::dragged();
    #[cfg(not(windows))]
    false
}
/// Brings a window that can't be seen, behind others or put away, back to the front. False
/// if it was already in sight.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn uncover(w: &Window) -> bool {
    #[cfg(windows)]
    if let Ok(RawWindowHandle::Win32(raw)) = w.window_handle().map(|h| h.as_raw()) {
        use windows::Win32::Foundation::POINT;
        let hwnd = HWND(raw.hwnd.get() as _);
        let seen = unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            // Half of these points in sight are enough to say that it is.
            let points = [(2, 2), (1, 1), (3, 1), (1, 3), (3, 3)];
            let mine = |(x, y): &(i32, i32)| WindowFromPoint(POINT { x: r.left + w * x / 4, y: r.top + h * y / 4 }) == hwnd;
            !IsIconic(hwnd).as_bool() && points.iter().filter(|p| mine(p)).count() >= 3
        };
        if !seen {
            w.set_minimized(false);
            w.focus_window();
            return true;
        }
    }
    false
}
/// From now on it is stretched as a square, or freely again.
pub fn keep_square(_w: &Window, _on: bool) {
    #[cfg(windows)]
    if let Ok(RawWindowHandle::Win32(raw)) = _w.window_handle().map(|h| h.as_raw()) {
        moving::keep_square(raw.hwnd.get(), _on);
    }
}

#[cfg(windows)]
unsafe extern "system" fn test_frame(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if crate::taskbar::message(msg, wp) || moving::breathe(hwnd, msg, wp) {
        return LRESULT(0);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(test_frame), id);
    }
    if msg == WM_NCHITTEST {
        if let Some((x, y, w, h)) = pointer_in(hwnd, lp) {
            if !IsZoomed(hwnd).as_bool() {
                if let Some(code) = edge_at(x, y, w, h, 7.) {
                    return LRESULT(code as isize);
                }
            }
            let drag = match shaped().1 {
                1 => x > 105.,
                2 => x < w - 144.,
                _ => x < w - 105.,
            };
            if y < 36. && drag {
                return LRESULT(HTCAPTION as isize);
            }
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

#[cfg(windows)]
pub fn controls(ctx: &mut Context, w: &Window) {
    if w.fullscreen().is_some() {
        return;
    }
    let a = ctx.screen;
    let id = Id::new("chrome");
    let layer = ctx.layer(id, Order::Bar);
    let kind = look::style().buttons;
    let left = kind == 1;
    let top = sub(a, 6., 6., a.width() - 12., 29.);
    let mut ui = Ui::new(ctx, layer, id, top);
    let x = if left { a.right() - 100. } else { 19. };
    brand::logo(&mut ui, vec2(x + 10., 20.), 20.);
    text(&mut ui, rect(x + 26., 7., 80., 26.), "RustifYT", 13., Weight::Bold, WHITE);
    for (n, (col, label, i)) in [
        (0xffc457, "Minimize window", Icon::Minus),
        (0x58dc8e, "Maximize window", Icon::Expand),
        (0xff6968, "Close window", Icon::Close),
    ]
    .into_iter()
    .enumerate()
    {
        let b = match kind {
            // Close is the outermost on both sides.
            1 => rect(14. + [1., 2., 0.][n] * 29., 7., 26., 26.),
            2 => rect(a.right() - 138. + n as f32 * 46., 0., 46., 32.),
            _ => rect(a.right() - 100. + n as f32 * 29., 7., 26., 26.),
        };
        let (r, t) = hit(&mut ui, label, b, label);
        let d = press(&mut ui, &r);
        let mut p = ui.painter();
        if kind == 2 {
            p.fill(b, 0., if n == 2 { Color::hex(0xe81123).fade(t) } else { Color::white(0.1 * t) });
            p.icon(b.center(), 14. - d, i, WHITE.fade(0.8 + 0.2 * t));
        } else {
            p.fill(b.shrink(6.5 - 2. * t + d), Corner::Capsule, Color::hex(col));
            if t > 0.02 {
                p.icon(b.center(), 12., i, INK.fade(t))
            }
        }
        if r.clicked() {
            match n {
                0 => w.set_minimized(true),
                1 => w.set_maximized(!w.is_maximized()),
                _ => ui
                    .ctx
                    .host_commands
                    .push(rust_glass::context::HostCommand::Close),
            }
        }
    }
}

#[cfg(not(windows))]
pub fn controls(_ctx: &mut Context, _w: &Window) {}
