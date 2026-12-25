//! Finds where one recording is inside another, by when its sounds begin. It's how a video
//! or another copy goes on from the same instant of the song, whatever was put before it.
use crate::StreamDecoder;

/// Steps a second.
const RATE: f32 = 50.;
const BANDS: usize = 4;
/// How much each band grows at each step.
pub type Onsets = Vec<[f32; BANDS]>;

/// Samples a second of the wave that's kept to tell the exact instant.
pub const FINE: f32 = 8000.;
/// How something sounds: enough to find it elsewhere to the millisecond.
#[derive(Default)]
pub struct Sound {
    pub on: Onsets,
    /// How loud each band is at each step, as a logarithm.
    pub levels: Onsets,
    pub wave: Vec<f32>,
}
impl Sound {
    pub fn secs(&self) -> f32 {
        self.on.len() as f32 / RATE
    }
}
/// Listens to `secs` seconds and keeps its wave too.
pub fn listen(d: &mut StreamDecoder, secs: f32) -> Sound {
    let (rate, channels) = (d.sample_rate() as f32, d.channels.max(1));
    let mut ear = Ear::new(rate);
    let mut fine = Fine::new(rate);
    let most = (secs * RATE) as usize;
    while ear.out.len() < most {
        for frame in d.samples().chunks_exact(channels) {
            let x = frame.iter().sum::<f32>() / channels as f32;
            ear.hear(x);
            fine.hear(x);
        }
        if !matches!(d.advance(), Ok(true)) {
            break;
        }
    }
    Sound { on: ear.out, levels: ear.levels, wave: fine.out }
}
/// The middle of the sound at [`FINE`] samples a second, whatever rate it comes at.
struct Fine {
    k: [f32; 3],
    z: [f32; 3],
    /// How many samples of its own each one of ours is, and what's left to the next.
    step: f64,
    left: f64,
    last: f32,
    out: Vec<f32>,
}
impl Fine {
    fn new(rate: f32) -> Self {
        let k = [2600., 2600., 150.].map(|f: f32| 1. - (-std::f32::consts::TAU * f / rate).exp());
        Self { k, z: [0.; 3], step: (rate / FINE) as f64, left: 0., last: 0., out: Vec::new() }
    }
    fn hear(&mut self, x: f32) {
        self.z[0] += (x - self.z[0]) * self.k[0];
        self.z[1] += (self.z[0] - self.z[1]) * self.k[1];
        self.z[2] += (self.z[1] - self.z[2]) * self.k[2];
        let y = self.z[1] - self.z[2];
        while self.left <= 0. {
            self.out.push(y + (self.last - y) * -self.left as f32);
            self.left += self.step;
        }
        self.left -= 1.;
        self.last = y;
    }
}
/// Listens to `secs` seconds from where the decoder is.
pub fn onsets(d: &mut StreamDecoder, secs: f32) -> Onsets {
    let (rate, channels) = (d.sample_rate() as f32, d.channels.max(1));
    let mut ear = Ear::new(rate);
    let most = (secs * RATE) as usize;
    while ear.out.len() < most {
        for frame in d.samples().chunks_exact(channels) {
            ear.hear(frame.iter().sum::<f32>() / channels as f32);
        }
        if !matches!(d.advance(), Ok(true)) {
            break;
        }
    }
    ear.out.truncate(most);
    ear.out
}
struct Ear {
    /// Three splits: low, middle, high.
    k: [f32; 3],
    low: [f32; 3],
    sum: [f32; BANDS],
    last: [f32; BANDS],
    step: f32,
    left: f32,
    out: Onsets,
    levels: Onsets,
}
impl Ear {
    fn new(rate: f32) -> Self {
        let k = [180., 900., 3500.].map(|f: f32| 1. - (-std::f32::consts::TAU * f / rate).exp());
        Self { k, low: [0.; 3], sum: [0.; BANDS], last: [-9.; BANDS], step: rate / RATE, left: rate / RATE, out: Vec::new(), levels: Vec::new() }
    }
    fn hear(&mut self, x: f32) {
        for i in 0..3 {
            self.low[i] += (x - self.low[i]) * self.k[i];
        }
        let l = self.low;
        for (s, v) in self.sum.iter_mut().zip([l[0], l[1] - l[0], l[2] - l[1], x - l[2]]) {
            *s += v * v;
        }
        self.left -= 1.;
        if self.left <= 0. {
            self.left += self.step;
            let mut now = [0.; BANDS];
            for i in 0..BANDS {
                // As loudness, with a floor so silence says nothing.
                let v = (self.sum[i] / self.step + 1e-7).ln();
                now[i] = (v - self.last[i]).clamp(-1., 4.).max(-0.3);
                self.last[i] = v;
                self.sum[i] = 0.;
            }
            self.out.push(now);
            self.levels.push(self.last);
        }
    }
}
/// How far ahead in `b` is what `a` has at `from` for `len` seconds, looking no further than
/// `reach` seconds, and how sure it is (0 to 1).
pub fn find(a: &Onsets, b: &Onsets, from: f32, len: f32, reach: f32) -> Option<(i64, f32)> {
    let (ms, top, other) = nearest(a, b, from, len, reach)?;
    // A song that repeats itself looks alike in many places: the true one stands out.
    (top >= 0.35 && top - other >= 0.06).then_some((ms, top))
}
/// The same for two copies of a recording, by their waves: exact, so that going from one to the
/// other isn't heard. Those that aren't the same recording are only as near as their hits say.
pub fn together(a: &Sound, b: &Sound, from: f32, len: f32, reach: f32) -> Option<i64> {
    let sure = find(&a.on, &b.on, from, len, reach);
    let guess = sure.map(|f| f.0).or_else(|| nearest(&a.on, &b.on, from, len, reach).map(|f| f.0));
    for ms in guess.into_iter().chain([0]) {
        let (exact, wave) = fine(a, b, ms as f64);
        if wave > 0.55 {
            return Some(exact.round() as i64);
        }
    }
    sure.map(|f| f.0)
}
/// Where in a song a clip of it is.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub ms: f64,
    /// How alike the hits are, and the waves themselves, which only are when it's the very
    /// same recording: then `ms` is exact.
    pub alike: f32,
    pub wave: f32,
}
/// Where in `song` a clip cut from it starts. Parts that sound alike, as each chorus does,
/// are told apart by their wave.
pub fn place(clip: &Sound, song: &Sound) -> Option<Place> {
    // Clips fade in and out.
    let from = 1.5;
    let long = clip.secs() - 3.;
    let (first, scores) = scores(&clip.on, &song.on, from, long, song.secs())?;
    let coarse = |i: usize| (first + i) as f64 * 1000. / RATE as f64 - from as f64 * 1000.;
    let mut order: Vec<usize> = (0..scores.len())
        .filter(|&i| (i == 0 || scores[i - 1] <= scores[i]) && scores.get(i + 1).is_none_or(|n| *n < scores[i]))
        .collect();
    order.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]));
    let top = *order.first()?;
    order.retain(|i| scores[*i] > scores[top] * 0.5);
    let mut best = Place { ms: coarse(top), alike: scores[top], wave: 0. };
    for i in order.into_iter().take(8) {
        let (ms, wave) = fine(clip, song, coarse(i));
        if wave > best.wave {
            best = Place { ms: if wave > 0.25 { ms } else { best.ms }, alike: if wave > 0.25 { scores[i] } else { best.alike }, wave };
        }
        if wave > 0.9 {
            break;
        }
    }
    Some(best)
}
/// Slides the clip's wave over the song's near `ms`: where they fit, and how well.
fn fine(clip: &Sound, song: &Sound, ms: f64) -> (f64, f32) {
    const AROUND: isize = (FINE * 0.045) as isize;
    let size = (FINE * 3.) as usize;
    let near = (ms * FINE as f64 / 1000.).round() as isize;
    let mut sum = vec![0f32; 2 * AROUND as usize + 1];
    let mut n = 0.;
    for part in [0.15, 0.38, 0.62, 0.82] {
        let from = (clip.wave.len() as f32 * part) as usize;
        let Some(w) = clip.wave.get(from..from + size) else { continue };
        let at = from as isize + near - AROUND;
        let Some(s) = usize::try_from(at).ok().and_then(|a| song.wave.get(a..a + size + sum.len())) else { continue };
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let mine = power(w);
        for (lag, out) in sum.iter_mut().enumerate() {
            let s = &s[lag..lag + size];
            // In pieces, so that it's done several at once.
            let dot: f32 = w.chunks_exact(16).zip(s.chunks_exact(16)).fold([0f32; 16], |mut a, (x, y)| {
                for i in 0..16 {
                    a[i] += x[i] * y[i];
                }
                a
            }).iter().sum();
            *out += dot / (mine * power(s)).sqrt().max(1e-9);
        }
        n += 1.;
    }
    let Some(i) = (0..sum.len()).max_by(|a, b| sum[*a].total_cmp(&sum[*b])).filter(|_| n > 0.) else { return (ms, 0.) };
    let bend = match (i.checked_sub(1).map(|i| sum[i]), sum.get(i + 1)) {
        (Some(l), Some(r)) if l + r < 2. * sum[i] => 0.5 * (l - r) / (l + r - 2. * sum[i]),
        _ => 0.,
    };
    ((near as f64 + i as f64 - AROUND as f64 + bend as f64) * 1000. / FINE as f64, sum[i] / n)
}
/// The likest place, how alike it is, and how much the next one is.
fn nearest(a: &Onsets, b: &Onsets, from: f32, len: f32, reach: f32) -> Option<(i64, f32, f32)> {
    let (first, scores) = scores(a, b, from, len, reach)?;
    let from = (from * RATE) as usize;
    let best = (0..scores.len()).max_by(|x, y| scores[*x].total_cmp(&scores[*y]))?;
    let top = scores[best];
    let near = (RATE * 0.12) as usize;
    let other = scores.iter().enumerate().filter(|(i, _)| i.abs_diff(best) > near).map(|(_, s)| *s).fold(0., f32::max);
    // Between two steps, where the peak really is.
    let part = match (best.checked_sub(1).and_then(|i| scores.get(i)), scores.get(best + 1)) {
        (Some(l), Some(r)) if l + r < 2. * top => 0.5 * (l - r) / (l + r - 2. * top),
        _ => 0.,
    };
    let ms = ((first + best) as f32 + part - from as f32) * 1000. / RATE;
    Some((ms.round() as i64, top.min(1.), other))
}
/// How alike `a` is to each place of `b`, and which the first of them is.
fn scores(a: &Onsets, b: &Onsets, from: f32, len: f32, reach: f32) -> Option<(usize, Vec<f32>)> {
    let (from, len) = ((from * RATE) as usize, (len * RATE) as usize);
    let w = a.get(from..(from + len).min(a.len())).filter(|w| w.len() as f32 > RATE * 5.)?;
    let len = w.len();
    let mean = |x: &[[f32; BANDS]]| {
        let mut m = [0.; BANDS];
        for f in x {
            for i in 0..BANDS {
                m[i] += f[i] / x.len() as f32;
            }
        }
        m
    };
    let flat = |x: &[[f32; BANDS]]| -> Vec<f32> {
        let m = mean(x);
        x.iter().flat_map(|f| std::array::from_fn::<f32, BANDS, _>(|i| f[i] - m[i])).collect()
    };
    let (w, all) = (flat(w), flat(b));
    let power = w.iter().map(|v| v * v).sum::<f32>().sqrt();
    if power < 1. || all.len() < w.len() {
        return None;
    }
    let mut sums = vec![0f64; b.len() + 1];
    for i in 0..b.len() {
        sums[i + 1] = sums[i] + all[i * BANDS..(i + 1) * BANDS].iter().map(|v| (v * v) as f64).sum::<f64>();
    }
    let reach = (reach * RATE) as usize;
    let first = from.saturating_sub(reach);
    let last = (from + reach).min(b.len() - len);
    if first > last {
        return None;
    }
    let scores: Vec<f32> = (first..=last)
        .map(|at| {
            let there = ((sums[at + len] - sums[at]) as f32).sqrt();
            let dot: f32 = w.iter().zip(&all[at * BANDS..]).map(|(x, y)| x * y).sum();
            dot / (power * there).max(1e-3)
        })
        .collect();
    Some((first, scores))
}
/// The times of `b` for those of `a`: from each moment of `a`, in ms, how much further `b` is.
/// A video may have a pause or a scene in the middle, so it's looked for all along.
pub fn map(a: &Onsets, b: &Onsets) -> Vec<(u64, i64)> {
    let long = a.len() as f32 / RATE;
    let size = 22f32.min(long * 0.3);
    let reach = (b.len() as f32 / RATE).max(long);
    let mut out: Vec<(f32, i64)> = Vec::new();
    let n = ((long / 40.) as usize).clamp(3, 8);
    for i in 0..n {
        let at = (long - size) * (0.04 + 0.9 * i as f32 / (n - 1) as f32);
        let Some((ms, _)) = find(a, b, at, size, reach) else { continue };
        match out.last() {
            Some((_, before)) if ms.abs_diff(*before) <= 45 => {}
            // Songs go on: a video doesn't go back.
            Some((_, before)) if ms < *before - 400 => {}
            Some((since, before)) => {
                // Where it changes, closer and closer.
                let (mut lo, mut hi) = (*since, at);
                for _ in 0..5 {
                    let mid = (lo + hi) * 0.5;
                    let close = |ms: i64| find(a, b, mid, 7., reach).is_some_and(|f| f.0.abs_diff(ms) <= 90);
                    if close(*before) {
                        lo = mid
                    } else {
                        hi = mid
                    }
                }
                out.push((hi, ms));
            }
            None => out.push((at, ms)),
        }
    }
    if let Some(f) = out.first_mut() {
        f.0 = 0.;
    }
    out.into_iter().map(|(at, ms)| ((at * 1000.) as u64, ms)).collect()
}
/// What to add at this moment of the song.
pub fn shift(map: &[(u64, i64)], ms: u64) -> i64 {
    map.iter().rev().find(|(at, _)| *at <= ms).or(map.first()).map_or(0, |m| m.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Hits at moments that don't repeat, each with its own color.
    fn song(secs: usize, seed: u64) -> Vec<f32> {
        let mut x = vec![0f32; secs * 24000];
        let mut s = seed;
        let mut next = move || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as f32 / (1u64 << 31) as f32
        };
        let mut at = 0.;
        while (at as usize) < x.len() {
            let (f, loud) = (60. * 2f32.powf(next() * 6.5), 0.2 + 0.6 * next());
            for i in 0..7000.min(x.len() - at as usize) {
                let t = i as f32 / 24000.;
                x[at as usize + i] += loud * (-t * 14.).exp() * (std::f32::consts::TAU * f * t).sin();
            }
            at += 24000. * (0.12 + 0.4 * next());
        }
        x
    }
    fn hear(x: &[f32]) -> Onsets {
        let mut e = Ear::new(24000.);
        x.iter().for_each(|v| e.hear(*v));
        e.out
    }
    #[test]
    fn two_copies_go_together_to_the_millisecond() {
        let whole = |x: &[f32]| {
            let (mut ear, mut fine) = (Ear::new(24000.), Fine::new(24000.));
            for v in x {
                ear.hear(*v);
                fine.hear(*v);
            }
            Sound { on: ear.out, levels: ear.levels, wave: fine.out }
        };
        let a = song(40, 7);
        // Quieter, duller, and later by something that isn't a whole step.
        for late in [0, 137, 1_013, 2_491] {
            let mut low = 0.;
            let mut b = vec![0.; late * 24];
            b.extend(a.iter().map(|v| { low += (v - low) * 0.8; low * 0.5 }));
            let ms = together(&whole(&a), &whole(&b), 9., 26., 8.).unwrap();
            assert!((ms - late as i64).abs() <= 1, "{ms} for {late}");
        }
    }
    #[test]
    fn finds_the_song_inside_its_video() {
        let a = song(120, 7);
        // Twelve and a third seconds of another thing, then the song, quieter and duller,
        // with a pause of three seconds past the middle.
        let mut b = song(12, 99);
        b.extend(vec![0.; 8000]);
        let mut low = 0.;
        let dull: Vec<f32> = a.iter().map(|v| { low += (v - low) * 0.6; low * 0.4 }).collect();
        b.extend(&dull[..70 * 24000]);
        b.extend(vec![0.; 3 * 24000]);
        b.extend(&dull[70 * 24000..]);
        let m = map(&hear(&a), &hear(&b));
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(m[0].1.abs_diff(12_333) < 25 && m[1].1.abs_diff(15_333) < 25, "{m:?}");
        assert!(m[1].0.abs_diff(70_000) < 5_000, "{m:?}");
        assert_eq!(shift(&m, 10_000), m[0].1);
        assert_eq!(shift(&m, 100_000), m[1].1);
    }
    #[test]
    fn another_song_is_not_it() {
        assert!(map(&hear(&song(90, 7)), &hear(&song(100, 8))).is_empty());
        assert_eq!(shift(&[], 5), 0);
    }
}
