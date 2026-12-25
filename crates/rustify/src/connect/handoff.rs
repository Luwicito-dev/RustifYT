//! What sounds goes whole from one RustifYT to another of the same account: the songs of both
//! services, in their order, from the same moment. Spotify's own transfer only knows its songs.
use super::*;
use std::io::{Read, Write};

/// What a device of ours says that it is.
pub const MODEL: &str = "RustifYT";
/// Under what name something of ours goes in a command. The rest of the servers and devices pass it by.
const FIELD: &str = "rustifyt";
/// Puts something of ours in a command.
pub fn carry(mut cmd: Value, what: &str, text: &str) -> Value {
    // The server only lets through what goes with a list or with a song.
    let place = if cmd.get("track").is_some() { "track" } else { "context" };
    cmd[place]["metadata"][format!("{FIELD}.{what}")] = text.into();
    cmd
}
/// What another RustifYT put in a command.
pub fn carried<'a>(cmd: &'a Value, what: &str) -> Option<&'a str> {
    let name = format!("{FIELD}.{what}");
    cmd["context"]["metadata"][&name].as_str().or_else(|| cmd["track"]["metadata"][&name].as_str()).filter(|s| !s.is_empty())
}

/// The most songs that go: those that come next are asked for again there.
const MOST: usize = 100;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Handoff {
    pub label: String,
    pub uri: String,
    pub tracks: Vec<Track>,
    pub at: u64,
    pub paused: bool,
    pub repeat: u8,
    /// When it was `at`, for what goes by on the way.
    pub when: u64,
}

impl Handoff {
    pub fn of(s: &PlayerState, paused: bool) -> Option<Self> {
        let now = s.now_playing.as_ref().filter(|t| t.narration.is_none())?;
        fn slim(t: &Track) -> Track {
            let mut t = t.clone();
            // One cover is enough, and it's found again in another size if it's needed.
            if let Some(url) = t.art.pick(640) {
                t.art.sources.retain(|s| s.url == url);
            }
            t.added_at.clear();
            t
        }
        let next = s.upcoming.iter().map(|u| &u.track);
        // The files of a computer aren't in a phone.
        let tracks: Vec<Track> = std::iter::once(now)
            .chain(next)
            .filter(|t| t.narration.is_none() && !rustify_core::local_files::is_local_uri(&t.uri))
            .take(MOST)
            .map(slim)
            .collect();
        if tracks.first()?.uri != now.uri {
            return None;
        }
        let dj = s.context_uri == rustify_core::dj::URI;
        Some(Self {
            label: s.context_label.clone(),
            uri: if dj { now.uri.clone() } else { s.context_uri.clone() },
            tracks,
            at: s.position_ms,
            paused,
            repeat: s.repeat as u8,
            when: timestamp(),
        })
    }
    /// A list picked here to sound in another device, from the chosen song on. Shuffled, that
    /// one goes first and the rest after it in any order: there they're played as they come.
    pub fn list(label: &str, uri: &str, ts: &[Track], start: usize, shuffle: bool) -> Option<Self> {
        let picked = ts.get(start)?;
        let mut rest: Vec<&Track> = ts[start + 1..].iter().collect();
        if shuffle {
            rest.extend(&ts[..start]);
            let mut seed = timestamp() | 1;
            for i in (1..rest.len()).rev() {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                rest.swap(i, (seed % (i as u64 + 1)) as usize);
            }
        }
        let state = PlayerState {
            now_playing: Some(picked.clone()),
            upcoming: std::sync::Arc::new(rest.into_iter().take(MOST).enumerate().map(|(i, t)| rustify_player::UpcomingItem { source: rustify_player::UpcomingSource::Context(i), track: t.clone() }).collect()),
            context_uri: uri.into(),
            context_label: label.into(),
            ..Default::default()
        };
        Self::of(&state, false)
    }
    pub fn pack(&self) -> Option<String> {
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&serde_json::to_vec(self).ok()?).ok()?;
        Some(STANDARD.encode(z.finish().ok()?))
    }
    pub fn unpack(text: &str) -> Option<Self> {
        let bytes = STANDARD.decode(text).ok()?;
        let mut out = Vec::new();
        // No honest one is this large.
        flate2::read::GzDecoder::new(&bytes[..]).take(8 << 20).read_to_end(&mut out).ok()?;
        serde_json::from_slice::<Self>(&out).ok().filter(|h| !h.tracks.is_empty())
    }
    /// The command that carries it. What only Spotify's fields say is enough to go on where
    /// the rest is lost.
    pub fn command(&self) -> Option<Value> {
        let first = self.tracks.first()?;
        let own = super::state::shared(first);
        let uri = if self.uri.starts_with("spotify:") { &self.uri } else { &own };
        Some(carry(json!({
            "endpoint": "play",
            "context": {"uri": uri, "url": format!("context://{uri}")},
            "options": {"initially_paused": self.paused, "seek_to": self.at, "skip_to": {"track_uri": own}},
        }), "data", &self.pack()?))
    }
    pub fn start(self, player: &Player) {
        let gone = if self.paused { 0 } else { timestamp().saturating_sub(self.when).min(4_000) };
        let long = self.tracks[0].duration_ms;
        player.set_repeat(match self.repeat {
            x if x == RepeatMode::Track as u8 => RepeatMode::Track,
            x if x == RepeatMode::Context as u8 => RepeatMode::Context,
            _ => RepeatMode::Off,
        });
        // It comes in the order it had there.
        player.set_shuffle(false);
        player.send(PlayerCommand::Transfer {
            label: self.label,
            uri: self.uri,
            tracks: self.tracks,
            index: 0,
            position_ms: if long > 0 { (self.at + gone).min(long.saturating_sub(500)) } else { self.at },
            paused: self.paused,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustify_player::{UpcomingItem, UpcomingSource};
    fn song(uri: &str) -> Track {
        Track { uri: uri.into(), title: uri.into(), duration_ms: 200_000, playable: true, ..Default::default() }
    }
    #[test]
    fn songs_of_both_services_arrive_in_their_order() {
        let next = ["spotify:track:b", "youtube:track:c", "spotify:local:x", "spotify:track:d"];
        let state = PlayerState {
            now_playing: Some(song("youtube:track:a")),
            upcoming: Arc::new(next.iter().enumerate().map(|(i, u)| UpcomingItem { source: UpcomingSource::Context(i), track: song(u) }).collect()),
            context_uri: "rustify:mixed:1".into(),
            context_label: "Viaje".into(),
            position_ms: 61_000,
            ..Default::default()
        };
        let h = Handoff::of(&state, false).unwrap();
        let cmd = h.command().unwrap();
        let back = Handoff::unpack(carried(&cmd, "data").unwrap()).unwrap();
        assert_eq!((back.label.as_str(), back.at, back.paused), ("Viaje", 61_000, false));
        let uris: Vec<_> = back.tracks.iter().map(|t| t.uri.as_str()).collect();
        assert!(uris.starts_with(&["youtube:track:a", "spotify:track:b", "youtube:track:c"]) && uris.ends_with(&["spotify:track:d"]));
        assert!(Handoff::unpack("no").is_none() && Handoff::of(&PlayerState::default(), false).is_none());
    }
    #[test]
    fn a_list_picked_from_far_goes_from_the_chosen_song() {
        let ts: Vec<Track> = ["spotify:track:a", "youtube:track:b", "spotify:track:c", "youtube:track:d"].iter().map(|u| song(u)).collect();
        let uris = |h: Handoff| h.tracks.iter().map(|t| t.uri.clone()).collect::<Vec<_>>();
        assert_eq!(uris(Handoff::list("x", "rustify:mixed:1", &ts, 1, false).unwrap()), ["youtube:track:b", "spotify:track:c", "youtube:track:d"]);
        let mut all = uris(Handoff::list("x", "rustify:mixed:1", &ts, 1, true).unwrap());
        assert_eq!(all[0], "youtube:track:b");
        all.sort();
        assert_eq!(all.len(), 4);
        assert!(Handoff::list("x", "y", &ts, 9, false).is_none());
    }
    #[test]
    fn a_long_queue_goes_in_a_small_parcel() {
        let state = PlayerState {
            now_playing: Some(song("spotify:track:now")),
            upcoming: Arc::new((0..900).map(|i| UpcomingItem { source: UpcomingSource::Context(i), track: song(&format!("spotify:track:{i:022}")) }).collect()),
            ..Default::default()
        };
        let h = Handoff::of(&state, true).unwrap();
        assert_eq!(h.tracks.len(), MOST);
        assert!(h.pack().unwrap().len() < 60_000);
    }
}
