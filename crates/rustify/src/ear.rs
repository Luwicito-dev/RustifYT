//! Turns how loud each note range is into movement: every range is measured against what it has
//! been doing lately, so a loud master moves as much as a quiet one, and the beats stand apart.

pub const RANGES: usize = 12;
#[derive(Clone, Debug)]
pub struct Ear {
    /// The quietest and the loudest each range has been lately.
    low: [f32; RANGES],
    high: [f32; RANGES],
    before: [f32; RANGES],
    pub out: [f32; RANGES],
    /// The same for the whole song, much slower: tells a verse from its chorus.
    floor: f32,
    top: f32,
    /// How much new sound usually comes at once.
    usual: f32,
    since: f32,
    pub beat: f32,
    /// How fast things go: almost still when it's quiet, and a push with each beat.
    pub drive: f32,
}
impl Default for Ear {
    fn default() -> Self {
        Self {
            low: [1.; RANGES],
            high: [0.; RANGES],
            before: [0.; RANGES],
            out: [0.; RANGES],
            floor: 1.,
            top: 0.,
            usual: 0.02,
            since: 1.,
            beat: 0.,
            drive: 0.,
        }
    }
}
/// What is covered of the way in `dt` when it takes `tau`.
fn step(dt: f32, tau: f32) -> f32 {
    1. - (-dt / tau).exp()
}
impl Ear {
    /// `now` is how loud each range is, from 0 to 1 over 78 dB.
    pub fn hear(&mut self, now: &[f32; RANGES], dt: f32) {
        let whole = now.iter().sum::<f32>() / RANGES as f32;
        let silent = whole < 0.02;
        if !silent {
            self.top += (whole - self.top) * step(dt, if whole > self.top { 0.25 } else { 30. });
            self.floor += (whole - self.floor) * step(dt, if whole < self.floor { 0.5 } else { 30. });
        }
        // From a quiet part, where it moves a third as much, to the loudest one.
        let part = ((whole - self.floor) / (self.top - self.floor).max(0.06)).clamp(0., 1.);
        let part = (0.38 + 0.62 * part) * ((whole - 0.02) / 0.2).clamp(0., 1.);
        let mut new = 0.;
        for i in 0..RANGES {
            let x = now[i];
            if !silent {
                self.high[i] += (x - self.high[i]) * step(dt, if x > self.high[i] { 0.04 } else { 5. });
                self.low[i] += (x - self.low[i]) * step(dt, if x < self.low[i] { 0.08 } else { 3. });
            }
            let span = (self.high[i] - self.low[i]).max(0.1);
            let v = ((x - self.low[i]) / span).clamp(0., 1.);
            let goal = (v * v * (3. - 2. * v) * part).clamp(0., 1.);
            // Up at once; the low notes fall slower than the high ones.
            let fall = 0.2 - 0.009 * i as f32;
            self.out[i] += (goal - self.out[i]) * step(dt, if goal > self.out[i] { 0.022 } else { fall });
            let weight = if i < 4 { 2. } else { 0.6 };
            new += (x - self.before[i]).max(0.) * weight;
            self.before[i] = x;
        }
        new /= RANGES as f32;
        self.since += dt;
        if new > self.usual * 2.2 + 0.006 && self.since > 0.19 && !silent {
            self.beat = self.beat.max(((new / (self.usual * 5. + 0.02)).clamp(0.45, 1.) * (0.5 + 0.5 * part)).min(1.));
            self.since = 0.;
        } else {
            self.beat *= (-dt / 0.17).exp();
        }
        self.usual += (new - self.usual) * step(dt, 1.4);
        let body = self.out.iter().sum::<f32>() / RANGES as f32;
        let goal = if silent { 0. } else { 0.1 + 1.5 * body + 1.9 * self.beat };
        self.drive += (goal - self.drive) * step(dt, 0.07);
    }
    pub fn still(&self) -> bool {
        self.out.iter().all(|b| *b < 0.01) && self.beat < 0.01
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DT: f32 = 1. / 60.;
    /// A drum every half a second over a steady sound, all `loud`.
    fn song(ear: &mut Ear, secs: f32, loud: f32) -> Vec<(f32, f32, f32)> {
        (0..(secs / DT) as usize)
            .map(|n| {
                let t = n as f32 * DT;
                let hit = (-(t % 0.5) * 11.).exp();
                let now = std::array::from_fn(|i| loud * if i < 4 { 0.6 + 0.3 * hit } else { 0.62 + 0.1 * (t * 3. + i as f32).sin() });
                ear.hear(&now, DT);
                (t % 0.5, ear.out[1], ear.beat)
            })
            .collect()
    }
    #[test]
    fn it_moves_with_the_drum_however_loud_the_song_is() {
        for loud in [0.55, 1.] {
            let mut ear = Ear::default();
            let all = song(&mut ear, 8., loud);
            let late = &all[300..];
            let at = |from: f32, to: f32, f: fn(&(f32, f32, f32)) -> f32| {
                let v: Vec<f32> = late.iter().filter(|x| x.0 >= from && x.0 < to).map(f).collect();
                v.iter().sum::<f32>() / v.len() as f32
            };
            let (hit, rest) = (at(0.03, 0.1, |x| x.1), at(0.4, 0.5, |x| x.1));
            assert!(hit > 0.5 && rest < hit * 0.45, "{loud}: {hit} {rest}");
            // One beat for each drum, and none between.
            let beats = late.windows(2).filter(|w| w[1].2 > w[0].2 + 0.2).count();
            assert!((5..=7).contains(&beats), "{loud}: {beats}");
            assert!(at(0., 0.1, |x| x.2) > 0.4 && at(0.4, 0.5, |x| x.2) < 0.12);
        }
    }
    #[test]
    fn a_quiet_part_moves_less_and_silence_stops_it() {
        let mut ear = Ear::default();
        let most = |v: Vec<(f32, f32, f32)>| v[60..].iter().map(|x| x.1).fold(0., f32::max);
        let loud = most(song(&mut ear, 8., 1.));
        let quiet = most(song(&mut ear, 3., 0.75));
        assert!(quiet < loud * 0.75, "{quiet} {loud}");
        for _ in 0..240 {
            ear.hear(&[0.; RANGES], DT);
        }
        assert!(ear.still() && ear.drive < 0.01, "{ear:?}");
    }
}
