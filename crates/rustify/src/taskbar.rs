use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, WPARAM},
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

const FIRST: u32 = 4100;
/// Windows lets a window show this many under its thumbnail.
const SLOTS: usize = 7;

/// What a button can do, in the order they are offered in settings.
pub const ACTIONS: [&str; 9] = [
    "Guardar en biblioteca",
    "Anterior",
    "Reproducir",
    "Siguiente",
    "Me encanta",
    "Aleatorio mágico",
    "Aleatorio",
    "Repetir",
    "Empezar en el mejor momento",
];
/// The ones there are before anything is chosen.
pub const USUAL: [usize; 6] = [0, 5, 1, 2, 3, 8];

/// The chosen ones, as they go under the thumbnail.
pub fn chosen(set: &Option<Vec<usize>>) -> Vec<usize> {
    let mut all = set.clone().unwrap_or_else(|| USUAL.to_vec());
    all.retain(|a| *a < ACTIONS.len());
    all.truncate(SLOTS);
    all
}
/// Where each one goes in a row: saving first, then the mode, the player and the extras.
const ORDER: [usize; 9] = [0, 4, 5, 6, 1, 2, 3, 7, 8];

/// Puts one among the buttons, or takes it away. `false` when there's no room.
pub fn toggle(set: &mut Option<Vec<usize>>, action: usize) -> bool {
    let mut all = chosen(set);
    if let Some(i) = all.iter().position(|a| *a == action) {
        all.remove(i);
    } else if all.len() < SLOTS {
        all.push(action);
        all.sort_by_key(|a| ORDER.iter().position(|o| o == a));
    } else {
        return false;
    }
    *set = Some(all);
    true
}
#[derive(Default)]
struct Toolbar {
    hwnd: HWND,
    created: u32,
    api: Option<ITaskbarList3>,
    last: Option<Vec<(usize, usize, bool)>>,
    /// The buttons as they were last set, to know what a press means.
    shown: Vec<usize>,
    pending: VecDeque<u32>,
    initialized: bool,
}
impl Drop for Toolbar {
    fn drop(&mut self) {
        self.api.take();
        if self.initialized {
            unsafe { CoUninitialize() }
        }
    }
}
thread_local! {static BAR: RefCell<Toolbar> = RefCell::default();}

pub fn attach(hwnd: HWND) {
    BAR.with_borrow_mut(|b| unsafe {
        b.hwnd = hwnd;
        b.created = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
        if !b.initialized {
            b.initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        }
    });
}

pub fn message(msg: u32, wp: WPARAM) -> bool {
    BAR.with(|cell| {
        let Ok(mut b) = cell.try_borrow_mut() else {
            return false;
        };
        if msg != 0 && msg == b.created {
            b.last = None;
        }
        let id = wp.0 as u32 & 0xffff;
        if msg == WM_COMMAND
            && wp.0 >> 16 == THBN_CLICKED as usize
            && (FIRST..FIRST + SLOTS as u32).contains(&id)
        {
            b.pending.push_back(id - FIRST);
            return true;
        }
        false
    })
}

/// How far a point is outside a rounded box. The picture goes from -1 to 1.
fn boxed(p: (f32, f32), at: (f32, f32), half: (f32, f32), round: f32) -> f32 {
    let x = (p.0 - at.0).abs() - half.0 + round;
    let y = (p.1 - at.1).abs() - half.1 + round;
    x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - round
}
/// How far a point is outside a triangle that goes from its back to its tip.
fn triangle(p: (f32, f32), back: f32, tip: f32, half: f32) -> f32 {

    let dir = (tip - back).signum();
    let x = (p.0 - back) * dir;
    let long = (tip - back).abs();
    // Outside its back or either of its slanted sides.
    let slope = long.hypot(half);
    let outer = (x * half + p.1.abs() * long - long * half) / slope;
    (-x).max(outer)
}
/// A heart round a point, `size` across its half.
fn heart(p: (f32, f32), at: (f32, f32), size: f32) -> bool {
    let (x, y) = ((p.0 - at.0) / size, (at.1 - p.1) / size + 0.12);
    let a = x * x + y * y - 0.62;
    a * a * a - x * x * y * y * y <= 0.
}
/// A five pointed star round a point.
fn star(p: (f32, f32), at: (f32, f32), size: f32) -> bool {
    use std::f32::consts::{PI, TAU};
    let (x, y) = (p.0 - at.0, at.1 - p.1);
    let turn = (x.atan2(y) + TAU) % (TAU / 5.);
    let from = (turn - PI / 5.).abs() / (PI / 5.);
    // From a hollow to a point: a straight side.
    let (tip, hollow) = (size, size * 0.46);
    let angle = (1. - from) * PI / 5.;
    let edge = tip * hollow * (PI / 5.).sin() / (hollow * ((PI / 5.) - angle).sin() + tip * angle.sin());
    x.hypot(y) <= edge
}
/// Whether a point belongs to a button's drawing: add, previous, play, next, pause, saved, love,
/// magic, shuffle, repeat, repeat one, star.
fn inked(kind: usize, p: (f32, f32)) -> bool {
    let line = |a: (f32, f32), b: (f32, f32), w: f32| {
        let (pa, ba) = ((p.0 - a.0, p.1 - a.1), (b.0 - a.0, b.1 - a.1));
        let k = ((pa.0 * ba.0 + pa.1 * ba.1) / (ba.0 * ba.0 + ba.1 * ba.1)).clamp(0., 1.);
        (pa.0 - ba.0 * k).hypot(pa.1 - ba.1 * k) - w
    };
    // Two arrows that cross.
    let crossed = |p: (f32, f32)| {
        [-1f32, 1.].iter().any(|s| {
            let w = 0.085;
            line((-0.62, 0.34 * s), (-0.34, 0.34 * s), w) <= 0.
                || line((-0.34, 0.34 * s), (0.22, -0.34 * s), w) <= 0.
                || line((0.22, -0.34 * s), (0.56, -0.34 * s), w) <= 0.
                || line((0.38, -0.52 * s), (0.58, -0.34 * s), w) <= 0.
                || line((0.38, -0.16 * s), (0.58, -0.34 * s), w) <= 0.
        }) && p.0 < 0.75
    };
    match kind {
        6 => return heart(p, (-0.22, -0.02), 0.62) || (heart(p, (0.34, 0.06), 0.62) && !heart(p, (-0.22, -0.02), 0.76)),
        7 => return crossed((p.0, p.1 - 0.08)) && !star(p, (0.56, 0.5), 0.56) || star(p, (0.56, 0.5), 0.42),
        8 => return crossed(p),
        9 | 10 => {
            let ring = (boxed(p, (0., 0.), (0.66, 0.42), 0.3).abs() - 0.085) <= 0. && !(p.1 < -0.2 && p.0.abs() < 0.2);
            let tip = triangle((p.0, p.1 + 0.42), -0.16, 0.2, 0.24) <= 0.;
            let one = kind == 10 && (line((0.04, -0.2), (0.04, 0.2), 0.08) <= 0. || line((-0.1, -0.08), (0.04, -0.2), 0.08) <= 0.);
            return ring || tip || one;
        }
        11 => return star(p, (0., 0.04), 0.86),
        _ => {}
    }
    let far = match kind {
        0 => ((p.0.hypot(p.1) - 0.72).abs() - 0.085).min(line((-0.34, 0.), (0.34, 0.), 0.085)).min(line((0., -0.34), (0., 0.34), 0.085)),
        1 => triangle(p, 0.56, -0.34, 0.6).min(boxed(p, (-0.53, 0.), (0.11, 0.6), 0.1)),
        3 => triangle(p, -0.56, 0.34, 0.6).min(boxed(p, (0.53, 0.), (0.11, 0.6), 0.1)),
        2 => triangle(p, -0.42, 0.62, 0.66),
        4 => boxed(p, (-0.3, 0.), (0.16, 0.62), 0.11).min(boxed(p, (0.3, 0.), (0.16, 0.62), 0.11)),
        _ => {
            let tick = line((-0.34, 0.02), (-0.1, 0.26), 0.095).min(line((-0.1, 0.26), (0.36, -0.22), 0.095));
            (p.0.hypot(p.1) - 0.8).max(-tick)
        }
    };
    far <= 0.
}
/// A button's picture, `side` pixels wide, with smooth edges.
fn draw(kind: usize, side: usize) -> Vec<u32> {
    const FINE: usize = 6;
    // Green when saved, pink when loved, gold the star; a tint when a mode is on.
    let color = match kind & !ON {
        5 => 0x0062db99,
        6 if kind & ON != 0 => 0x00ff5c8a,
        11 if kind & ON != 0 => 0x00ffcf4d,
        11 => 0x00ffffff,
        _ if kind & ON != 0 => 0x0062db99,
        _ => 0x00ffffff,
    };
    let kind = kind & !ON;
    (0..side * side)
        .map(|i| {
            let hits = (0..FINE * FINE)
                .filter(|s| {
                    let at = |pixel: usize, part: usize| (pixel as f32 + (part as f32 + 0.5) / FINE as f32) / side as f32 * 2. - 1.;
                    inked(kind, (at(i % side, s % FINE), at(i / side, s / FINE)))
                })
                .count();
            color | (((hits * 255 / (FINE * FINE)) as u32) << 24)
        })
        .collect()
}

fn glyph(kind: usize) -> windows::core::Result<HICON> {
    // The size Windows will show it at, so that it is never stretched.
    let side = unsafe { GetSystemMetrics(SM_CXICON) }.clamp(32, 96) as usize;
    // Drawn once: doing it at each pause held the window for some 20 ms.
    static DRAWN: std::sync::Mutex<Vec<((usize, usize), Vec<u32>)>> = std::sync::Mutex::new(Vec::new());
    let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    let at = drawn.iter().position(|d| d.0 == (kind, side)).unwrap_or_else(|| {
        drawn.push(((kind, side), draw(kind, side)));
        drawn.len() - 1
    });
    let pixels = &drawn[at].1;
    let mask = vec![0u8; side.div_ceil(32) * 4 * side];
    unsafe {
        CreateIcon(None, side as i32, side as i32, 1, 32, mask.as_ptr(), pixels.as_ptr().cast())
    }
}

pub fn sync(mut desk: Option<&mut Desk>, ctx: &mut Context) {
    let commands: Vec<usize> = BAR.with_borrow_mut(|b| {
        let pending = std::mem::take(&mut b.pending);
        pending.into_iter().filter_map(|slot| b.shown.get(slot as usize).copied()).collect()
    });
    if let Some(d) = desk.as_deref_mut() {
        for command in commands {
            let track = d.audio.now_playing.clone();
            match command {
                0 => {
                    if let Some(t) = track {
                        d.like(ctx, &t)
                    }
                }
                1 => d.skip(-1),
                2 => d.toggle(),
                3 => d.skip(1),
                4 => {
                    if let Some(t) = track {
                        let on = !d.loved(&t);
                        d.love(ctx, &t, on);
                    }
                }
                5 => d.set_magic(!d.audio.magic),
                6 => {
                    let on = !d.audio.shuffle;
                    d.set_magic(false);
                    d.player.set_shuffle(on);
                }
                7 => d.cycle_repeat_active(),
                // A switch: on, this one goes to its best moment and the next ones start there.
                _ => {
                    let on = !d.extra.star_mode;
                    d.set_star_mode(ctx, on);
                    if on && d.best_now().is_some() {
                        d.go_best(ctx);
                    }
                }
            }
        }
    }
    // Each button: what it does, its picture and whether it can be pressed.
    let state: Vec<(usize, usize, bool)> = match desk {
        None => chosen(&None).into_iter().map(|a| (a, picture(a, &Now::default()), false)).collect(),
        Some(d) => {
            let track = d.audio.now_playing.as_ref();
            let now = Now {
                active: track.is_some(),
                can_save: track.is_some_and(|t| {
                    t.narration.is_none() && (youtube::is_track(&t.uri) || t.uri.starts_with("spotify:episode:"))
                }),
                playing: d.audio.is_on(),
                saved: track.is_some_and(|t| d.saved(&t.uri)),
                loved: track.is_some_and(|t| d.loved(t)),
                magic: d.audio.magic,
                shuffle: d.audio.shuffle && !d.audio.magic,
                repeat: d.audio.repeat != rustify_player::RepeatMode::Off,
                one: d.audio.repeat == rustify_player::RepeatMode::Track,
                star: d.extra.star_mode,
            };
            chosen(&d.extra.taskbar)
                .into_iter()
                .map(|a| (a, picture(a, &now), now.active && (!matches!(a, 0 | 4) || now.can_save)))
                .collect()
        }
    };
    BAR.with_borrow_mut(|b| unsafe {
        if b.hwnd.0.is_null() || b.last.as_ref() == Some(&state) {
            return;
        }
        if b.api.is_none() {
            let Ok(api) =
                CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
            else {
                return;
            };
            if api.HrInit().is_err() {
                return;
            }
            b.api = Some(api);
        }
        // All the places are added once, and the ones not wanted stay hidden.
        let mut buttons = [THUMBBUTTON::default(); SLOTS];
        for (i, button) in buttons.iter_mut().enumerate() {
            button.dwMask = THB_FLAGS;
            button.iId = FIRST + i as u32;
            let Some(&(action, kind, enabled)) = state.get(i) else {
                button.dwFlags = THBF_HIDDEN;
                continue;
            };
            button.dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
            button.dwFlags = if enabled { THBF_ENABLED } else { THBF_DISABLED };
            button.hIcon = glyph(kind).unwrap_or_default();
            let label = match (action, kind) {
                (0, 5) => "Quitar de biblioteca",
                (2, 4) => "Pausar",
                (8, k) if k & ON != 0 => "Mejor momento activado: pulsa para quitarlo",
                _ => ACTIONS[action],
            };
            for (slot, c) in button.szTip.iter_mut().zip(crate::i18n::tr(label).encode_utf16().take(259)) {
                *slot = c;
            }
        }
        let api = b.api.as_ref().unwrap();
        let result = if b.last.is_none() {
            api.ThumbBarAddButtons(b.hwnd, &buttons)
                .or_else(|_| api.ThumbBarUpdateButtons(b.hwnd, &buttons))
        } else {
            api.ThumbBarUpdateButtons(b.hwnd, &buttons)
        };
        for button in buttons {
            if !button.hIcon.is_invalid() {
                let _ = DestroyIcon(button.hIcon);
            }
        }
        if result.is_ok() {
            b.shown = state.iter().map(|s| s.0).collect();
            b.last = Some(state)
        }
    });
}

/// Added to a picture's number when what it stands for is on.
const ON: usize = 64;
#[derive(Default)]
struct Now {
    active: bool,
    can_save: bool,
    playing: bool,
    saved: bool,
    loved: bool,
    magic: bool,
    shuffle: bool,
    repeat: bool,
    one: bool,
    star: bool,
}
/// The drawing of a button as things are.
fn picture(action: usize, now: &Now) -> usize {
    let lit = |on: bool| if on { ON } else { 0 };
    match action {
        0 => if now.saved { 5 } else { 0 },
        1 => 1,
        2 => if now.playing { 4 } else { 2 },
        3 => 3,
        4 => 6 | lit(now.loved),
        5 => 7 | lit(now.magic),
        6 => 8 | lit(now.shuffle),
        7 => (if now.one { 10 } else { 9 }) | lit(now.repeat),
        _ => 11 | lit(now.star),
    }
}

#[test]
fn taskbar_buttons_have_smooth_edges() {
    for kind in 0..12 {
        let alpha: Vec<u32> = draw(kind, 40).iter().map(|p| p >> 24).collect();
        assert!(alpha.contains(&255) && alpha.iter().any(|a| (1..255).contains(a)), "{kind}");
        assert_eq!((alpha[0], alpha[39]), (0, 0));
    }
}
