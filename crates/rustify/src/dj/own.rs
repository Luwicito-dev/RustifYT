//! The app's own DJ, for the accounts Spotify doesn't give its own to (the free ones, and
//! whole countries). It chooses from both services with what magic shuffle has learned, does
//! what it's asked in plain words, and says why each song is there.
use super::*;
use rustify_core::catalog::{load_search_page, SearchGroup};
use rustify_player::twin::Service;
use rustify_youtube::{convert, engine, ytm};

/// How many songs a set has.
const SET: usize = 12;
/// No more of each list than this: the first ones are what it's about.
const DEEP: usize = 60;
const PATIENCE: Duration = Duration::from_secs(14);
pub(super) const EMPTY: &str = "Tu mezcla está vacía. Añádele canciones desde su menú y te la pongo.";
pub(super) const NOTHING: &str = "No encontré música para eso. Prueba con otras palabras.";
pub(super) const HELLO: &str = "Aquí tu DJ. ¿Qué te pongo?";

/// What the own DJ remembers of its set.
#[derive(Default)]
pub(super) struct Own {
    pub asked: Asked,
    /// What was found for the words, for when the set goes on.
    pool: Vec<Vec<Track>>,
    /// What it has already put.
    pub given: HashSet<String>,
    /// Why each song is there.
    pub why: HashMap<String, String>,
    /// The artists it was told to leave out.
    pub away: HashSet<String>,
    pub turn: usize,
    /// How many songs it was asked for.
    size: Option<usize>,
    /// The song that was asked for by its name.
    pub exact: Option<String>,
    /// One being looked for, to put in the queue: next, or last.
    fetch: Option<(mpsc::Receiver<Option<Track>>, String, bool)>,
}

async fn soon<T: Default>(work: impl std::future::Future<Output = Option<T>>) -> T {
    tokio::time::timeout(PATIENCE, work).await.ok().flatten().unwrap_or_default()
}
async fn songs_of(j: &Jobs, uri: String) -> Vec<Track> {
    soon(async {
        match j.read(&Route::item(&uri)).await.ok()? {
            Page::List(mut l) => {
                l.tracks.truncate(DEEP);
                Some(l.tracks)
            }
            _ => None,
        }
    })
    .await
}
/// What there's about it on YouTube Music: two lists people made, and the search's own songs.
pub(super) async fn there(j: &Jobs, words: &str) -> Vec<Vec<Track>> {
    let lists = async {
        let q = words.to_owned();
        let cards = soon(async { engine().run(async move { Ok(convert::cards(&ytm::search_cards(engine().api(), &q, ytm::Filter::Community, false).await?)) }).await.ok() }).await;
        futures_util::future::join_all(cards.into_iter().take(2).map(|c| songs_of(j, c.uri))).await
    };
    let q = words.to_owned();
    let direct = soon(async { engine().run(async move { Ok(convert::tracks(&ytm::search_songs(engine().api(), &q, false).await?)) }).await.ok() });
    let (mut lists, direct) = tokio::join!(lists, direct);
    lists.push(direct);
    lists
}
/// The songs of the first lists people made about it, and of the search itself.
async fn about(j: &Jobs, words: &str) -> Vec<Vec<Track>> {
    let spotify = |group: SearchGroup| async move {
        soon(async {
            if j.guest {
                return None;
            }
            load_search_page(&Pathfinder::new(j.api.clone()), words, group, 0).await.ok()
        })
        .await
    };
    let theirs = async {
        let first = spotify(SearchGroup::Playlists).await.playlists.into_iter().take(2);
        futures_util::future::join_all(first.map(|c| songs_of(j, c.uri))).await
    };
    let direct = async { spotify(SearchGroup::Tracks).await.tracks };
    let (mut lists, mut more, a) = tokio::join!(theirs, there(j, words), direct);
    // The search's own go last.
    let b = more.pop().unwrap_or_default();
    lists.extend(more);
    lists.extend([a, b]);
    lists.retain(|l| !l.is_empty());
    lists
}

/// Whether what was asked for is who sings this, in whatever mood.
fn sings(t: &Track, words: &str) -> bool {
    let want = wish::plain(words.trim_end_matches(tr("con energía")).trim_end_matches(tr("tranquilo")));
    !want.is_empty() && (wish::plain(live::artist(t)) == want || t.artists.iter().any(|a| wish::plain(&a.name) == want) || t.artist_names.split(',').any(|a| wish::plain(a) == want))
}

/// What a request with several parts brings.
async fn asked_for(j: &Jobs, words: &str) -> Vec<Vec<Track>> {
    let p = wish::parts(words);
    let want = async {
        if !p.alike {
            let lists = about(j, &p.want).await;
            // One song, by its name: it goes first, and then what goes with it.
            if let Some(t) = wish::exact(&lists, &p.want).cloned() {
                let mut all = vec![vec![t.clone()]];
                all.extend(magic::recommended(j.api.clone(), vec![t]).await);
                return if all.len() > 1 { all } else { lists };
            }
            return lists;
        }
        // What goes with their best known songs.
        let theirs = async {
            let page = async { load_search_page(&Pathfinder::new(j.api.clone()), &p.want, SearchGroup::Tracks, 0).await.ok() };
            if j.guest { Vec::new() } else { soon(page).await.tracks }
        };
        let q = p.want.clone();
        let there = soon(async { engine().run(async move { Ok(convert::tracks(&ytm::search_songs(engine().api(), &q, false).await?)) }).await.ok() });
        let (mut seeds, there) = tokio::join!(theirs, there);
        if seeds.is_empty() {
            seeds = there;
        }
        seeds.truncate(5);
        magic::recommended(j.api.clone(), seeds).await
    };
    let without = async { if p.without.is_empty() { Vec::new() } else { about(j, &p.without).await } };
    let (mut lists, without) = tokio::join!(want, without);
    if p.without.is_empty() {
        return lists;
    }
    // Whoever is in several lists about it is of that kind.
    let first = |t: &Track| youtube::artists(t).into_iter().next().unwrap_or_default();
    let mut times: HashMap<String, usize> = HashMap::new();
    for l in &without {
        for a in l.iter().map(first).collect::<HashSet<_>>() {
            *times.entry(a).or_default() += 1;
        }
    }
    let songs: HashSet<String> = without.iter().flatten().map(magic::key).collect();
    let word = wish::plain(&p.without);
    for l in &mut lists {
        l.retain(|t| times.get(&first(t)).is_none_or(|n| *n < 2) && !songs.contains(&magic::key(t)) && !wish::plain(&format!("{} {}", t.title, t.artist_names)).contains(&word));
    }
    lists
}

/// Something to read pages with, for the tests.
#[cfg(test)]
pub(super) fn reader(api: ApiClient) -> Jobs {
    Jobs {
        api,
        user: String::new(),
        guest: false,
        tx: mpsc::channel().0,
        limit: Arc::new(tokio::sync::Semaphore::new(8)),
        decoding: Arc::new(tokio::sync::Semaphore::new(1)),
        tracks: Default::default(),
        show_sort: Default::default(),
    }
}
#[cfg(test)]
mod asking {
    use super::*;
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses the accounts of this computer, only to read"]
    async fn requests_with_parts() {
        let session = AuthSession::from_default().await.ok().expect("session");
        let j = reader(ApiClient::from_session(&session));
        let ask = |words: &'static str| {
            let j = j.clone();
            async move {
                let start = Instant::now();
                let lists = asked_for(&j, words).await;
                let found = start.elapsed();
                let songs = magic::about(&Default::default(), &lists, &HashSet::new(), &wish::parts(words).want, None, SET, 1_000_000);
                println!("{words} ({found:.1?}): {}", songs.iter().map(|t| format!("{} · {}", t.title, t.artist_names)).collect::<Vec<_>>().join(" | "));
                songs
            }
        };
        let (alike, without, jazz) = tokio::join!(ask("como Soda Stereo"), ask("rock en español sin Maná"), ask("jazz para estudiar"));
        assert!(alike.len() > 8 && without.len() > 8 && jazz.len() > 8);
        assert!(alike.iter().filter(|t| t.artist_names.contains("Soda Stereo")).count() < 4);
        assert!(without.iter().all(|t| !t.artist_names.contains("Maná")));
    }
}

impl Desk {
    /// Spotify's isn't for this account: the app's is.
    pub(super) fn dj_own(&self) -> bool {
        self.dj_access != Some(true)
    }
    /// Looks for the songs of a set, or for more of the one there is.
    pub(super) fn own_search(&mut self, more: bool, prompt: Option<&str>) -> impl std::future::Future<Output = Vec<Vec<Track>>> + Send + 'static {
        let sounding = self.audio.now_playing.clone().filter(|t| t.narration.is_none());
        let mix = self.mix_known();
        let own = &mut self.dj.own;
        if !more {
            let (words, size) = prompt.map_or((None, None), |p| {
                let (words, size) = wish::amount(p);
                (Some(words).filter(|w| !w.is_empty()), size)
            });
            own.size = size;
            own.asked = match &sounding {
                Some(t) if words.as_deref().is_some_and(wish::same_artist) => Asked::Words(live::artist(t).to_owned()),
                t => Asked::from(words.as_deref(), &own.asked, t.as_ref().map(|t| t.title.as_str())),
            };
            own.pool.clear();
            // What was put a while ago can come back; what's just been heard, not.
            if own.given.len() > 400 {
                own.given.clear();
            }
        }
        own.turn += 1;
        let (turn, asked) = (own.turn, own.asked.clone());
        let mut lists = own.pool.clone();
        let old = if asked == Asked::Old { self.old_friends_now() } else { Vec::new() };
        // From what the set has just had, or from what's liked and is playing.
        let mut seeds: Vec<Track> = Vec::new();
        let mut add = |t: Option<Track>| {
            if let Some(t) = t.filter(|t| t.narration.is_none() && Service::of(&t.uri).is_some() && !seeds.iter().any(|s| s.uri == t.uri)) {
                seeds.push(t);
            }
        };
        let playing = sounding;
        if let (Asked::Like(_), false) = (&asked, more) {
            add(playing.clone());
        }
        if more || asked == Asked::Anything && self.audio.is_playing() {
            add(self.audio.upcoming.last().map(|u| u.track.clone()));
            add(playing.clone());
        }
        match &asked {
            Asked::Like(_) => {}
            Asked::Mix if !mix.is_empty() => add(mix.get(turn * 7 % mix.len()).cloned()),
            _ => {
                add(self.v.heard.favorite(turn));
                add(self.v.heard.favorite(turn + 7));
                add(old.first().cloned());
                // Something else isn't what's playing.
                if asked != Asked::Other {
                    add(playing);
                }
            }
        }
        if !matches!(asked, Asked::Like(_) | Asked::Mix) {
            for t in self.starting_points(turn, 6) {
                if !seeds.iter().any(|s| magic::key(s) == magic::key(&t)) {
                    seeds.push(t);
                }
            }
        }
        seeds.truncate(8);
        let j = self.jobs.clone();
        async move {
            match &asked {
                Asked::Words(words) if !more => lists.extend(asked_for(&j, words).await),
                Asked::Old if old.len() >= SET / 2 => lists.push(old),
                Asked::Mix if mix.is_empty() => {}
                // The mix is the first list.
                Asked::Mix => {
                    lists.push(mix);
                    lists.extend(magic::recommended(j.api.clone(), seeds).await);
                    return lists;
                }
                _ => {
                    lists.push(old);
                    lists.extend(magic::recommended(j.api.clone(), seeds).await);
                }
            }
            lists.retain(|l| !l.is_empty());
            lists
        }
    }
    /// Chooses among what was found.
    pub(super) fn own_set(&mut self, mut lists: Vec<Vec<Track>>) -> Vec<Track> {
        for l in &mut lists {
            let away = &self.dj.own.away;
            l.retain(|t| !self.track_blocked(t) && (away.is_empty() || !youtube::artists(t).first().is_some_and(|a| away.contains(a))));
        }
        let asked = self.dj.own.asked.clone();
        // How many it was asked for, once; it goes on with the usual ones.
        let size = self.dj.own.size.take().unwrap_or(SET);
        // Neither what other sets had nor what's been heard lately. If that's all there is, what
        // was only put; then what was heard; never the one that sounds.
        let mut songs = Vec::new();
        for step in 0..3 {
            let before = self.before();
            let (before, skip) = match step {
                0 => (before, self.dj.own.given.clone()),
                1 => (before.heard(), HashSet::new()),
                _ => (before.now(), HashSet::new()),
            };
            songs = self.own_pick(&lists, &asked, size, skip, &before);
            if !songs.is_empty() {
                break;
            }
        }
        self.dj_puts(&songs);
        let mixed: HashSet<String> = if asked == Asked::Mix { self.mix_known().into_iter().map(|t| t.uri).collect() } else { HashSet::new() };
        for (i, t) in songs.iter().enumerate() {
            let artist = live::artist(t);
            let why = self.reason(t);
            let line = match &asked {
                Asked::Words(w) if i == 0 && self.dj.own.pool.is_empty() => tf("Para «{what}», empiezo con {artist}.", &[("what", w), ("artist", artist)]),
                Asked::Mix if mixed.contains(&t.uri) => tr("De tu mezcla.").into(),
                _ => live::reason(why, &t.title, artist),
            };
            self.dj.own.why.insert(magic::key(t), line);
            self.dj.own.given.insert(magic::key(t));
        }
        // Kept for when the set goes on, which also brings songs like its last ones.
        if matches!(asked, Asked::Words(_)) && self.dj.own.pool.is_empty() {
            self.dj.own.pool = lists;
        }
        songs
    }
    /// The songs of a set, without those of `skip` nor of `before`.
    fn own_pick(&mut self, all: &[Vec<Track>], asked: &Asked, size: usize, mut skip: HashSet<String>, before: &fresh::Before) -> Vec<Track> {
        self.dj.own.exact = None;
        // The song asked for by its name stays: it goes alone in the first list.
        let named = |l: &[Track]| matches!(asked, Asked::Words(_)) && l.len() == 1;
        let mut lists: Vec<Vec<Track>> = all.iter().enumerate().map(|(i, l)| if i == 0 && named(l) { l.clone() } else { l.iter().filter(|t| !before.had(t)).cloned().collect() }).collect();
        // Who was asked for is who sings, while there's something of theirs left.
        if let Asked::Words(words) = asked {
            let theirs = |l: &Vec<Track>| l.iter().filter(|t| sings(t, words)).cloned().collect::<Vec<_>>();
            if all.iter().flat_map(theirs).map(|t| fresh::name(&t)).collect::<HashSet<_>>().len() >= 4 {
                let only: Vec<Vec<Track>> = lists.iter().map(theirs).collect();
                if only.iter().any(|l| !l.is_empty()) {
                    lists = only;
                }
            }
        }
        skip.extend(self.audio.now_playing.iter().map(magic::key));
        let mut seen = HashSet::new();
        let mut songs = match asked {
            Asked::Words(words) => {
                let p = wish::parts(words);
                let mut some = lists.clone();
                if p.fresh {
                    some.iter_mut().for_each(|l| l.retain(|t| !self.knows_artist(t)));
                    // Of some things everything is known.
                    if some.iter().map(Vec::len).sum::<usize>() < 4 {
                        some = lists.clone();
                    }
                }
                let first = lists.first().filter(|l| l.len() == 1 && self.dj.own.pool.is_empty()).and_then(|l| l.first()).filter(|t| wish::exact(&[vec![(*t).clone()]], &p.want).is_some()).cloned();
                if let Some(t) = first {
                    self.dj.own.exact = Some(t.title.clone());
                    skip.insert(magic::key(&t));
                    let mut all = self.choose_songs(&some[1..], &skip, 0, size.max(2) - 1);
                    all.insert(0, t);
                    all
                } else if p.alike { self.choose_songs(&some, &skip, 0, size) } else { self.songs_about(&some, &skip, &p.want, size) }
            }
            Asked::Old => {
                let mut all: Vec<Track> = lists.iter().flatten().filter(|t| seen.insert(fresh::name(t)) && !skip.contains(&magic::key(t))).cloned().collect();
                all.truncate(size);
                all
            }
            Asked::New => self.choose_songs(&lists, &skip, 3, size),
            Asked::Mix => {
                let own = lists.drain(..lists.len().min(1)).next().unwrap_or_default();
                let mut left: Vec<Track> = own.iter().filter(|t| !skip.contains(&magic::key(t))).cloned().collect();
                // Another order each time, and two songs like them among them.
                let turn = self.dj.own.turn as u64;
                left.sort_by_cached_key(|t| {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::hash::DefaultHasher::new();
                    (turn, &t.uri).hash(&mut h);
                    h.finish()
                });
                left.truncate(size.max(4) - 2);
                for (i, t) in self.choose_songs(&lists, &skip, 1, 2).into_iter().enumerate() {
                    if !left.is_empty() && !left.iter().any(|m| magic::key(m) == magic::key(&t)) {
                        left.insert((4 + i * 5).min(left.len()), t);
                    }
                }
                left
            }
            Asked::Like(_) => self.choose_songs(&lists, &skip, 0, size),
            Asked::Anything | Asked::Other => self.choose_songs(&lists, &skip, 0, size),
        };
        // Another version of one that's already in it, or an old friend heard a while ago.
        let mut seen = HashSet::new();
        let exact = self.dj.own.exact.is_some();
        let mut at = 0;
        songs.retain(|t| {
            at += 1;
            seen.insert(fresh::name(t)) && (exact && at == 1 || !before.had(t))
        });
        songs
    }
    /// Looks for one song, to put it in the queue.
    pub(super) fn own_fetch(&mut self, what: String, next: bool) {
        let (tx, rx) = mpsc::channel();
        let (j, words) = (self.jobs.clone(), what.clone());
        self.dj.own.fetch = Some((rx, what, next));
        tokio::spawn(async move {
            let lists = about(&j, &words).await;
            // By its name, or the first one of the search itself, which goes last.
            let one = wish::exact(&lists, &words).or_else(|| lists.iter().rev().flatten().find(|t| t.playable));
            let _ = tx.send(one.cloned());
        });
    }
    pub(super) fn own_fetched(&mut self, ctx: &mut Context) {
        let Some((rx, what, next)) = &self.dj.own.fetch else { return };
        let found = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return ctx.request_repaint_after(Duration::from_millis(80)),
            found => found.ok().flatten(),
        };
        let (what, next) = (what.clone(), *next);
        self.dj.own.fetch = None;
        let line = match found {
            Some(t) => {
                self.queue_track_active(&t, next);
                tf(if next { "«{title}», de {artist}, va después de esta." } else { "«{title}», de {artist}, ya está en la cola." }, &[("title", &t.title), ("artist", live::artist(&t))])
            }
            None => tf("No encontré «{name}».", &[("name", &what)]),
        };
        self.dj.show_feed(ctx.time, Feed::Line(line));
    }
    /// Says why the song that has just begun is there.
    pub(super) fn own_says(&mut self, now: f64) {
        let Some(t) = &self.audio.now_playing else { return };
        if t.uri == self.dj.last_clip {
            return;
        }
        // By name: the other service's copy of it may be the one that sounds.
        if let Some(line) = self.dj.own.why.get(&magic::key(t)).cloned() {
            self.dj.last_clip = t.uri.clone();
            self.dj.show_feed(now, Feed::Line(line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_artist_isnt_a_word() {
        let song = |title: &str, who: &str| Track { title: title.into(), artist_names: who.into(), ..Default::default() };
        assert!(sings(&song("Rude", "MAGIC!"), "MAGIC!"));
        assert!(sings(&song("My Universe", "Coldplay, BTS"), &format!("Coldplay {}", tr("con energía"))));
        assert!(!sings(&song("Magic", "Coldplay"), "MAGIC!"));
        assert!(!sings(&song("So What", "Miles Davis"), "jazz"));
    }
    /// Only looks for songs: nothing is played or saved.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses the accounts of this computer and the network"]
    async fn live_own_dj() {
        let session = AuthSession::from_default().await.ok().expect("session");
        let j = reader(ApiClient::from_session(&session));
        for q in ["jazz tranquilo", "Ado", "synthwave"] {
            let start = Instant::now();
            let lists = about(&j, q).await;
            println!("{q}: {:?} in {:.1?}", lists.iter().map(Vec::len).collect::<Vec<_>>(), start.elapsed());
            let songs = magic::about(&Default::default(), &lists, &HashSet::new(), q, None, SET, 1_000_000);
            for t in &songs {
                println!("   {} — {} [{:?}]", t.title, t.artist_names, Service::of(&t.uri));
            }
            assert!(songs.len() >= 8, "{q}");
        }
    }
}
