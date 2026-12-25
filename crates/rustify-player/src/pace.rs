//! How often Spotify is asked for songs. Whoever passes many in a row would ask for all of
//! them and the ones that come after each, and Spotify stops answering for a while. What's
//! only being made ready waits for its turn, and what's no longer near isn't asked for.
use rustify_core::spclient::resting;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// So many at once, and one more each so often: Spotify gives some four a minute.
const MOST: f32 = 4.;
const EACH: f32 = 15.;
/// What's made ready leaves these for what's going to sound now.
const KEPT: f32 = 2.;

struct Pace {
    left: f32,
    at: Instant,
    near: Vec<(usize, String)>,
    /// Those with someone in line for them.
    line: Vec<String>,
    /// The one that's heard, waiting for its better copy: nobody else asks before it.
    first: Vec<String>,
    /// Since when the song that plays is the same.
    since: Instant,
}
/// The next song is asked for once this one is really being heard, and the ones after it much
/// later: whoever is passing songs would use up on them what the one they stay in needs.
fn settled(far: usize) -> Duration {
    Duration::from_secs(match far {
        0 => 0,
        1 => 5,
        _ => 25,
    })
}
/// How long a song has to be heard before its better copy is asked for: hardly anything, unless
/// little is left to ask with.
pub fn patience() -> Duration {
    let mut p = pace();
    p.fill(Instant::now());
    Duration::from_millis(if p.left >= 2. { 700 } else { 2200 })
}
/// The songs Spotify said this account can't have. Asking again soon would only use up turns, but
/// it also says so of some that it gives a moment later: it takes more than once to believe it.
struct No {
    times: u8,
    until: Instant,
}
fn denied() -> MutexGuard<'static, HashMap<String, No>> {
    static DENIED: OnceLock<Mutex<HashMap<String, No>>> = OnceLock::new();
    let read = || {
        let kept: HashMap<String, u64> = std::fs::read(path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        let now = today();
        Mutex::new(kept.into_iter().filter(|k| k.1 > now).map(|(uri, until)| (uri, No { times: 3, until: Instant::now() + Duration::from_secs((until - now).min(DAYS)) })).collect())
    };
    DENIED.get_or_init(read).lock().unwrap_or_else(|e| e.into_inner())
}
/// The ones refused every time are remembered: asking for each of them at every start would use
/// up what the others need.
const DAYS: u64 = 3 * 24 * 3600;
fn path() -> std::path::PathBuf {
    rustify_core::user_data::data_dir().join("cache").join("refused.json")
}
fn today() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn keep(all: &HashMap<String, No>) {
    if cfg!(test) {
        return;
    }
    let now = today();
    let kept: HashMap<&String, u64> = all.iter().filter(|(_, n)| n.times >= 3).map(|(u, n)| (u, now + n.until.saturating_duration_since(Instant::now()).as_secs())).collect();
    if let Ok(data) = serde_json::to_vec(&kept) {
        let _ = std::fs::write(path(), data);
    }
}
/// How long it isn't asked for after so many refusals in a row.
fn quiet(times: u8) -> Duration {
    Duration::from_secs(match times {
        0 | 1 => 25,
        2 => 90,
        _ => DAYS,
    })
}
/// What Spotify answered for a song: whether it came or it's not for this account.
pub fn answered(uri: &str, came: bool, not_ours: bool) {
    let mut d = denied();
    if came {
        if d.remove(uri).is_some_and(|n| n.times >= 3) {
            keep(&d);
        }
    } else if not_ours {
        let no = d.entry(uri.to_owned()).or_insert(No { times: 0, until: Instant::now() });
        no.times = no.times.saturating_add(1);
        no.until = Instant::now() + quiet(no.times);
        if no.times >= 3 {
            keep(&d);
        }
    }
}
/// Whether it isn't the moment to ask for it.
pub fn refused(uri: &str) -> bool {
    !back_in(uri).is_zero()
}
/// How long until it may be asked for.
pub fn back_in(uri: &str) -> Duration {
    denied().get(uri).map_or(Duration::ZERO, |n| n.until.saturating_duration_since(Instant::now()))
}
/// Whether it was refused every time: the other copy is what there is of it.
pub fn given_up(uri: &str) -> bool {
    back_in(uri) > quiet(2)
}
/// The listener wants it from there: it's asked for again.
pub fn forgive(uri: &str) {
    if let Some(no) = denied().get_mut(uri) {
        no.until = Instant::now();
    }
}
/// A place in the line, left when it's done or not wanted.
struct Place(String);
impl Drop for Place {
    fn drop(&mut self) {
        pace().line.retain(|u| *u != self.0);
    }
}
impl Pace {
    fn fill(&mut self, now: Instant) {
        self.left = (self.left + now.saturating_duration_since(self.at).as_secs_f32() / EACH).min(MOST);
        self.at = now;
    }
    fn take(&mut self, now: Instant, kept: f32) -> bool {
        self.fill(now);
        let there = self.left >= kept + 1.;
        if there {
            self.left -= 1.;
        }
        there
    }
}
fn pace() -> MutexGuard<'static, Pace> {
    static PACE: OnceLock<Mutex<Pace>> = OnceLock::new();
    PACE.get_or_init(|| Mutex::new(Pace { left: MOST, at: Instant::now(), near: Vec::new(), line: Vec::new(), first: Vec::new(), since: Instant::now() })).lock().unwrap_or_else(|e| e.into_inner())
}
/// The song that's playing and the ones that come next, with their other copies: how far each
/// one is.
pub fn near(uris: Vec<(usize, String)>) {
    let mut p = pace();
    if p.near.first() != uris.first() {
        p.since = Instant::now();
    }
    p.near = uris;
}
/// Spotify said that it's enough: what's only for later waits a while longer than the rest.
pub fn told() {
    let mut p = pace();
    p.left = 0.;
    p.at = Instant::now();
}
/// The song that's heard goes before everything while this lives.
pub struct First(String);
pub fn first(uri: &str) -> First {
    pace().first.push(uri.to_owned());
    First(uri.to_owned())
}
impl Drop for First {
    fn drop(&mut self) {
        let mut p = pace();
        if let Some(i) = p.first.iter().position(|u| *u == self.0) {
            p.first.remove(i);
        }
    }
}
/// Whether there's plenty left: then a song's better copy is asked for as soon as it's chosen.
pub fn plenty() -> bool {
    let mut p = pace();
    p.fill(Instant::now());
    p.left >= 3. && p.first.is_empty() && resting().is_none()
}
/// One that's to sound now doesn't wait, but it counts.
pub fn now() {
    let mut p = pace();
    p.fill(Instant::now());
    p.left = (p.left - 1.).max(0.);
}
/// Waits for the turn of a song that's being made ready. `alone` if no other copy could sound
/// in its place, and `ahead` if it's only for later: one in line for it is enough. False if it isn't wanted any more, or somebody else brought it.
pub async fn turn(uri: &str, alone: bool, ahead: bool, here: impl Fn() -> bool) -> bool {
    let since = Instant::now();
    let _place = {
        let mut p = pace();
        let there = p.line.iter().any(|u| u == uri);
        if there && ahead {
            return false;
        }
        (!there).then(|| {
            p.line.push(uri.to_owned());
            Place(uri.to_owned())
        })
    };
    loop {
        if here() || refused(uri) {
            return false;
        }
        let (far, after) = {
            let p = pace();
            let far = p.near.iter().find(|n| n.1 == uri).map(|n| n.0);
            let after = p.first.iter().any(|u| u != uri) || far.is_some_and(|n| p.since.elapsed() < settled(n));
            (far, after)
        };
        // One that was only pointed at is wanted for a moment.
        if far.is_none() && since.elapsed() > Duration::from_secs(3) {
            return false;
        }
        let kept = match far {
            Some(0) => 0.,
            Some(1) => 1.,
            _ if alone => 2.,
            _ => KEPT,
        };
        if !after && resting().is_none() && pace().take(Instant::now(), kept) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_isnt_ours_isnt_asked_for_again() {
        let uri = "spotify:track:not ours";
        answered("spotify:track:busy", false, false);
        assert!(!refused("spotify:track:busy"));
        answered(uri, false, true);
        assert!(refused(uri) && !given_up(uri), "once may be a mistake");
        answered(uri, false, true);
        assert!(!given_up(uri));
        answered(uri, false, true);
        assert!(given_up(uri));
        forgive(uri);
        assert!(!refused(uri));
        answered(uri, true, false);
        answered(uri, false, true);
        assert!(!given_up(uri), "it came since");
    }
    #[test]
    fn what_is_made_ready_leaves_room_for_what_sounds() {
        let start = Instant::now();
        let mut p = Pace { left: MOST, at: start, near: Vec::new(), line: Vec::new(), first: Vec::new(), since: start };
        // Forty songs passed in twenty seconds.
        let asked = (0..40).filter(|i| p.take(start + Duration::from_millis(i * 500), KEPT)).count();
        assert!((2..=4).contains(&asked), "{asked}");
        assert!(p.take(start + Duration::from_secs(20), 0.), "the one that sounds always has its turn");
        // Heard whole, they're all made ready.
        assert!((1..30).all(|i| p.take(start + Duration::from_secs(20 + i * 60), KEPT)));
    }
}
