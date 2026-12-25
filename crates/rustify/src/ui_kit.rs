use super::*;
use std::hash::Hash;
pub const WHITE: Color = Color::hex(0xfaf9ff);
pub const MUTED: Color = Color::hex(0xb9b7cb);
pub const FAINT: Color = Color::hex(0x9896af);
pub const ACCENT: Color = Color::hex(0xc0adff);
pub const INK: Color = Color::hex(0x1b1033);
/// Spotify's own green, for its shuffle and its logo.
pub const GREEN: u32 = 0x1ed760;
pub const PINK: Color = Color::hex(0xff83ac);
pub const UV: Rect = rect(0., 0., 1., 1.);
pub fn accent_color() -> Color {
    css::active().accent.unwrap_or_else(look::accent)
}
pub fn text_color() -> Color {
    css::active().text.unwrap_or(WHITE)
}
pub fn muted_color() -> Color {
    css::active().muted.unwrap_or(MUTED)
}
pub fn faint_color() -> Color {
    css::active().faint.unwrap_or(FAINT)
}
pub fn ink_color() -> Color {
    css::active().ink.unwrap_or(INK)
}
pub fn glow(ctx: &mut Context) -> ImageId {
    let mut pixels = Vec::with_capacity(256 * 256 * 4);
    for i in 0..65536 {
        let x = (i % 256) as f32 / 127.5 - 1.;
        let y = (i / 256) as f32 / 127.5 - 1.;
        let a = (1. - x * x - y * y).max(0.).powi(3);
        pixels.extend_from_slice(&[255, 255, 255, (255. * a) as u8])
    }
    ctx.add_image(256, 256, pixels)
}
pub fn background(ctx: &mut Context, g: ImageId, color: u32) {
    let s = ctx.screen;
    let (w, h) = (s.width(), s.height());
    let (hue, sat, _) = Color::hex(color).to_hsv();
    let c = Color::from_hsv(hue, sat.max(0.52), 0.84);
    let theme = css::active();
    let top = theme.bg_top.unwrap_or(Color::hex(0x211c38));
    let bottom = theme.bg_bottom.unwrap_or(Color::hex(0x090911));
    let glow_col = theme.bg_glow.unwrap_or_else(|| c.fade(0.46));
    let mut p = ctx.background();
    p.gradient(s, 0., top, bottom, vec2(0.25, 1.));
    if glow_col.a > 0.001 {
        p.image(
            Rect::from_center_size(vec2(w * 0.68, h * 0.04), vec2(w * 1.7, h * 1.6)),
            0.,
            g,
            UV,
            glow_col,
        );
    }
}
/// What's behind when it isn't the cover: two colors, one or none. They're those of the
/// song, or of what's on screen, unless the chosen ones were asked for.
fn plain_back(ctx: &mut Context, g: ImageId, kind: usize, color: u32) {
    let s = ctx.screen;
    let (w, h) = (s.width(), s.height());
    let dark = |c: Color, most: f32, v: f32| {
        let (hue, sat, _) = c.to_hsv();
        Color::from_hsv(hue, (sat * 1.5).min(most), v)
    };
    let (a, b) = if look::style().back_from == 2 {
        (accent_color(), look::second())
    } else {
        let goal = Color::hex(color).to_array();
        let part = |ctx: &mut Context, n: usize| ctx.animate(Id::new(("back-ink", n)), goal[n], Tuning::new(0.9, 1.)).clamp(0., 1.);
        let [r, g, b, _] = goal;
        let c = if ctx.theme.reduce_motion { Color::rgb(r, g, b) } else { Color::rgb(part(ctx, 0), part(ctx, 1), part(ctx, 2)) };
        (c, look::partner(c))
    };
    let deep = 1.5 - 0.5 * look::veil();
    let mut p = ctx.background();
    match kind {
        2 => {
            p.gradient(s, 0., dark(a, 0.7, 0.24 * deep), dark(b, 0.75, 0.1 * deep), vec2(0.6, 1.));
            for (x, y, c) in [(0.82, 0.02, a), (0.1, 0.95, b)] {
                p.image(Rect::from_center_size(vec2(w * x, h * y), vec2(w * 1.2, h * 1.4)), 0., g, UV, dark(c, 0.85, 0.75).fade(0.42 * deep));
            }
        }
        3 => p.fill(s, 0., dark(a, 0.5, 0.12 * deep)),
        _ => p.fill(s, 0., Color::hex(0x000000)),
    }
}
/// A bar of the logo: green on the left, red on the right, both in the middle.
fn two_sides(p: &mut rust_glass::Painter, b: Rect, side: i32, alpha: f32) {
    let green = (Color::hex(0x7ff0a6), Color::hex(GREEN));
    let red = (Color::hex(0xff8f93), Color::hex(0xff3a48));
    let (from, to, way) = match side.signum() {
        -1 => (green.0, green.1, vec2(0.2, 1.)),
        1 => (red.0, red.1, vec2(0.2, 1.)),
        _ => (green.1, red.1, vec2(1., 0.)),
    };
    p.gradient(b, Corner::Capsule, from.fade(alpha), to.fade(alpha), way);
}
pub fn logo(ui: &mut Ui, a: Rect) {
    brand::logo(ui, a.center(), a.width() * 1.08);
}
pub fn welcome_panel(id: impl Hash, screen: Rect, t: f32, offset: f32) -> Panel {
    let area = Rect::from_center_size(
        screen.center() + vec2(0., offset + 15. * (1. - t)),
        if screen.width() < 560. { vec2(screen.width() - 24., 484.) } else { vec2(534., 422.) },
    );
    Panel::new(id, area).corner(36.).padding(if screen.width() < 560. { 20. } else { 29. }).presence(t)
}

/// Where its two buttons go: side by side, or one over the other where there's no room.
pub fn welcome_buttons(a: Rect) -> (Rect, Rect) {
    let w = a.width();
    if w < 420. {
        (sub(a, 0., 306., w, 58.), sub(a, 0., 376., w, 52.))
    } else {
        (sub(a, 142., 306., w - 142., 58.), sub(a, 0., 306., 130., 58.))
    }
}
pub fn welcome_header(ui: &mut Ui, title: &str, subtitle: &str, t: f32, busy: bool) {
    let a = ui.available();
    let w = a.width();
    let area = sub(a, 0., 0., w, 58.);
    let time = (ui.ctx.time % 3600.) as f32;
    let moving = !ui.ctx.theme.reduce_motion;
    if moving && ui.ctx.input.focused {
        ui.ctx
            .request_repaint_after(Duration::from_millis(if ui.ctx.quality == Quality::Low {
                66
            } else {
                33
            }));
    }
    let mut p = ui.painter();
    for i in -19i32..=19 {
        let n = i.abs() as f32;
        let (x, width, height, alpha) = if n <= 2. {
            (i as f32 * 11., 7.8, [58., 39., 20.][n as usize], 1.)
        } else {
            // Stagger the peaks on each side without moving the five-bar mark.
            let level = if moving {
                let phase = time * 6. + i as f32 * 0.18;
                let wave = (phase - n * 0.72).sin();
                let beat = (phase * 1.91 + n * 1.53).sin();
                (0.53 + 0.29 * wave + 0.18 * beat).powi(2)
            } else {
                (n * 0.74).sin().powi(2) * 0.68
            };
            (
                i.signum() as f32 * (24. + 10. * n),
                4.,
                (5. + level * if busy { 35. } else { 29. }) * (0.25 + 0.75 * t),
                (20. - n) * (0.026 + 0.015 * level),
            )
        };
        let bar = Rect::from_center_size(area.center() + vec2(x, 0.), vec2(width, height));
        two_sides(&mut p, bar, i, alpha);
    }
    drop(p);
    // It's longer in some languages than in others.
    let title = i18n::literal(title).unwrap_or(title);
    let wide = ui.ctx.measure(title, 30., Weight::Bold).x;
    let size = 30. * ((w - 4.) / wide.max(1.)).min(1.);
    center(ui, sub(a, 0., 66., w, 38.), title, size, Weight::Bold, WHITE);
    center(
        ui,
        sub(a, 0., 105., w, 24.),
        subtitle,
        14.,
        Weight::Medium,
        MUTED,
    );
}

pub fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate(vec2(ui.available_width(), h))
}
pub fn sub(a: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    rect(a.left() + x, a.top() + y, w, h)
}
fn themed_text_color(c: Color) -> Color {
    let theme = css::active();
    if c == WHITE {
        theme.text.unwrap_or(c)
    } else if c == MUTED {
        theme.muted.unwrap_or(c)
    } else if c == FAINT {
        theme.faint.unwrap_or(c)
    } else if c == INK {
        theme.ink.unwrap_or(c)
    } else {
        c
    }
}
pub fn text(ui: &mut Ui, a: Rect, s: &str, size: f32, weight: Weight, c: Color) {
    draw_text(ui, a, s, size, weight, themed_text_color(c), false)
}
pub fn center(ui: &mut Ui, a: Rect, s: &str, size: f32, weight: Weight, c: Color) {
    draw_text(ui, a, s, size, weight, themed_text_color(c), true)
}
fn draw_text(ui: &mut Ui, a: Rect, s: &str, size: f32, weight: Weight, c: Color, mid: bool) {
    if s.is_empty() || a.width() < 4. || !a.intersects(&ui.clip) {
        return;
    }
    let style = TextStyle::new(size).weight(weight);
    let s = i18n::literal(s).unwrap_or(s).lines().next().unwrap_or("");
    let mut l = ui.layout_text(s, &style);
    if l.size.x > a.width() + 0.05 {
        let id = Id::new(("fit", ui.ctx.text.generation, s, size.to_bits(), weight, a.width().to_bits()));
        let known = ui.ctx.try_get::<std::rc::Rc<String>>(id);
        if known.is_none() && ui.ctx.rush && !mid {
            // It goes by too fast to be read: cut where it ends, without looking for the place.
            let at = vec2(a.left().round(), (a.center().y - l.size.y * 0.5).round());
            let mut p = ui.painter();
            p.clip = p.clip.intersect(a);
            return p.text(at, &l, c);
        }
        let short = known.unwrap_or_else(|| {
                // Measured once whole, it's known where to cut: nothing else is shaped.
                let dots = ui.layout_text("…", &style).size.x;
                if let Some(n) = l.cut(a.width().floor() - dots).filter(|n| s.is_char_boundary(*n)) {
                    let t = format!("{}…", &s[..n]);
                    if ui.layout_text(&t, &style).size.x <= a.width() {
                        let t = std::rc::Rc::new(t);
                        ui.ctx.set(id, t.clone());
                        return t;
                    }
                }
                let (mut low, mut high) = (0, s.chars().count());
                while low < high {
                    let n = (low + high).div_ceil(2);
                    let t = format!("{}…", s.chars().take(n).collect::<String>());
                    if ui.layout_text(&t, &style).size.x <= a.width().floor() {
                        low = n
                    } else {
                        high = n - 1
                    }
                }
                let t = std::rc::Rc::new(format!("{}…", s.chars().take(low).collect::<String>()));
                ui.ctx.set(id, t.clone());
                t
            });
        l = ui.layout_text(&short, &style)
    }
    let x = if mid {
        a.center().x - l.size.x * 0.5
    } else {
        a.left()
    };
    ui.painter().text(
        vec2(x.round(), (a.center().y - l.size.y * 0.5).round()),
        &l,
        c,
    )
}
/// Draws clickable text that highlights and underlines on hover.
pub fn link_text_ex(
    ui: &mut Ui,
    key: impl Hash,
    a: Rect,
    label: &str,
    size: f32,
    weight: Weight,
    base: Color,
) -> (bool, bool) {
    if label.is_empty() || a.width() < 2. {
        return (false, false);
    }
    let w = ui.ctx.measure(label, size, weight).x.min(a.width());
    if w < 2. {
        return (false, false);
    }
    let b = rect(a.left(), a.top(), w, a.height());
    let (r, h) = hit(ui, key, b, label);
    let c = base.lerp(accent_color(), h);
    draw_text(ui, b, label, size, weight, c, false);
    if h > 0.01 {
        let y = a.center().y + size * 0.52 + 1.;
        ui.painter().line(
            vec2(b.left(), y),
            vec2(b.right(), y),
            1.25,
            accent_color().fade(h.min(1.)),
        );
    }
    (r.clicked(), r.secondary_clicked)
}

pub struct ArtistHit {
    pub artist: ArtistRef,
    pub secondary: bool,
}

/// Renders a comma-separated artist line with individual hoverable links.
/// Returns the activated artist and whether it was a secondary (right) click.
pub fn artist_links(
    ui: &mut Ui,
    id: Id,
    a: Rect,
    artists: &[ArtistRef],
    fallback: &str,
    size: f32,
    weight: Weight,
    base: Color,
    targets: &mut Vec<(Rect, ArtistRef)>,
) -> Option<ArtistHit> {
    if artists.is_empty() {
        text(ui, a, fallback, size, weight, base);
        return None;
    }
    let mut clicked = None;
    let mut x = a.left();
    let style = TextStyle::new(size).weight(weight);
    let sep_w = ui.ctx.measure(", ", size, weight).x;
    for (i, ar) in artists.iter().enumerate() {
        if i > 0 {
            if a.right() - x < sep_w + 2. {
                break;
            }
            let l = ui.layout_text(", ", &style);
            let y = (a.center().y - l.size.y * 0.5).round();
            ui.painter().text(vec2(x.round(), y), &l, base);
            x += sep_w;
        }
        let max_w = a.right() - x;
        if max_w < 2. {
            break;
        }
        let w = ui.ctx.measure(&ar.name, size, weight).x;
        let b = rect(x, a.top(), w.min(max_w), a.height());
        let clickable = (ar.uri.starts_with("spotify:") || youtube::is_youtube(&ar.uri))
            && !local_files::is_local_uri(&ar.uri);
        if clickable {
            targets.push((b, ar.clone()));
            let (left, right) =
                link_text_ex(ui, id.with(("artist", i)), b, &ar.name, size, weight, base);
            if left || right {
                clicked = Some(ArtistHit {
                    artist: ar.clone(),
                    secondary: right,
                });
            }
        } else {
            draw_text(ui, b, &ar.name, size, weight, base, false);
        }
        x += w;
        if w > max_w + 0.5 {
            break;
        }
    }
    clicked
}

/// Mint-green verified seal with a transparent check cutout (matches the badge asset).
pub fn verified_badge(ui: &mut Ui, center: Vec2, size: f32) {
    let mut p = ui.painter();
    p.icon(center, size, Icon::VerifiedBadge, Color::hex(0xc5f0c9));
}

#[derive(Clone)]
pub struct BioWord {
    pub text: String,
    pub uri: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub semibold: bool,
}

pub struct BioLayout {
    pub words: Vec<BioWord>,
    pub height: f32,
    pub line_h: f32,
}

/// Parses Spotify biography HTML into paragraphs of inline text/link segments.
pub fn parse_bio_blocks(html: &str) -> Vec<Vec<(String, Option<String>)>> {
    let mut runs: Vec<(String, Option<String>)> = Vec::new();
    let mut link: Option<String> = None;
    let mut i = 0usize;
    let mut plain = String::new();
    while i < html.len() {
        let rest = &html[i..];
        if rest.starts_with("<a ") || rest.starts_with("<a>") {
            if !plain.is_empty() {
                runs.push((decode_entities(&plain), link.take()));
                plain.clear();
            }
            let Some(end) = rest.find('>') else {
                break;
            };
            let tag = &rest[..end];
            let href = tag.find("href=\"").and_then(|p| {
                let after = &tag[p + 6..];
                after.find('"').map(|e| after[..e].to_string())
            });
            link = href;
            i += end + 1;
        } else if rest.starts_with("</a>") {
            if !plain.is_empty() {
                runs.push((decode_entities(&plain), link.take()));
                plain.clear();
            }
            link = None;
            i += 4;
        } else if rest.starts_with('<') {
            if let Some(end) = rest.find('>') {
                i += end + 1;
            } else {
                break;
            }
        } else {
            let next = rest.find('<').unwrap_or(rest.len());
            plain.push_str(&rest[..next]);
            i += next;
        }
    }
    if !plain.is_empty() {
        runs.push((decode_entities(&plain), link));
    } else if let Some(u) = link {
        // Nothing after an unclosed link tag.
        let _ = u;
    }
    let mut blocks: Vec<Vec<(String, Option<String>)>> = Vec::new();
    let mut cur: Vec<(String, Option<String>)> = Vec::new();
    for (text, uri) in runs {
        let mut parts = text.split('\n').peekable();
        while let Some(part) = parts.next() {
            let clean = part.trim_end_matches('\r');
            if !clean.is_empty() {
                if let Some(last) = cur.last_mut().filter(|(_, u)| *u == uri) {
                    last.0.push_str(clean);
                } else {
                    cur.push((clean.to_string(), uri.clone()));
                }
            }
            if parts.peek().is_some() && !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
        }
    }
    if !cur.is_empty() {
        blocks.push(cur);
    }
    blocks
}

/// Lays out biography HTML with bold clickable inline links.
pub fn bio_layout(ui: &mut Ui, html: &str, width: f32) -> BioLayout {
    let size = 14.;
    let line_h = size * 1.42;
    let para_gap = size * 0.62;
    let space_w = ui.ctx.measure(" ", size, Weight::Regular).x.max(3.2);
    let blocks = parse_bio_blocks(html);
    let mut words = Vec::new();
    let mut y = 0f32;
    let mut first_block = true;
    let width = width.max(40.);
    for block in blocks {
        if !first_block {
            y += para_gap;
        }
        first_block = false;
        let mut tokens: Vec<(String, Option<String>, bool)> = Vec::new();
        let mut space = false;
        for (text, uri) in &block {
            let mut word = String::new();
            for ch in text.chars() {
                if ch.is_whitespace() {
                    if !word.is_empty() {
                        tokens.push((std::mem::take(&mut word), uri.clone(), space));
                    }
                    space = true;
                } else {
                    word.push(ch);
                }
            }
            if !word.is_empty() {
                tokens.push((word, uri.clone(), space));
                space = false;
            }
        }
        let mut x = 0f32;
        let mut line_has = false;
        for (word, uri, space_before) in tokens {
            let semibold = uri.is_some();
            let weight = if semibold {
                Weight::Semibold
            } else {
                Weight::Regular
            };
            let ww = ui.ctx.measure(&word, size, weight).x;
            let sp = if space_before && line_has {
                space_w
            } else {
                0.
            };
            if line_has && x + sp + ww > width {
                y += line_h;
                x = 0.;
            } else if line_has {
                x += sp;
            }
            words.push(BioWord {
                text: word,
                uri: uri.filter(|u| u.starts_with("spotify:") || u.starts_with("http")),
                x,
                y,
                width: ww,
                semibold,
            });
            x += ww;
            line_has = true;
        }
        if line_has {
            y += line_h;
        }
    }
    BioLayout {
        words,
        height: y.max(line_h),
        line_h,
    }
}

/// Draws a biography layout at `origin`. Returns a clicked link URI, if any.
pub fn draw_bio(
    ui: &mut Ui,
    id: Id,
    origin: Vec2,
    layout: &BioLayout,
    base: Color,
) -> Option<String> {
    let size = 14.;
    let mut clicked = None;
    for (i, w) in layout.words.iter().enumerate() {
        let style = TextStyle::new(size).weight(if w.semibold {
            Weight::Semibold
        } else {
            Weight::Regular
        });
        let l = ui.layout_text(&w.text, &style);
        let pos = vec2((origin.x + w.x).round(), (origin.y + w.y).round());
        if let Some(uri) = &w.uri {
            let a = rect(
                origin.x + w.x,
                origin.y + w.y,
                w.width.max(2.),
                layout.line_h,
            );
            let (r, h) = hit(ui, id.with(("bio-link", i)), a, &w.text);
            let c = WHITE.lerp(accent_color(), h);
            ui.painter().text(pos, &l, c);
            if h > 0.01 {
                let y = origin.y + w.y + size * 1.16;
                ui.painter().line(
                    vec2(a.left(), y),
                    vec2(a.left() + a.width(), y),
                    1.2,
                    accent_color().fade(h.min(1.)),
                );
            }
            if r.clicked() {
                clicked = Some(uri.clone());
            }
        } else {
            ui.painter().text(pos, &l, base);
        }
    }
    clicked
}

/// The middle of a cover that is a disc: its grooves, its label and its hole.
pub fn hole(p: &mut rust_glass::Painter, a: Rect) {
    let c = a.center();
    let ring = |k: f32| Rect::from_center_size(c, a.size() * k);
    if a.width() > 90. {
        for k in [0.92, 0.8, 0.66, 0.52] {
            p.stroke(ring(k), Corner::Capsule, 1., Color::black(0.16));
        }
    }
    p.fill(ring(0.3), Corner::Capsule, Color::black(0.34));
    p.stroke(ring(0.3), Corner::Capsule, 1., Color::white(0.2));
    p.fill(ring(0.09), Corner::Capsule, Color::hex(0x0c0a14));
}
pub fn title(ui: &mut Ui, s: &str) {
    let a = row(ui, 48.);
    let s = &look::cased(s);
    text(ui, a, s, 33., Weight::Bold, text_color())
}
pub fn heading(ui: &mut Ui, s: &str) {
    let a = row(ui, 35.);
    sift::shine(ui, a, s);
    let s = &look::cased(s);
    text(ui, a, s, 22., Weight::Bold, text_color())
}
pub fn para(ui: &mut Ui, s: &str) {
    if !s.is_empty() {
        ui.styled_text(
            s,
            TextStyle::new(14.).wrap(ui.available_width()),
            muted_color(),
        );
    }
}
pub fn hit(ui: &mut Ui, key: impl Hash, a: Rect, label: &str) -> (Response, f32) {
    let id = ui.make_id(key);
    let r = ui.interact(id, a, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer
    }
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Button, a) {
        n.label(label);
    }
    let t = ui
        .ctx
        .animate_bool(id.with("hover"), r.hovered, Tuning::SNAP);
    ui.focus_ring(id, a, 12.);
    (r, t)
}
/// Something of the kit in its place, with the name that is written beside it.
pub fn named<R>(ui: &mut Ui, key: impl Hash, label: &str, a: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let from = ui.ctx.access_nodes().len();
    let out = ui.in_rect(key, a, add);
    ui.ctx.access_label_since(from, label);
    out
}
pub fn press(ui: &mut Ui, r: &Response) -> f32 {
    ui.ctx
        .animate_bool(r.id.with("down"), r.held, Tuning::PRESS)
}
pub fn surface(ui: &mut Ui, a: Rect, r: f32, t: f32) {
    // On a phone, what has corners has them softer.
    let r = if look::phone() && r >= 10. { (r * 1.4).min(a.height().min(a.width()) * 0.5) } else { r };
    let theme = css::active();
    let op = theme.surface_opacity.unwrap_or(1.0);
    let top = theme
        .surface_bg
        .unwrap_or_else(|| Color::white(0.105 + t * 0.082))
        .fade(op);
    let bottom = theme
        .surface_bg_bottom
        .or(theme.surface_bg)
        .unwrap_or_else(|| Color::white(0.05 + t * 0.07))
        .fade(op);
    let border = theme
        .surface_border
        .unwrap_or_else(|| Color::white(0.105 + t * 0.10))
        .fade(op);
    let mut p = ui.painter();
    p.gradient(a, r, top, bottom, vec2(0.4, 1.));
    if theme.surface_border.is_some() {
        p.stroke(a, r, 1., border)
    } else {
        // The light comes from above, as on the panels.
        p.stroke_gradient(a, r, 1., Color::white(0.3 + t * 0.16).fade(op), Color::white(0.06 + t * 0.05).fade(op))
    }
}
/// An icon, or the logo of both services in its colors where it stands for the two together.
pub fn glyph(ui: &mut Ui, at: Vec2, size: f32, i: Icon, c: Color) {
    if i == Icon::Both {
        let base = ui.opacity;
        ui.opacity *= c.a;
        brand::mark(ui, at, global_search::On::Both, size);
        ui.opacity = base;
    } else {
        ui.painter().icon(at, size, i, c);
    }
}
pub fn icon(ui: &mut Ui, key: impl Hash, a: Rect, i: Icon, label: &str, on: bool) -> bool {
    let (r, h) = hit(ui, key, a, label);
    let d = press(ui, &r);
    let t = ui.ctx.animate_bool(r.id.with("on"), on, Tuning::SMOOTH);
    let b = a.shrink(d * 2.);
    let theme = css::active();
    let acc = accent_color();
    let txt = text_color();
    let mut_c = theme.icon_color.unwrap_or_else(muted_color);
    let c = if i == Icon::Heart { PINK } else { acc };
    let mode = matches!(i, Icon::Shuffle | Icon::ShuffleMagic | Icon::Repeat | Icon::RepeatOne);
    let c = if mode { Color::hex(GREEN) } else { c };
    // Grows a little and springs back when it turns on or changes.
    let pop = if mode { ui.ctx.animate_bool(r.id.with(("pop", i.name())), on, Tuning::BOUNCY) } else { 0. };
    let mut p = ui.painter();
    if mode {
        p.fill(b, Corner::Capsule, Color::white(h * 0.1));
        // A dot under the ones that are on, as Spotify's.
        let dot = Rect::from_center_size(vec2(a.center().x, a.bottom() - 1.5), vec2(4., 4.) * t.clamp(0., 1.));
        p.fill(dot, Corner::Capsule, Color::hex(GREEN).fade(t.clamp(0., 1.)));
    } else if let Some(hbg) = theme.icon_hover_bg {
        p.fill(b, Corner::Capsule, hbg.fade((h * 0.6 + t * 0.55).min(1.0)));
    } else {
        p.fill(b, Corner::Capsule, Color::white(h * 0.115 + t * 0.065));
    }
    let side = b.width().min(b.height());
    // Keep toolbar glyphs on the same raster and pixel grid throughout the press.
    let size = match i {
        Icon::TrackDetails
        | Icon::Lyrics
        | Icon::MusicQueue
        | Icon::Connect
        | Icon::ArrowsOut
        | Icon::ArrowsIn => {
            if a.width() >= 37. {
                22.
            } else {
                20.
            }
        }
        Icon::Volume | Icon::VolumeLow | Icon::VolumeX => 22.,
        _ if mode => side.min(40.) * (if i == Icon::ShuffleMagic { 0.68 } else { 0.6 } + 0.025 * h + 0.05 * pop),
        _ => side * (0.56 + 0.035 * h),
    };
    drop(p);
    glyph(ui, a.center(), size, i, mut_c.lerp(txt, h).lerp(c, t));
    if r.hovered && !label.is_empty() {
        tooltip(ui.ctx, r.id, r.rect, label)
    }
    r.clicked()
}
pub fn play(ui: &mut Ui, key: impl Hash, a: Rect, on: bool, loading: bool) -> bool {
    let (r, h) = hit(ui, key, a, if on { tr("Pause") } else { tr("Play") });
    let d = press(ui, &r);
    let t = ui.ctx.animate_bool(r.id.with("play"), on, Tuning::PRESS);
    let b = a.expand(1.45 * h - 2.8 * d);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let top = theme
        .play_bg
        .or(theme.button_active_bg)
        .unwrap_or_else(text_color)
        .fade(op);
    let bottom = theme
        .play_bg_bottom
        .or(theme.play_bg)
        .or(theme.button_active_bg_bottom)
        .or(theme.button_active_bg)
        .unwrap_or_else(|| WHITE.lerp(accent_color(), 0.55))
        .fade(op);
    let fg = theme
        .play_color
        .or(theme.button_active_color)
        .unwrap_or_else(ink_color)
        .fade(op);
    let mut p = ui.painter();
    p.shadow(b, Corner::Capsule, 12., Color::black(0.28 * op));
    p.gradient(b, Corner::Capsule, top, bottom, vec2(0.25, 1.));
    if !loading {
        for (i, k) in [(Icon::Pause, t), (Icon::Play, 1. - t)] {
            if k > 0.01 {
                p.icon(
                    a.center(),
                    b.width() * 0.55 * (0.6 + k * 0.4),
                    i,
                    fg.fade(k.min(1.)),
                )
            }
        }
    } else {
        ui.in_rect(r.id.with("wait"), a.shrink(a.width() * 0.24), |ui| {
            ui.add(Spinner::new().size(a.width() * 0.52).color(fg));
        });
    }
    r.clicked()
}
pub fn pill(ui: &mut Ui, key: impl Hash, a: Rect, s: &str, i: Option<Icon>, on: bool) -> bool {
    let (r, h) = hit(ui, key, a, s);
    let d = press(ui, &r);
    let t = ui.ctx.animate_bool(r.id.with("sel"), on, Tuning::SNAP);
    let b = a.shrink(1.7 * d - 0.7 * h);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let fg_normal = theme.button_color.unwrap_or_else(text_color);
    let fg_active = theme.button_active_color.unwrap_or_else(ink_color);
    let c = fg_normal.lerp(fg_active, t).fade(op);
    let base_top = theme
        .button_bg
        .unwrap_or_else(|| Color::white(0.13 + h * 0.1));
    let base_bottom = theme
        .button_bg_bottom
        .or(theme.button_bg)
        .unwrap_or_else(|| Color::white(0.065 + h * 0.08));
    let (norm_top, norm_bottom) = if let Some(hov) = theme.button_hover_bg {
        (base_top.lerp(hov, h), base_bottom.lerp(hov, h))
    } else if theme.button_bg.is_some() {
        (
            base_top.lerp(Color::white(base_top.a), h * 0.18),
            base_bottom.lerp(Color::white(base_bottom.a), h * 0.18),
        )
    } else {
        (base_top, base_bottom)
    };
    let act_top = theme.button_active_bg.unwrap_or_else(text_color);
    let act_bottom = theme
        .button_active_bg_bottom
        .or(theme.button_active_bg)
        .unwrap_or_else(|| WHITE.lerp(accent_color(), 0.6));
    let border = theme
        .button_border
        .unwrap_or_else(|| Color::white(0.13 + h * 0.09))
        .fade(op);
    let mut p = ui.painter();
    p.gradient(
        b,
        Corner::Capsule,
        norm_top.lerp(act_top, t).fade(op),
        norm_bottom.lerp(act_bottom, t).fade(op),
        vec2(0.1, 1.),
    );
    p.stroke(b, Corner::Capsule, 1., border);
    let mut label = b.shrink2(vec2(8., 0.));
    if let Some(i) = i {
        let width = ui
            .ctx
            .measure(s, 14., Weight::Semibold)
            .x
            .min(b.width() - 43.);
        ui.painter().icon(
            vec2(b.center().x - width * 0.5 - 5., b.center().y),
            18.,
            i,
            c,
        );
        label.min.x += 23.;
    }
    center(ui, label, s, 14., Weight::Semibold, c);
    r.clicked()
}
pub fn action(ui: &mut Ui, label: &str, i: Icon, primary: bool) -> bool {
    let w = ui.ctx.measure(label, 14., Weight::Semibold).x + 51.;
    let a = ui.allocate(vec2(w, 36.));
    pill(ui, label, a, label, Some(i), primary)
}
pub fn empty(ui: &mut Ui, i: Icon, s: &str, detail: &str) {
    let a = row(ui, 144.);
    ui.painter()
        .icon(a.center() - vec2(0., 38.), 32., i, accent_color());
    center(ui, a, s, 19., Weight::Semibold, text_color());
    center(
        ui,
        a.translate(vec2(0., 30.)),
        detail,
        14.,
        Weight::Regular,
        muted_color(),
    )
}
pub fn spinner(ui: &mut Ui, mid: Vec2, alpha: f32) {
    sized_spinner(ui, mid, alpha, 16.);
}
pub fn sized_spinner(ui: &mut Ui, mid: Vec2, alpha: f32, radius: f32) {
    let time = ui.ctx.time as f32;
    let (tail, head) = (look::second().fade(alpha), accent_color().lerp(WHITE, 0.35).fade(alpha));
    rust_glass::widgets::progress::comet(&mut ui.painter(), mid, radius, (radius * 0.2).max(2.), time, tail, head);
    ui.ctx.request_repaint();
}
struct ImageEntry {
    id: ImageId,
    bytes: usize,
    avg: u32,
    born: f64,
    seen: u64,
    aspect: f32,
    blur: ImageId,
}
// Base RGBA surfaces, before GPU mipmaps. Keep visible covers through transitions.
const PHONE: bool = cfg!(target_os = "android");
const ART_BUDGET: usize = if PHONE { 72 } else { 160 } * 1024 * 1024;
const MOST_ART: usize = if PHONE { 220 } else { 480 };
const MAX_PENDING_ART: usize = if PHONE { 16 } else { 48 };

/// A decoded cover: size, pixels, main color and its blurred version.
pub type Picture = Option<(u32, u32, Vec<u8>, u32, Vec<u8>)>;

#[derive(Default)]
pub struct Art {
    images: HashMap<String, ImageEntry>,
    bytes: usize,
    pending: HashSet<String>,
    failed: HashMap<String, f64>,
    wall: Option<ImageId>,
    previous: Option<ImageId>,
    since: f64,
}
impl Art {
    fn reserve(&mut self, url: &str, now: f64, avatar: bool) -> bool {
        !url.is_empty()
            && self.pending.len() < MAX_PENDING_ART + usize::from(avatar)
            && !self.images.contains_key(url)
            && !self.pending.contains(url)
            && self.failed.get(url).is_none_or(|t| now - t > 60.)
            && self.pending.insert(url.to_owned())
    }

    pub fn preload_avatar(&mut self, jobs: &Jobs, art: &ImageSet, now: f64) {
        if let Some(url) = art.pick(80).filter(|url| self.reserve(url, now, true)) {
            jobs.image(url, true);
        }
    }

    pub fn lookup(&mut self, ctx: &Context, jobs: &Jobs, url: String) -> Option<(ImageId, f64, f32)> {
        if let Some(e) = self.images.get_mut(&url) {
            e.seen = ctx.frame;
            return Some((e.id, e.born, e.aspect));
        }
        // What goes by in a hurry isn't seen: it's brought where it stops.
        if !ctx.rush && self.reserve(&url, ctx.time, false) {
            jobs.image(url, false);
        }
        None
    }

    /// It asked for this cover and still waits for it.
    pub fn wants(&self, url: &str) -> bool {
        self.pending.contains(url)
    }

    pub fn idle(&self) -> bool {
        self.pending.is_empty()
    }
    pub fn clear(&mut self, ctx: &mut Context) {
        for (_, e) in self.images.drain() {
            ctx.remove_image(e.id);
            ctx.remove_image(e.blur)
        }
        *self = Self::default();
    }
    pub fn trim(&mut self, ctx: &mut Context) {
        while self.bytes > ART_BUDGET || self.images.len() > MOST_ART {
            let Some(key) = self
                .images
                .iter()
                .filter(|(_, e)| {
                    ctx.frame.saturating_sub(e.seen) > 1
                        && Some(e.blur) != self.wall
                        && Some(e.blur) != self.previous
                })
                .min_by_key(|(_, e)| e.seen)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            let e = self.images.remove(&key).unwrap();
            self.bytes -= e.bytes;
            ctx.remove_image(e.id);
            ctx.remove_image(e.blur);
        }
    }
    pub fn insert(
        &mut self,
        ctx: &mut Context,
        u: String,
        data: Picture,
    ) {
        self.pending.remove(&u);
        if let Some((w, h, bytes, avg, backdrop)) = data {
            if self.images.contains_key(&u) {
                return;
            }
            self.failed.remove(&u);
            let size = bytes.len() + backdrop.len();
            self.bytes += size;
            self.images.insert(
                u,
                ImageEntry {
                    bytes: size,
                    blur: ctx.add_image(80, 80, backdrop),
                    id: ctx.add_image(w, h, bytes),
                    avg,
                    born: ctx.time,
                    seen: ctx.frame,
                    aspect: w as f32 / h as f32,
                },
            );
            self.trim(ctx);
            ctx.request_repaint()
        } else {
            self.failed.retain(|_, t| ctx.time - *t <= 60.);
            self.failed.insert(u, ctx.time);
        }
    }
    pub fn wallpaper(&mut self, ctx: &mut Context, art: Option<&ImageSet>, g: ImageId, color: u32) {
        // Until the video is there, and in the songs without one, the cover stands in.
        let back = look::style().back;
        self.backdrop(ctx, art, g, color, if back == style::FILM_BACK { 0 } else { back }, 1.)
    }
    /// The same with its own kind of background and darkness, for the small windows.
    pub fn backdrop(&mut self, ctx: &mut Context, art: Option<&ImageSet>, g: ImageId, color: u32, back: usize, dark: f32) {
        let id = art.and_then(|art| {
            art.sources.iter().find_map(|s| {
                self.images.get_mut(&s.url).map(|e| {
                    e.seen = ctx.frame;
                    e.blur
                })
            })
        });
        let next = if art.is_none() {
            None
        } else {
            id.or(self.wall)
        };
        if next != self.wall {
            self.previous = self.wall;
            self.wall = next;
            self.since = ctx.time
        }
        let t = if ctx.theme.reduce_motion {
            1.
        } else {
            ((ctx.time - self.since) * 2.1).clamp(0., 1.) as f32
        };
        if t < 1. {
            ctx.request_repaint()
        } else {
            self.previous = None
        }
        let theme = css::active();
        let solid_custom_bg = theme.has_custom_bg()
            && theme.bg_top.map_or(true, |c| c.a >= 0.99)
            && theme.bg_bottom.map_or(true, |c| c.a >= 0.99);
        let wall_alpha = match theme.wallpaper_opacity {
            Some(op) => op.clamp(0., 1.),
            None if solid_custom_bg => 0.,
            None if back >= 2 => 0.,
            None => 1.,
        };
        if theme.has_custom_bg()
            || self.wall.is_none()
            || (self.previous.is_none() && t < 1.)
            || wall_alpha < 0.999
        {
            if back >= 2 && !theme.has_custom_bg() {
                plain_back(ctx, g, back, color)
            } else {
                background(ctx, g, color)
            }
        }
        let s = ctx.screen;
        let mut p = ctx.background();
        let uv = rect(0.03, 0.06, 0.94, 0.88);
        if wall_alpha > 0.001 {
            if let Some(old) = self.previous {
                let c = Color::white((if self.wall.is_none() { 1. - t } else { 1. }) * wall_alpha);
                if back == 1 {
                    p.flow(s, old, c, look::pulse().time, 1.)
                } else {
                    p.image(s, 0., old, uv, c)
                }
            }
            if let Some(new) = self.wall {
                let c = Color::white(t * t * (3. - 2. * t) * wall_alpha);
                if back == 1 {
                    p.flow(s, new, c, look::pulse().time, 1.)
                } else {
                    p.image(s, 0., new, uv, c)
                }
            }
            if self.wall.is_some() || self.previous.is_some() {
                let ov = theme.bg_overlay_opacity.unwrap_or_else(look::veil) * dark;
                p.gradient(
                    s,
                    0.,
                    Color::hex(0x080714).fade(0.48 * wall_alpha * ov),
                    Color::hex(0x080714).fade(0.75 * wall_alpha * ov),
                    vec2(-0.14, 1.),
                )
            }
        }
    }
    /// The picture of a cover, if it's here.
    pub fn picture(&mut self, art: &ImageSet) -> Option<ImageId> {
        let here = art.sources.iter().filter(|s| self.images.contains_key(&s.url));
        let url = &here.max_by_key(|s| s.width)?.url;
        self.images.get(url).map(|e| e.id)
    }
    pub fn color(&self, art: &ImageSet) -> Option<u32> {
        art.sources
            .iter()
            .find_map(|s| self.images.get(&s.url).map(|i| i.avg))
    }
}
impl Desk {
    pub fn cover(&mut self, ui: &mut Ui, a: Rect, art: &ImageSet, round: bool, fallback: Icon) {
        self.cover_ex(ui, a, art, round, fallback, false, 1., 0.)
    }

    /// Cover art drawn without UV cropping (used for flip/squash transitions)
    /// with an optional darkening shade.
    pub fn cover_squashed(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        art: &ImageSet,
        round: bool,
        fallback: Icon,
        alpha_mul: f32,
        shade: f32,
    ) {
        self.cover_ex(ui, a, art, round, fallback, true, alpha_mul, shade)
    }

    /// Fits the whole image inside `area` preserving its real aspect ratio,
    /// with sharp square corners and no shadow (black letterbox bars show
    /// around it). Used by the artist gallery.
    pub fn cover_plain(&mut self, ui: &mut Ui, area: Rect, art: &ImageSet, fallback: Icon) {
        if !ui.clip.intersects(&area) || area.width() < 2. || area.height() < 2. {
            return;
        }
        let url = art.pick(if area.width() > 230. { 640 } else { 250 });
        let loaded = url.and_then(|url| self.art.lookup(ui.ctx, &self.jobs, url));
        let alpha = if ui.ctx.theme.reduce_motion {
            1.
        } else {
            loaded.map_or(0., |(_, born, _)| {
                ((ui.ctx.time - born) * 5.5).clamp(0., 1.) as f32
            })
        };
        if loaded.is_some() && alpha < 1. {
            ui.ctx.request_repaint();
        }
        let mut p = ui.painter();
        match loaded {
            Some((id, _, aspect)) => {
                let aspect = aspect.max(0.01);
                let target = area.width() / area.height();
                let size = if aspect > target {
                    vec2(area.width(), area.width() / aspect)
                } else {
                    vec2(area.height() * aspect, area.height())
                };
                let r = Rect::from_center_size(area.center(), size);
                p.image(r, 0., id, rect(0., 0., 1., 1.), WHITE.fade(alpha));
            }
            None => {
                p.icon(
                    area.center(),
                    area.height().min(200.) * 0.4,
                    fallback,
                    WHITE.fade(0.8),
                );
            }
        }
    }

    pub fn cover_ex(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        art: &ImageSet,
        round: bool,
        fallback: Icon,
        full_uv: bool,
        alpha_mul: f32,
        shade: f32,
    ) {
        if !ui.clip.intersects(&a) || a.width() < 0.5 || a.height() < 0.5 {
            return;
        }
        let (corner, disc) = if round {
            (Corner::Capsule, false)
        } else {
            look::cover_shape(a.width(), (a.width() * 0.17).min(42.))
        };
        let big = a.width() > 90.;
        let url = art.pick(if a.width() > 230. {
            520
        } else if big {
            250
        } else {
            80
        });
        let target_loaded = url
            .as_ref()
            .is_some_and(|u| self.art.images.contains_key(u));
        let mut loaded = url
            .as_ref()
            .and_then(|u| self.art.lookup(ui.ctx, &self.jobs, u.clone()));
        let mut instant = false;
        if target_loaded {
            instant = art.sources.iter().any(|s| {
                url.as_ref().is_some_and(|u| &s.url != u) && self.art.images.contains_key(&s.url)
            });
        } else {
            let mut best: Option<(String, u32)> = None;
            for s in &art.sources {
                if self.art.images.contains_key(&s.url) {
                    let w = s.width.or(s.height).unwrap_or(0);
                    if best.as_ref().is_none_or(|(_, bw)| w > *bw) {
                        best = Some((s.url.clone(), w));
                    }
                }
            }
            if let Some((u, _)) = best {
                if let Some(entry) = self.art.lookup(ui.ctx, &self.jobs, u) {
                    loaded = Some(entry);
                    instant = true;
                }
            }
        }
        let alpha = (if ui.ctx.theme.reduce_motion || instant {
            1.
        } else {
            loaded.map_or(0., |(_, born, _)| {
                ((ui.ctx.time - born) * 5.5).clamp(0., 1.) as f32
            })
        }) * alpha_mul;
        if loaded.is_some() && alpha < 1. && alpha_mul >= 1. && !instant {
            ui.ctx.request_repaint()
        }
        let mut p = ui.painter();
        if big && shade < 0.05 {
            p.shadow(a, corner, 19., Color::black(0.38))
        }
        if loaded.is_none() || (!instant && alpha < 1.) {
            let (hi, lo) = if fallback == Icon::Heart {
                (0x6439ed, 0xe7beff)
            } else {
                (0x50496d, 0x211e32)
            };
            p.gradient(a, corner, Color::hex(hi), Color::hex(lo), vec2(0.65, 1.));
            p.icon(
                a.center(),
                (a.width().min(a.height()) * 0.44).max(4.),
                fallback,
                WHITE.fade((1. - alpha).max(0.)),
            )
        }
        if let Some((id, _, aspect)) = loaded {
            let aspect = aspect.max(0.01);
            let target = (a.width() / a.height().max(1.)).max(0.01);
            let (ux, uy, uw, uh) = if full_uv {
                (0., 0., 1., 1.)
            } else if aspect > target {
                let w = target / aspect;
                ((1. - w) * 0.5, 0., w, 1.)
            } else {
                let h = aspect / target;
                (0., (1. - h) * 0.5, 1., h)
            };
            p.image(
                a,
                corner,
                id,
                rect(ux, uy, uw, uh),
                WHITE.fade(alpha.min(1.)),
            )
        }
        if shade > 0.001 {
            p.fill(a, corner, Color::black(shade));
        }
        p.stroke(a, corner, 1., Color::white(0.12));
        if disc && a.width() > 28. {
            hole(&mut p, a);
        }
    }

    /// Floating artwork used by shared-element page transitions. Prefers the
    /// largest already loaded source so the card never flashes its fallback.
    pub fn morph_cover(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        art: &ImageSet,
        round: bool,
        fallback: Icon,
        alpha: f32,
    ) {
        if !ui.clip.intersects(&a) || a.width() < 0.5 {
            return;
        }
        let corner = if round {
            Corner::Capsule
        } else {
            look::cover_shape(a.width(), (a.width() * 0.17).min(42.)).0
        };
        let target_url = art.pick(if a.width() > 230. {
            520
        } else if a.width() > 90. {
            250
        } else {
            80
        });
        let mut loaded = target_url
            .as_ref()
            .and_then(|u| self.art.lookup(ui.ctx, &self.jobs, u.clone()))
            .map(|(id, _, aspect)| (id, aspect));
        if loaded.is_none() {
            let mut best: Option<(String, u32)> = None;
            for s in &art.sources {
                if self.art.images.contains_key(&s.url) {
                    let w = s.width.or(s.height).unwrap_or(0);
                    if best.as_ref().is_none_or(|(_, bw)| w > *bw) {
                        best = Some((s.url.clone(), w));
                    }
                }
            }
            if let Some((u, _)) = best {
                loaded = self
                    .art
                    .lookup(ui.ctx, &self.jobs, u)
                    .map(|(id, _, aspect)| (id, aspect));
            }
        }
        let mut p = ui.painter();
        if a.width() > 90. {
            p.shadow(a, corner, 19., Color::black(0.38 * alpha));
        }
        if let Some((id, aspect)) = loaded {
            let aspect = aspect.max(0.01);
            let target = (a.width() / a.height().max(1.)).max(0.01);
            let (ux, uy, uw, uh) = if aspect > target {
                let w = target / aspect;
                ((1. - w) * 0.5, 0., w, 1.)
            } else {
                let h = aspect / target;
                (0., (1. - h) * 0.5, 1., h)
            };
            p.image(
                a,
                corner,
                id,
                rect(ux, uy, uw, uh),
                WHITE.fade(alpha.min(1.)),
            );
        } else {
            let (hi, lo) = if fallback == Icon::Heart {
                (0x6439ed, 0xe7beff)
            } else {
                (0x50496d, 0x211e32)
            };
            p.gradient(a, corner, Color::hex(hi), Color::hex(lo), vec2(0.65, 1.));
            p.icon(
                a.center(),
                (a.width().min(a.height()) * 0.44).max(4.),
                fallback,
                WHITE.fade(alpha),
            );
        }
        p.stroke(a, corner, 1., Color::white(0.12 * alpha));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_photo_has_one_extra_slot_and_is_deduplicated() {
        let mut art = Art::default();
        for i in 0..MAX_PENDING_ART {
            assert!(art.reserve(&i.to_string(), 0., false));
        }
        assert!(!art.reserve("cover", 0., false));
        assert!(art.reserve("avatar", 0., true));
        assert!(!art.reserve("other", 0., true));
        art.pending.clear();
        assert!(art.reserve("avatar", 0., true));
        assert!(!art.reserve("avatar", 0., false));
        assert!(!art.reserve("avatar", 0., true));
        let mut ctx = Context::new();
        art.insert(
            &mut ctx,
            "avatar".into(),
            Some((1, 1, vec![0; 4], 0, vec![0; 80 * 80 * 4])),
        );
        assert!(!art.reserve("avatar", 1., true));
    }

    #[test]
    fn artwork_trim_keeps_visible_and_wallpaper() {
        let mut ctx = Context::new();
        let mut art = Art::default();
        for key in ["wall", "old", "visible"] {
            let image = (1, 1, vec![0; 4], 0, vec![0; 80 * 80 * 4]);
            art.insert(&mut ctx, key.into(), Some(image));
        }
        art.wall = Some(art.images["wall"].blur);
        ctx.frame += 3;
        art.images.get_mut("visible").unwrap().seen = ctx.frame - 1;
        art.images.get_mut("old").unwrap().bytes += ART_BUDGET;
        art.bytes += ART_BUDGET;
        art.trim(&mut ctx);
        assert_eq!(art.images.len(), 2);
        assert!(!art.images.contains_key("old"));
        assert_eq!(art.bytes, (4 + 80 * 80 * 4) * 2);
        art.clear(&mut ctx);
        assert_eq!(art.bytes, 0);
        assert!(art.images.is_empty() && art.wall.is_none());
    }

    #[test]
    fn parses_bio_links_paragraphs_and_entities() {
        let html = "Hello &#34;world&#34;.\n\nWith <a href=\"spotify:artist:a1\" data-name=\"A\">Artist One</a> and more.\n\nEnd.";
        let blocks = parse_bio_blocks(html);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0][0].0, "Hello \"world\".");
        assert_eq!(blocks[1].len(), 3);
        assert_eq!(blocks[1][0].0, "With ");
        assert_eq!(
            blocks[1][1],
            (
                "Artist One".to_string(),
                Some("spotify:artist:a1".to_string())
            )
        );
        assert_eq!(blocks[1][2].0, " and more.");
        assert_eq!(blocks[2][0].0, "End.");
    }
}

/// A bar in the place of something on its way, with a light passing over it. All of them
/// share the light, so a page of these moves as one.
pub fn skeleton(ui: &mut Ui, a: Rect, corner: f32) {
    if !ui.clip.intersects(&a) {
        return;
    }
    ui.painter().fill(a, corner, Color::white(0.065));
    if ui.ctx.theme.reduce_motion {
        return;
    }
    let screen = ui.ctx.screen;
    let across = screen.width() + 620.;
    let x = screen.left() - 310. + (ui.ctx.time * 0.62).fract() as f32 * across;
    // Leans a little, as light would.
    let x = x - (a.center().y - screen.top()) * 0.22;
    let light = rect(x - 150., a.top(), 300., a.height());
    if light.right() > a.left() && light.left() < a.right() {
        let mask = ui.painter().add_mask(a, corner, false, Default::default());
        let (l, r) = (sub(light, 0., 0., 150., a.height()), sub(light, 150., 0., 150., a.height()));
        ui.painter().with_mask(mask, |p| {
            // With a little of the colour that's worn.
            let ink = accent_color().lerp(WHITE, 0.55).fade(0.1);
            p.gradient(l, 0., ink.fade(0.), ink, vec2(1., 0.));
            p.gradient(r, 0., ink, ink.fade(0.), vec2(1., 0.));
        });
    }
    ui.ctx.request_repaint();
}

/// "12 canciones".
pub fn songs(n: impl TryInto<u64>) -> String {
    let n = n.try_into().unwrap_or(0);
    match i18n::current() {
        Language::Spanish => format!("{n} {}", if n == 1 { "canción" } else { "canciones" }),
        Language::English => format!("{n} {}", if n == 1 { "song" } else { "songs" }),
        Language::German => format!("{n} Titel"),
        // One, a few, or many.
        other => {
            let few = matches!(n % 10, 2..=4) && !matches!(n % 100, 12..=14);
            let words = if other == Language::Polish { ["utwór", "utwory", "utworów"] } else { ["трек", "трека", "треков"] };
            let one = if other == Language::Polish { n == 1 } else { n % 10 == 1 && n % 100 != 11 };
            format!("{n} {}", words[if one { 0 } else if few { 1 } else { 2 }])
        }
    }
}
