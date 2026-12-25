//! From what the decoder gives to what the output takes: the change of sample
//! rate, and the speed and pitch of each song.

use crate::polish::Polish;
use crate::StreamDecoder;
use signalsmith_stretch::Stretch;

/// How a song is played.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tune {
    pub speed: f32,
    /// In semitones.
    pub pitch: f32,
    /// The pitch follows the speed, as when a record turns faster.
    pub vinyl: bool,
    /// How much of a room there is around it, from 0 to 1.
    pub space: f32,
    /// How much more body, from 0 to 1.
    pub body: f32,
    /// What the change takes from the balance of the song is given back.
    pub care: bool,
}
impl Default for Tune {
    fn default() -> Self {
        Self { speed: 1., pitch: 0., vinyl: false, space: 0., body: 0., care: true }
    }
}
impl Tune {
    pub fn tidy(self) -> Self {
        let ok = |x: f32, a: f32, b: f32, or: f32| if x.is_finite() { x.clamp(a, b) } else { or };
        Self {
            speed: ok(self.speed, 0.5, 2., 1.),
            pitch: ok(self.pitch, -12., 12., 0.),
            space: ok(self.space, 0., 1., 0.),
            body: ok(self.body, 0., 1., 0.),
            ..self
        }
    }
    /// Exactly as it was recorded.
    pub fn plain(self) -> bool {
        self.speed == 1. && self.pitch == 0. && self.space == 0. && self.body == 0.
    }
    /// How fast it's read, and how much the stretch has left to do.
    fn parts(self) -> (f64, f64) {
        if self.vinyl { (self.speed as f64, 1.) } else { (1., self.speed as f64) }
    }
    fn stretched(self) -> bool {
        self.pitch != 0. || !self.vinyl && self.speed != 1.
    }
}

const PHASES: usize = 512;

/// A windowed sinc: flat to 20 kHz, with what it can't keep 90 dB down.
struct Sinc {
    step: f64,
    taps: usize,
    table: Vec<f32>,
}
impl Sinc {
    fn new(step: f64) -> Self {
        let wide = step.max(1.);
        let taps = ((64. * wide / 2.).ceil() as usize * 2).min(512);
        let half = taps as f64 / 2.;
        let bessel = |x: f64| {
            let (mut sum, mut term, mut k) = (1., 1., 1.);
            while term > sum * 1e-12 {
                term *= (x / 2. / k) * (x / 2. / k);
                sum += term;
                k += 1.;
            }
            sum
        };
        const BETA: f64 = 9.;
        let top = bessel(BETA);
        let mut table = Vec::with_capacity((PHASES + 1) * taps);
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let row: Vec<f64> = (0..taps)
                .map(|i| {
                    let t = i as f64 - (half - 1.) - frac;
                    let x = std::f64::consts::PI * t / wide;
                    let sinc = if x.abs() < 1e-9 { 1. } else { x.sin() / x };
                    let w = 1. - (t / half) * (t / half);
                    sinc * if w > 0. { bessel(BETA * w.sqrt()) / top } else { 0. }
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|x| (x / sum) as f32));
        }
        Self { step, taps, table }
    }
}

/// What's made at a time, and where it leaves the song.
#[derive(Default)]
pub(crate) struct Made {
    pub samples: Vec<f32>,
    /// The place in the song after the last sample, in frames of the source.
    pub end: f64,
    /// Frames of the source in each of the output.
    pub per: f64,
    pub done: bool,
}

pub(crate) struct Feed {
    reader: StreamDecoder,
    /// Decoded audio, from the frame `base` on. Some of what was played stays,
    /// to go back to when the speed changes.
    buf: Vec<f32>,
    base: u64,
    ready: Result<bool, String>,
    /// Where it's read, in frames of the source.
    pos: f64,
    sinc: Sinc,
    rate: u32,
    channels: usize,
    tune: Tune,
    stretch: Option<Stretch>,
    /// Input the stretch is owed, from rounding.
    carry: f64,
    /// What the previous way of playing would have gone on with, to go from one to the other.
    tail: Vec<f32>,
    tail_at: usize,
    /// Frames left of the fade in after a jump.
    rise: usize,
    started: bool,
    polish: Polish,
}

impl Feed {
    pub fn new(reader: StreamDecoder, rate: u32, channels: usize) -> Self {
        let step = reader.rate as f64 / rate as f64;
        Self {
            reader,
            buf: vec![],
            base: 0,
            ready: Ok(true),
            pos: 0.,
            sinc: Sinc::new(step),
            rate,
            channels: channels.max(1),
            tune: Tune::default(),
            stretch: None,
            carry: 0.,
            tail: vec![],
            tail_at: 0,
            rise: 0,
            started: false,
            polish: Polish::new(rate),
        }
    }
    pub fn error(&self) -> Option<String> {
        self.ready.as_ref().err().cloned()
    }
    pub fn source_rate(&self) -> u32 {
        self.reader.rate
    }
    pub fn seek(&mut self, frame: u64) {
        self.buf.clear();
        self.base = frame;
        self.pos = frame as f64;
        self.ready = self.reader.seek(frame);
        self.stretch = None;
        self.tail.clear();
        self.tail_at = 0;
        self.started = false;
        self.polish.restart();
        self.rise = if frame > 0 { self.rate as usize / 200 } else { 0 };
    }
    fn step(&self, tune: Tune) -> f64 {
        self.reader.rate as f64 / self.rate as f64 * tune.parts().0
    }
    fn end(&self) -> u64 {
        self.base + (self.buf.len() / self.reader.channels) as u64
    }
    /// How far the stretch's output is behind what it was given.
    fn behind(&self) -> f64 {
        let Some(s) = &self.stretch else { return 0. };
        (s.input_latency() as f64 + s.output_latency() as f64 * self.tune.parts().1) * self.step(self.tune)
    }
    /// Reads `n` frames from `pos` at the output's rate, with silence around the song.
    fn read(&mut self, n: usize, out: &mut Vec<f32>) {
        let (ch, step) = (self.reader.channels, self.step(self.tune));
        if self.sinc.step != step {
            self.sinc = Sinc::new(step);
        }
        let taps = self.sinc.taps;
        let need = (self.pos + n as f64 * step).max(0.) as u64 + taps as u64 / 2 + 2;
        while self.end() < need && matches!(self.ready, Ok(true)) {
            self.buf.extend_from_slice(self.reader.samples());
            self.ready = self.reader.advance();
        }
        let (base, frames) = (self.base as i64, (self.buf.len() / ch) as i64);
        out.reserve(n * ch);
        let exact = step == 1. && self.pos.fract() == 0.;
        for i in 0..n {
            let at = self.pos + i as f64 * step;
            let whole = at.floor();
            let first = whole as i64 - base;
            if exact {
                for c in 0..ch {
                    out.push(if (0..frames).contains(&first) { self.buf[first as usize * ch + c] } else { 0. });
                }
                continue;
            }
            let phase = (at - whole) * PHASES as f64;
            let (p, mix) = (phase as usize, phase.fract() as f32);
            let (a, b) = (&self.sinc.table[p * taps..][..taps], &self.sinc.table[(p + 1) * taps..][..taps]);
            let start = first - (taps as i64 / 2 - 1);
            let from = out.len();
            out.resize(from + ch, 0.);
            let sum = &mut out[from..];
            let lo = (-start).clamp(0, taps as i64) as usize;
            let hi = (frames - start).clamp(0, taps as i64) as usize;
            if lo < hi {
                let src = &self.buf[(start + lo as i64) as usize * ch..(start + hi as i64) as usize * ch];
                for ((frame, a), b) in src.chunks_exact(ch).zip(&a[lo..hi]).zip(&b[lo..hi]) {
                    let k = a + (b - a) * mix;
                    for (s, x) in sum.iter_mut().zip(frame) {
                        *s += x * k;
                    }
                }
            }
        }
        self.pos += n as f64 * step;
        // One second stays behind, and it's dropped several at a time.
        let keep = self.reader.rate as f64 + taps as f64;
        let old = (self.pos - keep - self.base as f64).max(0.) as usize;
        if old > 2 * self.reader.rate as usize {
            let old = old.min(self.buf.len() / ch);
            self.buf.drain(..old * ch);
            self.base += old as u64;
        }
    }
    /// Reads `n` frames as they're heard now.
    fn frames(&mut self, n: usize, out: &mut Vec<f32>) {
        if self.stretch.is_none() {
            return self.read(n, out);
        }
        let want = n as f64 * self.tune.parts().1 + self.carry;
        let take = want.floor().max(0.);
        self.carry = want - take;
        let mut input = vec![];
        self.read(take as usize, &mut input);
        let from = out.len();
        out.resize(from + n * self.reader.channels, 0.);
        self.stretch.as_mut().unwrap().process(&input, &mut out[from..]);
    }
    fn set(&mut self, tune: Tune) {
        if tune == self.tune && tune.stretched() == self.stretch.is_some() {
            return;
        }
        // Between the plain sound and the stretched one there's a short crossing.
        if tune.stretched() != self.stretch.is_some() {
            let (at, heard) = (self.pos, self.pos - self.behind());
            let mut tail = vec![];
            if self.started {
                self.frames(self.rate as usize / 40, &mut tail);
            }
            self.tail = tail;
            self.tail_at = 0;
            self.pos = if self.stretch.take().is_some() { heard.max(0.).round() } else { at };
            self.carry = 0.;
        }
        self.tune = tune;
        if !tune.stretched() {
            return;
        }
        if let Some(s) = &mut self.stretch {
            s.set_pitch(tune.pitch, tune.care);
            return;
        }
        // Filled with what comes before, so it starts in the middle of the music and in time.
        let mut s = Stretch::new(self.reader.channels, self.rate);
        s.set_pitch(tune.pitch, tune.care);
        let tempo = tune.parts().1;
        let warm = 2 * (s.input_latency() + s.output_latency());
        let lead = (s.input_latency() as f64 + s.output_latency() as f64 * tempo).round();
        self.pos -= warm as f64 * self.step(tune);
        let mut input = vec![];
        self.read(warm + lead as usize, &mut input);
        let mut skipped = vec![0.; (input.len() as f64 / self.reader.channels as f64 / tempo) as usize * self.reader.channels];
        s.process(&input, &mut skipped);
        self.stretch = Some(s);
    }
    /// Makes up to `n` frames of output.
    pub fn make(&mut self, n: usize, tune: Tune, made: &mut Made) {
        self.set(tune.tidy());
        let mut out = std::mem::take(&mut made.samples);
        out.clear();
        let ch = self.reader.channels;
        let before = self.pos - self.behind();
        let mut got = vec![];
        self.frames(n, &mut got);
        self.started = true;
        for (i, x) in got.iter_mut().enumerate() {
            if self.tail_at < self.tail.len() {
                // Different phases of the same music: equal power keeps the loudness.
                let t = (self.tail_at / ch) as f32 / (self.tail.len() / ch) as f32 * std::f32::consts::FRAC_PI_2;
                *x = *x * t.sin() + self.tail[self.tail_at] * t.cos();
                self.tail_at += 1;
            }
            if self.rise > 0 {
                let all = (self.rate as usize / 200) as f32;
                *x *= 1. - self.rise as f32 / all;
                if i % ch == ch - 1 {
                    self.rise -= 1;
                }
            }
        }
        self.polish.run(&mut got, ch, self.tune);
        made.end = self.pos - self.behind();
        made.per = self.step(self.tune) * self.tune.parts().1;
        made.done = false;
        let mut n = n;
        if !matches!(self.ready, Ok(true)) {
            let left = ((self.end() as f64 - before) / made.per).ceil().max(0.) as usize;
            if left <= n {
                n = left;
                made.done = true;
                made.end = self.end() as f64;
            }
        }
        for frame in got[..n * ch].chunks_exact(ch) {
            out.extend((0..self.channels).map(|c| frame[c % ch]));
        }
        made.samples = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn wav(rate: u32, secs: f64, f: impl Fn(f64) -> f64) -> StreamDecoder {
        let n = (rate as f64 * secs) as u32;
        let mut b = vec![];
        b.extend(b"RIFF");
        b.extend((36 + n * 8).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(3u16.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * 8).to_le_bytes());
        b.extend(8u16.to_le_bytes());
        b.extend(32u16.to_le_bytes());
        b.extend(b"data");
        b.extend((n * 8).to_le_bytes());
        for i in 0..n {
            let x = (f(i as f64 / rate as f64) as f32).to_le_bytes();
            b.extend(x);
            b.extend(x);
        }
        StreamDecoder::source(Box::new(std::io::Cursor::new(b)), "wav").unwrap()
    }
    /// All of it, in left samples, checking that the clock never goes back much.
    fn all(feed: &mut Feed, tune: impl Fn(usize) -> Tune) -> Vec<f32> {
        let (mut out, mut made, mut last) = (vec![], Made::default(), 0.);
        for i in 0..10_000 {
            feed.make(2400, tune(i), &mut made);
            assert!(made.end >= last - feed.reader.rate as f64 * 0.1, "{} after {last}", made.end);
            last = made.end;
            out.extend(made.samples.iter().step_by(2));
            if made.done {
                return out;
            }
        }
        panic!("it never ends")
    }
    /// How much of a tone there is.
    fn level(x: &[f32], rate: f64, hz: f64) -> f64 {
        let (mut a, mut b) = (0., 0.);
        for (i, x) in x.iter().enumerate() {
            let t = TAU * hz * i as f64 / rate;
            a += *x as f64 * t.cos();
            b += *x as f64 * t.sin();
        }
        2. * (a * a + b * b).sqrt() / x.len() as f64
    }

    #[test]
    fn same_rate_is_untouched() {
        let f = |t: f64| (TAU * 997. * t).sin() * 0.5;
        let out = all(&mut Feed::new(wav(48000, 1., f), 48000, 2), |_| Tune::default());
        assert_eq!(out.len(), 48000);
        assert!(out.iter().enumerate().all(|(i, x)| *x == f(i as f64 / 48000.) as f32));
    }
    #[test]
    fn rates_change_without_loss() {
        for hz in [100., 1000., 10000., 19000.] {
            let f = |t: f64| (TAU * hz * t).sin() * 0.5;
            let out = all(&mut Feed::new(wav(44100, 1., f), 48000, 2), |_| Tune::default());
            assert!((out.len() as i64 - 48000).abs() <= 1, "{}", out.len());
            let worst = (500..47000).map(|i| (out[i] as f64 - f(i as f64 / 48000.)).abs()).fold(0., f64::max);
            assert!(worst < 1e-4, "{hz} Hz: {worst}");
        }
    }
    #[test]
    fn speed_leaves_the_pitch_alone() {
        let f = |t: f64| (TAU * 440. * t).sin() * 0.5;
        for speed in [0.5, 0.8, 1.25, 2.] {
            let out = all(&mut Feed::new(wav(44100, 4., f), 48000, 2), |_| Tune { speed, ..Default::default() });
            let secs = out.len() as f64 / 48000.;
            assert!((secs - 4. / speed as f64).abs() < 0.01, "{speed}: {secs}");
            let mid = &out[24000..72000];
            assert!(level(mid, 48000., 440.) > 0.4, "{speed}: {}", level(mid, 48000., 440.));
        }
    }
    #[test]
    fn pitch_leaves_the_speed_alone() {
        let f = |t: f64| (TAU * 440. * t).sin() * 0.5;
        let out = all(&mut Feed::new(wav(44100, 3., f), 48000, 2), |_| Tune { pitch: 12., care: false, ..Default::default() });
        assert!((out.len() as f64 / 48000. - 3.).abs() < 0.01);
        for part in out[24000..120000].chunks(4800) {
            assert!(level(part, 48000., 880.) > 0.4, "{}", level(part, 48000., 880.));
        }
    }
    #[test]
    fn a_voice_moves_in_pitch_and_keeps_its_loudness() {
        // Harmonics of 150 Hz that fall as those of a voice do.
        let f = |t: f64| (1..40).map(|k| (TAU * 150. * k as f64 * t).sin() * 0.25 / k as f64).sum();
        let rms = |x: &[f32]| (x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
        let same = all(&mut Feed::new(wav(48000, 3., f), 48000, 2), |_| Tune::default());
        for pitch in [-4., -2., 2., 4.] {
            let out = all(&mut Feed::new(wav(48000, 3., f), 48000, 2), |_| Tune { pitch, ..Default::default() });
            let db = 20. * (rms(&out[24000..120000]) / rms(&same[24000..120000])).log10();
            assert!(db.abs() < 2.5, "{pitch}: {db} dB");
            let moved = 150. * (pitch as f64 / 12.).exp2();
            // Its phase drifts, so it is listened to a tenth of a second at a time.
            let parts: Vec<f64> = out[24000..120000].chunks(4800).map(|x| level(x, 48000., moved)).collect();
            let mean = parts.iter().sum::<f64>() / parts.len() as f64;
            assert!(mean > 0.12, "{pitch}: {mean}");
        }
    }
    #[test]
    fn vinyl_moves_both() {
        let f = |t: f64| (TAU * 440. * t).sin() * 0.5;
        let out = all(&mut Feed::new(wav(48000, 3., f), 48000, 2), |_| Tune { speed: 1.5, vinyl: true, care: false, ..Default::default() });
        assert!((out.len() as f64 / 48000. - 2.).abs() < 0.01);
        assert!(level(&out[24000..72000], 48000., 660.) > 0.49);
    }
    #[test]
    fn it_stays_in_time() {
        // A click each half second comes where it should.
        let f = |t: f64| if (t * 2.).fract() < 0.002 { 0.8 } else { 0. };
        let out = all(&mut Feed::new(wav(48000, 4., f), 48000, 2), |_| Tune { speed: 0.8, ..Default::default() });
        for k in 2..7 {
            let at = (k as f64 * 0.5 / 0.8 * 48000.) as usize;
            let near = &out[at - 9000..at + 9000];
            let top = near.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0 as i64 - 9000;
            assert!(top.abs() < 1000, "click {k}: {top}");
        }
    }
    #[test]
    fn changing_while_it_plays_makes_no_clicks() {
        let f = |t: f64| (TAU * 220. * t).sin() * 0.5;
        let plan = |i: usize| match i {
            0..=9 => Tune::default(),
            10..=19 => Tune { speed: 1.2, ..Default::default() },
            20..=29 => Tune { speed: 0.9, pitch: 1., ..Default::default() },
            30..=39 => Tune { speed: 0.9, vinyl: true, space: 0.4, ..Default::default() },
            _ => Tune::default(),
        };
        let out = all(&mut Feed::new(wav(44100, 4., f), 48000, 2), plan);
        // A 220 Hz tone moves 0.0144 at most from one sample to the next.
        let jump = out[..out.len() - 10].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
        assert!(jump < 0.04, "{jump}");
    }
    #[test]
    fn jumps_and_goes_on() {
        let f = |t: f64| (TAU * 440. * t).sin() * 0.5;
        let mut feed = Feed::new(wav(44100, 4., f), 48000, 2);
        let (mut made, tune) = (Made::default(), Tune { speed: 1.5, ..Default::default() });
        feed.make(2400, tune, &mut made);
        feed.seek(44100 * 3);
        feed.make(2400, tune, &mut made);
        assert!((made.end / 44100. - 3.075).abs() < 0.001, "{}", made.end / 44100.);
        let left = all(&mut feed, |_| tune).len() as f64 / 48000.;
        assert!((left - 0.925 / 1.5).abs() < 0.01, "{left}");
    }
}
