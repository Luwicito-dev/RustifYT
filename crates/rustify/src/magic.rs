//! Magic shuffle: learns from what's played, and puts songs like it among the shuffled
//! ones, from Spotify and YouTube Music. Everything it learns stays in this computer: how
//! much of each song was heard, at what time of the day, and what goes with what.
use super::*;
use rustify_player::{twin::{self, Service}, UpcomingSource};
use rustify_youtube::{convert, engine};
use youtube::song_key;
mod near;

const DAY: f32 = 86400.;
/// How many suggestions are asked for at a time. Few, so what's skipped soon counts.
const BATCH: usize = 3;
/// Two presses closer than this, in seconds, are one gesture.
const TWICE: f64 = 0.36;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Artist {
    /// What's been liked for long.
    score: f32,
    /// What's liked these days: it comes and goes quickly.
    fresh: f32,
    at: u64,
    /// How much of it was heard at each time: see [`slot`].
    when: [f32; SLOTS],
    /// Its songs that started, and how much of each was heard, added up.
    plays: f32,
    parts: f32,
    /// How many of its songs are loved.
    loved: u8,
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Song {
    heard: u32,
    skipped: u32,
    at: u64,
    /// The times it was heard lately, half of them each week.
    lately: f32,
    /// Marked as one of the best loved.
    loved: bool,
    /// Saved or put in a list by hand.
    kept: bool,
}
/// The parts of the day, of the week and of its end: people don't want the same in all.
const SLOTS: usize = 8;
fn slot(at: u64) -> usize {
    let local = (at as i64 + heard::local()).max(0);
    // The first of January of 1970 was a Thursday.
    let weekend = matches!((local / 86_400 + 4) % 7, 0 | 6);
    (local % 86_400 / 21_600) as usize + if weekend { 4 } else { 0 }
}
fn half(value: f32, since: u64, now: u64, days: f32) -> f32 {
    value * 0.5f32.powf(now.saturating_sub(since) as f32 / (days * DAY))
}
/// What the listener likes, by name, so it counts the same on both services.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Taste {
    artists: HashMap<String, Artist>,
    songs: HashMap<String, Song>,
    /// Which artists are heard one after another, and how often.
    links: HashMap<String, HashMap<String, f32>>,
    /// How suggestions of artists never heard went: liked, and skipped.
    news: (f32, f32),
    /// How the last suggestions went, and how many they were: the older, the less.
    hits: (f32, f32),
    /// Albums that are liked, and when last.
    albums: HashMap<String, (f32, u64)>,
    /// The lengths of the songs heard whole, as logarithms of seconds: how many, their
    /// mean and how far from it they go.
    lengths: (f32, f32, f32),
    /// How the suggestions of each service went: liked, and all of them.
    served: [(f32, f32); 2],
    /// How present each artist is in what the account has saved: something to go by
    /// before anything is learned.
    #[serde(skip)]
    saved: HashMap<String, f32>,
}
impl Taste {
    /// An artist's score now: what was heard long ago counts less, half every two months.
    fn artist(&self, name: &str, now: u64) -> f32 {
        self.artists.get(name).map_or(0., |a| half(a.score, a.at, now, 60.))
    }
    /// What was learned and what's saved, together.
    fn liking(&self, name: &str, now: u64) -> f32 {
        self.artist(name, now) + self.saved.get(name).copied().unwrap_or(0.)
    }
    fn knows(&self, name: &str) -> bool {
        self.artists.contains_key(name) || self.saved.contains_key(name)
    }
    fn fresh(&self, name: &str, now: u64) -> f32 {
        self.artists.get(name).map_or(0., |a| half(a.fresh, a.at, now, 3.))
    }
    /// Whether its songs are usually heard to the end, from -0.3 to 0; it fades sooner than
    /// the rest. Finishing them is already counted in the score itself.
    fn finishes(&self, name: &str, now: u64) -> f32 {
        let Some(a) = self.artists.get(name).filter(|a| a.plays >= 3.) else { return 0. };
        half(((a.parts / a.plays - 0.65) * 0.5).clamp(-0.3, 0.), a.at, now, 30.)
    }
    fn album(&self, t: &Track, now: u64) -> f32 {
        let Some((v, at)) = t.album.as_ref().and_then(|a| self.albums.get(&a.name.to_lowercase())) else { return 0. };
        (half(*v, *at, now, 60.) / 3.).tanh()
    }
    /// How much a length is out of what's usually heard whole, from 0 to 0.4.
    fn odd_length(&self, ms: u64) -> f32 {
        let (n, mean, spread) = self.lengths;
        if n < 20. || ms == 0 {
            return 0.;
        }
        let away = ((ms as f32 / 1000.).ln() - mean).abs() / (spread / n).sqrt().max(0.2);
        ((away - 1.2).max(0.) * 0.25).min(0.4)
    }
    fn measure(&mut self, ms: u64) {
        if ms == 0 {
            return;
        }
        let x = (ms as f32 / 1000.).ln();
        let (n, mean, spread) = &mut self.lengths;
        // The old ones weigh less, so it follows how one listens now.
        if *n > 300. {
            (*n, *spread) = (*n * 0.8, *spread * 0.8);
        }
        *n += 1.;
        let off = x - *mean;
        *mean += off / *n;
        *spread += off * (x - *mean);
    }
    /// How much YouTube's lists can be trusted compared with Spotify's, by how they went.
    fn youtube_weight(&self) -> f32 {
        let rate = |(good, all): (f32, f32)| (good + 4.) / (all + 8.);
        (YOUTUBE * rate(self.served[1]) / rate(self.served[0])).clamp(0.3, 1.2)
    }
    /// It was saved or put in a list: the clearest yes there is, more so for a suggestion.
    fn kept(&mut self, t: &Track, on: bool, suggested: bool, now: u64) {
        let song = self.songs.entry(song_key(t)).or_default();
        if song.kept == on {
            return;
        }
        song.kept = on;
        if song.at == 0 {
            song.at = now;
        }
        if on && suggested {
            self.hits = (self.hits.0 + 1., self.hits.1 + 1.);
            let s = &mut self.served[youtube::is_youtube(&t.uri) as usize];
            *s = (s.0 + 1., s.1 + 1.);
        }
        let points = if !on { -2. } else if suggested { 2.8 } else { 2. };
        self.add(t, points, now);
    }
    fn love(&mut self, t: &Track, on: bool, now: u64) {
        let song = self.songs.entry(song_key(t)).or_default();
        if song.loved == on {
            return;
        }
        song.loved = on;
        if song.at == 0 {
            song.at = now;
        }
        self.add(t, if on { 3. } else { -1. }, now);
        if let Some(a) = youtube::artists(t).first().and_then(|n| self.artists.get_mut(n)) {
            a.loved = if on { a.loved.saturating_add(1) } else { a.loved.saturating_sub(1) };
        }
    }
    /// How much more an artist is heard at this time than at the others, from -1 to 1.
    fn suits_hour(&self, name: &str, now: u64) -> f32 {
        let Some(a) = self.artists.get(name) else { return 0. };
        let all: f32 = a.when.iter().sum();
        if all < 4. {
            return 0.;
        }
        let part = (a.when[slot(now)] + 0.5) / (all + 0.5 * SLOTS as f32) * SLOTS as f32;
        (part.ln() * 0.6).clamp(-1., 1.)
    }
    /// How well an artist goes after those just heard, from 0 to 1.
    fn goes_with(&self, name: &str, session: &[String]) -> f32 {
        let links = |s: &String| self.links.get(s).and_then(|l| l.get(name)).copied().unwrap_or(0.);
        (session.iter().map(links).sum::<f32>() / 4.).tanh()
    }
    /// They were heard well in the same sitting.
    fn link(&mut self, one: &str, other: &str) {
        if one == other || one.is_empty() || other.is_empty() {
            return;
        }
        for (a, b) in [(one, other), (other, one)] {
            let near = self.links.entry(a.to_owned()).or_default();
            *near.entry(b.to_owned()).or_default() += 1.;
            if near.len() > 40 {
                // The weakest go, and the rest leave room for what's new.
                near.values_mut().for_each(|v| *v *= 0.8);
                let mut all: Vec<f32> = near.values().copied().collect();
                all.sort_by(f32::total_cmp);
                near.retain(|_, v| *v > all[12]);
            }
        }
        if self.links.len() > 1500 {
            self.links.retain(|_, l| l.values().sum::<f32>() > 2.);
        }
    }
    /// How far to go from what's known, going by how it went until now: around 1.
    fn daring(&self) -> f32 {
        let (good, bad) = self.news;
        0.4 + 1.2 * (good + 2.) / (good + bad + 4.)
    }
    /// How many of its suggestions are being liked lately, of each one.
    fn hitting(&self) -> f32 {
        (self.hits.0 + 3.4) / (self.hits.1 + 4.)
    }
    fn add(&mut self, t: &Track, points: f32, now: u64) {
        if let Some(name) = t.album.as_ref().map(|a| a.name.to_lowercase()).filter(|n| !n.is_empty()) {
            let v = self.albums.get(&name).map_or(0., |(v, at)| half(*v, *at, now, 60.));
            self.albums.insert(name, ((v + points * 0.5).clamp(-4., 8.), now));
            if self.albums.len() > 3000 {
                self.albums.retain(|_, (v, at)| half(*v, *at, now, 60.).abs() > 0.4);
            }
        }
        for (i, name) in youtube::artists(t).into_iter().enumerate() {
            let points = if i == 0 { points } else { points * 0.4 };
            let score = (self.artist(&name, now) + points).clamp(-8., 12.);
            let fresh = (self.fresh(&name, now) + points).clamp(-4., 6.);
            let mut when = self.artists.get(&name).map(|a| a.when).unwrap_or_default();
            if points > 0. {
                when[slot(now)] += points;
                // Habits change: the old ones weigh less and less.
                if when.iter().sum::<f32>() > 60. {
                    when.iter_mut().for_each(|w| *w *= 0.7);
                }
            }
            let rest = self.artists.get(&name).cloned().unwrap_or_default();
            self.artists.insert(name, Artist { score, fresh, at: now, when, ..rest });
        }
        if self.artists.len() > 4000 {
            self.artists.retain(|_, a| half(a.score, a.at, now, 60.).abs() > 0.15);
        }
    }
    /// Learns from a song that stopped after `part` of it (0 to 1) was heard.
    fn learn(&mut self, t: &Track, part: f32, suggested: bool, now: u64) {
        let first = youtube::artists(t).into_iter().next().unwrap_or_default();
        if suggested && !self.knows(&first) {
            let (good, bad) = &mut self.news;
            if part >= 0.5 { *good += 1. } else { *bad += 1. }
            if *good + *bad > 40. {
                (*good, *bad) = (*good * 0.7, *bad * 0.7);
            }
        }
        if suggested {
            let went = if part >= 0.7 { 1. } else if part >= 0.35 { 0.5 } else { 0. };
            self.hits = (self.hits.0 * 0.92 + went, self.hits.1 * 0.92 + 1.);
            let s = &mut self.served[youtube::is_youtube(&t.uri) as usize];
            *s = (s.0 * 0.95 + went, s.1 * 0.95 + 1.);
        }
        if part >= 0.7 {
            self.measure(t.duration_ms);
        }
        let song = self.songs.entry(song_key(t)).or_default();
        let again = song.heard > 0 && now.saturating_sub(song.at) < DAY as u64;
        song.lately = half(song.lately, song.at, now, 7.);
        let points = if part >= 0.7 {
            song.heard += 1;
            song.lately += 1.;
            // Coming back to it the same day says more.
            if again { 1.6 } else { 1. }
        } else if part < 0.35 {
            song.skipped += 1;
            // A song of the list may be skipped for the moment; a suggestion missed.
            if suggested { -1.2 } else { -0.5 }
        } else {
            0.2
        };
        song.at = now;
        self.add(t, points, now);
        if let Some(a) = youtube::artists(t).first().and_then(|n| self.artists.get_mut(n)) {
            if a.plays >= 30. {
                (a.plays, a.parts) = (a.plays * 0.8, a.parts * 0.8);
            }
            a.plays += 1.;
            a.parts += part;
        }
        if self.songs.len() > 5000 {
            let mut ages: Vec<u64> = self.songs.values().map(|s| s.at).collect();
            ages.sort_unstable();
            let old = ages[1000];
            self.songs.retain(|_, s| s.at > old || s.loved);
        }
    }
    /// How well a song suits: its artist, of always and of now; the hour; what was just heard;
    /// and how the song itself went, without wearing it out.
    fn score(&self, t: &Track, session: &[String], now: u64) -> f32 {
        let names = youtube::artists(t);
        let mut score = 0.;
        if let Some(n) = names.first() {
            let known = (self.liking(n, now) / 3.).tanh();
            score += known * 0.8 + (self.fresh(n, now) / 2.).tanh() * 0.35;
            score += self.suits_hour(n, now) * 0.4 * known.max(0.);
            score += self.goes_with(n, session) * 0.5;
            score += self.finishes(n, now);
            score += self.artists.get(n).map_or(0, |a| a.loved.min(3)) as f32 * 0.12;
        }
        score += self.album(t, now) * 0.25 - self.odd_length(t.duration_ms);
        if let Some(s) = self.songs.get(&song_key(t)) {
            score -= s.skipped.min(3) as f32 * 0.8;
            score += (s.heard.min(5) as f32) * 0.08;
            // Loved ones are wanted, but not all the time: the more they were heard these
            // weeks, the longer they rest.
            score += if s.loved { 0.45 } else { 0. };
            score += if s.kept { 0.15 } else { 0. };
            score -= 0.3 * half(s.lately, s.at, now, 7.).min(4.);
            // Not the same one again so soon.
            score -= 2.6 * (1. - now.saturating_sub(s.at) as f32 / (3. * DAY)).max(0.);
            if s.loved || s.heard >= 3 {
                score += 0.35 * (now.saturating_sub(s.at) as f32 / (40. * DAY)).min(1.);
            }
        }
        score
    }
    /// How soon a song should come in a shuffled list. Without magic, only the ones heard
    /// today wait for the others.
    fn turn(&self, t: &Track, magic: bool, now: u64) -> f32 {
        if magic {
            return self.score(t, &[], now).clamp(-2., 1.2);
        }
        self.songs.get(&song_key(t)).map_or(0., |s| -1.2 * (1. - now.saturating_sub(s.at) as f32 / DAY).max(0.))
    }
    /// Those of `songs` that were liked and haven't been heard for long, the best for now first.
    fn forgotten(&self, songs: &[Track], session: &[String], now: u64) -> Vec<Track> {
        let mut found: Vec<(f32, &Track)> = songs
            .iter()
            .filter_map(|t| {
                let s = self.songs.get(&song_key(t));
                if s.is_some_and(|s| now.saturating_sub(s.at) < 21 * DAY as u64 || s.skipped > s.heard + 1) {
                    return None;
                }
                // Another turn each day, so they aren't always the same.
                let turn = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (&t.uri, now / 43_200).hash(&mut h);
                    (h.finish() % 1000) as f32 / 1000.
                };
                Some((self.score(t, session, now) + turn * 0.7, t))
            })
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().take(12).map(|(_, t)| t.clone()).collect()
    }
}
fn path() -> PathBuf {
    user_data::data_dir().join("taste.json")
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// How suggestions are chosen.
#[derive(Clone, Default)]
pub struct Mix {
    /// See `Extras::magic_mix`.
    pub share: usize,
    /// See `Extras::magic_bold`.
    pub bold: usize,
    /// The service that clearly sounds better, if one does.
    pub better: Option<Service>,
    /// Whose song goes before.
    pub last: Option<Service>,
    /// Artists heard a moment ago or about to be.
    pub near: HashSet<String>,
    /// The artists of the last songs that were liked.
    pub session: Vec<String>,
}
struct Choice {
    spotify: Option<Track>,
    youtube: Option<Track>,
    score: f32,
    /// How many lists have it, how high, and from which services.
    lists: f32,
    place: f32,
    from: [bool; 2],
}
impl Choice {
    /// It can come from there without losing sound.
    fn suits(&self, s: Service, better: Option<Service>) -> bool {
        let (there, elsewhere) = if s == Service::Spotify { (&self.spotify, &self.youtube) } else { (&self.youtube, &self.spotify) };
        there.is_some() && (elsewhere.is_none() || better.is_none_or(|b| b == s))
    }
    fn copy(self, want: Option<Service>) -> Option<Track> {
        if want == Some(Service::YouTube) { self.youtube.or(self.spotify) } else { self.spotify.or(self.youtube) }
    }
}
/// How far down the best ones a song of the wanted service is looked for.
const REACH: usize = 14;

/// How much what the lists agree on weighs against the listener's own taste.
const AGREE: f32 = 2.4;
/// YouTube's radios guess less often than Spotify's: see `trial.rs`.
const YOUTUBE: f32 = 0.5;

/// Between how many songs a suggestion comes, as it's set: the fewest and the most.
pub fn every(range: Option<usize>) -> PlayerCommand {
    let (least, most) = [(2, 3), (3, 5), (5, 8)][range.unwrap_or(1).min(2)];
    PlayerCommand::MagicEvery(least, most)
}

/// The best of what each source recommends, most fitting first and one per artist, or two
/// in a long set. What several lists name, and artists many of them have, count more:
/// one list wanders off, but not all of them the same way. Both services take part.
pub fn pick(taste: &Taste, lists: &[Vec<Track>], skip: &HashSet<String>, mix: &Mix, n: usize, now: u64) -> Vec<Track> {
    let mut found: HashMap<String, Choice> = HashMap::new();
    let mut common: HashMap<String, f32> = HashMap::new();
    let first = |t: &Track| youtube::artists(t).into_iter().next().unwrap_or_default();
    for list in lists {
        let theirs = list.first().is_some_and(|t| youtube::is_youtube(&t.uri));
        let weight = if theirs { taste.youtube_weight() } else { 1. };
        let mut names = HashSet::new();
        for (rank, t) in list.iter().enumerate() {
            let artist = first(t);
            if names.insert(artist.clone()) {
                *common.entry(artist.clone()).or_default() += weight;
            }
            let key = song_key(t);
            if !t.playable || !youtube::is_track(&t.uri) || skip.contains(&key) {
                continue;
            }
            let c = found.entry(key).or_insert_with(|| {
                let known = taste.score(t, &mix.session, now);
                // What went badly weighs the same however bold.
                let mut score = match mix.bold {
                    0 if known > 0. => known * 1.8,
                    2 if known > 0. => known * 0.3,
                    _ => known,
                };
                if !taste.knows(&artist) {
                    // The better new ones went, the more there are.
                    score += [0., 0.12, 0.4, 0.][mix.bold.min(3)] * taste.daring();
                }
                if mix.near.contains(&artist) {
                    score -= 1.5;
                }
                Choice { spotify: None, youtube: None, score, lists: 0., place: 0., from: [false; 2] }
            });
            c.lists += 1.;
            c.place += weight * 100. / (100. + rank as f32);
            c.from[theirs as usize] = true;
            let slot = if youtube::is_youtube(&t.uri) { &mut c.youtube } else { &mut c.spotify };
            slot.get_or_insert_with(|| t.clone());
        }
    }
    // Only who isn't known: what many lists agree on is what's most like what's liked.
    if mix.bold == 3 {
        let new = |c: &Choice| c.spotify.as_ref().or(c.youtube.as_ref()).is_some_and(|t| !taste.knows(&first(t)));
        if found.values().filter(|c| new(c)).count() >= n.min(3) {
            found.retain(|_, c| new(c));
        }
    }
    // With enough lists, what only one of them has is a guess.
    if lists.len() > 5 && found.values().filter(|c| c.lists > 1.).count() >= n * 2 {
        found.retain(|_, c| c.lists > 1.);
    }
    let agreed = |c: &Choice| {
        let artist = c.spotify.as_ref().or(c.youtube.as_ref()).and_then(|t| common.get(&first(t))).copied().unwrap_or(0.);
        c.place / c.lists.powf(0.4) + artist.ln_1p() + if c.from == [true; 2] { 0.4 } else { 0. }
    };
    let most = found.values().map(agreed).fold(0.01, f32::max);
    let mut ranked: Vec<(String, Choice)> = found.into_iter().collect();
    for (_, c) in &mut ranked {
        c.score += AGREE * agreed(c) / most;
    }
    ranked.sort_by(|a, b| b.1.score.total_cmp(&a.1.score).then_with(|| a.0.cmp(&b.0)));
    let each = if n > 6 { 2 } else { 1 };
    let mut names: HashMap<String, usize> = HashMap::new();
    ranked.retain(|(_, c)| {
        let Some(t) = c.spotify.as_ref().or(c.youtube.as_ref()) else { return false };
        let had = names.entry(first(t)).or_default();
        *had += 1;
        *had <= each
    });
    let other = |s| if s == Service::Spotify { Service::YouTube } else { Service::Spotify };
    let mut chosen: Vec<Track> = Vec::new();
    let mut last = mix.last;
    while chosen.len() < n && !ranked.is_empty() {
        let third = chosen.len() % 3 == 2;
        let want = match mix.share {
            1 => None,
            2 => Some(if third { Service::YouTube } else { Service::Spotify }),
            3 => Some(if third { Service::Spotify } else { Service::YouTube }),
            _ => Some(last.map_or(Service::Spotify, other)),
        };
        let at = want.and_then(|w| ranked.iter().take(REACH).position(|(_, c)| c.suits(w, mix.better))).unwrap_or(0);
        let c = ranked.remove(at).1;
        let from = want.filter(|w| c.suits(*w, mix.better)).or(mix.better);
        if let Some(t) = c.copy(from) {
            last = Service::of(&t.uri);
            chosen.push(t);
        }
    }
    apart(&mut chosen);
    chosen
}
/// The two of the same artist don't go together if another can go between.
fn apart(songs: &mut [Track]) {
    let name = |t: &Track| youtube::artists(t).into_iter().next().unwrap_or_default();
    for i in 1..songs.len() {
        if name(&songs[i]) == name(&songs[i - 1]) {
            if let Some(k) = (i + 1..songs.len()).find(|k| name(&songs[*k]) != name(&songs[i - 1])) {
                songs[i..=k].rotate_right(1);
            }
        }
    }
}

/// What a song is called on both services.
pub fn key(t: &Track) -> String {
    song_key(t)
}
/// The longest a song is; what's longer is a whole session in one video.
const LONGEST: u64 = 12 * 60_000;
/// Songs about something that was asked for in words. What the lists say about it goes
/// before one's own taste, which decides between those that fit as well.
pub fn about(taste: &Taste, lists: &[Vec<Track>], skip: &HashSet<String>, words: &str, better: Option<Service>, n: usize, now: u64) -> Vec<Track> {
    let words = words.to_lowercase();
    let mut found: HashMap<String, Choice> = HashMap::new();
    for list in lists {
        let mut seen = HashSet::new();
        for (rank, t) in list.iter().enumerate() {
            let key = song_key(t);
            // An hour of "relaxing jazz" isn't a song.
            if !t.playable || t.duration_ms > LONGEST || !youtube::is_track(&t.uri) || skip.contains(&key) || !seen.insert(key.clone()) {
                continue;
            }
            let c = found.entry(key).or_insert_with(|| Choice { spotify: None, youtube: None, score: taste.score(t, &[], now).clamp(-1.5, 1.) * 0.5, lists: 0., place: 0., from: [false; 2] });
            c.score += 1. - 0.7 * rank as f32 / list.len() as f32;
            let slot = if youtube::is_youtube(&t.uri) { &mut c.youtube } else { &mut c.spotify };
            slot.get_or_insert_with(|| t.clone());
        }
    }
    let mut ranked: Vec<(String, Choice)> = found.into_iter().collect();
    ranked.sort_by(|a, b| b.1.score.total_cmp(&a.1.score).then_with(|| a.0.cmp(&b.0)));
    let name = |t: &Track| youtube::artists(t).into_iter().next().unwrap_or_default();
    // An artist asked for by name fills the set; otherwise nobody has more than two.
    let mut times: HashMap<String, usize> = HashMap::new();
    let mut songs: Vec<Track> = Vec::new();
    for t in ranked.into_iter().filter_map(|(_, c)| c.copy(better)) {
        let who = name(&t);
        let wanted = who.chars().count() > 1 && words.contains(&who);
        let count = times.entry(who).or_default();
        if wanted || *count < 2 {
            *count += 1;
            songs.push(t);
        }
        if songs.len() == n {
            break;
        }
    }
    apart(&mut songs);
    songs
}
/// Why a song may be wanted.
#[derive(Clone, PartialEq, Debug)]
pub enum Reason {
    /// It was liked, and hasn't been heard for long.
    Back,
    /// Its artist is heard at this time.
    Hour,
    Liked,
    /// It goes with one of the listener's, whose title it is.
    Because(String),
    New,
}
impl Taste {
    fn reason(&self, t: &Track, now: u64) -> Reason {
        let who = youtube::artists(t).into_iter().next().unwrap_or_default();
        let song = self.songs.get(&song_key(t));
        match () {
            _ if song.is_some_and(|s| (s.loved || s.heard > 1) && now.saturating_sub(s.at) > 21 * DAY as u64) => Reason::Back,
            _ if self.artist(&who, now) > 1. && self.suits_hour(&who, now) > 0.35 => Reason::Hour,
            _ if self.liking(&who, now) > 1. => Reason::Liked,
            _ => match near::because(t, |k| self.songs.get(k).is_some_and(|s| s.loved || s.heard > s.skipped)) {
                Some(title) => Reason::Because(title),
                None => Reason::New,
            },
        }
    }
}

/// The song on YouTube Music, to start its radio from.
async fn on_youtube(api: &ApiClient, t: &Track) -> Option<String> {
    if let Some(id) = convert::track_id(&t.uri) {
        return Some(id.to_owned());
    }
    convert::track_id(&twin::find(api, t).await?.uri).map(str::to_owned)
}
/// The song on Spotify.
async fn on_spotify(api: &ApiClient, t: &Track) -> Option<String> {
    if t.uri.starts_with("spotify:track:") {
        return Some(t.uri.clone());
    }
    twin::find(api, t).await.map(|t| t.uri)
}
/// What Spotify plays after a song.
async fn after_spotify(api: &ApiClient, t: &Track) -> Option<Vec<Track>> {
    if let Some(list) = near::list(t, 0, false) {
        return Some(list);
    }
    let work = async {
        let uri = on_spotify(api, t).await?;
        load_autoplay(&SpClient::new(api.clone()), api, &uri, &uri).await.ok()
    };
    let list = tokio::time::timeout(Duration::from_secs(12), work).await.ok().flatten();
    near::keep(t, 0, list.as_deref().unwrap_or_default());
    // Without a network, an old one will do.
    list.or_else(|| near::list(t, 0, true))
}
/// And YouTube's radio.
async fn after_youtube(api: &ApiClient, t: &Track) -> Option<Vec<Track>> {
    if let Some(list) = near::list(t, 1, false) {
        return Some(list);
    }
    let work = async { engine().radio(&on_youtube(api, t).await?, 30).await.ok() };
    let list = tokio::time::timeout(Duration::from_secs(12), work).await.ok().flatten();
    near::keep(t, 1, list.as_deref().unwrap_or_default());
    list.or_else(|| near::list(t, 1, true))
}
/// What YouTube recommends after each of `seeds`, with whose it is, in no longer than `wait`.
pub async fn youtube_after(api: ApiClient, seeds: Vec<Track>, wait: Duration) -> Vec<(Track, Vec<Track>)> {
    let mut tasks = tokio::task::JoinSet::new();
    for (i, t) in seeds.into_iter().enumerate() {
        let api = api.clone();
        tasks.spawn(async move {
            // Not the account's: it's the song that has to say what goes with it.
            let list = async { engine().plain_radio(&on_youtube(&api, &t).await?, 30).await.ok() }.await;
            (i, t, list.unwrap_or_default())
        });
    }
    let mut found = Vec::new();
    let mut end = tokio::time::Instant::now() + wait;
    while let Ok(Some(one)) = tokio::time::timeout_at(end, tasks.join_next()).await {
        let Ok((i, t, mut list)) = one else { continue };
        // An hour of music isn't a song.
        list.retain(|t| t.duration_ms <= LONGEST);
        if !list.is_empty() {
            found.push((i, t, list));
            // With half of them it's already known what it's about.
            if found.len() == 3 {
                end = end.min(tokio::time::Instant::now() + Duration::from_millis(900));
            }
        }
    }
    found.sort_by_key(|(i, ..)| *i);
    found.into_iter().map(|(_, t, l)| (t, l)).collect()
}
#[cfg(test)]
pub async fn spotify_after(api: &ApiClient, t: &Track) -> Vec<Track> {
    after_spotify(api, t).await.unwrap_or_default()
}
/// What both services recommend after each of `seeds`. A source that fails or takes long
/// is left out.
pub async fn recommended(api: ApiClient, seeds: Vec<Track>) -> Vec<Vec<Track>> {
    let mut tasks = tokio::task::JoinSet::new();
    for t in seeds {
        let (theirs, song) = (api.clone(), t.clone());
        tasks.spawn(async move { after_spotify(&theirs, &song).await });
        let api = api.clone();
        tasks.spawn(async move { after_youtube(&api, &t).await });
    }
    let mut lists: Vec<Vec<Track>> = Vec::new();
    // With something to show, the slow ones aren't waited for long.
    let mut end = tokio::time::Instant::now() + Duration::from_secs(13);
    while let Ok(Some(list)) = tokio::time::timeout_at(end, tasks.join_next()).await {
        let list = list.ok().flatten().filter(|l| !l.is_empty());
        // The more there are, the less the next one would change.
        if list.is_some() {
            let wait = 1700u64.saturating_sub(130 * lists.len() as u64).max(250);
            end = end.min(tokio::time::Instant::now() + Duration::from_millis(wait));
        }
        lists.extend(list);
    }
    // The ones on their way are remembered for the next time.
    tasks.detach_all();
    lists
}

/// What to play when a list ends: `around` is its songs, first the one to go on from.
async fn go_on(api: ApiClient, taste: Arc<Taste>, mix: Mix, liked: Vec<Track>, around: Vec<Track>) -> Vec<Track> {
    let mut seeds: Vec<Track> = Vec::new();
    let step = (around.len() / 4).max(1);
    for t in around.first().into_iter().chain(around.iter().skip(1).step_by(step).take(4)).chain(&liked) {
        if youtube::is_track(&t.uri) && !seeds.iter().any(|s| s.uri == t.uri) {
            seeds.push(t.clone());
        }
    }
    let skip = around.iter().chain(&liked).map(song_key).collect();
    let lists = recommended(api, seeds).await;
    pick(&taste, &lists, &skip, &mix, 20, now())
}
/// The song being heard, and how much of it was.
struct Hearing {
    track: Track,
    suggested: bool,
    position: u64,
    heard: u64,
    length: u64,
    /// Where it began to be heard: some start at their best moment.
    from: u64,
}
#[derive(Default)]
pub struct Magic {
    /// How many times it suggested, to know when a forgotten one is due.
    turn: usize,
    taste: Taste,
    loaded: bool,
    hearing: Option<Hearing>,
    /// Songs heard well, latest last: what suggestions start from.
    liked: Vec<Track>,
    /// The context and song suggestions were last asked for at.
    asked: Option<(u64, String)>,
    busy: bool,
    /// When a song was last passed by at once.
    passed: Option<Instant>,
    /// The artists of the last suggestions that were skipped, latest last.
    missed: Vec<String>,
    /// How many saved songs were taken into account.
    known: usize,
    /// The player has what was learned.
    judged: bool,
    warmed: bool,
}
/// Skipping several this soon, in seconds, is looking for something, not disliking them.
const GLANCE: u64 = 10;
impl Magic {
    /// What was learned came from another device: it's read again.
    pub fn reload(&mut self) {
        (self.loaded, self.judged) = (false, false);
    }
    fn load(&mut self) {
        if !std::mem::replace(&mut self.loaded, true) {
            self.taste = user_data::read_whole(&path()).unwrap_or_default();
        }
    }
    /// The artists of the last songs that were heard well.
    fn session(&self) -> Vec<String> {
        self.liked.iter().rev().take(5).filter_map(|t| youtube::artists(t).into_iter().next()).collect()
    }
    fn keep(&self) {
        if cfg!(test) {
            return;
        }
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let taste = self.taste.clone();
        tokio::task::spawn_blocking(move || {
            let _one = WRITING.lock();
            if let Ok(data) = serde_json::to_vec(&taste) {
                let _ = user_data::write_whole(&path(), &data);
            }
        });
    }
    /// Follows playback. Only time really heard counts, not what's jumped over.
    fn follow(&mut self, a: &PlayerState) -> bool {
        // A clip is only a taste: how it went is learned apart.
        let playing = a.now_playing.as_ref().filter(|t| youtube::is_track(&t.uri) && t.narration.is_none() && a.aside.is_none());
        let mut learned = false;
        let over = self.hearing.as_ref().is_some_and(|h| {
            let again = h.heard * 10 > h.length * 7 && a.position_ms < 3000 && h.position > a.position_ms + 3000;
            again || playing.is_none_or(|t| t.uri != h.track.uri)
        });
        if over {
            let h = self.hearing.take().unwrap();
            // Less than a second and a half is passing by, on the way to another song.
            if h.length > 0 && h.heard >= 1500 {
                let part = (h.heard as f32 / h.length.saturating_sub(h.from).max(30_000) as f32).min(1.);
                self.load();
                let glanced = h.heard < GLANCE * 1000 && part < 0.35;
                let looking = glanced && self.passed.is_some_and(|p| p.elapsed().as_secs() < 2 * GLANCE);
                self.passed = glanced.then(Instant::now);
                let who = youtube::artists(&h.track).into_iter().next().unwrap_or_default();
                if looking {
                    self.taste.add(&h.track, -0.1, now());
                } else {
                    self.taste.learn(&h.track, part, h.suggested, now());
                }
                if h.suggested {
                    if part < 0.35 { self.missed.push(who) } else { self.missed.clear() }
                }
                self.keep();
                self.judged = false;
                learned = true;
                if part >= 0.7 {
                    let first = |t: &Track| youtube::artists(t).into_iter().next().unwrap_or_default();
                    let one = first(&h.track);
                    for other in self.liked.iter().rev().take(4).map(first).collect::<Vec<_>>() {
                        self.taste.link(&one, &other);
                    }
                    self.liked.retain(|t| t.uri != h.track.uri);
                    self.liked.push(h.track);
                    if self.liked.len() > 20 {
                        self.liked.remove(0);
                    }
                }
            }
        }
        if let Some(t) = playing {
            let h = self.hearing.get_or_insert_with(|| Hearing {
                track: t.clone(),
                suggested: a.suggested.contains(&t.uri),
                position: a.position_ms,
                heard: 0,
                length: 0,
                from: a.position_ms,
            });
            // It went to its place once it was open, or back to the start.
            if h.heard < 1500 {
                h.from = a.position_ms;
            }
            h.from = h.from.min(a.position_ms);
            h.length = a.duration_ms;
            let step = a.position_ms.saturating_sub(h.position);
            if a.is_playing() && step < 2500 {
                h.heard += step;
            }
            h.position = a.position_ms;
        }
        learned
    }
}

impl Desk {
    pub fn magic_tick(&mut self) {
        let a = self.audio.clone();
        let before = self.v.magic.missed.len();
        self.v.magic.follow(&a);
        self.know_saved();
        if !self.v.magic.judged {
            self.v.magic.judged = true;
            self.v.magic.load();
            let taste = Arc::new(self.v.magic.taste.clone());
            let judge = taste.clone();
            self.player.send(PlayerCommand::Judge(Arc::new(move |t, magic| judge.turn(t, magic, now()))));
            let mix = Mix { session: self.v.magic.session(), ..self.mix_wanted() };
            let liked: Vec<Track> = self.v.magic.liked.iter().rev().take(3).cloned().collect();
            self.player.send(PlayerCommand::Guide(Arc::new(move |api, around| {
                let (taste, mix, liked) = (taste.clone(), mix.clone(), liked.clone());
                Box::pin(go_on(api, taste, mix, liked, around))
            })));
        }
        self.warm_up();
        self.for_you();
        // A suggestion that missed takes with it the ones like it; two in a row, all.
        if self.v.magic.missed.len() > before {
            let missed = &self.v.magic.missed;
            let away: Vec<String> = a
                .upcoming
                .iter()
                .map(|u| &u.track)
                .filter(|t| a.suggested.contains(&t.uri) && (missed.len() > 1 || youtube::artists(t).first() == missed.last()))
                .map(|t| t.uri.clone())
                .collect();
            if !away.is_empty() {
                self.player.send(PlayerCommand::Withdraw(away));
                return;
            }
        }
        if !a.magic || !a.is_playing() || self.v.magic.busy || !self.v.connect_remote.is_empty() {
            return;
        }
        let Some(song) = &a.now_playing else { return };
        let ahead: Vec<&Track> = a
            .upcoming
            .iter()
            .filter(|u| matches!(u.source, UpcomingSource::Context(_)))
            .map(|u| &u.track)
            .collect();
        // Enough of them within reach, or too little left to put any in.
        let near = ahead.iter().take(12).filter(|t| a.suggested.contains(&t.uri)).count();
        if near >= 2 || ahead.len() < 3 {
            return;
        }
        let key = (a.context_revision, song.uri.clone());
        if self.v.magic.asked.as_ref() == Some(&key) {
            return;
        }
        let m = &mut self.v.magic;
        m.load();
        // One of the loved ones too, another each time: they say the most about the taste.
        let loved: Vec<Track> = match self.pages.get(&Route::item(LIKED)).map(AsRef::as_ref) {
            Some(Page::List(l)) => {
                let all: Vec<&Track> = l.tracks.iter().filter(|t| self.loved(t) && youtube::is_track(&t.uri)).collect();
                (!all.is_empty()).then(|| all[self.v.magic.turn % all.len()].clone()).into_iter().collect()
            }
            _ => Vec::new(),
        };
        // From this song, the last ones that were liked, and some of the list: it keeps its
        // character while it follows what's heard. Many agree better than one.
        let m = &mut self.v.magic;
        m.turn += 1;
        let own = |t: &&Track| !a.suggested.contains(&t.uri);
        let mut seeds: Vec<Track> = Vec::new();
        let coming = ahead.iter().copied().filter(own).skip(m.turn % 3).step_by(3).take(4);
        // After two misses in a row, only what was liked.
        let lost = m.missed.len() > 1;
        for t in Some(song).filter(|t| own(t) && !lost).into_iter().chain(m.liked.iter().rev().take(3)).chain(coming).chain(loved.iter()) {
            if !seeds.iter().any(|s| s.uri == t.uri) {
                seeds.push(t.clone());
            }
        }
        m.asked = Some(key);
        m.busy = true;
        let jobs = self.jobs.clone();
        let revision = a.context_revision;
        tokio::spawn(async move {
            let lists = recommended(jobs.api.clone(), seeds).await;
            jobs.send(Event::Magic(revision, lists));
        });
    }
    pub fn magic_found(&mut self, revision: u64, mut lists: Vec<Vec<Track>>) {
        self.v.magic.busy = false;
        for list in &mut lists {
            list.retain(|t| !self.track_blocked(t));
        }
        let a = &self.audio;
        let mut skip: HashSet<String> = a.upcoming.iter().map(|u| song_key(&u.track)).collect();
        skip.extend(a.now_playing.iter().chain(&self.v.magic.liked).map(song_key));
        let before = a.upcoming.iter().rev().map(|u| &u.track).find(|t| a.suggested.contains(&t.uri)).or(a.now_playing.as_ref());
        let around = a.upcoming.iter().take(8).map(|u| &u.track).chain(self.v.magic.liked.iter().rev().take(5)).chain(&a.now_playing);
        let lost = self.v.magic.missed.len() > 1;
        let mix = Mix {
            share: self.extra.magic_mix,
            // Two misses in a row: back to what's known until one is liked.
            bold: if lost { 0 } else { self.extra.magic_bold.unwrap_or(1) },
            better: self.extra.service.or(self.better_service().filter(|_| !self.extra.own_copy)),
            last: before.and_then(|t| Service::of(&t.uri)),
            near: around.filter_map(|t| youtube::artists(t).into_iter().next()).collect(),
            session: self.v.magic.session(),
        };
        // More than wanted: the player leaves out the ones its context already has.
        let mut picked = pick(&self.v.magic.taste, &lists, &skip, &mix, BATCH, now());
        // From time to time one that was liked and forgotten comes back. Nine of each ten
        // suggestions should be liked: the fewer are, the more of those there are.
        let m = &self.v.magic;
        let sure = match m.taste.hitting() {
            _ if mix.bold == 3 => 0,
            _ if mix.bold == 2 => (m.turn % 5 == 0) as usize,
            r if r < 0.6 => 2,
            r if r < 0.85 => 1,
            _ => (m.turn % [2, 3][mix.bold] == 0) as usize,
        };
        let old = if sure > 0 { self.old_friends(&mix.session) } else { Vec::new() };
        for (i, t) in old.into_iter().filter(|t| !skip.contains(&song_key(t))).take(sure).enumerate() {
            picked.retain(|p| song_key(p) != song_key(&t));
            picked.truncate(BATCH - 1 - i);
            picked.insert(picked.len().min(1 - i), t);
        }
        if !picked.is_empty() {
            // The more of them are liked, the sooner they come; after a miss they wait.
            let sure = if lost { 0. } else { ((self.v.magic.taste.hitting() - 0.5) / 0.4).clamp(0., 1.) };
            self.player.send(PlayerCommand::Suggest { revision, tracks: picked, sure });
        }
    }
    /// What the account has saved says what's liked before anything is learned.
    fn know_saved(&mut self) {
        let Some(Page::List(l)) = self.pages.get(&Route::item(LIKED)).map(AsRef::as_ref) else { return };
        let m = &mut self.v.magic;
        if m.known == l.tracks.len() {
            return;
        }
        m.known = l.tracks.len();
        let mut times: HashMap<String, f32> = HashMap::new();
        for t in &l.tracks {
            if let Some(a) = youtube::artists(t).into_iter().next() {
                *times.entry(a).or_default() += 1.;
            }
        }
        times.values_mut().for_each(|n| *n = 0.9 * n.ln_1p());
        m.taste.saved = times;
        m.judged = false;
    }
    /// Some songs of the listener's to start from: often heard, and saved.
    pub fn starting_points(&mut self, turn: usize, n: usize) -> Vec<Track> {
        let mut found: Vec<Track> = Vec::new();
        for i in 0..n * 2 {
            let saved = match self.pages.get(&Route::item(LIKED)).map(AsRef::as_ref) {
                // The first one asked for is a loved one, if there is any.
                Some(Page::List(l)) if i == 1 && l.tracks.iter().any(|t| self.loved(t)) => {
                    let all: Vec<&Track> = l.tracks.iter().filter(|t| self.loved(t)).collect();
                    Some(all[turn % all.len()].clone())
                }
                Some(Page::List(l)) if i % 2 == 1 && !l.tracks.is_empty() => Some(l.tracks[(turn * 13 + i * 29) % l.tracks.len().min(200)].clone()),
                _ => self.v.heard.favorite(turn + i * 3),
            };
            let Some(t) = saved.filter(|t| t.playable && youtube::is_track(&t.uri) && !self.track_blocked(t)) else { continue };
            // One skipped more than heard isn't what's liked.
            let skipped = self.v.magic.taste.songs.get(&song_key(&t)).is_some_and(|s| s.skipped > s.heard);
            if !skipped && found.len() < n && !found.iter().any(|f| song_key(f) == song_key(&t)) {
                found.push(t);
            }
        }
        found
    }
    /// Asks for what goes with the listener's songs before anybody wants it.
    fn warm_up(&mut self) {
        if self.v.magic.warmed || cfg!(test) || !self.audio.is_playing() || self.audio.position_ms < 15_000 {
            return;
        }
        self.v.magic.warmed = true;
        let seeds = self.starting_points(1, 6);
        let api = self.jobs.api.clone();
        tokio::spawn(async move {
            for t in seeds {
                let _ = tokio::join!(after_spotify(&api, &t), after_youtube(&api, &t));
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
    }
    /// How suggestions are chosen, as it's set.
    fn mix_wanted(&self) -> Mix {
        Mix {
            share: self.extra.magic_mix,
            bold: self.extra.magic_bold.unwrap_or(1),
            better: self.extra.service.or(self.better_service().filter(|_| !self.extra.own_copy)),
            ..Default::default()
        }
    }
    /// Songs for Home, once and then every few hours.
    fn for_you(&mut self) {
        let h = &self.v.homes;
        let soon = h.sought.is_some_and(|(at, wait)| at.elapsed().as_secs() < wait);
        if (cfg!(test) && std::env::var_os("RUSTIFY_TRIAL").is_none()) || soon || self.jobs.guest || !matches!(self.pages.get(&Route::item(LIKED)).map(AsRef::as_ref), Some(Page::List(_))) {
            return;
        }
        self.v.magic.load();
        // Another corner of what's liked each time.
        let turn = (now() / 10_800) as usize;
        let mut seeds = self.starting_points(turn, 8);
        // Two of them from the mixed list that's played most.
        if let Some(l) = self.first_mixed().and_then(|u| lists::page(&u).ok()).filter(|l| !l.tracks.is_empty() && seeds.len() > 4) {
            seeds.truncate(6);
            for i in 0..2 {
                let t = &l.tracks[(turn * 13 + i * 29) % l.tracks.len()];
                if t.playable && youtube::is_track(&t.uri) && !self.track_blocked(t) && !seeds.iter().any(|s| song_key(s) == song_key(t)) {
                    seeds.push(t.clone());
                }
            }
        }
        // The library may be on its way.
        self.v.homes.sought = Some((Instant::now(), if seeds.len() < 3 { 2 } else { 3 * 3600 }));
        if seeds.len() < 3 {
            return;
        }
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let lists = recommended(jobs.api.clone(), seeds).await;
            jobs.send(Event::ForYou(lists));
        });
    }
    /// Whether the listener has heard or saved songs of its artist.
    pub fn knows_artist(&self, t: &Track) -> bool {
        youtube::artists(t).first().is_some_and(|a| self.v.magic.taste.knows(a))
    }
    /// The `n` songs of `lists` that suit best what's liked. `bold`: a bit of everything,
    /// what's known, what's new, or only what's new and most like it.
    pub fn choose_songs(&mut self, lists: &[Vec<Track>], skip: &HashSet<String>, bold: usize, n: usize) -> Vec<Track> {
        self.v.magic.load();
        let mix = Mix {
            share: self.extra.magic_mix,
            bold: [1, 0, 2, 3][bold.min(3)],
            better: self.extra.service.or(self.better_service().filter(|_| !self.extra.own_copy)),
            session: self.v.magic.session(),
            ..Default::default()
        };
        let mut songs = pick(&self.v.magic.taste, lists, skip, &mix, n, now());
        if !songs.is_empty() && bold < 2 {
            for (i, t) in self.old_friends(&mix.session).into_iter().filter(|t| !skip.contains(&song_key(t))).take(if bold == 1 { 6 } else { 3 }).enumerate() {
                if !songs.iter().any(|s| song_key(s) == song_key(&t)) {
                    songs.insert((3 + i * 6).min(songs.len()), t);
                }
            }
        }
        songs
    }
    /// The best of `lists` as suggestions are set, and nothing that isn't in them.
    pub fn choose_there(&mut self, lists: &[Vec<Track>], skip: &HashSet<String>, n: usize) -> Vec<Track> {
        self.v.magic.load();
        let mix = Mix { session: self.v.magic.session(), ..self.mix_wanted() };
        pick(&self.v.magic.taste, lists, skip, &mix, n, now())
    }
    pub fn songs_about(&mut self, lists: &[Vec<Track>], skip: &HashSet<String>, words: &str, n: usize) -> Vec<Track> {
        self.v.magic.load();
        let better = self.extra.service.or(self.better_service().filter(|_| !self.extra.own_copy));
        about(&self.v.magic.taste, lists, skip, words, better, n, now())
    }
    pub fn reason(&mut self, t: &Track) -> Reason {
        self.v.magic.load();
        self.v.magic.taste.reason(t, now())
    }
    pub fn old_friends_now(&mut self) -> Vec<Track> {
        let session = self.v.magic.session();
        self.old_friends(&session)
    }
    /// Songs the listener liked and hasn't heard for long, the ones that suit now first.
    fn old_friends(&mut self, session: &[String]) -> Vec<Track> {
        let mut songs = match self.pages.get(&Route::item(LIKED)).map(AsRef::as_ref) {
            Some(Page::List(l)) => l.tracks.clone(),
            _ => Vec::new(),
        };
        songs.extend(self.v.heard.old());
        let mut seen = HashSet::new();
        songs.retain(|t| t.playable && !self.track_blocked(t) && seen.insert(song_key(t)));
        self.v.magic.load();
        self.v.magic.taste.forgotten(&songs, session, now())
    }
    /// A clip was heard until `part` of it, or its song was kept whole.
    pub fn magic_clip(&mut self, t: &Track, part: f32, whole: bool) {
        let points = if whole { 1. } else if part > 0.85 { 0.35 } else if part < 0.3 { -0.3 } else { 0. };
        let m = &mut self.v.magic;
        m.load();
        m.taste.add(t, points, now());
        m.keep();
    }
    /// Whether it's one of the best loved, on either service.
    pub fn loved(&self, t: &Track) -> bool {
        !self.extra.loved.is_empty() && self.extra.loved.contains(&song_key(t))
    }
    /// Marks a song as one of the best loved, which also is liked, or takes the mark away.
    pub fn love(&mut self, ctx: &mut Context, t: &Track, on: bool) {
        let key = song_key(t);
        if on == self.extra.loved.contains(&key) {
            return;
        }
        if on {
            self.extra.loved.insert(key.clone());
            if !self.saved(&t.uri) {
                self.like(ctx, t);
            }
        } else {
            self.extra.loved.remove(&key);
        }
        let m = &mut self.v.magic;
        m.load();
        m.taste.love(t, on, now());
        m.judged = false;
        m.keep();
        self.save();
    }
    /// A press on a song's heart. Two in a row mark it as loved; one alone likes it or not.
    pub fn heart_pressed(&mut self, ctx: &mut Context, t: &Track) {
        // One pressed on another song a moment ago does its thing first.
        if self.v.hearts.as_ref().is_some_and(|(u, _)| u.uri != t.uri) {
            if let Some(pending) = &mut self.v.hearts {
                pending.1 = f64::MIN;
            }
            self.hearts_tick(ctx);
        }
        if self.v.hearts.take().is_some_and(|(u, at)| u.uri == t.uri && ctx.time - at < TWICE) {
            let on = !self.loved(t);
            self.love(ctx, t, on);
            ctx.toast(Some(Icon::Heart), if on { "Me encanta: la tendré muy en cuenta" } else { "Queda como una más de las que te gustan" });
            return;
        }
        self.v.hearts = Some((t.clone(), ctx.time));
        // Liking it can't be wrong; taking it off waits, in case another press comes.
        if !self.saved(&t.uri) {
            self.like(ctx, t);
            self.v.hearts_done = true;
        } else {
            self.v.hearts_done = false;
        }
        ctx.request_repaint_after(Duration::from_millis(60));
    }
    pub fn hearts_tick(&mut self, ctx: &mut Context) {
        let Some((t, at)) = &self.v.hearts else { return };
        if ctx.time - at < TWICE {
            ctx.request_repaint_after(Duration::from_millis(60));
            return;
        }
        let t = t.clone();
        self.v.hearts = None;
        if !self.v.hearts_done {
            self.love(ctx, &t, false);
            self.like(ctx, &t);
        }
    }
    /// The heart of a song: one for liked, two for loved.
    pub fn heart(&mut self, ui: &mut Ui, key: impl std::hash::Hash, a: Rect, t: &Track) -> bool {
        let (on, loved) = (self.saved(&t.uri), self.loved(t));
        let tip = if loved { "Te encanta" } else if on { "Te gusta  ·  dos toques: Me encanta" } else { "Me gusta  ·  dos toques: Me encanta" };
        let (r, h) = hit(ui, key, a, tip);
        let k = ui.ctx.animate_bool(r.id.with("on"), on, Tuning::BOUNCY).clamp(0., 1.3);
        let two = ui.ctx.animate_bool(r.id.with("two"), loved && on, Tuning::BOUNCY).clamp(0., 1.3);
        let side = a.width().min(a.height());
        let b = a.shrink(press(ui, &r) * 2.);
        let mut p = ui.painter();
        p.fill(b, Corner::Capsule, Color::white(h * 0.115));
        let size = side * (0.53 + 0.04 * h + 0.03 * k);
        let ink = muted_color().lerp(text_color(), h).lerp(PINK, k.min(1.));
        let c = a.center();
        if two > 0.02 {
            // The second one looks out from behind the first.
            let by = side * 0.1 * two;
            p.shadow(Rect::from_center_size(c, vec2(size * 0.5, size * 0.5)), Corner::Capsule, 9., PINK.fade(0.4 * two.min(1.)));
            p.icon(c + vec2(by * 1.25, -by * 0.95), size * 0.86, Icon::Heart, PINK.lerp(WHITE, 0.45).fade(two.min(1.)));
            let front = c + vec2(-by * 0.75, by * 0.55);
            p.icon(front, size * 0.92 + 3.2, Icon::Heart, Color::hex(0x24101c).fade(0.75 * two.min(1.)));
            p.icon(front, size * (1. - 0.08 * two.min(1.)), Icon::Heart, PINK);
        } else {
            p.icon(c, size, Icon::Heart, ink);
        }
        if r.clicked() {
            self.heart_pressed(ui.ctx, t);
        }
        r.clicked()
    }
    /// What has been learned until now, to be told: artists and songs.
    pub fn taste_size(&mut self) -> (usize, usize) {
        self.v.magic.load();
        let t = &self.v.magic.taste;
        (t.artists.len(), t.songs.len())
    }
    pub fn forget_taste(&mut self) {
        let m = &mut self.v.magic;
        m.taste = Taste::default();
        (m.known, m.judged) = (0, false);
        near::forget();
        m.loaded = true;
        m.liked.clear();
        m.keep();
    }
    /// A like says more than hearing it through.
    pub fn magic_liked(&mut self, t: &Track, on: bool) {
        let suggested = self.audio.suggested.contains(&t.uri);
        let m = &mut self.v.magic;
        m.load();
        m.taste.kept(t, on, suggested, now());
        m.judged = false;
        m.keep();
    }
    pub fn set_magic(&mut self, on: bool) {
        self.extra.magic = on;
        self.player.set_magic(on);
        if on {
            self.player.set_shuffle(true);
            self.v.magic.asked = None;
        }
        self.save();
    }
}

#[cfg(test)]
mod trial;
#[cfg(test)]
mod tests {
    use super::*;
    fn song(uri: &str, title: &str, artist: &str) -> Track {
        Track {
            uri: format!("{uri}:track:{title}"),
            title: title.into(),
            artist_names: artist.into(),
            duration_ms: 200_000,
            playable: true,
            ..Default::default()
        }
    }
    fn sound(youtube: bool) -> Mix {
        Mix { share: 1, better: youtube.then_some(Service::YouTube), ..Default::default() }
    }
    #[test]
    fn keeping_loving_and_finishing_all_count() {
        let mut taste = Taste::default();
        let (kept, plain, left) = (song("spotify", "a", "Uno"), song("spotify", "b", "Dos"), song("youtube", "c", "Tres"));
        let day = 100 * 86_400;
        // Saved from a suggestion, and loved.
        taste.kept(&kept, true, true, day);
        taste.love(&kept, true, day);
        let other = |a: &str| song("spotify", "otra", a);
        assert!(taste.score(&other("Uno"), &[], day) > taste.score(&other("Dos"), &[], day) + 0.5);
        // One whose songs are always left halfway loses to one heard whole.
        for i in 0..4 {
            taste.learn(&plain, 0.95, false, day + i * 90_000);
            taste.learn(&left, 0.45, false, day + i * 90_000);
        }
        assert!(taste.finishes("dos", day) == 0. && taste.finishes("tres", day) < 0.);
        // An unusual length weighs against, once there's enough to tell.
        for i in 0..30 {
            taste.measure(190_000 + i * 700);
        }
        assert_eq!(taste.odd_length(200_000), 0.);
        assert!(taste.odd_length(900_000) > 0.3);
        // Taking it back undoes it.
        taste.love(&kept, false, day);
        assert_eq!(taste.artists[&youtube::artists(&kept)[0]].loved, 0);
    }
    #[test]
    fn half_and_half_takes_turns() {
        // Both services have them all.
        let of = |s: &str| (0..9).map(|i| song(s, &format!("n{i}"), &format!("Artista {i}"))).collect::<Vec<_>>();
        let lists = [of("spotify"), of("youtube")];
        let whose = |mix: Mix| pick(&Taste::default(), &lists, &HashSet::new(), &mix, 6, 0).iter().map(|t| t.uri.chars().next().unwrap()).collect::<String>();
        assert_eq!(whose(Mix { last: Some(Service::YouTube), ..Default::default() }), "sysysy");
        assert_eq!(whose(Mix { share: 2, ..Default::default() }), "ssyssy");
        assert_eq!(whose(Mix { share: 3, ..Default::default() }), "yysyys");
        // One that sounds clearly worse only brings what the other doesn't have.
        assert_eq!(whose(Mix { better: Some(Service::YouTube), ..Default::default() }), "yyyyyy");
    }
    #[test]
    fn discovering_leaves_the_known_for_later() {
        let mut taste = Taste::default();
        for i in 0..4 {
            taste.learn(&song("spotify", &format!("x{i}"), "Ana"), 1., false, 0);
        }
        let lists = [vec![song("spotify", "b", "Beto"), song("spotify", "a", "Ana")]];
        let first = |bold| pick(&taste, &lists, &HashSet::new(), &Mix { bold, ..sound(false) }, 1, 0)[0].title.clone();
        assert_eq!((first(0), first(2)), ("a".into(), "b".into()));
        let near = Mix { bold: 1, near: youtube::artists(&lists[0][1]).into_iter().collect(), ..sound(false) };
        assert_eq!(pick(&taste, &lists, &HashSet::new(), &near, 1, 0)[0].title, "b");
    }
    fn titles(list: &[Track]) -> Vec<&str> {
        list.iter().map(|t| t.title.as_str()).collect()
    }
    #[test]
    fn suggestions_follow_what_is_heard_and_skipped() {
        let now = 100 * DAY as u64;
        let list = vec![song("spotify", "a", "Ana"), song("spotify", "b", "Beto"), song("spotify", "c", "Caro")];
        let lists = [list.clone()];
        let mut taste = Taste::default();
        let none = HashSet::new();
        assert_eq!(titles(&pick(&taste, &lists, &none, &sound(false), 3, now)), ["a", "b", "c"]);
        for i in 0..4 {
            taste.learn(&song("youtube", &format!("x{i}"), "Caro"), 0.95, false, now);
            taste.learn(&song("spotify", &format!("y{i}"), "Ana"), 0.05, true, now);
        }
        assert_eq!(titles(&pick(&taste, &lists, &none, &sound(false), 3, now)), ["c", "b", "a"]);
        // It fades with time.
        let year = now + 400 * DAY as u64;
        assert_eq!(titles(&pick(&taste, &lists, &none, &sound(false), 3, year))[0], "a");
        // One just heard doesn't come back at once.
        taste.learn(&list[2], 1., false, now);
        assert_eq!(titles(&pick(&taste, &lists, &none, &sound(false), 3, now)), ["b", "a", "c"]);
    }
    #[test]
    fn suggestions_come_from_both_services() {
        let spotify = vec![song("spotify", "a", "Ana"), song("spotify", "a2", "Ana"), song("spotify", "b", "Beto"), song("spotify", "both", "Dúo")];
        let youtube = vec![song("youtube", "both", "Dúo"), song("youtube", "z", "Zoe")];
        let taste = Taste::default();
        let lists = [spotify, youtube];
        let got = pick(&taste, &lists, &HashSet::new(), &Mix::default(), 3, 0);
        // The one both name first; one per artist; and one that only YouTube has.
        assert_eq!(got[0].uri, "spotify:track:both");
        assert!(got.iter().any(|t| t.uri == "youtube:track:z"), "{:?}", titles(&got));
        assert_eq!(got.iter().filter(|t| t.artist_names == "Ana").count(), 1);
        assert_eq!(pick(&taste, &lists, &HashSet::new(), &sound(true), 3, 0)[0].uri, "youtube:track:both");
        let skip = HashSet::from([song_key(&lists[1][0])]);
        assert!(!titles(&pick(&taste, &lists, &skip, &sound(false), 3, 0)).contains(&"both"));
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses both accounts, only to read"]
    async fn live_from_youtube_lists() {
        let session = AuthSession::from_default().await.ok().expect("session");
        let api = ApiClient::from_session(&session);
        let mut tasks = tokio::task::JoinSet::new();
        for q in ["Bad Bunny Tití me preguntó", "Junior H El azul", "YOASOBI Idol", "Soda Stereo De música ligera", "Kordhell Murder in my mind", "Fred again Delilah", "Grupo Frontera No se va", "Phoebe Bridgers Motion Sickness"] {
            let api = api.clone();
            tasks.spawn(async move {
                let found = engine().run(async move { rustify_youtube::ytm::search_songs_in_english(engine().api(), q, false).await }).await.unwrap_or_default();
                let song = convert::tracks(&found).into_iter().next()?;
                let start = Instant::now();
                let twin = twin::find(&api, &song).await;
                let searched = start.elapsed();
                let lists = recommended(api, vec![song.clone()]).await;
                let count = |y: bool| lists.iter().flatten().filter(|t| youtube::is_youtube(&t.uri) == y).count();
                let mut say = format!("{} · {}: twin {:?} in {searched:?}, {} from Spotify, {} from YouTube, {:?}", song.title, song.artist_names, twin.map(|t| t.exact), count(false), count(true), start.elapsed());
                for better in [None, Some(Service::Spotify), Some(Service::YouTube)] {
                    let mix = Mix { better, last: Some(Service::YouTube), ..Default::default() };
                    let got = pick(&Taste::default(), &lists, &HashSet::new(), &mix, 6, 0);
                    say += &format!("\n   {better:?}: {}", got.iter().map(|t| format!("{} {}", if youtube::is_youtube(&t.uri) { "Y" } else { "S" }, t.title)).collect::<Vec<_>>().join(" | "));
                }
                Some(say)
            });
        }
        while let Some(r) = tasks.join_next().await {
            println!("{}", r.unwrap().unwrap_or_default());
        }
    }
    #[test]
    fn it_knows_the_hour_and_what_goes_together() {
        let now = 100 * DAY as u64;
        let night = now + 12 * 3600;
        let mut taste = Taste::default();
        // Ana by the hour of `now`, Beto twelve hours later; as much of one as of the other.
        for i in 0..6 {
            let day = i * 7 * DAY as u64;
            taste.learn(&song("spotify", &format!("a{i}"), "Ana"), 1., false, now - day);
            taste.learn(&song("spotify", &format!("b{i}"), "Beto"), 1., false, night - 7 * DAY as u64 - day);
        }
        let (a, b) = (song("spotify", "a", "Ana"), song("spotify", "b", "Beto"));
        assert!(taste.suits_hour("ana", now) > 0.3 && taste.suits_hour("beto", now) < -0.3);
        assert!(taste.score(&a, &[], now) > taste.score(&b, &[], now));
        let before = taste.score(&b, &["caro".into()], now);
        (0..4).for_each(|_| taste.link("caro", "beto"));
        assert!(taste.score(&b, &["caro".into()], now) > before + 0.2);
    }
    #[test]
    fn loved_ones_rest_and_forgotten_ones_come_back() {
        let day = DAY as u64;
        let now = 200 * day;
        let mut taste = Taste::default();
        let (new, old, bad) = (song("spotify", "new", "Ana"), song("spotify", "old", "Ana"), song("spotify", "bad", "Ana"));
        for i in 0..4 {
            taste.learn(&new, 1., false, now - i * day);
            taste.learn(&old, 1., false, now - (60 + i) * day);
            taste.learn(&bad, 0.05, false, now - (60 + i) * day);
        }
        for t in [&new, &old] {
            taste.songs.get_mut(&song_key(t)).unwrap().loved = true;
        }
        // Loved as they both are, the one heard every day waits.
        assert!(taste.score(&old, &[], now) > taste.score(&new, &[], now) + 1.);
        assert_eq!(titles(&taste.forgotten(&[new, old, bad], &[], now)), ["old"]);
    }
    #[test]
    fn a_set_is_about_what_was_asked() {
        let two = |i: usize| vec![song("spotify", &format!("a{i}"), "Ado"), song("youtube", &format!("b{i}"), "Ben")];
        let lists = vec![(0..6).flat_map(two).collect::<Vec<_>>(), vec![song("spotify", "c", "Cleo"), song("spotify", "a0", "Ado")]];
        let none = HashSet::new();
        let set = |words: &str, skip| about(&Taste::default(), &lists, skip, words, None, 8, 1_000_000);
        // Nobody fills it unless they were named, and nobody goes twice in a row if avoidable.
        let jazz = set("jazz", &none);
        assert_eq!(jazz.iter().filter(|t| t.artist_names == "Ado").count(), 2);
        assert!(jazz.windows(2).all(|w| w[0].artist_names != w[1].artist_names));
        assert_eq!(jazz[0].title, "a0");
        assert_eq!(set("Ado", &none).iter().filter(|t| t.artist_names == "Ado").count(), 5);
        let skip: HashSet<String> = jazz.iter().map(key).collect();
        assert!(set("jazz", &skip).iter().all(|t| !skip.contains(&key(t))));
        let hour = Track { duration_ms: 3_600_000, ..song("youtube", "hour", "Dora") };
        assert!(about(&Taste::default(), &[vec![hour]], &none, "jazz", None, 8, 1_000_000).is_empty());
        // And it knows why each one is there.
        let day = DAY as u64;
        let mut taste = Taste::default();
        for i in 0..4 {
            taste.learn(&jazz[0], 1., false, 100 * day - i * day);
        }
        assert_eq!(taste.reason(&jazz[0], 101 * day + 12 * 3600), Reason::Liked);
        assert_eq!(taste.reason(&jazz[0], 130 * day), Reason::Back);
        assert_eq!(taste.reason(&jazz[1], 101 * day), Reason::New);
    }
    /// What's saved counts before anything is learned, and what's skipped shows in how
    /// much is left to chance.
    #[test]
    fn it_begins_from_what_is_saved_and_notices_its_misses() {
        let mut taste = Taste { saved: HashMap::from([("caro".into(), 1.6)]), ..Default::default() };
        let lists = [vec![song("spotify", "a", "Ana"), song("spotify", "c", "Caro")]];
        assert_eq!(pick(&taste, &lists, &HashSet::new(), &sound(false), 1, 0)[0].title, "c");
        assert_eq!(taste.reason(&lists[0][1], 0), Reason::Liked);
        assert!(taste.hitting() > 0.84);
        (0..6).for_each(|i| taste.learn(&song("spotify", &format!("x{i}"), "Nadie"), 0.05, true, 1000));
        assert!(taste.hitting() < 0.6, "{}", taste.hitting());
        (0..14).for_each(|i| taste.learn(&song("spotify", &format!("y{i}"), "Caro"), 1., true, 1000));
        assert!(taste.hitting() > 0.8, "{}", taste.hitting());
        // The saved ones aren't written among what was learned.
        assert!(!serde_json::to_string(&taste).unwrap().contains("saved"));
    }
    #[tokio::test]
    async fn looking_for_something_is_not_disliking() {
        let mut m = Magic { loaded: true, ..Default::default() };
        for i in 0..6 {
            let t = song("spotify", &format!("s{i}"), "Ana");
            let mut a = PlayerState { now_playing: Some(t), playing: true, duration_ms: 200_000, ..Default::default() };
            for p in [0, 1000, 2000, 3000] {
                a.position_ms = p;
                m.follow(&a);
            }
        }
        // Only the first counts as skipped; five passed by in seconds.
        assert_eq!(m.taste.songs.values().map(|s| s.skipped).sum::<u32>(), 1);
        assert!(m.taste.artist("ana", now()) > -1.2);
    }
    #[test]
    fn it_dares_more_when_new_ones_are_liked() {
        let (mut liked, mut skipped) = (Taste::default(), Taste::default());
        for i in 0..8 {
            let t = song("spotify", &format!("s{i}"), &format!("Nadie {i}"));
            liked.learn(&t, 1., true, 1_000_000);
            skipped.learn(&t, 0.05, true, 1_000_000);
        }
        assert!(liked.daring() > 1.2 && skipped.daring() < 0.8);
    }
    #[tokio::test]
    async fn only_time_heard_counts() {
        let t = song("spotify", "a", "Ana");
        let mut m = Magic { loaded: true, ..Default::default() };
        let mut a = PlayerState { now_playing: Some(t.clone()), playing: true, duration_ms: 10_000, ..Default::default() };
        // Heard for two seconds, then taken to the end.
        for p in [0, 1000, 2000, 9500, 9900] {
            a.position_ms = p;
            assert!(!m.follow(&a));
        }
        let h = m.hearing.as_ref().unwrap();
        assert_eq!((h.heard, h.length), (2400, 10_000));
    }
}
