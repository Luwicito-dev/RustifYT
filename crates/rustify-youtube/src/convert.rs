//! YouTube Music's songs, cards and pages as RustifYT's own, told apart by their URIs:
//! `youtube:track:…`, `youtube:album:…`, `youtube:artist:…` and `youtube:playlist:…`.

use rustify_core::catalog::{self, AlbumRef, ArtistRef, EntityKind, ImageSet, ImageSource};

use crate::backend::Collection;
use crate::model::{Card, Link, Target, Thumb, Track};

pub const TRACK: &str = "youtube:track:";
pub const ALBUM: &str = "youtube:album:";
pub const ARTIST: &str = "youtube:artist:";
pub const PLAYLIST: &str = "youtube:playlist:";
/// Liked Music, the account's likes.
pub const LIKED: &str = "youtube:playlist:LM";

/// The video a track URI is for.
pub fn track_id(uri: &str) -> Option<&str> {
    uri.strip_prefix(TRACK).filter(|id| !id.is_empty())
}

pub fn is_youtube(uri: &str) -> bool {
    uri.starts_with("youtube:")
}

pub fn images(thumbs: &[Thumb]) -> ImageSet {
    let Some(best) = thumbs.iter().max_by_key(|t| t.width) else { return ImageSet::default() };
    let resizes = best.url.contains("googleusercontent.com") || best.url.contains("ggpht.com");
    let source = |url: String, w: u32, h: u32| ImageSource { url, width: Some(w), height: Some(h) };
    let sources = if resizes {
        [64, 300, 640].map(|px| source(crate::model::sized(&best.url, px), px, px)).to_vec()
    } else {
        thumbs.iter().map(|t| source(t.url.clone(), t.width, t.height)).collect()
    };
    ImageSet { sources }
}

fn artist(l: &Link) -> ArtistRef {
    ArtistRef { uri: l.id.as_ref().map(|id| format!("{ARTIST}{id}")).unwrap_or_default(), name: l.name.clone() }
}

pub fn track(t: &Track) -> catalog::Track {
    catalog::Track {
        uri: format!("{TRACK}{}", t.id),
        title: t.title.clone(),
        artists: t.artists.iter().map(artist).collect(),
        artist_names: t.artist_line(),
        album: t.album.as_ref().map(|a| AlbumRef { uri: a.id.as_ref().map(|id| format!("{ALBUM}{id}")).unwrap_or_default(), name: a.name.clone() }),
        duration_ms: t.duration.unwrap_or(0) as u64 * 1000,
        art: images(&t.thumbs),
        playable: true,
        explicit: t.explicit,
        track_number: t.track_nr.unwrap_or(0) as u32,
        disc_number: 1,
        playcount: t.plays,
        ..Default::default()
    }
}

pub fn tracks(list: &[Track]) -> Vec<catalog::Track> {
    list.iter().filter(|t| !t.id.is_empty()).map(track).collect()
}

/// What a card says under its name, without the English word for what it is.
fn under(line: &str) -> String {
    const KINDS: [&str; 10] = ["song", "video", "album", "single", "ep", "playlist", "mix", "artist", "podcast", "episode"];
    let mut parts: Vec<&str> = line.split('•').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.len() > 1 && KINDS.iter().any(|k| parts[0].eq_ignore_ascii_case(k)) {
        parts.remove(0);
    }
    parts.join(" · ")
}

pub fn card(c: &Card) -> catalog::Card {
    let (uri, kind, song) = match &c.target {
        Target::Song(t) => (format!("{TRACK}{}", t.id), EntityKind::Track, Some(track(t))),
        Target::Album(id) => (format!("{ALBUM}{id}"), EntityKind::Album, None),
        Target::Playlist(id) => (format!("{PLAYLIST}{id}"), EntityKind::Playlist, None),
        Target::Artist(id) => (format!("{ARTIST}{id}"), EntityKind::Artist, None),
    };
    catalog::Card { uri, kind, title: c.title.clone(), subtitle: under(&c.subtitle), art: images(&c.thumbs), color: None, round: c.round, track: song }
}

pub fn cards(list: &[Card]) -> Vec<catalog::Card> {
    list.iter().map(card).collect()
}

fn total(tracks: &[catalog::Track]) -> u64 {
    tracks.iter().map(|t| t.duration_ms).sum()
}

pub fn playlist(c: &Collection) -> catalog::PlaylistPage {
    // A row is named by its entry and its song: removing it takes both.
    let (tracks, uids): (Vec<_>, Vec<_>) = c
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.id.is_empty())
        .map(|(i, t)| {
            let entry = c.set_ids.get(i).and_then(Option::as_deref);
            (track(t), entry.map(|e| format!("{e}:{}", t.id)).unwrap_or_default())
        })
        .unzip();
    catalog::PlaylistPage {
        uri: format!("{PLAYLIST}{}", c.id),
        title: c.title.clone(),
        description: c.description.clone().unwrap_or_default(),
        // How the app tells the listener's own playlists, which can be edited.
        owner: if c.owned { "You".into() } else { c.artists.first().map_or_else(|| "YouTube Music".into(), |a| a.name.clone()) },
        art: images(&c.thumbs),
        total_tracks: c.count.unwrap_or(tracks.len() as u64).max(tracks.len() as u64),
        total_ms: total(&tracks),
        tracks,
        uids,
        ..Default::default()
    }
}

pub fn album(c: &Collection) -> catalog::AlbumPage {
    let uri = format!("{ALBUM}{}", c.id);
    let art = images(&c.thumbs);
    let artists: Vec<_> = c.artists.iter().map(artist).collect();
    let mut tracks = tracks(&c.tracks);
    for (i, t) in tracks.iter_mut().enumerate() {
        t.album = Some(AlbumRef { uri: uri.clone(), name: c.title.clone() });
        if t.art.sources.is_empty() {
            t.art = art.clone();
        }
        if t.artist_names.is_empty() {
            t.artists = artists.clone();
            t.artist_names = artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
        }
        if t.track_number == 0 {
            t.track_number = i as u32 + 1;
        }
    }
    // "Album • Pink Floyd • 1973"
    let parts: Vec<&str> = c.subtitle.split('•').map(str::trim).collect();
    catalog::AlbumPage {
        uri,
        title: c.title.clone(),
        artist_names: artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
        artists,
        art,
        total_ms: total(&tracks),
        tracks,
        year: parts.iter().find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit())).unwrap_or(&"").to_string(),
        album_type: parts.first().unwrap_or(&"").to_string(),
        ..Default::default()
    }
}

pub fn artist_page(a: &crate::backend::ArtistPage) -> catalog::ArtistPage {
    let (singles, albums): (Vec<_>, Vec<_>) = a.releases.iter().partition(|s| {
        let title = s.title.to_lowercase();
        title.contains("single") || title.contains("sencillo")
    });
    let all = |shelves: Vec<&crate::backend::ArtistReleaseShelf>| shelves.iter().flat_map(|s| cards(&s.cards)).collect::<Vec<_>>();
    let (albums, singles) = (all(albums), all(singles));
    catalog::ArtistPage {
        uri: format!("{ARTIST}{}", a.id),
        name: a.name.clone(),
        bio: a.description.clone().unwrap_or_default(),
        monthly_listeners: a.monthly_audience.unwrap_or(0),
        followers: a.subscribers.unwrap_or(0),
        art: images(&a.banner),
        header_art: ImageSet { sources: a.banner.iter().map(|t| ImageSource { url: t.url.clone(), width: Some(t.width), height: Some(t.height) }).collect() },
        top_tracks: tracks(&a.top),
        release_count: (albums.len() + singles.len()) as u64,
        albums,
        singles,
        ..Default::default()
    }
}
