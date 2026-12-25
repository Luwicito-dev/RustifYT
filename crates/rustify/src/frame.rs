//! Where each part of the window goes, for every style. Only arithmetic, so it can be tested
//! without a window.
use crate::style::Style;
use rust_glass::{rect, Rect};

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// The sidebar, or the dock.
    pub side: Rect,
    pub bar: Rect,
    /// Back, search and accounts.
    pub tools: Rect,
    pub body: Rect,
    /// What `body` keeps free at its end, under the player.
    pub low: f32,
    /// The panel around the content, when it has one.
    pub case: Option<Rect>,
    pub drawer: Rect,
    /// The enlarged player.
    pub full: Rect,
}
impl Default for Frame {
    fn default() -> Self {
        frame(1340., 844., 42., &Style::default(), Now::default())
    }
}
/// What moves the parts, each from 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// The sidebar became narrow.
    pub fold: f32,
    pub drawer: f32,
    /// A hidden sidebar is out.
    pub out: f32,
    pub expand: f32,
}
pub const DOCK: f32 = 58.;
const BAR: f32 = 94.;

pub fn docked(s: &Style) -> bool {
    matches!(s.side, 2 | 3)
}

/// The pieces of glass of the sidebar. `middle` is where its places end.
pub fn cut_side(a: Rect, s: &Style, middle: f32) -> Vec<Rect> {
    let end = a.bottom() - SETTINGS;
    let mid = a.top() + middle;
    if s.side_cut == 0 || mid + s.seam + 60. > end {
        return vec![a];
    }
    let part = |from: f32, to: f32| rect(a.left(), from, a.width(), to - from);
    match s.side_cut {
        1 => vec![part(a.top(), mid), part(mid + s.seam, a.bottom())],
        _ => vec![part(a.top(), mid), part(mid + s.seam, end - s.seam), part(end, a.bottom())],
    }
}
/// What the last piece of the sidebar measures.
pub const SETTINGS: f32 = 60.;
/// The pieces of the player, cut at `one` and `two`.
pub fn cut_bar(a: Rect, s: &Style, one: f32, two: f32) -> Vec<Rect> {
    if s.bar_cut == 0 {
        return vec![a];
    }
    let part = |from: f32, to: f32| rect(from, a.top(), to - from, a.height());
    vec![part(a.left(), one), part(one + s.seam, two), part(two + s.seam, a.right())]
}

pub fn frame(w: f32, h: f32, top: f32, s: &Style, now: Now) -> Frame {
    let g = s.gap;
    // Slightly less above and below than at the sides.
    let v = g * 0.875;
    let long = match s.bar {
        0 => (w - 2. * g).min(1610.),
        1 if s.boxed || s.bar_cut == 1 => w - 2. * g,
        1 => w,
        _ => (w * 0.64).clamp(700., 940.).min(w - 2. * g),
    };
    let foot = if s.bar == 1 && !s.boxed && s.bar_cut == 0 { 0. } else { v.max(if s.bar == 1 { 0. } else { 6. }) };
    let bar = rect((w - long) * 0.5, if s.bar_top { top } else { h - foot - BAR }, long, BAR);
    let (up, down) = if s.bar_top { (bar.bottom() + v, h - v) } else { (top, bar.top() - v) };
    let (mut y0, mut y1) = (up, down);
    let wide = (w * 0.184).clamp(216., 284.) * s.side_width;
    let sw = wide + (68. - wide) * now.fold;
    let (near, far) = (g * 0.5 + 16., g * 0.5 + 18.);
    let (mut x0, mut x1) = (far, w - far);
    let side = match s.side {
        0 => {
            x0 = g + sw + near;
            rect(g, y0, sw, y1 - y0)
        }
        1 => {
            x1 = w - g - sw - near;
            rect(w - g - sw, y0, sw, y1 - y0)
        }
        2 | 3 => {
            let long = (w - 2. * g).min(820.);
            let y = if s.side == 2 { y0 } else { y1 - DOCK };
            if s.side == 2 { y0 += DOCK + v.max(8.) } else { y1 -= DOCK + v.max(8.) }
            rect((w - long) * 0.5, y, long, DOCK)
        }
        _ => rect(-sw - 20. + (sw + 20. + g.max(8.)) * now.out, y0, sw, y1 - y0),
    };
    let pw = (w * 0.28).clamp(314., 460.);
    // In a window with parts of its own the content makes room instead of going under.
    let push = if s.boxed { (pw + g) * now.drawer } else { 0. };
    if s.drawer_left { x0 += push } else { x1 -= push }
    let case = s.boxed.then(|| {
        let (a, b) = (x0 - near + g, x1 + near - g);
        let a = if s.side == 0 { a } else { x0 - far + g };
        let b = if s.side == 1 { b } else { x1 + far - g };
        rect(a, y0, b - a, y1 - y0)
    });
    let inner = if let Some(c) = case { rect(c.left() + 18., c.top() + 8., c.width() - 36., c.height() - 8.) } else { rect(x0, y0, x1 - x0, h - y0) };
    let tools = rect(inner.left(), inner.top(), inner.width(), 52.);
    let body = rect(inner.left(), inner.top() + 59., inner.width(), inner.height() - 59.);
    let low = if case.is_some() { 26. } else { (h - y1 + 6.).max(26.) };
    // With the big player it takes the place the other parts left, as they leave it.
    let mix = |small: f32, big: f32| small + (big - small) * now.expand;
    let y = mix(case.map_or(body.top(), |_| y0), up);
    let end = mix(y1, down);
    let slide = (1. - now.drawer) * 44.;
    let x = if s.drawer_left {
        mix(if s.side == 0 { g + sw + g } else { g }, g) - slide
    } else {
        mix(if s.side == 1 { w - g - sw - g } else { w - g }, w - g) - pw + slide
    };
    Frame { side, bar, tools, body, low, case, drawer: rect(x, y, pw, end - y), full: rect(g, up, w - 2. * g, down - up) }
}

/// The style of a window that has been made big: the player takes the whole width and the panels
/// one side. The page never gets a glass that wasn't chosen for it.
pub fn grown(s: &Style) -> Style {
    let mut s = s.clone();
    if s.grow == 0 {
        return s;
    }
    (s.bar, s.panes) = (1, 1);
    s.gap = s.gap.min(10.);
    s
}
impl Frame {
    /// On the way from one arrangement to another.
    pub fn toward(&self, to: &Frame, t: f32) -> Frame {
        let f = |a: f32, b: f32| a + (b - a) * t;
        let r = |a: Rect, b: Rect| rect(f(a.left(), b.left()), f(a.top(), b.top()), f(a.width(), b.width()), f(a.height(), b.height()));
        Frame {
            side: r(self.side, to.side),
            bar: r(self.bar, to.bar),
            tools: r(self.tools, to.tools),
            body: r(self.body, to.body),
            low: f(self.low, to.low),
            case: to.case.map(|c| r(self.case.unwrap_or(self.body), c)),
            drawer: r(self.drawer, to.drawer),
            full: r(self.full, to.full),
        }
    }
}

/// Where a floating panel opens: next to what opened it, never over the player.
pub fn floating(w: f32, h: f32, top: f32, bar: Rect, bar_top: bool, from: Rect, size: (f32, f32)) -> Rect {
    let (up, down) = if bar_top { (bar.bottom() + 10., h - 10.) } else { (top, bar.top() - 10.) };
    // Under the search and the accounts, whole, while there's enough room left.
    let up = if down - up > 600. { up + 58. } else { up };
    let (wide, tall) = (size.0.min(w - 20.), size.1.min(down - up));
    let at = from.center();
    let y = if at.y > (up + down) * 0.5 { (from.top() - 12.).min(down) - tall } else { (from.bottom() + 10.).max(up) };
    let x = at.x - wide * 0.5;
    rect(x.clamp(10., (w - wide - 10.).max(10.)), y.clamp(up, (down - tall).max(up)), wide, tall)
}

/// Where the video goes when a panel opens on it: beside it, by the shortest way, and only
/// smaller when it fits nowhere as it is. The same place if it wasn't in the way.
pub fn aside(film: Rect, panel: Rect, room: Rect, gap: f32, least: f32) -> Rect {
    let off = panel.expand(gap);
    if !film.intersects(&off) {
        return film;
    }
    let shape = film.height() / film.width();
    let sides = [
        rect(room.left(), room.top(), off.left() - room.left(), room.height()),
        rect(off.right(), room.top(), room.right() - off.right(), room.height()),
        rect(room.left(), room.top(), room.width(), off.top() - room.top()),
        rect(room.left(), off.bottom(), room.width(), room.bottom() - off.bottom()),
    ];
    let mut best: Option<(f32, Rect)> = None;
    for s in sides {
        let w = film.width().min(s.width()).min(s.height() / shape);
        if w < least.min(film.width()) {
            continue;
        }
        let h = w * shape;
        // Held by the same edges it was near, so that it seems pushed and not thrown.
        let keep = |a: f32, b: f32, long: f32, from: f32, to: f32| if a - from < to - b { a } else { b - long };
        let x = keep(film.left(), film.right(), w, room.left(), room.right()).clamp(s.left(), (s.right() - w).max(s.left()));
        let y = keep(film.top(), film.bottom(), h, room.top(), room.bottom()).clamp(s.top(), (s.bottom() - h).max(s.top()));
        let to = rect(x, y, w, h);
        // Being smaller is worse than going a bit further.
        let cost = (to.center() - film.center()).length() + (film.width() - w) * 4.;
        if best.is_none_or(|(c, _)| cost < c) {
            best = Some((cost, to));
        }
    }
    best.map_or(film, |(_, to)| to)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_video_makes_way_for_a_panel() {
        let room = rect(14., 46., 1312., 680.);
        let film = rect(1000., 540., 326., 186.);
        let panel = rect(890., 130., 440., 590.);
        let to = aside(film, panel, room, 12., 170.);
        assert_eq!((to.size(), to.bottom()), (film.size(), film.bottom()));
        assert!((to.right() - (panel.left() - 12.)).abs() < 0.01, "{to:?}");
        // One that isn't in the way doesn't move.
        let far = rect(20., 540., 326., 186.);
        assert_eq!(aside(far, panel, room, 12., 170.), far);
        for n in 0..4000 {
            let r = |k: usize| ((n * 7919 + k * 104729) % 1000) as f32 / 1000.;
            let (w, h) = (170. + r(1) * 500., 100. + r(2) * 300.);
            let film = rect(room.left() + r(3) * (room.width() - w), room.top() + r(4) * (room.height() - h), w, h);
            let (pw, ph) = (300. + r(5) * 300., 300. + r(6) * 370.);
            let panel = rect(room.left() + r(7) * (room.width() - pw), room.top() + r(8) * (room.height() - ph), pw, ph);
            let to = aside(film, panel, room, 12., 120.);
            assert!(!to.intersects(&panel), "{film:?} {panel:?} {to:?}");
            assert!(room.expand(0.1).contains(to.min) && room.expand(0.1).contains(to.max), "{to:?}");
            assert!((to.height() / to.width() - h / w).abs() < 0.001);
        }
    }
    #[test]
    fn the_usual_window_is_where_it_was() {
        let f = frame(1340., 844., 42., &Style::default(), Now::default());
        let near = |a: Rect, b: Rect| assert!((a.min - b.min).length() + (a.max - b.max).length() < 0.6, "{a:?} {b:?}");
        near(f.bar, rect(16., 736., 1308., 94.));
        near(f.side, rect(16., 42., 246.56, 680.));
        near(f.body, rect(286.56, 101., 1027.44, 743.));
        assert!((f.low - 128.).abs() < 0.6);
    }
    #[test]
    fn pieces_keep_their_distance() {
        let s = Style { side_cut: 2, bar_cut: 1, seam: 12., ..Style::default() };
        for all in [cut_side(rect(10., 40., 240., 600.), &s, 280.), cut_bar(rect(10., 40., 1300., 94.), &s, 300., 800.)] {
            assert_eq!(all.len(), 3);
            for p in all.windows(2) {
                let apart = (p[1].left() - p[0].right()).max(p[1].top() - p[0].bottom());
                assert!((apart - 12.).abs() < 0.01, "{p:?}");
            }
        }
        // Without room for its pieces it stays whole.
        assert_eq!(cut_side(rect(10., 40., 240., 380.), &s, 280.).len(), 1);
    }
    #[test]
    fn floating_panels_stay_inside_and_off_the_player() {
        for bar_top in [false, true] {
            for (w, h) in [(760., 540.), (1340., 844.), (2560., 1400.)] {
                let bar = rect(16., if bar_top { 42. } else { h - 108. }, w - 32., 94.);
                for from in [rect(20., 50., 40., 40.), rect(w - 60., h - 80., 40., 40.), rect(w * 0.5, h * 0.5, 30., 30.)] {
                    let f = floating(w, h, 42., bar, bar_top, from, (420., 700.));
                    assert!(f.left() >= 0. && f.right() <= w && f.top() >= 0. && f.bottom() <= h, "{f:?}");
                    assert!(!f.intersects(&bar) && f.height() > 300., "{f:?}");
                }
            }
        }
    }
    #[test]
    fn nothing_overlaps_in_any_style() {
        let made = std::iter::once(Style::default()).chain((0..400).map(|n| Style::surprise(n * 6151 + 11)));
        for s in made {
            for (w, h) in [(760., 540.), (1010., 700.), (1340., 844.), (2560., 1400.)] {
                for (fold, drawer) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
                    if w < 1010. && fold == 0. {
                        continue;
                    }
                    let f = frame(w, h, 42., &s, Now { fold, drawer, ..Now::default() });
                    let all = rect(-0.5, -0.5, w + 1., h + 1.);
                    let inside = |r: Rect| r.left() >= all.left() && r.right() <= all.right() && r.top() >= all.top() && r.bottom() <= all.bottom();
                    let say = || format!("{w}x{h} {fold} {drawer} {f:?} {s:?}");
                    assert!(inside(f.bar) && inside(f.body) && inside(f.tools) && (drawer < 1. || inside(f.drawer)) && inside(f.full), "{}", say());
                    assert!(f.body.width() >= 170. && f.body.height() - f.low >= 100., "{}", say());
                    assert!(!f.tools.intersects(&f.bar) && !f.full.shrink(0.1).intersects(&f.bar), "{}", say());
                    if s.side != 4 {
                        assert!(inside(f.side) && !f.side.shrink(0.1).intersects(&f.bar), "{}", say());
                        assert!(!f.side.intersects(&f.tools), "{}", say());
                        assert!(drawer < 1. || !f.side.shrink(0.1).intersects(&f.drawer), "{}", say());
                    }
                }
            }
        }
    }
}
