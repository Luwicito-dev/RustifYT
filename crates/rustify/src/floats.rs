//! Small windows that stay above other apps: the player, the lyrics and the queue.
//! Each has its own drawing context, so each keeps its own copy of the covers it shows.
use super::*;
use rust_glass::context::HostCommand;
use rust_glass::Float;

/// Where a small window was left.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Place {
    at: Option<(i32, i32)>,
    size: Option<(f32, f32)>,
    /// The mini player: whether that size is the one of its cover alone, and the other one's.
    whole: bool,
    other: Option<(f32, f32)>,
    /// Its own pin; while it has none, what is set for all of them.
    low: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mini,
    Lyrics,
    Queue,
}
impl Kind {
    pub const ALL: [Self; 3] = [Self::Mini, Self::Lyrics, Self::Queue];
    fn title(self) -> &'static str {
        match self {
            Self::Mini => "Mini reproductor",
            Self::Lyrics => "Letra",
            Self::Queue => "Cola",
        }
    }
    /// Usual and smallest size.
    fn sizes(self) -> ((f32, f32), (f32, f32)) {
        match self {
            Self::Mini => ((372., 116.), (290., 108.)),
            Self::Lyrics => ((400., 460.), (280., 170.)),
            Self::Queue => ((360., 500.), (280., 240.)),
        }
    }
}

pub struct Open {
    pub kind: Kind,
    pub art: Art,
    glow: Option<ImageId>,
    window: Option<Arc<Window>>,
    /// Covers that came for it, until its next frame.
    arrived: Vec<(String, Picture)>,
    /// The volume was just changed here.
    volume_at: f64,
    /// The system knows how this window is framed.
    framed: bool,
    /// The press began on its cover, which moves the window as the rest does.
    held: bool,
}

/// Where to draw: the window, or its smallest size while it still has that of its other form.
fn room(ctx: &Context, kind: Kind) -> Rect {
    let (a, least) = (ctx.screen, kind.sizes().1);
    rect(a.left(), a.top(), a.width().max(least.0), a.height().max(least.1))
}
fn float_corner(ctx: &Context) -> f32 {
    (24. * ctx.theme.round).clamp(6., 36.)
}
/// From this height the mini player is a cover with the controls over it.
const TALL: f32 = 190.;
/// The mini player gathered around its cover: the usual side, as tall as with its buttons, and
/// the smallest.
const WHOLE: (f32, f32) = (116., 84.);

/// What a click on a cover does, on a small glass disc.
fn sign(ui: &mut Ui, at: Vec2, size: f32, glow: f32, on: bool) {
    if glow < 0.01 {
        return;
    }
    let mut p = ui.painter();
    let disc = Rect::from_center_size(at, vec2(size, size));
    p.fill(disc, Corner::Capsule, Color::black(0.3 * glow));
    p.gradient(disc, Corner::Capsule, Color::white(0.24 * glow), Color::white(0.06 * glow), vec2(0.3, 1.));
    p.stroke(disc, Corner::Capsule, 1., Color::white(0.4 * glow));
    p.icon(at, size * 0.46, if on { Icon::Pause } else { Icon::Play }, WHITE.fade(glow));
}

impl Place {
    /// How big it is with that form.
    fn sized(&self, whole: bool) -> Option<(f32, f32)> {
        if self.whole == whole {
            self.size
        } else if whole {
            // Gathered it's as tall as it was, so its cover doesn't change.
            self.size.map(|(_, h)| if h < TALL { h.max(WHOLE.1) } else { WHOLE.0 }).map(|side| (side, side))
        } else {
            self.other
        }
    }
}

impl Desk {
    fn float_low(&self, kind: Kind) -> bool {
        self.extra.places[kind as usize].low.unwrap_or(self.extra.float_low)
    }
    /// Whether every one of them stays above the other apps.
    pub fn floats_high(&self) -> bool {
        !Kind::ALL.into_iter().any(|k| self.float_low(k))
    }
    pub fn set_floats_high(&mut self, on: bool) {
        self.extra.float_low = !on;
        self.extra.places.iter_mut().for_each(|p| p.low = None);
        self.save();
    }
    pub fn floating(&self, kind: Kind) -> bool {
        self.floats.iter().any(|f| f.kind == kind)
    }
    pub fn toggle_float(&mut self, kind: Kind) {
        // A phone has one window.
        if self.fingers() {
            return;
        }
        if let Some(f) = self.floats.iter().find(|f| f.kind == kind) {
            // One behind other windows is wanted back, not closed.
            if !f.window.as_ref().is_some_and(|w| chrome::uncover(w)) {
                self.close_float(kind as u32);
            }
        } else {
            self.floats.push(Open {
                kind,
                art: Art::default(),
                glow: None,
                window: None,
                arrived: Vec::new(),
                volume_at: -9.,
                framed: false,
                held: false,
            });
        }
    }
    /// It goes back to where it opens the first time, as big as then.
    pub fn float_home(&mut self, kind: Kind) {
        let Some(w) = self.floats.iter().find(|f| f.kind == kind).and_then(|f| f.window.as_ref()) else { return };
        let Some(m) = w.current_monitor().or_else(|| w.primary_monitor()) else { return };
        let (p, s, k) = (m.position(), m.size(), m.scale_factor());
        let size = self.float_sizes(kind).0;
        let _ = w.request_inner_size(rust_glass::winit::dpi::LogicalSize::new(size.0, size.1));
        // As `rust_glass::app` places them: above the clock, each a little further from it.
        let gap = (24. * k) as i32;
        let long = |v: f32| (v as f64 * k) as i32;
        let x = p.x + s.width as i32 - long(size.0) - gap;
        let y = p.y + s.height as i32 - long(size.1) - gap * 3 - kind as i32 * gap * 2;
        w.set_outer_position(rust_glass::winit::dpi::PhysicalPosition::new(x.max(p.x), y.max(p.y)));
    }
    fn mini_whole(&self, kind: Kind) -> bool {
        kind == Kind::Mini && self.extra.style.mini == 1
    }
    fn float_sizes(&self, kind: Kind) -> ((f32, f32), (f32, f32)) {
        if self.mini_whole(kind) { ((WHOLE.0, WHOLE.0), (WHOLE.1, WHOLE.1)) } else { kind.sizes() }
    }
    /// The mini player takes its other form, from the sides of the screen it's closest to.
    fn fit_mini(&mut self, n: usize) {
        use rust_glass::winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
        let whole = self.mini_whole(Kind::Mini);
        let place = &mut self.extra.places[Kind::Mini as usize];
        let changes = place.whole != whole;
        if changes {
            *place = Place { size: place.sized(whole), other: place.size, whole, ..*place };
        }
        let place = *place;
        let (usual, least) = self.float_sizes(Kind::Mini);
        let f = &self.floats[n];
        let Some(w) = f.window.as_ref().filter(|_| changes || !f.framed) else { return };
        chrome::keep_square(w, whole);
        w.set_min_inner_size(Some(LogicalSize::new(least.0, least.1)));
        if !changes || !f.framed {
            return;
        }
        let k = w.scale_factor();
        let size = place.size.unwrap_or(usual);
        let to: PhysicalSize<u32> = LogicalSize::new(size.0, size.1).to_physical(k);
        let from = w.outer_size();
        if let (Ok(at), Some(m)) = (w.outer_position(), w.current_monitor()) {
            let (p, s) = (m.position(), m.size());
            let near = |at: i32, from: u32, to: u32, start: i32, long: u32| {
                let (from, to, long) = (from as i32, to as i32, long as i32);
                let at = if at + from / 2 > start + long / 2 { at + from - to } else { at };
                at.clamp(start, (start + long - to).max(start))
            };
            w.set_outer_position(PhysicalPosition::new(near(at.x, from.width, to.width, p.x, s.width), near(at.y, from.height, to.height, p.y, s.height)));
        }
        let _ = w.request_inner_size(to);
    }
    /// Whether the other button was just pressed twice in the same place.
    pub fn note_right(&mut self, ctx: &Context) {
        self.v.right_twice = false;
        if let Some(at) = ctx.input.pointer.filter(|_| ctx.input.secondary_clicked) {
            let (last, when) = self.v.right_last;
            self.v.right_twice = ctx.time - when < 0.45 && (at - last).length() < 8.;
            self.v.right_last = (at, if self.v.right_twice { -9. } else { ctx.time });
        }
    }
    pub fn close_float(&mut self, key: u32) {
        self.floats.retain(|f| f.kind as u32 != key);
        self.save();
    }
    pub fn float_list(&self) -> Vec<Float> {
        self.floats
            .iter()
            .map(|f| {
                let (size, min_size) = self.float_sizes(f.kind);
                let left = self.extra.places[f.kind as usize];
                Float {
                    key: f.kind as u32,
                    title: format!("RustifYT · {}", tr(f.kind.title())),
                    size: left.sized(self.mini_whole(f.kind)).unwrap_or(size),
                    min_size,
                    at: left.at,
                    on_top: !self.float_low(f.kind),
                }
            })
            .collect()
    }
    pub fn float_window(&mut self, key: u32, window: Arc<Window>) {
        if let Some(f) = self.floats.iter_mut().find(|f| f.kind as u32 == key) {
            f.window = Some(window);
        }
    }
    /// A cover, for every window that asked for it.
    pub fn picture(&mut self, ctx: &mut Context, url: String, data: Picture) {
        for f in &mut self.floats {
            if f.art.wants(&url) {
                f.arrived.push((url.clone(), data.clone()));
            }
        }
        if self.art.wants(&url) {
            self.art.insert(ctx, url, data);
        }
    }

    pub fn draw_float(&mut self, key: u32, ctx: &mut Context) {
        let Some(n) = self.floats.iter().position(|f| f.kind as u32 == key) else { return };
        // What the main window shows stays as it was: only the covers and the clock are borrowed.
        std::mem::swap(&mut self.art, &mut self.floats[n].art);
        let shown = self.audio.clone();
        if self.v.connect_remote.is_empty() && !cfg!(test) {
            self.audio = self.player.snapshot();
        }
        let targets = std::mem::take(&mut self.v.right_targets);
        let menu = self.v.menu.is_some();
        for (url, data) in std::mem::take(&mut self.floats[n].arrived) {
            self.art.insert(ctx, url, data);
        }

        let kind = self.floats[n].kind;
        if kind == Kind::Mini {
            self.fit_mini(n);
        }
        if !std::mem::replace(&mut self.floats[n].framed, true) {
            if let Some(w) = &self.floats[n].window {
                chrome::float_frame(w, kind as u32, ctx.see_through);
            }
        }
        // Dressed as the whole app each frame, and here with their own glass if they have it.
        look::zone(ctx, &look::style().float_skin);
        let g = *self.floats[n].glow.get_or_insert_with(|| glow(ctx));
        let audio = self.audio.clone();
        let song = audio.now_playing.clone();
        let color = song.as_ref().and_then(|t| t.color.or_else(|| self.art.color(&t.art)));
        let cover = song.as_ref().map(|t| &t.art).filter(|a| !a.sources.is_empty() && self.extra.style.back != 4);
        let whole = self.mini_whole(kind);
        self.floats[n].held = false;
        // What each button does is seen, and their names would cover the rest.
        ctx.no_tooltips = kind == Kind::Mini || !self.extra.tips;
        self.behind(ctx, cover, g, color.unwrap_or(0x9a60ac));
        let mut close = match kind {
            Kind::Mini if whole => self.mini_cover(ctx, n, &audio),
            Kind::Mini => self.mini(ctx, n, &audio),
            Kind::Lyrics | Kind::Queue => self.sheet(ctx, n, &audio),
        };

        if ctx.input.take_key(Key::Space) {
            self.toggle();
        }
        if ctx.input.take_key(Key::Right) && !ctx.input.held {
            self.skip(1);
        }
        if ctx.input.take_key(Key::Left) && !ctx.input.held {
            self.skip(-1);
        }
        close |= ctx.input.take_key(Key::Escape);
        self.note_right(ctx);
        let home = self.v.right_twice;
        // Anywhere that is not a button moves the window.
        if ctx.input.pressed && (self.floats[n].held || !ctx.any_active()) {
            if let Some(w) = &self.floats[n].window {
                chrome::carry(w);
            }
        }
        if audio.is_playing() {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else {
            ctx.request_repaint_after(Duration::from_millis(700));
        }
        self.art.trim(ctx);
        if let Some(w) = self.floats.get(n).and_then(|f| f.window.as_ref()) {
            let size = w.inner_size().to_logical::<f32>(w.scale_factor());
            self.extra.places[kind as usize] = Place {
                at: w.outer_position().ok().map(|p| (p.x, p.y)),
                size: Some((size.width, size.height)),
                ..self.extra.places[kind as usize]
            };
        }
        self.v.right_targets = targets;
        if !menu {
            // Menus open in the main window, far from the pointer.
            self.v.menu = None;
        }
        self.audio = shown;
        // Still there unless its own close button was used.
        if let Some(f) = self.floats.iter_mut().find(|f| f.kind == kind) {
            std::mem::swap(&mut self.art, &mut f.art);
        }
        // Opened now that the covers are back in their place.
        if let Some(other) = self.v.float_next.take() {
            self.toggle_float(other);
        }
        if home {
            self.float_home(kind);
        } else if close {
            self.close_float(key);
        }
    }

    /// What the window rests on: the cover in movement, or the desktop itself behind tinted glass.
    fn behind(&mut self, ctx: &mut Context, cover: Option<&ImageSet>, g: ImageId, color: u32) {
        let s = look::style();
        let clear = s.float == 1 && ctx.see_through;
        let a = ctx.screen;
        if clear {
            // Windows' own blur turns flat in windows that aren't the active one, and these
            // almost never are: a color of the song is enough to read over anything.
            let (h, sat, _) = Color::hex(color).to_hsv();
            let dark = (0.5 + 0.25 * (s.veil - 1.) + 0.2 * (s.milk - 0.22)).clamp(0.2, 0.92);
            let tone = |v: f32| Color::from_hsv(h, (sat * 0.9).min(0.6), v).fade(dark);
            ctx.background().gradient(a, 0., tone(0.24), tone(0.09), vec2(0.3, 1.));
        }
        ctx.clear_color = if clear { Color::TRANSPARENT } else { Color::hex(0x100d1c) };
        if !clear {
            let back = if s.back == 0 || s.back == style::FILM_BACK { 1 } else { s.back };
            self.art.backdrop(ctx, cover, g, color, back, 0.62);
        }
        // Where the system lets through, the window is only its glass: no frame around.
        ctx.window_corner = float_corner(ctx);
        if (s.waves[style::place::FLOATS].kind > 0 || s.back < 2) && self.audio.is_playing() && !ctx.theme.reduce_motion {
            ctx.request_repaint_after(Duration::from_secs_f64(self.wave_pace()));
        }
    }
    /// The glass the whole window is, and what moves inside it.
    fn skin(&self, ui: &mut Ui, a: Rect, power: f32) {
        let corner = if ui.ctx.see_through { ui.ctx.window_corner } else { 8. };
        look::pane(ui, a, corner);
        if ui.ctx.clear_color.a >= 1. {
            let e = ui.ctx.theme.edge;
            let mut p = ui.painter();
            if e.width > 0. {
                p.stroke_gradient(a, corner, e.width, e.from, e.to);
            } else {
                p.stroke_gradient(a, corner, 1., Color::white(0.5), Color::white(0.1));
            }
        }
        look::wave_in(ui, a, corner, a, style::place::FLOATS, power);
    }

    /// Go to the app, keep above, close, and the other form of the mini player. `t` is how
    /// visible they are.
    fn float_buttons(&mut self, ui: &mut Ui, right: f32, top: f32, t: f32, kind: Kind) -> bool {
        let mini = kind == Kind::Mini;
        let high = !self.float_low(kind);
        if t < 0.02 {
            return false;
        }
        let base = ui.opacity;
        ui.opacity = base * t;
        let at = |n: f32| rect(right - 28. * n, top, 26., 26.);
        // The smallest cover only has room for two.
        let room = right > 124.;
        if room && icon(ui, "to-app", at(3.), Icon::ArrowsOut, "Abrir RustifYT", false) {
            ui.ctx.host_commands.push(HostCommand::Show);
        }
        if room && icon(ui, "on-top", at(if mini { 4. } else { 2. }), Icon::Pin, "Siempre encima", high) {
            self.extra.places[kind as usize].low = Some(high);
            self.save();
        }
        if mini {
            let whole = self.extra.style.mini == 1;
            if icon(ui, "mini-form", at(2.), if whole { Icon::Expand } else { Icon::Pip }, if whole { "Con botones" } else { "Solo la portada" }, false) {
                self.extra.style.mini = !whole as usize;
                self.save();
                ui.ctx.request_repaint();
            }
        }
        let close = icon(ui, "float-close", at(1.), Icon::Close, tr("Close"), false);
        ui.opacity = base;
        close
    }

    fn mini(&mut self, ctx: &mut Context, n: usize, audio: &PlayerState) -> bool {
        let a = room(ctx, Kind::Mini);
        let tall = a.height() >= TALL;
        let inside = ctx.input.pointer.is_some();
        let over = ctx.animate_bool(Id::new("mini-over"), inside, Tuning::SMOOTH).clamp(0., 1.);
        if inside && ctx.input.scroll.y != 0. {
            let v = (audio.volume + ctx.input.scroll.y / 56. * 0.05).clamp(0., 1.);
            self.set_volume_active(v);
            self.floats[n].volume_at = ctx.time;
        }
        let loud = ctx.time - self.floats[n].volume_at < 1.2;
        let mut close = false;
        region(ctx, "mini", a, |ui| {
            self.skin(ui, a, if tall { 0.8 } else { 0.7 });
            let empty = ImageSet::default();
            let (art, title, by) = match &audio.now_playing {
                Some(t) => (&t.art, t.title.as_str(), t.artist_names.as_str()),
                None => (&empty, "Nada sonando", "Elige una canción en RustifYT"),
            };
            let by = if loud { tf("Volumen {n} %", &[("n", &(audio.volume * 100.).round().to_string())]) } else { by.to_owned() };
            let has = |n: usize| look::style().mini_hide >> n & 1 == 0;
            let round = look::style().float_cover == 1;
            if tall {
                // The cover fills the window; words and buttons rest on its lower part.
                let side = (a.height() - 176.).min(a.width() - 44.).max(40.);
                if has(0) {
                    self.mini_art(ui, n, rect(a.center().x - side * 0.5, a.top() + 40., side, side), art, round, audio);
                }
                let base = a.bottom() - 126.;
                let wide = a.width() - 40.;
                if has(1) {
                    center(ui, rect(a.left() + 20., base, wide, 24.), title, 16., Weight::Bold, WHITE);
                }
                if has(2) || loud {
                    let line = self.line_now(audio);
                    let under = line.as_deref().filter(|_| !loud).unwrap_or(&by);
                    center(ui, rect(a.left() + 20., base + 23., wide, 20.), under, 13., Weight::Medium, MUTED);
                }
                if has(3) {
                    self.mini_progress(ui, rect(a.left() + 20., a.bottom() - 36., wide, 26.));
                }
                self.mini_buttons(ui, vec2(a.center().x, base + 68.), wide, audio);
            } else {
                let side = a.height() - 26.;
                if has(0) {
                    self.mini_art(ui, n, rect(a.left() + 13., a.top() + 13., side, side), art, round, audio);
                }
                let x = a.left() + if has(0) { side + 26. } else { 20. };
                let w = a.right() - 16. - x;
                // Room for the buttons while they show.
                let room = w - 116. * over;
                if has(1) {
                    let chosen = audio.now_playing.as_ref().is_some_and(|t| audio.suggested.contains(&t.uri));
                    copies::titled(ui, rect(x, a.top() + 11., room, 22.), title, 15., Weight::Bold, WHITE, chosen);
                }
                if has(2) || loud {
                    // It takes the place of the title when there's none.
                    let top = if has(1) { 31. } else { 16. };
                    text(ui, rect(x, a.top() + top, if has(1) { w } else { room }, 19.), &by, 12.5, Weight::Medium, MUTED);
                }
                if has(3) {
                    self.mini_progress(ui, rect(x, a.bottom() - 27., w, 24.));
                }
                self.mini_buttons(ui, vec2(x + w * 0.5, a.bottom() - if has(3) { 44. } else { 34. }), w, audio);
            }
            close = self.float_buttons(ui, a.right() - 8., a.top() + 9., over, Kind::Mini);
        });
        close
    }

    /// The cover of the mini player with its buttons: a click pauses or goes on, with no
    /// sign over it.
    fn mini_art(&mut self, ui: &mut Ui, n: usize, a: Rect, art: &ImageSet, round: bool, audio: &PlayerState) {
        let (r, _) = hit(ui, "cover", a, if audio.is_on() { tr("Pause") } else { tr("Play") });
        self.floats[n].held = r.pressed;
        let d = press(ui, &r);
        self.cover(ui, a.shrink(1.5 * d), art, round, Icon::Music);
        if r.clicked() && !chrome::dragged() && audio.now_playing.is_some() {
            self.toggle();
        }
    }

    /// The same glass gathered around its cover, which stays as it was. A click on it pauses or
    /// goes on; taken by it, the window moves.
    fn mini_cover(&mut self, ctx: &mut Context, n: usize, audio: &PlayerState) -> bool {
        let a = ctx.screen;
        let side = a.width().min(a.height());
        let round = look::style().float_cover == 1 && ctx.see_through;
        if round {
            ctx.window_corner = side * 0.5;
        }
        let inside = ctx.input.pointer.is_some();
        let over = ctx.animate_bool(Id::new("cover-over"), inside, Tuning::SMOOTH).clamp(0., 1.);
        if inside && ctx.input.scroll.y != 0. {
            self.set_volume_active((audio.volume + ctx.input.scroll.y / 56. * 0.05).clamp(0., 1.));
            self.floats[n].volume_at = ctx.time;
        }
        let loud = ctx.time - self.floats[n].volume_at < 1.2;
        let mut close = false;
        region(ctx, "mini-cover", a, |ui| {
            self.skin(ui, a, 0.7);
            // As far from the edge as with its buttons.
            let a = Rect::from_center_size(a.center(), vec2(side - 26., side - 26.));
            let side = a.width();
            let corner = if round { Corner::Capsule } else { look::cover_shape(side, (side * 0.17).min(42.)).0 };
            let on = audio.is_on();
            let (r, _) = hit(ui, "cover", a, if on { tr("Pause") } else { tr("Play") });
            self.floats[n].held = r.pressed;
            let none = ImageSet::default();
            let art = audio.now_playing.as_ref().map_or(&none, |t| &t.art);
            self.cover(ui, a, art, round, Icon::Music);
            // Quiet while it's paused, and the sign of what a click does under the pointer.
            let rest = ui.ctx.animate_bool(r.id.with("rest"), !on, Tuning::SMOOTH).clamp(0., 1.);
            let d = press(ui, &r);
            let busy = audio.audio_loading || self.v.pending_play.is_some();
            let glow = if busy { 0.5 + 0.5 * (ui.ctx.time * 5.).sin().abs() as f32 } else { over.max(rest * 0.8) };
            let size = (side * 0.3).clamp(24., 64.);
            // In a very small one it makes room for the buttons.
            let mut mid = a.center() + vec2(0., (80. - side).max(0.) * 0.42 * over);
            // With room, one button on each side of it; without, it goes to the left and leaves
            // the right to the next song.
            let three = side >= 118.;
            let small = if three { (size * 0.74).clamp(28., 44.) } else { size };
            let apart = if three { (size + small) * 0.5 + side * 0.05 } else { size * 0.5 + side * 0.05 };
            let steps = mid;
            if !three {
                mid.x -= apart * over;
            }
            let mut p = ui.painter();
            p.fill(a, corner, Color::black(0.16 * rest + 0.02 * over + 0.06 * d));
            p.gradient(a, corner, Color::black(0.2 * over), Color::black(0.), vec2(0., 0.5));
            drop(p);
            sign(ui, mid, size * (1. - 0.08 * d), glow, on);
            if busy {
                ui.ctx.request_repaint_after(Duration::from_millis(33));
            }
            if r.clicked() && !chrome::dragged() {
                self.toggle();
            }
            if loud {
                let said = format!("{} %", (audio.volume * 100.).round());
                center(ui, rect(a.left(), a.bottom() - 27., a.width(), 20.), &said, 13., Weight::Bold, WHITE);
            } else if over > 0.02 && side >= 130. && !round {
                let base = std::mem::replace(&mut ui.opacity, over);
                self.mini_progress(ui, rect(a.left() + 14., a.bottom() - 33., a.width() - 28., 26.));
                ui.opacity = base;
            }
            if over > 0.02 {
                let base = std::mem::replace(&mut ui.opacity, over);
                for (dir, name, sign) in [(-1, tr("Previous"), Icon::Backward), (1, tr("Next"), Icon::Forward)] {
                    if dir < 0 && !three {
                        continue;
                    }
                    let b = Rect::from_center_size(steps + vec2(apart * dir as f32, 0.), vec2(small, small));
                    let (r, h) = hit(ui, name, b, name);
                    let b = b.expand(-0.04 * small * press(ui, &r));
                    let mut p = ui.painter();
                    p.fill(b, Corner::Capsule, Color::black(0.3));
                    p.gradient(b, Corner::Capsule, Color::white(0.24 + 0.16 * h), Color::white(0.06 + 0.1 * h), vec2(0.3, 1.));
                    p.stroke(b, Corner::Capsule, 1., Color::white(0.4));
                    p.icon(b.center(), small * 0.46, sign, WHITE);
                    if r.clicked() && !chrome::dragged() {
                        self.skip(dir);
                    }
                }
                ui.opacity = base;
            }
            // In a round one they go down to where there is room.
            let (right, top) = if round { (a.center().x + side.min(130.) * 0.215 + if side > 200. { 28. } else { 0. }, side * 0.12) } else { (a.right() - 3., a.top() + 3.) };
            // Their own glass, so they're seen over a light cover without darkening it.
            let wide = if right > 124. { 112. } else { 56. };
            let bar = rect(right - wide - 1., top, wide, 26.);
            let mut p = ui.painter();
            p.fill(bar, Corner::Capsule, Color::black(0.3 * over));
            p.stroke(bar, Corner::Capsule, 1., Color::white(0.16 * over));
            close = self.float_buttons(ui, right, top, over, Kind::Mini);
        });
        close
    }

    /// The buttons around the one that plays, as many as fit on each side of it.
    fn mini_buttons(&mut self, ui: &mut Ui, at: Vec2, w: f32, audio: &PlayerState) {
        let has = |n: usize| look::style().mini_hide >> n & 1 == 0;
        let most = (((w * 0.5 - 14.) / 32.) as usize).clamp(1, 3);
        let step = ((w * 0.5 - 14.) / most as f32).min(40.);
        let on = |list: &[usize]| list.iter().copied().filter(|n| has(*n)).collect::<Vec<_>>();
        // From the middle out: what goes to another song, then the rest.
        let (left, right) = (on(&[6, 5, 4]), on(&[6, 7, 8]));
        for (list, dir) in [(left, -1.), (right, 1.)] {
            for (i, part) in list.into_iter().take(most).enumerate() {
                let b = Rect::from_center_size(at + vec2(dir * (step * (i as f32 + 1.) + 4.), 0.), vec2(30., 30.));
                match part {
                    6 if dir < 0. => {
                        if icon(ui, "mini-back", b, Icon::Backward, tr("Previous"), false) {
                            self.skip(-1);
                        }
                    }
                    6 => {
                        if icon(ui, "mini-next", b, Icon::Forward, tr("Next"), false) {
                            self.skip(1);
                        }
                    }
                    5 => {
                        let (i, label) = if audio.magic { (Icon::ShuffleMagic, "Aleatorio mágico") } else { (Icon::Shuffle, tr("Shuffle")) };
                        if icon(ui, "mini-shuffle", b, i, label, audio.shuffle) {
                            self.toggle_shuffle_active();
                        }
                    }
                    4 => self.star_toggle(ui, "mini-star", b),
                    7 => {
                        if let Some(t) = audio.now_playing.as_ref().filter(|t| t.narration.is_none() && !local_files::is_local_uri(&t.uri)) {
                            self.heart(ui, "mini-like", b, t);
                        }
                    }
                    _ => {
                        if icon(ui, "mini-words", b, Icon::Mic, tr("Lyrics"), self.floating(Kind::Lyrics)) {
                            self.v.float_next = Some(Kind::Lyrics);
                        }
                    }
                }
            }
        }
        if play(ui, "mini-play", Rect::from_center_size(at, vec2(36., 36.)), audio.is_playing(), audio.audio_loading || self.v.pending_play.is_some()) {
            self.toggle();
        }
    }

    /// The same line as in the app, with its best moment.
    fn mini_progress(&mut self, ui: &mut Ui, b: Rect) {
        self.progress_line(ui, b);
        if look::style().line == 1 && self.audio.is_playing() && !self.extra.reduce && !self.eco() {
            ui.ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    /// The line being sung, in Spanish when that is how lyrics are read.
    fn line_now(&mut self, audio: &PlayerState) -> Option<String> {
        let song = audio.now_playing.as_ref()?;
        let key = Route::Lyrics(song.uri.clone());
        self.ensure(&key);
        let page = self.pages.get(&key).cloned();
        let Some(Page::Lyrics(l)) = page.as_deref() else { return None };
        let n = playback::active_line(l, audio.position_ms.saturating_add_signed(self.lyric_shift(&audio.now_playing.as_ref().map(|t| t.uri.clone()).unwrap_or_default())))?;
        let said = match self.v.said.get(&song.uri) {
            Some(words::Said::Ready(s)) if self.extra.translate_only && !self.extra.translate_off => s.get(n),
            _ => None,
        };
        let line = said.filter(|s| !s.is_empty()).unwrap_or(&l.lines[n].words);
        (!line.trim().is_empty()).then(|| line.clone())
    }

    /// The lyrics or the queue with a slim header.
    fn sheet(&mut self, ctx: &mut Context, n: usize, audio: &PlayerState) -> bool {
        let kind = self.floats[n].kind;
        let a = room(ctx, kind);
        let inside = ctx.input.pointer.is_some();
        let over = ctx.animate_bool(Id::new("sheet-over"), inside, Tuning::SMOOTH).clamp(0., 1.);
        let mut close = false;
        region(ctx, "sheet", a, |ui| {
            self.skin(ui, a, 0.5);
            let head = rect(a.left() + 16., a.top() + 10., a.width() - 26., 26.);
            let name = match (&audio.now_playing, kind) {
                (Some(t), Kind::Lyrics) => format!("{} · {}", t.title, t.artist_names),
                _ => kind.title().into(),
            };
            text(ui, sub(head, 0., 0., head.width() - 92. * over, 26.), &name, 13., Weight::Semibold, WHITE.fade(0.85));
            close = self.float_buttons(ui, a.right() - 8., a.top() + 9., over, kind);
            let body = rect(a.left() + 16., a.top() + 48., a.width() - 32., a.height() - 60.);
            ui.in_rect("body", body, |ui| match (kind, &audio.now_playing) {
                (Kind::Queue, _) => self.queue_list(ui, audio),
                (_, Some(song)) => self.verse(ui, body, song, audio.position_ms, false, false),
                _ => empty(ui, Icon::Mic, tr("Lyrics"), "Elige una canción en RustifYT"),
            });
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places_survive_old_and_partial_preferences() {
        let e: Extras = serde_json::from_str("{}").unwrap();
        assert_eq!(e.places, [Place::default(); 3]);
        assert!(!e.float_low);
        let p: Place = serde_json::from_str(r#"{"at":[-1200,40]}"#).unwrap();
        assert_eq!(p, Place { at: Some((-1200, 40)), ..Default::default() });
        let p = Place { size: Some((343., 108.)), other: Some((200., 200.)), ..p };
        // Gathered it's a square as tall as with its buttons, and those come back as they were.
        assert_eq!((p.sized(false), p.sized(true)), (p.size, Some((108., 108.))));
        let gathered = Place { size: p.sized(true), other: p.size, whole: true, ..p };
        assert_eq!(gathered.sized(false), p.size);
        assert_eq!(Place { size: Some((300., 400.)), ..p }.sized(true), Some((WHOLE.0, WHOLE.0)));
        for (i, k) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(k as usize, i);
            let (size, min) = k.sizes();
            assert!(size.0 >= min.0 && size.1 >= min.1);
        }
    }
}
