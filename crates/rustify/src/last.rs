//! What was being heard, written down as it changes: the system closes a phone's app without a
//! word, and whoever presses play again wants that song, at that moment, and what came after it.
use super::*;
use rustify_player::PlayerState;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Last {
    account: String,
    pub uri: String,
    label: String,
    pub song: Track,
    /// The ones that came after, for when there's no list to ask for them.
    next: Vec<Track>,
    /// Its place in what was being heard.
    index: usize,
    pub at: u64,
}
/// The song and whether it sounded when it was written, and when that was.
#[derive(Default)]
pub struct Written(Option<(String, bool, Instant)>);

static TURN: std::sync::Mutex<Option<Last>> = std::sync::Mutex::new(None);
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn path() -> PathBuf {
    user_data::data_dir().join("last.json")
}
/// Nothing to ask anybody for: a song by itself, a mix or what the DJ put.
fn loose(uri: &str) -> bool {
    youtube::is_track(uri) || Route::link(uri).is_none() && !local_files::is_local_uri(uri)
}

impl Last {
    pub fn of(a: &PlayerState, account: &str) -> Option<Self> {
        let song = a.now_playing.clone().filter(|t| t.narration.is_none() && !t.uri.is_empty())?;
        let own = a.context_uri == rustify_core::dj::URI || a.context_uri.starts_with(heard::URI) || youtube::is_track(&a.context_uri) || a.context_uri.is_empty();
        Some(Self {
            account: account.into(),
            uri: if own { song.uri.clone() } else { a.context_uri.clone() },
            label: a.context_label.clone(),
            next: a.upcoming.iter().map(|u| &u.track).filter(|t| t.narration.is_none()).take(30).cloned().collect(),
            index: a.context_index,
            at: if a.position_ms >= a.duration_ms { 0 } else { a.position_ms },
            song,
        })
    }
    pub fn read(account: &str) -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let l: Self = serde_json::from_slice(&std::fs::read(path()).ok()?).ok()?;
        (!l.song.uri.is_empty() && session::restore_for_account(&l.account, account)).then_some(l)
    }
    pub fn loose(&self) -> bool {
        loose(&self.uri)
    }
    /// The song and what came after it, with nobody asked.
    pub fn alone(self, volume: f32) -> PlayerCommand {
        let position_ms = self.at.min(self.song.duration_ms);
        let tracks = std::iter::once(self.song).chain(self.next).collect();
        PlayerCommand::Restore { label: self.label, uri: self.uri, tracks, index: 0, position_ms, volume }
    }
    /// The song in its list. One that magic or the radio had brought isn't there: it goes back
    /// to where it was.
    pub fn within(&self, tracks: &mut Vec<Track>) -> usize {
        if let Some(i) = tracks.iter().position(|t| t.uri == self.song.uri) {
            return i;
        }
        let i = self.index.min(tracks.len());
        tracks.insert(i, self.song.clone());
        i
    }
}
impl Desk {
    /// Doesn't wait for the list it was in: with what was written there's enough to go on.
    pub fn back_now(&mut self) {
        if let Some(l) = self.v.last.take() {
            self.v.restore = None;
            self.player.send(l.alone(self.prefs.volume));
        }
    }
    /// Writes it down when the song changes or stops, and now and then how far it got.
    pub fn note_last(&mut self, now: bool) {
        if cfg!(test) {
            return;
        }
        let a = self.player.snapshot();
        let Some(uri) = a.now_playing.as_ref().map(|t| &t.uri) else { return };
        let on = a.is_on();
        if !now && self.v.wrote.0.as_ref().is_some_and(|w| w.0 == *uri && w.1 == on && (!on || w.2.elapsed() < Duration::from_secs(45))) {
            return;
        }
        let Some(last) = Last::of(&a, &self.jobs.user) else { return };
        self.v.wrote.0 = Some((uri.clone(), on, Instant::now()));
        *TURN.lock().unwrap_or_else(|e| e.into_inner()) = Some(last);
        std::thread::spawn(|| {
            let _one = WRITING.lock();
            // The newest: another thread may have written it already.
            let last = TURN.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(bytes) = last.and_then(|l| serde_json::to_vec(&l).ok()) {
                let _ = user_data::write_whole(&path(), &bytes);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(n: usize) -> Track {
        Track { uri: format!("spotify:track:{n:022}"), title: format!("{n}"), duration_ms: 200_000, playable: true, ..Default::default() }
    }
    #[test]
    fn the_last_song_comes_back_with_what_followed() {
        let list: Vec<_> = (0..5).map(song).collect();
        let next: Vec<_> = (6..9).map(|n| rustify_player::UpcomingItem { source: rustify_player::UpcomingSource::Context(n), track: song(n) }).collect();
        let mut a = PlayerState { now_playing: Some(song(3)), context_uri: "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into(), context_index: 2, position_ms: 61_000, duration_ms: 200_000, upcoming: Arc::new(next), ..Default::default() };
        let l = Last::of(&a, "x").unwrap();
        let l: Last = serde_json::from_slice(&serde_json::to_vec(&l).unwrap()).unwrap();
        assert!(!l.loose() && l.at == 61_000);
        let mut ts = list.clone();
        assert_eq!((l.within(&mut ts), ts.len()), (3, 5));
        // Brought by magic: the list isn't lost.
        a.now_playing = Some(song(77));
        let l = Last::of(&a, "x").unwrap();
        let mut ts = list.clone();
        assert_eq!((l.within(&mut ts), ts.len(), ts[2].title.as_str()), (2, 6, "77"));
        // Of the DJ, a mix or a radio: the song and the ones after it.
        for uri in [rustify_core::dj::URI, "rustify:mix", "spotify:track:0000000000000000000001", ""] {
            a.context_uri = uri.into();
            let l = Last::of(&a, "x").unwrap();
            assert!(l.loose(), "{uri}");
            let PlayerCommand::Restore { tracks, index, position_ms, .. } = l.alone(1.) else { unreachable!() };
            assert_eq!((tracks.len(), tracks[index].title.as_str(), position_ms), (4, "77", 61_000));
        }
    }
}
