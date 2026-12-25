//! What a song is like, measured from its own sound while it's read: how fast it goes, how
//! loud it is and its key.
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// Beats per minute, once it's clear.
    pub bpm: Option<f32>,
    /// How loud it is as a whole, in LUFS.
    pub loud: Option<f32>,
    /// The semitone over C, and whether it's minor.
    pub key: Option<(u8, bool)>,
    /// Seconds listened to.
    pub secs: f32,
}

/// Steps a second of the pulse.
const RATE: f32 = 100.;
/// With this much heard nothing changes anymore.
const ENOUGH: f32 = 150.;
/// Samples of each look at the notes, at about 11 kHz.
const NOTES: usize = 4096;
const LOWEST: i32 = 45;
const COUNT: usize = 48;

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
impl Biquad {
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
    /// The two filters of ITU-R BS.1770, for any rate.
    fn weighting(rate: f32) -> [Self; 2] {
        let make = |f: f32, q: f32, b: &dyn Fn(f32) -> [f32; 3]| {
            let k = (std::f32::consts::PI * f / rate).tan();
            let a0 = 1. + k / q + k * k;
            Self { b: b(k).map(|v| v / a0), a: [2. * (k * k - 1.) / a0, (1. - k / q + k * k) / a0], z: [0.; 2] }
        };
        let (vh, vb, q) = (1.584_865f32, 1.258_721f32, 0.707_175f32);
        let shelf = make(1_681.974_5, q, &|k| [vh + vb * k / q + k * k, 2. * (k * k - vh), vh - vb * k / q + k * k]);
        let (f, q) = (38.135_47f32, 0.500_327f32);
        let mut high = make(f, q, &|_| [0.; 3]);
        high.b = [1., -2., 1.];
        [shelf, high]
    }
}

pub struct Study {
    rate: f32,
    weigh: [[Biquad; 2]; 2],
    /// The power of each 100 ms, to join them four by four.
    power: f64,
    count: usize,
    blocks: Vec<f32>,
    // The pulse.
    low: [f32; 2],
    k: [f32; 2],
    sum: [f32; 3],
    last: [f32; 3],
    power_now: [f32; 3],
    left: f32,
    pulse: Vec<f32>,
    // The notes.
    every: usize,
    held: f32,
    n: usize,
    notes: Vec<f32>,
    chroma: [f32; 12],
    said: f32,
    facts: Facts,
}
impl Study {
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(8_000) as f32;
        let k = [160., 2_400.].map(|f: f32| 1. - (-TAU * f / rate).exp());
        Self {
            rate,
            weigh: [Biquad::weighting(rate); 2],
            power: 0.,
            count: 0,
            blocks: Vec::new(),
            low: [0.; 2],
            k,
            sum: [0.; 3],
            last: [-9.; 3],
            power_now: [0.; 3],
            left: rate / RATE,
            pulse: Vec::new(),
            every: (rate / 11_025.).round().max(1.) as usize,
            held: 0.,
            n: 0,
            notes: Vec::with_capacity(NOTES),
            chroma: [0.; 12],
            said: 0.,
            facts: Facts::default(),
        }
    }
    /// Listens to a piece. True when there's something new to say.
    pub fn hear(&mut self, piece: &[f32], channels: usize) -> bool {
        if self.facts.secs >= ENOUGH || channels == 0 {
            return false;
        }
        for frame in piece.chunks_exact(channels) {
            let (l, r) = (frame[0], frame.get(1).copied().unwrap_or(frame[0]));
            self.weight(l, r);
            let x = (l + r) * 0.5;
            self.beat(x);
            self.note(x);
        }
        self.facts.secs += (piece.len() / channels) as f32 / self.rate;
        // Every so often, so that it costs next to nothing.
        if self.facts.secs < 12. || self.facts.secs - self.said < 10. {
            return false;
        }
        self.said = self.facts.secs;
        self.facts.loud = self.loudness();
        self.facts.bpm = tempo(&self.pulse);
        self.facts.key = key(&self.chroma);
        true
    }
    pub fn facts(&self) -> Facts {
        self.facts
    }
    fn weight(&mut self, l: f32, r: f32) {
        for (x, [a, b]) in [l, r].into_iter().zip(&mut self.weigh) {
            let y = b.run(a.run(x));
            self.power += (y * y) as f64;
        }
        self.count += 1;
        if self.count >= (self.rate / 10.) as usize {
            self.blocks.push((self.power / self.count as f64) as f32);
            (self.power, self.count) = (0., 0);
        }
    }
    /// The whole's loudness, without its silences and its quietest parts.
    fn loudness(&self) -> Option<f32> {
        let joined: Vec<f32> = self.blocks.windows(4).map(|w| w.iter().sum::<f32>() * 0.25).collect();
        let level = |p: f32| -0.691 + 10. * p.max(1e-12).log10();
        let mean = |over: f32| {
            let (mut sum, mut n) = (0f64, 0);
            for p in joined.iter().filter(|p| level(**p) > over) {
                sum += *p as f64;
                n += 1;
            }
            (n > 0).then(|| level((sum / n as f64) as f32))
        };
        mean(mean(-70.)? - 10.)
    }
    fn beat(&mut self, x: f32) {
        self.low[0] += (x - self.low[0]) * self.k[0];
        self.low[1] += (x - self.low[1]) * self.k[1];
        let l = self.low;
        for (s, v) in self.sum.iter_mut().zip([l[0], l[1] - l[0], x - l[1]]) {
            *s += v * v;
        }
        self.left -= 1.;
        if self.left <= 0. {
            self.left += self.rate / RATE;
            let mut grown = 0.;
            for i in 0..3 {
                // Over some 40 ms, so that notes trembling against each other aren't beats.
                self.power_now[i] += (self.sum[i] * RATE / self.rate - self.power_now[i]) * 0.3;
                let v = (self.power_now[i] + 1e-6).ln();
                grown += (v - self.last[i] - 0.05).clamp(0., 3.);
                self.last[i] = v;
                self.sum[i] = 0.;
            }
            self.pulse.push(grown);
        }
    }
    fn note(&mut self, x: f32) {
        self.held += x;
        self.n += 1;
        if self.n < self.every {
            return;
        }
        self.notes.push(self.held / self.n as f32);
        (self.held, self.n) = (0., 0);
        if self.notes.len() < NOTES {
            return;
        }
        let rate = self.rate / self.every as f32;
        for (i, x) in self.notes.iter_mut().enumerate() {
            *x *= 0.5 - 0.5 * (TAU * i as f32 / NOTES as f32).cos();
        }
        let mut now = [0.; 12];
        for i in 0..COUNT {
            let note = LOWEST + i as i32;
            let w = TAU * 440. * 2f32.powf((note - 69) as f32 / 12.) / rate;
            let c = 2. * w.cos();
            let (mut a, mut b) = (0f32, 0f32);
            for x in &self.notes {
                let s = x + c * a - b;
                b = a;
                a = s;
            }
            now[note.rem_euclid(12) as usize] += (a * a + b * b - c * a * b).max(0.).sqrt();
        }
        // Each look counts the same, loud or not.
        let most = now.iter().copied().fold(0., f32::max);
        if most > 0.5 {
            for (sum, v) in self.chroma.iter_mut().zip(now) {
                *sum += v / most;
            }
        }
        self.notes.clear();
    }
}

/// The pulse that repeats best, between 60 and 200 a minute.
fn tempo(pulse: &[f32]) -> Option<f32> {
    let n = pulse.len();
    if (n as f32) < RATE * 10. {
        return None;
    }
    let mean = pulse.iter().sum::<f32>() / n as f32;
    // Beats fall between steps: a little wider, they still meet.
    let x: Vec<f32> = (0..n).map(|i| (pulse[i.saturating_sub(1)] + pulse[i] * 2. + pulse[(i + 1).min(n - 1)]) * 0.25 - mean).collect();
    let power = x.iter().map(|v| v * v).sum::<f32>() / n as f32;
    if power < 1e-4 {
        return None;
    }
    // Up to four beats at the slowest, which is where the exact speed is seen.
    let far = (RATE * 60. / 60. * 4.) as usize + 3;
    let like: Vec<f32> = (0..far.min(n / 2)).map(|lag| x[lag..].iter().zip(&x).map(|(a, b)| a * b).sum::<f32>() / (n - lag) as f32 / power).collect();
    let at = |lag: f32| {
        let i = lag as usize;
        let t = lag - i as f32;
        Some(like.get(i)? * (1. - t) + like.get(i + 1)? * t)
    };
    let mut best = (0f32, 0f32, 0f32);
    let mut bpm = 60.;
    while bpm <= 200. {
        let lag = RATE * 60. / bpm;
        let each = [at(lag), at(lag * 2.), at(lag * 4.)];
        if let [Some(a), Some(b), Some(c)] = each {
            let plain = (a + b + c) / 3.;
            // Between twice and half as fast, the one people tap to.
            let near = (-0.5 * ((bpm / 122.).log2() / 0.75).powi(2)).exp();
            if plain * near > best.0 {
                best = (plain * near, bpm, plain);
            }
        }
        bpm += 0.1;
    }
    (best.2 > 0.12).then_some(best.1)
}
/// The key whose notes are the ones heard most (Krumhansl and Kessler's profiles).
fn key(chroma: &[f32; 12]) -> Option<(u8, bool)> {
    const MAJOR: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let flat = |v: &[f32; 12]| {
        let m = v.iter().sum::<f32>() / 12.;
        let v = v.map(|x| x - m);
        let p = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        (p > 1e-3).then(|| v.map(|x| x / p))
    };
    let heard = flat(chroma)?;
    let (score, key) = [(MAJOR, false), (MINOR, true)]
        .into_iter()
        .filter_map(|(p, minor)| Some((flat(&p)?, minor)))
        .flat_map(|(p, minor)| (0..12).map(move |root| (root, minor, p)))
        .map(|(root, minor, p)| ((0..12).map(|i| heard[(i + root) % 12] * p[i]).sum::<f32>(), (root as u8, minor)))
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    (score > 0.45).then_some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click at each beat over a chord.
    fn song(rate: u32, bpm: f32, chord: &[f32], secs: f32) -> Vec<f32> {
        let step = rate as f32 * 60. / bpm;
        (0..(rate as f32 * secs) as usize)
            .flat_map(|i| {
                let t = i as f32 / rate as f32;
                let since = (i as f32 % step) / rate as f32;
                let hit = (TAU * 70. * since).sin() * (-since * 30.).exp() * 0.5;
                let tone: f32 = chord.iter().map(|f| (TAU * f * t).sin() * 0.06).sum();
                [hit + tone, hit + tone]
            })
            .collect()
    }
    #[test]
    fn hears_the_speed_and_the_key() {
        for (rate, bpm) in [(48_000, 128.), (44_100, 92.5)] {
            let mut s = Study::new(rate);
            // A minor: A, C, E.
            let said = s.hear(&song(rate, bpm, &[220., 261.63, 329.63], 30.), 2);
            assert!(said);
            let f = s.facts();
            assert!((f.bpm.unwrap() - bpm).abs() < 0.6, "{f:?}");
            assert_eq!(f.key, Some((9, true)), "{f:?}");
        }
    }
    /// What it says of the songs in a folder, to compare with what's known of them.
    #[test]
    #[ignore]
    fn of_a_folder() {
        for f in std::fs::read_dir(std::env::var("SONGS").unwrap()).unwrap().flatten().take(14) {
            let Ok(mut d) = crate::StreamDecoder::file(&f.path()) else { continue };
            let mut s = Study::new(d.sample_rate());
            while s.facts.secs < 90. {
                s.hear(d.samples(), d.channels);
                if !matches!(d.advance(), Ok(true)) {
                    break;
                }
            }
            println!("{:?} {:?}", f.file_name(), s.facts());
        }
    }
    #[test]
    fn a_full_tone_is_as_loud_as_the_standard_says() {
        // EBU Tech 3341: a 1 kHz tone at -23 dBFS in both channels is -23 LUFS.
        let level = 10f32.powf(-23. / 20.);
        let tone: Vec<f32> = (0..48_000 * 15).flat_map(|i| [(TAU * 1000. * i as f32 / 48_000.).sin() * level; 2]).collect();
        let mut s = Study::new(48_000);
        s.hear(&tone, 2);
        let f = s.facts();
        assert!((f.loud.unwrap() + 23.).abs() < 0.2, "{f:?}");
        assert_eq!(f.bpm, None);
        let mut quiet = Study::new(48_000);
        quiet.hear(&vec![0.; 48_000 * 30], 2);
        assert_eq!(quiet.facts(), Facts { secs: 15., ..Default::default() });
    }
}
