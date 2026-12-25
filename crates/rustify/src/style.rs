//! Everything about the appearance that can be chosen: a `Style` is one whole look of the
//! app, and each field one choice. Being only data, a style can be saved, copied as text and
//! sent to someone. `look` puts it to work and `studio` is where it is changed.
use crate::stars;
use serde::{Deserialize, Serialize};

/// The accent that follows the cover, and the one of a chosen color.
pub const COVER: usize = 0;
pub const OWN: usize = 13;
/// What the numbers between those two were in the styles saved before.
const OLD_INKS: [u32; 12] = [0xc0adff, 0x8fc4ff, 0x7fe3d4, 0x7be39a, 0x1ed760, 0xf2d37c, 0xffb885, 0xff7d6b, 0xff4a57, 0xffa6cf, 0xff5fc4, 0xf4f2fa];

/// Colors that go well together: the main one and the second.
pub const PALETTES: [(&str, u32, u32); 20] = [
    ("Luna", 0xf1eefb, 0xb8c4ff),
    ("Coral", 0xff8f7a, 0xffc46b),
    ("Melocotón", 0xffb38a, 0xff8fa3),
    ("Miel", 0xffcf70, 0xff9e6b),
    ("Lima", 0xc8f169, 0x6fe3a5),
    ("Menta", 0x7df0c0, 0x5cc8ff),
    ("Jade", 0x5fe0b0, 0xb6f07a),
    ("Laguna", 0x5fe0e6, 0x7c9cff),
    ("Cielo", 0x8fc8ff, 0xb7a8ff),
    ("Zafiro", 0x7da2ff, 0x5fe0e6),
    ("Lavanda", 0xc9b8ff, 0xffb3d9),
    ("Uva", 0xb693ff, 0xff8ad8),
    ("Orquídea", 0xff9ae0, 0xa99cff),
    ("Rosa", 0xffa6c4, 0xffd2b0),
    ("Cereza", 0xff7a8c, 0xffb199),
    ("Rubí", 0xff5a66, 0xff9a5c),
    ("Cobre", 0xe8a77c, 0xf2d6a8),
    ("Arena", 0xf0d6a8, 0xc9b79a),
    ("Hielo", 0xcfeaff, 0x9fd8e8),
    ("Grafito", 0xc9ccd6, 0x8e94a8),
];

pub const PANELS: [&str; 4] = ["Cristal", "Ahumado", "Esmerilado", "Líquido"];
pub const SIDE_CUTS: [&str; 3] = ["Una pieza", "Dos piezas", "Tres piezas"];
pub const BAR_CUTS: [&str; 2] = ["Una pieza", "Tres piezas"];
/// How the two accounts look at the top.
pub const FACES: [&str; 3] = ["Foto y logo", "Solo fotos", "Solo logos"];
pub const HEADS: [&str; 2] = ["Piezas sueltas", "Barra de cristal"];
pub const SHELVES: [&str; 2] = ["Sueltas", "Cada una en su cristal"];
pub const EDGES: [&str; 5] = ["Sin marco", "Fino", "Marcado", "Doble", "Neón"];
pub const EDGE_INKS: [&str; 4] = ["Blanco", "Color", "Dos colores", "Arcoíris"];
pub const COVERS: [&str; 4] = ["Suaves", "Rectas", "Muy curvas", "Discos"];
pub const CARDS: [&str; 2] = ["Portada", "Tarjeta"];
pub const DENSITIES: [&str; 3] = ["Juntas", "Normal", "Amplias"];
pub const SIDES: [&str; 5] = ["Izquierda", "Derecha", "Arriba", "Abajo", "Oculta"];
pub const BARS: [&str; 3] = ["Flotante", "De lado a lado", "Isla"];
pub const ORDERS: [&str; 3] = ["Botones al centro", "Botones a la izquierda", "Línea arriba"];
pub const LINES: [&str; 8] = ["Línea", "Onda", "Sonido", "Gruesa", "Cristal", "Neón", "Puntos", "Relieve"];
pub const BACKS: [&str; 6] = ["Portada difuminada", "Portada en movimiento", "Degradado", "Color liso", "Negro", "Vídeo de la canción"];
/// The one of [`BACKS`] that plays the song's video behind everything.
pub const FILM_BACK: usize = 5;
/// What colors the moving things take.
pub const WAVE_INKS: [&str; 7] = ["De la canción", "Blanco", "Violeta", "Celeste", "Rosa", "Menta", "Dorado"];
/// The corners of the window: a twentieth more than the 0.18 that Windows gives.
pub const WINDOW: f32 = 0.23;
pub const SCENES: [&str; 56] = [
    "Ninguna", "Olas", "Barras", "Anillos", "Aurora", "Estrellas", "Gotas", "Hilos", "Atardecer", "Lluvia", "Nubes de color",
    "Voz", "Puntos", "Picos", "Chispa", "Seda", "Trama", "Pulso", "Cinta", "Latido",
    "Relieve", "Panal", "Rayos", "Túnel", "Mar de puntos", "Mármol", "Vidriera", "Cortina", "Estanque", "Hélice", "Burbujas",
    "Mosaico", "Llamas", "Nebulosa", "Ciudad", "Galaxia", "Piano", "Dos orillas", "Flechas", "Órbitas",
    "Reflejo", "Mapa", "Cuerdas", "Lazo", "Ecos", "Luna", "Cometas",
    "Telaraña", "Relámpago", "Red", "Corona", "Luces", "Bloques", "Nieve", "Fuegos", "Eclipse",
];
/// The same ones by what they look like, to look for them. With «Ninguna» before them, each
/// family fills its rows of three.
pub const FAMILIES: [(&str, &[usize]); 5] = [
    ("Ondas", &[1, 37, 20, 24, 28, 4, 27, 10, 25, 40, 41]),
    ("Líneas", &[18, 7, 15, 29, 14, 19, 42, 43, 47, 48, 49]),
    ("Barras", &[2, 11, 17, 12, 13, 36, 34, 44, 50, 51, 52]),
    ("Formas", &[21, 26, 31, 16, 6, 30, 38, 23, 22, 3, 39]),
    ("Cielo", &[8, 32, 33, 35, 5, 9, 45, 46, 53, 54, 55]),
];
/// The seconds that a wave takes to leave: what burns down or sets needs longer than what falls.
pub fn leaves(kind: usize) -> f32 {
    match kind {
        4 | 8 | 10 | 32..=35 | 39 | 45 | 55 => 2.8,
        5 | 9 | 23 | 25..=28 | 40 | 41 | 46 | 53 | 54 => 2.2,
        2 | 11 | 12 | 14 | 17 | 48 | 51 => 1.2,
        _ => 1.7,
    }
}
/// What a wave has to be told, by its kind.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Moves {
    /// It can go up and down.
    pub up: bool,
    /// It has a middle, which can be anywhere.
    pub middle: bool,
}
pub fn moves(kind: usize) -> Moves {
    let n = kind.wrapping_sub(1);
    let ground = matches!(n, 0 | 1 | 11 | 12 | 15 | 19 | 31 | 33 | 35 | 3 | 7 | 23 | 50 | 51);
    Moves {
        up: ground || matches!(n, 2 | 6 | 10 | 13 | 14 | 16 | 17 | 18 | 21 | 22 | 28 | 34 | 38 | 39 | 43 | 44 | 46 | 47 | 49 | 54),
        middle: !matches!(n, 3 | 4 | 5 | 6 | 8 | 9 | 14 | 18 | 24 | 25 | 26 | 27 | 29 | 32 | 41 | 42 | 45 | 47 | 48 | 52 | 53),
    }
}
/// Where the color behind everything comes from.
pub const SOURCES: [&str; 3] = ["La canción", "Lo que miras", "Mis colores"];
/// How the window is arranged when it's made big.
pub const GROWS: [&str; 3] = ["Nada", "Se une", "Se une y sale la canción"];
pub const PANES: [&str; 2] = ["Flotante", "A un lado"];
/// Where there can be waves, each with its own.
pub const PLACES: [&str; 6] = ["Fondo", "Reproductor", "Menú", "Paneles", "Vista grande", "Flotantes"];
pub mod place {
    pub const BACK: usize = 0;
    pub const BAR: usize = 1;
    pub const SIDE: usize = 2;
    pub const PANES: usize = 3;
    pub const STAGE: usize = 4;
    pub const FLOATS: usize = 5;
}
pub const ENTERS: [&str; 4] = ["Deslizar", "Fundir", "Subir", "Al instante"];
pub const OPENS: [&str; 4] = ["Desde la portada", "Subir", "Círculo", "Fundir"];
pub const STAGES: [&str; 5] = ["Clásica", "Disco", "Portada entera", "Portada y letra", "Mínima"];
pub const BUTTONS: [&str; 3] = ["Puntos", "Puntos a la izquierda", "Como Windows"];
pub const SEARCHES: [&str; 3] = ["Centro", "Izquierda", "Derecha"];
pub const FLOATS: [&str; 2] = ["Portada", "Lo que hay detrás"];

/// What the buttons of the player that can be hidden are, by their bit in `bar_hide`.
pub const BAR_PARTS: [&str; 10] = ["Mini reproductor", "Detalles", "Letra", "Cola", "Dispositivos", "Vista grande", "Estrellita", "Volumen", "Ritmo", "Tonalidad"];
/// The mini player: a card with its buttons, or the cover alone.
pub const MINIS: [&str; 2] = ["Con botones", "Solo la portada"];
/// What its card has, by their bit in `mini_hide`.
pub const MINI_PARTS: [&str; 9] = ["Portada", "Título", "Artista", "Barra", "Shazam", "Aleatorio", "Saltar", "Corazón", "Letra"];
pub const PHONE_BARS: [&str; 3] = ["Tarjeta", "Cápsula", "Completo"];
pub const DISCS: [&str; 2] = ["Como las demás", "Redonda"];

/// What moves with the music in one place, and how.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wave {
    /// Which of [`SCENES`]. 0 is none.
    pub kind: usize,
    /// Which of [`WAVE_INKS`].
    pub ink: usize,
    pub rainbow: bool,
    pub power: f32,
    /// How much of the place it takes.
    pub height: f32,
    pub zoom: f32,
    pub speed: f32,
    pub react: f32,
    /// How far over its usual height, from -1 to 1.
    pub up: f32,
    /// Where its middle is, from the left at 0 to the right at 1.
    pub middle: f32,
    /// Quarters of a turn, with the clock: which of [`TURNS`].
    pub turn: usize,
    /// It's only here while the music sounds: it arrives and leaves with it.
    pub with_music: bool,
    /// How long that takes, over what its kind does.
    pub leave: f32,
    /// It was only upside down before it could be turned.
    #[serde(skip_serializing)]
    pub flip: bool,
}
/// The side that a wave rests on, by its quarters of a turn.
pub const TURNS: [&str; 4] = ["Abajo", "Izquierda", "Arriba", "Derecha"];
impl Default for Wave {
    fn default() -> Self {
        Self { kind: 0, ink: 0, rainbow: false, power: 0.6, height: 0.5, zoom: 1., speed: 1., react: 1., up: 0., middle: 0.5, turn: 0, with_music: false, leave: 1., flip: false }
    }
}
impl Wave {
    /// The ones there are in each place before anyone changes them.
    pub fn usual() -> [Self; PLACES.len()] {
        if cfg!(target_os = "android") { Self::usual_phone() } else { Self::usual_desk() }
    }
    /// A phone starts with waves only on the player and the big view: the rest stays still,
    /// which reads better on a small screen and costs no battery.
    pub fn usual_phone() -> [Self; PLACES.len()] {
        let mut all = Self::usual_desk();
        for n in [place::BACK, place::SIDE, place::PANES] {
            all[n].kind = 0;
        }
        all
    }
    pub fn usual_desk() -> [Self; PLACES.len()] {
        let quiet = Self { power: 0.45, height: 0.7, ..Self::default() };
        let mut all = [Self::default(), quiet, quiet, quiet, Self::default(), Self { kind: 1, power: 0.7, ..Self::default() }];
        all[place::PANES].power = 0.35;
        all
    }
    /// One of that kind with everything else by chance.
    pub fn surprise(kind: usize, roll: &mut impl FnMut(usize) -> usize) -> Self {
        let mut part = |low: f32, high: f32| low + (high - low) * roll(100) as f32 / 99.;
        let (power, height, zoom, speed) = (part(0.5, 0.9), part(0.4, 0.9), part(0.7, 1.7), part(0.6, 1.5));
        let (up, middle) = (part(-0.3, 0.6), part(0.1, 0.9));
        let can = moves(kind);
        Self {
            kind, power, height, zoom, speed,
            ink: if roll(3) == 0 { 1 + roll(WAVE_INKS.len() - 1) } else { 0 },
            rainbow: roll(6) == 0,
            up: if can.up && roll(2) == 0 { up } else { 0. },
            middle: if can.middle && roll(2) == 0 { middle } else { 0.5 },
            turn: if roll(4) == 0 { roll(TURNS.len()) } else { 0 },
            ..Self::default()
        }
    }
    fn sane(mut self, usual: Self) -> Self {
        cap(&mut self.kind, SCENES.len());
        cap(&mut self.ink, WAVE_INKS.len());
        lim(&mut self.power, 0., 1., usual.power);
        lim(&mut self.height, 0.1, 1., usual.height);
        lim(&mut self.zoom, 0.4, 2.5, 1.);
        lim(&mut self.speed, 0., 3., 1.);
        lim(&mut self.react, 0., 2., 1.);
        lim(&mut self.up, -1., 1., 0.);
        lim(&mut self.leave, 0.3, 3., 1.);
        lim(&mut self.middle, 0., 1., 0.5);
        if std::mem::take(&mut self.flip) {
            (self.turn, self.middle) = (2, 1. - self.middle);
        }
        cap(&mut self.turn, TURNS.len());
        self
    }
}
/// How the waves were written before each place had its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OldWaves {
    scene: Option<usize>,
    scene_place: Option<usize>,
    scene_power: Option<f32>,
    scene_height: Option<f32>,
    scene_speed: Option<f32>,
    scene_react: Option<f32>,
    scene_rainbow: Option<bool>,
    scene_ink: Option<usize>,
    float_scene: Option<bool>,
    float_wave: Option<usize>,
    float_ink: Option<usize>,
    float_power: Option<f32>,
}
impl OldWaves {
    fn into(self, waves: &mut [Wave; PLACES.len()]) {
        let one = Wave {
            kind: self.scene.unwrap_or(0),
            ink: self.scene_ink.unwrap_or(0),
            rainbow: self.scene_rainbow.unwrap_or(false),
            power: self.scene_power.unwrap_or(0.6),
            height: self.scene_height.unwrap_or(0.5),
            speed: self.scene_speed.unwrap_or(1.),
            react: self.scene_react.unwrap_or(1.),
            ..Wave::default()
        };
        if one.kind > 0 {
            waves[[place::BACK, place::STAGE, place::BAR][self.scene_place.unwrap_or(0).min(2)]] = one;
        }
        if [self.float_wave.is_some(), self.float_ink.is_some(), self.float_power.is_some(), self.float_scene.is_some()].contains(&true) || one.kind > 0 {
            // Theirs were the ones of the app unless they had another.
            let kind = [self.float_wave.unwrap_or(0), one.kind, 1].into_iter().find(|k| *k > 0).unwrap_or(1);
            waves[place::FLOATS] = Wave {
                kind: if self.float_scene == Some(false) { 0 } else { kind },
                ink: self.float_ink.filter(|i| *i > 0).unwrap_or(one.ink),
                power: self.float_power.unwrap_or(0.75) * 0.95,
                ..one
            };
        }
    }
}

/// The glass of one part of the app, when it isn't the same as everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skin {
    pub own: bool,
    pub panel: usize,
    pub milk: f32,
    pub blur: f32,
    pub bend: f32,
    pub shine: f32,
    pub vivid: f32,
    pub shadow: f32,
    pub edge: usize,
    pub edge_width: f32,
    pub edge_ink: usize,
    pub round: f32,
}
impl Default for Skin {
    fn default() -> Self {
        Self { own: false, panel: 0, milk: 0.22, blur: 32., bend: 1., shine: 1., vivid: 1.6, shadow: 1., edge: 0, edge_width: 1.6, edge_ink: 1, round: 1. }
    }
}
impl Skin {
    /// The glass of the whole app.
    pub fn of(s: &Style) -> Self {
        Self {
            own: true, panel: s.panel, milk: s.milk, blur: s.blur, bend: s.bend, shine: s.shine, vivid: s.vivid, shadow: s.shadow, edge: s.edge,
            edge_width: s.edge_width, edge_ink: s.edge_ink, round: s.round,
        }
    }
    pub fn put(&self, s: &mut Style) {
        (s.panel, s.edge, s.edge_ink) = (self.panel, self.edge, self.edge_ink);
        (s.milk, s.blur, s.bend, s.shine, s.vivid) = (self.milk, self.blur, self.bend, self.shine, self.vivid);
        (s.shadow, s.edge_width, s.round) = (self.shadow, self.edge_width, self.round);
    }
    fn sane(self) -> Self {
        let mut s = Style::default();
        self.put(&mut s);
        Self { own: self.own, ..Self::of(&s.sane_glass()) }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    // Colors
    pub accent: usize,
    /// The chosen color, for `OWN`.
    pub own: u32,
    /// The second color, for frames, waves and gradients. `None` is taken from the first.
    pub second: Option<u32>,
    /// The colors of each kind of thing, in the order of `css::PAINTS`; without one it has the usual.
    pub paint: [Option<u32>; crate::css::PAINTS.len()],
    // Glass
    pub panel: usize,
    pub milk: f32,
    pub blur: f32,
    pub bend: f32,
    pub shine: f32,
    pub vivid: f32,
    pub shadow: f32,
    // Frame and shapes
    pub edge: usize,
    pub edge_width: f32,
    pub edge_ink: usize,
    pub round: f32,
    pub covers: usize,
    pub cards: usize,
    pub card_size: f32,
    pub density: usize,
    // Letters
    pub body: Option<String>,
    pub title: Option<String>,
    pub verse: Option<String>,
    pub heavier: f32,
    pub spacing: f32,
    pub caps: bool,
    pub zoom: f32,
    // Where things are
    pub side: usize,
    pub side_width: f32,
    pub bar_top: bool,
    pub bar: usize,
    pub order: usize,
    pub line: usize,
    pub gap: f32,
    pub boxed: bool,
    /// In how many pieces of glass each part comes, and how far apart they are.
    pub side_cut: usize,
    pub bar_cut: usize,
    pub head: usize,
    pub shelves: usize,
    pub seam: f32,
    pub search: usize,
    pub buttons: usize,
    pub drawer_left: bool,
    /// Queue, lyrics and the rest: a floating piece of glass, or one side of the window.
    pub panes: usize,
    /// What the parts do in a big window: see `grown`. Nothing unless it's asked for; the name it's
    /// kept with isn't the one of when it came chosen.
    #[serde(rename = "when_big")]
    pub grow: usize,
    /// See `FACES`.
    pub faces: usize,
    /// From what width it's big.
    pub grow_at: f32,
    /// How round the window itself is, from straight to the roundest that it can be.
    pub window: f32,
    // Behind
    pub back_from: usize,
    pub back: usize,
    pub veil: f32,
    /// What moves with the music, in each of [`PLACES`].
    pub waves: [Wave; PLACES.len()],
    #[serde(flatten, skip_serializing)]
    pub old_waves: OldWaves,
    // Motion
    pub speed: f32,
    pub bounce: f32,
    pub enter: usize,
    pub open: usize,
    pub stage: usize,
    // Small windows
    pub float: usize,
    pub float_cover: usize,
    pub mini: usize,
    pub mini_hide: u32,
    // Each part with its own glass
    pub bar_skin: Skin,
    pub side_skin: Skin,
    pub float_skin: Skin,
    /// Which of [`BAR_PARTS`] aren't there.
    pub bar_hide: u32,
    pub bar_cover: usize,
    /// How the player at the foot of a phone is: see `PHONE_BARS`.
    pub bar_phone: usize,
    pub stage_cover: f32,
    // The star of the best moment: see `stars`
    pub star_mark: usize,
    /// How many pieces the line of the song has, and how thick or tall it is.
    pub line_many: f32,
    pub line_tall: f32,
    pub star_shape: usize,
    pub star_finish: usize,
    pub star_move: usize,
    pub star_ink: usize,
    pub star_own: u32,
    /// The color of those put by hand.
    pub star_mine: u32,
    pub star_size: f32,
    pub star_glow: f32,
    /// How its little bar is: see `stars::Bar`.
    pub star_wide: f32,
    pub star_tall: f32,
    pub star_edge: f32,
    pub star_strong: f32,
    pub star_stick: usize,
    pub star_rim: usize,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            accent: COVER,
            own: 0xc9b8ff,
            second: None,
            paint: Default::default(),
            panel: 0,
            milk: 0.22,
            blur: 32.,
            bend: 1.,
            shine: 1.,
            vivid: 1.6,
            shadow: 1.,
            edge: 0,
            edge_width: 1.6,
            edge_ink: 1,
            round: 1.,
            covers: 0,
            cards: 0,
            card_size: 1.,
            density: 1,
            body: None,
            title: None,
            verse: None,
            heavier: 0.,
            spacing: 0.,
            caps: false,
            zoom: 1.,
            side: 0,
            side_width: 1.,
            bar_top: false,
            bar: 0,
            order: 0,
            line: 0,
            gap: 16.,
            boxed: false,
            side_cut: 0,
            bar_cut: 0,
            head: 0,
            shelves: 0,
            seam: 8.,
            search: 0,
            buttons: 0,
            drawer_left: false,
            panes: 0,
            grow: 0,
            faces: 0,
            grow_at: 1500.,
            window: WINDOW,
            back_from: 0,
            back: 0,
            veil: 1.,
            waves: Wave::usual(),
            old_waves: OldWaves::default(),
            speed: 1.,
            bounce: 0.,
            enter: 0,
            open: 0,
            stage: 0,
            float: 0,
            float_cover: 0,
            mini: 0,
            mini_hide: 0,
            bar_skin: Skin::default(),
            side_skin: Skin::default(),
            float_skin: Skin::default(),
            bar_hide: 0,
            bar_cover: 0,
            bar_phone: 0,
            stage_cover: 1.,
            star_mark: 0,
            line_many: 1.,
            line_tall: 1.,
            star_shape: 0,
            star_finish: 0,
            star_move: 0,
            star_ink: 0,
            star_own: 0x8fd4ff,
            star_mine: stars::MINE,
            star_size: 1.,
            star_glow: 1.,
            star_wide: 1.,
            star_tall: 1.,
            star_edge: 1.,
            star_strong: 1.,
            star_stick: 0,
            star_rim: 0,
        }
    }
}

fn cap(v: &mut usize, n: usize) {
    if *v >= n {
        *v = 0;
    }
}
fn lim(v: &mut f32, low: f32, high: f32, usual: f32) {
    *v = if v.is_finite() { v.clamp(low, high) } else { usual };
}

impl Style {
    /// Puts what came from a file or from someone else within what can be drawn.
    pub fn sane(mut self) -> Self {
        if (1..OWN).contains(&self.accent) {
            self.own = OLD_INKS[self.accent - 1];
            self.accent = OWN;
        }
        cap(&mut self.accent, OWN + 1);
        // It was a letter of the app; now there is only the usual one and those of the system.
        for font in [&mut self.body, &mut self.title, &mut self.verse] {
            if font.as_ref().is_some_and(|f| f.contains("OpenDyslexic")) {
                *font = None;
            }
        }
        (self.bar_skin, self.side_skin, self.float_skin) = (self.bar_skin.sane(), self.side_skin.sane(), self.float_skin.sane());
        self.bar_hide &= (1 << BAR_PARTS.len()) - 1;
        cap(&mut self.bar_cover, DISCS.len());
        cap(&mut self.bar_phone, PHONE_BARS.len());
        cap(&mut self.float_cover, DISCS.len());
        cap(&mut self.mini, MINIS.len());
        self.mini_hide &= (1 << MINI_PARTS.len()) - 1;
        std::mem::take(&mut self.old_waves).into(&mut self.waves);
        for (w, usual) in self.waves.iter_mut().zip(Wave::usual()) {
            *w = w.sane(usual);
        }
        lim(&mut self.stage_cover, 0.6, 1.1, 1.);
        cap(&mut self.covers, COVERS.len());
        cap(&mut self.cards, CARDS.len());
        cap(&mut self.density, DENSITIES.len());
        cap(&mut self.side, SIDES.len());
        cap(&mut self.bar, BARS.len());
        cap(&mut self.order, ORDERS.len());
        cap(&mut self.line, LINES.len());
        cap(&mut self.star_mark, stars::MARKS.len());
        cap(&mut self.star_shape, stars::SHAPES.len());
        cap(&mut self.star_finish, stars::FINISHES.len());
        cap(&mut self.star_move, stars::MOVES.len());
        cap(&mut self.star_ink, stars::INKS.len());
        cap(&mut self.star_stick, stars::STICKS.len());
        cap(&mut self.star_rim, stars::RIMS.len());
        lim(&mut self.line_many, 0.5, 1.8, 1.);
        lim(&mut self.line_tall, 0.5, 1.8, 1.);
        lim(&mut self.star_size, 0.7, 1.8, 1.);
        lim(&mut self.star_glow, 0., 2., 1.);
        lim(&mut self.star_wide, 0.4, 2.4, 1.);
        lim(&mut self.star_tall, 0.35, 1.15, 1.);
        lim(&mut self.star_edge, 0., 2., 1.);
        lim(&mut self.star_strong, 0.15, 1., 1.);
        self.star_own &= 0xffffff;
        self.star_mine &= 0xffffff;
        cap(&mut self.side_cut, SIDE_CUTS.len());
        cap(&mut self.bar_cut, BAR_CUTS.len());
        cap(&mut self.head, HEADS.len());
        cap(&mut self.faces, FACES.len());
        cap(&mut self.shelves, SHELVES.len());
        cap(&mut self.search, SEARCHES.len());
        cap(&mut self.buttons, BUTTONS.len());
        cap(&mut self.back, BACKS.len());
        cap(&mut self.enter, ENTERS.len());
        cap(&mut self.open, OPENS.len());
        cap(&mut self.stage, STAGES.len());
        cap(&mut self.float, FLOATS.len());
        cap(&mut self.panes, PANES.len());
        cap(&mut self.grow, GROWS.len());
        lim(&mut self.grow_at, 1100., 2600., 1500.);
        cap(&mut self.back_from, SOURCES.len());
        self.own &= 0xffffff;
        self.second = self.second.map(|c| c & 0xffffff);
        self.paint = self.paint.map(|c| c.map(|c| c & 0xffffff));
        lim(&mut self.card_size, 0.7, 1.7, 1.);
        lim(&mut self.heavier, -200., 300., 0.);
        lim(&mut self.spacing, -0.05, 0.2, 0.);
        lim(&mut self.zoom, 0.75, 1.5, 1.);
        lim(&mut self.side_width, 0.75, 1.6, 1.);
        lim(&mut self.seam, 4., 24., 8.);
        lim(&mut self.gap, 0., 40., 16.);
        lim(&mut self.window, 0., 1., WINDOW);
        lim(&mut self.veil, 0., 1.7, 1.);
        lim(&mut self.speed, 0.4, 3., 1.);
        lim(&mut self.bounce, -1., 1., 0.);
        self.sane_glass()
    }
    fn sane_glass(mut self) -> Self {
        cap(&mut self.panel, PANELS.len());
        cap(&mut self.edge, EDGES.len());
        cap(&mut self.edge_ink, EDGE_INKS.len());
        lim(&mut self.milk, 0., 1., 0.22);
        lim(&mut self.blur, 0., 64., 32.);
        lim(&mut self.bend, 0., 3., 1.);
        lim(&mut self.shine, 0., 2., 1.);
        lim(&mut self.vivid, 0., 3., 1.6);
        lim(&mut self.shadow, 0., 2., 1.);
        lim(&mut self.edge_width, 0.5, 8., 1.6);
        lim(&mut self.round, 0., 2., 1.);
        self
    }
    /// The same one with the glass of a part, if that part has its own.
    pub fn wearing(&self, skin: &Skin) -> Self {
        let mut s = self.clone();
        if skin.own {
            skin.put(&mut s);
        }
        s
    }
    /// As text to share. Only what differs from the usual look is written.
    pub fn code(&self) -> String {
        let (all, usual) = (serde_json::to_value(self), serde_json::to_value(Self::default()));
        let (Ok(serde_json::Value::Object(mut all)), Ok(usual)) = (all, usual) else { return String::new() };
        all.retain(|k, v| usual.get(k) != Some(v));
        format!("rustify:{}", serde_json::Value::Object(all))
    }
    pub fn from_code(code: &str) -> Option<Self> {
        let body = code.trim().strip_prefix("rustify:")?;
        serde_json::from_str::<Self>(body).ok().map(Self::sane)
    }
    /// One nobody chose. Each `seed` gives always the same.
    pub fn surprise(seed: u64) -> Self {
        let mut n = seed | 1;
        let mut roll = move |top: usize| {
            // xorshift
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            (n >> 11) as usize % top.max(1)
        };
        let mut part = |low: f32, high: f32| low + (high - low) * roll(1000) as f32 / 999.;
        let milk = part(0., 0.4).powi(2) * 2.5;
        let base = Self {
            milk,
            // Enough for what floats to be read over any page.
            blur: part(16., 40.),
            bend: part(0.6, 2.6),
            shine: part(0.6, 1.8),
            vivid: part(1.2, 2.2),
            edge_width: part(1., 3.),
            round: part(0., 1.8),
            card_size: part(0.85, 1.25),
            gap: part(0., 26.),
            veil: part(0.6, 1.2),
            speed: part(0.8, 1.5),
            bounce: part(-0.6, 0.9),
            ..Self::default()
        };
        let mut waves = Wave::usual();
        let kind = 1 + roll(SCENES.len() - 1);
        waves[place::BACK] = Wave::surprise(kind, &mut roll);
        for (n, one_in) in [(place::BAR, 3), (place::SIDE, 5), (place::STAGE, 3)] {
            if roll(one_in) == 0 {
                // Some go with the one behind and others don't.
                let kind = if roll(2) == 0 { kind } else { 1 + roll(SCENES.len() - 1) };
                waves[n] = Wave { power: 0.5, ..Wave::surprise(kind, &mut roll) };
            }
        }
        waves[place::FLOATS] = Wave::surprise(1 + roll(SCENES.len() - 1), &mut roll);
        let (_, own, own2) = PALETTES[roll(PALETTES.len())];
        Self {
            accent: if roll(3) == 0 { COVER } else { OWN },
            own,
            second: Some(own2),
            panel: roll(PANELS.len()),
            side_cut: roll(SIDE_CUTS.len()),
            bar_cut: roll(BAR_CUTS.len()),
            head: roll(HEADS.len()),
            shelves: roll(SHELVES.len()),
            edge: roll(EDGES.len()),
            edge_ink: roll(EDGE_INKS.len()),
            covers: roll(COVERS.len()),
            cards: roll(CARDS.len()),
            side: [0, 0, 1, 2, 3][roll(5)],
            bar: roll(BARS.len()),
            order: roll(ORDERS.len()),
            line: roll(LINES.len()),
            star_mark: roll(stars::MARKS.len()),
            star_shape: roll(stars::SHAPES.len()),
            star_finish: roll(stars::FINISHES.len()),
            star_move: roll(stars::MOVES.len()),
            star_ink: roll(2),
            star_stick: roll(stars::STICKS.len()),
            star_rim: roll(stars::RIMS.len()),
            boxed: roll(4) == 0,
            search: roll(SEARCHES.len()),
            back: roll(BACKS.len()),
            waves,
            enter: roll(3),
            open: roll(OPENS.len()),
            stage: roll(STAGES.len()),
            ..base
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_style_travels_as_text() {
        let mut own = Style { accent: OWN, side: 3, bar_hide: 5, ..Style::default() };
        own.bar_skin = Skin { panel: 3, blur: 4., ..Skin::of(&own) };
        for s in [Style::default(), own] {
            assert_eq!(s.clone().sane(), s);
            assert_eq!(Style::from_code(&s.code()), Some(s));
        }
        assert_eq!(Style::default().code(), "rustify:{}");
        assert_eq!(Style::from_code("hola"), None);
        // From another version, or made by hand.
        let odd = Style::from_code(r#"rustify:{"side":77,"round":900,"nuevo":1}"#).unwrap();
        assert_eq!((odd.side, odd.round), (0, 2.));
        // The numbered colors of before are still the same color.
        let old = Style::from_code(r#"rustify:{"accent":5,"title":"OpenDyslexic"}"#).unwrap();
        assert_eq!((old.accent, old.own, old.title), (OWN, 0x1ed760, None));
        // When there was only one kind of wave, and where it went was chosen.
        let old = Style::from_code(r#"rustify:{"scene":3,"scene_place":2,"scene_power":0.9,"float_ink":4}"#).unwrap();
        assert_eq!((old.waves[place::BAR].kind, old.waves[place::BAR].power, old.waves[place::BACK].kind), (3, 0.9, 0));
        assert_eq!((old.waves[place::FLOATS].kind, old.waves[place::FLOATS].ink), (3, 4));
        assert_eq!(old, Style::from_code(&old.code()).unwrap());
    }
    #[test]
    fn a_wave_that_was_upside_down_is_turned() {
        let old = Style::from_code(r#"rustify:{"waves":[{"kind":2,"flip":true,"middle":0.2},{"kind":1,"turn":9},{},{},{},{}]}"#).unwrap();
        assert_eq!((old.waves[0].turn, old.waves[0].flip), (2, false));
        assert!((old.waves[0].middle - 0.8).abs() < 1e-6);
        assert_eq!(old.waves[1].turn, 0);
        assert_eq!(old, Style::from_code(&old.code()).unwrap());
    }
    #[test]
    fn every_wave_is_in_a_family() {
        let mut all: Vec<usize> = FAMILIES.iter().flat_map(|f| f.1).copied().collect();
        all.sort();
        assert_eq!(all, (1..SCENES.len()).collect::<Vec<_>>());
        // And none leaves a hole in its rows.
        for (name, own) in FAMILIES {
            assert_eq!((own.len() + 1) % 3, 0, "{name}");
        }
    }
    #[test]
    fn surprises_can_be_drawn() {
        for seed in 0..300 {
            let s = Style::surprise(seed * 7919 + 3);
            assert_eq!(s.clone().sane(), s);
        }
        assert_ne!(Style::surprise(5), Style::surprise(9));
    }
}
