//! Puts a `style::Style` to work: the colors, the glass, the frames, the letters, the shapes of
//! the covers and what moves behind everything.
use super::*;
use crate::style::{Skin, Style, OWN};
use rust_glass::text::Voices;
use rust_glass::{Edge, Glass, Material, Scene};
use rustify_player::Spectrum;
use std::cell::RefCell;
use std::rc::Rc;

/// How the music sounds now, for what moves with it.
#[derive(Clone, Copy, Default)]
pub struct Pulse {
    pub bands: [f32; 12],
    pub beat: f32,
    /// Seconds of movement. It only runs with the music, so nothing is drawn while it's quiet.
    pub time: f32,
    /// The same for the waves of each place, which have their own speed.
    pub times: [f32; style::PLACES.len()],
    /// How much of each has left, from 0 to 1.
    pub gone: [f32; style::PLACES.len()],
    /// What sounded last: what leaves goes on moving with it meanwhile.
    pub held: [f32; 12],
    /// The place that's showing how it leaves, for whoever is choosing it.
    pub show: Option<usize>,
}
/// Names in one long piece of glass with a lens over the chosen one, as every other choice in
/// the app. With their drawings when there's room.
pub fn tabs(ui: &mut Ui, key: &str, a: Rect, names: &[(Icon, &str)], tab: &mut usize) {
    let labels: Vec<&str> = names.iter().map(|n| n.1).collect();
    let icons: Vec<Icon> = names.iter().map(|n| n.0).collect();
    let need: f32 = labels.iter().map(|l| ui.ctx.measure(l, 13.6, Weight::Semibold).x + 58.).sum();
    // Where not even the names fit, they slide.
    if need - names.len() as f32 * 34. > a.width() {
        phone::strip_in(ui, a, key, &labels, tab);
        return;
    }
    let scale = (a.height() / 34.).min(1.12);
    let b = Rect::from_center_size(a.center(), vec2(a.width(), 34. * scale));
    ui.in_rect((key, "tabs"), b, |ui| {
        let mut s = Segmented::new(tab, &labels).width(b.width()).scale(scale).fit();
        if need <= b.width() {
            s = s.icons(&icons);
        }
        ui.add(s)
    });
}
#[derive(Clone)]
struct Look {
    accent: Color,
    second: Color,
    style: Rc<Style>,
    pulse: Pulse,
    /// On a phone everything that isn't chosen comes rounder.
    phone: bool,
}
thread_local! {
    static LOOK: RefCell<Look> = RefCell::new(Look {
        accent: ACCENT,
        second: Color::hex(0x8fc4ff),
        style: Rc::new(Style::default()),
        pulse: Pulse::default(),
        phone: false,
    });
}
pub fn accent() -> Color {
    LOOK.with_borrow(|l| l.accent)
}
pub fn second() -> Color {
    LOOK.with_borrow(|l| l.second)
}
pub fn style() -> Rc<Style> {
    LOOK.with_borrow(|l| l.style.clone())
}
/// Whether it's being drawn for a phone.
pub fn phone() -> bool {
    LOOK.with_borrow(|l| l.phone)
}
pub fn pulse() -> Pulse {
    LOOK.with_borrow(|l| l.pulse)
}
/// How much the background is darkened.
pub fn veil() -> f32 {
    LOOK.with_borrow(|l| l.style.veil)
}
/// A length of time as long as the chosen speed makes it.
pub fn pace(seconds: f64) -> f64 {
    seconds / LOOK.with_borrow(|l| l.style.speed.max(0.2)) as f64
}
/// Titles as the style writes them.
pub fn cased(s: &str) -> std::borrow::Cow<'_, str> {
    let s = crate::i18n::literal(s).unwrap_or(s);
    if LOOK.with_borrow(|l| l.style.caps) {
        s.to_uppercase().into()
    } else {
        s.into()
    }
}
thread_local!(static NEST: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) });
fn nest() -> f32 {
    NEST.get()
}
/// Draws a cover that sits inside a glass with corners: its own follow that curve, which
/// is the glass's less the margin between them.
pub fn nested<R>(radius: f32, draw: impl FnOnce() -> R) -> R {
    let before = NEST.replace(radius.max(4.));
    let out = draw();
    NEST.set(before);
    out
}
/// The corners of a cover that size, and whether it is a disc.
pub fn cover_shape(side: f32, usual: f32) -> (Corner, bool) {
    match LOOK.with_borrow(|l| l.style.covers) {
        1 => (Corner::Radius(0.), false),
        2 => (Corner::Radius(side * 0.23), false),
        3 => (Corner::Capsule, true),
        _ if nest() > 0. => (Corner::Radius(nest().min(side * 0.5)), false),
        _ if phone() => (Corner::Radius((side * 0.27).min(44.)), false),
        _ => (Corner::Radius(usual), false),
    }
}

/// A cover's color made light enough to read over the dark glass. A cover without color, black
/// or gray, gives almost white instead of a color that isn't in it.
pub fn light(color: u32) -> Color {
    let c = Color::hex(color);
    let (h, s, v) = c.to_hsv();
    let strong = s * v;
    // From gray to a color that is really there.
    let k = ((strong - 0.05) / 0.09).clamp(0., 1.);
    let gray = Color::from_hsv(h, s.min(0.05), 0.95);
    let mut out = Color::from_hsv(h, (s * 0.8).clamp(0.3, 0.66), 1.);
    // Blues and violets are dark for the eye even at their brightest.
    while 0.2126 * out.r + 0.7152 * out.g + 0.0722 * out.b < 0.56 {
        out = out.lerp(WHITE, 0.08);
    }
    gray.lerp(out, k)
}
/// The color a picture is remembered by: the strongest one that fills enough of it, or its gray.
pub fn color_of(rgb: impl Iterator<Item = [u8; 3]>) -> u32 {
    const BINS: usize = 24;
    // For each hue: how much of it there is, and its colors added up.
    let mut bins = [[0f32; 4]; BINS];
    let (mut all, mut n, mut colored) = ([0f32; 3], 0f32, 0f32);
    for p in rgb {
        let c = p.map(|x| x as f32 / 255.);
        let (most, least) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        let chroma = most - least;
        for (a, c) in all.iter_mut().zip(c) {
            *a += c;
        }
        n += 1.;
        if chroma < 0.13 {
            continue;
        }
        colored += 1.;
        let (h, ..) = Color::rgb(c[0], c[1], c[2]).to_hsv();
        let b = &mut bins[(h * BINS as f32) as usize % BINS];
        // Strong colors are noticed more than what they fill.
        let w = chroma * (0.35 + chroma);
        b[3] += w;
        for i in 0..3 {
            b[i] += c[i] * w;
        }
    }
    let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
    let pack = |c: [f32; 3]| byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2]);
    if n == 0. {
        return 0;
    }
    if colored < n * 0.02 {
        let gray = (all[0] + all[1] + all[2]) / 3. / n;
        return pack([gray; 3]);
    }
    let with = |i: usize, k: usize| bins[(i + k) % BINS];
    let best = (0..BINS)
        .max_by(|&a, &b| {
            let power = |i: usize| with(i, BINS - 1)[3] * 0.6 + with(i, 0)[3] + with(i, 1)[3] * 0.6;
            power(a).total_cmp(&power(b))
        })
        .unwrap_or(0);
    let sum: [f32; 4] = std::array::from_fn(|c| with(best, BINS - 1)[c] * 0.6 + with(best, 0)[c] + with(best, 1)[c] * 0.6);
    pack([sum[0] / sum[3], sum[1] / sum[3], sum[2] / sum[3]])
}
/// A color someone chose, light enough to read.
pub fn readable(color: u32) -> Color {
    let (h, s, v) = Color::hex(color).to_hsv();
    Color::from_hsv(h, s.min(0.85), v.max(0.8))
}
/// The one that goes with another when none was chosen.
pub fn partner(c: Color) -> Color {
    let (h, s, v) = c.to_hsv();
    Color::from_hsv((h + 0.86).fract(), (s * 1.15).min(0.8), v)
}

/// Glass that isn't there, for panels that draw their own pieces.
pub fn nothing() -> Material {
    Material {
        refraction: 0., outer_refraction: 0., blur: 0., rim: 0., dark_edge: 0., light_spill: 0., inner_glow: 0., inner_shadow: 0., shadow: 0.,
        dispersion: 0., saturation: 1., dark_range: (0., 1.), light_range: (0., 1.), glass_tint_response: 0., ..Material::REGULAR
    }
}
fn glass(base: Material, s: &Style, blur: f32) -> Material {
    let mut m = Material {
        blur,
        refraction: base.refraction * s.bend,
        depth: base.depth * (0.6 + 0.4 * s.bend),
        outer_refraction: base.outer_refraction * s.bend,
        dispersion: base.dispersion * s.bend,
        rim: (base.rim * s.shine).min(1.),
        rim_width: base.rim_width * (0.6 + 0.4 * s.shine),
        rim_base: (base.rim_base * s.shine).min(1.),
        light_spill: base.light_spill * s.shine,
        inner_glow: base.inner_glow * s.shine,
        saturation: base.saturation * (1. + (s.vivid - 1.6) / 1.6),
        shadow: base.shadow * s.shadow,
        ..base
    };
    // The clearer it is, the darker it has to be for its words to be read.
    m.dark_range.1 -= 0.15 * (1. - blur / 16.).clamp(0., 1.);
    match s.panel {
        1 => {
            m.dark_range = (0.03, 0.27);
            m.saturation *= 1.25;
        }
        // Milky: the colors come through, but no shape does.
        2 => {
            m.blur = blur * 1.4 + 14.;
            m.refraction *= 0.5;
            m.dark_range = (m.dark_range.0 + 0.07, m.dark_range.1 + 0.1);
            m.saturation *= 1.12;
        }
        // Like a drop: almost no blur, and it bends what is behind.
        3 => {
            m.blur = blur * 0.2;
            m.refraction *= 1.6;
            m.outer_refraction *= 1.5;
            m.depth *= 1.3;
            m.rim = (m.rim * 1.5).min(1.);
            m.dark_range.1 -= 0.1;
        }
        _ => (),
    }
    m
}
/// What the fixed panels are made of. Menus keep their glass, to be read over anything.
pub fn panel(ctx: &Context) -> Material {
    ctx.theme.thick
}
/// One of the pieces of a part that comes in several.
pub fn piece(ui: &mut Ui, id: impl std::hash::Hash, a: Rect, corner: impl Into<Corner>) {
    let mut g = Glass::new(a.snap(ui.ctx.pixels_per_point), corner, panel(ui.ctx));
    let id = ui.make_id(("piece", id));
    ui.ctx.prepare_glass(id, &mut g, false);
    ui.painter().glass(&g);
}

/// Gives a window the look of now.
pub fn wear(ctx: &mut Context) {
    let l = LOOK.with_borrow(Look::clone);
    let s = &*l.style;
    css::apply_to_context(ctx, l.accent);
    put_glass(ctx, s, &l);
    ctx.theme.motion = s.speed;
    ctx.theme.bounce = s.bounce;
    ctx.zoom = s.zoom;
    let voices = Voices {
        body: s.body.clone(),
        title: s.title.clone(),
        verse: s.verse.clone(),
        heavier: s.heavier as i16,
        spacing: s.spacing,
        verse_spacing: s.spacing,
    };
    ctx.text.set_voices(&voices);
}
/// Gives what is drawn from now on the glass of a part of the app, if it has its own. The
/// theme it returns is to be put back after it.
pub fn zone(ctx: &mut Context, skin: &Skin) -> Option<rust_glass::Theme> {
    if !skin.own {
        return None;
    }
    let old = ctx.theme.clone();
    let l = LOOK.with_borrow(Look::clone);
    put_glass(ctx, &l.style.wearing(skin), &l);
    ctx.theme_changed();
    Some(old)
}
/// Back from the glass of a part to the one of the whole app.
pub fn unzone(ctx: &mut Context, old: Option<rust_glass::Theme>) {
    if let Some(t) = old {
        ctx.theme = t;
        ctx.theme_changed();
    }
}
fn put_glass(ctx: &mut Context, s: &Style, l: &Look) {
    let css = css::active();
    let blur = css.blur.unwrap_or(s.blur).max(0.);
    let t = &mut ctx.theme;
    t.thick = glass(Material::THICK, s, blur);
    t.regular = glass(Material::REGULAR, s, blur * 0.75);
    if css.glass_tint.or(css.glass_opacity).is_none() {
        t.glass_tint = s.milk;
    }
    t.round = s.round;
    let (from, to) = match s.edge_ink {
        0 => (Color::white(0.75), Color::white(0.2)),
        1 => (l.accent, l.accent.fade(0.4)),
        2 => (l.accent, l.second),
        _ => {
            let turn = l.pulse.time * 0.04;
            (Color::from_hsv(turn.fract(), 0.6, 1.), Color::from_hsv((turn + 0.45).fract(), 0.6, 1.))
        }
    };
    t.edge = Edge { width: s.edge_width, from, to, glow: 0., double: false };
    match s.edge {
        0 => t.edge = Edge::default(),
        1 => {
            t.edge.width *= 0.6;
            (t.edge.from, t.edge.to) = (from.fade(0.6), to.fade(0.6));
        }
        3 => t.edge.double = true,
        4 => t.edge.glow = 16. + 12. * l.pulse.beat,
        _ => (),
    }
}

/// The two colors of a chosen ink; none when they follow the music.
pub fn wave_colors(ink: usize) -> Option<(Color, Color)> {
    let (a, b) = match ink {
        1 => (0xffffff, 0xf2f4ff),
        2 => (0x9b5cff, 0xd59bff),
        3 => (0x2fc8ff, 0x8ff0ff),
        4 => (0xff5fa8, 0xffb0d4),
        5 => (0x35e6a1, 0xa8ffd8),
        6 => (0xffbf3c, 0xffe59a),
        _ => return None,
    };
    Some((Color::hex(a), Color::hex(b)))
}
/// A wave as it's drawn now. `n` is its place, whose clock it follows.
pub fn wave_scene(w: &style::Wave, n: usize, strength: f32) -> Scene {
    let l = LOOK.with_borrow(Look::clone);
    let deep = |c: Color| {
        let (h, s, v) = c.to_hsv();
        Color::from_hsv(h, (s * 1.35).min(0.9), v)
    };
    let (from, to) = wave_colors(w.ink).unwrap_or((deep(l.accent), deep(l.second)));
    let gone = l.pulse.gone[n];
    let keep = if l.pulse.show == Some(n) { 1. } else { (1. - gone) * (gone * 8.).min(1.) };
    Scene {
        kind: w.kind.max(1) as u32 - 1,
        from: from.fade((w.power * strength).min(1.)),
        to,
        bands: std::array::from_fn(|i| (l.pulse.bands[i].max(l.pulse.held[i] * keep) * w.react).min(1.)),
        beat: (l.pulse.beat * w.react).min(1.),
        time: l.pulse.times[n],
        height: w.height,
        rainbow: w.rainbow,
        turn: w.turn as u32,
        up: w.up,
        middle: w.middle,
        zoom: w.zoom,
        life: 1. - gone,
    }
}
/// Draws the wave of a place in `a`.
pub fn scene(p: &mut rust_glass::Painter, a: Rect, w: &style::Wave, n: usize, strength: f32) {
    if w.kind > 0 && w.power * strength > 0.01 {
        p.scene(a, &wave_scene(w, n, strength));
    }
}
/// The one of a place inside rounded corners. `all` is what it crosses, of which `a` may only
/// be a piece.
pub fn wave_in(ui: &mut Ui, a: Rect, corner: impl Into<Corner>, all: Rect, n: usize, strength: f32) {
    let w = style().waves[n];
    if w.kind == 0 {
        return;
    }
    let mut p = ui.painter();
    let m = p.add_mask(a, corner, false, Default::default());
    p.with_mask(m, |p| scene(p, all, &w, n, strength));
}

/// A see-through panel for the small windows, thinner than the rest so that it bends what's behind.
pub fn pane(ui: &mut Ui, a: Rect, corner: impl Into<Corner>) {
    let corner = corner.into();
    let s = style().wearing(&style().float_skin);
    if ui.ctx.clear_color.a < 1. {
        // Our glass can't read what is behind the window: only its light is drawn.
        let e = ui.ctx.theme.edge;
        let mut p = ui.painter();
        let shine = 0.5 + 0.5 * s.shine;
        p.gradient(a, corner, Color::white(0.13 * shine), Color::white(0.03), vec2(0.25, 1.));
        if e.width > 0. {
            p.stroke_gradient(a, corner, e.width, e.from, e.to);
        } else {
            p.stroke_gradient(a, corner, 1., Color::white((0.55 * shine).min(1.)), Color::white(0.1));
        }
        return;
    }
    let mut m = ui.ctx.theme.thick;
    {
        // Thinner, and still all that was chosen: 32 is the usual one.
        m.blur *= 9. / 32.;
        m.refraction *= 1.25;
        m.rim = (m.rim * 1.2).min(1.);
        m.shadow *= 0.8;
        m.shadow_radius = 14.;
        m.shadow_y = 4.;
    }
    let mut g = Glass::new(a, corner, m);
    g.darkness = 1.;
    ui.painter().glass(&g);
}

impl Desk {
    fn ink(&self) -> Color {
        let s = &self.extra.style;
        match s.accent {
            0 => self
                .audio
                .now_playing
                .as_ref()
                .and_then(|t| {
                    // While hidden, only the small windows load covers.
                    let small = || self.floats.iter().find_map(|f| f.art.color(&t.art));
                    self.art.color(&t.art).or_else(small).or(t.color)
                })
                .map_or(ACCENT, light),
            OWN => readable(s.own),
            _ => ACCENT,
        }
    }
    /// How often what moves with the music is drawn again.
    pub fn wave_pace(&self) -> f64 {
        // A phone's battery pays for every frame: 30 unless more are asked for.
        let smooth = if self.v.phone { self.extra.smooth_phone } else { !self.extra.calm };
        // Nobody has touched it for a while: what moves by itself takes its time.
        if phone::calm() { 0.066 } else if self.eco() { 0.04 } else if smooth { 1. / 60. } else { 0.033 }
    }
    /// Whether there are waves in anything that's in sight.
    fn waving(&self, s: &Style) -> bool {
        use style::place;
        s.waves.iter().enumerate().any(|(n, w)| {
            w.kind > 0 && match n {
                place::PANES => self.v.pane != Pane::None,
                place::STAGE => self.v.expanded,
                place::FLOATS => !self.floats.is_empty(),
                // On a phone the big view covers all the rest.
                _ if self.v.phone && self.v.expanded => n == place::BACK && s.waves[place::STAGE].kind == 0,
                _ => true,
            }
        }) || s.stage == 4 && self.v.expanded
    }
    /// Listens to the music for what moves with it, no more often than it's seen.
    fn feel(&mut self, ctx: &mut Context) {
        let s = self.extra.style.clone();
        let picking = self.v.pane == Pane::Studio && self.v.studio.zone == 4;
        let seen = picking || self.waving(&s) || s.back == 1 || matches!(s.line, 1) || s.star_move == 1 && !self.extra.no_star || s.edge == 4 || s.edge > 0 && s.edge_ink == 3;
        let mut now = pulse();
        let local = self.remote_target().is_none();
        let playing = self.audio.is_playing();
        let still = self.extra.reduce || self.resting() && !picking;
        if !seen || still {
            // Nobody sees them leave.
            let gone = std::array::from_fn(|n| (s.waves[n].with_music && !self.audio.is_on()) as u8 as f32);
            // Still ones are a picture: drawn once, they cost nothing more.
            let bands = if seen { std::array::from_fn(|i| 0.42 + 0.3 * (i as f32 * 1.7).sin()) } else { [0.; 12] };
            LOOK.with_borrow_mut(|l| l.pulse = Pulse { time: l.pulse.time, times: l.pulse.times, held: l.pulse.held, gone, bands, ..Pulse::default() });
            return;
        }
        let period = self.wave_pace();
        let since = ctx.time - self.v.felt_at;
        // Where each is going: between two songs, while the next one loads, they stay as they are.
        let on = self.audio.is_on();
        let mut goals: [f32; style::PLACES.len()] = std::array::from_fn(|n| match s.waves[n].with_music {
            true if playing => 0.,
            true if on => now.gone[n],
            true => 1.,
            false => 0.,
        });
        now.show = None;
        if let Some((n, from)) = self.v.studio.show {
            let w = &s.waves[n];
            // The other way round until it has been seen, and then as it was.
            let whole = style::leaves(w.kind) * w.leave;
            if ctx.time - from < (whole + 0.7) as f64 {
                goals[n] = if w.with_music && !on { 0. } else { 1. };
                now.show = Some(n);
            } else if (now.gone[n] - goals[n]).abs() > 0.001 {
                now.show = Some(n);
            } else {
                self.v.studio.show = None;
            }
        }
        let still = self.v.ear.still() && now.gone == goals && self.v.studio.show.is_none();
        if since < period * 0.7 {
            if playing || !still {
                ctx.request_repaint_after(Duration::from_secs_f64((period - since).max(0.001)));
            }
            return;
        }
        self.v.felt_at = ctx.time;
        let dt = since.clamp(0., 0.1) as f32;
        let mut goal = [0f32; 12];
        if playing {
            if cfg!(test) {
                goal = std::array::from_fn(|i| 0.45 + 0.35 * (i as f32 * 1.7).sin());
            } else if local {
                let edges: [f32; 13] = std::array::from_fn(|i| 38. * (12000f32 / 38.).powf(i as f32 / 12.));
                // The last heard stays when no new sound has come since the frame before.
                goal = self.v.heard_now;
                self.v.spectrum.get_or_insert_with(Spectrum::quick).read(self.player.equalizer(), &edges, &mut goal);
                self.v.heard_now = goal;
            } else {
                // Another device plays: there is no sound here to follow.
                goal = std::array::from_fn(|i| 0.3 + 0.16 * (now.time * 1.3 + i as f32 * 1.9).sin());
            }
        }
        if cfg!(test) || playing && !local {
            now.bands = goal;
            now.beat = 0.35;
            self.v.ear.drive = 0.9;
        } else {
            self.v.ear.hear(&goal, dt);
            (now.bands, now.beat) = (self.v.ear.out, self.v.ear.beat);
        }
        if playing {
            now.held = now.bands;
        } else if now.held.iter().all(|b| *b < 0.05) {
            now.held = [0.5; 12];
        }
        if playing || !still {
            let run = dt * self.v.ear.drive;
            now.time = (now.time + run) % 4000.;
            for (n, w) in s.waves.iter().enumerate() {
                let (gone, goal) = (now.gone[n], goals[n]);
                // What leaves doesn't stop halfway.
                let run = if gone != goal || now.show == Some(n) { run.max(dt * 0.7) } else { run };
                now.times[n] = (now.times[n] + run * w.speed) % 4000.;
                // It arrives a little sooner than it leaves.
                let step = dt / (style::leaves(w.kind) * w.leave) * if goal > gone { 1. } else { 1.4 };
                now.gone[n] = if goal > gone { (gone + step).min(goal) } else { (gone - step).max(goal) };
            }
            ctx.request_repaint_after(Duration::from_secs_f64(period));
        }
        LOOK.with_borrow_mut(|l| l.pulse = now);
    }
    /// Moves the colors a little towards the chosen ones, and puts on the rest.
    pub fn dress(&mut self, ctx: &mut Context) {
        self.v.phone = phone::narrow(ctx);
        // The menu of a song is behind its three dots: a finger that stays only carries it.
        ctx.hold_menu = !self.v.phone;
        // On a screen this small only what changes what one does next is said, and out of the way.
        ctx.toast_low = self.v.phone.then_some(self.v.frame.low);
        ctx.toast_worth = self.v.phone.then_some(|icon| {
            icon.is_none_or(|i| matches!(i, Icon::Warning | Icon::Info | Icon::Check | Icon::Queue | Icon::Download | Icon::Trash | Icon::Copy | Icon::Moon))
        });
        self.feel(ctx);
        let goal = self.ink();
        let other = self.extra.style.second.map_or_else(|| partner(goal), readable);
        self.v.effort.see(ctx.time, ctx.touch_moving() || ctx.input.scroll.y != 0.);
        if self.v.phone {
            ctx.quality = if self.eco() || self.v.effort.short { rust_glass::Quality::Low } else { rust_glass::Quality::Reduced };
        }
        LOOK.with_borrow_mut(|l| {
            l.phone = self.v.phone;
            let mine = if self.v.phone {
                let mut s = phone::fitted(&self.extra.style);
                // A video behind it all is the dearest there is. The waves stay, slower or still.
                if self.saving() && s.back == style::FILM_BACK {
                    s.back = 0;
                }
                s
            } else if self.v.big {
                frame::grown(&self.extra.style)
            } else {
                self.extra.style.clone()
            };
            if *l.style != mine {
                l.style = Rc::new(mine);
                ctx.request_repaint();
            }
            for (now, goal) in [(&mut l.accent, goal), (&mut l.second, other)] {
                let (a, b) = (now.to_array(), goal.to_array());
                let far = a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
                if far > 0.004 && !self.extra.reduce {
                    *now = now.lerp(goal, (1. - (-ctx.dt.min(0.05) * 7.).exp()).max(0.02));
                    ctx.request_repaint();
                } else {
                    *now = goal;
                }
            }
        });
        css::paint(self.extra.style.paint);
        #[cfg(windows)]
        chrome::shape(&self.extra.style);
        wear(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cover_gives_a_readable_accent() {
        for c in [0x000000, 0x101010, 0x0a1a3f, 0xb6245f, 0xf9f871, 0xffffff] {
            let [r, g, b, _] = light(c).to_array();
            assert!(0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5, "{c:06x}");
        }
    }
    #[test]
    fn black_covers_stay_white_and_colors_stay_themselves() {
        for c in [0x000000, 0x0c130d, 0x1a1d1a, 0x808080, 0xffffff] {
            let (_, s, v) = light(c).to_hsv();
            assert!(s < 0.12 && v > 0.9, "{c:06x} {s}");
        }
        let hue = |c: u32| Color::hex(c).to_hsv().0;
        // Black with a red mark is remembered by its red; just noise, by its gray.
        let red = color_of((0..100).map(|i| if i < 6 { [220, 20, 30] } else { [6, 9, 6] }));
        assert!((hue(red) - 0.99).abs() < 0.03, "{red:06x}");
        let none = Color::hex(color_of((0..100).map(|i| if i < 1 { [20, 200, 60] } else { [10, 14, 10] }))).to_hsv();
        assert!(none.1 < 0.01);
        // Mostly brown with some blue: brown, not the mud of both.
        let brown = color_of((0..100).map(|i| if i < 70 { [150, 90, 40] } else { [40, 60, 150] }));
        assert!((hue(brown) - 0.075).abs() < 0.03, "{brown:06x}");
    }
    #[test]
    fn the_usual_glass_did_not_change() {
        let m = glass(Material::THICK, &Style::default(), 32.);
        assert_eq!(m, Material { blur: 32., ..Material::THICK });
    }
}

/// Whether the device keeps up while a page is moved. One that doesn't gets a simpler glass, by
/// what's seen and not by what it's called.
#[derive(Default)]
pub struct Effort {
    last: f64,
    seen: u32,
    late: u32,
    pub short: bool,
}
impl Effort {
    pub fn see(&mut self, time: f64, moving: bool) {
        if moving && time - self.last < 0.001 {
            return;
        }
        let apart = time - std::mem::replace(&mut self.last, if moving { time } else { 0. });
        // The first of a movement, and what isn't the drawing's fault, say nothing.
        if !moving || self.short || !(0. ..0.12).contains(&apart) {
            return;
        }
        self.seen += 1;
        self.late += (apart > 0.0235) as u32;
        if self.seen >= 90 {
            self.short = self.late * 2 > self.seen;
            (self.seen, self.late) = (0, 0);
        }
    }
}

#[cfg(test)]
mod effort {
    use super::Effort;
    #[test]
    fn only_a_device_that_does_not_keep_up_gets_less() {
        let run = |gap: f64, moving: bool| {
            let mut e = Effort::default();
            (0..400).for_each(|i| e.see(5. + i as f64 * gap, moving));
            e.short
        };
        assert!(run(0.033, true) && !run(0.0167, true) && !run(0.033, false) && !run(0.5, true));
    }
}
