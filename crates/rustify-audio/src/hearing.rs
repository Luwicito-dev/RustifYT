//! Help for the ears, above all with headphones: each one off unless asked for, and then
//! the song goes through untouched.

use crate::polish::Shelf;

/// What is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hearing {
    /// A bit of each side reaches the other ear, later and duller, as from speakers.
    pub speakers: bool,
    /// The loud parts come down and the soft ones up.
    pub night: bool,
    /// Bass and highs for when it's played low, which is when the ear loses them.
    pub quiet: bool,
    /// The two sides as one.
    pub mono: bool,
    /// From -100, only the left, to 100, only the right.
    pub balance: i8,
}
impl Hearing {
    pub fn pack(self) -> u32 {
        let flags = self.speakers as u32 | (self.night as u32) << 1 | (self.quiet as u32) << 2 | (self.mono as u32) << 3;
        flags | ((self.balance.clamp(-100, 100) as i32 + 100) as u32) << 8
    }
    pub fn unpack(v: u32) -> Self {
        let side = (v >> 8) & 255;
        Self {
            speakers: v & 1 != 0,
            night: v & 2 != 0,
            quiet: v & 4 != 0,
            mono: v & 8 != 0,
            // Nothing saved yet is the middle, not the left.
            balance: if side == 0 { 0 } else { (side as i32 - 100).clamp(-100, 100) as i8 },
        }
    }
}

/// Longer than the way round a head, at any rate.
const LINE: usize = 256;

pub(crate) struct Ears {
    rate: f32,
    wanted: Hearing,
    /// How much of each there is now: they come and go without a click.
    cross: f32,
    night: f32,
    quiet: f32,
    mono: f32,
    side: f32,
    ramp: f32,
    line: [[f32; 2]; LINE],
    at: usize,
    dull: [f32; 2],
    cut: f32,
    level: f32,
    low: Shelf,
    high: Shelf,
    set_for: f32,
}
impl Ears {
    pub(crate) fn new(rate: f32, channels: usize) -> Self {
        let mut low = Shelf::default();
        let mut high = Shelf::default();
        low.channels(channels.max(1));
        high.channels(channels.max(1));
        Self {
            rate,
            wanted: Hearing::default(),
            cross: 0.,
            night: 0.,
            quiet: 0.,
            mono: 0.,
            side: 0.,
            ramp: 1. - (-1. / (0.03 * rate)).exp(),
            line: [[0.; 2]; LINE],
            at: 0,
            dull: [0.; 2],
            cut: 1. - (-std::f32::consts::TAU * 700. / rate).exp(),
            level: 0.,
            low,
            high,
            set_for: -1.,
        }
    }
    pub(crate) fn want(&mut self, h: Hearing) {
        self.wanted = h;
    }
    /// Whether it touches the sound at all.
    pub(crate) fn on(&self) -> bool {
        self.wanted != Hearing::default() || self.cross + self.night + self.quiet + self.mono + self.side.abs() > 0.
    }
    fn towards(x: &mut f32, goal: f32, ramp: f32) {
        *x += (goal - *x) * ramp;
        if (*x - goal).abs() < 0.001 {
            *x = goal;
        }
    }
    /// One moment of sound, before the volume, which is `volume`.
    pub(crate) fn frame(&mut self, frame: &mut [f32], volume: f32) {
        if !self.on() {
            return;
        }
        let (w, ramp) = (self.wanted, self.ramp);
        Self::towards(&mut self.cross, w.speakers as u8 as f32, ramp);
        Self::towards(&mut self.night, w.night as u8 as f32, ramp);
        Self::towards(&mut self.quiet, w.quiet as u8 as f32, ramp);
        Self::towards(&mut self.mono, w.mono as u8 as f32, ramp);
        Self::towards(&mut self.side, w.balance as f32 / 100., ramp);
        if self.quiet > 0. {
            // The softer it plays, the more the ends are brought up.
            let lack = ((1. - volume.min(1.)) * self.quiet * 20.).round() / 20.;
            if lack != self.set_for {
                self.set_for = lack;
                self.low.set(false, 110., lack * 8., self.rate);
                self.high.set(true, 8000., lack * 3.5, self.rate);
            }
            for (ch, x) in frame.iter_mut().enumerate() {
                let y = self.high.run(ch, self.low.run(ch, *x));
                *x += (y - *x) * self.quiet;
            }
        }
        if frame.len() >= 2 {
            let (l, r) = (frame[0], frame[1]);
            if self.cross > 0. {
                // Some 0.3 ms, what sound takes from one ear to the other.
                let late = (self.rate * 0.0003) as usize;
                self.line[self.at] = [l, r];
                let old = self.line[(self.at + LINE - late.min(LINE - 1)) % LINE];
                self.at = (self.at + 1) % LINE;
                for (d, o) in self.dull.iter_mut().zip(old) {
                    *d += (o - *d) * self.cut;
                }
                let g = 0.42 * self.cross;
                frame[0] = (l + self.dull[1] * g) / (1. + g * 0.6);
                frame[1] = (r + self.dull[0] * g) / (1. + g * 0.6);
            }
            if self.mono > 0. {
                let m = (frame[0] + frame[1]) * 0.5;
                frame[0] += (m - frame[0]) * self.mono;
                frame[1] += (m - frame[1]) * self.mono;
            }
            frame[0] *= 1. - self.side.max(0.);
            frame[1] *= 1. + self.side.min(0.);
        }
        if self.night > 0. {
            let peak = frame.iter().fold(0f32, |p, x| p.max(x.abs()));
            // Quick to notice a blow, slow to let go of it.
            let k = if peak > self.level { 0.005 } else { 0.00008 };
            self.level += (peak - self.level) * (k * 48_000. / self.rate);
            // Over -20 dB only a third of each step gets through; all of it comes up 7 dB.
            let over = (self.level / 0.1).max(1.);
            let gain = over.powf(-2. / 3.) * 2.24;
            frame.iter_mut().for_each(|x| *x *= 1. + (gain - 1.) * self.night);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn after(h: Hearing, l: f32, r: f32, volume: f32) -> (f32, f32) {
        let mut ears = Ears::new(48_000., 2);
        ears.want(h);
        let mut f = [0.; 2];
        for i in 0..48_000 {
            let s = (i as f32 * 0.02).sin();
            f = [l * s, r * s];
            ears.frame(&mut f, volume);
        }
        let s = (47_999f32 * 0.02).sin();
        (f[0] / s, f[1] / s)
    }
    #[test]
    fn nothing_asked_nothing_changed() {
        assert_eq!(after(Hearing::default(), 0.7, -0.3, 0.4), (0.7, -0.3));
        assert_eq!(Hearing::unpack(0), Hearing::default());
        let h = Hearing { speakers: true, mono: true, balance: -40, ..Default::default() };
        assert_eq!(Hearing::unpack(h.pack()), h);
    }
    #[test]
    fn each_one_does_its_thing() {
        let (l, r) = after(Hearing { speakers: true, ..Default::default() }, 0.8, 0., 1.);
        assert!(r.abs() > 0.1 && l.abs() > r.abs());
        let (l, r) = after(Hearing { mono: true, ..Default::default() }, 0.8, 0., 1.);
        assert!((l - r).abs() < 0.01);
        let (l, r) = after(Hearing { balance: 100, ..Default::default() }, 0.8, 0.8, 1.);
        assert!(l.abs() < 0.01 && (r - 0.8).abs() < 0.01);
        let h = Hearing { night: true, ..Default::default() };
        let loud = after(h, 0.9, 0.9, 1.).0.abs() / 0.9;
        let soft = after(h, 0.05, 0.05, 1.).0.abs() / 0.05;
        assert!(loud < 0.8 && soft > 1.8, "{loud} {soft}");
    }
}
