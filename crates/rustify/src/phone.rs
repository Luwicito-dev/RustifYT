//! What's particular of a phone: a screen that is narrow, with a part the system keeps.
use super::*;
use crate::style::Style;
use menus::Menu;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};

/// Left, top, right, bottom and what the keyboard covers, in pixels.
static EDGES: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];
static SMALL: AtomicBool = AtomicBool::new(false);

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_edges(n: [f32; 5]) {
    for (to, n) in EDGES.iter().zip(n) {
        to.store(n.to_bits(), Relaxed);
    }
}
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
static LOW: AtomicU8 = AtomicU8::new(0);
static CALM: AtomicBool = AtomicBool::new(false);
static TOUCHED: AtomicBool = AtomicBool::new(false);
/// Nobody has touched the screen for a while.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_calm(on: bool) {
    CALM.store(on, Relaxed);
}
/// A finger is on it, or what it moved still moves: every picture counts.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_touched(on: bool) {
    TOUCHED.store(on, Relaxed);
}
pub fn touched() -> bool {
    TOUCHED.load(Relaxed)
}
pub fn calm() -> bool {
    CALM.load(Relaxed)
}
/// What the phone says of its battery: 0 is fine, 1 that it's saving it, 2 that little is left.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_low(how: u8) {
    LOW.store(how, Relaxed);
}
impl Desk {
    /// Short of battery, and the app may do something about it by itself.
    pub fn saving(&self) -> bool {
        LOW.load(Relaxed) > 0 && !self.extra.saver_off
    }
    /// So little is left that the waves stay as a picture. They never go away: what was chosen
    /// and can't be seen looks broken.
    pub fn resting(&self) -> bool {
        LOW.load(Relaxed) > 1 && !self.extra.saver_off
    }
    /// There's no pointer that rests on things before pressing them: what's under a finger is
    /// most of the times only where it began to slide, and nothing is fetched for it.
    pub fn fingers(&self) -> bool {
        cfg!(target_os = "android") || self.v.phone
    }
    pub fn eco(&self) -> bool {
        self.extra.eco || self.saving()
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn set_small(on: bool) {
    SMALL.store(on, Relaxed);
}
/// The app is the small square over the others.
pub fn small() -> bool {
    SMALL.load(Relaxed)
}
/// What the system keeps of the screen, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub keyboard: f32,
}
pub fn edges(ctx: &Context) -> Edges {
    let n = |i: usize| f32::from_bits(EDGES[i].load(Relaxed)) / ctx.pixels_per_point;
    Edges { left: n(0), top: n(1), right: n(2), bottom: n(3), keyboard: n(4) }
}
/// Whether there's only room for one thing at a time. A tablet, or a phone that unfolds, has
/// the same screens as a computer.
pub fn narrow(ctx: &Context) -> bool {
    let s = ctx.screen;
    s.width() < 700. || s.height() < 480.
}

/// The chosen style with what a screen this small has only one way of being.
pub fn fitted(s: &Style) -> Style {
    let mut s = s.clone();
    (s.side, s.panes, s.bar, s.order) = (4, 1, 0, 0);
    (s.side_cut, s.bar_cut, s.head, s.gap) = (0, 0, 0, 12.);
    (s.bar_top, s.boxed, s.drawer_left) = (false, false, false);
    s.zoom = s.zoom.min(1.1);
    s
}

const NAV: f32 = 60.;
/// How tall each of `style::PHONE_BARS` is, and how round.
const MINI: [(f32, f32); 3] = [(78., 30.), (60., 30.), (122., 34.)];
pub fn corner(kind: usize) -> f32 {
    MINI[kind.min(2)].1
}
const GAP: f32 = 10.;

/// Where everything goes, `s` being the screen.
pub fn frame(s: Vec2, e: Edges, mini: usize) -> frame::Frame {
    let (l, w) = (e.left + GAP, s.x - e.left - e.right - 2. * GAP);
    let low = s.y - (e.bottom + 4.).max(GAP);
    // Lying down, the places go beside the player.
    let flat = s.x > s.y && s.y < 480.;
    let nav = if flat { rect(l + w * 0.56 + 8., low - NAV, w * 0.44 - 8., NAV) } else { rect(l, low - NAV, w, NAV) };
    // Lying down there is only room for the small one.
    let tall = MINI[mini.min(2)].0;
    let bar = if flat { rect(l, low - NAV, w * 0.56, NAV) } else { rect(l, nav.top() - 8. - tall, w, tall) };
    let top = e.top + 4.;
    let tools = rect(l + 4., top, w - 8., 48.);
    let body = rect(l + 6., tools.bottom() + 2., w - 12., s.y - tools.bottom() - 2.);
    let covered = (s.y - bar.top() + 12.).max(e.keyboard + 14.);
    frame::Frame {
        side: nav,
        bar,
        tools,
        body,
        low: covered,
        case: None,
        drawer: rect(e.left, e.top + if flat { 8. } else { 46. }, s.x - e.left - e.right, s.y - e.top - if flat { 8. } else { 46. } - e.keyboard),
        full: rect(0., 0., s.x, s.y),
    }
}

/// How far a finger has gone down, when it's going down.
/// Which way a finger turned the song: 1 for the next, -1 for the one before, 0 if it stays.
/// A quick flick is enough, and so is taking it far; going back on it isn't.
fn turned(by: Vec2, speed: Vec2, far: f32) -> i8 {
    let quick = speed.x.abs() > 260.;
    if by.x.abs() < 14. || quick && speed.x.signum() != by.x.signum() || !quick && by.x.abs() < far {
        return 0;
    }
    if by.x < 0. { 1 } else { -1 }
}
#[test]
fn a_finger_turns_the_song() {
    assert_eq!(turned(vec2(-30., 4.), vec2(-600., 0.), 48.), 1);
    assert_eq!(turned(vec2(55., 4.), Vec2::ZERO, 48.), -1);
    assert_eq!(turned(vec2(30., 0.), Vec2::ZERO, 48.), 0);
    assert_eq!(turned(vec2(-90., 0.), vec2(700., 0.), 48.), 0);
}
fn pulled(by: Vec2) -> f32 {
    if by.y > 0. && by.y > by.x.abs() { by.y } else { 0. }
}

/// Choices in one line, that slides with the finger when they don't fit.
pub fn strip(ui: &mut Ui, key: &str, names: &[&str], now: &mut usize) -> bool {
    let a = row(ui, 38.);
    strip_in(ui, a, key, names, now)
}
pub fn strip_in(ui: &mut Ui, a: Rect, key: &str, names: &[&str], now: &mut usize) -> bool {
    let wide: Vec<f32> = names.iter().map(|s| ui.ctx.measure(i18n::literal(s).unwrap_or(s), 14., Weight::Semibold).x + 30.).collect();
    let all: f32 = wide.iter().sum::<f32>() + 8. * (names.len().max(1) - 1) as f32;
    let (mut new, mut goal) = (None, None);
    // To the edges of the screen, so nothing says that they end there.
    let out = a.expand2(vec2(16., 0.));
    ui.in_rect((key, "strip"), out, |ui| {
        ScrollArea::horizontal().id("strip").content_width(all + 32.).fade_sides(14., 14.).show(ui, |ui| {
            let line = ui.allocate(vec2(all + 32., a.height()));
            let mut x = line.left() + 16.;
            // The one that's chosen is brought to the middle once.
            let from = wide.iter().take(*now).sum::<f32>() + 8. * *now as f32;
            let seen = ui.make_id("strip-seen");
            if ui.ctx.try_get::<usize>(seen) != Some(*now) {
                ui.ctx.set(seen, *now);
                let to = (from + 16. + wide.get(*now).copied().unwrap_or(0.) * 0.5 - out.width() * 0.5).clamp(0., (all + 32. - out.width()).max(0.));
                goal = Some(to);
            }
            for (n, w) in wide.iter().enumerate() {
                if pill(ui, ("strip", n), rect(x, line.center().y - 17., *w, 34.), names[n], None, n == *now) && n != *now {
                    new = Some(n);
                }
                x += w + 8.;
            }
        });
        if let Some(x) = goal {
            rust_glass::widgets::scroll::scroll_to(ui, "strip", vec2(x, 0.));
        }
    });
    if let Some(n) = new {
        *now = n;
    }
    new.is_some()
}

impl Desk {
    /// The places of the app, under the thumb.
    pub fn phone_nav(&mut self, ctx: &mut Context, a: Rect, t: f32) {
        let on = |r: &Route| match r {
            Route::Home(_) => 0,
            Route::Search(_) => 1,
            Route::Moments => 3,
            _ => 4,
        };
        let here = if self.dj.open { 2 } else { on(&self.route) };
        let mut go = None;
        Panel::new("nav", a).material(look::panel(ctx)).presence(t).padding(0.).corner(Corner::Capsule).show(ctx, |ui| {
            look::wave_in(ui, a, 30., a, style::place::SIDE, 1.);
            let w = (a.width() - 12.) / 5.;
            let x = ui.ctx.animate(Id::new("nav-at"), here as f32, Tuning::new(0.3, 0.86));
            ui.painter().fill(rect(a.left() + 6. + x * w, a.top() + 6., w, a.height() - 12.), Corner::Capsule, accent_color().fade(0.2));
            let places = [(Icon::Home, tr("Home")), (Icon::Search, tr("Search")), (Icon::Sparkles, "DJ"), (Icon::Star, "Shazam"), (Icon::Library, tr("Your Library"))];
            for (n, (i, name)) in places.into_iter().enumerate() {
                let b = rect(a.left() + 6. + n as f32 * w, a.top(), w, a.height());
                let (r, _) = hit(ui, ("place", n), b, name);
                let d = press(ui, &r);
                let lit = (1. - (x - n as f32).abs()).clamp(0., 1.);
                let c = Color::white(0.72).lerp(accent_color(), lit);
                glyph(ui, vec2(b.center().x, b.top() + 23.), 23. - 3. * d + 1.5 * lit, i, c);
                let short = name.rsplit(' ').next().unwrap_or(name);
                center(ui, rect(b.left(), b.bottom() - 24., w, 14.), &capital(short), 10.5, Weight::Semibold, c);
                if n == 2 {
                    // The place the talk grows from.
                    self.dj_button(Rect::from_center_size(vec2(b.center().x, b.top() + 23.), vec2(27., 27.)));
                }
                if r.clicked() {
                    go = Some(n);
                }
            }
        });
        let Some(n) = go else { return };
        self.v.pane = Pane::None;
        self.v.pop = None;
        if n != 2 && self.dj.open {
            self.dj_escape(ctx);
        }
        match n {
            0 if here == 0 => self.v.go_top = true,
            0 => self.navigate_side(Route::home(), 0),
            1 if here == 1 => self.v.focus_search = true,
            1 => self.navigate_side(Route::Search(self.v.query.trim().to_owned()), 1),
            2 if self.dj.open => self.dj_escape(ctx),
            2 => self.open_dj(),
            3 => self.navigate_side(Route::Moments, 3),
            _ => self.navigate_side(Route::library(), 4),
        }
    }

    /// What there is over a page: where to go back, and the accounts. Searching, only the search.
    pub fn phone_tools(&mut self, ctx: &mut Context, a: Rect, chrome: f32) {
        let y = a.center().y;
        let searching = matches!(self.route, Route::Search(_));
        let root = matches!(self.route, Route::Home(_) | Route::Moments | Route::Library(_) | Route::Search(_));
        let mut left = a.left();
        region(ctx, "tools", a, |ui| {
            ui.opacity = chrome;
            if !root || searching && !self.v.query.is_empty() {
                let b = rect(left, y - 20., 40., 40.);
                surface(ui, b, 20., 0.);
                if icon(ui, "back", b, Icon::ChevronLeft, tr("Back"), false) {
                    if searching {
                        self.v.query.clear();
                        ui.ctx.set_focus(None);
                        self.go(Route::Search(String::new()));
                    } else if self.v.past.is_empty() {
                        self.go(Route::home());
                    } else {
                        self.history_back();
                    }
                }
                left += 48.;
            } else if !searching {
                logo(ui, rect(left + 2., y - 16., 32., 32.));
                text(ui, rect(left + 44., y - 16., 140., 32.), "RustifYT", 19., Weight::Bold, WHITE);
            }
            if searching {
                return;
            }
            self.account_faces(ui, vec2(a.right() - 3., y));
            if icon(ui, "gear", rect(a.right() - 138., y - 20., 40., 40.), Icon::Gear, tr("Settings"), self.route == Route::Settings) {
                self.navigate_side(Route::Settings, 9);
            }
            let on = self.v.pane == Pane::Studio;
            if icon(ui, "studio", rect(a.right() - 180., y - 20., 40., 40.), Icon::Sparkles, "Personalizar", on) {
                (self.v.pane, self.v.studio.zone) = (if on { Pane::None } else { Pane::Studio }, 0);
            }
        });
        if searching {
            self.search_box(ctx, rect(left, y - 21., a.right() - left, 42.), chrome);
        } else {
            self.v.finder.typing = false;
            self.v.search_history_open = false;
        }
    }

    /// The places that a computer has at its side, over the library.
    pub fn phone_places(&mut self, ui: &mut Ui) {
        let all = [
            (Icon::Heart, "Me gusta", Route::item(LIKED)),
            (Icon::Both, "Playlists mixtas", Route::Mixes),
            (Icon::Clock, tr("Recents"), Route::Recents(0)),
            (Icon::Download, "Sin conexión", Route::Downloads),
            (Icon::Folder, tr("Local Files"), Route::Files),
            (Icon::Gear, tr("Settings"), Route::Settings),
        ];
        let cols = if ui.available_width() > 560. { 3 } else { 2 };
        for some in all.chunks(cols) {
            let a = row(ui, 50.);
            let w = (a.width() + 8.) / cols as f32 - 8.;
            for (n, (i, name, to)) in some.iter().enumerate() {
                let b = sub(a, n as f32 * (w + 8.), 0., w, 50.);
                let (r, h) = hit(ui, ("shortcut", *name), b, name);
                let d = press(ui, &r);
                surface(ui, b.shrink(d * 2.), 16., h);
                let c = if *i == Icon::Heart { PINK } else { accent_color() };
                glyph(ui, vec2(b.left() + 25., b.center().y), 21., *i, c);
                text(ui, sub(b, 46., 0., w - 52., 50.), name, 14.5, Weight::Semibold, WHITE);
                if r.clicked() {
                    self.go(to.clone());
                }
            }
        }
        ui.space(4.);
    }

    /// The song that sounds, at the foot of every page. Up opens it; to the sides it's another.
    pub fn phone_bar(&mut self, ui: &mut Ui, a: Rect) {
        let mut audio = self.audio.clone();
        // What was just asked for shows at once, not when it's ready to sound.
        let coming = self.clip_coming();
        let waits = coming.is_some();
        if let Some(t) = coming {
            let shown = Arc::make_mut(&mut audio);
            (shown.position_ms, shown.duration_ms, shown.audio_loading) = (0, t.duration_ms, true);
            shown.now_playing = Some(t);
        }
        let id = ui.make_id("mini");
        let r = ui.interact(id, a, Sense::Click);
        let kind = look::style().bar_phone;
        let (z, pad) = [(58., 10.), (46., 7.), (58., 10.)][kind.min(2)];
        let cover = sub(a, pad, pad, z, z);
        self.v.bar_cover = cover;
        let Some(song) = &audio.now_playing else {
            look::nested(corner(kind) - pad, || self.cover(ui, cover, &ImageSet::default(), kind == 1, Icon::Heart));
            text(ui, rect(cover.right() + 12., cover.center().y - 21., a.width() - z - 90., 22.), tr("Liked Songs"), 15., Weight::Semibold, WHITE);
            text(ui, rect(cover.right() + 12., cover.center().y + 1., a.width() - z - 90., 20.), tr("Ready to play"), 13., Weight::Regular, MUTED);
            if play(ui, "play", rect(a.right() - 54., cover.center().y - 21., 42., 42.), false, self.v.pending_play.is_some()) {
                self.toggle();
            } else if r.clicked() {
                self.go(Route::item(LIKED));
            }
            return;
        };
        // The light of its cover, inside the glass.
        let tint = self.art.color(&song.art).or(song.color).map_or_else(look::accent, look::light);
        ui.painter().gradient(a, corner(kind), tint.fade(0.26), tint.fade(0.03), vec2(1., 0.35));
        // Where the line is held, a finger going sideways moves the song, not to the next one.
        let line = match kind {
            2 => rect(a.left() + 58., a.bottom() - 46., a.width() - 156., 36.),
            0 => rect(cover.right() + 12., a.bottom() - 17., a.right() - cover.right() - 30., 10.),
            _ => rect(a.left() + 26., a.bottom() - 4.5, a.width() - 52., 3.),
        };
        let mut dx = 0.;
        if let Some(s) = ui.ctx.swipe().filter(|s| a.expand(6.).contains(s.from) && !(kind == 2 && line.expand(4.).contains(s.from))) {
            // A thumb goes in an arc: what's nearly sideways is sideways.
            if s.by.x.abs() * 1.3 > s.by.y.abs() {
                dx = s.by.x * 0.6;
                let way = if s.done { turned(s.by, s.speed, 48.) } else { 0 };
                if way != 0 {
                    self.turn(way);
                }
            } else if !self.v.expanded && (s.by.y < -26. || s.done && s.by.y < 0. && s.speed.y < -300.) {
                self.v.slid = true;
                self.expand_player(ui.ctx.time);
            }
        }
        if r.clicked() && !self.v.expanded {
            self.expand_player(ui.ctx.time);
        }
        let dx = ui.ctx.animate(id.with("dx"), dx, Tuning::new(if dx == 0. { 0.3 } else { 0.05 }, 0.9));
        // The cover breathes with the song.
        let breath = if audio.is_playing() && !ui.ctx.theme.reduce_motion { look::pulse().beat.clamp(0., 1.) * 1.6 } else { 0. };
        let art = cover.expand(breath);
        if song.narration.is_some() {
            dj::artwork(ui, art, &audio);
        } else {
            let round = kind == 1 || look::style().bar_cover == 1;
            look::nested(corner(kind) - pad, || self.cover(ui, art, &song.art, round, Icon::Music));
        }
        let buttons = if kind == 2 { 46. } else { 100. };
        let end = a.right() - buttons;
        let top = cover.center().y - if kind == 0 { 24. } else { 22. };
        let clip = ui.clip;
        let left = cover.right() + 12.;
        ui.clip = clip.intersect(rect(left, a.top(), end - left, a.height()));
        let old = ui.opacity;
        ui.opacity *= 1. - (dx.abs() / 130.).min(0.8);
        let chosen = audio.suggested.contains(&song.uri);
        copies::titled(ui, rect(left + dx, top, end - left, 24.), &song.title, 15.5, Weight::Bold, WHITE, chosen);
        text(ui, rect(left + dx, top + 23., end - left, 20.), &song.artist_names, 13., Weight::Regular, MUTED);
        ui.opacity = old;
        ui.clip = clip;
        let theirs = song.narration.is_none() && !local_files::is_local_uri(&song.uri);
        let y = if kind == 2 { line.center().y } else { cover.center().y - if kind == 0 { 4. } else { 0. } };
        if theirs {
            let x = if kind == 2 { a.right() - 48. } else { end + 2. };
            self.heart(ui, "fav", rect(x, cover.center().y - if kind == 0 { 24. } else { 20. }, 40., 40.), song);
        }
        let loading = audio.audio_loading || self.v.pending_play.is_some();
        let button = if kind == 2 {
            if icon(ui, "prev", rect(a.left() + 10., y - 20., 40., 40.), Icon::Backward, tr("Previous"), false) {
                self.skip(-1);
            }
            if icon(ui, "next", rect(a.right() - 48., y - 20., 40., 40.), Icon::Forward, tr("Next"), false) {
                self.skip(1);
            }
            rect(a.right() - 92., y - 21., 42., 42.)
        } else {
            rect(a.right() - 52., y - 21., 42., 42.)
        };
        if play(ui, "play", button, audio.is_playing(), loading) {
            if waits { self.end_clip() } else { self.toggle() }
        }
        let part = audio.position_ms as f32 / audio.duration_ms.max(1) as f32;
        match kind {
            2 => self.progress_line(ui, line),
            // Drawn as chosen, without a place to hold it by accident.
            0 if look::style().line > 0 => {
                let style = look::style().line;
                let drawn = matches!(style, 2 | 7) && song.narration.is_none();
                let wave = if drawn { self.shown_wave(ui, song) } else { Vec::new() };
                let star = self.star_blend(ui.ctx.time, line);
                playback::drawn_line(ui, line, part.clamp(0., 1.), style, 0., &wave, audio.is_playing(), &star);
            }
            _ => {
                let b = rect(line.left(), line.center().y - 2., line.width(), if kind == 0 { 4. } else { 2.5 });
                ui.painter().fill(b, Corner::Capsule, Color::white(0.16));
                ui.painter().fill(rect(b.left(), b.top(), b.width() * part.clamp(0., 1.), b.height()), Corner::Capsule, tint);
            }
        }
    }

    /// The whole player. Down closes it, up brings the queue, to the sides it's another song.
    pub fn phone_full(&mut self, ctx: &mut Context, screen: Rect, t: f32) {
        let audio = self.audio.clone();
        let e = edges(ctx);
        let id = Id::new("stage");
        let layer = ctx.layer(id, Order::Window);
        let mut ui = Ui::new(ctx, layer, id, screen);
        let ui = &mut ui;
        let free = self.v.pane == Pane::None && self.v.menu.is_none() && self.v.pop.is_none() && !self.dj.open;
        let mut slip = Vec2::ZERO;
        // The finger that opened it is still down: what's left of its way isn't for the queue.
        self.v.slid &= ui.ctx.swipe().is_some();
        if let Some(s) = ui.ctx.swipe().filter(|_| free && self.v.expanded && !self.v.slid) {
            let down = pulled(s.by);
            if down > 0. {
                slip.y = down;
                if s.done && (down > screen.height() * 0.18 || s.speed.y > 650.) {
                    self.v.expanded = false;
                }
            } else if s.by.x.abs() > s.by.y.abs() {
                slip.x = s.by.x;
                let way = if s.done { turned(s.by, s.speed, 60.) } else { 0 };
                if way != 0 {
                    self.turn(way);
                }
                if s.done {
                    slip.x = 0.;
                }
            } else if s.done && (s.by.y < -90. || s.speed.y < -650.) {
                self.v.pane = Pane::Queue;
            }
        }
        let loose = |ui: &mut Ui, n: &str, v: f32| ui.ctx.animate(id.with(n), v, Tuning::new(if v == 0. { 0.32 } else { 0.04 }, 0.92));
        let (dx, dy) = (loose(ui, "dx", slip.x), loose(ui, "dy", slip.y).max(0.));
        self.v.stage.open = t;
        let how = if self.extra.reduce { 3 } else { look::style().open };
        let rise = if how == 1 { (1. - t) * screen.height() } else { 0. };
        let area = screen.translate(vec2(0., dy + rise));
        ui.opacity = if how == 1 { 1. } else { (t * 1.6).min(1.) };
        ui.interact(id.with("shield"), screen, Sense::Hover);
        let shown = ui.opacity;

        // What's behind: the cover's light, or the video that was made for a phone.
        let speed = self.tune_now().speed;
        let clip = self.extra.canvas && audio.now_playing.as_ref().is_some_and(|s| s.uri == self.movie.uri);
        if clip {
            self.movie.step(ui.ctx, &self.audio, speed);
        }
        let tall = clip && self.movie.picture.is_some() && !self.movie.wide() && self.v.stage.mode == 0;
        self.v.stage.film = 0.;
        let film = ui.ctx.animate_bool(id.with("tall"), tall, Tuning::new(0.6, 1.)).clamp(0., 1.);
        let round = 34. * (dy / 60.).min(1.);
        ui.painter().gradient(area, round, Color::black(0.2), Color::black(0.5), vec2(0., 1.));
        let mut wave = look::style().waves[style::place::STAGE];
        if look::style().stage == 4 && wave.kind == 0 {
            wave.kind = 1;
        }
        let m = ui.painter().add_mask(area, round, false, Default::default());
        ui.painter().with_mask(m, |p| look::scene(p, area, &wave, style::place::STAGE, 1.));
        if film > 0.001 {
            ui.opacity = shown * film;
            self.movie.draw(ui, area, round);
            let (h, w) = (area.height(), area.width());
            let mut p = ui.painter();
            p.gradient(sub(area, 0., 0., w, 130.), 0., Color::black(0.5), Color::black(0.), vec2(0., 1.));
            p.gradient(sub(area, 0., h * 0.5, w, h * 0.5), 0., Color::black(0.), Color::black(0.72), vec2(0., 1.));
            drop(p);
            ui.opacity = shown;
        }

        let inner = rect(area.left() + e.left + 22., area.top() + e.top + 4., area.width() - e.left - e.right - 44., area.height() - e.top - e.bottom.max(8.) - 10.);
        let head = sub(inner, -8., 0., inner.width() + 16., 44.);
        if icon(ui, "down", sub(head, 0., 1., 42., 42.), Icon::ChevronDown, tr("Back to library"), false) {
            self.v.expanded = false;
        }
        let Some(song) = &audio.now_playing else {
            empty(ui, Icon::Music, tr("Choose a song"), "");
            return;
        };
        let theirs = song.narration.is_none() && !local_files::is_local_uri(&song.uri);
        if icon(ui, "more", sub(head, head.width() - 42., 1., 42., 42.), Icon::Ellipsis, tr("Track options"), false) {
            self.popup(ui.ctx, Menu::track(song.clone(), None));
        }
        let from = if audio.context_label == "Single" { song.album.as_ref().map_or("", |a| a.name.as_str()) } else { &audio.context_label };
        let mid = sub(head, 50., 0., head.width() - 100., 44.);
        center(ui, mid, from, 14., Weight::Semibold, WHITE.fade(0.86));
        if hit(ui, "ctx", mid, tr("Open context")).0.clicked() {
            self.open_context(ui.ctx);
        }

        let flat = inner.width() > inner.height();
        let foot = if flat { inner.height() - 48. } else { 292. };
        let (stage, low) = if flat {
            let w = (inner.width() * 0.44).min(inner.height() * 1.05);
            (sub(inner, 0., 46., w, inner.height() - 46.), sub(inner, w + 26., 48., inner.width() - w - 26., foot))
        } else {
            (sub(inner, 0., 50., inner.width(), inner.height() - foot - 60.), sub(inner, 0., inner.height() - foot, inner.width(), foot))
        };

        // The cover, its video or the lyrics.
        let f = if self.v.stage.old.is_none() || self.extra.reduce { 1. } else { stage::phase(ui.ctx.time, self.v.stage.since, 0.42) };
        let m = if self.extra.reduce { 1. } else { stage::phase(ui.ctx.time, self.v.stage.mode_since, 0.34) };
        if f < 1. || m < 1. {
            ui.ctx.request_repaint();
        }
        let sign = self.v.stage.sign;
        let far = stage.width() + 44.;
        let clip = ui.clip;
        if self.v.stage.mode == 1 {
            let b = rect(stage.left() - 6., stage.top(), stage.width() + 12., stage.height());
            ui.clip = clip.intersect(b);
            ui.opacity = shown * m * f;
            self.verse(ui, b.translate(vec2(sign * 60. * (1. - f), 0.)), song, audio.position_ms, true, false);
        } else if film < 0.99 {
            ui.opacity = shown * m * (1. - film);
            // It fills the width: what's round it is only air.
            let box_ = |x: f32| {
                let z = stage.width().min(stage.height() - 8.);
                let c = stage.center() + vec2(x, 0.);
                // The drawing leaves its own margins.
                Rect::from_center_size(c + vec2(0., 8.), vec2(z / 0.87, z + 43.))
            };
            if f < 1. {
                if let Some((old, _)) = self.v.stage.old.clone() {
                    self.artwork(ui, box_(-sign * far * f), &old, true, 1., 0., 1. - f * 0.4, false, stage::ArtFx::default());
                }
            }
            let x = if f < 1. { sign * far * (1. - f) } else { dx };
            self.artwork(ui, box_(x), song, false, 1., 0., 1., f >= 1. && free && dy < 4., stage::ArtFx::default());
        }
        ui.clip = clip;
        ui.opacity = shown;

        // The song.
        let y = 0.;
        let marks = if theirs { 88. } else { 0. };
        let chosen = audio.suggested.contains(&song.uri);
        let title = sub(low, 0., y, low.width() - marks, 32.);
        copies::titled(ui, title, &song.title, 23., Weight::Bold, WHITE, chosen);
        let mut targets = Vec::new();
        let by = sub(low, 0., y + 32., low.width() - marks, 24.);
        if let Some(h) = artist_links(ui, ui.make_id("by"), by, &song.artists, &song.artist_names, 16., Weight::Medium, MUTED, &mut targets) {
            self.v.expanded = false;
            self.open(ui.ctx, &h.artist.uri);
        }
        if theirs {
            if icon(ui, "keep", sub(low, low.width() - 88., y + 6., 42., 42.), Icon::Plus, "Guardar en una playlist", matches!(&self.v.menu, Some(Menu::Keep(_)))) {
                self.popup(ui.ctx, Menu::Keep(Box::new(song.clone())));
            }
            self.heart(ui, "fav", sub(low, low.width() - 42., y + 6., 42., 42.), song);
        }
        let gap = if flat { 0. } else { 8. };
        // How it sounds, and whose copy.
        let y = 62. + gap * 0.5;
        let used = self.sound_chip(ui, vec2(low.left(), low.top() + y), low.width() - 90., song);
        self.copy_switch(ui, vec2(low.left() + used + if used > 0. { 8. } else { 0. }, low.top() + y), 22.);
        let y = y + 26. + gap * 0.5;
        self.progress_line(ui, sub(low, 0., y, low.width(), 32.));
        let long = audio.duration_ms.max(1);
        let at = playback::displayed_progress(audio.position_ms, long, self.v.seek);
        text(ui, sub(low, 1., y + 26., 70., 18.), &format_ms((long as f32 * at) as u64), 12., Weight::Medium, MUTED);
        let end = format_ms(long);
        let w = ui.ctx.measure(&end, 12., Weight::Medium).x;
        text(ui, sub(low, low.width() - w - 1., y + 26., w + 4., 18.), &end, 12., Weight::Medium, MUTED);

        let y = low.top() + y + 44. + gap;
        let big = if flat { 58. } else { 70. };
        let c = vec2(low.center().x, y + big * 0.5);
        if play(ui, "play", Rect::from_center_size(c, vec2(big, big)), audio.is_playing(), audio.audio_loading || self.v.pending_play.is_some()) {
            self.toggle();
        }
        let step = (low.width() - big) * 0.5;
        let dj = audio.context_uri == rustify_core::dj::URI;
        for (x, i, name, on, z) in [
            (-(big * 0.5 + step * 0.34), Icon::Backward, tr("Previous"), false, 52.),
            (big * 0.5 + step * 0.34, Icon::Forward, tr("Next"), false, 52.),
            (-(low.width() * 0.5 - 22.), if audio.magic { Icon::ShuffleMagic } else { Icon::Shuffle }, tr("Shuffle"), audio.shuffle, 44.),
            (low.width() * 0.5 - 22., if audio.repeat == RepeatMode::Track { Icon::RepeatOne } else { Icon::Repeat }, tr("Repeat"), audio.repeat != RepeatMode::Off, 44.),
        ] {
            let b = Rect::from_center_size(c + vec2(x, 0.), vec2(z, z));
            if dj && z < 50. {
                if x > 0. && song.narration.is_some() && icon(ui, "skip-dj", b, Icon::Music, tr("Skip speech"), false) {
                    self.dj_skip_speech(ui.ctx);
                }
                continue;
            }
            if icon(ui, name, b, i, name, on) {
                match i {
                    Icon::Backward => self.skip(-1),
                    Icon::Forward => self.skip(1),
                    Icon::Repeat | Icon::RepeatOne => self.cycle_repeat_active(),
                    _ => self.toggle_shuffle_active(),
                }
            }
        }

        // The rest, in one row.
        let y = y + big + gap;
        let some = self.movie.uri != song.uri || self.movie.available != Some(false);
        let tune = self.tune_now().plain();
        let all = [
            (Icon::Connect, tr("Connect"), self.v.pane == Pane::Connect || !self.v.connect_remote.is_empty(), true),
            (Icon::Lyrics, tr("Lyrics"), self.v.stage.mode == 1, true),
            (Icon::Photo, "Vídeo", self.extra.canvas && some, some),
            (Icon::Star, "Solo la mejor parte", self.extra.star_mode, !dj),
            (Icon::Equalizer, tr("Equalizer"), self.v.pane == Pane::Equalizer || self.extra.eq_song.is_some(), true),
            (Icon::Gauge, "Velocidad y tono", self.v.pane == Pane::Tempo || !tune, true),
            (Icon::Moon, "Temporizador", self.v.sleep.is_some(), true),
            (Icon::MusicQueue, tr("Queue"), self.v.pane == Pane::Queue, true),
        ];
        let w = low.width() / all.len() as f32;
        for (n, (i, name, on, can)) in all.into_iter().enumerate() {
            let b = Rect::from_center_size(vec2(low.left() + w * (n as f32 + 0.5), y + 22.), vec2(w.min(44.), 44.));
            if n == 3 {
                if can {
                    self.star_toggle(ui, "star-mode", b);
                }
                continue;
            }
            if !ui.add_enabled(can, |ui| icon(ui, ("more", n), b, i, name, on)) {
                continue;
            }
            let pane = match n {
                0 => {
                    self.connect.refresh();
                    Pane::Connect
                }
                1 => {
                    self.show_mode(1 - self.v.stage.mode.min(1), ui.ctx.time);
                    continue;
                }
                2 => {
                    self.extra.canvas ^= true;
                    self.show_mode(0, ui.ctx.time);
                    self.save();
                    continue;
                }
                4 => Pane::Equalizer,
                5 => Pane::Tempo,
                6 => Pane::Sleep,
                _ => Pane::Queue,
            };
            self.v.pane = if self.v.pane == pane { Pane::None } else { pane };
        }
    }

    /// A panel, from below. Down closes it.
    pub fn phone_sheet(&mut self, ctx: &mut Context, a: Rect, t: f32) {
        let mut down = 0.;
        if let Some(s) = ctx.swipe().filter(|s| a.contains(s.from) && self.v.menu.is_none()) {
            down = pulled(s.by);
            if s.done && (down > 110. || s.speed.y > 650. && down > 20.) {
                self.v.pane = Pane::None;
            }
        }
        let down = ctx.animate(Id::new("sheet-dy"), down, Tuning::new(if down == 0. { 0.3 } else { 0.04 }, 0.95)).max(0.);
        let id = Id::new("sheet-shade");
        let layer = ctx.layer(id, Order::Popover);
        let screen = ctx.screen;
        let mut ui = Ui::new(ctx, layer, id, screen);
        ui.painter().fill(screen, 0., Color::black(0.5 * t * (1. - down / a.height())));
        ui.interact(id, screen, Sense::Hover);
        let shown = rect(a.left(), a.top() + down + (1. - t) * a.height(), a.width(), a.height() + 40.);
        if ctx.input.released && self.v.pane != Pane::None && self.v.seen_pane == self.v.pane && ctx.input.pointer.is_some_and(|p| p.y < shown.top() - 4.) && ctx.swipe().is_none() && t > 0.98 {
            self.v.pane = Pane::None;
        }
        let e = edges(ctx);
        let low = if e.keyboard > 0. { 4. } else { e.bottom };
        self.drawer(ctx, rect(shown.left(), shown.top() + 8., shown.width(), a.height() - 8. - low), shown, 1., 30.);
    }

    /// The small square over the other apps: only the cover, that Android puts its buttons on.
    pub fn phone_small(&mut self, ctx: &mut Context) {
        let a = ctx.screen;
        let audio = self.audio.clone();
        region(ctx, "small", a, |ui| {
            ui.painter().fill(a, 0., Color::hex(0x14121b));
            if let Some(s) = &audio.now_playing {
                let z = a.width().max(a.height());
                self.cover_ex(ui, Rect::from_center_size(a.center(), vec2(z, z)), &s.art, false, Icon::Music, false, 1., 0.);
            }
        });
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nothing_is_under_what_the_system_keeps() {
        for (w, h) in [(360., 780.), (412., 915.), (384., 832.), (915., 412.)] {
            let e = Edges { left: 0., top: 32., right: 0., bottom: 24., keyboard: 0. };
            for mini in 0..3 {
            let f = frame(vec2(w, h), e, mini);
            assert!(f.side.bottom() <= h - 24. && f.tools.top() >= 32., "{w}x{h}");
            assert!(!f.side.intersects(&f.bar) && !f.bar.intersects(&f.tools) && !f.tools.intersects(&f.body));
            assert!(f.side.right() <= w && f.bar.left() >= 0. && h - f.low <= f.bar.top());
            // With the keyboard the end of the page can still be seen.
            let k = frame(vec2(w, h), Edges { keyboard: 300., ..e }, mini);
            assert!(k.low >= 300. && k.drawer.bottom() <= h - 300.);
            }
        }
    }
}
