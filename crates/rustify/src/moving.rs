//! Windows being moved. The system stops the program while it moves or stretches one, so here
//! the small ones go with the pointer by their own hand, and what the system still moves keeps
//! being drawn meanwhile. Each small window is on its own: none sticks to another.
#[cfg(windows)]
pub use system::{attach, breathe, carry, dragged, keep_square, message};
#[cfg(all(test, windows))]
pub use system::POINTER;
#[cfg(windows)]
mod system {
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Mutex;
    use windows::Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{RedrawWindow, RDW_INTERNALPAINT},
        UI::WindowsAndMessaging::*,
    };

    /// The windows there are, with their key. The mini player is the first.
    static ALL: Mutex<Vec<(u32, isize)>> = Mutex::new(Vec::new());
    static HAND: Mutex<Hand> = Mutex::new(Hand { hwnd: 0, grip: (0, 0), carries: false, from: (0, 0), far: 0 });
    /// The window that is as tall as it is wide, if there's one.
    static SQUARE: AtomicIsize = AtomicIsize::new(0);
    const MINI: u32 = 0;
    const TIMER: usize = 0x5259;
    /// The button, down on one of them.
    struct Hand {
        hwnd: isize,
        /// From the corner of the window to the pointer.
        grip: (i32, i32),
        carries: bool,
        /// Where it went down, and how far from there it has been.
        from: (i32, i32),
        far: i32,
    }

    #[cfg(test)]
    pub static POINTER: Mutex<Option<(i32, i32)>> = Mutex::new(None);
    fn pointer() -> Option<(i32, i32)> {
        #[cfg(test)]
        if let Some(p) = *POINTER.lock().unwrap() {
            return Some(p);
        }
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.ok()?;
        Some((p.x, p.y))
    }
    pub fn attach(key: u32, h: isize) {
        let mut all = ALL.lock().unwrap();
        all.retain(|a| a.0 != key && a.1 != h);
        all.push((key, h));
    }
    /// The button that is down takes the window. Nothing if it's up by now.
    pub fn carry(h: isize) {
        let mut hand = HAND.lock().unwrap();
        hand.carries = hand.hwnd == h;
    }
    /// Looks at what the system says to a small window. True if there is nothing more to do.
    pub fn message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
        let me = hwnd.0 as isize;
        match msg {
            WM_NCDESTROY => {
                ALL.lock().unwrap().retain(|a| a.1 != me);
                HAND.lock().unwrap().hwnd = 0;
            }
            WM_LBUTTONDOWN => {
                let mut r = RECT::default();
                if let (Some(p), Ok(())) = (pointer(), unsafe { GetWindowRect(hwnd, &mut r) }) {
                    *HAND.lock().unwrap() = Hand { hwnd: me, grip: (p.0 - r.left, p.1 - r.top), carries: false, from: p, far: 0 };
                }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                note(me);
                go(me);
                let mut hand = HAND.lock().unwrap();
                (hand.hwnd, hand.carries) = (0, false);
            }
            WM_MOUSEMOVE => {
                note(me);
                return go(me);
            }
            WM_SIZING if SQUARE.load(Ordering::Relaxed) == me => {
                square(unsafe { &mut *(lp.0 as *mut RECT) }, wp.0 as u32);
                return true;
            }
            // The mini player rests on the others, whichever was touched last.
            WM_WINDOWPOSCHANGED => {
                let raised = unsafe { !(*(lp.0 as *const WINDOWPOS)).flags.contains(SWP_NOZORDER) };
                let mini = ALL.lock().unwrap().iter().find(|a| a.0 == MINI).map(|a| a.1);
                if let Some(mini) = mini.filter(|m| raised && *m != me) {
                    let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
                    unsafe {
                        let _ = SetWindowPos(HWND(mini as _), Some(HWND_TOP), 0, 0, 0, 0, still);
                    }
                }
            }
            _ => {}
        }
        false
    }
    pub fn keep_square(h: isize, on: bool) {
        if on {
            SQUARE.store(h, Ordering::Relaxed);
        } else {
            let _ = SQUARE.compare_exchange(h, 0, Ordering::Relaxed, Ordering::Relaxed);
        }
    }
    /// Whether the last press took its window somewhere, so it wasn't a click.
    pub fn dragged() -> bool {
        HAND.lock().unwrap().far > 5
    }
    fn note(me: isize) {
        let mut hand = HAND.lock().unwrap();
        if let Some(p) = pointer().filter(|_| hand.hwnd == me) {
            hand.far = hand.far.max((p.0 - hand.from.0).abs()).max((p.1 - hand.from.1).abs());
        }
    }
    /// The size being given to a window, as a square. What isn't pulled stays where it is.
    fn square(r: &mut RECT, side: u32) {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let long = match side {
            WMSZ_LEFT | WMSZ_RIGHT => w,
            WMSZ_TOP | WMSZ_BOTTOM => h,
            _ => w.max(h),
        };
        if matches!(side, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
            r.left = r.right - long;
        } else {
            r.right = r.left + long;
        }
        if matches!(side, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
            r.top = r.bottom - long;
        } else {
            r.bottom = r.top + long;
        }
    }
    /// Puts the window that is carried under the pointer.
    fn go(me: isize) -> bool {
        // Out of the lock: moving a window sends messages before it returns.
        let grip = {
            let hand = HAND.lock().unwrap();
            if hand.hwnd != me || !hand.carries {
                return false;
            }
            hand.grip
        };
        if let Some(p) = pointer() {
            let still = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            unsafe {
                let _ = SetWindowPos(HWND(me as _), None, p.0 - grip.0, p.1 - grip.1, 0, 0, still);
            }
        }
        true
    }
    /// While the system moves or stretches a window, all of them are still drawn.
    pub fn breathe(hwnd: HWND, msg: u32, wp: WPARAM) -> bool {
        unsafe {
            match msg {
                WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
                    SetTimer(Some(hwnd), TIMER, USER_TIMER_MINIMUM, None);
                }
                WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
                    let _ = KillTimer(Some(hwnd), TIMER);
                }
                WM_TIMER if wp.0 == TIMER => {
                    let all = ALL.lock().unwrap().clone();
                    for (_, h) in all {
                        let _ = RedrawWindow(Some(HWND(h as _)), None, None, RDW_INTERNALPAINT);
                    }
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::core::w;
        #[test]
        fn a_small_window_goes_alone_with_the_pointer() {
            let make = |x, y, w, h| unsafe {
                CreateWindowExW(WS_EX_TOOLWINDOW, w!("STATIC"), w!(""), WS_POPUP, x, y, w, h, None, None, None, None).unwrap()
            };
            let (mini, words) = (make(300, 300, 372, 116), make(300, 416, 372, 400));
            let place = |h| {
                let mut r = RECT::default();
                unsafe { GetWindowRect(h, &mut r).unwrap() };
                (r.left, r.top, r.right - r.left, r.bottom - r.top)
            };
            attach(MINI, mini.0 as _);
            attach(1, words.0 as _);
            let say = |h, msg, p| {
                *POINTER.lock().unwrap() = Some(p);
                message(h, msg, WPARAM(0), LPARAM(0))
            };
            // Pulled from any side it's a square, and the opposite side stays.
            for (side, l, t, r, b) in [(WMSZ_RIGHT, 0, 0, 150, 150), (WMSZ_BOTTOM, 0, 0, 100, 100), (WMSZ_TOPLEFT, 0, -50, 150, 100), (WMSZ_LEFT, 0, 0, 150, 150)] {
                let mut to = RECT { left: 0, top: 0, right: 150, bottom: 100 };
                square(&mut to, side);
                assert_eq!((to.left, to.top, to.right, to.bottom), (l, t, r, b));
            }
            // Held by a button of its own, it stays.
            say(mini, WM_LBUTTONDOWN, (310, 320));
            assert!(!say(mini, WM_MOUSEMOVE, (330, 330)));
            say(mini, WM_LBUTTONUP, (330, 330));
            for turn in 0..3 {
                let from = place(mini);
                let at = (from.0 + 10, from.1 + 20);
                say(mini, WM_LBUTTONDOWN, at);
                carry(mini.0 as _);
                assert!(say(mini, WM_MOUSEMOVE, (at.0 + 7, at.1 + 9)));
                say(mini, WM_LBUTTONUP, (at.0 + 12, at.1 + 80));
                assert!(dragged());
                assert_eq!(place(mini), (from.0 + 12, from.1 + 80, 372, 116), "turn {turn}");
                // Over the other one, whose place and size don't change.
                assert_eq!(place(words), (300, 416, 372, 400));
                assert!(!say(mini, WM_MOUSEMOVE, (0, 0)));
            }
            // Taken when the button is already up: it doesn't stay in the hand.
            say(words, WM_LBUTTONDOWN, (310, 430));
            say(words, WM_LBUTTONUP, (310, 430));
            assert!(!dragged());
            carry(words.0 as _);
            assert!(!say(words, WM_MOUSEMOVE, (900, 900)));
            assert_eq!(place(words), (300, 416, 372, 400));
            for h in [mini, words] {
                say(h, WM_NCDESTROY, (0, 0));
                unsafe { DestroyWindow(h).unwrap() };
            }
            *POINTER.lock().unwrap() = None;
        }
    }
}
