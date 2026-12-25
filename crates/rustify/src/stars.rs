//! How the star of the best moment looks, and the ones the listener puts by hand: in the very
//! millisecond, for that song alone, and with its own color and shape.
use super::*;
use crate::studio::spectrum;
use rust_glass::paint::Painter;
use rustify_player::{clip, twin};

/// The shapes, with their names. A full grid.
pub const SHAPES: [(&str, Icon); 12] = [
    ("Clásica", Icon::Star),
    ("Nota", Icon::Note),
    ("Destello", Icon::Spark),
    ("Estallido", Icon::Burst),
    ("Contorno", Icon::StarLine),
    ("Corazón", Icon::Heart),
    ("Rayo", Icon::Flash),
    ("Llama", Icon::Flame),
    ("Luna", Icon::Moon),
    ("Gema", Icon::Gem),
    ("Corona", Icon::Crown),
    ("Gota", Icon::Drop),
];
/// What marks the moment over the line of the song.
pub const MARKS: [&str; 8] = ["Figura", "Barrita", "Con figura", "Tramo", "Fundida", "Faro", "Eco", "Marco"];
/// The one of [`MARKS`] that isn't put over the line: it's the line itself that changes.
pub const MELT: usize = 4;
/// How the little bar is built, and of what its outline is.
pub const STICKS: [&str; 6] = ["Redonda", "Recta", "Aguja", "Doble", "A puntos", "Hueca"];
pub const RIMS: [&str; 3] = ["Oscuro", "Claro", "De su color"];
pub const FINISHES: [&str; 6] = ["Joya", "Lisa", "Cristal", "Neón", "Arcoíris", "Medalla"];
pub const MOVES: [&str; 4] = ["Respira", "Con la música", "Con chispas", "Quieta"];
pub const INKS: [&str; 3] = ["Dorada", "La de la app", "Elegirla"];
/// Colors that stand out over anything, to choose from.
const SWATCHES: [u32; 9] = [GOLD, 0xff9d5c, 0xff6b6b, MINE, 0xc79bff, 0x7fb4ff, 0x5fe3d8, 0x7df29a, 0xf6f3ff];
/// Gold, for those who don't choose.
pub const GOLD: u32 = 0xffcf5a;
/// The color of those put by hand, until another is chosen.
pub const MINE: u32 = 0xff7ab8;

/// A star put by the listener.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Mine {
    /// Where, in ms.
    pub at: u64,
    pub ink: Option<u32>,
    pub shape: Option<usize>,
    /// Whose it is, to list it.
    pub song: Option<Box<Track>>,
}

/// What a star is drawn with.
#[derive(Clone, Copy)]
pub struct Face {
    pub mark: usize,
    pub shape: usize,
    pub finish: usize,
    pub moves: usize,
    pub ink: Color,
    pub size: f32,
    pub glow: f32,
    pub bar: Bar,
}
/// How the little bar is: 1 is as it comes.
#[derive(Clone, Copy)]
pub struct Bar {
    pub wide: f32,
    pub tall: f32,
    /// How much dark there is around it.
    pub edge: f32,
    /// How much it stands out over the song.
    pub strong: f32,
    pub stick: usize,
    pub rim: usize,
}
/// What the line of a song does where its star is, so that the mark is part of it whatever
/// the line is made of.
#[derive(Clone, Copy)]
pub struct Blend {
    pub x: f32,
    end: f32,
    pub ink: Color,
    wide: f32,
    grow: f32,
    strong: f32,
    /// How much room the little bar needs around it.
    clear: f32,
    /// Where the light that goes along it is, from 0 to 1.
    shine: f32,
}
impl Blend {
    pub const NONE: Self = Self { x: -1e6, end: -1e6, ink: Color::BLACK, wide: 1., grow: 0., strong: 0., clear: 0., shine: -1. };
    /// How much of the star there is at a place: all of it where it is, less around it.
    pub fn rise(&self, x: f32) -> f32 {
        let d = (x - self.x) / self.wide;
        (1. - d * d).max(0.).powi(2)
    }
    /// How much of its color that place takes, with what's left of the best moment after it.
    pub fn dye(&self, x: f32) -> f32 {
        let along = (x - self.x) / (self.end - self.x).max(1.);
        let after = if (0. ..1.).contains(&along) { 0.5 * (1. - along).powf(0.7) } else { 0. };
        let light = if self.shine >= 0. { 0.45 * (1. - ((along - self.shine) / 0.16).abs()).max(0.) * after.signum() } else { 0. };
        ((self.rise(x).sqrt().max(after) + light) * self.strong).min(1.)
    }
    /// How much taller it is there.
    pub fn grow(&self, x: f32) -> f32 {
        self.grow * self.rise(x)
    }
    /// What's seen of the line there: none under the little bar.
    pub fn open(&self, x: f32) -> f32 {
        if self.clear <= 0. { 1. } else { (((x - self.x).abs() - self.clear) / 1.5).clamp(0., 1.) }
    }
    /// The same on a line that isn't made of pieces: it swells as if the star were inside.
    pub fn swell(&self, p: &mut Painter, b: Rect, y: impl Fn(f32) -> f32, thick: f32) {
        if self.strong <= 0. {
            return;
        }
        let far = self.end.min(b.right());
        if far > self.x + 2. {
            let mid = y(b.right());
            p.gradient(rect(self.x, mid - thick * 0.5, far - self.x, thick), Corner::Capsule, self.ink.fade(0.6 * self.strong), self.ink.fade(0.05), vec2(1., 0.));
        }
        let (from, to) = ((self.x - self.wide).max(b.left()).floor(), (self.x + self.wide).min(b.right()));
        let n = (to - from).max(0.) as usize;
        for i in 0..n {
            let x = from + i as f32 + 0.5;
            let k = self.rise(x);
            let high = thick + 13. * self.grow * k;
            let much = (k * 2.5).min(1.) * self.strong;
            p.gradient(rect(x - 0.5, y(x) - high * 0.5, 1.3, high), 0., self.ink.lerp(WHITE, 0.6 * k).fade(much), self.ink.lerp(Color::BLACK, 0.12 * k).fade(much), vec2(0., 1.));
        }
    }
}
impl Face {
    /// The one every star has, or that of one put by hand.
    pub fn of(mine: Option<&Mine>) -> Self {
        let s = look::style();
        let ink = match (mine, s.star_ink) {
            (Some(m), _) => Color::hex(m.ink.unwrap_or(s.star_mine)),
            (_, 1) => accent_color(),
            (_, 2) => Color::hex(s.star_own),
            _ => Color::hex(GOLD),
        };
        let shape = mine.and_then(|m| m.shape).unwrap_or(s.star_shape).min(SHAPES.len() - 1);
        Self { mark: s.star_mark, shape, finish: s.star_finish, moves: s.star_move, ink, size: s.star_size, glow: s.star_glow, bar: Bar { wide: s.star_wide, tall: s.star_tall, edge: s.star_edge, strong: s.star_strong, stick: s.star_stick, rim: s.star_rim } }
    }
    /// What it does to the line under it, at `x` and until `end`.
    pub fn blend(&self, x: f32, end: f32, time: f64) -> Blend {
        let time = (time % 3600.) as f32;
        let beat = if self.moves == 1 { look::pulse().beat } else { 0. };
        let breath = if self.moves == 0 { 0.5 + 0.5 * (time * 2.3).sin() } else { 0.5 };
        let base = Blend { x, end, ink: self.ink, ..Blend::NONE };
        match self.mark {
            MELT => Blend {
                wide: 15. * self.bar.wide * (1. + 0.12 * beat),
                grow: (0.75 + 0.14 * breath + 0.6 * beat) * self.bar.tall * self.size,
                strong: self.bar.strong,
                shine: if self.moves == 2 { (time * 0.5).fract() * 1.3 - 0.15 } else { -1. },
                ..base
            },
            6 => Blend { clear: (self.thick(beat) * if self.bar.stick == 3 { 2.6 } else { 1.7 } + 2.6) * 3.4, ..base },
            1..=3 => Blend { clear: self.thick(beat) * if self.bar.stick == 3 { 1.1 } else { 0.5 } + 1.2 + 1.3 * self.bar.edge, ..base },
            _ => Blend::NONE,
        }
    }
    /// How wide its little bar is.
    fn thick(&self, beat: f32) -> f32 {
        (3.4 + 1.2 * beat) * self.size.max(0.7) * self.bar.wide
    }
    /// The little bar alone, built as it was chosen.
    fn stick(&self, p: &mut Painter, a: Rect, seen: f32) {
        let (bar, ink) = (self.bar, self.ink);
        let light = ink.lerp(WHITE, 0.6 * bar.strong);
        let round: Corner = if bar.stick == 1 { Corner::Radius(0.8) } else { Corner::Capsule };
        let rim = match bar.rim {
            0 => Color::BLACK.fade((0.38 * bar.edge).min(0.8)),
            1 => WHITE.fade((0.6 * bar.edge).min(1.)),
            _ => ink.fade((0.5 * bar.edge).min(1.)),
        }
        .fade(seen);
        let one = |p: &mut Painter, a: Rect, round: Corner| {
            if bar.edge > 0.01 {
                p.fill(a.expand(1.3 * bar.edge), round, rim);
            }
            p.gradient(a, round, light.fade(seen), ink.fade(seen), vec2(0., 1.));
        };
        match bar.stick {
            // Wide in the middle and thin at both ends.
            2 => {
                let n = (a.height() / 1.5).ceil().max(4.) as usize;
                let tall = a.height() / n as f32;
                for (more, whole) in [(1.3 * bar.edge, false), (0., true)] {
                    if !whole && bar.edge <= 0.01 {
                        continue;
                    }
                    for i in 0..n {
                        let t = (i as f32 + 0.5) / n as f32;
                        let wide = a.width() * 1.5 * (t * std::f32::consts::PI).sin().powf(0.8) + 0.4 + more * 2.;
                        let ink = if whole { light.lerp(ink, t).fade(seen) } else { rim };
                        p.fill(rect(a.center().x - wide * 0.5, a.top() + tall * i as f32, wide, tall), 0., ink);
                    }
                }
            }
            3 => {
                let off = a.width() * 0.75;
                for side in [-off, off] {
                    one(p, rect(a.center().x + side - a.width() * 0.32, a.top(), a.width() * 0.64, a.height()), round);
                }
            }
            4 => {
                let d = a.width().max(2.6);
                let n = ((a.height() + 1.6) / (d + 1.6)).floor().max(2.) as usize;
                let step = (a.height() - d) / (n - 1) as f32;
                for i in 0..n {
                    one(p, Rect::from_center_size(vec2(a.center().x, a.top() + d * 0.5 + step * i as f32), vec2(d, d)), Corner::Capsule);
                }
            }
            5 => {
                let a = a.expand(0.9);
                if bar.edge > 0.01 {
                    p.stroke(a.expand(1.2 * bar.edge), round, 1.2 * bar.edge, rim);
                }
                p.stroke(a, round, 1.4, light.fade(seen));
            }
            _ => one(p, a, round),
        }
    }
    pub fn icon(&self) -> Icon {
        SHAPES[self.shape].1
    }
    /// Draws it whole. `lit` is how much it's looked at, and `time` what makes it move.
    pub fn draw(&self, p: &mut Painter, c: Vec2, size: f32, lit: f32, time: f64) {
        if size < 1. {
            return;
        }
        let time = (time % 3600.) as f32;
        let (icon, ink) = (self.icon(), self.ink);
        let breath = if self.moves == 0 { 0.5 + 0.5 * (time * 2.3).sin() } else { 0. };
        let beat = if self.moves == 1 { look::pulse().beat } else { 0. };
        let size = size * self.size * (1. + 0.05 * breath + 0.3 * beat);
        let glow = self.glow * (0.4 + 0.6 * lit + 0.35 * breath + 0.6 * beat);
        let halo = |p: &mut Painter, wide: f32, soft: f32, strong: f32| {
            p.shadow(Rect::from_center_size(c, Vec2::splat(size * wide)), Corner::Capsule, size * soft, ink.fade((strong * glow).min(1.)));
        };
        // In bands, from its light above to its shade below.
        let bands = |p: &mut Painter, n: usize, of: &dyn Fn(f32) -> Color| {
            let a = Rect::from_center_size(c, Vec2::splat(size + 2.));
            let tall = a.height() / n as f32;
            for i in 0..n {
                // Each one down to the bottom, so that no seam is seen between them.
                let y = tall * i as f32;
                let m = p.add_mask(rect(a.left(), a.top() + y, a.width(), a.height() - y), 0., false, Default::default());
                p.with_mask(m, |p| p.icon(c, size, icon, of((i as f32 + 0.5) / n as f32)));
            }
        };
        let edge = |p: &mut Painter, more: f32, color: Color| {
            // An outline has no body to put an edge around.
            if icon != Icon::StarLine {
                p.icon(c, size + more, icon, color);
            }
        };
        match self.finish {
            1 => {
                halo(p, 0.8, 0.7, 0.8);
                edge(p, 3.5, Color::black(0.45));
                p.icon(c, size, icon, ink.lerp(WHITE, 0.25 * lit));
            }
            // Clear, with the light on its upper half and a white rim.
            2 => {
                halo(p, 0.9, 0.8, 0.6);
                edge(p, 3.2, Color::white(0.55));
                edge(p, 1., ink.lerp(Color::BLACK, 0.35).fade(0.85));
                bands(p, 5, &|t| WHITE.lerp(ink, (t * 1.9).min(1.)).fade(0.95 - 0.35 * t));
            }
            // A tube of light.
            3 => {
                halo(p, 1.2, 1.1, 0.75);
                halo(p, 0.5, 0.5, 1.);
                edge(p, 2.2, ink);
                p.icon(c, size - 1., icon, ink.lerp(WHITE, 0.8));
            }
            4 => {
                halo(p, 0.9, 0.8, 0.5);
                edge(p, 3.2, Color::black(0.42));
                let turn = time * if self.moves == 3 { 0. } else { 0.12 };
                bands(p, 7, &|t| Color::from_hsv((t * 0.8 + turn).fract(), 0.55, 1.));
            }
            // On a coin of its own color.
            5 => {
                halo(p, 1.1, 0.7, 0.55);
                let coin = Rect::from_center_size(c, Vec2::splat(size * 1.34));
                p.gradient(coin, Corner::Capsule, ink.lerp(WHITE, 0.35), ink.lerp(Color::BLACK, 0.3), vec2(0.3, 1.));
                p.stroke_gradient(coin, Corner::Capsule, 1., WHITE.fade(0.8), Color::white(0.1));
                p.icon(c, size * 0.86, icon, ink.lerp(Color::BLACK, 0.72));
            }
            _ => {
                halo(p, 0.9, 0.8, 0.75);
                edge(p, 3.4, ink.lerp(Color::BLACK, 0.72).fade(0.75));
                bands(p, 6, &|t| if t < 0.5 { ink.lerp(WHITE, 0.72 - 1.3 * t) } else { ink.lerp(Color::hex(0x5a1500), (t - 0.5) * 0.62) });
            }
        }
        if self.moves == 2 {
            for i in 0..4 {
                let turn = time * 0.7 + i as f32 * 1.9;
                // Each one comes and goes on its own.
                let on = (time * 1.6 + i as f32 * 2.3).sin().max(0.);
                let far = size * (0.72 + 0.16 * (i % 2) as f32);
                p.icon(c + vec2(turn.cos(), turn.sin()) * far, size * 0.42 * on, Icon::Spark, ink.lerp(WHITE, 0.6).fade(on));
            }
        }
    }
    /// Marks where the moment starts over the line or the drawing of a song: `b` is what the
    /// mark takes up from top to bottom, and `end` where the moment ends.
    pub fn mark(&self, p: &mut Painter, b: Rect, x: f32, end: f32, size: f32, lit: f32, time: f64) {
        let c = vec2(x, b.center().y);
        if self.mark == 0 || size < 1. {
            return self.draw(p, c, size, lit, time);
        }
        let ink = self.ink;
        let beat = if self.moves == 1 { look::pulse().beat } else { 0. };
        let breath = if self.moves == 0 { 0.5 + 0.5 * ((time % 3600.) as f32 * 2.3).sin() } else { 0. };
        let glow = (self.glow * (0.55 + 0.45 * lit + 0.35 * breath + 0.6 * beat)).min(1.6);
        let big = self.size * (size / 12.5).clamp(0., 1.6);
        let bar = self.bar;
        // Under the pointer it's always seen whole.
        let seen = bar.strong + (1. - bar.strong) * ((lit - 0.45) / 0.55).clamp(0., 1.);
        let wide = self.thick(beat) * (size / 12.5).clamp(0., 1.6);
        let tall = b.height() * (0.94 + 0.06 * breath) * big.min(1.12) * bar.tall;
        let halo = |p: &mut Painter, a: Rect, much: f32| p.shadow(a, Corner::Capsule, 9. * big, ink.fade((much * glow * seen).min(1.)));
        match self.mark {
            // The line has it already: only its light is missing. Looked at closely, its shape comes out.
            MELT => {
                halo(p, Rect::from_center_size(c, vec2(9. * bar.wide, tall * 0.5)), 0.5);
                let out = ((lit - 0.45) / 0.55).clamp(0., 1.);
                self.draw(p, vec2(x, b.top() - 5. * out), size * 0.95 * out, lit, time);
            }
            // A ray that goes up from the line.
            5 => {
                let up = tall * (0.9 + 0.35 * bar.tall) * (0.9 + 0.2 * beat);
                for (w, much) in [(3.4, 0.16), (2., 0.28), (0.9, 0.75)] {
                    let w = wide * w;
                    p.gradient(rect(x - w * 0.5, c.y - up, w, up), Corner::Capsule, ink.fade(0.), ink.lerp(WHITE, 0.3).fade((much * glow * seen).min(1.)), vec2(0., 1.));
                }
                let d = wide * 1.9 + 1.5;
                let dot = Rect::from_center_size(c, vec2(d, d));
                halo(p, dot, 1.);
                self.stick(p, dot, seen);
            }
            // Smaller ones that go away to both sides, as a sound does.
            6 => {
                let step = wide * if bar.stick == 3 { 2.6 } else { 1.7 } + 2.6;
                let go = if self.moves == 3 { 0.5 } else { ((time % 3600.) as f32 * 0.9).fract() };
                for i in (1..=3).rev() {
                    let k = i as f32;
                    // The wave lights each one as it passes.
                    let hit = (1. - ((go * 4.5 - k).abs())).max(0.);
                    let much = seen * (0.72 - 0.19 * k + 0.4 * hit).min(1.);
                    for side in [-1., 1.] {
                        let a = Rect::from_center_size(c + vec2(side * step * k, 0.), vec2(wide * (1. - 0.13 * k), tall * (0.86 - 0.21 * k + 0.12 * hit)));
                        Self { bar: Bar { edge: bar.edge * 0.6, ..bar }, ..*self }.stick(p, a, much);
                    }
                }
                let a = Rect::from_center_size(c, vec2(wide, tall));
                halo(p, a, 0.85);
                self.stick(p, a, seen);
            }
            // The whole best moment, between two brackets.
            7 => {
                let end = end.max(x + 14.);
                let a = rect(x, c.y - tall * 0.5, end - x, tall);
                p.gradient(a, 5., ink.fade((0.3 * glow * seen).min(0.5)), ink.fade(0.08 * seen), vec2(1., 0.));
                let arm = (wide * 1.7).clamp(4., 7.);
                let w = (wide * 0.55).max(1.4);
                halo(p, rect(x - w * 0.5, a.top(), w, tall), 0.7);
                for (x, side, much) in [(x, 1., 1.), (end, -1., 0.75)] {
                    for (more, ink) in [(1.1 * bar.edge, Color::BLACK.fade((0.38 * bar.edge).min(0.8))), (0., ink.lerp(WHITE, 0.45 * bar.strong))] {
                        let ink = ink.fade(seen * much);
                        if more > 0. || ink.a > 0. {
                            p.fill(rect(x - w * 0.5, a.top(), w, tall).expand(more), Corner::Capsule, ink);
                            for y in [a.top(), a.bottom() - w] {
                                let left = if side > 0. { x - w * 0.5 } else { x + w * 0.5 - arm };
                                p.fill(rect(left, y, arm, w).expand(more), Corner::Capsule, ink);
                            }
                        }
                    }
                }
            }
            n => {
                if n == 3 && end > x + 2. {
                    let a = rect(x, b.top(), end - x, b.height());
                    p.gradient(a, 5., ink.fade((0.4 * glow).min(0.55)), ink.fade(0.04), vec2(1., 0.));
                    p.gradient(rect(x, b.bottom() - 2., end - x, 2.), Corner::Capsule, ink, ink.fade(0.1), vec2(1., 0.));
                }
                // With the shape on top there's less bar, and both are seen.
                let room = if n == 2 { size * 0.62 } else { 0. };
                let a = Rect::from_center_size(c + vec2(0., room * 0.5), vec2(wide, (tall - room * 0.5).max(4.)));
                halo(p, a, 0.85);
                self.stick(p, a, seen);
                if n == 2 {
                    // The shape on top of it, like a pin.
                    self.draw(p, vec2(x, a.top() - size * 0.36), size * 0.9, lit, time);
                }
            }
        }
    }
    /// The same star without all that: for lists, where there are many.
    pub fn plain(&self, p: &mut Painter, c: Vec2, size: f32, h: f32) {
        if h > 0.01 {
            p.shadow(Rect::from_center_size(c, vec2(9., 9.)), Corner::Capsule, 10., self.ink.fade(0.4 * h * self.glow.min(1.5)));
        }
        p.icon(c, size, self.icon(), self.ink.fade(0.62 + 0.38 * h));
    }
    /// The burst as the song gets to its best moment. `t` goes from 0 to 1.
    pub fn burst(&self, p: &mut Painter, c: Vec2, size: f32, t: f32) {
        use std::f32::consts::TAU;
        let out = 1. - (1. - t).powi(3);
        let left = (1. - t) * (1. - t);
        let r = size * (0.5 + 1.5 * out);
        p.arc(c, r, 2.4 * left + 0.4, 0., TAU, self.ink.fade(left), self.ink.lerp(WHITE, 0.5).fade(left));
        for i in 0..7 {
            let turn = i as f32 / 7. * TAU - 1.57;
            p.icon(c + vec2(turn.cos(), turn.sin()) * r * 1.12, size * 0.55 * left.sqrt(), Icon::Spark, self.ink.lerp(WHITE, 0.4).fade(left));
        }
    }
}

/// A time to the millisecond: 1:23.456.
pub fn exact(ms: u64) -> String {
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}
/// Reads one: `1:23.456`, `83,4` or `83`.
pub fn read(said: &str) -> Option<u64> {
    let said = said.trim().replace(',', ".");
    let mut whole = 0f64;
    let parts: Vec<&str> = said.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    for part in parts {
        let v: f64 = part.trim().parse().ok()?;
        if !(0. ..1e6).contains(&v) {
            return None;
        }
        whole = whole * 60. + v;
    }
    Some((whole * 1000.).round() as u64)
}

/// What the panel of one's own star is about.
#[derive(Default)]
pub struct Editor {
    /// The song it's open for; the one playing if there's none.
    pub song: Option<Track>,
    typed: String,
    /// Another color than those offered is being chosen.
    any_ink: bool,
    dirty: Option<f64>,
    /// Since when the star of the player is held, and where it's being taken to.
    pub grab: Option<(f64, f32)>,
    pub pulled: Option<u64>,
}
impl Desk {
    /// The star the listener put on a song, on this copy or on the other service's.
    pub fn my_star(&self, uri: &str) -> Option<&Mine> {
        let all = &self.extra.my_stars;
        if all.is_empty() {
            return None;
        }
        all.get(uri).or_else(|| all.get(&twin::known(uri)??.uri))
    }
    /// The same, for a song that's known now by another name.
    pub fn my_star_ready(&self, uri: &str) {
        if let Some(m) = self.my_star(uri) {
            clip::own(uri, Some(m.at));
        }
    }
    fn my_star_key(&self, uri: &str) -> String {
        if self.extra.my_stars.contains_key(uri) {
            return uri.to_owned();
        }
        twin::known(uri).flatten().map(|w| w.uri).filter(|u| self.extra.my_stars.contains_key(u)).unwrap_or_else(|| uri.to_owned())
    }
    /// Puts the star of a song where the listener says.
    pub fn put_my_star(&mut self, t: &Track, at: u64) {
        let key = self.my_star_key(&t.uri);
        let last = t.duration_ms.max(1) - 1;
        let m = self.extra.my_stars.entry(key).or_default();
        m.at = if t.duration_ms > 0 { at.min(last) } else { at };
        m.song = Some(Box::new(t.clone()));
        clip::own(&t.uri, Some(m.at));
        self.v.peaks.renew();
        self.v.my_star.dirty = Some(0.);
    }
    pub fn drop_my_star(&mut self, uri: &str) {
        let key = self.my_star_key(uri);
        self.extra.my_stars.remove(&key);
        clip::own(uri, None);
        clip::own(&key, None);
        self.v.peaks.renew();
        self.save();
    }
    /// Opens the panel of the star of a song.
    pub fn open_my_star(&mut self, t: Option<Track>, now: f64) {
        self.v.my_star.song = t.filter(|t| !self.current(&t.uri));
        self.v.my_star.any_ink = false;
        self.v.touched.1 = now;
        self.v.pane = Pane::Star;
    }
    pub fn my_star_tick(&mut self, ctx: &mut Context) {
        // Written once it rests.
        if let Some(at) = self.v.my_star.dirty {
            if at == 0. {
                self.v.my_star.dirty = Some(ctx.time);
            } else if ctx.time - at > 0.7 {
                self.v.my_star.dirty = None;
                self.save();
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
    pub fn my_star_pane(&mut self, ui: &mut Ui) {
        let song = self.v.my_star.song.clone().or_else(|| self.audio.now_playing.clone().filter(|t| t.narration.is_none()));
        ScrollArea::new().id("my-star").height(ui.available_height()).fade(6., 18.).show(ui, |ui| {
            ui.spacing = 8.;
            match song {
                Some(t) => self.my_star_of(ui, &t),
                None => para(ui, "Pon una canción para darle su propia estrella."),
            }
            self.my_star_list(ui);
            ui.space(20.);
        });
    }
    fn my_star_of(&mut self, ui: &mut Ui, t: &Track) {
        self.ask_peak(t);
        let here = self.current(&t.uri);
        let mine = self.my_star(&t.uri).cloned();
        let theirs = peaks::known(&t.uri).filter(|s| s.by.is_some()).map(|s| s.at);
        let at = mine.as_ref().map(|m| m.at).or(theirs).unwrap_or(0);
        let face = Face::of(mine.as_ref());
        let long = t.duration_ms.max(1);

        let a = row(ui, 66.);
        surface(ui, a, 20., 0.);
        self.cover(ui, sub(a, 9., 9., 48., 48.), &t.art, false, Icon::Music);
        text(ui, sub(a, 68., 11., a.width() - 130., 24.), &t.title, 15., Weight::Semibold, text_color());
        let line = if mine.is_some() { tr("Con tu propia estrella") } else { tr("Con la que encontró la app") };
        text(ui, sub(a, 68., 33., a.width() - 130., 20.), line, 12.5, Weight::Regular, MUTED);
        let time = ui.ctx.time;
        face.draw(&mut ui.painter(), vec2(a.right() - 32., a.center().y), 24., 0.8, time);

        // The whole song: its star goes where it's pressed or pulled to.
        let a = row(ui, 118.);
        surface(ui, a, 22., 0.);
        let b = sub(a, 16., 26., a.width() - 32., 76.);
        let (r, _) = hit(ui, "my-star-wave", b, "Pon aquí tu estrella");
        let place = |ms: u64| b.left() + b.width() * (ms as f32 / long as f32).min(1.);
        let mut to = None;
        if let Some(q) = r.pointer.filter(|_| r.held || r.released || r.clicked()) {
            to = Some((((q.x - b.left()) / b.width()).clamp(0., 1.) as f64 * long as f64) as u64);
        }
        let shown = to.unwrap_or(at);
        let now = if here { place(self.audio.position_ms) } else { b.left() };
        let ink = face.ink;
        self.song_wave(ui, b, t, |x| if x >= place(shown) { ink.fade(0.85) } else { Color::white(0.32) });
        let mut p = ui.painter();
        if let Some(auto) = theirs.filter(|_| mine.is_some()) {
            // Where the app's was, to compare.
            p.fill(rect(place(auto) - 0.75, b.top() + 8., 1.5, b.height() - 16.), Corner::Capsule, Color::hex(GOLD).fade(0.6));
        }
        if here {
            p.fill(rect(now - 1., b.top(), 2., b.height()), Corner::Capsule, WHITE.fade(0.8));
        }
        p.gradient(rect(place(shown) - 1., b.top(), 2., b.height()), Corner::Capsule, ink, ink.fade(0.25), vec2(0., 1.));
        face.draw(&mut p, vec2(place(shown), b.top() - 4.), 17., 0.7, time);
        if here && self.audio.is_playing() {
            ui.ctx.request_repaint_after(Duration::from_millis(33));
        }

        // The exact time, to type or to nudge.
        let a = row(ui, 44.);
        let w = 150.;
        let b = sub(a, (a.width() - w) * 0.5, 2., w, 40.);
        let typed = &mut self.v.my_star.typed;
        let focused = ui.in_rect("my-star-time", b, |ui| ui.add(TextEdit::new(typed).hint("1:23.456").width(w)).focused);
        self.v.editing |= focused;
        if focused {
            if let Some(ms) = read(&self.v.my_star.typed).filter(|ms| *ms != at && *ms < long) {
                to = Some(ms);
            }
        } else {
            self.v.my_star.typed = exact(shown);
        }
        let steps: [(i64, &str); 8] = [(-1000, "−1 s"), (-100, "−100 ms"), (-10, "−10 ms"), (-1, "−1 ms"), (1000, "+1 s"), (100, "+100 ms"), (10, "+10 ms"), (1, "+1 ms")];
        for (r, line) in steps.chunks(4).enumerate() {
            let a = row(ui, 32.);
            let w = (a.width() - 6. * 3.) / 4.;
            for (n, (step, name)) in line.iter().enumerate() {
                if pill(ui, ("my-star-step", r, n), sub(a, (w + 6.) * n as f32, 0., w, 32.), name, None, false) {
                    to = Some(at.saturating_add_signed(*step));
                }
            }
        }
        let a = row(ui, 38.);
        let w = (a.width() - 8.) * 0.5;
        ui.add_enabled(here, |ui| {
            if pill(ui, "my-star-here", sub(a, 0., 0., w, 36.), "Donde suena ahora", Some(Icon::Pin), false) {
                to = Some(self.audio.position_ms);
            }
        });
        if pill(ui, "my-star-hear", sub(a, w + 8., 0., w, 36.), "Escucharla", Some(Icon::Play), true) {
            let t = t.clone();
            self.play_from_star(&t);
        }
        if let Some(to) = to.filter(|to| *to != at || mine.is_none() && !r.held) {
            self.put_my_star(t, to);
        }

        heading(ui, "Color");
        let now = mine.as_ref().and_then(|m| m.ink).unwrap_or(self.extra.style.star_mine);
        let (mut ink, mut shape) = (None, None);
        let any = !SWATCHES.contains(&now) || self.v.my_star.any_ink;
        if let Some(n) = swatches(ui, "my-star-ink", now, any) {
            self.v.my_star.any_ink = n.is_none();
            ink = n;
        }
        if any {
            let c = spectrum(ui, "my-star-any", now);
            ink = ink.or((c != now).then_some(c));
        }
        heading(ui, "Forma");
        let on = mine.as_ref().and_then(|m| m.shape).unwrap_or(self.extra.style.star_shape);
        if let Some(n) = shapes(ui, "my-star-shape", on, Face::of(mine.as_ref().or(Some(&Mine::default())))) {
            shape = Some(n);
        }
        if ink.is_some() || shape.is_some() {
            // Dressing it makes it one's own, where it was.
            self.put_my_star(t, at);
            let key = self.my_star_key(&t.uri);
            if let Some(m) = self.extra.my_stars.get_mut(&key) {
                m.ink = ink.or(m.ink);
                m.shape = shape.or(m.shape);
            }
        }
        let a = row(ui, 38.);
        let w = (a.width() - 8.) * 0.5;
        ui.add_enabled(mine.is_some(), |ui| {
            if pill(ui, "my-star-drop", sub(a, 0., 0., w, 36.), "Volver a la de la app", Some(Icon::Backward), false) {
                self.drop_my_star(&t.uri);
            }
        });
        if pill(ui, "my-star-all", sub(a, w + 8., 0., w, 36.), "Cambiar todas", Some(Icon::Palette), false) {
            (self.v.pane, self.v.studio.zone) = (Pane::Studio, 6);
        }
    }
    fn my_star_list(&mut self, ui: &mut Ui) {
        if self.extra.my_stars.is_empty() {
            return;
        }
        ui.space(6.);
        heading(ui, "Con tu estrella");
        let mut all: Vec<(String, Mine)> = self.extra.my_stars.iter().map(|(u, m)| (u.clone(), m.clone())).collect();
        all.sort_by_key(|(u, m)| (m.song.as_ref().map(|t| t.title.to_lowercase()), u.clone()));
        for (uri, m) in all {
            let a = row(ui, 52.);
            let Some(t) = m.song.as_ref().filter(|_| a.intersects(&ui.clip)) else { continue };
            let (r, h) = hit(ui, ("starred", &uri), a, &t.title);
            surface(ui, a, 16., h * 0.6);
            self.cover(ui, sub(a, 7., 7., 38., 38.), &t.art, false, Icon::Music);
            text(ui, sub(a, 54., 7., a.width() - 140., 21.), &t.title, 13.5, Weight::Semibold, if self.current(&uri) { accent_color() } else { text_color() });
            text(ui, sub(a, 54., 26., a.width() - 140., 18.), &format!("{}  ·  {}", exact(m.at), t.artist_names), 12., Weight::Regular, MUTED);
            Face::of(Some(&m)).plain(&mut ui.painter(), vec2(a.right() - 58., a.center().y), 18., 1.);
            if icon(ui, ("unstar", &uri), sub(a, a.width() - 38., 9., 34., 34.), Icon::Close, "Volver a la de la app", false) {
                self.drop_my_star(&uri);
            } else if r.clicked() {
                self.open_my_star(Some((**t).clone()), ui.ctx.time);
            }
        }
    }
    /// The choices for every star, in the panel of the appearance.
    pub fn studio_star(&mut self, ui: &mut Ui) {
        heading(ui, "La estrella del mejor momento");
        let a = row(ui, 84.);
        surface(ui, a, 20., 0.);
        let (time, y) = (ui.ctx.time, a.center().y - 8.);
        let faces = [(0.28, None, "La de la app"), (0.72, Some(Mine::default()), "La que pones tú")];
        for (x, mine, name) in faces {
            let c = vec2(a.left() + a.width() * x, y);
            Face::of(mine.as_ref()).draw(&mut ui.painter(), c, 30., 0.8, time);
            center(ui, Rect::from_center_size(vec2(c.x, a.bottom() - 13.), vec2(a.width() * 0.44, 18.)), name, 11.5, Weight::Medium, MUTED);
        }
        let still = self.extra.reduce || self.eco();
        let s = &mut self.extra.style;
        if !still && s.star_move != 3 {
            ui.ctx.request_repaint_after(Duration::from_millis(40));
        }
        if let Some(n) = shapes(ui, "star-shape", s.star_shape, Face { finish: 1, ..Face::of(None) }) {
            s.star_shape = n;
        }
        let row_of = |ui: &mut Ui, key: &str, v: &mut usize, names: &[&str], columns: usize| {
            let w = (ui.available_width() - 6. * (columns - 1) as f32) / columns as f32;
            for (r, line) in names.chunks(columns).enumerate() {
                let a = row(ui, 36.);
                for (c, name) in line.iter().enumerate() {
                    let n = r * columns + c;
                    if pill(ui, (key, n), sub(a, (w + 6.) * c as f32, 0., w, 34.), name, None, *v == n) {
                        *v = n;
                    }
                }
            }
        };
        let mut mark = s.star_mark;
        pick_mark(ui, &mut mark, s.line);
        s.star_mark = mark;
        let part = |v: f32| format!("{:.0} %", v * 100.);
        if mark > 0 {
            if mark != MELT && mark != 7 && mark != 5 {
                label(ui, "Estructura");
                row_of(ui, "star-stick", &mut s.star_stick, &STICKS, 3);
            }
            studio::slide(ui, "Ancho", &mut s.star_wide, 0.4..=2.4, part);
            studio::slide(ui, "Alto", &mut s.star_tall, 0.35..=1.15, part);
            studio::slide(ui, "Contraste", &mut s.star_strong, 0.15..=1., part);
            if mark != MELT {
                studio::slide(ui, "Contorno", &mut s.star_edge, 0.0..=2., part);
                if s.star_edge > 0. && mark != 7 {
                    row_of(ui, "star-rim", &mut s.star_rim, &RIMS, 3);
                }
            }
        }
        label(ui, "Acabado");
        row_of(ui, "star-finish", &mut s.star_finish, &FINISHES, 3);
        label(ui, "Movimiento");
        row_of(ui, "star-move", &mut s.star_move, &MOVES, 2);
        label(ui, "Color");
        row_of(ui, "star-ink", &mut s.star_ink, &INKS, 3);
        if s.star_ink == 2 {
            s.star_own = spectrum(ui, "star-own", s.star_own);
        }
        label(ui, "El de las que pones tú");
        if let Some(Some(c)) = swatches(ui, "star-mine", s.star_mine, false) {
            s.star_mine = c;
        }
        studio::slide(ui, "Tamaño", &mut s.star_size, 0.7..=1.8, |v| format!("{:.0} %", v * 100.));
        studio::slide(ui, "Brillo", &mut s.star_glow, 0.0..=2., |v| format!("{:.0} %", v * 100.));
        let a = row(ui, 38.);
        if pill(ui, "star-mine-open", a, "Poner la mía en esta canción", Some(Icon::Star), false) {
            self.open_my_star(None, ui.ctx.time);
        }
    }
}
/// A song that isn't any, to try the lines on.
fn sample() -> &'static [u8] {
    static SONG: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
    (0..240)
        .map(|i| {
            let k = i as f32 / 240.;
            let part = if k < 0.12 { 0.35 } else if k < 0.4 { 0.6 } else if k < 0.72 { 1. } else if k < 0.85 { 0.55 } else { 0.85 };
            (255. * part * (0.62 + 0.38 * ((i as f32 * 1.7).sin() * (i as f32 * 0.61).cos()).abs())) as u8
        })
        .collect()
    });
    &SONG
}
/// A piece of the player with its line and its star, just as it'll be.
fn try_line(p: &mut Painter, b: Rect, kind: usize, face: &Face, time: f64) {
    let at = if kind == 2 { playback::bar_at(b, 0.42) } else { b.left() + b.width() * 0.42 };
    let end = b.left() + b.width() * 0.74;
    let see = playback::See { pos: 0.22, h: 0., wavy: 1., time: (time % 3600.) as f32 };
    playback::paint_line(p, b, kind, sample(), &see, &face.blend(at, end, time));
    let tall = if matches!(kind, 2 | 7) { 28. } else { 20. };
    face.mark(p, Rect::from_center_size(b.center(), vec2(b.width(), tall)), at, end, 12.5, 0.45, time);
}
/// Eight to choose from, each one drawn as it would be in the player.
fn eight(ui: &mut Ui, key: &str, v: &mut usize, names: &[&str; 8], paint: impl Fn(&mut Painter, Rect, usize)) {
    let w = (ui.available_width() - 18.) / 4.;
    for (r, line) in names.chunks(4).enumerate() {
        let a = row(ui, 66.);
        for (i, name) in line.iter().enumerate() {
            let n = r * 4 + i;
            let b = sub(a, (w + 6.) * i as f32, 0., w, 64.);
            // What's scrolled out of sight isn't drawn.
            if !b.intersects(&ui.clip) {
                continue;
            }
            let (q, h) = hit(ui, (key, n), b, name);
            let on = ui.ctx.animate_bool(q.id.with("on"), *v == n, Tuning::SMOOTH).clamp(0., 1.);
            let b = b.shrink(press(ui, &q) * 1.5);
            surface(ui, b, 15., h * 0.8);
            let mut p = ui.painter();
            p.stroke(b, 15., 1.6, Color::hex(GOLD).lerp(accent_color(), 0.5).fade(on));
            paint(&mut p, sub(b, 9., 7., b.width() - 18., 32.), n);
            center(ui, sub(b, 0., 41., b.width(), 20.), name, 11.5, Weight::Medium, MUTED.lerp(WHITE, on));
            if q.clicked() {
                *v = n;
            }
        }
    }
}
/// The lines of the song, with the star each one would have.
pub fn pick_line(ui: &mut Ui, v: &mut usize, tuned: (&mut f32, &mut f32)) {
    label(ui, "Línea de la canción");
    let time = ui.ctx.time;
    let face = Face::of(None);
    eight(ui, "line", v, &style::LINES, |p, b, n| try_line(p, b, n, &face, time));
    let (kind, s) = (*v, tuned);
    let part = |v: f32| format!("{:.0} %", v * 100.);
    if matches!(kind, 1 | 2 | 6) {
        studio::slide(ui, ["", "Cuántas ondas", "Cuántas barritas", "", "", "", "Cuántos puntos"][kind], s.0, 0.5..=1.8, part);
    }
    studio::slide(ui, if matches!(kind, 2 | 7) { "Altura" } else { "Grosor de la línea" }, s.1, 0.5..=1.8, part);
}
/// What marks the moment, over the line that the player has.
fn pick_mark(ui: &mut Ui, v: &mut usize, kind: usize) {
    label(ui, "Cómo se marca en la canción");
    let time = ui.ctx.time;
    eight(ui, "star-mark", v, &MARKS, |p, b, n| try_line(p, b, kind, &Face { mark: n, ..Face::of(None) }, time));
    let a = row(ui, 58.);
    surface(ui, a, 20., 0.);
    try_line(&mut ui.painter(), a.shrink2(vec2(20., 13.)), kind, &Face::of(None), time);
}
fn label(ui: &mut Ui, said: &str) {
    let a = row(ui, 22.);
    text(ui, sub(a, 3., 0., a.width() - 6., 22.), said, 13.5, Weight::Medium, MUTED);
}
/// The shapes to choose from. The one pressed.
fn shapes(ui: &mut Ui, key: &str, on: usize, face: Face) -> Option<usize> {
    let mut out = None;
    let n = 6;
    let w = (ui.available_width() - 6. * (n - 1) as f32) / n as f32;
    for (r, line) in SHAPES.chunks(n).enumerate() {
        let a = row(ui, 50.);
        for (c, (name, _)) in line.iter().enumerate() {
            let i = r * n + c;
            let b = sub(a, (w + 6.) * c as f32, 0., w, 48.);
            let (q, h) = hit(ui, (key, i), b, name);
            let lit = ui.ctx.animate_bool(q.id.with("on"), on == i, Tuning::SMOOTH).clamp(0., 1.);
            let b = b.shrink(press(ui, &q) * 1.5);
            surface(ui, b, 15., h * 0.8);
            ui.painter().stroke(b, 15., 1.6, face.ink.fade(lit));
            Face { shape: i, moves: 3, size: 1., ..face }.draw(&mut ui.painter(), b.center(), 20. + 2. * h, 0.3 * h + 0.5 * lit, 0.);
            if q.clicked() {
                out = Some(i);
            }
        }
    }
    out
}
/// Colors to choose from, and at the end any other. `Some(None)` is that one.
fn swatches(ui: &mut Ui, key: &str, now: u32, any: bool) -> Option<Option<u32>> {
    let mut out = None;
    let a = row(ui, 40.);
    let n = SWATCHES.len() + 1;
    let w = a.width() / n as f32;
    for i in 0..n {
        let b = sub(a, w * i as f32, 0., w, 40.);
        let c = SWATCHES.get(i).copied();
        let (q, h) = hit(ui, (key, i), b, if c.is_some() { "Color" } else { "Otro color" });
        let on = if any { c.is_none() } else { c == Some(now) };
        let d = 25. + 2.5 * h - 2. * press(ui, &q);
        let dot = Rect::from_center_size(b.center(), vec2(d, d));
        let mut p = ui.painter();
        match c {
            Some(c) => p.fill(dot, Corner::Capsule, Color::hex(c)),
            None => {
                for k in 0..6 {
                    let part = std::f32::consts::TAU / 6.;
                    p.arc(b.center(), d * 0.5, d * 0.5, k as f32 * part, part, Color::from_hsv(k as f32 / 6., 0.7, 1.), Color::from_hsv((k + 1) as f32 / 6. % 1., 0.7, 1.));
                }
            }
        }
        if on {
            p.stroke(dot.expand(3.5), Corner::Capsule, 2., WHITE);
        }
        if q.clicked() {
            out = Some(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_time_is_read_as_it_is_written() {
        for ms in [0, 999, 83_456, 3_723_004] {
            assert_eq!(read(&exact(ms)), Some(ms));
        }
        assert_eq!(read("83,4"), Some(83_400));
        assert_eq!(read(" 1:02 "), Some(62_000));
        for bad in ["", "a", "1:b", "-3", "1:2:3:4"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
