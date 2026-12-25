//! Finds the best moment of a song by listening to it whole: the part that comes back, that
//! opens up after a rise and that listeners replay. How much each of these counts was learnt
//! from songs whose label had chosen the moment by hand.
use crate::align::{Sound, FINE};
use std::f32::consts::TAU;

/// Seconds between two places that are looked at.
const STEP: f32 = 0.5;
const HOP: usize = (FINE * STEP) as usize;
const LOOK: usize = 4096;
const NOTES: usize = 48;
/// A part is this long when it's looked for elsewhere in the song.
const PART: usize = 30;

/// What counts: that it comes back, how bright it is, how much it opens up, when it comes (the
/// logarithm, twice), how far into the song, and how much more it's replayed than its
/// surroundings. With what listeners do and without it.
const WITH_HEAT: [f32; 7] = [0.75, 2.08, 0.34, -0.8, -1.45, -1.08, 2.26];
const ALONE: [f32; 7] = [0.57, 3.22, 0.51, -1.21, -1.33, -1.11, 0.];

/// How loud the song is all along, from 0 to 255, to draw it.
pub fn outline(s: &Sound, parts: usize) -> Vec<u8> {
    let n = s.levels.len();
    if n < parts || parts == 0 {
        return Vec::new();
    }
    let loud: Vec<f32> = (0..parts)
        .map(|i| {
            let part = &s.levels[i * n / parts..((i + 1) * n / parts).max(i * n / parts + 1)];
            // The beats make it, more than what's between them.
            let mut each: Vec<f32> = part.iter().map(|l| l.iter().map(|v| v.exp()).sum::<f32>().sqrt()).collect();
            each.sort_by(f32::total_cmp);
            each[each.len() * 4 / 5]
        })
        .collect();
    let mut order = loud.clone();
    order.sort_by(f32::total_cmp);
    let (low, high) = (order[parts / 20] * 0.7, order[parts - 1 - parts / 50].max(1e-4));
    loud.iter().map(|v| (((v - low) / (high - low).max(1e-4)).clamp(0., 1.) * 255.) as u8).collect()
}

/// The notes at each step, as loud as they're heard.
fn notes(wave: &[f32]) -> Vec<[f32; NOTES]> {
    let table: Vec<Vec<(f32, f32)>> = (0..NOTES)
        .map(|n| {
            let f = 110. * 2f32.powf(n as f32 / 12.);
            (0..LOOK)
                .map(|i| {
                    let win = 0.5 - 0.5 * (TAU * i as f32 / (LOOK - 1) as f32).cos();
                    let (s, c) = (TAU as f64 * f as f64 * i as f64 / FINE as f64).sin_cos();
                    (win * c as f32, win * s as f32)
                })
                .collect()
        })
        .collect();
    let n = (wave.len() / HOP).saturating_sub(1);
    let one = |i: usize| {
        let x = &wave[i * HOP..(i * HOP + LOOK).min(wave.len())];
        std::array::from_fn(|k| {
            let (mut re, mut im) = ([0f32; 8], [0f32; 8]);
            for (x, t) in x.chunks_exact(8).zip(table[k].chunks_exact(8)) {
                for j in 0..8 {
                    re[j] += x[j] * t[j].0;
                    im[j] += x[j] * t[j].1;
                }
            }
            (0.3 * re.iter().sum::<f32>().hypot(im.iter().sum())).ln_1p()
        })
    };
    // A song's worth takes a moment, so it's shared out.
    let workers = 3.min(n.max(1));
    let size = n.div_ceil(workers).max(1);
    std::thread::scope(|s| {
        let tasks: Vec<_> = (0..workers).map(|w| s.spawn(move || (w * size..((w + 1) * size).min(n)).map(one).collect::<Vec<_>>())).collect();
        tasks.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    })
}
/// How much each place is like another one of the song, for as long as a part lasts.
fn comes_back(m: &[[f32; NOTES]]) -> Vec<f32> {
    let n = m.len();
    let mut c: Vec<[f32; NOTES]> = m.iter().map(|f| {
        let mean = f.iter().sum::<f32>() / NOTES as f32;
        f.map(|v| v - mean)
    }).collect();
    // What is there all the time doesn't tell the parts apart.
    let usual: [f32; NOTES] = std::array::from_fn(|k| c.iter().map(|f| f[k]).sum::<f32>() / n.max(1) as f32);
    c.iter_mut().for_each(|f| (0..NOTES).for_each(|k| f[k] -= 0.5 * usual[k]));
    let mut s: Vec<[f32; NOTES]> = (0..n)
        .map(|i| {
            let mut f = [0f32; NOTES];
            for o in &c[i.saturating_sub(2)..(i + 2).min(n)] {
                (0..NOTES).for_each(|k| f[k] += o[k]);
            }
            f
        })
        .collect();
    for f in &mut s {
        let power = f.iter().map(|v| v * v).sum::<f32>().sqrt() + 1e-6;
        f.iter_mut().for_each(|v| *v /= power);
    }
    let mut out = vec![0f32; n];
    for lag in PART..n.saturating_sub(PART) {
        let like: Vec<f32> = (0..n - lag).map(|i| s[i].iter().zip(&s[i + lag]).map(|(a, b)| a * b).sum()).collect();
        let mut sum: f32 = like[..PART.min(like.len())].iter().sum();
        for i in 0..=like.len().saturating_sub(PART) {
            if i > 0 {
                sum += like[i + PART - 1] - like[i - 1];
            }
            let v = sum / PART as f32;
            out[i] = out[i].max(v);
            out[i + lag] = out[i + lag].max(v);
        }
    }
    out
}
/// Which part of the rest each value beats, from 0 to 1.
fn rank(v: &[f32]) -> Vec<f32> {
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(|a, b| v[*a].total_cmp(&v[*b]));
    let mut out = vec![0.; v.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && v[order[j + 1]] == v[order[i]] {
            j += 1;
        }
        for k in i..=j {
            out[order[k]] = ((i + j) as f32 * 0.5 + 1.) / v.len() as f32;
        }
        i = j + 1;
    }
    out
}
fn after(v: &[f32], i: usize, k: usize) -> f32 {
    let p = &v[i..(i + k).min(v.len())];
    p.iter().sum::<f32>() / p.len().max(1) as f32
}
fn before(v: &[f32], i: usize, k: usize) -> f32 {
    if i == 0 {
        return v[0];
    }
    let p = &v[i.saturating_sub(k)..i];
    p.iter().sum::<f32>() / p.len() as f32
}

/// How good each place is to start the moment at, one every half a second, and what each
/// thing said of it. `heat` is how much each part is replayed, all as long as each other.
pub fn weigh(s: &Sound, heat: Option<&[f32]>) -> (Vec<f32>, Vec<[f32; 7]>) {
    let m = notes(&s.wave);
    // How bright each step is: the loudness of its upper half.
    let each = (s.levels.len() as f32 / s.secs().max(1.) * STEP) as usize;
    let n = m.len().min(s.levels.len() / each.max(1));
    if n < 2 * PART {
        return (Vec::new(), Vec::new());
    }
    let bright: Vec<f32> = s.levels.chunks_exact(each).take(n).map(|c| {
        let mean = |b: usize| (c.iter().map(|l| l[b].exp()).sum::<f32>() / c.len() as f32 + 1e-7).ln();
        (mean(2) + mean(3)) * 0.5
    }).collect();
    let back = rank(&comes_back(&m[..n]));
    let bright_long = rank(&(0..n).map(|i| after(&bright, i, 40)).collect::<Vec<_>>());
    let rise: Vec<f32> = (0..n).map(|i| after(&bright, i, 12) - before(&bright, i, 12)).collect();
    let mean = rise.iter().sum::<f32>() / n as f32;
    let wide = (rise.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n as f32).sqrt() + 1e-6;
    let long = n as f32 * STEP;
    let stands = heat.filter(|h| h.len() > 10).map(|h| {
        let mut h: Vec<f32> = (0..n).map(|i| {
            let x = (i as f32 / n as f32 * h.len() as f32 - 0.5).clamp(0., h.len() as f32 - 1.001);
            h[x as usize] + (h[x as usize + 1] - h[x as usize]) * x.fract()
        }).collect();
        // Everyone goes through the start: it says nothing.
        let skip = ((6f32.max(long * 0.04) / STEP) as usize).min(n - 1);
        let low = h[skip..].iter().copied().fold(f32::MAX, f32::min);
        h[..skip].fill(low);
        let f: Vec<f32> = (0..n).map(|i| after(&h, i, 24)).collect();
        rank(&(0..n).map(|i| f[i] - 0.5 * (before(&h, i, 30) + f[(i + 24) % n])).collect::<Vec<_>>())
    });
    let w = if stands.is_some() { &WITH_HEAT } else { &ALONE };
    let all: Vec<[f32; 7]> = (0..n).map(|i| {
        let at = i as f32 * STEP;
        let x = (at.max(3.) / 48.).ln();
        [back[i], bright_long[i], ((rise[i] - mean) / wide).clamp(-1., 4.), x, x * x, at / long, stands.as_ref().map_or(0., |s| s[i])]
    }).collect();
    let score = all.iter().map(|f| f.iter().zip(w).map(|(a, b)| a * b).sum()).collect();
    (score, all)
}
/// Where the best moment starts, in ms.
pub fn best(s: &Sound, heat: Option<&[f32]>) -> Option<f64> {
    let (score, _) = weigh(s, heat);
    let long = score.len() as f32 * STEP;
    if long < 45. {
        return (s.secs() > 5.).then_some(0.);
    }
    let last = ((long - 20.) / STEP) as usize;
    let first = (8. / STEP) as usize;
    let top = (first..last).max_by(|a, b| score[*a].total_cmp(&score[*b]))?;
    Some(on_beat(s, top as f32 * STEP) as f64 * 1000.)
}
/// The hit nearest to that second, to come in right with it and not in the middle of a note.
fn on_beat(s: &Sound, at: f32) -> f32 {
    let rate = s.on.len() as f32 / s.secs().max(1.);
    let (from, to) = (((at - 1.2) * rate).max(0.) as usize, ((at + 1.2) * rate) as usize);
    let hit = |i: usize| {
        let far = (i as f32 / rate - at) / 1.2;
        s.on[i].iter().map(|v| v.max(0.)).sum::<f32>() * (1. - 0.4 * far * far)
    };
    let top = (from..to.min(s.on.len())).max_by(|a, b| hit(*a).total_cmp(&hit(*b)));
    // A blink before, so that the hit itself is heard whole.
    top.map_or(at, |i| (i as f32 / rate - 0.06).max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Verse, chorus, verse, chorus and an end, each with its notes; the chorus is brighter.
    fn song() -> Sound {
        let plan = [(20, 0), (25, 1), (25, 2), (25, 1), (15, 3)];
        let mut s = Sound::default();
        let mut t = 0usize;
        for (secs, part) in plan {
            for i in 0..secs * FINE as usize {
                let x = t as f32 / FINE;
                let beat = i % (FINE as usize / 2);
                let note = [0, 4, 7, 11, 2, 5][(i / FINE as usize + part * 2) % 6] + part * 3;
                let f = 220. * 2f32.powf(note as f32 / 12.);
                s.wave.push((TAU * f * x).sin() * 0.3 * (-(beat as f32) / 2500.).exp());
                if t % 160 == 0 {
                    let hit = if beat < 160 { 1. } else { 0. };
                    s.on.push([hit; 4]);
                    let high = if part == 1 { -3. } else { -7. };
                    s.levels.push([-4., -4., high, high]);
                }
                t += 1;
            }
        }
        s
    }
    #[test]
    fn it_is_the_chorus_when_it_opens() {
        let s = song();
        let at = best(&s, None).unwrap();
        let near = |x: f64| (at - x).abs() < 1_600.;
        assert!(near(20_000.) || near(70_000.), "{at}");
        // Told by the listeners, the second one.
        let heat: Vec<f32> = (0..100).map(|i| if (63..80).contains(&i) { 1. } else { 0.2 }).collect();
        let at = best(&s, Some(&heat)).unwrap();
        assert!((at - 70_000.).abs() < 1_600., "{at}");
        let o = outline(&s, 110);
        assert!(o.len() == 110 && o[30] > 200 && o[10] < o[30]);
    }
    #[test]
    fn something_short_is_heard_from_the_start() {
        let s = Sound { on: vec![[0.; 4]; 1000], levels: vec![[-5.; 4]; 1000], wave: vec![0.; 160_000] };
        assert_eq!(best(&s, None), Some(0.));
        assert_eq!(best(&Sound::default(), None), None);
    }
}
