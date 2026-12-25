//! The video in a small square over the whole app, or the artist's card for the songs that
//! have none. It goes wherever it's left, stays when the listening view is closed, and moves
//! nothing of what's under it.
use super::*;

#[derive(Default)]
pub struct Square {
    /// The view was closed with the video in it: it goes on outside, until it's closed.
    pub out: bool,
    /// Whether the view was open with the video in it, the frame before.
    filmed: bool,
    /// Where it is on screen, while it is.
    pub at: Option<Rect>,
    grip: Option<Grip>,
    /// The panel it made way for, and whether it was then put by hand, which is what counts.
    way: Option<(Pane, Rect, bool)>,
}
/// The hand on it.
struct Grip {
    from: Rect,
    pointer: Vec2,
    /// Taken by a corner, to stretch it: at the right, and at the bottom.
    corner: Option<(bool, bool)>,
    far: bool,
    now: Rect,
}
const ROUND: f32 = 20.;

/// Near an edge it goes to it, as if it pulled.
fn pulled(v: f32, a: f32, b: f32) -> f32 {
    let v = v.clamp(a, b.max(a));
    if v - a < 14. { a } else if b - v < 14. { b.max(a) } else { v }
}
/// What stretching a corner by `d` leaves of `from`; the opposite one stays.
fn stretched(from: Rect, corner: (bool, bool), d: Vec2, long: (f32, f32), room: Rect) -> Rect {
    let (right, bottom) = corner;
    let shape = from.height() / from.width();
    let grown = |d: f32, more: bool| if more { d } else { -d };
    let wide = from.width() + (grown(d.x, right) + grown(d.y, bottom) / shape) * 0.5;
    // As far as it can go without leaving the room there is.
    let most_w = if right { room.right() - from.left() } else { from.right() - room.left() };
    let most_h = if bottom { room.bottom() - from.top() } else { from.bottom() - room.top() };
    let top = long.1.min(most_w).min(most_h / shape);
    let w = wide.clamp(long.0.min(top), top);
    let h = w * shape;
    rect(if right { from.left() } else { from.right() - w }, if bottom { from.top() } else { from.bottom() - h }, w, h)
}

impl Desk {
    /// Whether the small square is there now, in the view or outside it.
    pub fn film_floats(&self) -> bool {
        self.extra.canvas && self.audio.now_playing.is_some() && if self.v.expanded { self.extra.small_film } else { self.v.square.out }
    }
    fn square_film(&self, song: &Track) -> bool {
        self.movie.uri == song.uri && self.movie.picture.is_some()
    }
    /// Its usual width, or height for one made for a phone, and its shape.
    fn square_size(&self, room: Rect, song: &Track) -> (Vec2, f32) {
        // The film keeps its shape; a picture is a square.
        let shape = if self.square_film(song) { self.movie.aspect() } else { 1. };
        let long = (room.width() * 0.25).clamp(210., 380.);
        let w = if shape > 1. { long } else { long * 0.62 };
        let usual = vec2(w, w / shape);
        let usual = usual * (room.height() * 0.6 / usual.y).min(1.);
        let k = self.extra.film_size.unwrap_or(1.);
        let k = k.min(room.width() * 0.9 / usual.x).min(room.height() * 0.94 / usual.y);
        (usual * k, usual.x)
    }
    /// Over everything but the player. `top` is where the window's own bar ends.
    pub fn square(&mut self, ctx: &mut Context, top: f32) {
        let open = self.v.expanded;
        if self.v.square.filmed && !open {
            // The view goes down and the video stays.
            self.v.square.out = true;
        }
        self.v.square.filmed = open && self.extra.canvas && (self.extra.small_film || self.movie.picture.is_some());
        if open && !self.extra.canvas {
            self.v.square.out = false;
        }
        let id = Id::new("film-square");
        let there = self.film_floats() && !ctx.software_renderer();
        let t = ctx.animate_bool(id, there, Tuning::new(0.32, 0.92)).clamp(0., 1.);
        let song = self.audio.now_playing.clone().filter(|_| t > 0.01);
        let Some(song) = song else {
            (self.v.square.at, self.v.square.grip) = (None, None);
            return;
        };
        let (audio, speed) = (self.audio.clone(), self.tune_now().speed);
        self.movie.step(ctx, &audio, speed);
        let (screen, bar) = (ctx.screen, self.v.frame.bar);
        let (up, down) = if look::style().bar_top { (bar.bottom() + 8., screen.height() - 12.) } else { (top + 4., bar.top() - 12.) };
        let room = rect(14., up, screen.width() - 28., down - up);
        let (size, usual) = self.square_size(room, &song);
        // Kept as a part of the room, for when the window changes.
        let free = vec2((room.width() - size.x).max(0.), (room.height() - size.y).max(0.));
        let (px, py) = self.extra.film_at.unwrap_or((1., 1.));
        let mut to = Rect::from_min_size(room.min + vec2(free.x * px.clamp(0., 1.), free.y * py.clamp(0., 1.)), size);
        // A panel that opens on it pushes it aside, and lets it come back when it closes. Only
        // then: once it's moved by hand, there it stays.
        let (pane, held) = (self.v.pane, self.v.pane_held);
        let panel = if pane != Pane::None { Some(self.v.pane_rect) } else { self.dj.open.then_some(self.dj.place) };
        let way = &mut self.v.square.way;
        *way = match (*way, panel) {
            (_, None) => None,
            // While the panel is in the hand it doesn't run from it.
            (Some((was, _, by_hand)), Some(p)) if was == pane && !held => Some((pane, p, by_hand)),
            (was, Some(p)) if was.is_none_or(|w| w.0 != pane) => Some((pane, p, false)),
            (was, _) => was,
        };
        if let Some((_, p, false)) = *way {
            to = frame::aside(to, p, room, 12., 150.);
        }
        let held = self.v.square.grip.as_ref().filter(|g| g.far).map(|g| g.now);
        if let Some(now) = held {
            to = now;
        }
        // As springy as the panel that pushes it.
        let quick = if held.is_some() { Tuning::new(0.03, 1.) } else if self.v.square.way.is_some() { Tuning::new(0.44, 0.74) } else { Tuning::new(0.36, 0.86) };
        let at = |ctx: &mut Context, n: &str, v: f32| ctx.animate(id.with(n), v, quick);
        if self.v.square.at.is_none() {
            // It appears in its place, not coming from where it was another time.
            for (n, v) in [("x", to.left()), ("y", to.top()), ("w", to.width()), ("h", to.height())] {
                ctx.animate(id.with(n), v, Tuning::new(0.0001, 1.));
            }
        }
        let b = rect(at(ctx, "x", to.left()), at(ctx, "y", to.top()), at(ctx, "w", to.width()), at(ctx, "h", to.height()));
        self.v.square.at = Some(b);
        // It stretches towards where it goes, like a drop, and gathers itself on arriving.
        let pull = if ctx.theme.reduce_motion || held.is_some() { vec2(0., 0.) } else { (to.center() - b.center()) * 0.0009 };
        let (dx, dy) = (pull.x.abs().min(0.12), pull.y.abs().min(0.12));
        let b = b.scale_from_center((0.9 + 0.1 * t) * (1. + dx - dy * 0.6), (0.9 + 0.1 * t) * (1. + dy - dx * 0.6));

        let layer = ctx.layer(id, Order::Popover);
        let mut ui = Ui::new(ctx, layer, id, b);
        let ui = &mut ui;
        ui.opacity = t;
        let r = ui.interact(id, b, Sense::Drag);
        let near = ui.ctx.animate_bool(id.with("near"), there && (r.hovered || r.held), Tuning::SNAP).clamp(0., 1.);
        let close = sub(b, b.width() - 38., 8., 30., 30.);
        let play = Rect::from_center_size(b.center(), vec2(46., 46.));
        let corner_at = |p: Vec2| {
            let (l, r) = (p.x - b.left() < 18., b.right() - p.x < 18.);
            let (t, d) = (p.y - b.top() < 18., b.bottom() - p.y < 18.);
            ((l || r) && (t || d) && !close.shrink(4.).contains(p)).then_some((r, d))
        };
        if let Some(p) = ui.ctx.input.pointer.filter(|_| r.hovered || r.held) {
            let corner = self.v.square.grip.as_ref().map_or_else(|| corner_at(p), |g| g.corner);
            ui.ctx.cursor = match corner {
                Some((r, d)) if r == d => rust_glass::context::Cursor::ResizeNwse,
                Some(_) => rust_glass::context::Cursor::ResizeNesw,
                None => rust_glass::context::Cursor::Pointer,
            };
            if r.pressed && there {
                self.v.square.grip = Some(Grip { from: b, pointer: p, corner: corner_at(p), far: false, now: b });
            }
            if let Some(g) = &mut self.v.square.grip {
                let d = p - g.pointer;
                g.far |= d.length() > 5.;
                g.now = match g.corner {
                    Some(c) => stretched(g.from, c, d, (170., usual * 2.4), room),
                    None => {
                        let to = g.from.min + d;
                        let to = vec2(pulled(to.x, room.left(), room.right() - g.from.width()), pulled(to.y, room.top(), room.bottom() - g.from.height()));
                        Rect::from_min_size(to, g.from.size())
                    }
                };
                ui.ctx.request_repaint();
            }
        }
        if !r.held {
            if let Some(g) = self.v.square.grip.take().filter(|_| r.released) {
                let p = r.pointer.unwrap_or(g.pointer);
                if g.far {
                    if let Some(way) = &mut self.v.square.way {
                        way.2 = true;
                    }
                    let part = |v: f32, a: f32, free: f32| if free > 1. { ((v - a) / free).clamp(0., 1.) } else { 1. };
                    if g.corner.is_some() {
                        self.extra.film_size = Some((g.now.width() / usual).clamp(0.4, 2.4));
                    }
                    self.extra.film_at = Some((part(g.now.left(), room.left(), room.width() - g.now.width()), part(g.now.top(), room.top(), room.height() - g.now.height())));
                } else if close.contains(p) {
                    if open {
                        self.extra.canvas = false;
                    } else {
                        self.v.square.out = false;
                    }
                } else if play.contains(p) {
                    self.toggle();
                } else {
                    // It grows to the whole view, which opens if it wasn't.
                    self.extra.small_film = false;
                    if !open {
                        self.expand_player(ui.ctx.time);
                        self.show_mode(0, ui.ctx.time);
                    }
                }
                self.save();
            }
        }
        if r.hovered && self.v.right_twice {
            (self.extra.film_at, self.extra.film_size) = (None, None);
            self.save();
        }
        if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Button, b) {
            n.label(tr("Vídeo en toda la vista"));
        }
        let none = self.movie.uri == song.uri && self.movie.available == Some(false);
        ui.painter().shadow(b, ROUND, 26., Color::black(0.5));
        if song.narration.is_some() {
            let m = ui.painter().add_mask(b, ROUND, false, Default::default());
            ui.mask = m;
            dj::artwork(ui, b, &audio);
            ui.mask = 0;
        } else if self.square_film(&song) {
            self.movie.draw(ui, b, ROUND);
        } else {
            self.artist_card(ui, b, &song, ROUND, none);
        }
        let mut p = ui.painter();
        if near > 0.01 {
            let m = p.add_mask(b, ROUND, false, Default::default());
            p.with_mask(m, |p| p.gradient(rect(b.left(), b.top(), b.width(), 56.), 0., Color::black(0.55 * near), Color::black(0.), vec2(0., 1.)));
            p.icon(vec2(b.left() + 23., b.top() + 23.), 17., Icon::Expand, WHITE.fade(near));
            p.icon(close.center(), 17., Icon::Close, WHITE.fade(near));
            p.fill(play, Corner::Capsule, Color::black(0.42 * near));
            p.icon(play.center(), 21., if audio.is_on() { Icon::Pause } else { Icon::Play }, WHITE.fade(near));
        }
        p.stroke(b, ROUND, 1.2, Color::white(0.24 + 0.2 * near));
    }
    /// Who sings: the photo and the name, or the cover until it's here.
    fn artist_card(&mut self, ui: &mut Ui, b: Rect, song: &Track, round: f32, none: bool) {
        let who = song.artists.first().filter(|a| none && !a.uri.is_empty()).cloned();
        let mut art = song.art.clone();
        let mut name = song.artist_names.clone();
        if let Some(who) = who {
            let route = Route::item(&who.uri);
            if youtube::is_artist(&who.uri) || who.uri.starts_with("spotify:artist:") {
                self.ensure(&route);
            }
            name = who.name;
            if let Some(Page::Artist(a)) = self.pages.get(&route).map(|p| p.as_ref()) {
                if !a.art.sources.is_empty() {
                    art = a.art.clone();
                }
            }
        }
        if let Some(url) = art.pick(640) {
            self.art.lookup(ui.ctx, &self.jobs, url);
        }
        let picture = self.art.picture(&art);
        let mut p = ui.painter();
        let m = p.add_mask(b, round, false, Default::default());
        p.with_mask(m, |p| {
            p.fill(b, 0., Color::hex(0x16131f));
            if let Some(id) = picture {
                // Faces are in the upper half.
                let side = b.width().max(b.height());
                p.image(rect(b.center().x - side * 0.5, b.top() - (side - b.height()) * 0.28, side, side), 0., id, UV, WHITE);
            }
            let low = rect(b.left(), b.bottom() - b.height() * 0.5, b.width(), b.height() * 0.5);
            p.gradient(low, 0., Color::black(0.), Color::black(0.7), vec2(0., 1.));
        });
        let _ = p;
        text(ui, rect(b.left() + 14., b.bottom() - 36., b.width() - 28., 28.), &name, 15.5, Weight::Semibold, WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_corner_stretches_it_and_the_opposite_one_stays() {
        let room = rect(0., 0., 1000., 600.);
        let from = rect(600., 300., 320., 180.);
        for (corner, d) in [((true, true), vec2(40., 22.)), ((false, false), vec2(-40., -22.)), ((true, false), vec2(40., -22.)), ((false, true), vec2(-40., 22.))] {
            let b = stretched(from, corner, d, (170., 900.), room);
            assert!(b.width() > 340. && (b.height() / b.width() - 180. / 320.).abs() < 0.001, "{b:?}");
            assert_eq!(if corner.0 { b.left() - from.left() } else { b.right() - from.right() }, 0.);
            assert!((if corner.1 { b.top() - from.top() } else { b.bottom() - from.bottom() }).abs() < 0.01);
            // However far it's taken, it's inside, and never too small.
            let big = stretched(from, corner, d * 90., (170., 900.), room);
            assert!(big.left() >= -0.1 && big.top() >= -0.1 && big.right() <= 1000.1 && big.bottom() <= 600.1, "{big:?}");
            assert!((stretched(from, corner, d * -90., (170., 900.), room).width() - 170.).abs() < 0.01);
        }
    }
}
