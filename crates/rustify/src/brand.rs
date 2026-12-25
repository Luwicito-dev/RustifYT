//! The app's logo and those of the two services, drawn at the very size they're shown, so
//! that they're sharp at any of them.
use super::*;
use crate::global_search::On;

/// The colors of the logo all over it, from its upper left corner.
const COLORS: [[u32; 9]; 9] = [
    [0x0e978b, 0x2ba791, 0x46b696, 0x59c195, 0x5fc58b, 0x6bbe77, 0x8fac5b, 0xbb903c, 0xe66e1d],
    [0x069a7e, 0x1bab7f, 0x32bc82, 0x49cf86, 0x5bd97b, 0x91d261, 0xc4b04b, 0xd27c3b, 0xdf482b],
    [0x019e72, 0x0db170, 0x1fc672, 0x3fd773, 0x77e063, 0xcedb47, 0xf3b240, 0xe2663e, 0xd92938],
    [0x00a267, 0x11bc67, 0x2ed167, 0x60d85c, 0xa6d54d, 0xe8c240, 0xff9742, 0xf15445, 0xd61844],
    [0x00aa5e, 0x29c55d, 0x5ed656, 0x9ad24b, 0xd1bd43, 0xf69c43, 0xff6f49, 0xf43e4f, 0xd60f50],
    [0x0fb553, 0x48cb54, 0x9fd948, 0xd5c541, 0xf1a044, 0xfe764b, 0xff4c53, 0xed2557, 0xd40559],
    [0x3fc843, 0x87ce44, 0xe2cf3b, 0xfcb043, 0xff8755, 0xfe5a5a, 0xf6305b, 0xe3145e, 0xd00061],
    [0x92dc2a, 0xcacd34, 0xf6ba40, 0xfc9a5c, 0xfb7e73, 0xf65770, 0xe92967, 0xdb0a68, 0xcd0067],
    [0xf0ed0d, 0xfecb2c, 0xffaa4e, 0xfa906f, 0xf27a84, 0xe95a84, 0xde2f7c, 0xd40274, 0xc9006c],
];
/// Its bars: where each one is from the middle, and half of what it measures.
const BARS: [[f32; 3]; 5] = [[-0.264, 0.0459, 0.0745], [-0.134, 0.0469, 0.157], [0., 0.0508, 0.254], [0.134, 0.0469, 0.157], [0.264, 0.0459, 0.0745]];

type Ink = [f32; 3];
fn ink(c: u32) -> Ink {
    [(c >> 16) as f32, (c >> 8 & 255) as f32, (c & 255) as f32]
}
fn over(under: &mut Ink, top: Ink, much: f32) {
    let k = much.clamp(0., 1.);
    under.iter_mut().zip(top).for_each(|(u, t)| *u += (t - *u) * k);
}
fn soft(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn pixels(n: u32, of: impl Fn(f32, f32) -> (Ink, f32)) -> Vec<u8> {
    let at = |i: u32| (i as f32 + 0.5) / n as f32 - 0.5;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (c, a) = of(at(x), at(y));
            out.extend(c.map(|v| v.round() as u8));
            out.push((a.clamp(0., 1.) * 255.).round() as u8);
        }
    }
    out
}
/// Shows a drawing of `size`, which is made once for each number of pixels it takes.
fn show(ui: &mut Ui, c: Vec2, size: f32, key: impl std::hash::Hash, make: impl FnOnce(u32) -> Vec<u8>) {
    let n = ((size * ui.ctx.pixels_per_point).round() as u32).clamp(8, 512);
    let key = Id::new(("brand", key, n));
    let image = ui.ctx.try_get::<rust_glass::ImageId>(key).unwrap_or_else(|| {
        let id = ui.ctx.add_image(n, n, make(n));
        ui.ctx.set(key, id);
        id
    });
    // On whole pixels, or it would be blurred between them.
    let one = ui.ctx.pixels_per_point;
    let (side, half) = (n as f32 / one, n as f32 * 0.5);
    let at = vec2(((c.x * one - half).round()) / one, ((c.y * one - half).round()) / one);
    ui.painter().image(Rect::from_min_size(at, vec2(side, side)), 0., image, rect(0., 0., 1., 1.), WHITE);
}

pub fn logo(ui: &mut Ui, center: Vec2, size: f32) {
    show(ui, center, size, "app", drawing);
}
/// The same drawing as the icons in `assets`: see `the_icons_are_this_drawing`.
pub fn app_icon() -> rust_glass::WindowIcon {
    rust_glass::WindowIcon { width: 64, height: 64, rgba: drawing(64) }
}
/// A sound of five bars over a button where Spotify's green melts into YouTube Music's red.
fn drawing(n: u32) -> Vec<u8> {
    const R: f32 = 0.494;
    let px = n as f32;
    // Between four of the colors at each side, so that no step is seen.
    let weigh = |t: f32| {
        let u = ((t + 0.5) * 8.).clamp(0., 7.9999);
        let f = u.fract();
        (u as i32, [(-f + 2. * f * f - f * f * f) / 2., (2. - 5. * f * f + 3. * f * f * f) / 2., (f + 4. * f * f - 3. * f * f * f) / 2., (f * f * f - f * f) / 2.])
    };
    pixels(n, |x, y| {
        let ((i, wx), (j, wy)) = (weigh(x), weigh(y));
        let mut c = [0.; 3];
        for (b, wy) in wy.iter().enumerate() {
            for (a, wx) in wx.iter().enumerate() {
                let near = |i: i32, k: usize| (i + k as i32 - 1).clamp(0, 8) as usize;
                let k = ink(COLORS[near(j, b)][near(i, a)]);
                (0..3).for_each(|n| c[n] += k[n] * wx * wy);
            }
        }
        let mut c = c.map(|v| v.clamp(0., 255.));
        let far = x.hypot(y);
        let light = [255.; 3];
        // Its rim, and the thin reflection inside it, brighter on that side and on this.
        let side = (x + y).abs() / far.max(0.01) / std::f32::consts::SQRT_2;
        if n >= 40 {
            over(&mut c, light, 0.17 * (1. - ((far - 0.45) / 0.012).abs()).max(0.) * soft(0.2, 0.9, side));
            over(&mut c, light, soft(R - 0.02, R - 0.004, far) * (0.22 + 0.36 * side));
        } else {
            over(&mut c, light, soft(R - 1.5 / px, R - 0.3 / px, far) * (0.1 + 0.2 * side));
        }
        // Small, the bars are thicker and apart, or they'd be one stain.
        let small = soft(40., 18., px);
        let bars = |x: f32, y: f32| {
            BARS.iter()
                .enumerate()
                .map(|(i, [at, half, tall])| {
                    // On whole pixels when there are so few.
                    let (at, half) = if n < 28 { ((i as f32 - 2.) * (0.155 * px).round().max(3.) / px, 1. / px) } else { (at * (1. + 0.16 * small), half * (1. + 0.08 * small)) };
                    (x - at).hypot((y.abs() - (tall * (1. + 0.1 * small) - half)).max(0.)) - half
                })
                .fold(f32::MAX, f32::min)
        };
        let under = c.map(|v| v * 0.52);
        over(&mut c, under, 0.5 * soft(0.04, -0.03, bars(x, y - 0.02)));
        over(&mut c, [254.; 3], 0.5 - bars(x, y) * px);
        (c, 0.5 - (far - R) * px)
    })
}

const GREEN: u32 = 0x1ed760;
const RED: u32 = 0xff0033;
const DARK: u32 = 0x0c0d14;
/// How far the one that sounds pushes the cut between both.
const PUSH: f32 = 0.2;
/// The logo of a service, or of both, cut on a slant. `lit` is how much each one is on, and
/// the cut leans to the one that's less.
fn service(n: u32, on: On, lit: [f32; 2]) -> Vec<u8> {
    let px = n as f32;
    let both = on == On::Both;
    let mid = px * 0.5;
    let lean = (lit[0] - lit[1]) * PUSH;
    // Each sign goes in the middle of its part.
    let part = |sign: f32| mid + if both { px * (sign * 0.17 + 0.33 * lean) } else { 0. };
    let big = |k: f32| if both { 0.54 + k * lean * 0.75 } else { 1. };
    let at = part(-1.);
    let arcs = Icon::Arcs.coverage(n, px * big(1.) * if n < 18 { 1.08 } else { 1. }, [at; 2]);
    let c = part(1.);
    // The ring that makes YouTube Music's of a red button, while there are pixels for it.
    let ring = !both && n >= 17;
    let play = if both { 0.215 + -lean * 0.2 } else if ring { 0.17 } else { 0.25 };
    pixels(n, |x, y| {
        let far = x.hypot(y);
        // Positive on YouTube's part.
        let cut = (x + y) / std::f32::consts::SQRT_2 - lean;
        let theirs = if both { 0.5 + cut * px } else { (on == On::YouTube) as u32 as f32 }.clamp(0., 1.);
        let mut green = ink(GREEN);
        let mut red = ink(RED);
        // Lit from above, like everything here.
        for c in [&mut green, &mut red] {
            over(c, [255.; 3], 0.2 * soft(0.1, -0.5, y));
            over(c, [0.; 3], 0.16 * soft(0., 0.5, y));
        }
        let (i, j) = (((x + 0.5) * px) as usize, ((y + 0.5) * px) as usize);
        over(&mut green, ink(DARK), arcs[j * n as usize + i] as f32 / 255.);
        // A triangle with its corners round, seen as how far it is from its three sides.
        let q = [x + 0.5 - c / px + play * 0.02, y + 0.5 - c / px];
        let soften = play * 0.2;
        let inner = play - soften * 2.;
        let side = |nx: f32, ny: f32| q[0] * nx + q[1] * ny - inner * 0.5;
        let (a, b, d) = (side(-1., 0.), side(0.5, 0.8660254), side(0.5, -0.8660254));
        let sign = {
            let most = a.max(b).max(d);
            if most <= 0. {
                most
            } else {
                // Its corners, from the inner radius.
                let r = inner;
                let v = [[r, 0.], [-r * 0.5, r * 0.8660254], [-r * 0.5, -r * 0.8660254]];
                (0..3)
                    .map(|i| {
                        let (p, e) = (v[i], v[(i + 1) % 3]);
                        let (d, w) = ([e[0] - p[0], e[1] - p[1]], [q[0] - p[0], q[1] - p[1]]);
                        let t = ((w[0] * d[0] + w[1] * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0., 1.);
                        (w[0] - d[0] * t).hypot(w[1] - d[1] * t)
                    })
                    .fold(f32::MAX, f32::min)
            }
        } - soften;
        let mut white = 0.5 - sign * px;
        if ring {
            let thick = (0.036f32).max(1.15 / px);
            white = white.max(0.5 - ((far - 0.279).abs() - thick * 0.5) * px);
        }
        over(&mut red, [255.; 3], white);
        // The one that's off is seen, dark.
        for (c, lit) in [(&mut green, lit[0]), (&mut red, lit[1])] {
            let grey = c[0] * 0.3 + c[1] * 0.5 + c[2] * 0.2;
            let off = c.map(|v| (grey + (v - grey) * 0.7) * 0.42 + 10.);
            over(c, off, 1. - lit);
        }
        let mut c = green;
        over(&mut c, red, theirs);
        let rim = soft(0.5 - 2.2 / px, 0.5 - 0.5 / px, far) * soft(0.15, -0.5, y);
        over(&mut c, [255.; 3], 0.28 * rim);
        let gap = if both { (cut.abs() * px - (px * 0.018).max(0.35) + 0.5).clamp(0., 1.) } else { 1. };
        (c, (0.5 - (far - 0.494) * px).clamp(0., 1.) * gap)
    })
}
/// The logo of the service that has it. With both, a part of each.
pub fn mark(ui: &mut Ui, c: Vec2, on: On, size: f32) {
    show(ui, c, size, on as u8, |n| service(n, on, [1.; 2]));
}
/// Both in one, with one of them lit: 0 is Spotify, 1 is YouTube, and between, on its way.
pub fn switch(ui: &mut Ui, c: Vec2, size: f32, to: f32) {
    const STEPS: f32 = 14.;
    let step = (to.clamp(0., 1.) * STEPS).round();
    let k = step / STEPS;
    show(ui, c, size, ("switch", step as u8), |n| service(n, On::Both, [1. - k, k]));
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `BRAND=file.png` gets them all together, to look at them.
    #[test]
    fn they_are_drawn_at_any_size() {
        let mut sheet = image::RgbaImage::from_pixel(1240, 560, image::Rgba([0x26, 0x20, 0x2c, 255]));
        let mut put = |x: i64, y: i64, n: u32, zoom: u32, d: Vec<u8>| {
            assert_eq!(d.len() as u32, n * n * 4);
            // Something in the middle, and nothing in the corners.
            assert!(d[3] == 0 && d[((n / 2 * n + n / 3) * 4 + 3) as usize] > 200, "{n}");
            let i = image::RgbaImage::from_raw(n, n, d).unwrap();
            let i = image::imageops::resize(&i, n * zoom, n * zoom, image::imageops::Nearest);
            image::imageops::overlay(&mut sheet, &i, x, y);
        };
        let mut x = 10;
        for n in [16, 20, 24, 32, 48, 64, 128] {
            put(x, 10, n, 1, drawing(n));
            x += n as i64 + 10;
        }
        put(410, 10, 256, 1, drawing(256));
        put(680, 10, 16, 5, drawing(16));
        put(770, 10, 24, 5, drawing(24));
        let all = [(On::Spotify, [1., 1.]), (On::YouTube, [1., 1.]), (On::Both, [1., 1.]), (On::Both, [1., 0.]), (On::Both, [0.5, 0.5]), (On::Both, [0., 1.])];
        for (i, (on, lit)) in all.into_iter().enumerate() {
            let x = 10 + i as i64 * 205;
            put(x, 290, 128, 1, service(128, on, lit));
            put(x, 430, 16, 5, service(16, on, lit));
            put(x + 90, 430, 24, 4, service(24, on, lit));
            for (k, n) in [13, 16, 20, 28].into_iter().enumerate() {
                put(x + 138, 290 + k as i64 * 34, n, 1, service(n, on, lit));
            }
        }
        if let Some(path) = std::env::var_os("BRAND") {
            sheet.save(path).unwrap();
        }
    }
    /// `RUSTIFYT_ICONS=1` writes them again.
    #[test]
    fn the_icons_are_this_drawing() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let png = |n: u32| {
            let mut out = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_raw(n, n, drawing(n)).unwrap().write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128, 256];
        let all: Vec<_> = sizes.iter().map(|n| png(*n)).collect();
        let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
        let mut at = 6 + 16 * sizes.len();
        for (n, d) in sizes.iter().zip(&all) {
            ico.extend([*n as u8, *n as u8, 0, 0, 1, 0, 32, 0]);
            ico.extend((d.len() as u32).to_le_bytes());
            ico.extend((at as u32).to_le_bytes());
            at += d.len();
        }
        ico.extend(all.concat());
        let mut icns = Vec::new();
        for (kind, n) in [(b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024)] {
            let d = png(n);
            icns.extend(kind);
            icns.extend((d.len() as u32 + 8).to_be_bytes());
            icns.extend(d);
        }
        let icns = [b"icns".to_vec(), (icns.len() as u32 + 8).to_be_bytes().to_vec(), icns].concat();
        for (name, made) in [("rustify.ico", ico), ("rustify.icns", icns), ("rustifyt.png", png(256)), ("rustify_logo.png", png(512))] {
            if std::env::var_os("RUSTIFYT_ICONS").is_some() {
                std::fs::write(assets.join(name), &made).unwrap();
            }
            assert!(std::fs::read(assets.join(name)).unwrap() == made, "{name} is another drawing");
        }
    }
}
