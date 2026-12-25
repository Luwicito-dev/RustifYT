//! The pictures of a video while they're seen: decoded a few at a time, in step with the music.

use crate::native::{decode_piece, decode_video, Picture};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::time::Duration;

/// What there is to see.
#[derive(Clone, Debug)]
pub enum Clip {
    /// A short loop that goes on its own.
    Canvas(rustify_core::canvas::CanvasInfo),
    /// The song's video on YouTube, which follows the song. Whether it's as long as the
    /// song: otherwise it has something more, and its sound tells where the song is.
    Video(String, bool),
}
/// Where its pictures come from.
pub enum Source {
    Loop(Vec<u8>),
    Pieces(Vec<(f64, String)>),
}
struct Shot {
    at: f64,
    jump: u32,
    picture: Picture,
}
struct Shared {
    stop: AtomicBool,
    /// Where the song is, in seconds, and how many times it jumped.
    want: AtomicU64,
    jump: AtomicU32,
}
pub struct Reel {
    shots: Receiver<Shot>,
    next: Option<Shot>,
    shared: Arc<Shared>,
    follows: bool,
    clock: f64,
    seen: f64,
    /// Nothing more will come, and nothing did.
    pub broken: bool,
}
impl Drop for Reel {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
    }
}
impl Reel {
    pub fn start(source: Source, position: f64, eco: bool) -> Self {
        // As many pictures as fit in a blink: with these full, the decoder sleeps.
        let (tx, shots) = sync_channel(6);
        let follows = matches!(source, Source::Pieces(_));
        let shared = Arc::new(Shared { stop: false.into(), want: position.to_bits().into(), jump: 0.into() });
        let inside = shared.clone();
        let rt = tokio::runtime::Handle::try_current().ok();
        std::thread::spawn(move || match source {
            Source::Loop(bytes) => turn(&bytes, &tx, eco),
            Source::Pieces(pieces) => {
                if let Some(rt) = rt {
                    follow(&pieces, &tx, &inside, &rt, eco)
                }
            }
        });
        Self { shots, next: None, shared, follows, clock: if follows { position } else { 0. }, seen: f64::NAN, broken: false }
    }
    /// One picture that stays.
    #[cfg(test)]
    pub fn still(picture: Picture) -> Self {
        let (tx, shots) = sync_channel(1);
        tx.send(Shot { at: 0., jump: 0, picture }).unwrap();
        std::mem::forget(tx);
        let shared = Arc::new(Shared { stop: false.into(), want: 0.into(), jump: 0.into() });
        Self { shots, next: None, shared, follows: false, clock: 0., seen: f64::NAN, broken: false }
    }
    /// The picture for this moment, if there's a new one. And how long until the next.
    pub fn now(&mut self, time: f64, position: f64, speed: f64, playing: bool) -> (Option<Picture>, f64) {
        let dt = if self.seen.is_nan() { 0. } else { (time - self.seen).clamp(0., 0.25) };
        self.seen = time;
        if playing {
            self.clock += dt * if self.follows { speed } else { 1. };
        }
        if self.follows {
            // The player says where it is in steps: only a real jump moves the clock.
            let off = position - self.clock;
            if off.abs() > 1. {
                self.shared.want.store(position.to_bits(), Relaxed);
                self.shared.jump.fetch_add(1, Relaxed);
                self.clock = position;
                self.next = None;
            } else {
                self.clock += off * 0.08;
            }
            self.shared.want.store(self.clock.to_bits(), Relaxed);
        }
        let jump = self.shared.jump.load(Relaxed);
        let mut found = None;
        loop {
            if self.next.is_none() {
                self.next = match self.shots.try_recv() {
                    Ok(s) => Some(s),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.broken = true;
                        None
                    }
                    Err(_) => None,
                };
            }
            match &self.next {
                None => return (found, 0.03),
                Some(s) if s.jump != jump => self.next = None,
                Some(s) if s.at <= self.clock || !playing && found.is_none() && s.at < self.clock + 0.1 => found = self.next.take().map(|s| s.picture),
                Some(s) => {
                    let wait = (s.at - self.clock).clamp(0.004, 0.1);
                    return (found, wait);
                }
            }
        }
    }
}
/// The pictures that are too close to the last one can go: the eye doesn't miss them, the battery does.
fn sparse(eco: bool) -> impl FnMut(f64) -> bool {
    let gap = if eco { 0.06 } else { 0.03 };
    let mut last = f64::NEG_INFINITY;
    move |at| {
        let keep = at < last || at - last > gap;
        if keep {
            last = at;
        }
        keep
    }
}
fn turn(bytes: &[u8], tx: &SyncSender<Shot>, eco: bool) {
    let mut base = 0.;
    let mut keep = sparse(eco);
    if bytes.len() < 16 {
        return;
    }
    loop {
        let (mut end, mut step, mut gone) = (0., 0.04, false);
        let done = decode_video(bytes, |at, picture| {
            if at > end {
                step = (at - end).min(0.1);
            }
            end = at;
            gone = keep(base + at) && tx.send(Shot { at: base + at, jump: 0, picture }).is_err();
            !gone
        });
        if gone || done.is_none() || end == 0. {
            return;
        }
        base += end + step;
    }
}
fn follow(pieces: &[(f64, String)], tx: &SyncSender<Shot>, shared: &Shared, rt: &tokio::runtime::Handle, eco: bool) {
    let fetch = |i: usize| pieces.get(i).cloned().map(|(_, url)| (i, rt.spawn(async move { rustify_youtube::engine().film_piece(&url).await })));
    let mut coming = None;
    let mut fails = 0;
    'jump: loop {
        let jump = shared.jump.load(Relaxed);
        let from = f64::from_bits(shared.want.load(Relaxed));
        let mut i = pieces.partition_point(|p| p.0 <= from).saturating_sub(1);
        let mut keep = sparse(eco);
        while i < pieces.len() {
            if shared.stop.load(Relaxed) {
                return;
            }
            let task = match coming.take() {
                Some((n, task)) if n == i => task,
                _ => fetch(i).unwrap().1,
            };
            let Ok(Ok(bytes)) = rt.block_on(task) else {
                fails += 1;
                if fails > 3 {
                    return;
                }
                std::thread::sleep(Duration::from_millis(700 * fails));
                continue;
            };
            fails = 0;
            coming = fetch(i + 1);
            let start = pieces[i].0;
            let (mut gone, mut moved) = (false, false);
            let done = decode_piece(&bytes, |at, picture| {
                let at = start + at;
                moved = shared.jump.load(Relaxed) != jump;
                // Late ones aren't worth sending.
                let now = f64::from_bits(shared.want.load(Relaxed));
                if !moved && at > now - 0.1 && keep(at) {
                    gone = tx.send(Shot { at, jump, picture }).is_err();
                }
                !gone && !moved
            });
            if gone || done.is_none() {
                return;
            }
            if moved {
                continue 'jump;
            }
            i += 1;
        }
        // The end, until the song goes back.
        while shared.jump.load(Relaxed) == jump {
            if shared.stop.load(Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fewer_pictures_when_saving() {
        let all: Vec<f64> = (0..60).map(|i| i as f64 / 60.).collect();
        let kept = |eco| {
            let mut keep = sparse(eco);
            all.iter().filter(|t| keep(**t)).count()
        };
        assert_eq!(kept(false), 30);
        assert_eq!(kept(true), 15);
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network"]
    async fn a_real_video_follows() {
        let t = std::time::Instant::now();
        let pieces = rustify_youtube::engine().film("dQw4w9WgXcQ", 480).await.unwrap();
        println!("{} pieces after {:?}", pieces.len(), t.elapsed());
        let mut reel = Reel::start(Source::Pieces(pieces), 42., false);
        let mut n = 0;
        let mut first = None;
        while t.elapsed() < Duration::from_secs(12) && !reel.broken {
            let s = t.elapsed().as_secs_f64();
            // Halfway it jumps somewhere else.
            let position = if s < 7. { 42. + s } else { 120. + s };
            if let (Some(p), _) = reel.now(s, position, 1., true) {
                first.get_or_insert_with(|| println!("first {}x{} full {} after {s:.2} s", p.w, p.h, p.full));
                n += 1;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        println!("{n} pictures");
        assert!(!reel.broken && n > 150);
    }
}
