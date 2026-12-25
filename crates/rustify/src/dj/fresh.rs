//! What a new set may have in it. Neither Spotify's DJ nor a search knows what has just been
//! heard here: asked for more of an artist, they begin again with the same songs.
use super::*;

/// What a song is called whatever its version, its service or its album.
pub(super) type Name = (String, String);
/// What's been heard for this long is still too near to come back.
const NEAR: u64 = 3 * 3600;
/// How many of the ones that were in a set are remembered.
const KEPT: usize = 500;
/// What's in the queue of a set that was left halfway: put, but never heard.
const UNHEARD: usize = usize::MAX;

/// A song without what tells its versions apart: "Slowed", "Remastered 2020".
pub(super) fn name(t: &Track) -> Name {
    let title = t.title.split(['(', '[']).next().unwrap_or_default().split(" - ").next().unwrap_or_default();
    (wish::plain(title), youtube::artists(t).into_iter().next().unwrap_or_default())
}
/// How long ago each song was here: 0 is the one that sounds, and more is longer ago.
#[derive(Default)]
pub(super) struct Before(HashMap<Name, usize>);
impl Before {
    fn age(&self, t: &Track) -> Option<usize> {
        self.0.get(&name(t)).copied()
    }
    pub fn had(&self, t: &Track) -> bool {
        self.age(t).is_some()
    }
    /// Only the song that sounds and those really heard.
    pub fn heard(mut self) -> Self {
        self.0.retain(|_, age| *age != UNHEARD);
        self
    }
    /// Only the one that sounds.
    pub fn now(mut self) -> Self {
        self.0.retain(|_, age| *age == 0);
        self
    }
}
/// Whether what the voice says is about this song and not about `next`.
fn names(voice: &Track, gone: &Track, next: Option<&Track>) -> bool {
    let Some(clip) = &voice.narration else { return false };
    let said = format!(" {} ", wish::plain(&clip.text));
    let (title, _) = name(gone);
    let who = |t: &Track| wish::plain(live::artist(t));
    said.contains(&title) && !title.is_empty() || said.contains(&who(gone)) && next.is_none_or(|n| who(n) != who(gone))
}
/// The songs of `page` that weren't here before, each with what the voice says about it. If
/// fewer than `least` are left, the ones heard longest ago go last. `asked` is a song asked for
/// by its name, which stays always.
pub(super) fn only_new(page: Vec<Track>, before: &Before, asked: Option<&str>, least: usize) -> Vec<Track> {
    let mut seen = HashSet::new();
    let song = |t: &Track| t.narration.is_none();
    let keep: Vec<bool> = page.iter().map(|t| !song(t) || seen.insert(name(t)) && (asked == Some(t.uri.as_str()) || !before.had(t))).collect();
    let mut back: Vec<(usize, &Track)> = page.iter().zip(&keep).filter(|(_, k)| !**k).filter_map(|(t, _)| Some((before.age(t)?, t))).filter(|(age, _)| *age > 0).collect();
    back.sort_by_key(|(age, _)| std::cmp::Reverse(*age));
    let left = page.iter().zip(&keep).filter(|(t, k)| song(t) && **k).count();
    let mut again: Vec<Track> = Vec::new();
    for (_, t) in back {
        if left + again.len() < least && !again.iter().any(|a| name(a) == name(t)) {
            again.push(t.clone());
        }
    }
    if left + again.len() == 0 {
        return page;
    }
    let first = page.iter().zip(&keep).position(|(t, k)| song(t) && *k).unwrap_or(page.len());
    let mut out = Vec::with_capacity(page.len());
    for (i, t) in page.iter().enumerate() {
        if song(t) {
            if keep[i] {
                out.push(t.clone());
            }
            continue;
        }
        // The song it goes before, and the one it comes after.
        let after = page[i..].iter().position(song).map(|n| i + n);
        let was = page[..i].iter().rposition(song);
        let gone = |n: Option<usize>| n.filter(|n| !keep[*n]).map(|n| &page[n]);
        // How the set begins is said anyway, if it isn't about a song that's no longer there.
        let stays = if i < first { page[i..first].iter().filter(|t| song(t)).all(|g| !names(t, g, page.get(first))) } else { gone(after).is_none() && gone(was).is_none_or(|g| !names(t, g, after.map(|n| &page[n]))) };
        if stays {
            out.push(t.clone());
        }
    }
    out.extend(again);
    out
}

impl Desk {
    /// The song that sounds counts as heard from the moment it begins.
    pub(super) fn dj_passed(&mut self) {
        let Some(t) = self.audio.now_playing.as_ref().filter(|t| t.narration.is_none()) else { return };
        if self.dj.passed_uri != t.uri {
            let one = name(t);
            self.dj.passed_uri.clone_from(&t.uri);
            self.dj.passed.retain(|n| *n != one);
            self.dj.passed.insert(0, one);
            self.dj.passed.truncate(KEPT);
        }
    }
    /// What was here before a set that's going to begin or to go on.
    pub(super) fn before(&mut self) -> Before {
        let mut all: HashMap<Name, usize> = self.dj.put.iter().map(|n| (n.clone(), UNHEARD)).collect();
        for (i, n) in self.v.heard.within(NEAR).iter().map(name).enumerate().collect::<Vec<_>>().into_iter().rev() {
            all.insert(n, i + 1);
        }
        for (i, n) in self.dj.passed.iter().enumerate().rev() {
            all.insert(n.clone(), i + 1);
        }
        all.extend(self.audio.now_playing.iter().filter(|t| t.narration.is_none()).map(|t| (name(t), 0)));
        Before(all)
    }
    /// Remembers what a set has.
    pub(super) fn dj_puts(&mut self, songs: &[Track]) {
        if self.dj.put.len() > KEPT {
            self.dj.put.clear();
        }
        self.dj.put.extend(songs.iter().filter(|t| t.narration.is_none()).map(name));
    }
    /// Takes out of Spotify's page what was here before.
    pub(super) fn fresh_page(&mut self, page: Vec<Track>, append: bool) -> Vec<Track> {
        let before = self.before();
        let asked = self.dj.last.as_deref().filter(|_| !append).and_then(|said| wish::exact(std::slice::from_ref(&page), said)).map(|t| t.uri.clone());
        let page = only_new(page, &before, asked.as_deref(), if append { 4 } else { 8 });
        self.dj_puts(&page);
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustify_core::dj::Clip;
    fn song(title: &str, who: &str) -> Track {
        Track { uri: format!("spotify:track:{title}"), title: title.into(), artist_names: who.into(), playable: true, ..Default::default() }
    }
    fn says(text: &str) -> Track {
        Track { uri: text.into(), narration: Some(Clip::from_mp3(Vec::new(), text.into())), ..Default::default() }
    }
    fn before(all: &[(&Track, usize)]) -> Before {
        Before(all.iter().map(|(t, age)| (name(t), *age)).collect())
    }
    fn titles(l: &[Track]) -> Vec<&str> {
        l.iter().map(|t| if t.narration.is_some() { t.uri.as_str() } else { t.title.as_str() }).collect()
    }
    #[test]
    fn what_sounds_doesnt_begin_the_next_set() {
        let now = song("Viva La Vida", "Coldplay");
        let page = vec![says("Ya voy"), says("Escucha más de Coldplay"), song("Viva La Vida - Live", "Coldplay"), song("Clocks", "Coldplay"), song("Yellow", "Coldplay")];
        let set = only_new(page, &before(&[(&now, 0)]), None, 8);
        assert_eq!(titles(&set), ["Ya voy", "Escucha más de Coldplay", "Clocks", "Yellow"]);
    }
    #[test]
    fn the_voice_goes_with_its_song() {
        let old = song("Riptide", "Vance Joy");
        let page = vec![says("Empecemos con Vance Joy"), song("Riptide", "Vance Joy"), song("Clocks", "Coldplay"), says("Y ahora, otra"), song("Riptide (Remastered)", "Vance Joy"), says("Sigue Keane"), song("Bend", "Keane")];
        let set = only_new(page, &before(&[(&old, 3)]), None, 1);
        assert_eq!(titles(&set), ["Clocks", "Sigue Keane", "Bend"]);
    }
    #[test]
    fn when_everything_was_heard_the_oldest_comes_back_last() {
        let all = [song("A", "X"), song("B", "X"), song("C", "X"), song("D", "X"), song("N", "X")];
        let had = before(&[(&all[0], 0), (&all[1], 1), (&all[2], 9), (&all[3], UNHEARD)]);
        assert_eq!(titles(&only_new(all.to_vec(), &had, None, 3)), ["N", "D", "C"]);
        // Nothing else there is: better that than silence.
        assert_eq!(titles(&only_new(vec![all[0].clone()], &had, None, 3)), ["A"]);
    }
    #[test]
    fn a_song_asked_for_by_name_is_played_again() {
        let all = vec![song("Clocks", "Coldplay"), song("Yellow", "Coldplay")];
        let uri = all[0].uri.clone();
        let had = before(&[(&all[0], 0)]);
        assert_eq!(titles(&only_new(all, &had, Some(&uri), 8)), ["Clocks", "Yellow"]);
    }
    /// Three requests in a row, as someone who changes their mind makes them.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "opens the whole app, whose language would be everyone's"]
    async fn no_request_brings_back_the_last_set() {
        let mut desk = Desk::new(AuthSession::guest());
        let page = || (0..20).map(|i| song(&format!("canción {i}"), "Coldplay")).collect::<Vec<_>>();
        let first = desk.fresh_page(page(), false);
        assert_eq!(first.len(), 20);
        std::sync::Arc::make_mut(&mut desk.audio).now_playing = Some(first[0].clone());
        desk.dj_passed();
        let second = desk.fresh_page(page().into_iter().chain((0..8).map(|i| song(&format!("otra {i}"), "Coldplay"))).collect(), false);
        assert!(second.len() == 8 && second.iter().all(|t| t.title.starts_with("otra")));
        // Even if there's nothing else, not the one that sounds.
        let third = desk.fresh_page(page(), false);
        assert!(third.len() == 8 && third.iter().all(|t| t.title != "canción 0"));
    }
}
