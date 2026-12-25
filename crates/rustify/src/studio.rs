//! The panel where the appearance is changed, with the app itself as the preview. It opens on a
//! small drawing of the window and a list of its parts; each part has its own choices.
use super::*;
use crate::style::{self, place, Skin, Style, Wave, COVER, OWN, PALETTES};

#[derive(Default)]
pub struct Studio {
    /// The part being changed, from 1; 0 is the list of them.
    pub zone: usize,
    /// The place whose waves are being changed, and the family of waves that's open.
    pub place: usize,
    pub family: usize,
    /// The place whose wave is showing how it leaves, and since when.
    pub show: Option<(usize, f64)>,
    fonts: Vec<String>,
    name: String,
    code: String,
    hex: [String; 3],
    /// The element whose color is being changed.
    painting: usize,
    /// What there was before each change, to go back.
    past: Vec<Style>,
    /// When the last change was: those that follow at once are the same one.
    changed_at: f64,
    save_at: f64,
}
/// Name, what is in it, and which choices of the style it has.
const ZONES: [(Icon, &str, &str, &[&str]); 12] = [
    (Icon::Star, "Mis estilos", "Guarda y comparte", &[]),
    (Icon::Palette, "Colores", "Paletas y los tuyos", &["accent", "own", "second", "paint"]),
    (Icon::Photo, "Fondo", "Lo que hay detrás", &["back_from", "back", "veil"]),
    (
        Icon::Volume, "Ondas", "Siguen la música",
        &["waves"],
    ),
    (Icon::Drop, "Cristal", "El de toda la app", &["panel", "milk", "blur", "bend", "shine", "vivid", "shadow", "edge", "edge_width", "edge_ink"]),
    (Icon::Play, "Reproductor", "La barra y su estrella", &["bar_top", "bar", "order", "line", "line_many", "line_tall", "bar_cut", "bar_hide", "bar_cover", "bar_phone", "bar_skin", "star_mark", "star_shape", "star_finish", "star_move", "star_ink", "star_own", "star_mine", "star_size", "star_glow", "star_wide", "star_tall", "star_edge", "star_strong", "star_stick", "star_rim"]),
    (Icon::Home, "Menú y cabecera", "Barra y buscador", &["side", "side_width", "side_cut", "head", "search", "buttons", "faces", "side_skin"]),
    (
        Icon::Window, "Mini y ventanas", "La app y lo que flota",
        &["window", "when_big", "grow_at", "float", "mini", "mini_hide", "float_cover", "float_skin", "panes", "drawer_left"],
    ),
    (Icon::Expand, "Vista grande", "La canción a lo grande", &["stage", "open", "stage_cover"]),
    (Icon::Grid, "Portadas y listas", "Formas y huecos", &["round", "covers", "cards", "card_size", "density", "gap", "seam", "shelves", "boxed"]),
    (Icon::Pencil, "Letra", "Tipos y tamaño", &["body", "title", "verse", "heavier", "spacing", "caps", "zoom"]),
    (Icon::Flash, "Movimiento", "Velocidad y saltos", &["speed", "bounce", "enter"]),
];
pub fn zone_name(n: usize) -> &'static str {
    ZONES[n - 1].1
}
/// Puts the choices of a part back as they come.
fn plain(s: &Style, zone: usize) -> Style {
    let (all, usual) = (serde_json::to_value(s), serde_json::to_value(Style::default()));
    let (Ok(serde_json::Value::Object(mut all)), Ok(serde_json::Value::Object(mut usual))) = (all, usual) else { return s.clone() };
    for name in ZONES[zone - 1].3 {
        if let Some(v) = usual.remove(*name) {
            all.insert((*name).to_owned(), v);
        }
    }
    serde_json::from_value(serde_json::Value::Object(all)).unwrap_or_else(|_| s.clone())
}

/// A small drawing of how a style places things.
/// Returns where the side, the player, the top and the covers are.
fn sketch(ui: &mut Ui, a: Rect, s: &Style, cover: Option<Color>) -> [Rect; 4] {
    if look::phone() {
        return phone_sketch(ui, a, s, cover);
    }
    let ink = if s.accent == OWN { look::readable(s.own) } else { cover.unwrap_or(ACCENT) };
    let other = s.second.map_or(ink.lerp(Color::hex(0x6070ff), 0.5), Color::hex);
    let k = a.width() / 1340.;
    let f = frame::frame(1340., a.height() / k, 20., s, Default::default());
    let to = |r: Rect| rect(a.left() + r.left() * k, a.top() + r.top() * k, r.width() * k, r.height() * k);
    let mut p = ui.painter();
    let m = p.add_mask(a, 12., false, Default::default());
    p.with_mask(m, |p| {
        match s.back {
            3 => p.fill(a, 0., ink.lerp(Color::BLACK, 0.8)),
            4 => p.fill(a, 0., Color::BLACK),
            _ => p.gradient(a, 0., ink.lerp(Color::BLACK, 0.45), other.lerp(Color::BLACK, 0.72), vec2(0.7, 1.)),
        }
        let wave = |p: &mut rust_glass::Painter, r: Rect, n: usize| {
            let w = &s.waves[n];
            if w.kind > 0 {
                let (from, to) = look::wave_colors(w.ink).unwrap_or((ink, other));
                p.scene(r, &rust_glass::Scene { from: from.fade(w.power), to, ..sample(w, 7.) });
            }
        };
        wave(p, a, place::BACK);
        // The window in small, with the same arithmetic as the real one.
        let part = |p: &mut rust_glass::Painter, r: Rect, corner: f32, skin: &Skin| {
            let g = if skin.own { *skin } else { Skin::of(s) };
            let r = to(r);
            let c = corner * k * g.round;
            p.fill(r, c, match g.panel {
                1 => Color::black(0.5),
                2 => Color::white(0.32),
                3 => Color::white(0.1),
                _ => Color::white(0.2),
            });
            if g.edge > 0 {
                p.stroke(r, c, 1., if g.edge_ink == 0 { Color::white(0.6) } else { ink });
            }
        };
        if s.side != 4 {
            for r in frame::cut_side(f.side, s, 262.) {
                part(p, r, 34., &s.side_skin);
                wave(p, to(r), place::SIDE);
            }
        }
        let bar = f.bar;
        let (l, m) = if s.order == 0 { (0.3, 0.38) } else { (0.24, 0.4) };
        for r in frame::cut_bar(bar, s, bar.left() + bar.width() * l, bar.left() + bar.width() * (l + m)) {
            part(p, r, 40., &s.bar_skin);
            wave(p, to(r), place::BAR);
        }
        if s.head == 1 {
            part(p, f.tools.expand2(vec2(8., 0.)), 26., &Skin::default());
        }
        if let Some(c) = f.case {
            part(p, c, 30., &Skin::default());
        }
        let b = to(f.body);
        let n = 4;
        let side = (b.width() - 5. * (n - 1) as f32) / n as f32;
        for y in 0..2 {
            for x in 0..n {
                let c = rect(b.left() + (side + 5.) * x as f32, b.top() + (side + 6.) * y as f32, side, side);
                if c.bottom() < to(f.bar).top() || s.bar_top {
                    let corner = match s.covers {
                        1 => Corner::Radius(0.),
                        2 => Corner::Radius(side * 0.3),
                        3 => Corner::Capsule,
                        _ => Corner::Radius(side * 0.17),
                    };
                    p.gradient(c, corner, ink.lerp(other, x as f32 / 3.), other.lerp(ink, y as f32), vec2(1., 1.));
                }
            }
        }
        let bar = to(f.bar);
        let x = if s.order == 0 { bar.center().x } else { bar.left() + bar.width() * 0.12 };
        p.fill(Rect::from_center_size(vec2(x, bar.center().y), vec2(5., 5.)), Corner::Capsule, WHITE);
    });
    // The page goes on under the player, but there it's the player that's pressed.
    let (body, bar) = (to(f.body), to(f.bar));
    let (up, down) = if s.bar_top { (body.top().max(bar.bottom() + 5.), body.bottom()) } else { (body.top(), body.bottom().min(bar.top() - 5.)) };
    [to(f.side), bar, to(f.tools), rect(body.left(), up, body.width(), (down - up).max(0.))]
}
/// The same on a phone: a phone, with its covers, its player and its places.
fn phone_sketch(ui: &mut Ui, a: Rect, s: &Style, cover: Option<Color>) -> [Rect; 4] {
    let ink = if s.accent == OWN { look::readable(s.own) } else { cover.unwrap_or(ACCENT) };
    let other = s.second.map_or(ink.lerp(Color::hex(0x6070ff), 0.5), Color::hex);
    let h = a.height() - 14.;
    let w = (h * 0.52).min(a.width() - 14.);
    let phone = Rect::from_center_size(a.center(), vec2(w, h));
    let tools = rect(phone.left() + 7., phone.top() + 7., w - 14., h * 0.07);
    let nav = rect(tools.left(), phone.bottom() - h * 0.1 - 6., w - 14., h * 0.1);
    let tall = h * [0.13, 0.1, 0.2][s.bar_phone.min(2)];
    let bar = rect(tools.left(), nav.top() - 4. - tall, w - 14., tall);
    let body = rect(tools.left(), tools.bottom() + 5., w - 14., bar.top() - tools.bottom() - 10.);
    let mut p = ui.painter();
    p.fill(a, 12., other.lerp(Color::BLACK, 0.82));
    match s.back {
        3 => p.fill(phone, 18., ink.lerp(Color::BLACK, 0.8)),
        4 => p.fill(phone, 18., Color::BLACK),
        _ => p.gradient(phone, 18., ink.lerp(Color::BLACK, 0.45), other.lerp(Color::BLACK, 0.72), vec2(0.7, 1.)),
    }
    let side = (body.width() - 5.) / 2.;
    let corner = match s.covers {
        1 => Corner::Radius(0.),
        3 => Corner::Capsule,
        _ => Corner::Radius(side * 0.27),
    };
    for y in 0..3 {
        for x in 0..2 {
            let c = rect(body.left() + (side + 5.) * x as f32, body.top() + (side + 5.) * y as f32, side, side);
            if c.bottom() <= body.bottom() {
                p.gradient(c, corner, ink.lerp(other, x as f32), other.lerp(ink, y as f32 / 2.), vec2(1., 1.));
            }
        }
    }
    p.fill(bar, if s.bar_phone == 1 { bar.height() * 0.5 } else { 11. }, Color::white(0.24));
    p.fill(rect(bar.left() + 4., bar.top() + 4., tall.min(h * 0.13) - 8., tall.min(h * 0.13) - 8.), if s.bar_phone == 1 { Corner::Capsule } else { Corner::Radius(7.) }, ink);
    p.fill(nav, Corner::Capsule, Color::white(0.16));
    for n in 0..5 {
        let x = nav.left() + nav.width() * (n as f32 + 0.5) / 5.;
        p.fill(Rect::from_center_size(vec2(x, nav.center().y), vec2(4., 4.)), Corner::Capsule, if n == 0 { ink } else { Color::white(0.6) });
    }
    p.stroke(phone, 18., 1., Color::white(0.22));
    [nav, bar, tools, body]
}
/// A wave with a sound that's always the same, for its picture in small.
fn sample(w: &Wave, time: f32) -> rust_glass::Scene {
    rust_glass::Scene {
        bands: [0.8, 0.7, 0.8, 0.6, 0.65, 0.55, 0.6, 0.5, 0.55, 0.45, 0.5, 0.45].map(|b: f32| (b * w.react.max(0.4)).min(1.)),
        beat: 0.4,
        time,
        life: 1.,
        ..look::wave_scene(w, 0, 1.)
    }
}

impl Desk {
    /// Changes the whole appearance and remembers the one there was.
    pub fn put_style(&mut self, ctx: &mut Context, s: Style) {
        let old = std::mem::replace(&mut self.extra.style, s);
        self.v.studio.changed_at = 0.;
        self.style_changed(old, ctx.time);
        ctx.request_repaint();
    }
    fn style_changed(&mut self, old: Style, now: f64) {
        let v = &mut self.v.studio;
        // A slider that runs is one change, not hundreds.
        if now - v.changed_at > 0.9 && old != self.extra.style {
            v.past.push(old);
            if v.past.len() > 60 {
                v.past.remove(0);
            }
        }
        v.changed_at = now;
        self.touch_style(now);
    }
    /// Writes it down once the changes stop.
    pub fn touch_style(&mut self, now: f64) {
        self.v.studio.save_at = now + 0.8;
    }
    fn undo_style(&mut self, ctx: &mut Context) {
        if let Some(s) = self.v.studio.past.pop() {
            self.extra.style = s;
            self.v.studio.changed_at = 0.;
            self.touch_style(ctx.time);
            ctx.request_repaint();
        }
    }
    pub fn studio_tick(&mut self, ctx: &mut Context) {
        let at = self.v.studio.save_at;
        if at > 0. {
            if ctx.time >= at {
                self.v.studio.save_at = 0.;
                self.save();
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64((at - ctx.time).max(0.01)));
            }
        }
    }

    pub fn studio(&mut self, ui: &mut Ui) {
        let was = self.extra.style.clone();
        let zone = self.v.studio.zone.min(ZONES.len());
        if zone > 0 {
            let a = row(ui, 40.);
            if icon(ui, "zone-back", sub(a, 0., 2., 36., 36.), Icon::ChevronLeft, "Todas las partes", false) {
                self.v.studio.zone = 0;
            }
            let (i, name, ..) = ZONES[zone - 1];
            ui.painter().icon(vec2(a.left() + 54., a.center().y), 18., i, accent_color());
            text(ui, sub(a, 72., 0., a.width() - 160., 40.), name, 17., Weight::Bold, text_color());
            if zone > 1 {
                let usual = plain(&self.extra.style, zone);
                ui.add_enabled(usual != self.extra.style, |ui| {
                    if icon(ui, "zone-plain", sub(a, a.width() - 76., 2., 36., 36.), Icon::Trash, "Dejar esta parte como venía", false) {
                        self.put_style(ui.ctx, usual);
                    }
                });
            }
            ui.add_enabled(!self.v.studio.past.is_empty(), |ui| {
                if icon(ui, "zone-undo", sub(a, a.width() - 38., 2., 36., 36.), Icon::Backward, "Deshacer", false) {
                    self.undo_style(ui.ctx);
                }
            });
        }
        let t = ui.ctx.animate(ui.make_id("zone-at"), zone as f32, Tuning::SMOOTH);
        // What's opened comes in from the side it is on.
        let off = if zone > 0 { (zone as f32 - t).clamp(0., 1.) } else { -t.clamp(0., 1.) };
        let base = (ui.opacity, ui.cursor.x);
        ui.opacity *= 1. - off.abs() * 0.9;
        ui.cursor.x += off * 26.;
        let find = zone == 0 && {
            let a = row(ui, 40.);
            self.sift(ui, a)
        };
        let id = ["st0", "st1", "st2", "st3", "st4", "st5", "st6", "st7", "st8", "st9", "st10", "st11", "st12"][zone];
        sift::follow(ui, id);
        ScrollArea::new().id(id).height(ui.available_height()).fade(14., 34.).show(ui, |ui| {
            ui.spacing = 7.;
            match zone {
                0 if find => self.sifted(ui),
                0 => self.studio_home(ui),
                1 => self.studio_styles(ui),
                2 => self.studio_color(ui),
                3 => self.studio_back(ui),
                4 => self.studio_waves(ui),
                5 => self.studio_glass(ui),
                6 => self.studio_bar(ui),
                7 => self.studio_side(ui),
                8 => self.studio_floats(ui),
                9 => self.studio_stage(ui),
                10 => self.studio_shapes(ui),
                11 => self.studio_letters(ui),
                _ => self.studio_motion(ui),
            }
            ui.space(10.);
        });
        (ui.opacity, ui.cursor.x) = base;
        if was != self.extra.style {
            self.style_changed(was, ui.ctx.time);
            ui.ctx.request_repaint();
        }
    }
    fn cover_ink(&self) -> Option<Color> {
        self.audio.now_playing.as_ref().and_then(|t| self.art.color(&t.art)).map(look::light)
    }

    fn studio_home(&mut self, ui: &mut Ui) {
        let a = row(ui, ui.available_width() * if self.v.phone { 0.68 } else { 0.56 });
        let cover = self.cover_ink();
        let s = self.extra.style.clone();
        let [side, bar, tools, body] = sketch(ui, a, &s, cover);
        ui.painter().stroke(a, 12., 1., Color::white(0.16));
        // Each part of the drawing opens its choices.
        let mut open = None;
        for (n, r) in [(3, a), (10, body), (7, tools), (7, side), (6, bar)] {
            let r = r.intersect(a);
            if r.width() < 6. || r.height() < 4. {
                continue;
            }
            let (q, h) = hit(ui, ("sketch", n, r.width() as u32), r, ZONES[n - 1].1);
            if h > 0.01 && n != 3 {
                // Inside the drawing even for the parts at its edge.
                let around = r.expand(2.).intersect(a.shrink(1.));
                ui.painter().fill(around, 7., WHITE.fade(0.1 * h));
                ui.painter().stroke(around, 7., 1.6, WHITE.fade(0.8 * h));
            }
            if q.hovered {
                tooltip(ui.ctx, q.id, r, ZONES[n - 1].1);
            }
            if q.clicked() {
                open = Some(n);
            }
        }
        let a = row(ui, 38.);
        let third = (a.width() - 16.) / 3.;
        if pill(ui, "home-save", sub(a, 0., 0., third, 36.), "Guardar", Some(Icon::Star), true) {
            self.keep_style(ui.ctx);
        }
        ui.add_enabled(!self.v.studio.past.is_empty(), |ui| {
            if pill(ui, "home-undo", sub(a, third + 8., 0., third, 36.), "Deshacer", Some(Icon::Backward), false) {
                self.undo_style(ui.ctx);
            }
        });
        ui.add_enabled(self.extra.style != Style::default(), |ui| {
            if pill(ui, "home-plain", sub(a, 2. * (third + 8.), 0., third, 36.), "De fábrica", Some(Icon::Home), false) {
                self.put_style(ui.ctx, Style::default());
            }
        });
        if let Some(n) = self.zone_tiles(ui, 2).or(open) {
            self.v.studio.zone = n;
        }
    }
    /// The parts of the app, to change each. The one pressed.
    pub fn zone_tiles(&mut self, ui: &mut Ui, columns: usize) -> Option<usize> {
        let mut open = None;
        let w = (ui.available_width() - 8. * (columns - 1) as f32) / columns as f32;
        // A phone has no side menu, and nothing floats there.
        let shown: Vec<usize> = (0..ZONES.len()).filter(|n| !self.v.phone || *n != 7).collect();
        for line in shown.chunks(columns) {
            let a = row(ui, 58.);
            // One left alone takes the whole line: the grid stays complete.
            let alone = line.len() == 1;
            let w = if alone { a.width() } else { w };
            for (c, &n) in line.iter().enumerate() {
                let (i, name, about, _) = &ZONES[n];
                let b = sub(a, (w + 8.) * c as f32, 0., w, 58.);
                let (q, h) = hit(ui, ("zone", n), b, name);
                let b = b.shrink(press(ui, &q) * 1.5);
                surface(ui, b, 18., h * 0.8);
                ui.painter().icon(vec2(b.left() + 24., b.center().y), 19., *i, accent_color());
                text(ui, sub(b, 44., 9., w - 50., 21.), name, 14., Weight::Semibold, text_color());
                text(ui, sub(b, 44., 30., w - 50., 17.), about, 11.5, Weight::Regular, MUTED);
                if q.clicked() {
                    open = Some(n + 1);
                }
            }
        }
        open
    }

    /// The first «Personalizado n» that isn't taken.
    fn next_name(&self) -> String {
        (1..).map(|n| tf("Personalizado {n}", &[("n", &n.to_string())])).find(|n| self.extra.styles.iter().all(|s| s.0 != *n)).unwrap_or_default()
    }
    fn keep_style(&mut self, ctx: &mut Context) {
        let typed = self.v.studio.name.trim().to_owned();
        let name = if typed.is_empty() { self.next_name() } else { typed };
        let new = (name.clone(), self.extra.style.clone());
        match self.extra.styles.iter_mut().find(|(n, _)| *n == name) {
            Some(old) => *old = new,
            None => self.extra.styles.insert(0, new),
        }
        self.v.studio.name.clear();
        self.save();
        ctx.toast(Some(Icon::Check), tf("«{name}» guardado", &[("name", &name)]));
    }
    fn studio_styles(&mut self, ui: &mut Ui) {
        let a = row(ui, 38.);
        let wide = a.width() - 104.;
        let hint = self.next_name();
        ui.in_rect("style-name", sub(a, 0., 0., wide, 36.), |ui| {
            let r = ui.add(TextEdit::new(&mut self.v.studio.name).hint(&hint).width(wide));
            self.v.editing |= r.focused;
        });
        if pill(ui, "style-save", sub(a, wide + 8., 0., 96., 36.), "Guardar", None, true) {
            self.keep_style(ui.ctx);
        }
        if self.extra.styles.is_empty() {
            para(ui, "Deja la app a tu gusto y guárdala aquí con el nombre que quieras.");
        }
        self.style_cards(ui, 2);
        heading(ui, "Probar y compartir");
        let a = row(ui, 38.);
        if pill(ui, "surprise", a, "Inventar uno al azar", Some(Icon::Sparkles), false) {
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |t| t.as_nanos() as u64);
            self.put_style(ui.ctx, Style::surprise(seed));
        }
        let a = row(ui, 38.);
        if pill(ui, "style-copy", a, "Copiar el de ahora como texto", Some(Icon::Copy), false) {
            let code = self.extra.style.code();
            ui.ctx.copy_text(code);
            ui.ctx.toast(Some(Icon::Check), "Copiado");
        }
        let a = row(ui, 38.);
        ui.in_rect("style-code", a, |ui| {
            let r = ui.add(TextEdit::new(&mut self.v.studio.code).hint("Pega aquí el texto de otro estilo").width(a.width()));
            self.v.editing |= r.focused;
        });
        if !self.v.studio.code.trim().is_empty() {
            if let Some(s) = Style::from_code(&self.v.studio.code) {
                self.v.studio.code.clear();
                self.put_style(ui.ctx, s);
                ui.ctx.toast(Some(Icon::Check), "Estilo puesto");
            } else {
                para(ui, "Ese texto no es un estilo. Empieza por «rustify:».");
            }
        }
    }
    /// The listener's own styles, drawn small.
    pub fn style_cards(&mut self, ui: &mut Ui, columns: usize) {
        let cover = self.cover_ink();
        let w = (ui.available_width() - 10. * (columns - 1) as f32) / columns as f32;
        let tall = w * 0.6;
        let (mut chosen, mut drop, mut renew) = (None, None, None);
        let all = std::mem::take(&mut self.extra.styles);
        for (r, line) in all.chunks(columns).enumerate() {
            let a = row(ui, tall + 34.);
            if !a.intersects(&ui.clip) {
                continue;
            }
            for (c, (name, s)) in line.iter().enumerate() {
                let n = r * columns + c;
                let b = sub(a, (w + 10.) * c as f32, 0., w, tall + 32.);
                let (hitr, h) = hit(ui, ("style", n), b, name);
                let pic = sub(b, 0., 0., w, tall).shrink(press(ui, &hitr) * 1.5);
                sketch(ui, pic, s, cover);
                let on = *s == self.extra.style;
                ui.painter().stroke(pic, 12., if on { 2.5 } else { 1. }, if on { accent_color() } else { Color::white(0.14 + 0.3 * h) });
                text(ui, sub(b, 2., tall + 4., w - 58., 26.), name, 13.5, Weight::Semibold, WHITE);
                if icon(ui, ("style-new", n), sub(b, w - 54., tall + 4., 26., 26.), Icon::Pencil, "Guardar en él lo de ahora", false) {
                    renew = Some(n);
                } else if icon(ui, ("style-drop", n), sub(b, w - 26., tall + 4., 26., 26.), Icon::Trash, "Borrar este estilo", false) {
                    drop = Some(n);
                } else if hitr.clicked() {
                    chosen = Some(s.clone());
                }
            }
        }
        self.extra.styles = all;
        if let Some(n) = renew {
            self.extra.styles[n].1 = self.extra.style.clone();
            self.save();
            ui.ctx.toast(Some(Icon::Check), tf("«{name}» actualizado", &[("name", &self.extra.styles[n].0)]));
        } else if let Some(n) = drop {
            self.extra.styles.remove(n);
            self.save();
        } else if let Some(s) = chosen {
            self.put_style(ui.ctx, s);
        }
    }

    fn studio_color(&mut self, ui: &mut Ui) {
        let mut own = (self.extra.style.accent == OWN) as usize;
        pick(ui, "El color de la app", &mut own, &["El de cada portada", "El que yo elija"]);
        let s = &mut self.extra.style;
        s.accent = if own == 1 { OWN } else { COVER };
        if own == 0 {
            para(ui, "Sale de la portada que suena. Con una portada en blanco y negro, la app se queda en blanco.");
        }
        heading(ui, "Paletas");
        let n = 5;
        let w = ui.available_width() / n as f32;
        let rows = PALETTES.len().div_ceil(n);
        let a = row(ui, rows as f32 * 74.);
        for (i, (name, one, two)) in PALETTES.into_iter().enumerate() {
            let b = sub(a, w * (i % n) as f32, 74. * (i / n) as f32, w, 74.);
            let (r, h) = hit(ui, ("palette", i), b, name);
            let on = s.accent == OWN && s.own == one && s.second == Some(two);
            let lit = ui.ctx.animate_bool(r.id.with("on"), on, Tuning::BOUNCY);
            let size = 42. + 3. * h - 3. * press(ui, &r);
            let dot = Rect::from_center_size(vec2(b.center().x, b.top() + 27.), vec2(size, size));
            let mut p = ui.painter();
            p.shadow(dot, Corner::Capsule, 10. + 6. * h, Color::hex(one).fade(0.22 + 0.2 * h));
            p.gradient(dot, Corner::Capsule, Color::hex(one), Color::hex(two), vec2(0.8, 1.));
            p.stroke_gradient(dot, Corner::Capsule, 1.2, Color::white(0.7), Color::white(0.1));
            p.stroke(dot.expand(4. * lit), Corner::Capsule, 2.2, WHITE.fade(lit.clamp(0., 1.)));
            center(ui, sub(b, 0., 52., w, 17.), name, 11.5, Weight::Medium, if on { WHITE } else { MUTED });
            if r.clicked() {
                (s.accent, s.own, s.second) = (OWN, one, Some(two));
            }
        }
        heading(ui, "A tu medida");
        if s.accent == OWN {
            text_row(ui, "Color principal");
            s.own = spectrum(ui, "own", s.own);
            s.own = self.v.studio.hex_field(ui, 0, s.own, &mut self.v.editing);
        }
        let mut other = s.second.is_some() as usize;
        pick(ui, "Segundo color, para degradados y ondas", &mut other, &["Que combine solo", "Elegirlo"]);
        s.second = match (other, s.second) {
            (0, _) => None,
            (_, old) => {
                let c = spectrum(ui, "second", old.unwrap_or(0xffb3d9));
                Some(self.v.studio.hex_field(ui, 1, c, &mut self.v.editing))
            }
        };
        self.studio_paint(ui);
    }
    /// Each kind of thing with a color of its own.
    fn studio_paint(&mut self, ui: &mut Ui) {
        heading(ui, "Color por color");
        let s = &mut self.extra.style;
        let on = &mut self.v.studio.painting;
        let w = (ui.available_width() - 8.) * 0.5;
        for (r, line) in css::PAINTS.chunks(2).enumerate() {
            let a = row(ui, 38.);
            for (c, (name, usual)) in line.iter().enumerate() {
                let n = r * 2 + c;
                let b = sub(a, (w + 8.) * c as f32, 0., w, 36.);
                let (q, h) = hit(ui, ("paint", n), b, name);
                let lit = ui.ctx.animate_bool(q.id.with("on"), *on == n, Tuning::SNAP);
                surface(ui, b, 13., h * 0.6 + lit);
                let dot = Rect::from_center_size(vec2(b.left() + 19., b.center().y), vec2(18., 18.));
                let mut p = ui.painter();
                p.fill(dot, Corner::Capsule, Color::hex(s.paint[n].unwrap_or(*usual)));
                // A full ring says that it isn't the usual one.
                p.stroke(dot.expand(if s.paint[n].is_some() { 3. } else { 0. }), Corner::Capsule, 1.4, WHITE.fade(if s.paint[n].is_some() { 0.9 } else { 0.35 }));
                text(ui, sub(b, 36., 0., w - 42., 36.), name, 13., Weight::Medium, text_color());
                if q.clicked() {
                    *on = n;
                }
            }
        }
        let n = (*on).min(css::PAINTS.len() - 1);
        let (name, usual) = css::PAINTS[n];
        let color = s.paint[n].unwrap_or(usual);
        let (h, t, mut v) = Color::hex(color).to_hsv();
        text_row(ui, name);
        let full = Color::from_hsv(h, t, 1.).to_hex();
        let picked = spectrum(ui, "paint-at", full);
        let old = v;
        slide(ui, "Claridad", &mut v, 0.0..=1., percent);
        let mut new = color;
        if picked != full || (v - old).abs() > 0.002 {
            let (h, t, _) = Color::hex(picked).to_hsv();
            // On black there's no hue to be seen: it lights up on its own.
            new = Color::from_hsv(h, t, if picked != full { v.max(0.25) } else { v }).to_hex();
        }
        new = self.v.studio.hex_field(ui, 2, new, &mut self.v.editing);
        if new != color {
            s.paint[n] = Some(new & 0xffffff);
        }
        let a = row(ui, 38.);
        let half = (a.width() - 8.) * 0.5;
        ui.add_enabled(s.paint[n].is_some(), |ui| {
            if pill(ui, "paint-usual", sub(a, 0., 0., half, 36.), "Este, como venía", Some(Icon::Backward), false) {
                s.paint[n] = None;
            }
        });
        ui.add_enabled(s.paint.iter().any(Option::is_some), |ui| {
            if pill(ui, "paint-all", sub(a, half + 8., 0., half, 36.), "Todos, como venían", Some(Icon::Trash), false) {
                s.paint = Default::default();
            }
        });
    }
    fn studio_back(&mut self, ui: &mut Ui) {
        let s = &mut self.extra.style;
        combo(ui, "Fondo", &mut s.back, &style::BACKS);
        pick(ui, "Sus colores salen de", &mut s.back_from, &style::SOURCES);
        if s.back_from == 2 {
            para(ui, "Los de «Colores», también sin música.");
        }
        if s.back < 3 || s.back == style::FILM_BACK {
            slide(ui, "Oscuridad", &mut s.veil, 0.0..=1.7, percent);
        }
        if self.saving() && self.extra.style.back == style::FILM_BACK {
            para(ui, "El video descansa mientras el celular ahorra batería.");
        }
        self.waves_link(ui, place::BACK);
    }
    /// Goes to the waves of a part of the app.
    fn waves_link(&mut self, ui: &mut Ui, n: usize) {
        heading(ui, "Ondas");
        let a = row(ui, 38.);
        let kind = self.extra.style.waves[n].kind;
        let label = if kind > 0 { tf("Sus ondas: {name}", &[("name", tr(style::SCENES[kind]))]) } else { tr("Ponerle ondas").to_owned() };
        if pill(ui, ("to-waves", n), a, &label, Some(Icon::Volume), kind > 0) {
            let v = &mut self.v.studio;
            (v.zone, v.place) = (4, n);
            v.family = family_of(kind);
        }
    }
    fn studio_waves(&mut self, ui: &mut Ui) {
        if self.extra.reduce {
            para(ui, "Ahora están quietas: «Reducir movimiento» está activado en Movimiento.");
        } else if self.resting() {
            para(ui, "Queda poca batería: las ondas se ven quietas, menos aquí. Vuelven a moverse al cargar.");
        } else if self.saving() {
            para(ui, "El celular ahorra batería: las ondas se mueven más despacio.");
        }
        let v = &mut self.v.studio;
        let s = &mut self.extra.style;
        let pulse = look::pulse();
        // Between one time the music is heard and the next these go on by themselves: they are
        // small, and that way they move as smoothly as the screen does.
        let ahead = if self.audio.is_playing() && !self.extra.reduce { (ui.ctx.time - self.v.felt_at).clamp(0., 0.07) as f32 * self.v.ear.drive } else { 0. };
        if ahead > 0. && !phone::calm() {
            ui.ctx.request_repaint();
        }
        let time = 5. + pulse.time + ahead;
        // Where: each place with the wave it has now.
        let old = v.place;
        // The chosen one leaves in its picture too, while it's being shown.
        let life = pulse.show.map_or(1., |n| 1. - pulse.gone[n]);
        let tile = |ui: &mut Ui, key: (&str, usize), b: Rect, w: Option<&Wave>, name: &str, on: bool, none: Icon| {
            let (r, h) = hit(ui, key, b, name);
            let pic = rect(b.left(), b.top(), b.width(), b.height() - 19.).shrink(press(ui, &r) * 1.5);
            ui.painter().fill(pic, 11., Color::hex(0x0b0916));
            match w {
                Some(w) => {
                    let ahead = ahead * w.speed;
                    let mut p = ui.painter();
                    let m = p.add_mask(pic, 11., false, Default::default());
                    let life = if on { life } else { 1. };
                    p.with_mask(m, |p| p.scene(pic, &rust_glass::Scene { life, ..sample(w, if on && pulse.show.is_some() { 5. + pulse.times[pulse.show.unwrap_or(0)] + ahead } else { time }) }));
                }
                None => ui.painter().icon(pic.center(), 18., none, MUTED),
            }
            ui.painter().stroke(pic, 11., if on { 2.5 } else { 1. }, if on { accent_color() } else { Color::white(0.14 + 0.3 * h) });
            center(ui, sub(b, 0., b.height() - 18., b.width(), 17.), name, 11.5, Weight::Medium, if on { WHITE } else { MUTED });
            r.clicked()
        };
        // A phone has no floating windows: the other five fill both rows.
        let phone = self.v.phone;
        if phone && v.place == place::FLOATS {
            v.place = place::BACK;
        }
        let w = (ui.available_width() - 16.) / 3.;
        for r in 0..2 {
            let a = row(ui, 77.);
            let cols = if phone && r == 1 { 2 } else { 3 };
            let w = (a.width() + 8.) / cols as f32 - 8.;
            for c in 0..cols {
                let n = r * 3 + c;
                let one = s.waves[n];
                if tile(ui, ("place", n), sub(a, (w + 8.) * c as f32, 0., w, 77.), (one.kind > 0).then_some(&one), style::PLACES[n], v.place == n, Icon::Plus) {
                    v.place = n;
                }
            }
        }
        if v.place != old {
            v.family = family_of(s.waves[v.place].kind);
        }
        let n = v.place;
        match n {
            place::PANES => para(ui, "Detrás de la cola, la letra y estos paneles."),
            place::STAGE => para(ui, "Se ven al abrir la vista grande de la canción."),
            place::FLOATS => para(ui, "En el mini reproductor, la letra y la cola cuando flotan."),
            _ => (),
        }
        heading(ui, "Elige la onda");
        let names: Vec<&str> = style::FAMILIES.iter().map(|f| f.0).collect();
        let a = row(ui, 36.);
        ui.in_rect("wave-families", a, |ui| ui.add(Segmented::new(&mut v.family, &names).width(a.width()).fit()));
        v.family = v.family.min(names.len() - 1);
        let kinds: Vec<usize> = std::iter::once(0).chain(style::FAMILIES[v.family].1.iter().copied()).collect();
        let tall = w * 0.6 + 19.;
        let mut now = s.waves[n];
        for (r, line) in kinds.chunks(3).enumerate() {
            let a = row(ui, tall);
            if !a.intersects(&ui.clip) {
                continue;
            }
            for (c, &kind) in line.iter().enumerate() {
                // Each as it would be here, with what was chosen already.
                let one = Wave { kind, power: now.power.max(0.6), height: now.height.max(0.35), ..now };
                let b = sub(a, (w + 8.) * c as f32, 0., w, tall);
                if tile(ui, ("wave", v.family * 100 + r * 3 + c), b, (kind > 0).then_some(&one), style::SCENES[kind], now.kind == kind, Icon::Close) {
                    now.kind = kind;
                }
            }
        }
        if now.kind > 0 {
            let can = style::moves(now.kind);
            heading(ui, "Hacia dónde mira");
            let a = row(ui, 97.);
            let side = (a.width() - 24.) / 4.;
            for (turn, name) in style::TURNS.into_iter().enumerate() {
                let one = Wave { turn, power: now.power.max(0.6), height: now.height.max(0.35), ..now };
                let b = sub(a, (side + 8.) * turn as f32, 0., side, 97.);
                if tile(ui, ("turn", turn), b, Some(&one), name, now.turn == turn, Icon::Close) {
                    now.turn = turn;
                }
            }
            heading(ui, "Dónde y cómo de grande");
            slide(ui, "Cuánto ocupa", &mut now.height, 0.1..=1., percent);
            slide(ui, "Tamaño de sus formas", &mut now.zoom, 0.4..=2.5, percent);
            if can.up {
                slide(ui, "Altura", &mut now.up, -1.0..=1., |v| match (v * 100.).round() as i32 {
                    0 => tr("La suya").into(),
                    v if v > 0 => tf("{v} % más arriba", &[("v", &v.to_string())]),
                    v => tf("{v} % más abajo", &[("v", &(-v).to_string())]),
                });
            }
            if can.middle {
                slide(ui, "Centro", &mut now.middle, 0.0..=1., |v| match (v * 100.).round() as i32 {
                    0..=3 => tr("Izquierda").into(),
                    48..=52 => tr("En medio").into(),
                    97.. => tr("Derecha").into(),
                    v => format!("{v} %"),
                });
            }
            heading(ui, "Movimiento y color");
            slide(ui, "Reacción a la música", &mut now.react, 0.0..=2., percent);
            slide(ui, "Velocidad", &mut now.speed, 0.0..=3., percent);
            slide(ui, "Fuerza del color", &mut now.power, 0.0..=1., percent);
            if switch(ui, "Arcoíris", now.rainbow) {
                now.rainbow ^= true;
            }
            // With the rainbow on, a chosen color wouldn't be seen.
            if !now.rainbow {
                combo(ui, "Color", &mut now.ink, &style::WAVE_INKS);
            }
            heading(ui, "Con la canción");
            if switch(ui, "Solo mientras suena", now.with_music) {
                now.with_music ^= true;
                if now.with_music {
                    v.show = Some((n, ui.ctx.time));
                }
            }
            para(ui, "Se enciende al empezar la canción y se apaga al pausarla, cada una a su manera.");
            if now.with_music {
                let own = style::leaves(now.kind);
                slide(ui, "Lo que tarda en irse", &mut now.leave, 0.3..=3., |v| format!("{:.1} s", v * own));
                let a = row(ui, 38.);
                let half = (a.width() - 8.) * 0.5;
                if pill(ui, "wave-show", sub(a, 0., 0., half, 36.), "Ver cómo se va", Some(Icon::Play), false) {
                    v.show = Some((n, ui.ctx.time));
                    ui.ctx.request_repaint();
                }
                if pill(ui, "wave-with", sub(a, half + 8., 0., half, 36.), "Así en todos los sitios", Some(Icon::Copy), false) {
                    for w in &mut s.waves {
                        (w.with_music, w.leave) = (true, now.leave);
                    }
                    ui.ctx.toast(Some(Icon::Check), "Todas siguen a la canción");
                }
            }
        }
        let a = row(ui, 38.);
        let half = (a.width() - 8.) * 0.5;
        if pill(ui, "wave-any", sub(a, 0., 0., half, 36.), "Al azar", Some(Icon::Sparkles), false) {
            let mut seed = (ui.ctx.time * 1e6) as u64 | 1;
            let mut roll = move |top: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 11) as usize % top.max(1)
            };
            let kind = 1 + roll(style::SCENES.len() - 1);
            now = Wave { with_music: now.with_music, leave: now.leave, ..Wave::surprise(kind, &mut roll) };
            v.family = family_of(kind);
        }
        ui.add_enabled(now.kind > 0, |ui| {
            if pill(ui, "wave-all", sub(a, half + 8., 0., half, 36.), "En todos los sitios", Some(Icon::Copy), false) {
                for (w, usual) in s.waves.iter_mut().zip(Wave::usual()) {
                    // As strong as each place lets its words be read.
                    *w = Wave { power: usual.power, ..now };
                }
                now.power = s.waves[n].power;
                ui.ctx.toast(Some(Icon::Check), "Puesta en toda la app");
            }
        });
        s.waves[n] = now;
        let smooth = if self.v.phone { self.extra.smooth_phone } else { !self.extra.calm };
        if switch(ui, "Movimiento más fluido (60 por segundo)", smooth) {
            if self.v.phone {
                self.extra.smooth_phone ^= true;
            } else {
                self.extra.calm ^= true;
            }
            self.save();
        }
    }
    fn studio_glass(&mut self, ui: &mut Ui) {
        let mut g = Skin::of(&self.extra.style);
        glass(ui, &mut g, Of::App);
        g.put(&mut self.extra.style);
        para(ui, "El reproductor, el menú y las ventanas flotantes pueden tener el suyo: está en cada una de esas partes.");
    }
    fn studio_bar(&mut self, ui: &mut Ui) {
        if self.v.phone {
            return self.studio_bar_phone(ui);
        }
        let big = self.v.big;
        let s = &mut self.extra.style;
        let mut top = s.bar_top as usize;
        pick(ui, "Sitio", &mut top, &["Abajo", "Arriba"]);
        s.bar_top = top == 1;
        if big {
            para(ui, "Con la ventana grande se une a lo demás: se cambia en «Mini y ventanas».");
        }
        combo(ui, "Forma", &mut s.bar, &style::BARS);
        combo(ui, "Orden de los botones", &mut s.order, &style::ORDERS);
        stars::pick_line(ui, &mut s.line, (&mut s.line_many, &mut s.line_tall));
        self.studio_star(ui);
        let s = &mut self.extra.style;
        ui.space(6.);
        heading(ui, "La barra");
        pick(ui, "Portada", &mut s.bar_cover, &style::DISCS);
        pick(ui, "Cristal en", &mut s.bar_cut, &style::BAR_CUTS);
        if s.bar_cut == 1 {
            slide(ui, "Hueco entre piezas", &mut s.seam, 4.0..=24., |v| format!("{v:.0}"));
            if s.bar == 2 && s.order > 0 {
                para(ui, "La isla en tres piezas lleva siempre los botones al centro.");
            }
        }
        heading(ui, "Qué botones tiene");
        let w = (ui.available_width() - 8.) * 0.5;
        for (r, line) in style::BAR_PARTS.chunks(2).enumerate() {
            let a = row(ui, 36.);
            for (c, name) in line.iter().enumerate() {
                let n = r * 2 + c;
                let on = s.bar_hide >> n & 1 == 0;
                if pill(ui, ("bar-part", n), sub(a, (w + 8.) * c as f32, 0., w, 34.), name, on.then_some(Icon::Check), on) {
                    s.bar_hide ^= 1 << n;
                }
            }
        }
        let usual = Skin::of(s);
        own_glass(ui, &mut s.bar_skin, usual, Of::Part);
        self.waves_link(ui, place::BAR);
    }
    fn studio_bar_phone(&mut self, ui: &mut Ui) {
        let s = &mut self.extra.style;
        pick(ui, "Diseño", &mut s.bar_phone, &style::PHONE_BARS);
        pick(ui, "Portada", &mut s.bar_cover, &style::DISCS);
        stars::pick_line(ui, &mut s.line, (&mut s.line_many, &mut s.line_tall));
        self.studio_star(ui);
        let s = &mut self.extra.style;
        let usual = Skin::of(s);
        own_glass(ui, &mut s.bar_skin, usual, Of::Part);
        self.waves_link(ui, place::BAR);
    }
    fn studio_side(&mut self, ui: &mut Ui) {
        let s = &mut self.extra.style;
        combo(ui, "Menú", &mut s.side, &style::SIDES);
        if s.side == 4 {
            para(ui, "Aparece al llevar el puntero al borde izquierdo.");
        } else if !frame::docked(s) {
            slide(ui, "Ancho", &mut s.side_width, 0.75..=1.6, percent);
            combo(ui, "Cristal en", &mut s.side_cut, &style::SIDE_CUTS);
            if s.side_cut > 0 {
                slide(ui, "Hueco entre piezas", &mut s.seam, 4.0..=24., |v| format!("{v:.0}"));
            }
        }
        // Along the top or the bottom it has no names to hide.
        if !frame::docked(&self.extra.style) && switch(ui, tr("Compact sidebar"), self.extra.compact) {
            self.extra.compact ^= true;
            self.save();
        }
        heading(ui, "Cabecera");
        let s = &mut self.extra.style;
        pick(ui, "Buscador", &mut s.search, &style::SEARCHES);
        pick(ui, "Hecha de", &mut s.head, &style::HEADS);
        combo(ui, "Botones de la ventana", &mut s.buttons, &style::BUTTONS);
        pick(ui, "Tus cuentas", &mut s.faces, &style::FACES);
        let usual = Skin::of(s);
        own_glass(ui, &mut s.side_skin, usual, Of::Part);
        self.waves_link(ui, place::SIDE);
    }
    fn studio_floats(&mut self, ui: &mut Ui) {
        heading(ui, "La ventana de la app");
        let s = &mut self.extra.style;
        slide(ui, "Esquinas redondas", &mut s.window, 0.0..=1., percent);
        combo(ui, "Al agrandar la ventana", &mut s.grow, &style::GROWS);
        if s.grow > 0 {
            slide(ui, "Desde qué ancho", &mut s.grow_at, 1100.0..=2600., |v| format!("{v:.0}"));
            para(ui, "Maximizada también cuenta. El reproductor ocupa todo el ancho y los paneles van a un lado.");
        }
        heading(ui, "Ventanas flotantes");
        let a = row(ui, 38.);
        let third = (a.width() - 16.) / 3.;
        for (n, kind) in floats::Kind::ALL.into_iter().enumerate() {
            let on = self.floating(kind);
            if pill(ui, ("float", n), sub(a, (third + 8.) * n as f32, 0., third, 36.), ["Mini", "Letra", "Cola"][n], None, on) {
                self.toggle_float(kind);
            }
        }
        if switch(ui, "Siempre encima de lo demás", self.floats_high()) {
            self.set_floats_high(!self.floats_high());
        }
        let s = &mut self.extra.style;
        pick(ui, "Lo que se ve detrás", &mut s.float, &style::FLOATS);
        let usual = Skin::of(s);
        own_glass(ui, &mut s.float_skin, usual, Of::Float { clear: s.float == 1 });
        self.waves_link(ui, place::FLOATS);
        let s = &mut self.extra.style;
        heading(ui, "Mini reproductor");
        pick(ui, "Forma", &mut s.mini, &style::MINIS);
        pick(ui, "Portada del mini", &mut s.float_cover, &style::DISCS);
        if s.mini == 0 {
            let w = (ui.available_width() - 16.) / 3.;
            for (r, line) in style::MINI_PARTS.chunks(3).enumerate() {
                let a = row(ui, 36.);
                for (c, name) in line.iter().enumerate() {
                    let n = r * 3 + c;
                    let on = s.mini_hide >> n & 1 == 0;
                    if pill(ui, ("mini-part", n), sub(a, (w + 8.) * c as f32, 0., w, 34.), name, None, on) {
                        s.mini_hide ^= 1 << n;
                    }
                }
            }
        }
        heading(ui, "Dentro de la app");
        pick(ui, "Cola, letra y demás paneles", &mut s.panes, &style::PANES);
        if s.panes == 1 {
            let mut left = s.drawer_left as usize;
            pick(ui, "Lado de los paneles", &mut left, &["Derecha", "Izquierda"]);
            s.drawer_left = left == 1;
        }
    }
    fn studio_stage(&mut self, ui: &mut Ui) {
        let a = row(ui, 38.);
        if pill(ui, "stage-see", a, if self.v.expanded { "Cerrar la vista grande" } else { "Verla mientras la cambio" }, Some(Icon::Expand), false) {
            self.expand_player(ui.ctx.time);
            self.v.pane = Pane::Studio;
        }
        let s = &mut self.extra.style;
        combo(ui, "Diseño", &mut s.stage, &style::STAGES);
        combo(ui, "Cómo se abre", &mut s.open, &style::OPENS);
        slide(ui, "Tamaño de la portada", &mut s.stage_cover, 0.6..=1.1, percent);
        self.waves_link(ui, place::STAGE);
        heading(ui, "Vídeo de la canción");
        if switch(ui, "Ponerlo cuando lo tenga", self.extra.canvas) {
            self.extra.canvas ^= true;
            self.save();
        }
        heading(ui, "Letra de la canción");
        self.lyric_options(ui);
    }
    fn studio_shapes(&mut self, ui: &mut Ui) {
        let s = &mut self.extra.style;
        slide(ui, "Curva de las esquinas", &mut s.round, 0.0..=2., percent);
        combo(ui, "Portadas", &mut s.covers, &style::COVERS);
        slide(ui, "Tamaño de las portadas", &mut s.card_size, 0.7..=1.7, percent);
        pick(ui, "Canciones y discos", &mut s.cards, &style::CARDS);
        pick(ui, "Filas de las listas", &mut s.density, &style::DENSITIES);
        heading(ui, "Huecos");
        slide(ui, "Aire entre partes", &mut s.gap, 0.0..=40., |v| format!("{v:.0}"));
        combo(ui, "Secciones de la página", &mut s.shelves, &style::SHELVES);
        if switch(ui, "Contenido en su propio cristal", s.boxed) {
            s.boxed ^= true;
        }
    }
    fn studio_letters(&mut self, ui: &mut Ui) {
        if self.v.studio.fonts.is_empty() {
            self.v.studio.fonts = ui.ctx.text.families();
            self.v.studio.fonts.insert(0, tr("La de siempre").into());
        }
        let fonts = std::mem::take(&mut self.v.studio.fonts);
        let names: Vec<&str> = fonts.iter().map(String::as_str).collect();
        let s = &mut self.extra.style;
        for (label, font) in [("Textos", &mut s.body), ("Títulos", &mut s.title), ("Letras de canciones", &mut s.verse)] {
            let mut n = font.as_ref().and_then(|f| fonts.iter().position(|x| x == f)).unwrap_or(0);
            let old = n;
            combo(ui, label, &mut n, &names);
            if n != old {
                *font = (n > 0).then(|| fonts[n].clone());
            }
        }
        slide(ui, "Grosor", &mut s.heavier, -200.0..=300., |v| format!("{v:+.0}"));
        slide(ui, "Espacio entre letras", &mut s.spacing, -0.05..=0.2, |v| format!("{:+.0} %", v * 100.));
        if switch(ui, "Títulos en mayúsculas", s.caps) {
            s.caps ^= true;
        }
        // The size changes when it's let go: the slider would run from under the pointer.
        let zoom = ("Tamaño de todo", [0.8, 0.9, 1., 1.1, 1.25, 1.4]);
        let mut n = zoom.1.iter().position(|z| (z - s.zoom).abs() < 0.03).unwrap_or(2);
        let old = n;
        pick(ui, zoom.0, &mut n, &["80", "90", "100", "110", "125", "140"]);
        if n != old {
            s.zoom = zoom.1[n];
        }
        self.v.studio.fonts = fonts;
    }
    fn studio_motion(&mut self, ui: &mut Ui) {
        let s = &mut self.extra.style;
        slide(ui, "Velocidad de todo", &mut s.speed, 0.4..=3., percent);
        slide(ui, "Rebote", &mut s.bounce, -1.0..=1., |v| format!("{:+.0} %", v * 100.));
        combo(ui, "Al cambiar de página", &mut s.enter, &style::ENTERS);
        if switch(ui, tr("Reduce motion"), self.extra.reduce) {
            self.extra.reduce ^= true;
            self.save();
        }
        if self.extra.reduce {
            para(ui, "Con el movimiento reducido no hay ondas ni rebotes.");
        }
    }
}
impl Studio {
    /// The color written as the web does, to type an exact one.
    fn hex_field(&mut self, ui: &mut Ui, n: usize, color: u32, editing: &mut bool) -> u32 {
        let a = row(ui, 38.);
        text(ui, sub(a, 3., 0., 150., 36.), "Código exacto", 13.5, Weight::Medium, MUTED);
        let w = 130.;
        let b = sub(a, a.width() - w, 0., w, 36.);
        let typed = &mut self.hex[n];
        let focused = ui
            .in_rect(("hex", n), b, |ui| {
                let r = ui.add(TextEdit::new(typed).hint("#c9b8ff").width(w));
                r.focused
            });
        *editing |= focused;
        if !focused {
            *typed = format!("#{color:06x}");
            return color;
        }
        let body = typed.trim().trim_start_matches('#');
        if body.len() == 6 { u32::from_str_radix(body, 16).unwrap_or(color) } else { color }
    }
}
fn text_row(ui: &mut Ui, label: &str) {
    let a = row(ui, 24.);
    sift::shine(ui, a, label);
    text(ui, sub(a, 3., 0., a.width() - 6., 22.), label, 13.5, Weight::Medium, MUTED);
}
/// Which glass is being changed: not everything can be seen in each.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    /// The one of the whole app, whose corners are in another part.
    App,
    Part,
    /// A small window: it has no shadow, and nothing of ours can be bent or blurred behind it
    /// when what's seen is the desktop.
    Float { clear: bool },
}
/// All that glass can be.
fn glass(ui: &mut Ui, s: &mut Skin, of: Of) {
    let clear = of == Of::Float { clear: true };
    if !clear {
        combo(ui, "Tipo de cristal", &mut s.panel, &style::PANELS);
        slide(ui, "Desenfoque", &mut s.blur, 0.0..=64., |v| format!("{v:.0}"));
        slide(ui, "Refracción", &mut s.bend, 0.0..=3., percent);
        slide(ui, "Tinte", &mut s.milk, 0.0..=1., percent);
        slide(ui, "Viveza de lo de detrás", &mut s.vivid, 0.0..=3., percent);
    }
    slide(ui, "Brillo del borde", &mut s.shine, 0.0..=2., percent);
    if !matches!(of, Of::Float { .. }) {
        slide(ui, "Sombra", &mut s.shadow, 0.0..=2., percent);
    }
    if of != Of::App {
        slide(ui, "Curva de las esquinas", &mut s.round, 0.0..=2., percent);
    }
    combo(ui, "Marco", &mut s.edge, &style::EDGES);
    if s.edge > 0 {
        combo(ui, "Color del marco", &mut s.edge_ink, &style::EDGE_INKS);
        slide(ui, "Grosor del marco", &mut s.edge_width, 0.5..=8., |v| format!("{v:.1}"));
    }
}
/// Whether a part has its own glass, and which.
fn own_glass(ui: &mut Ui, skin: &mut Skin, usual: Skin, of: Of) {
    heading(ui, "Su cristal");
    let mut own = skin.own as usize;
    pick(ui, "Cristal de esta parte", &mut own, &["El de toda la app", "Uno propio"]);
    if own == 1 && !skin.own {
        // It starts as it was, to change it from there.
        *skin = usual;
    } else if own == 0 && skin.own {
        *skin = Skin::default();
    }
    if skin.own {
        glass(ui, skin, of);
    }
}

/// The family of a wave, or the first one.
fn family_of(kind: usize) -> usize {
    style::FAMILIES.iter().position(|f| f.1.contains(&kind)).unwrap_or(0)
}
fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.)
}
/// Name and value over a slider.
pub fn slide(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, say: impl Fn(f32) -> String) {
    let a = row(ui, 52.);
    surface(ui, a, 15., -0.5);
    sift::shine(ui, a, label);
    text(ui, sub(a, 13., 5., a.width() - 90., 20.), label, 13.5, Weight::Medium, text_color());
    let said = say(*v);
    let w = ui.ctx.measure(&said, 12.5, Weight::Medium).x;
    text(ui, sub(a, a.width() - 13. - w, 5., w + 2., 20.), &said, 12.5, Weight::Medium, MUTED);
    let b = sub(a, 13., 24., a.width() - 26., 24.);
    named(ui, ("slide", label), label, b, |ui| {
        ui.add(Slider::new(v, range).scale(0.6).width(b.width()).tint(accent_color()).track_color(Color::white(0.16)))
    });
}
pub fn pick(ui: &mut Ui, label: &str, v: &mut usize, names: &[&str]) {
    let a = row(ui, 62.);
    sift::shine(ui, a.expand(3.), label);
    text(ui, sub(a, 3., 0., a.width() - 6., 22.), label, 13.5, Weight::Medium, MUTED);
    let b = sub(a, 0., 24., a.width(), 34.);
    named(ui, ("pick", label), label, b, |ui| ui.add(Segmented::new(v, names).width(b.width())));
}
fn combo(ui: &mut Ui, label: &str, v: &mut usize, names: &[&str]) {
    let a = row(ui, 44.);
    surface(ui, a, 15., -0.5);
    sift::shine(ui, a, label);
    let w = (a.width() * 0.52).min(210.);
    text(ui, sub(a, 13., 0., a.width() - w - 20., 44.), label, 13.5, Weight::Medium, text_color());
    let b = sub(a, a.width() - w - 6., 5., w, 34.);
    named(ui, ("combo", label), label, b, |ui| ComboBox::new(v, names).width(w).max_height(300.).show(ui));
}
pub fn switch(ui: &mut Ui, label: &str, mut on: bool) -> bool {
    let a = row(ui, 44.);
    surface(ui, a, 15., -0.5);
    sift::shine(ui, a, label);
    text(ui, sub(a, 13., 0., a.width() - 80., 44.), label, 13.5, Weight::Medium, text_color());
    named(ui, ("switch", label), label, sub(a, a.width() - 60., 7., 52., 30.), |ui| ui.add(Toggle::new(&mut on).scale(0.8))).changed()
}
/// All the hues in a line, and how strong and light in another.
pub fn spectrum(ui: &mut Ui, key: &str, color: u32) -> u32 {
    let (mut h, mut s, v) = Color::hex(color).to_hsv();
    let mut out = None;
    for (n, tall) in [(0, 26.), (1, 26.)] {
        let a = row(ui, tall);
        let (r, _) = hit(ui, (key, n), a, if n == 0 { "Tono" } else { "Intensidad" });
        let mut p = ui.painter();
        let parts = if n == 0 { 12 } else { 1 };
        let w = a.width() / parts as f32;
        let m = p.add_mask(a, 9., false, Default::default());
        p.with_mask(m, |p| {
            for i in 0..parts {
                let (from, to) = if n == 0 {
                    (Color::from_hsv(i as f32 / 12., s.max(0.5), 1.), Color::from_hsv((i + 1) as f32 / 12. % 1., s.max(0.5), 1.))
                } else {
                    (Color::from_hsv(h, 0., 1.), Color::from_hsv(h, 1., 1.))
                };
                p.gradient(sub(a, w * i as f32, 0., w + 0.6, tall), 0., from, to, vec2(1., 0.));
            }
        });
        if let Some(q) = r.pointer.filter(|_| r.held || r.released || r.clicked()) {
            let t = ((q.x - a.left()) / a.width()).clamp(0., 0.999);
            if n == 0 {
                h = t;
                // White has every hue and shows none.
                s = s.max(0.35);
            } else {
                s = t
            }
            out = Some(());
        }
        let x = a.left() + a.width() * if n == 0 { h } else { s };
        let knob = Rect::from_center_size(vec2(x.clamp(a.left() + 6., (a.right() - 6.).max(a.left() + 6.)), a.center().y), vec2(10., tall + 4.));
        let mut p = ui.painter();
        p.fill(knob, Corner::Capsule, WHITE);
        p.stroke(knob, Corner::Capsule, 1., Color::black(0.4));
    }
    match out {
        Some(()) => {
            let c = Color::from_hsv(h, s, v.max(0.9)).to_array();
            let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
            byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2])
        }
        None => color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_choice_is_in_one_part() {
        let serde_json::Value::Object(all) = serde_json::to_value(Style::default()).unwrap() else { unreachable!() };
        let mut listed: Vec<&str> = ZONES.iter().flat_map(|z| z.3.iter().copied()).collect();
        listed.sort();
        let mut names: Vec<&str> = all.keys().map(String::as_str).collect();
        names.sort();
        assert_eq!(listed, names);
    }
    #[test]
    fn a_part_goes_back_alone() {
        let s = Style { blur: 3., bar: 2, own: 7, ..Style::default() };
        assert_eq!(plain(&s, 5), Style { bar: 2, own: 7, ..Style::default() });
        assert_eq!(plain(&s, 6), Style { blur: 3., own: 7, ..Style::default() });
    }
}
