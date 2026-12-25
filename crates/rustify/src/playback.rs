use super::*;
use menus::Menu;
use rustify_player::{UpcomingItem, UpcomingSource};
const CANVAS_RETRY_DELAYS: [f64; 3] = [1.5, 4., 10.];
struct QueueEntry {
    snapshot: usize,
    key: String,
    item: UpcomingItem,
}
fn canvas_retry_delay(failures: u32) -> f64 {
    CANVAS_RETRY_DELAYS[(failures.saturating_sub(1) as usize).min(CANVAS_RETRY_DELAYS.len() - 1)]
}
pub fn stream_badge(format_label: &str) -> Option<&'static str> {
    if format_label.starts_with("FLAC ") {
        Some(tr("Lossless"))
    } else if format_label.starts_with("Ogg Vorbis 320") {
        Some(tr("320 kbps"))
    } else if format_label.starts_with("Ogg Vorbis 160") {
        Some(tr("160 kbps"))
    } else if format_label.starts_with("Ogg Vorbis 96") {
        Some(tr("96 kbps"))
    } else if format_label.starts_with("Opus ") || format_label.starts_with("AAC ") {
        // What YouTube gives Premium accounts, and what it gives the rest.
        Some(if format_label.contains(" 2") { "Premium" } else { "YouTube" })
    } else {
        None
    }
}
#[derive(Default)]
pub struct Movie {
    pub uri: String,
    pub available: Option<bool>,
    pub info: Option<reel::Clip>,
    /// The copy its times were taken for, and how much further it is from each moment.
    pub heard: String,
    pub times: Option<Vec<(u64, i64)>>,
    pub meta_task: Option<tokio::task::JoinHandle<()>>,
    pub task: Option<tokio::task::JoinHandle<()>>,
    pub reel: Option<reel::Reel>,
    /// The picture on screen.
    pub picture: Option<native::Picture>,
    pub last_visible: f64,
    pub token: u64,
    pub meta_retry_at: f64,
    pub meta_failures: u32,
    pub video_retry_at: f64,
    pub video_failures: u32,
    tex: Option<(ImageId, u32, u32)>,
    /// The same out of focus, to go around one made for a phone.
    soft: Option<ImageId>,
    /// The last frame it was asked for, so that two places don't move it twice.
    drawn: u64,
}
impl Movie {
    pub fn busy(&self) -> bool {
        self.meta_task.is_some() || self.task.is_some()
    }
    pub fn clear(&mut self, ctx: &mut Context) {
        if let Some(t) = self.meta_task.take() {
            t.abort()
        }
        self.release_video(ctx);
        let token = self.token;
        *self = Self::default();
        self.token = token;
    }
    pub fn release_video(&mut self, ctx: &mut Context) {
        if let Some(t) = self.task.take() {
            t.abort()
        }
        if let Some((id, ..)) = self.tex.take() {
            ctx.remove_image(id)
        }
        if let Some(id) = self.soft.take() {
            ctx.remove_image(id)
        }
        self.reel = None;
        self.picture = None;
        self.video_retry_at = 0.;
        self.video_failures = 0;
    }
    pub fn next_token(&mut self) -> u64 {
        self.token = self.token.wrapping_add(1).max(1);
        self.token
    }
    pub fn meta_due(&self, now: f64) -> bool {
        now >= self.meta_retry_at
    }
    pub fn video_due(&self, now: f64) -> bool {
        now >= self.video_retry_at
    }
    pub fn meta_loaded(&mut self, info: reel::Clip) {
        self.info = Some(info);
        self.available = Some(true);
        self.meta_failures = 0;
        self.meta_retry_at = 0.;
    }
    /// Whether it's known to go with the song.
    pub fn ready(&self) -> bool {
        !matches!(self.info, Some(reel::Clip::Video(_, false))) || self.times.is_some()
    }
    /// Its times came. One that isn't as long as the song and hasn't its sound isn't its video.
    pub fn timed(&mut self, times: Vec<(u64, i64)>) {
        if !times.is_empty() {
            self.times = Some(times);
        } else if matches!(self.info, Some(reel::Clip::Video(_, true))) {
            self.times = Some(vec![(0, 0)]);
        } else if self.times.is_none() {
            self.meta_missing();
        }
    }
    /// Where the video is when the song is there, in seconds.
    pub fn at(&self, ms: u64) -> f64 {
        let ahead = self.times.as_ref().map_or(0, |t| rustify_player::align::shift(t, ms));
        ms.saturating_add_signed(ahead) as f64 / 1000.
    }
    pub fn meta_missing(&mut self) {
        self.info = None;
        self.available = Some(false);
        self.meta_failures = 0;
        self.meta_retry_at = 0.;
    }
    pub fn meta_failed(&mut self, now: f64) {
        self.info = None;
        self.available = None;
        self.meta_failures = self.meta_failures.saturating_add(1);
        self.meta_retry_at = now + canvas_retry_delay(self.meta_failures);
    }
    pub fn video_loaded(&mut self, reel: reel::Reel) {
        self.reel = Some(reel);
        self.available = Some(true);
        self.video_retry_at = 0.;
    }
    pub fn video_failed(&mut self, now: f64) {
        self.reel = None;
        self.picture = None;
        self.video_failures = self.video_failures.saturating_add(1);
        if self.video_failures >= 3 {
            self.available = Some(false);
            self.video_retry_at = f64::INFINITY;
        } else {
            self.video_retry_at = now + canvas_retry_delay(self.video_failures);
        }
    }
    pub fn light(&self) -> Option<(Color, Color)> {
        let p = self.picture.as_ref()?;
        let (data, w, h) = (&p.data, p.w as usize, p.h as usize);
        let sample = |ox: usize| {
            let (mut y, mut u, mut v) = (0., 0., 0.);
            for j in 0..8 {
                for i in 0..8 {
                    let row = (j * 2 + 1) * h / 16;
                    let col = ox + (i * 2 + 1) * w / 32;
                    let uv = w * h + row / 2 * w + (col & !1);
                    y += data[row * w + col] as f32;
                    u += data[uv] as f32;
                    v += data[uv + 1] as f32
                }
            }
            let (y, u, v) = (y / 64., (u / 64. - 128.) * 1.72, (v / 64. - 128.) * 1.72);
            let channel = |x: f32| x.clamp(0., 255.) as u32;
            Color::hex(
                (channel(y + 1.57 * v) << 16)
                    | (channel(y - 0.18 * u - 0.47 * v) << 8)
                    | channel(y + 1.85 * u),
            )
        };
        Some((sample(0), sample(w / 2)))
    }
    /// It's a video that fills a screen, rather than a phone.
    pub fn wide(&self) -> bool {
        self.picture.as_ref().is_some_and(|p| p.w > p.h)
    }
    pub fn aspect(&self) -> f32 {
        self.picture.as_ref().map_or(9. / 16., |p| p.w as f32 / p.h as f32)
    }
    /// Brings the picture up to this moment.
    pub fn step(&mut self, ctx: &mut Context, audio: &PlayerState, speed: f32) {
        if self.drawn == ctx.frame {
            return;
        }
        self.drawn = ctx.frame;
        let at = self.at(audio.position_ms);
        let Some(reel) = &mut self.reel else { return };
        let playing = audio.is_playing();
        let (new, wait) = reel.now(ctx.time, at, speed as f64, playing);
        let broken = reel.broken && self.picture.is_none();
        if let Some(p) = new {
            self.video_failures = 0;
            let same = self.tex.filter(|t| (t.1, t.2) == (p.w, p.h)).map(|t| t.0);
            if same.is_none() {
                if let Some((id, ..)) = self.tex.take() {
                    ctx.remove_image(id)
                }
            }
            self.tex = ctx.upload_nv12(same, p.w, p.h, p.data.clone()).map(|id| (id, p.w, p.h));
            if p.h > p.w {
                self.soft = ctx.upload_nv12(self.soft, SOFT as u32, SOFT as u32, Arc::new(soften(&p)));
            }
            self.picture = Some(p);
        }
        if broken {
            self.video_failed(ctx.time);
        }
        if playing || self.picture.is_none() {
            ctx.request_repaint_after(Duration::from_secs_f64(wait))
        }
    }
    /// Fills `a` with it out of focus.
    pub fn draw_soft(&self, ui: &mut Ui, a: Rect, corner: f32) {
        let (Some(id), Some(pic)) = (self.soft, &self.picture) else { return };
        let mut p = ui.painter();
        let mask = p.add_mask(a, corner, false, Default::default());
        p.with_mask(mask, |p| p.video_nv12(a, id, SOFT as u32, SOFT as u32, pic.full))
    }
    /// The same, out of focus and darkened, to go behind everything.
    pub fn behind(&self, p: &mut rust_glass::Painter, a: Rect, veil: f32) {
        let (Some((id, w, h)), Some(pic)) = (self.tex, &self.picture) else { return };
        let aspect = w as f32 / h as f32;
        let size = if a.width() / a.height() > aspect { vec2(a.width(), a.width() / aspect) } else { vec2(a.height() * aspect, a.height()) };
        p.video_nv12(Rect::from_center_size(a.center(), size), id, w, h, pic.full);
        p.blur(a, 0., 22.);
        p.fill(a, 0., Color::hex(0x080714).fade((0.55 * veil).clamp(0.2, 0.85)));
    }
    /// Fills `a` with it, cut where it doesn't fit.
    pub fn draw(&self, ui: &mut Ui, a: Rect, corner: f32) {
        let (Some((id, w, h)), Some(pic)) = (self.tex, &self.picture) else { return };
        let aspect = w as f32 / h as f32;
        let size = if a.width() / a.height() > aspect { vec2(a.width(), a.width() / aspect) } else { vec2(a.height() * aspect, a.height()) };
        let mut p = ui.painter();
        let mask = p.add_mask(a, corner, false, Default::default());
        p.with_mask(mask, |p| p.video_nv12(Rect::from_center_size(a.center(), size), id, w, h, pic.full))
    }
}
const SOFT: usize = 32;
/// From this width the player has room for all its buttons.
/// The middle of a picture as a few blurred spots.
fn soften(p: &native::Picture) -> Vec<u8> {
    let (w, h) = (p.w as usize, p.h as usize);
    let mut out = Vec::with_capacity(SOFT * SOFT * 3 / 2);
    // Every plane: how many spots, where it starts, and how far apart its samples are.
    let mut plane = |n: usize, start: usize, w: usize, h: usize, apart: usize| {
        let parts: Vec<Vec<f32>> = (0..apart)
            .map(|part| {
                let mut spots: Vec<f32> = (0..n * n)
                    .map(|i| {
                        let (x, y) = (i % n, i / n);
                        // The rows of the middle, as wide as the view they go behind.
                        let (top, tall) = (h / 5, h * 3 / 5);
                        let at = |dx: usize, dy: usize| {
                            let (x, y) = (((x * 2 + dx) * w) / (n * 2), top + ((y * 2 + dy) * tall) / (n * 2));
                            p.data[start + (y * w + x) * apart + part] as f32
                        };
                        (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4.
                    })
                    .collect();
                for _ in 0..3 {
                    for step in [1, n] {
                        let from = spots.clone();
                        for (i, s) in spots.iter_mut().enumerate() {
                            let place = if step == 1 { i % n } else { i / n };
                            let (mut sum, mut count) = (0., 0.);
                            let reach = n / 16;
                            for d in 0..=reach * 2 {
                                let q = place + d;
                                if q >= reach && q - reach < n {
                                    sum += from[i + step * d - step * reach];
                                    count += 1.;
                                }
                            }
                            *s = sum / count;
                        }
                    }
                }
                spots
            })
            .collect();
        for i in 0..n * n {
            out.extend(parts.iter().map(|s| s[i].round() as u8));
        }
    };
    plane(SOFT, 0, w, h, 1);
    plane(SOFT / 2, w * h, w / 2, h / 2, 2);
    out
}
pub fn displayed_progress(position_ms: u64, duration_ms: u64, seek: Option<f32>) -> f32 {
    if let Some(seek) = seek {
        return seek.clamp(0., 1.);
    }
    // Match the normal 8 Hz playback tick so a 60 fps lyric sweep does not
    // redraw the distant progress bar and its glass every frame.
    let ms = position_ms / 125 * 125;
    (ms as f32 / duration_ms.max(1) as f32).clamp(0., 1.)
}
pub fn active_line(l: &lyrics::Lyrics, ms: u64) -> Option<usize> {
    if l.sync_type == "UNSYNCED" {
        return None;
    }
    l.lines.partition_point(|x| x.start_ms <= ms).checked_sub(1)
}
/// The other ways to show how far a song is, as [`style::LINES`] names them. `wave` is how
/// loud the song is all along.
pub(crate) fn drawn_line(ui: &mut Ui, b: Rect, pos: f32, kind: usize, h: f32, wave: &[u8], playing: bool, star: &stars::Blend) {
    let wavy = ui.ctx.animate_bool(ui.make_id("wavy"), playing, Tuning::SMOOTH).clamp(0., 1.);
    paint_line(&mut ui.painter(), b, kind, wave, &See { pos, h, wavy, time: look::pulse().time }, star);
}
/// How a line is at a given moment.
pub struct See {
    pub pos: f32,
    pub h: f32,
    pub wavy: f32,
    pub time: f32,
}
/// How many little bars the loudness of a song is drawn with.
fn bars_in(b: Rect) -> usize {
    (b.width() / 3.6 * look::style().line_many).floor().max(8.) as usize
}
/// The middle of the little bar that a part of the song falls on.
pub fn bar_at(b: Rect, part: f32) -> f32 {
    let n = bars_in(b);
    b.left() + b.width() / n as f32 * ((part * n as f32).floor().clamp(0., n as f32 - 1.) + 0.5)
}
/// The line itself, with what its star does to it.
pub fn paint_line(p: &mut rust_glass::paint::Painter, b: Rect, kind: usize, wave: &[u8], see: &See, star: &stars::Blend) {
    let See { pos, h, wavy, time } = *see;
    let y = b.center().y;
    let x = b.left() + b.width() * pos;
    let (from, to) = (accent_color(), look::second());
    let (many, big) = (look::style().line_many, look::style().line_tall);
    match kind {
        // As the one of the toolkit, for the samples.
        0 => {
            let thick = 3.2 * big;
            p.fill(rect(b.left(), y - thick * 0.5, b.width(), thick), Corner::Capsule, Color::white(0.2));
            p.fill(rect(b.left(), y - thick * 0.5, (x - b.left()).max(3.), thick), Corner::Capsule, WHITE);
            star.swell(p, b, |_| y, thick);
            p.fill(Rect::from_center_size(vec2(x, y), vec2(12., 8.) * big.sqrt()), Corner::Capsule, WHITE);
        }
        1 => {
            p.fill(rect(x, y - 1.5 * big, (b.right() - x).max(0.), 3. * big), Corner::Capsule, Color::white(0.2));
            let high = (3.6 + 1.2 * h) * wavy * (0.5 + 0.5 * big);
            let at = |x: f32| {
                // It lies flat at both ends.
                let calm = ((x - b.left()) / 14.).min((b.left() + b.width() * pos - x) / 10.).clamp(0., 1.);
                vec2(x, y + (x * 0.21 * many - time * 4.).sin() * high * calm)
            };
            let mut last = at(b.left());
            let n = ((x - b.left()) / 3.).ceil().max(1.) as usize;
            for i in 1..=n {
                let next = at(b.left() + (x - b.left()) * i as f32 / n as f32);
                p.line(last, next, 3. * big, from.lerp(to, i as f32 / n as f32 * 0.8));
                last = next;
            }
            star.swell(p, b, |q| if q < x { at(q).y } else { y }, 3. * big);
            p.fill(Rect::from_center_size(vec2(x, y), vec2(4.5, 15. + 4. * h)), Corner::Capsule, WHITE);
        }
        // The song's own loudness, whole or only its upper half.
        2 | 7 if wave.len() > 10 => {
            let n = if kind == 2 { bars_in(b) } else { b.width().floor().max(8.) as usize };
            let step = b.width() / n as f32;
            let tall = ((b.height() * 0.8).min(26.) * (1. + 0.1 * h) * big).min(b.height() + 4.);
            for i in 0..n {
                let (a, z) = (i * wave.len() / n, ((i + 1) * wave.len() / n).max(i * wave.len() / n + 1));
                let v = if kind == 2 {
                    wave[a..z].iter().copied().max().unwrap_or(0) as f32 / 255.
                } else {
                    // A soft outline, with no steps.
                    let x = i as f32 / n as f32 * wave.len() as f32;
                    let near = |j: isize| wave[(x as isize + j).clamp(0, wave.len() as isize - 1) as usize] as f32 / 255.;
                    let (mut sum, mut all) = (0., 0.);
                    for j in -3..=4 {
                        let far = (j as f32 - x.fract()) / 3.4;
                        let k = (1. - far * far).max(0.).powi(2);
                        sum += near(j) * k;
                        all += k;
                    }
                    sum / all
                };
                let t = (i as f32 + 0.5) / n as f32;
                let left = b.left() + step * i as f32;
                let mid = left + step * 0.5;
                let (dye, open) = (star.dye(mid), star.open(mid));
                if open <= 0. {
                    continue;
                }
                // Around its star it goes up to a peak, whatever it sounded there.
                let high = (tall * v.powf(1.4)).max(2.5);
                let high = (high + (tall * 1.12 - high).max(0.) * star.grow(mid).min(1.)) * (0.4 + 0.6 * open);
                let on = ((pos - t) * n as f32 + 0.5).clamp(0., 1.);
                let ink = Color::white(0.24).lerp(from.lerp(to, t * 0.8), on).lerp(star.ink.lerp(WHITE, 0.4 * star.rise(mid)), dye).fade(open);
                if kind == 2 {
                    p.fill(rect(left + step * 0.17, y - high * 0.5, step * 0.66, high), Corner::Capsule, ink);
                } else {
                    p.fill(rect(left, y + tall * 0.36 - high * 0.9, step + 0.4, high * 0.9), 0., ink);
                }
            }
            p.fill(Rect::from_center_size(vec2(x, y), vec2(2.5, tall + 2. + 3. * h)), Corner::Capsule, WHITE);
        }
        // A tube of glass that fills up.
        4 => {
            let thick = 11. * big + 3. * h;
            let all = rect(b.left(), y - thick * 0.5, b.width(), thick);
            p.fill(all, Corner::Capsule, Color::black(0.22));
            p.stroke(all, Corner::Capsule, 1., Color::white(0.3));
            let full = all.expand(-2.5);
            let done = rect(full.left(), full.top(), (full.width() * pos).max(full.height()), full.height());
            p.shadow(done, Corner::Capsule, 7., to.fade(0.35));
            p.gradient(done, Corner::Capsule, from, to, vec2(1., 0.));
            // The light on the glass.
            p.gradient(rect(all.left() + 5., all.top() + 1.5, all.width() - 10., thick * 0.36), Corner::Capsule, Color::white(0.5), Color::white(0.06), vec2(0., 1.));
            star.swell(p, b, |_| y, thick - 5.);
        }
        // A thread of light.
        5 => {
            p.fill(rect(b.left(), y - big, b.width(), 2. * big), Corner::Capsule, Color::white(0.14));
            let done = rect(b.left(), y - 1.5 * big, (b.width() * pos).max(3.), 3. * big);
            p.shadow(done.expand(1.), Corner::Capsule, 11. + 4. * h, from.fade(0.75));
            p.shadow(done, Corner::Capsule, 4., to.fade(0.8));
            p.gradient(done, Corner::Capsule, from, to, vec2(1., 0.));
            p.fill(done.expand(-1.), Corner::Capsule, Color::white(0.75));
            star.swell(p, b, |_| y, 2.4 * big);
            let c = vec2(x, y);
            p.shadow(Rect::from_center_size(c, vec2(9., 9.)), Corner::Capsule, 10., to.fade(0.95));
            p.fill(Rect::from_center_size(c, vec2(8. + 3. * h, 8. + 3. * h)), Corner::Capsule, WHITE);
        }
        // One dot after another, larger where it goes.
        6 => {
            let n = (b.width() / 9. * many).floor().max(4.) as usize;
            let step = b.width() / n as f32;
            for i in 0..n {
                let t = (i as f32 + 0.5) / n as f32;
                let on = ((pos - t) * n as f32 + 0.5).clamp(0., 1.);
                let near = (1. - ((t - pos).abs() * n as f32 / 3.)).max(0.);
                let d = (3.2 + 0.8 * on + (3.4 + h) * near * near) * big.min(step / 3.6).max(0.5);
                let c = vec2(b.left() + step * (i as f32 + 0.5), y);
                let d = d + 6. * star.grow(c.x);
                p.fill(Rect::from_center_size(c, vec2(d, d)), Corner::Capsule, Color::white(0.24).lerp(from.lerp(to, t * 0.8), on).lerp(star.ink, star.dye(c.x)).fade(star.open(c.x)));
            }
        }
        // What has no sound of its own, as the voice of the DJ, is a quiet line.
        2 | 7 => {
            p.fill(rect(b.left(), y - 1.5, b.width(), 3.), Corner::Capsule, Color::white(0.2));
            p.gradient(rect(b.left(), y - 1.5, (b.width() * pos).max(3.), 3.), Corner::Capsule, from, to, vec2(1., 0.));
            star.swell(p, b, |_| y, 3.);
            p.fill(Rect::from_center_size(vec2(x, y), vec2(2.5, 14. + 3. * h)), Corner::Capsule, WHITE);
        }
        _ => {
            let thick = 9. * big + 3. * h;
            let all = rect(b.left(), y - thick * 0.5, b.width(), thick);
            p.fill(all, Corner::Capsule, Color::white(0.16));
            let done = rect(all.left(), all.top(), (all.width() * pos).max(thick), thick);
            p.gradient(done, Corner::Capsule, from, to, vec2(1., 0.));
            star.swell(p, b, |_| y, thick);
        }
    }
}
/// The order of the player that fits in that width.
fn order_in(w: f32) -> usize {
    let st = look::style();
    match st.order {
        // Three pieces only fit with the line under the buttons.
        _ if w < 930. && st.bar_cut == 1 => 0,
        1 if w < 930. => 2,
        n => n,
    }
}
/// Where the player is cut when it comes in three pieces, with the same arithmetic as `Desk::bar`.
/// Whether one of `style::BAR_PARTS` is there.
fn part_shown(n: usize, small: bool) -> bool {
    !(small && n < 2) && look::style().bar_hide >> n & 1 == 0
}
fn tools_shown(small: bool) -> f32 {
    (0..6).filter(|n| part_shown(*n, small)).count() as f32
}
pub fn cuts(a: Rect) -> [f32; 2] {
    let (w, st, order) = (a.width(), look::style(), order_in(a.width()));
    let small = w < 930.;
    let seam = st.seam;
    if order == 0 {
        let x = a.center().x - if small { 13. } else { 0. };
        let half = ((w * 0.37).clamp(267., 600.) - seam - 6.) * 0.5;
        // The times go beside the line.
        [x - half - 6. - seam, x + half + 6.]
    } else {
        let (step, n) = (if small { 32. } else { 37. }, tools_shown(small));
        let one = a.left() + if small { 142. + 128. } else { 160. + 146. };
        let vol = if !part_shown(7, small) { -6. } else if st.bar == 2 { 34. } else { (w * 0.1).clamp(34., 150.) };
        [one, a.right() - 14. - step * n - 6. - vol - 60. - seam]
    }
}
impl Desk {
    /// Takes the song to where its line is held, and it's heard as it goes. Where that is.
    pub fn scrub(&mut self, ui: &mut Ui, r: &Response, b: Rect, duration: u64) -> Option<f32> {
        let at = ((r.pointer?.x - b.left()) / b.width()).clamp(0., 1.);
        (r.held || r.released || r.clicked()).then(|| {
            self.scrub_to(ui.ctx, r.held, at, duration);
            at
        })
    }
    fn scrub_to(&mut self, ctx: &mut Context, held: bool, at: f32, duration: u64) {
        let ms = (duration as f64 * at as f64) as u64;
        self.v.seek = held.then_some(at);
        let far = |least: u64| self.v.scrubbed.is_none_or(|(_, last)| last.abs_diff(ms) > least);
        // Several times a second while it moves; another device only gets the last one.
        let due = self.v.scrubbed.is_none_or(|(when, _)| ctx.time - when > 0.12);
        if self.audio.now_playing.is_some() && if held { due && far(250) && self.remote_target().is_none() } else { far(20) } {
            self.seek_active(ms);
            self.v.scrubbed = Some((ctx.time, ms));
        }
        if held {
            ctx.request_repaint();
        } else {
            self.v.scrubbed = None;
        }
    }
    /// The line of the song without its times, drawn as the style says.
    pub fn progress_line(&mut self, ui: &mut Ui, b: Rect) {
        self.song_line(ui, b);
        // While the song comes, a light goes along its line: it's the same line that waits.
        let wait = ui.ctx.animate_bool(ui.make_id("line-waits"), self.audio.audio_loading, Tuning::new(0.35, 1.)).clamp(0., 1.);
        if wait < 0.01 || self.extra.reduce {
            return;
        }
        let tall = 3.4 * look::style().line_tall;
        let line = rect(b.left(), b.center().y - tall * 0.5, b.width(), tall);
        let long = (b.width() * 0.34).min(180.);
        let go = (ui.ctx.time * 0.85).fract() as f32;
        // Slow at both ends, as something that swings.
        let go = go * go * (3. - 2. * go);
        let x = b.left() - long + (b.width() + long) * go;
        let (from, to) = (look::second(), accent_color().lerp(WHITE, 0.4).fade(wait));
        let mut p = ui.painter();
        let mask = p.add_mask(line, Corner::Capsule, false, Default::default());
        p.with_mask(mask, |p| {
            p.gradient(rect(x, line.top(), long * 0.7, tall), 0., from.fade(0.), to, vec2(1., 0.));
            p.gradient(rect(x + long * 0.7, line.top(), long * 0.3, tall), 0., to, to.fade(0.), vec2(1., 0.));
        });
        ui.ctx.request_repaint();
    }
    fn song_line(&mut self, ui: &mut Ui, b: Rect) {
        let duration = self.audio.duration_ms.max(1);
        let mut pos = displayed_progress(self.audio.position_ms, duration, self.v.seek);
        let kind = look::style().line;
        self.part_mark(ui, b);
        if kind > 0 {
            let (r, h) = hit(ui, "seek", b, "Posición");
            pos = self.scrub(ui, &r, b, duration).unwrap_or(pos);
            let hold = ui.ctx.animate_bool(r.id.with("hold"), r.held, Tuning::SNAP).clamp(0., 1.);
            let song = self.audio.now_playing.clone().filter(|t| matches!(kind, 2 | 7) && t.narration.is_none());
            let wave = song.map(|t| self.shown_wave(ui, &t)).unwrap_or_default();
            let star = self.star_blend(ui.ctx.time, b);
            drawn_line(ui, b, pos, kind, h.max(hold), &wave, self.audio.is_playing(), &star);
            self.peak_mark(ui, b);
            return;
        }
        let r = named(ui, "seek", "Posición", b, |ui| {
            ui.add(
                Slider::new(&mut pos, 0.0..=1.0)
                    .tracking()
                    .scale(0.52 * look::style().line_tall)
                    .width(b.width())
                    .tint(WHITE)
                    .track_color(Color::white(0.18)),
            )
        });
        if r.held || r.released || r.changed {
            self.scrub_to(ui.ctx, r.held, pos, duration);
        }
        // Not over what's held to move the song.
        let star = self.star_blend(ui.ctx.time, b);
        if (b.left() + b.width() * pos - star.x).abs() > 14. {
            star.swell(&mut ui.painter(), b, |_| b.center().y, 3.2 * look::style().line_tall);
        }
        self.peak_mark(ui, b);
    }
    /// The part that's repeated, behind the line.
    fn part_mark(&self, ui: &mut Ui, b: Rect) {
        let long = self.audio.duration_ms.max(1);
        let Some(uri) = self.audio.now_playing.as_ref().map(|t| &t.uri) else { return };
        let from = self.v.part_from.as_ref().filter(|p| p.0 == *uri).map(|p| (p.1, p.1));
        let Some((from, to)) = self.audio.part.or(from) else { return };
        let at = |ms: u64| {
            let part = (ms as f32 / long as f32).min(1.);
            if look::style().line == 2 { bar_at(b, part) } else { b.left() + b.width() * part }
        };
        let (x, end, y) = (at(from), at(to), b.center().y);
        let mut p = ui.painter();
        if end > x {
            p.fill(rect(x, y - 9., (end - x).max(3.), 18.), 6., accent_color().fade(0.3));
        }
        for x in [x, end] {
            p.fill(rect(x - 1.25, y - 9., 2.5, 18.), Corner::Capsule, accent_color());
        }
    }
    pub fn progress(&mut self, ui: &mut Ui, a: Rect) {
        let duration = self.audio.duration_ms.max(1);
        let pad = if duration >= 3600000 { 62. } else { 46. };
        let b = sub(a, pad, 0., a.width() - 2. * pad, 32.);
        self.progress_line(ui, b);
        let pos = displayed_progress(self.audio.position_ms, duration, self.v.seek);
        center(
            ui,
            sub(a, 0., 0., pad, 32.),
            &format_ms((duration as f32 * pos) as u64),
            12.,
            Weight::Medium,
            MUTED,
        );
        center(
            ui,
            sub(a, a.width() - pad, 0., pad, 32.),
            &format_ms(duration),
            12.,
            Weight::Medium,
            MUTED,
        )
    }
    fn remote_volume_locked(&self) -> bool {
        self.remote_target().is_some_and(|id| {
            self.v
                .connect
                .cluster
                .as_ref()
                .and_then(|c| c.active())
                .is_some_and(|d| d.id == id && d.disable_volume)
        })
    }
    pub fn mute(&mut self) {
        if self.remote_volume_locked() {
            return;
        }
        let volume = self.extra.toggle_mute(self.audio.volume);
        self.set_volume_active(volume);
    }
    pub fn volume(&mut self, ui: &mut Ui, a: Rect) {
        let remote = self.remote_target().map(str::to_owned);
        let locked = self.remote_volume_locked();
        let mut v = remote
            .as_deref()
            .and_then(|id| {
                self.v
                    .connect_volume
                    .as_ref()
                    .filter(|rv| rv.target == id)
                    .map(|rv| rv.value)
            })
            .unwrap_or(self.audio.volume);
        let (speaker, label) = if v == 0.0 {
            (Icon::VolumeX, tr("Unmute  ·  M"))
        } else if v < 0.5 {
            (Icon::VolumeLow, tr("Mute  ·  M"))
        } else {
            (Icon::Volume, tr("Mute  ·  M"))
        };
        let mute = ui.add_enabled(!locked, |ui| {
            icon(ui, "mute", sub(a, 0., 0., 34., 34.), speaker, label, false)
        });
        if mute {
            self.mute()
        }
        if a.width() <= 81. {
            // Without room for its line, the wheel over the icon still changes it.
            let wheel = ui.scroll_wheel(ui.make_id("volume-wheel"), a, false, true);
            if wheel.y != 0. && !locked {
                self.set_volume_active((v + wheel.y / 56. * 0.05).clamp(0., 1.));
            }
            return;
        }
        let b = sub(a, 36., 1., a.width() - 36., 32.);
        let changed = named(ui, "volume", tr("Volume"), b, |ui| {
            let mut changed = ui
                .add_enabled(!locked, |ui| {
                    ui.add(
                        Slider::new(&mut v, 0.0..=1.0)
                            .scale(0.59)
                            .width(b.width())
                            .tint(WHITE)
                            .track_color(Color::white(0.18)),
                    )
                })
                .changed();
            if !locked {
                let wheel = ui.scroll_wheel(ui.make_id("volume-wheel"), b, false, true);
                if wheel.y != 0.0 {
                    let next = (v + wheel.y / 56.0 * 0.05).clamp(0.0, 1.0);
                    if next != v {
                        v = next;
                        changed = true;
                    }
                }
            }
            changed
        });
        if changed {
            if let Some(target) = remote {
                let now = ui.ctx.time;
                if let Some(rv) = self.v.connect_volume.as_mut() {
                    rv.target = target.clone();
                    rv.value = v;
                    rv.changed_at = now;
                } else {
                    self.v.connect_volume = Some(RemoteVolume {
                        target,
                        value: v,
                        changed_at: now,
                        sent_at: f64::NEG_INFINITY,
                    });
                }
            } else {
                self.player.set_volume(v)
            }
        }
    }
    pub fn expand_player(&mut self, now: f64) {
        self.v.expanded ^= true;
        if self.v.expanded {
            self.v.stage.reset = true;
            self.v.stage.jump = false;
            if self.v.pane == Pane::Lyrics {
                self.show_mode(1, now)
            }
            self.v.pane = Pane::None;
        } else {
            self.v.fullscreen = false
        }
    }
    /// The song's line, its times and its best moment, and all the rest of the player.
    pub fn bar(&mut self, ui: &mut Ui, a: Rect) {
        let audio = self.audio.clone();
        let w = a.width();
        let small = w < 930.;
        // The order decides where each part starts; the rest is the same for the three.
        // Without room for the line beside the rest, it goes over the bar.
        let order = order_in(w);
        let (mut step, mut last) = if small { (32., 14.) } else { (37., 14.) };
        let n = tools_shown(small);
        if small && look::style().bar_cut == 1 && n > 0. {
            // They all fit inside their own piece, with the same air at both ends.
            let room = a.right() - cuts(a)[1] - look::style().seam;
            (step, last) = (((room - 101.) / n).clamp(26., 32.), 10.);
        }
        let icons = a.right() - last - step * n;
        // What the gap between its pieces takes from each side.
        let cut = if look::style().bar_cut == 1 { look::style().seam + 6. } else { 0. };
        let (x, width, edge, cover, end) = if order == 0 {
            let x = a.center().x - if small { 13. } else { 0. };
            let width = (w * 0.37).clamp(267., 600.) - cut;
            (x, width, x - width * 0.5, sub(a, 15., 15., 64., 64.), 0.)
        } else {
            let x = a.left() + if small { 148. } else { 176. };
            let vol = if look::style().bar == 2 { 34. } else { (w * 0.1).clamp(34., 150.) };
            let end = icons - 6. - vol - 52.;
            let from = x + if small { 112. } else { 134. } + cut;
            let end = if cut > 0. { end - cut - 8. } else { end };
            (x, end - from - 77., end, rect(from, a.top() + 15., 64., 64.), end)
        };
        self.v.bar_cover = cover;
        let disc = look::style().bar_cover == 1;
        // Empty room on the player opens it whole. Asked first, so whatever is on it wins.
        let empty = ui.interact(ui.make_id("bar-empty"), a, Sense::Click);
        if empty.clicked() && audio.now_playing.is_some() {
            self.expand_player(ui.ctx.time)
        }
        let line = edge;
        let edge = if order == 0 { edge - cut } else { edge };
        if let Some(t) = &audio.now_playing {
            let old = self.v.bar_old.clone();
            let sign = self.v.bar_sign;
            let ease = if old.is_some() && !self.extra.reduce {
                stage::phase(ui.ctx.time, self.v.bar_since, 0.34)
            } else {
                1.
            };
            let sliding = ease < 1. && old.is_some();
            if sliding {
                ui.ctx.request_repaint();
            }
            if sliding {
                if ease < 0.5 {
                    if let Some(old) = &old {
                        let p = (ease / 0.5).clamp(0., 1.);
                        let ang = p * std::f32::consts::FRAC_PI_2;
                        let c = vec2(
                            cover.center().x - sign * cover.width() * 0.10 * ang.sin(),
                            cover.center().y,
                        );
                        let cb = Rect::from_center_size(
                            c,
                            vec2(
                                cover.width() * ang.cos().max(0.03),
                                cover.height() * (1. - 0.05 * ang.sin()),
                            ),
                        );
                        self.cover_squashed(
                            ui,
                            cb,
                            &old.art,
                            disc,
                            Icon::Music,
                            1.,
                            ang.sin() * 0.4,
                        );
                    }
                } else {
                    let q = ((ease - 0.5) / 0.5).clamp(0., 1.);
                    let ang = (1. - q) * std::f32::consts::FRAC_PI_2;
                    let c = vec2(
                        cover.center().x + sign * cover.width() * 0.10 * ang.sin(),
                        cover.center().y,
                    );
                    let cb = Rect::from_center_size(
                        c,
                        vec2(
                            cover.width() * ang.cos().max(0.03),
                            cover.height() * (1. - 0.05 * ang.sin()),
                        ),
                    );
                    self.cover_squashed(ui, cb, &t.art, disc, Icon::Music, 1., ang.sin() * 0.32);
                }
            } else if t.narration.is_some() {
                dj::artwork(ui, cover, &audio);
            } else {
                self.cover(ui, cover, &t.art, disc, Icon::Music);
            }
            if hit(ui, "full", cover, tr("Now Playing")).0.clicked() {
                self.expand_player(ui.ctx.time)
            }
            let tx = cover.right() + 13.;
            // Beside the heart, where a list is chosen for it.
            let keep = !small && edge - tx > 250. && t.narration.is_none() && !local_files::is_local_uri(&t.uri);
            let mut tw = edge - tx - if small { 3. } else if keep { 86. } else { 49. };
            let chip = self.extra.sound_label != 2;
            let up = if order == 1 { 8. } else if chip { 7. } else { 0. };
            if order == 1 {
                // The line takes the lower part, so the sound goes at the end of the first.
                if tw > 330. && chip {
                    tw -= 170.;
                    self.sound_chip(ui, vec2(tx + tw + 8., a.top() + 14.), 160., t);
                }
            } else {
                if order == 2 && tw > 260. {
                    tw -= 96.;
                    let now = format!("{} / {}", format_ms(self.audio.position_ms), format_ms(self.audio.duration_ms));
                    center(ui, rect(tx + tw + 4., a.center().y - 12., 90., 24.), &now, 12., Weight::Medium, MUTED);
                }
                // Who chose it, how it sounds, from where, and how fast: what there's room for.
                let y = a.top() + 62.;
                let mut taken = 0.;
                for part in [0, 1, 3, 2] {
                    let gap = if taken > 0. { 5. } else { 0. };
                    let at = vec2(tx - 1. + taken + gap, y);
                    let left = tw - taken - gap;
                    let w = match part {
                        0 => self.sound_chip(ui, at, left, t),
                        1 if left > 44. => self.copy_switch(ui, at, 20.),
                        3 if left > 70. => self.sleep_chip(ui, at),
                        2 if left > 84. => {
                            self.tune_chip(ui, at);
                            0.
                        }
                        _ => 0.,
                    };
                    if w > 0. {
                        taken += w + gap;
                    }
                }
            }
            let title = rect(tx, a.top() + 17. - up, tw, 28.);
            let chosen = audio.suggested.contains(&t.uri);
            let ar = rect(tx, a.top() + 45. - up * 1.4, tw, 24.);
            let mut secondary = false;
            if sliding {
                let clip = ui.clip;
                let base = ui.opacity;
                let dx_old = -sign * 26. * ease;
                let dx_new = sign * 26. * (1. - ease);
                let old_alpha = (1. - ease).clamp(0., 1.);
                let new_alpha = ease.clamp(0., 1.);
                ui.clip = clip.intersect(title);
                if let Some(old) = &old {
                    ui.opacity = base * old_alpha;
                    text(
                        ui,
                        title.translate(vec2(dx_old, 0.)),
                        &old.title,
                        16.,
                        Weight::Semibold,
                        WHITE,
                    );
                }
                ui.opacity = base * new_alpha;
                copies::titled(ui, title.translate(vec2(dx_new, 0.)), &t.title, 16., Weight::Semibold, WHITE, chosen);
                ui.clip = clip.intersect(ar);
                if let Some(old) = &old {
                    ui.opacity = base * old_alpha;
                    text(
                        ui,
                        ar.translate(vec2(dx_old, 0.)),
                        &old.artist_names,
                        14.,
                        Weight::Regular,
                        MUTED,
                    );
                }
                ui.opacity = base * new_alpha;
                text(
                    ui,
                    ar.translate(vec2(dx_new, 0.)),
                    &t.artist_names,
                    14.,
                    Weight::Regular,
                    MUTED,
                );
                ui.opacity = base;
                ui.clip = clip;
            } else {
                let (r, h) = hit(ui, "title", title, &t.title);
                let mark = copies::titled(ui, title, &t.title, 16., Weight::Semibold, WHITE.lerp(accent_color(), h), chosen);
                self.tell_why(ui, mark, t);
                if r.clicked() {
                    self.expand_player(ui.ctx.time)
                }
                self.v
                    .right_targets
                    .push((cover.union(title).union(ar), Menu::track(t.clone(), None)));
                let mut artist_targets = Vec::new();
                let artist_hit = artist_links(
                    ui,
                    ui.make_id("bar-artists"),
                    ar,
                    &t.artists,
                    &t.artist_names,
                    14.,
                    Weight::Regular,
                    MUTED,
                    &mut artist_targets,
                );
                for (rect, artist) in artist_targets {
                    self.v.right_targets.push((rect, Menu::artist(artist)));
                }
                let mut artist_menu = false;
                if let Some(hit) = artist_hit {
                    if hit.secondary {
                        self.popup(ui.ctx, Menu::artist(hit.artist));
                        artist_menu = true;
                    } else {
                        self.open(ui.ctx, &hit.artist.uri);
                    }
                }
                secondary = self.v.menu.is_none()
                    && !artist_menu
                    && (r.secondary_clicked
                        || ui.ctx.input.secondary_clicked
                            && ui.ctx.input.pointer.is_some_and(|p| {
                                cover.contains(p) || title.contains(p) || ar.contains(p)
                            }));
            }
            if !small
                && t.narration.is_none()
                && !local_files::is_local_uri(&t.uri)
            {
                let y = a.top() + if order == 1 { 10. } else { 28. };
                self.heart(ui, "fav", rect(edge - 44., y, 38., 38.), t);
                if keep && icon(ui, "keep", rect(edge - 82., y, 38., 38.), Icon::Plus, "Guardar en una playlist", matches!(&self.v.menu, Some(Menu::Keep(_)))) {
                    self.popup(ui.ctx, Menu::Keep(Box::new(t.clone())));
                }
            }
            if secondary && t.narration.is_none() {
                self.popup(ui.ctx, Menu::track(t.clone(), None))
            }
        } else {
            self.cover(ui, cover, &ImageSet::default(), false, Icon::Heart);
            let tx = cover.right() + 13.;
            let tw = edge - tx - 2.;
            text(
                ui,
                rect(tx, a.top() + 17., tw, 28.),
                tr("Liked Songs"),
                16.,
                Weight::Semibold,
                WHITE,
            );
            text(
                ui,
                rect(tx, a.top() + 41., tw, 22.),
                tr("Ready to play"),
                14.,
                Weight::Regular,
                MUTED,
            );
            if hit(ui, "liked", cover, tr("Liked Songs")).0.clicked() {
                self.go(Route::item(LIKED))
            }
        }
        let y = a.top() + if order == 0 { 11. } else { 25. };
        if play(
            ui,
            "play",
            rect(x - 22., y, 44., 44.),
            audio.is_playing(),
            audio.audio_loading || self.v.pending_play.is_some(),
        ) {
            self.toggle()
        }
        // Near enough for all of them to fit beside the song.
        let [near, mid, far] = if small { [47., 83., 118.] } else { [55., 100., 142.] };
        if audio.context_uri != rustify_core::dj::URI && part_shown(6, false) {
            self.star_toggle(ui, "star-mode", rect(x - far - 19., y + 3., 38., 38.));
        }
        for (dx, i, s, on) in [
            (
                -mid,
                if audio.magic { Icon::ShuffleMagic } else { Icon::Shuffle },
                if audio.magic { "Aleatorio mágico" } else { tr("Shuffle") },
                audio.shuffle,
            ),
            (-near, Icon::Backward, tr("Previous"), false),
            (near, Icon::Forward, tr("Next"), false),
            (
                mid,
                if audio.repeat == RepeatMode::Track {
                    Icon::RepeatOne
                } else {
                    Icon::Repeat
                },
                tr("Repeat"),
                audio.repeat != RepeatMode::Off,
            ),
        ] {
            if audio.context_uri == rustify_core::dj::URI
                && matches!(i, Icon::Shuffle | Icon::ShuffleMagic | Icon::Repeat | Icon::RepeatOne)
            {
                if dx > 0.
                    && audio
                        .now_playing
                        .as_ref()
                        .is_some_and(|t| t.narration.is_some())
                    && icon(
                        ui,
                        "skip-dj",
                        rect(x + dx - 19., y + 3., 38., 38.),
                        Icon::Music,
                        tr("Skip speech"),
                        false,
                    )
                {
                    self.dj_skip_speech(ui.ctx);
                }
                continue;
            }
            if icon(ui, s, rect(x + dx - 19., y + 3., 38., 38.), i, s, on) {
                match i {
                    Icon::Shuffle | Icon::ShuffleMagic => self.toggle_shuffle_active(),
                    Icon::Backward => self.skip(-1),
                    Icon::Forward => self.skip(1),
                    _ => self.cycle_repeat_active(),
                }
            }
        }
        match order {
            0 => self.progress(ui, rect(line, a.top() + 55., width, 32.)),
            1 => self.progress(ui, rect(cover.right() + 2., a.top() + 58., end - cover.right() - 6., 32.)),
            _ => {
                if cut > 0. {
                    let [one, two] = cuts(a);
                    let from = one + look::style().seam + 18.;
                    self.progress_line(ui, rect(from, a.top() - 13., two - 18. - from, 28.));
                    return self.bar_tools(ui, a, small, step, icons, end + cut + 8., order);
                }
                let k = look::style().round;
                let inset = if look::style().bar == 1 && !look::style().boxed { 0. } else { (34. * k).clamp(6., 46.) };
                self.progress_line(ui, rect(a.left() + inset, a.top() - 13., w - 2. * inset, 28.))
            }
        }
        let start = if order == 0 { x + width * 0.5 + 5. } else { end } + if cut > 0. { cut + 8. } else { 0. };
        self.bar_tools(ui, a, small, step, icons, start, order)
    }
    /// How fast the song goes and its key, before `end`. What they take.
    fn bar_facts(&mut self, ui: &mut Ui, a: Rect, end: f32) -> f32 {
        let Some(t) = self.audio.now_playing.clone().filter(|t| t.narration.is_none()) else { return 0. };
        let f = self.sound_of(&t);
        let speed = f.bpm.filter(|_| part_shown(8, false)).map(|b| format!("{b:.0} BPM"));
        let key = f.key.filter(|_| part_shown(9, false));
        let many = speed.is_some() as u32 + key.is_some() as u32;
        if many == 0 {
            return 0.;
        }
        let said = key.map(|k| facts::key_name(k)).unwrap_or_else(|| "Velocidad y tono".into());
        let b = Rect::from_center_size(vec2(end - 32., a.center().y), vec2(56., 42.));
        let (r, h) = hit(ui, "bar-facts", b, &said);
        ui.painter().fill(b, 13., Color::white(0.07 * h));
        let mut y = b.center().y - 9. * many as f32;
        for (s, strong) in speed.iter().map(|s| (s.clone(), false)).chain(key.map(|k| (facts::wheel(k), true))) {
            let line = rect(b.left(), y, b.width(), 18.);
            if strong {
                let w = ui.ctx.measure(&s, 11., Weight::Bold).x + 12.;
                ui.painter().stroke(Rect::from_center_size(line.center(), vec2(w, 16.)), 5., 1., muted_color().fade(0.5));
            }
            center(ui, line, &s, 11., if strong { Weight::Bold } else { Weight::Medium }, MUTED);
            y += 18.;
        }
        if r.clicked() {
            self.open_tempo(ui.ctx.time);
        }
        64.
    }
    /// The volume and the buttons at the end of the player.
    #[allow(clippy::too_many_arguments)]
    fn bar_tools(&mut self, ui: &mut Ui, a: Rect, small: bool, step: f32, icons: f32, start: f32, order: usize) {
        let mut xx = icons;
        // Between the volume and the buttons.
        let edge = if xx - start > 190. { xx - self.bar_facts(ui, a, xx) } else { xx };
        let vol = (edge - start - 50.).clamp(34., if order == 0 { 193. } else if look::style().bar == 2 { 34. } else { 150. });
        // Without room for its line it's only the icon, beside the others.
        let there = part_shown(7, small);
        let vol = if !there { -6. } else if vol <= 81. { 34. } else { vol };
        let start = edge - 6. - vol;
        self.dj_button(rect(start - 43., a.center().y - 19., 38., 38.));
        if there {
            self.volume(ui, rect(start, a.top() + 30., vol, 34.));
        }
        for (n, (i, s, on)) in [
            (Icon::Window, "Mini reproductor  ·  Ctrl+M", self.floating(floats::Kind::Mini)),
            (
                Icon::TrackDetails,
                tr("Track details"),
                self.v.pane == Pane::Details,
            ),
            (
                Icon::Lyrics,
                tr("Lyrics"),
                self.v.pane == Pane::Lyrics || self.v.expanded && self.v.stage.mode == 1,
            ),
            (Icon::MusicQueue, tr("Queue"), self.v.pane == Pane::Queue),
            (Icon::Connect, tr("Connect"), self.v.pane == Pane::Connect),
            (
                if self.v.expanded {
                    Icon::ArrowsIn
                } else {
                    Icon::ArrowsOut
                },
                tr("Now Playing"),
                self.v.expanded,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if !part_shown(n, small) {
                continue;
            }
            let b = rect(xx, a.center().y - step * 0.5, step, step);
            if on && self.v.right_twice && ui.ctx.input.pointer.is_some_and(|p| b.contains(p)) {
                match i {
                    Icon::Window => self.float_home(floats::Kind::Mini),
                    _ if self.v.pane != Pane::None => self.pane_home(ui.ctx.time),
                    _ => {}
                }
            }
            if icon(ui, s, b, i, s, on) {
                match i {
                    Icon::Window => self.toggle_float(floats::Kind::Mini),
                    Icon::TrackDetails => self.v.pane = if on { Pane::None } else { Pane::Details },
                    Icon::Connect => {
                        self.v.pane = if on {
                            Pane::None
                        } else {
                            self.connect.refresh();
                            Pane::Connect
                        }
                    }
                    Icon::Lyrics if self.v.expanded => {
                        self.show_mode(if self.v.stage.mode == 1 { 0 } else { 1 }, ui.ctx.time)
                    }
                    Icon::Lyrics => self.v.pane = if on { Pane::None } else { Pane::Lyrics },
                    Icon::MusicQueue => self.v.pane = if on { Pane::None } else { Pane::Queue },
                    _ => self.expand_player(ui.ctx.time),
                }
            }
            xx += step;
        }
    }
    fn queue_group(
        &mut self,
        ui: &mut Ui,
        id: &'static str,
        label: &str,
        entries: &[QueueEntry],
        clear: bool,
    ) {
        let b = row(ui, 26.);
        if b.intersects(&ui.clip) {
            text(
                ui,
                sub(b, 0., 0., b.width() - 82., 26.),
                label,
                13.5,
                Weight::Semibold,
                accent_color(),
            );
            if clear
                && self.remote_target().is_none()
                && pill(
                    ui,
                    "clear",
                    sub(b, b.width() - 75., 0., 75., 26.),
                    tr("Clear"),
                    None,
                    false,
                )
            {
                self.player.send(PlayerCommand::ClearQueue)
            }
        }
        if entries.is_empty() {
            return;
        }
        let suggested = self.audio.suggested.clone();
        let list = ui.make_id((id, "carry"));
        let own = self.remote_target().is_none();
        let step = 58.;
        let area = row(ui, step * entries.len() as f32);
        if let Some((from, to)) = self.carry_step(ui, list, area, step, entries.len(), &|i| entries[i].key.clone()) {
            self.player.move_upcoming(entries[from].snapshot, entries[to].snapshot);
        }
        let seen = ui.opacity;
        let first = ((ui.clip.top() - area.top()) / step - 1.).floor().max(0.) as usize;
        let last = (((ui.clip.bottom() - area.top()) / step + 1.).ceil().max(0.) as usize).min(entries.len());
        for (i, entry) in entries.iter().enumerate().take(last).skip(first) {
            let t = &entry.item.track;
            let (give, part) = self.carry_shift(ui, list, i, step);
            ui.opacity = seen * part;
            let b = sub(area, 0., step * i as f32 + give, area.width(), step - 2.);
            self.v.right_targets.push((b, Menu::track(t.clone(), None)));
            let (r, h) = hit(ui, (id, &entry.key), b, &t.title);
            if own {
                self.carry_press(ui, list, i, b, &r, t, &entry.key);
            }
            ui.painter().fill(b, 12., Color::white(0.085 * h));
            self.cover(ui, sub(b, 6., 6., 44., 44.), &t.art, false, Icon::Music);
            let width = b.width() - 60. - 54.;
            if t.duration_ms > 0 {
                let long = format_ms(t.duration_ms);
                let wide = ui.ctx.measure(&long, 12., Weight::Regular).x;
                text(ui, sub(b, b.width() - 12. - wide, 18., wide + 2., 20.), &long, 12., Weight::Regular, MUTED);
            }
            let mark = copies::titled(ui, sub(b, 60., 7., width, 22.), &t.title, 15., Weight::Semibold, WHITE, suggested.contains(&t.uri));
            self.tell_why(ui, mark, t);
            text(ui, sub(b, 60., 30., width, 19.), &t.artist_names, 12.5, Weight::Regular, MUTED);
            if r.clicked() && !self.carried(list) {
                if own {
                    self.player.play_upcoming(entry.snapshot)
                } else {
                    ui.ctx.toast(Some(Icon::Info), tr("Queue is controlled on the active device."));
                }
            }
            if r.secondary_clicked {
                self.popup(ui.ctx, Menu::track(t.clone(), None))
            }
        }
        ui.opacity = seen;
        self.carry_draw(ui, list, area, step);
    }
    /// What is playing and what comes next. Drag to reorder.
    pub fn queue_list(&mut self, ui: &mut Ui, audio: &PlayerState) {
        if let Some(t) = &audio.now_playing {
            let b = row(ui, 92.);
            self.v.right_targets.push((b, Menu::track(t.clone(), None)));
            surface(ui, b, 22., 0.3);
            self.cover(ui, sub(b, 10., 10., 72., 72.), &t.art, false, Icon::Music);
            text(
                ui,
                sub(b, 96., 14., b.width() - 106., 18.),
                tr("NOW PLAYING"),
                10.5,
                Weight::Bold,
                accent_color(),
            );
            text(
                ui,
                sub(b, 96., 34., b.width() - 106., 24.),
                &t.title,
                17.,
                Weight::Bold,
                WHITE,
            );
            text(ui, sub(b, 96., 60., b.width() - 106., 20.), &t.artist_names, 13., Weight::Regular, MUTED);
            let current = hit(ui, "current", b, &t.title).0;
            if current.clicked() {
                self.v.expanded = true;
                self.v.pane = Pane::None
            } else if current.secondary_clicked {
                self.popup(ui.ctx, Menu::track(t.clone(), None))
            }
        }
        if audio.upcoming.is_empty() {
            let a = row(ui, 144.);
            center(ui, a, tr("Queue is empty"), 19., Weight::Semibold, WHITE);
            center(
                ui,
                a.translate(vec2(0., 30.)),
                tr("Add a track from its menu."),
                14.,
                Weight::Regular,
                MUTED,
            );
            return;
        }
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut entries = Vec::with_capacity(audio.upcoming.len());
        for (n, item) in audio.upcoming.iter().enumerate() {
            let count = counts.entry(item.track.uri.clone()).or_default();
            let key = format!("{}#{}", item.track.uri, *count);
            *count += 1;
            entries.push(QueueEntry {
                snapshot: n,
                key,
                item: item.clone(),
            });
        }
        let mut user = Vec::new();
        let mut context = Vec::new();
        let mut autoplay = Vec::new();
        for entry in entries {
            match entry.item.source {
                UpcomingSource::UserQueue(_) => user.push(entry),
                UpcomingSource::Context(_) => context.push(entry),
                UpcomingSource::Autoplay(_) => autoplay.push(entry),
            }
        }
        ScrollArea::new().id("songs").fade(6., 24.).grip(self.v.phone).show(ui, |ui| {
            ui.spacing = 2.;
            if !user.is_empty() {
                self.queue_group(
                    ui,
                    "queue-user",
                    tr("Next in queue"),
                    &user,
                    true,
                );
            }
            if !context.is_empty() {
                self.queue_group(
                    ui,
                    "queue-context",
                    if audio.context_label.is_empty() {
                        tr("Next up")
                    } else {
                        audio.context_label.as_str()
                    },
                    &context,
                    false,
                );
            }
            if !autoplay.is_empty() {
                self.queue_group(
                    ui,
                    "queue-autoplay",
                    tr("Autoplay"),
                    &autoplay,
                    false,
                );
            }
            // It has no end: the last ones in sight ask for more.
            let more = (audio.context_revision, audio.upcoming.len() + 64);
            let near = ui.clip.bottom() + 58. * 24. > ui.cursor.y;
            if near && self.remote_target().is_none() && self.v.asked_ahead != more {
                self.v.asked_ahead = more;
                self.player.send(PlayerCommand::ShowAhead(more.1));
            }
        })
    }
    /// A panel that grows like a drop from what opened it, over everything and next to it.
    pub fn loose_pane(&mut self, ctx: &mut Context, top: f32, bar: Rect, t: f32) {
        let pane = self.v.pane;
        if pane != Pane::None && self.v.seen_pane == Pane::None {
            // From where it was asked for, or from the player when it was a key.
            let (at, when) = self.v.touched;
            let recent = when > 0. && ctx.time - when < 0.3;
            let at = if recent { at } else { vec2(bar.right() - 190., bar.center().y) };
            self.v.pane_from = Rect::from_center_size(at, vec2(38., 38.));
        }
        let size = match if pane == Pane::None { self.v.last_pane } else { pane } {
            Pane::Lyrics => (440., 600.),
            // As tall as the window allows: it's the one that's read down.
            Pane::Queue => ((ctx.screen.width() * 0.34).clamp(400., 520.), 4000.),
            Pane::Studio => (430., 720.),
            Pane::Tempo | Pane::Equalizer | Pane::Star => (420., 690.),
            Pane::Sleep => (400., if self.v.dial.kind == 0 { 512. } else { 374. }),
            Pane::Details => (392., 680.),
            Pane::AudioOutput => (392., 470.),
            _ => (392., 540.),
        };
        let (w, h) = (ctx.screen.width(), ctx.screen.height());
        let from = self.v.pane_from;
        // Never the whole height, so there is room to take it up and down.
        let room = if size.1 > 1000. { (h - top - bar.height()) - 16. } else { (h - top - bar.height()) * 0.92 };
        let tall = ctx.animate(Id::new("pane-tall"), f32::min(size.1, room), Tuning::SMOOTH);
        let bar_top = look::style().bar_top;
        // Where it opens by itself, and what it can't leave.
        let base = frame::floating(w, h, top, bar, bar_top, from, (size.0, tall));
        let (up, down) = if bar_top { (bar.bottom() + 8., h - 10.) } else { (top, bar.top() - 8.) };
        let inside = |p: Vec2| {
            // Near an edge it goes to it, as if it pulled.
            let pull = |v: f32, a: f32, b: f32| {
                let v = v.clamp(a, b.max(a));
                if v - a < 12. { a } else if b - v < 12. { b.max(a) } else { v }
            };
            vec2(pull(p.x, 10., w - base.width() - 10.), pull(p.y, up, down - base.height()))
        };
        let name = format!("{:?}", if pane == Pane::None { self.v.last_pane } else { pane });
        if pane == Pane::None {
            self.v.pane_held = false;
        }
        let kept = self.v.panes_at.get(&name).copied();
        let mut goal = match kept {
            // Kept as a part of the window, for when its size changes.
            Some((x, y)) => Rect::from_min_size(inside(vec2(x * w - base.width() * 0.5, y * h)), base.size()),
            None => base,
        };
        if self.v.pane_held {
            if let Some(p) = ctx.input.pointer {
                // Its corner stays as far from the pointer as when it was taken.
                goal = Rect::from_min_size(inside(p - self.v.pane_grab), base.size());
                if kept.is_some() || (goal.min - base.min).length() > 5. {
                    self.v.panes_at.insert(name, (goal.center().x / w, goal.top() / h));
                } else {
                    goal = base;
                }
            }
        }
        if let Some((from, since)) = self.v.pane_home {
            let k = stage::phase(ctx.time, since, 0.46);
            if k < 1. && !ctx.theme.reduce_motion {
                goal = goal.translate((from - goal.min) * (1. - k));
                ctx.request_repaint();
            } else {
                self.v.pane_home = None;
            }
        }
        // One that was taken elsewhere comes and goes there, not from its button.
        let moved = kept.is_some();
        let from = if moved { goal.scale_from_center(0.9, 0.9) } else { from };
        // Springy on the way out, straight on the way back.
        let k = if ctx.theme.reduce_motion {
            1.
        } else {
            ctx.animate_bool(Id::new("pane-grow"), pane != Pane::None, Tuning::new(if pane == Pane::None { 0.26 } else { 0.42 }, 0.8)).clamp(0., 1.06)
        };
        let shown = from.lerp(&goal, k);
        let corner = 19. + 15. * k.min(1.);
        self.drawer(ctx, goal, shown, t, corner);
        // Anything else that is pressed closes it: not the player, nor what floats over it.
        let free = [shown.expand(4.), bar, from.expand(12.), self.v.square.at.unwrap_or(from)];
        let away = ctx.input.pressed && ctx.input.pointer.is_some_and(|p| !free.iter().any(|r| r.contains(p)));
        let covered = self.v.pop.is_some() || self.v.menu.is_some() || self.dj.open || self.updater.visible() || self.v.artist_modal.is_some();
        if away && pane != Pane::None && self.v.seen_pane != Pane::None && !self.extra.pane_pin && !moved && !covered && !self.v.pane_busy {
            self.v.pane = Pane::None;
        }
        self.v.pane_busy = ctx.any_popup();
    }
    /// The panel that's open goes back to where it opens by itself.
    pub fn pane_home(&mut self, now: f64) {
        if self.v.panes_at.remove(&format!("{:?}", self.v.pane)).is_some() {
            self.v.pane_home = Some((self.v.pane_rect.min, now));
            self.v.pane_held = false;
        }
    }
    /// `a` is where it will be and `shown` what there is of it now.
    pub fn drawer(&mut self, ctx: &mut Context, a: Rect, shown: Rect, pane_t: f32, corner: f32) {
        if self.v.pane != Pane::None {
            self.v.last_pane = self.v.pane
        }
        self.v.pane_rect = a;
        let pane = self.v.last_pane;
        let loose = look::style().panes == 0;
        Panel::new("drawer", shown)
            .presence(pane_t)
            .order(Order::Popover)
            .padding(17.)
            .corner(corner)
            .show(ctx, |ui| {
                if loose {
                    ui.clip = shown;
                    ui.opacity *= ((pane_t - 0.4) / 0.6).clamp(0., 1.);
                } else {
                    ui.clip = a.scale_from_center(0.86 + 0.14 * pane_t, 0.64 + 0.36 * pane_t);
                }
                look::wave_in(ui, shown, corner, shown, style::place::PANES, 1.);
                ui.in_rect("inside", a.shrink(17.), |ui| {
                let b = row(ui, 40.);
                if loose {
                    // Its header carries it around.
                    let grab = ui.interact(ui.make_id("pane-grab"), rect(a.left(), a.top(), a.width(), 52.), Sense::Drag);
                    if let Some(p) = ui.ctx.input.pointer.filter(|_| grab.pressed) {
                        self.v.pane_grab = p - a.min;
                        self.v.pane_held = self.v.pane != Pane::None;
                    }
                    self.v.pane_held &= grab.held;
                    if grab.hovered && self.v.right_twice {
                        self.pane_home(ui.ctx.time);
                    }
                }
                if pane == Pane::Queue {
                    let tabs = sub(b, 0., 1., b.width() - if self.v.phone { 44. } else { 84. }, 36.);
                    let at = sub(b, b.width() - 78., 2., 36., 36.);
                    if !self.v.phone && icon(ui, "queue-out", at, Icon::Window, "Abrir en su propia ventana", self.floating(floats::Kind::Queue)) {
                        self.toggle_float(floats::Kind::Queue);
                        self.v.pane = Pane::None;
                    }
                    ui.in_rect("queue-tabs", tabs, |ui| {
                        ui.add(
                            Segmented::new(&mut self.v.history_tab, &[tr("Queue"), tr("Recents")])
                                .width(tabs.width()),
                        )
                    });
                } else if matches!(pane, Pane::Connect | Pane::AudioOutput | Pane::Details | Pane::Studio | Pane::Tempo | Pane::Equalizer | Pane::Sleep | Pane::Star) {
                    let title = match pane {
                        Pane::Connect => tr("Connect"),
                        Pane::AudioOutput => tr("Audio output"),
                        Pane::Studio => "Personalizar",
                        Pane::Tempo => "Velocidad y tono",
                        Pane::Equalizer => tr("Equalizer"),
                        Pane::Sleep => "Temporizador",
                        Pane::Star => "Tu estrella",
                        _ => tr("Now Playing"),
                    };
                    text(
                        ui,
                        sub(b, 0., 0., b.width() - 82., 40.),
                        title,
                        21.,
                        Weight::Bold,
                        WHITE,
                    );
                } else {
                    text(ui, b, tr("Lyrics"), 23., Weight::Bold, WHITE);
                    if icon(
                        ui,
                        "expand",
                        sub(b, b.width() - 80., 2., 36., 36.),
                        Icon::Expand,
                        tr("Expand lyrics"),
                        false,
                    ) {
                        self.v.pane = Pane::None;
                        self.v.expanded = true;
                        self.show_mode(1, ui.ctx.time)
                    }
                    let at = sub(b, b.width() - 124., 2., 36., 36.);
                    if !self.v.phone && icon(ui, "lyric-out", at.translate(vec2(-44., 0.)), Icon::Window, "Abrir en su propia ventana", self.floating(floats::Kind::Lyrics)) {
                        self.toggle_float(floats::Kind::Lyrics);
                        self.v.pane = Pane::None;
                    }
                    if icon(ui, "lyric-look", at, Icon::Sliders, "Estilo y traducción", self.v.pop == Some(panels::Pop::Lyrics)) {
                        self.toggle_pop(panels::Pop::Lyrics, at);
                    }
                }
                if icon(
                    ui,
                    "close",
                    sub(b, b.width() - 36., 2., 36., 36.),
                    Icon::Close,
                    tr("Close"),
                    false,
                ) {
                    self.v.pane = Pane::None
                }
                if loose && matches!(pane, Pane::Studio | Pane::Tempo | Pane::Equalizer | Pane::Sleep | Pane::Star | Pane::Details | Pane::Connect | Pane::AudioOutput) {
                    let at = sub(b, b.width() - 76., 2., 36., 36.);
                    if icon(ui, "pane-pin", at, Icon::Pin, "Dejarlo abierto", self.extra.pane_pin) {
                        self.extra.pane_pin ^= true;
                        self.save();
                    }
                }
                let audio = self.audio.clone();
                if pane == Pane::Connect {
                    self.connect_pane(ui);
                    return;
                }
                if pane == Pane::AudioOutput {
                    self.devices(ui);
                    return;
                }
                if pane == Pane::Sleep {
                    self.sleep_pane(ui);
                    return;
                }
                if pane == Pane::Equalizer {
                    self.eq_pane(ui);
                    return;
                }
                if pane == Pane::Tempo {
                    self.tempo(ui);
                    return;
                }
                if pane == Pane::Star {
                    self.my_star_pane(ui);
                    return;
                }
                if pane == Pane::Studio {
                    self.studio(ui);
                    return;
                }
                if pane == Pane::Details {
                    self.companion(ui);
                    return;
                }
                if pane == Pane::Queue {
                    if self.v.history_tab == 1 {
                        self.recent_drawer(ui);
                        return;
                    }
                    self.queue_list(ui, &audio)
                } else {
                    if let Some(song) = &audio.now_playing {
                        self.verse(ui, ui.available(), song, audio.position_ms, false, false)
                    } else {
                        empty(
                            ui,
                            Icon::Mic,
                            tr("Lyrics"),
                            tr("Select a song from Spotify."),
                        )
                    }
                }
                });
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lyric_boundaries() {
        let mut l = lyrics::Lyrics::default();
        l.lines = vec![
            lyrics::LyricLine {
                start_ms: 600,
                ..Default::default()
            },
            lyrics::LyricLine {
                start_ms: 1400,
                ..Default::default()
            },
        ];
        assert_eq!(active_line(&l, 501), None);
        assert_eq!(active_line(&l, 600), Some(0));
        assert_eq!(active_line(&l, 1400), Some(1));
        l.sync_type = "UNSYNCED".into();
        assert_eq!(active_line(&l, 1400), None)
    }
    #[test]
    fn progress_updates_once_per_playback_tick() {
        assert_eq!(displayed_progress(124, 1000, None), 0.);
        assert_eq!(displayed_progress(125, 1000, None), 0.125);
        assert_eq!(displayed_progress(999, 1000, None), 0.875);
        assert_eq!(displayed_progress(999, 1000, Some(0.42)), 0.42);
    }
    #[test]
    fn canvas_metadata_errors_are_retried_not_cached_missing() {
        let mut m = Movie::default();
        m.meta_failed(10.);
        assert_eq!(m.available, None);
        assert!(!m.meta_due(11.4));
        assert!(m.meta_due(12.));
        m.meta_failed(12.);
        assert!(!m.meta_due(15.9));
        assert!(m.meta_due(16.));
        m.meta_loaded(reel::Clip::Video("a".into(), false));
        assert_eq!(m.available, Some(true));
        // One that may start later waits for its times, and goes if it isn't the same.
        assert!(!m.ready());
        m.timed(vec![(0, 12_000), (90_000, 15_000)]);
        assert!(m.ready() && m.at(1_000) == 13. && m.at(100_000) == 115.);
        m.times = None;
        m.timed(vec![]);
        assert_eq!(m.available, Some(false));
        m.meta_loaded(reel::Clip::Video("a".into(), true));
        assert!(m.info.is_some());
        assert!(m.meta_due(0.));
        m.meta_missing();
        assert_eq!(m.available, Some(false));
        assert!(m.info.is_none());
    }
    #[test]
    fn canvas_tokens_and_video_failures_keep_canvas_known() {
        let mut m = Movie::default();
        let first = m.next_token();
        let second = m.next_token();
        assert!(second > first);
        m.meta_loaded(reel::Clip::Video("a".into(), true));
        m.video_failed(5.);
        assert_eq!(m.available, Some(true));
        assert!(!m.video_due(6.4));
        assert!(m.video_due(6.5));
        m.video_failed(7.);
        assert_eq!(m.available, Some(true));
        m.video_failed(12.);
        assert_eq!(m.available, Some(false));
        assert!(!m.video_due(100.));
        m.video_loaded(reel::Reel::start(reel::Source::Loop(vec![]), 0., false));
        assert_eq!(m.available, Some(true));
        assert!(m.reel.is_some() && m.picture.is_none());
        assert!(m.video_due(20.));
    }
}
