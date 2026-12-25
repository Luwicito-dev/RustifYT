//! Spotify's DJ with YouTube Music in it. Spotify chooses its songs as always; from them, and
//! from what it was asked, YouTube Music recommends its own, which go in between.
use super::*;

/// How long YouTube's songs may take.
pub(super) const LATER: Duration = Duration::from_secs(9);
/// The most YouTube puts in a set.
const MOST: usize = 15;
/// And of artists only one song leads to.
const GUESSES: usize = 2;

/// Where a list of YouTube's comes from: the song Spotify chose, or the words that were said.
#[derive(Clone)]
pub(super) enum From {
    Song(String),
    Words(String),
}
type Lists = Vec<(From, Vec<Track>)>;
/// What YouTube recommends with a page, and what only it has.
#[derive(Default)]
pub(super) struct Others {
    pub lists: Lists,
    pub only: Vec<only::Rare>,
}

/// The words to look for on YouTube by themselves. "Something new" isn't a kind of music.
pub(super) fn words(prompt: Option<&str>) -> Option<String> {
    let (said, _) = wish::amount(prompt?);
    let Asked::Words(w) = Asked::from(Some(&said), &Asked::Anything, None) else { return None };
    let p = wish::parts(&w);
    // What goes with an artist, or leaves something out, Spotify's songs say better.
    (!p.alike && p.without.is_empty() && !p.want.is_empty()).then_some(p.want)
}
/// The songs of the page it's worth starting from, all along it.
fn seeds(page: &[Track]) -> Vec<Track> {
    let songs: Vec<&Track> = page.iter().filter(|t| t.narration.is_none()).collect();
    let step = songs.len().div_ceil(6).max(1);
    songs.into_iter().step_by(step).cloned().collect()
}
/// What YouTube recommends with the songs of `page`. `said` is what it finds for the words.
pub(super) async fn others(api: ApiClient, page: &[Track], said: Option<(String, tokio::task::JoinHandle<Vec<Vec<Track>>>)>, wait: Duration) -> Others {
    let end = tokio::time::Instant::now() + wait;
    let rare = only::find(api.clone(), page, said.as_ref().map(|s| s.0.clone()), wait);
    let near = magic::youtube_after(api, seeds(page), wait);
    let words = async {
        let (words, work) = said?;
        let lists = tokio::time::timeout_at(end, work).await.ok()?.ok()?;
        Some(lists.into_iter().map(move |l| (From::Words(words.clone()), l)).collect::<Vec<_>>())
    };
    let (near, words, only) = tokio::join!(near, words, rare);
    let mut all = words.unwrap_or_default();
    all.extend(near.into_iter().map(|(t, l)| (From::Song(t.title), l)));
    // Another version of one that's already there isn't another song.
    let had: HashSet<_> = page.iter().map(fresh::name).collect();
    all.iter_mut().for_each(|(_, l)| l.retain(|t| !had.contains(&fresh::name(t))));
    Others { lists: all, only }
}
/// How many of YouTube's go with `songs` of Spotify's. `share`: see `Extras::magic_mix`.
fn amount(songs: usize, share: usize) -> usize {
    match share {
        2 => songs.div_ceil(2),
        3 => songs * 2,
        _ => songs,
    }
    .min(MOST)
}
/// The `n` best of what was found. `ask` ranks some lists: by some words, or by what goes with
/// what's liked.
fn choose(found: &[(From, Vec<Track>)], page: &[Track], mut skip: HashSet<String>, n: usize, mut ask: impl FnMut(Option<&str>, &[Vec<Track>], &HashSet<String>, usize) -> Vec<Track>) -> Vec<Track> {
    let who = |t: &Track| youtube::artists(t).into_iter().next().unwrap_or_default();
    // Half is about what was asked for, if something was.
    let words = found.iter().find_map(|(f, _)| if let From::Words(w) = f { Some(w.as_str()) } else { None });
    let about: Vec<Vec<Track>> = found.iter().filter(|(f, _)| matches!(f, From::Words(_))).map(|(_, l)| l.clone()).collect();
    let said = if about.is_empty() { Vec::new() } else { ask(words, &about, &skip, n.div_ceil(2)) };
    skip.extend(said.iter().map(magic::key));
    let mut lists: Vec<Vec<Track>> = found.iter().map(|(_, l)| l.clone()).collect();
    // Whom Spotify chose counts too, to know what the set is about.
    lists.push(page.iter().filter(|t| t.narration.is_none()).cloned().collect());
    let mut near = ask(None, &lists, &skip, n - said.len().min(n));
    // An artist only one song led to is a guess: few of those, better a shorter set.
    let mut times: HashMap<String, usize> = HashMap::new();
    for l in &lists {
        for a in l.iter().map(who).collect::<HashSet<_>>() {
            *times.entry(a).or_default() += 1;
        }
    }
    let mut guesses = 0;
    near.retain(|t| {
        guesses += (times.get(&who(t)).is_none_or(|n| *n < 2)) as usize;
        times.get(&who(t)).is_some_and(|n| *n > 1) || guesses <= GUESSES
    });
    // One of each, so that both go all along the set.
    let (mut said, mut near) = (said.into_iter(), near.into_iter());
    let mut all = Vec::new();
    loop {
        let two = [said.next(), near.next()];
        if two.iter().all(Option::is_none) {
            return all;
        }
        all.extend(two.into_iter().flatten());
    }
}
/// Puts `new` among the songs of `page`, never between the voice and the song it's about, nor
/// next to another of the same artist if it can be helped. Gives where each one ended up.
fn weave(page: &mut Vec<Track>, mut new: Vec<Track>) {
    let who = |t: &Track| youtube::artists(t).into_iter().next().unwrap_or_default();
    let song = |t: Option<&Track>| t.is_none_or(|t| t.narration.is_none());
    let old = std::mem::take(page);
    // After a song, if what follows is another or nothing.
    let gaps = (0..old.len()).filter(|&i| old[i].narration.is_none() && song(old.get(i + 1))).count();
    let mut left = gaps;
    let mut coming = old.into_iter().peekable();
    while let Some(t) = coming.next() {
        let voice = t.narration.is_some();
        page.push(t);
        if voice || !song(coming.peek()) {
            continue;
        }
        // All along the set, no more than two together.
        let here = new.len().div_ceil(left.max(1)).min(2);
        left -= 1;
        for _ in 0..here {
            let (before, after) = (page.last().map(who), coming.peek().map(who));
            let at = new.iter().position(|n| Some(who(n)) != before && Some(who(n)) != after).unwrap_or(0);
            if at < new.len() {
                page.push(new.remove(at));
            }
        }
    }
}

impl Desk {
    /// Chooses among what YouTube recommended and puts it in Spotify's set.
    pub(super) fn both_set(&mut self, page: &mut Vec<Track>, mut found: Others, append: bool) {
        let songs = page.iter().filter(|t| t.narration.is_none()).count();
        if !append {
            self.dj.own.why.clear();
            if self.dj.own.given.len() > 400 {
                self.dj.own.given.clear();
            }
        }
        let before = self.before();
        found.lists.iter_mut().for_each(|(_, l)| l.retain(|t| !self.track_blocked(t) && !before.had(t)));
        found.only.retain(|r| !self.track_blocked(&r.song) && !before.had(&r.song));
        let mut skip = self.dj.own.given.clone();
        skip.extend(page.iter().chain(&self.audio.now_playing).map(magic::key));
        let n = amount(songs, self.extra.magic_mix);
        // One of each three is something that only YouTube has.
        let rare = only::choose(found.only, &skip, n.div_ceil(3));
        let found = found.lists;
        let chosen = choose(&found, page, skip, n - rare.len(), |words, lists, skip, n| match words {
            Some(w) => self.songs_about(lists, skip, w, n),
            None => self.choose_there(lists, skip, n),
        });
        for t in &chosen {
            let key = magic::key(t);
            let from = found.iter().find(|(_, l)| l.iter().any(|o| magic::key(o) == key)).map(|(f, _)| f);
            let line = match from {
                Some(From::Words(w)) => tf("De YouTube Music, para «{what}».", &[("what", w)]),
                Some(From::Song(s)) => tf("De YouTube Music: va bien con «{title}».", &[("title", s)]),
                None => continue,
            };
            self.dj.own.why.insert(key.clone(), line);
            self.dj.own.given.insert(key);
        }
        for r in &rare {
            let key = magic::key(&r.song);
            self.dj.own.why.insert(key.clone(), r.why());
            self.dj.own.given.insert(key);
        }
        self.dj_puts(&chosen);
        weave(page, only::mix(chosen, rare.into_iter().map(|r| r.song).collect()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustify_core::dj::Clip;
    fn song(uri: &str, who: &str) -> Track {
        Track { uri: uri.into(), title: uri.into(), artist_names: who.into(), playable: true, ..Default::default() }
    }
    fn voice() -> Track {
        Track { uri: "v".into(), narration: Some(Clip::from_mp3(Vec::new(), "Hola".into())), ..Default::default() }
    }
    fn uris(l: &[Track]) -> Vec<&str> {
        l.iter().map(|t| t.uri.as_str()).collect()
    }
    #[test]
    fn the_voice_stays_with_its_song() {
        let mut page = vec![voice(), song("a", "A"), song("b", "B"), voice(), song("c", "C")];
        weave(&mut page, vec![song("x", "X"), song("y", "Y")]);
        assert_eq!(uris(&page), ["v", "a", "x", "b", "v", "c", "y"]);
        // Nowhere to put them: Spotify's stays as it was.
        let mut page = vec![song("a", "A"), voice()];
        weave(&mut page, vec![song("x", "X")]);
        assert_eq!(uris(&page), ["a", "v"]);
        let mut page = Vec::new();
        weave(&mut page, vec![song("x", "X")]);
        assert!(page.is_empty());
    }
    #[test]
    fn what_was_asked_for_goes_in_and_guesses_stay_out() {
        let list = |from: &str, n: usize| (0..n).map(|i| song(&format!("youtube:track:{from}{i:010}"), &format!("{from}{i}"))).collect::<Vec<_>>();
        let found = vec![(From::Words("jazz".into()), list("w", 9)), (From::Song("A".into()), list("a", 9)), (From::Song("B".into()), list("b", 9))];
        let mut asked = Vec::new();
        let new = choose(&found, &[song("spotify:track:a", "a0")], HashSet::new(), 8, |words, lists, skip, n| {
            asked.push((words.map(str::to_owned), n));
            lists.iter().flatten().filter(|t| youtube::is_youtube(&t.uri) && !skip.contains(&magic::key(t))).take(n).cloned().collect()
        });
        assert_eq!(asked, [(Some("jazz".to_owned()), 4), (None, 4)]);
        assert_eq!(new.iter().filter(|t| t.artist_names.starts_with('w')).count(), 4 + GUESSES);
        assert_eq!(new.len(), 4 + GUESSES);
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "opens the whole app, whose language would be everyone's"]
    async fn the_set_has_both_and_says_why() {
        let mut desk = Desk::new(AuthSession::guest());
        let radio = |from: &str| (0..8).map(|i| song(&format!("youtube:track:{from}{i:010}"), &format!("banda {i}"))).collect::<Vec<_>>();
        let spotify = || (0..5).map(|i| song(&format!("spotify:track:{i}"), &format!("grupo {i}"))).collect::<Vec<_>>();
        let found = || Others { lists: vec![(From::Song("Uno".into()), radio("a")), (From::Song("Dos".into()), radio("b"))], ..Default::default() };
        let mut page = spotify();
        desk.both_set(&mut page, found(), false);
        let there = |p: &[Track]| p.iter().filter(|t| youtube::is_youtube(&t.uri)).map(|t| t.uri.clone()).collect::<Vec<_>>();
        let first = there(&page);
        assert!(!first.is_empty() && page.len() == 5 + first.len());
        assert!(page.iter().filter(|t| youtube::is_youtube(&t.uri)).all(|t| desk.dj.own.why[&magic::key(t)].contains("YouTube Music")));
        // It goes on with others, and Spotify's stay as they were if there are none.
        let mut more = spotify();
        desk.both_set(&mut more, found(), true);
        assert!(there(&more).iter().all(|u| !first.contains(u)));
        let mut alone = spotify();
        desk.both_set(&mut alone, Others::default(), true);
        assert_eq!(uris(&alone), uris(&spotify()));
    }
    #[test]
    fn an_artist_isnt_followed_by_the_same() {
        let mut page = vec![song("a", "A"), song("b", "B")];
        weave(&mut page, vec![song("a2", "A"), song("x", "X")]);
        assert_eq!(uris(&page), ["a", "x", "b", "a2"]);
    }
    #[test]
    fn as_many_as_asked_for() {
        assert_eq!([0, 1, 2, 3].map(|s| amount(6, s)), [6, 6, 3, 12]);
        assert_eq!(amount(40, 0), MOST);
        let mut page: Vec<Track> = (0..6).map(|i| song(&format!("s{i}"), &format!("S{i}"))).collect();
        weave(&mut page, (0..12).map(|i| song(&format!("y{i}"), &format!("Y{i}"))).collect());
        assert_eq!(page.len(), 18);
    }
    #[test]
    fn only_words_about_music_are_looked_for() {
        assert_eq!(words(Some("Late night synthwave")).as_deref().map(str::to_lowercase).as_deref(), Some("late night synthwave"));
        assert_eq!(words(Some("Play my old favorites")), None);
        assert_eq!(words(Some("Find new artists I might like")), None);
        assert_eq!(words(None), None);
    }
    /// Spotify doesn't give its DJ to this account: what it plays after a song does for its set.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses the accounts of this computer, only to read"]
    async fn live_both() {
        let session = AuthSession::from_default().await.ok().expect("session");
        let api = ApiClient::from_session(&session);
        let j = own::reader(api.clone());
        for q in ["jazz para estudiar", "synthwave", "reggaeton viejo", "j-pop"] {
            let found = rustify_core::catalog::load_search_page(&Pathfinder::new(api.clone()), q, rustify_core::catalog::SearchGroup::Tracks, 0).await.ok().expect("search");
            let page: Vec<Track> = magic::spotify_after(&api, &found.tracks[0]).await.into_iter().take(12).collect();
            for (said, wait) in [(true, LATER), (false, LATER)] {
                let start = Instant::now();
                let said = said.then(|| (q.to_owned(), { let j = j.clone(); tokio::spawn(async move { own::there(&j, q).await }) }));
                let Others { lists, only } = others(api.clone(), &page, said, wait).await;
                let took = start.elapsed();
                let skip = page.iter().map(magic::key).collect();
                let n = amount(page.len(), 0);
                let rare = only::choose(only, &skip, n.div_ceil(3));
                let new = choose(&lists, &page, skip, n - rare.len(), |words, lists, skip, n| match words {
                    Some(w) => magic::about(&Default::default(), lists, skip, w, None, n, 1_000_000),
                    None => magic::pick(&Default::default(), lists, skip, &Default::default(), n, 1_000_000),
                });
                for r in &rare {
                    println!("  * {:?} {} — {} ({:?}) {}", r.kind, r.song.title, r.song.artist_names, r.song.playcount, r.why());
                }
                let new = only::mix(new, rare.into_iter().map(|r| r.song).collect());
                let mut set = page.clone();
                weave(&mut set, new.clone());
                println!("\n{q}: {} lists in {took:.1?}, {} of Spotify + {} of YouTube", lists.len(), page.len(), new.len());
                for t in &set {
                    println!("  {} {} — {}", if youtube::is_youtube(&t.uri) { "YT" } else { "  " }, t.title, t.artist_names);
                }
                assert!(new.iter().all(|t| youtube::is_youtube(&t.uri)));
            }
        }
    }
}
