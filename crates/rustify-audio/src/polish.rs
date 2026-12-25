//! What makes a song that was sped up, slowed down or moved in pitch sound recorded that way:
//! the balance it lost, some body, a room around it, and nothing over the top.
//! It only touches songs whose `Tune` isn't plain.

use crate::Tune;
use std::f32::consts::TAU;

/// Second order shelf, in transposed direct form II.
#[derive(Clone, Default)]
pub(crate) struct Shelf {
    c: [f32; 5],
    z: Vec<[f32; 2]>,
}
impl Shelf {
    pub(crate) fn channels(&mut self, n: usize) {
        self.z = vec![[0.; 2]; n];
    }
    pub(crate) fn set(&mut self, high: bool, hz: f32, db: f32, rate: f32) {
        let a = 10f32.powf(db / 40.);
        let w = TAU * (hz / rate).min(0.45);
        let (s, c) = w.sin_cos();
        let k = 2. * a.sqrt() * s * std::f32::consts::FRAC_1_SQRT_2;
        // The high one is the low one seen in the mirror.
        let m = if high { -1. } else { 1. };
        let b0 = a * ((a + 1.) - m * (a - 1.) * c + k);
        let b1 = m * 2. * a * ((a - 1.) - m * (a + 1.) * c);
        let b2 = a * ((a + 1.) - m * (a - 1.) * c - k);
        let a0 = (a + 1.) + m * (a - 1.) * c + k;
        let a1 = m * -2. * ((a - 1.) + m * (a + 1.) * c);
        let a2 = (a + 1.) + m * (a - 1.) * c - k;
        self.c = [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0];
    }
    pub(crate) fn run(&mut self, ch: usize, x: f32) -> f32 {
        let [b0, b1, b2, a1, a2] = self.c;
        let z = &mut self.z[ch];
        let y = b0 * x + z[0];
        z[0] = b1 * x - a1 * y + z[1];
        z[1] = b2 * x - a2 * y;
        y
    }
}

const LINES: usize = 8;
/// A room: eight echoes that feed each other, each losing its highs as air takes them.
struct Room {
    lines: [Vec<f32>; LINES],
    at: [usize; LINES],
    damp: [f32; LINES],
    keep: [f32; LINES],
    before: Vec<f32>,
    head: usize,
    low: f32,
    cut: f32,
}
impl Room {
    fn new(rate: f32) -> Self {
        // Lengths with nothing in common, so that no note rings.
        const MS: [f32; LINES] = [31.3, 37.9, 43.1, 49.7, 56.3, 62.9, 71.9, 83.3];
        Self {
            lines: MS.map(|ms| vec![0.; (ms * rate / 1000.) as usize + 1]),
            at: [0; LINES],
            damp: [0.; LINES],
            keep: MS.map(|ms| 10f32.powf(-3. * ms / 1000. / 2.1)),
            before: vec![0.; (0.019 * rate) as usize + 1],
            head: 0,
            low: 0.,
            cut: 1. - (-TAU * 190. / rate).exp(),
        }
    }
    fn run(&mut self, x: f32) -> (f32, f32) {
        let late = std::mem::replace(&mut self.before[self.head], x);
        self.head = (self.head + 1) % self.before.len();
        // The bass stays dry: in a room it only turns to mud.
        self.low += (late - self.low) * self.cut;
        let x = late - self.low;
        let mut out = [0.; LINES];
        for (i, o) in out.iter_mut().enumerate() {
            let y = self.lines[i][self.at[i]];
            self.damp[i] += (y - self.damp[i]) * 0.58;
            *o = self.damp[i] * self.keep[i];
        }
        let all = out.iter().sum::<f32>() * (2. / LINES as f32);
        for (i, o) in out.iter().enumerate() {
            let sign = if i % 2 == 0 { 1. } else { -1. };
            self.lines[i][self.at[i]] = o - all + x * sign * 0.35;
            self.at[i] = (self.at[i] + 1) % self.lines[i].len();
        }
        (out[0] + out[2] - out[5] + out[7], out[1] - out[3] + out[4] + out[6])
    }
}

/// How much of each thing there is.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Amount {
    bass: f32,
    air: f32,
    room: f32,
    /// 0 is the recording untouched.
    on: f32,
}
impl Amount {
    fn of(t: Tune) -> Self {
        if t.plain() {
            return Self::default();
        }
        let (mut bass, mut air) = (0., 0.);
        if t.care {
            let speed = t.speed.log2();
            if t.vinyl {
                // Everything moved up or down: what's now thin gets its bass back, and what's
                // now dull its highs.
                bass += if speed > 0. { speed * 8. } else { speed * 3. };
                air -= if speed > 0. { speed * 6.5 } else { speed * 6. };
            } else {
                // Faster hits leave less room between them for the bass, and pile up the highs.
                bass += speed.max(0.) * 4.5;
                air -= speed.max(0.) * 3.;
            }
            bass += t.pitch.max(0.) * 0.28;
            air -= t.pitch * 0.2;
        }
        bass += t.body * 6.;
        air -= t.body * 1.2;
        Self { bass: bass.clamp(-4., 9.), air: air.clamp(-5., 5.), room: t.space, on: 1. }
    }
    fn towards(&mut self, goal: Self) -> bool {
        let mut moved = false;
        for (x, g) in [(&mut self.bass, goal.bass), (&mut self.air, goal.air), (&mut self.room, goal.room), (&mut self.on, goal.on)] {
            if *x != g {
                *x += (g - *x) * 0.06;
                if (*x - g).abs() < 0.002 {
                    *x = g;
                }
                moved = true;
            }
        }
        moved
    }
}

pub(crate) struct Polish {
    rate: f32,
    now: Amount,
    low: Shelf,
    high: Shelf,
    room: Option<Room>,
    /// What the limiter holds back.
    held: f32,
    fresh: bool,
}
/// Every how many frames the amounts move.
const STEP: usize = 64;
const TOP: f32 = 0.97;

impl Polish {
    pub fn new(rate: u32) -> Self {
        Self { rate: rate as f32, now: Amount::default(), low: Shelf::default(), high: Shelf::default(), room: None, held: 1., fresh: true }
    }
    /// The next song or place starts with its sound already set.
    pub fn restart(&mut self) {
        self.fresh = true;
        self.room = None;
    }
    pub fn run(&mut self, x: &mut [f32], ch: usize, tune: Tune) {
        let goal = Amount::of(tune);
        if self.fresh {
            self.now = goal;
            self.fresh = false;
        }
        if goal == Amount::default() && self.now == goal {
            // Exactly as it was recorded.
            self.room = None;
            self.held = 1.;
            self.low.z.clear();
            self.high.z.clear();
            return;
        }
        let first = self.low.z.len() != ch;
        self.low.z.resize(ch, [0.; 2]);
        self.high.z.resize(ch, [0.; 2]);
        let back = 1. - (-1. / (0.16 * self.rate)).exp();
        let mut set = first || self.low.c == [0.; 5];
        for part in x.chunks_mut(STEP * ch) {
            let before = self.now;
            set |= self.now.towards(goal);
            if std::mem::take(&mut set) {
                self.low.set(false, 115., self.now.bass, self.rate);
                self.high.set(true, 6200., self.now.air, self.rate);
            }
            if self.now.room > 0. && self.room.is_none() {
                self.room = Some(Room::new(self.rate));
            }
            let frames = (part.len() / ch) as f32;
            for (i, frame) in part.chunks_exact_mut(ch).enumerate() {
                let t = i as f32 / frames;
                let on = before.on + (self.now.on - before.on) * t;
                let wet = before.room + (self.now.room - before.room) * t;
                let mono = frame.iter().sum::<f32>() / ch as f32;
                let (l, r) = self.room.as_mut().map_or((0., 0.), |room| room.run(mono));
                let mut top = 0f32;
                let mut new = [0f32; 8];
                for (c, x) in frame.iter().enumerate().take(8) {
                    let y = self.low.run(c, *x);
                    let y = self.high.run(c, y);
                    // The sides of the room in stereo, both in the rest.
                    let echo = if ch == 1 { (l + r) * 0.5 } else if c % 2 == 0 { l } else { r };
                    let y = y * (1. - 0.18 * wet) + echo * wet * 0.62;
                    new[c] = x + (y - x) * on;
                    top = top.max(new[c].abs());
                }
                // Down at once, up slowly: loud songs with more bass don't distort.
                self.held = (self.held + (1. - self.held) * back).min(TOP / top.max(TOP));
                for (c, x) in frame.iter_mut().enumerate().take(8) {
                    *x = new[c] * self.held;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(hz: f32, n: usize, loud: f32) -> Vec<f32> {
        (0..n).flat_map(|i| [(i as f32 * hz / 48000. * TAU).sin() * loud; 2]).collect()
    }
    fn gain(tune: Tune, hz: f32) -> f32 {
        let mut p = Polish::new(48000);
        let mut x = tone(hz, 48000, 0.2);
        p.run(&mut x, 2, tune);
        let rms = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
        20. * (rms(&x[48000..]) / rms(&tone(hz, 48000, 0.2)[48000..])).log10()
    }
    #[test]
    fn a_plain_song_is_not_touched() {
        let mut p = Polish::new(48000);
        let mut x = tone(300., 9600, 1.4);
        p.run(&mut x, 2, Tune::default());
        assert_eq!(x, tone(300., 9600, 1.4));
    }
    #[test]
    fn faster_songs_keep_their_balance() {
        let quick = Tune { speed: 1.25, vinyl: true, ..Default::default() };
        assert!((1.5..4.).contains(&gain(quick, 50.)), "{}", gain(quick, 50.));
        assert!((-3.5..-1.).contains(&gain(quick, 14000.)), "{}", gain(quick, 14000.));
        assert!(gain(quick, 1000.).abs() < 0.3, "{}", gain(quick, 1000.));
        let raw = Tune { care: false, ..quick };
        assert!(gain(raw, 50.).abs() < 0.05 && gain(raw, 14000.).abs() < 0.05);
    }
    #[test]
    fn it_never_goes_over_nor_grows_forever() {
        let all = Tune { speed: 1.3, pitch: 3., vinyl: true, space: 1., body: 1., care: true };
        let mut p = Polish::new(44100);
        let mut x = tone(60., 44100 * 8, 1.);
        p.run(&mut x, 2, all);
        assert!(x.iter().all(|x| x.is_finite() && x.abs() <= TOP + 1e-4));
        // The room dies away.
        let mut quiet = vec![0.; 44100 * 2 * 6];
        p.run(&mut quiet, 2, all);
        let end = quiet[44100 * 2 * 5..].iter().fold(0f32, |a, x| a.max(x.abs()));
        assert!(end < 1e-3, "{end}");
        assert!(quiet[..8820].iter().any(|x| x.abs() > 1e-3));
    }
    #[test]
    fn turning_it_on_and_off_makes_no_clicks() {
        let mut p = Polish::new(48000);
        let mut out = vec![];
        let src = tone(110., 48000 * 2, 0.4);
        for (i, part) in src.chunks(960).enumerate() {
            let mut part = part.to_vec();
            let on = Tune { speed: 1.2, space: 0.6, body: 0.5, ..Default::default() };
            p.run(&mut part, 2, if (20..60).contains(&i) { on } else { Tune::default() });
            out.extend(part);
        }
        let jump = out.chunks_exact(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
        // The tone alone moves 0.0058.
        assert!(jump < 0.0135, "{jump}");
        assert_eq!(&out[out.len() - 960..], &src[src.len() - 960..]);
    }
    #[test]
    fn shelves_reach_their_gain() {
        // Shelves meet their gain at the ends of the range.
        let mut s = Shelf::default();
        s.set(false, 100., 6., 48000.);
        let [b0, b1, b2, a1, a2] = s.c;
        let dc = (b0 + b1 + b2) / (1. + a1 + a2);
        assert!((20. * dc.log10() - 6.).abs() < 0.1, "{dc}");
        let ny = (b0 - b1 + b2) / (1. - a1 + a2);
        assert!(ny.log10().abs() < 0.01);
        s.set(true, 6000., -4., 48000.);
        let [b0, b1, b2, a1, a2] = s.c;
        assert!((20. * ((b0 - b1 + b2) / (1. - a1 + a2)).log10() + 4.).abs() < 0.1);
    }
}
