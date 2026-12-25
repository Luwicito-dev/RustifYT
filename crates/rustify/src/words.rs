//! Lyrics for any song, whichever service it plays from, and their translation.
//!
//! They come from Spotify, YouTube Music, LRCLIB, a public library of synced lyrics, and
//! NetEase, which has most Asian songs and times many word by word; the best timed ones win.
//! Only a song's title and artist are sent. The translation is made on this computer with
//! Firefox's language models, downloaded once.
use super::*;
use rustify_core::same::{self, Song};
use rustify_player::twin;
use rustify_youtube::{convert, engine, ytm};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};


const LRCLIB: &str = "https://lrclib.net/api";
const NETEASE: &str = "https://music.163.com/api";
const KUGOU: &str = "https://lyrics.kugou.com";
const OVH: &str = "https://api.lyrics.ovh/v1";
const PATIENCE: Duration = Duration::from_secs(9);
/// Found ones are looked for again after this, in case there are better ones by then.
const KEEP: u64 = 45 * 86400;

fn dir() -> PathBuf {
    user_data::data_dir().join("cache").join("lyrics")
}
fn file(uri: &str, ext: &str) -> PathBuf {
    let name: String = uri.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    dir().join(format!("{name}.{ext}"))
}
fn read<T: serde::de::DeserializeOwned>(path: &Path, keep: u64) -> Option<T> {
    let age = fs::metadata(path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    if age.as_secs() > keep {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}
fn write(path: &Path, value: &impl serde::Serialize) {
    if let Ok(data) = serde_json::to_vec(value) {
        let _ = fs::create_dir_all(dir());
        let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
        if fs::write(&tmp, data).is_ok() && fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(tmp);
        }
    }
}
fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("RustifYT/", env!("CARGO_PKG_VERSION")))
            .timeout(PATIENCE)
            .build()
            .unwrap_or_default()
    })
}

/// A library's answer. None if it has nothing by that name; a library too busy to answer is
/// asked again, as that isn't the same as having nothing.
async fn answer(request: reqwest::RequestBuilder) -> Option<serde_json::Value> {
    static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(10);
    for wait in [0, 350, 1200, 2600] {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        let _turn = TURNS.acquire().await.ok()?;
        match request.try_clone()?.send().await {
            Ok(r) if r.status().is_success() => {
                if let Ok(v) = r.json().await {
                    return Some(v);
                }
            }
            Ok(r) if r.status().as_u16() != 429 && !r.status().is_server_error() => return None,
            _ => (),
        }
    }
    None
}

/// How well timed they are.
fn rank(l: &lyrics::Lyrics) -> u8 {
    let sung = l.lines.iter().filter(|l| !l.words.trim().is_empty()).count();
    let split = l.lines.iter().filter(|l| l.syllables.len() > 1).count();
    match l.sync_type.as_str() {
        "UNSYNCED" => u8::from(sung > 0),
        _ if split * 2 > sung && sung > 0 => 3,
        _ => 2,
    }
}

/// How long well-timed lyrics wait for ones that time each word.
const GRACE: Duration = Duration::from_millis(120);
/// How long ones without times wait for ones that have them.
const HOPE: Duration = Duration::from_millis(900);

/// The lyrics of a song: the ones kept, or the best of every source. All are asked at once
/// and the first well-timed ones are shown; better ones that come later are kept, and given
/// to `later` to take their place.
pub async fn load(api: &ApiClient, uri: &str, song: Option<Track>, later: impl Fn(lyrics::Lyrics) + Send + 'static) -> Result<lyrics::Lyrics, SpotifyError> {
    let long = song.as_ref().map_or(0, |t| t.duration_ms);
    find(api, uri, song, move |l| later(rests(l, long))).await.map(|l| rests(l, long))
}
/// Puts a line of its own where nobody sings for a while, whether or not the lyrics say so,
/// and takes away the ones too short to notice.
fn rests(mut l: lyrics::Lyrics, long: u64) -> lyrics::Lyrics {
    /// The least a silence lasts to be one: said by the lyrics, or worked out.
    const SAID: u64 = 3_500;
    const GUESSED: u64 = 6_000;
    for line in &mut l.lines {
        // "♪" is how some of them write it.
        if !line.words.chars().any(char::is_alphanumeric) {
            line.words.clear();
            line.syllables.clear();
        }
    }
    if l.sync_type == "UNSYNCED" || l.lines.iter().all(|l| l.words.is_empty()) {
        return l;
    }
    let old = std::mem::take(&mut l.lines);
    let sung: Vec<usize> = (0..old.len()).filter(|&i| !old[i].words.is_empty()).collect();
    let rest = |start_ms, end_ms| lyrics::LyricLine { start_ms, end_ms: Some(end_ms), ..Default::default() };
    if old[sung[0]].start_ms > 5_000 {
        l.lines.push(rest(0, old[sung[0]].start_ms));
    }
    for (n, &i) in sung.iter().enumerate() {
        let mut line = old[i].clone();
        let from = line.start_ms;
        let next = sung.get(n + 1).map(|&k| old[k].start_ms);
        let until = next.unwrap_or(long.max(from));
        // When a line ends: by its last word, by what the lyrics say, or by what it takes to sing it.
        let last = line.syllables.last().and_then(|s| s.end_ms);
        let told = last.or(line.end_ms.filter(|e| *e > from && *e + 60 < until));
        let empty = old.get(i + 1).filter(|l| l.words.is_empty() && l.start_ms > from).map(|l| l.start_ms);
        let (end, least) = match (empty, told) {
            (Some(e), _) => (e, SAID),
            (_, Some(e)) => (e, SAID + 1_000),
            _ => (from + (verse::spoken(&line.words) as f32 * 1.25) as u64 + 1_200, GUESSED),
        };
        let gap = until > end && until - end >= least;
        if gap || empty.is_some() {
            line.end_ms = Some(line.end_ms.filter(|e| *e > from).map_or(end, |e| e.min(end)));
        }
        l.lines.push(line);
        if gap {
            l.lines.push(rest(end, until));
        }
    }
    l
}
async fn find(api: &ApiClient, uri: &str, song: Option<Track>, later: impl Fn(lyrics::Lyrics) + Send + 'static) -> Result<lyrics::Lyrics, SpotifyError> {
    if local_files::is_local_uri(uri) {
        let uri = uri.to_owned();
        let local = tokio::task::spawn_blocking(move || {
            let path = local_files::path_for_uri(&uri)?;
            let (timed, bytes) = local_files::lyric_sidecar(&path)?;
            if bytes.windows(5).any(|window| window == b"<song") {
                return lyrics::parse_openlyrics(&bytes);
            }
            let text = std::str::from_utf8(&bytes).ok()?;
            let lines = if timed { parse_lrc(text) } else { Vec::new() };
            if lines.is_empty() { Some(plain(text, "Archivo local")) }
            else { Some(lyrics::Lyrics { sync_type: "LINE_SYNCED".into(), lines, provider: Some("local".into()), provider_display_name: Some("Archivo local".into()), ..Default::default() }) }
        }).await.ok().flatten();
        if let Some(local) = local { return Ok(local); }
    }
    let path = file(uri, "json");
    if let Some(l) = read::<lyrics::Lyrics>(&path, KEEP) {
        // Lyrics without times are worth another look before long.
        if rank(&l) > 1 || read::<lyrics::Lyrics>(&path, 3 * 86400).is_some() {
            return Ok(l);
        }
    }
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel::<Option<lyrics::Lyrics>>();
    let (api, uri) = (api.clone(), uri.to_owned());
    tokio::spawn(async move {
        let mut asked = tokio::task::JoinSet::new();
        let rest = song.clone();
        let upload = song.clone().filter(|t| convert::track_id(&t.uri).is_some()).map(|t| (api.clone(), t));
        {
            let (api, uri) = (api.clone(), uri.clone());
            asked.spawn(async move { tokio::time::timeout(PATIENCE, of(&api, &uri)).await.ok()? });
        }
        if let Some(t) = song.clone() {
            asked.spawn(async move { tokio::time::timeout(PATIENCE, library(&t)).await.ok()? });
        }
        if let Some(t) = song.clone() {
            asked.spawn(async move { tokio::time::timeout(PATIENCE, netease(&t)).await.ok()? });
        }
        // The same recording on the other service has the same words at the same times.
        if let Some(t) = song {
            asked.spawn(async move {
                let work = async {
                    let twin = twin::find(&api, &t).await?;
                    of(&api, &twin.uri).await
                };
                tokio::time::timeout(PATIENCE, work).await.ok()?
            });
        }
        let mut best: Option<lyrics::Lyrics> = None;
        while let Some(got) = asked.join_next().await {
            let Some(l) = got.ok().flatten() else { continue };
            if best.as_ref().is_none_or(|b| rank(&l) > rank(b)) {
                write(&file(&uri, "json"), &l);
                best = Some(l.clone());
                if tell.send(Some(l.clone())).is_err() {
                    later(l);
                }
            }
            if best.as_ref().is_some_and(|b| rank(b) == 3) {
                break;
            }
        }
        // Without good ones yet, those who are only asked when it's needed: timed first.
        if let Some(t) = rest.filter(|_| best.as_ref().is_none_or(|b| rank(b) < 2)) {
            for turn in 0..2 {
                if turn == 1 && best.is_some() {
                    break;
                }
                let work = async { if turn == 0 { kugou(&t).await } else { ovh(&t).await } };
                let Some(l) = tokio::time::timeout(PATIENCE, work).await.ok().flatten() else { continue };
                if best.as_ref().is_none_or(|b| rank(&l) > rank(b)) {
                    write(&file(&uri, "json"), &l);
                    best = Some(l.clone());
                    if tell.send(Some(l.clone())).is_err() {
                        later(l);
                    }
                }
            }
        }
        // A video somebody put up: its title says the song's among other things.
        if let Some((api, t)) = upload.filter(|_| best.is_none()) {
            if let Some(l) = tokio::time::timeout(PATIENCE, upload_words(&api, &t)).await.ok().flatten() {
                write(&file(&uri, "json"), &l);
                if tell.send(Some(l.clone())).is_err() {
                    later(l);
                }
            }
        }
        let _ = tell.send(None);
    });
    let mut best: Option<lyrics::Lyrics> = None;
    loop {
        let timed = best.as_ref().map_or(0, rank);
        let next = match timed {
            3 => break,
            1 | 2 => match tokio::time::timeout(if timed == 2 { GRACE } else { HOPE }, told.recv()).await {
                Ok(next) => next,
                Err(_) => break,
            },
            _ => told.recv().await,
        };
        match next.flatten() {
            Some(l) => best = Some(l),
            None => break,
        }
    }
    best.ok_or_else(|| std::io::Error::other("no lyrics").into())
}
/// The names a song may go by in the title of a video: "Show: Full Ending Lyrics [ENG] |
/// The Song" says two.
fn names_in(title: &str) -> Vec<String> {
    const NOISE: [&str; 58] = [
        "lyrics", "lyric", "letra", "letras", "sub", "subs", "español", "espanol", "english", "eng", "jp", "rom", "romaji", "kan", "kanji", "full", "ending", "opening", "ed", "op", "ost", "amv", "mv", "pv",
        "official", "video", "audio", "music", "color", "coded", "hd", "hq", "4k", "8d", "version", "ver", "cover", "with", "translation", "subtitulado", "subtitulada", "subtitulos", "traducida", "traducido",
        "sped", "up", "slowed", "reverb", "nightcore", "karaoke", "instrumental", "montage", "extended", "hour", "loop", "visualizer", "feat", "theme",
    ];
    let clean = |s: &str| {
        s.split_whitespace().filter(|w| !NOISE.contains(&same::fold(w).as_str())).collect::<Vec<_>>().join(" ").trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '!' | '?' | '！' | '？')).to_owned()
    };
    let cuts = ['|', '｜', '/', '／', '~', '～', '「', '」', '『', '』', '【', '】', '[', ']', '(', ')', '（', '）', '"', '“', '”', '•', '·', '♪', '—', ':', '：'];
    let mut out: Vec<String> = Vec::new();
    for piece in title.split(cuts).flat_map(|p| p.split(" - ")).flat_map(|p| p.split(" – ")) {
        let name = clean(piece);
        if same::fold(&name).chars().count() > 2 && !out.contains(&name) {
            out.push(name);
        }
    }
    // The song's name tends to be written last, after the show's.
    out.reverse();
    out.truncate(4);
    out
}
/// The words of the song in a video that isn't the song's own.
async fn upload_words(api: &ApiClient, t: &Track) -> Option<lyrics::Lyrics> {
    let names = names_in(&t.title);
    let read: Vec<String> = names.iter().map(|n| same::reading(n)).collect();
    let gap = |f: &Track| f.duration_ms.abs_diff(t.duration_ms);
    let mut found: Vec<Track> = twin::named(api, &names)
        .await
        .into_iter()
        .filter(|f| gap(f) < 45_000 && f.uri != t.uri)
        .filter(|f| {
            let title = same::Title::new(&f.title);
            let shown = std::iter::once(&title.shown).chain(title.alias.iter().map(|a| &a.shown));
            // A short name is many songs': only the same length tells them apart.
            let least = if gap(f) <= 3000 { 3 } else { 6 };
            shown.map(|s| same::reading(s)).any(|s| s.chars().count() >= least && read.contains(&s))
        })
        .collect();
    found.sort_by_key(gap);
    let mut best: Option<lyrics::Lyrics> = None;
    for f in found.iter().take(4) {
        let (own, a, b) = tokio::join!(of(api, &f.uri), library(f), netease(f));
        for mut l in [own, a, b].into_iter().flatten().filter(|l| !l.lines.is_empty()) {
            if gap(f) > 2500 && l.sync_type != "UNSYNCED" {
                // Another cut: the same words, at other times.
                let text: Vec<&str> = l.lines.iter().map(|l| l.words.as_str()).collect();
                l = plain(&text.join("\n"), l.provider_display_name.as_deref().unwrap_or("LRCLIB"));
            }
            if best.as_ref().is_none_or(|b| rank(&l) > rank(b)) {
                best = Some(l);
            }
        }
        if best.as_ref().is_some_and(|b| rank(b) > 1) {
            break;
        }
    }
    best
}
/// The lyrics a service has for its own song.
async fn of(api: &ApiClient, uri: &str) -> Option<lyrics::Lyrics> {
    let Some(id) = convert::track_id(uri) else {
        if !uri.starts_with("spotify:track:") {
            return None;
        }
        return lyrics::load_lyrics(api, uri).await.ok().filter(|l| !l.lines.is_empty());
    };
    let id = id.to_owned();
    let words = engine().run(async move { ytm::lyrics(engine().api(), &id).await }).await.ok()??;
    let lines = words.lines.into_iter();
    Some(lyrics::Lyrics {
        sync_type: if words.timed { "LINE_SYNCED" } else { "UNSYNCED" }.into(),
        lines: lines.map(|(start_ms, end_ms, words)| lyrics::LyricLine { start_ms, end_ms, words, ..Default::default() }).collect(),
        provider: Some("youtube music".into()),
        provider_display_name: Some("YouTube Music".into()),
        ..Default::default()
    })
}
fn plain(text: &str, from: &str) -> lyrics::Lyrics {
    lyrics::Lyrics {
        sync_type: "UNSYNCED".into(),
        lines: text
            .lines()
            .map(|l| lyrics::LyricLine { words: l.trim().to_owned(), ..Default::default() })
            .collect(),
        provider: Some(from.to_lowercase()),
        provider_display_name: Some(from.into()),
        ..Default::default()
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    track_name: String,
    artist_name: String,
    duration: f64,
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
    lyricsfile: Option<String>,
}
impl Record {
    fn lyrics(&self) -> Option<lyrics::Lyrics> {
        let timed = self
            .lyricsfile
            .as_deref()
            .and_then(parse_file)
            .or_else(|| self.synced_lyrics.as_deref().map(parse_lrc))
            .filter(|l| !l.is_empty());
        if let Some(lines) = timed {
            return Some(lyrics::Lyrics {
                sync_type: "LINE_SYNCED".into(),
                lines,
                provider: Some("lrclib".into()),
                provider_display_name: Some("LRCLIB".into()),
                ..Default::default()
            });
        }
        if self.instrumental {
            return Some(lyrics::Lyrics { sync_type: "UNSYNCED".into(), ..Default::default() });
        }
        self.plain_lyrics.as_deref().filter(|t| !t.trim().is_empty()).map(|t| plain(t, "LRCLIB"))
    }
}
/// The public library's lyrics for a song.
async fn library(t: &Track) -> Option<lyrics::Lyrics> {
    let song = Song::new(t);
    let artist = match t.artists.first() {
        Some(a) => a.name.clone(),
        None => t.artist_names.split([',', '&']).next()?.trim().to_owned(),
    };
    let seconds = ((t.duration_ms + 500) / 1000).to_string();
    let ask = |path: &str, query: Vec<(&'static str, String)>| {
        answer(http().get(format!("{LRCLIB}/{path}")).query(&query))
    };
    let title = song.title.shown.clone();
    let names = vec![("track_name", title.clone()), ("artist_name", artist.clone())];
    let mut exact = names.clone();
    exact.push(("duration", seconds));
    // The very song first: most are found so, with a single question.
    if let Some(r) = ask("get", exact).await.and_then(|v| serde_json::from_value::<Record>(v).ok()) {
        if let Some(l) = r.lyrics().filter(|l| rank(l) > 1 || l.lines.is_empty()) {
            return Some(l);
        }
    }
    // By its other name, and by the title alone: the artist may be written otherwise there.
    let other = song.title.alias.as_ref().map(|a| a.shown.clone());
    let second = async {
        match &other {
            Some(o) => ask("search", vec![("track_name", o.clone()), ("artist_name", artist.clone())]).await,
            None => None,
        }
    };
    let (first, second, loose, alone) = tokio::join!(
        ask("search", names),
        second,
        ask("search", vec![("q", format!("{title} {artist}"))]),
        ask("search", vec![("track_name", title.clone())])
    );
    let found = [first, second, loose, alone].into_iter().flatten().filter_map(|v| serde_json::from_value::<Vec<Record>>(v).ok()).flatten();
    choose(t, &song, found)
}
fn choose(t: &Track, song: &Song, found: impl Iterator<Item = Record>) -> Option<lyrics::Lyrics> {
    let mut best: Option<(u8, i64, lyrics::Lyrics)> = None;
    for r in found {
        let gap = (r.duration * 1000.) as i64 - t.duration_ms as i64;
        if !is_it(t, song, &r.track_name, &r.artist_name, gap) {
            continue;
        }
        let Some(mut l) = r.lyrics() else { continue };
        // Another cut of the song has the same words, at other times.
        if gap.abs() > 2500 && l.sync_type != "UNSYNCED" {
            let text: Vec<&str> = l.lines.iter().map(|l| l.words.as_str()).collect();
            l = plain(&text.join("\n"), "LRCLIB");
        }
        let score = (rank(&l), -gap.abs());
        if best.as_ref().is_none_or(|b| score > (b.0, b.1)) {
            best = Some((score.0, score.1, l));
        }
    }
    best.map(|b| b.2)
}

/// Whether what a library calls so is the song. The same name and length to the second is
/// it too, though its artist is written in another alphabet.
fn is_it(t: &Track, song: &Song, title: &str, artist: &str, gap: i64) -> bool {
    let other = Song::new(&Track { title: title.into(), artist_names: artist.into(), duration_ms: t.duration_ms, ..Default::default() });
    song.same(&other)
        || gap.abs() <= 1500
            && song.title.called_like(&other.title)
            && song.title.versions == other.title.versions
            && song.title.name.chars().count() > 3
}

/// What NetEase has under the name of a song, the closest in length first.
async fn netease_songs(t: &Track) -> Vec<(i64, u64)> {
    let get = |path: String, query: Vec<(&'static str, String)>| async move {
        answer(http().get(format!("{NETEASE}/{path}")).header("Referer", "https://music.163.com/").query(&query)).await
    };
    let song = Song::new(t);
    let mut asked = twin::questions(t);
    asked.push(song.title.shown.clone());
    asked.dedup();
    let search = |q: Option<String>| async move { get("search/get".into(), vec![("s", q?), ("type", "1".into()), ("limit", "12".into())]).await };
    let mut asked = asked.into_iter();
    let (a, b, c) = tokio::join!(search(asked.next()), search(asked.next()), search(asked.next()));
    let mut found: Vec<(i64, u64)> = [a, b, c]
        .iter()
        .flatten()
        .filter_map(|v| v["result"]["songs"].as_array())
        .flatten()
        .filter_map(|s| {
            let gap = s["duration"].as_i64()? - t.duration_ms as i64;
            let by: Vec<&str> = s["artists"].as_array()?.iter().filter_map(|a| a["name"].as_str()).collect();
            let by = by.join(", ");
            // "リアライズ", also "Realize".
            let others = ["alias", "transNames"].iter().filter_map(|k| s[*k].as_array()).flatten().filter_map(|n| n.as_str());
            let mut names = s["name"].as_str().into_iter().chain(others);
            names.any(|name| is_it(t, &song, name, &by, gap)).then_some((gap.abs(), s["id"].as_u64()?))
        })
        .collect();
    found.sort_unstable();
    found.dedup_by_key(|f| f.1);
    found
}
async fn netease_words(id: u64) -> Option<serde_json::Value> {
    let zero = |k| (k, "0".to_owned());
    let query = [("id", id.to_string()), ("cp", "false".into()), zero("lv"), zero("yv"), zero("kv"), zero("tv"), zero("rv")];
    answer(http().get(format!("{NETEASE}/song/lyric/v1")).header("Referer", "https://music.163.com/").query(&query)).await
}
/// NetEase's lyrics for a song.
async fn netease(t: &Track) -> Option<lyrics::Lyrics> {
    let mut best: Option<lyrics::Lyrics> = None;
    for (gap, id) in netease_songs(t).await.into_iter().take(3) {
        let Some(l) = netease_words(id).await.and_then(|v| from_netease(&v, gap <= 2500)) else { continue };
        if best.as_ref().is_none_or(|b| rank(&l) > rank(b)) {
            best = Some(l);
        }
        if best.as_ref().is_some_and(|b| rank(b) > 1) {
            break;
        }
    }
    best
}
/// `on_time`: whether it's the same cut, whose times are worth keeping.
fn from_netease(v: &serde_json::Value, on_time: bool) -> Option<lyrics::Lyrics> {
    let text = |k: &str| v[k]["lyric"].as_str().filter(|t| !t.trim().is_empty());
    let lines = text("yrc").map(parse_words).filter(|l| l.len() > 2);
    let mut lines = lines.or_else(|| text("lrc").map(parse_lrc)).unwrap_or_default();
    lines.retain(|l| !is_credit(&l.words));
    let from = "NetEase";
    if lines.iter().any(|l| l.words.contains("纯音乐")) {
        return Some(lyrics::Lyrics { sync_type: "UNSYNCED".into(), provider: Some("netease".into()), ..Default::default() });
    }
    if lines.iter().filter(|l| !l.words.trim().is_empty()).count() < 3 {
        let all: Vec<&str> = text("lrc")?.lines().filter(|l| !l.starts_with(['{', '[']) && !is_credit(l)).collect();
        return (all.len() > 2).then(|| plain(&all.join("\n"), from));
    }
    if !on_time {
        let all: Vec<&str> = lines.iter().map(|l| l.words.as_str()).collect();
        return Some(plain(&all.join("\n"), from));
    }
    Some(lyrics::Lyrics {
        sync_type: "LINE_SYNCED".into(),
        lines,
        provider: Some("netease".into()),
        provider_display_name: Some(from.into()),
        ..Default::default()
    })
}
/// Kugou's timed lyrics.
async fn kugou(t: &Track) -> Option<lyrics::Lyrics> {
    use base64::Engine;
    let song = Song::new(t);
    let get = |path: &str, query: Vec<(&'static str, String)>| answer(http().get(format!("{KUGOU}/{path}")).query(&query));
    let artist = t.artist_names.split([',', '&']).next()?.trim();
    let ask = vec![
        ("ver", "1".into()),
        ("man", "yes".into()),
        ("client", "pc".into()),
        ("duration", t.duration_ms.to_string()),
        ("keyword", format!("{artist} - {}", song.title.shown)),
    ];
    let v = get("search", ask).await?;
    let text = |v: &serde_json::Value, k: &str| v[k].as_str().map(str::to_owned);
    let mut found: Vec<(i64, String, String)> = v["candidates"]
        .as_array()?
        .iter()
        .filter_map(|c| {
            let gap = c["duration"].as_i64()? - t.duration_ms as i64;
            // Its times are those of a recording: another cut's are of no use.
            (gap.abs() <= 2500 && is_it(t, &song, c["song"].as_str()?, c["singer"].as_str()?, gap)).then_some((gap.abs(), text(c, "id")?, text(c, "accesskey")?))
        })
        .collect();
    found.sort();
    for (_, id, key) in found.into_iter().take(2) {
        let ask = vec![("ver", "1".into()), ("client", "pc".into()), ("fmt", "lrc".into()), ("charset", "utf8".into()), ("id", id), ("accesskey", key)];
        let Some(v) = get("download", ask).await else { continue };
        let Some(data) = v["content"].as_str().and_then(|c| base64::engine::general_purpose::STANDARD.decode(c).ok()) else { continue };
        let mut lines = parse_lrc(&String::from_utf8_lossy(&data));
        // It begins with the name of the song, which nobody sings.
        let name = youtube::normalized(&song.title.shown);
        lines.retain(|l| !is_credit(&l.words) && !(l.start_ms < 15_000 && l.words.contains('-') && youtube::normalized(&l.words).contains(&name)));
        if lines.iter().filter(|l| !l.words.trim().is_empty()).count() < 3 || lines.iter().any(|l| l.words.contains("纯音乐")) {
            continue;
        }
        return Some(lyrics::Lyrics {
            sync_type: "LINE_SYNCED".into(),
            lines,
            provider: Some("kugou".into()),
            provider_display_name: Some("Kugou".into()),
            ..Default::default()
        });
    }
    None
}
/// Only the text, from who has most of it.
async fn ovh(t: &Track) -> Option<lyrics::Lyrics> {
    let song = Song::new(t);
    let artist = t.artist_names.split([',', '&']).next()?.trim().to_owned();
    let mut url = reqwest::Url::parse(OVH).ok()?;
    url.path_segments_mut().ok()?.push(&artist).push(&song.title.shown);
    let v = answer(http().get(url)).await?;
    let text = v["lyrics"].as_str()?;
    // Its first line may only say whose they are, in French.
    let text = text.strip_prefix("Paroles de la chanson").and_then(|t| t.split_once('\n')).map_or(text, |t| t.1);
    (text.lines().filter(|l| !l.trim().is_empty()).count() > 2).then(|| plain(text.trim(), "Lyrics.ovh"))
}
/// "作词 : Someone": who wrote it, not what is sung.
fn is_credit(line: &str) -> bool {
    let Some((job, _)) = line.split_once([':', '：']) else { return false };
    let job = job.trim();
    let n = job.chars().count();
    (1..=12).contains(&n)
        && ["词", "詞", "曲", "编", "編", "制作", "製作", "监制", "混音", "母带", "录音", "和声", "吉他", "贝斯", "鼓", "键盘", "弦乐", "出品", "发行", "企划", "统筹", "演唱", "原唱", "配唱", "OP", "SP", "ISRC"]
            .iter()
            .any(|k| job.contains(k))
}
/// `[start,length](start,length,0)word…` lines, with a time for each word.
fn parse_words(text: &str) -> Vec<lyrics::LyricLine> {
    let pair = |s: &str| {
        let mut n = s.split(',').map(|n| n.trim().parse::<u64>().ok());
        Some((n.next()??, n.next()??))
    };
    let line = |raw: &str| -> Option<lyrics::LyricLine> {
        let (head, rest) = raw.trim_end().strip_prefix('[')?.split_once(']')?;
        let (start_ms, length) = pair(head)?;
        let mut line = lyrics::LyricLine { start_ms, end_ms: Some(start_ms + length).filter(|_| length > 0), ..Default::default() };
        let mut left = rest;
        while let Some((stamp, after)) = left.strip_prefix('(').and_then(|r| r.split_once(')')) {
            let (at, long) = pair(stamp)?;
            // A word may have brackets of its own: only a time closes it.
            let end = after
                .char_indices()
                .filter(|(_, c)| *c == '(')
                .map(|(i, _)| i)
                .find(|i| after[i + 1..].split_once(')').is_some_and(|(s, _)| s.split(',').count() == 3 && pair(s).is_some()))
                .unwrap_or(after.len());
            let word = &after[..end];
            // Parts of a same word come apart, and spaces as words.
            if !word.trim().is_empty() && line.syllables.last().is_none_or(|s| s.start_ms < at) {
                let start = line.words.len() + (word.len() - word.trim_start().len());
                line.syllables.push(lyrics::Syllable { start, start_ms: at, end_ms: Some(at + long).filter(|_| long > 0) });
            }
            line.words.push_str(word);
            left = &after[end..];
        }
        line.words.truncate(line.words.trim_end().len());
        Some(line)
    };
    let mut lines: Vec<_> = text.lines().filter_map(line).collect();
    lines.sort_by_key(|l| l.start_ms);
    lines
}

/// `[01:02.34]words` lines.
fn parse_lrc(text: &str) -> Vec<lyrics::LyricLine> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some(ms) = stamp.split_once(':').and_then(|(m, s)| {
                Some(m.parse::<u64>().ok()? * 60_000 + (s.parse::<f64>().ok().filter(|s| *s >= 0.)? * 1000.).round() as u64)
            }) else {
                break;
            };
            times.push(ms);
            rest = after;
        }
        lines.extend(times.into_iter().map(|start_ms| lyrics::LyricLine {
            start_ms,
            words: rest.trim().to_owned(),
            ..Default::default()
        }));
    }
    lines.sort_by_key(|l| l.start_ms);
    lines
}
/// LRCLIB's own format, which times each word. Its files are the plainest YAML: the parts
/// it doesn't expect make it give up, and the timed lines are used instead.
fn parse_file(text: &str) -> Option<Vec<lyrics::LyricLine>> {
    fn scalar(s: &str) -> Option<String> {
        let s = s.trim();
        if s.starts_with('"') {
            return serde_json::from_str(s).ok();
        }
        if let Some(s) = s.strip_prefix('\'') {
            return Some(s.strip_suffix('\'')?.replace("''", "'"));
        }
        // Text over several lines, or anything else fancy.
        (!s.starts_with(['|', '>', '&', '*', '!', '{', '['])).then(|| s.to_owned())
    }
    let mut lines: Vec<lyrics::LyricLine> = Vec::new();
    let mut parts: Vec<(String, u64, Option<u64>)> = Vec::new();
    let mut inside = false;
    let mut in_words = false;
    let close = |lines: &mut Vec<lyrics::LyricLine>, parts: &mut Vec<(String, u64, Option<u64>)>| {
        let parts = std::mem::take(parts);
        let Some(line) = lines.last_mut() else { return };
        let mut at = 0;
        let mut cues = Vec::new();
        for (word, start_ms, end_ms) in parts {
            // Each word has to be where the line says.
            let Some(skip) = line.words[at..].find(word.trim()).filter(|&s| line.words[at..at + s].trim().is_empty()) else {
                return;
            };
            if cues.last().is_some_and(|c: &lyrics::Syllable| start_ms <= c.start_ms) {
                return;
            }
            cues.push(lyrics::Syllable { start: at + skip, start_ms, end_ms: end_ms.filter(|e| *e > start_ms) });
            at += skip + word.trim().len();
        }
        line.syllables = cues;
    };
    for raw in text.lines() {
        if !raw.starts_with([' ', '-', '\t']) && !raw.trim().is_empty() {
            inside = raw.trim_end() == "lines:";
            continue;
        }
        if !inside {
            continue;
        }
        let item = raw.trim_start();
        let depth = raw.len() - item.len();
        let (new, field) = match item.strip_prefix("- ") {
            Some(f) => (true, f),
            None => (false, item),
        };
        let Some((name, value)) = field.split_once(':') else { continue };
        if new && depth == 0 {
            close(&mut lines, &mut parts);
            lines.push(Default::default());
            in_words = false;
        } else if new && in_words {
            parts.push(Default::default());
        }
        match (name, in_words) {
            ("words", false) => in_words = value.trim().is_empty(),
            ("text", false) => lines.last_mut()?.words = scalar(value)?.trim_end().to_owned(),
            ("start_ms", false) => lines.last_mut()?.start_ms = value.trim().parse().ok()?,
            ("end_ms", false) => lines.last_mut()?.end_ms = value.trim().parse().ok(),
            ("text", true) => parts.last_mut()?.0 = scalar(value)?,
            ("start_ms", true) => parts.last_mut()?.1 = value.trim().parse().ok()?,
            ("end_ms", true) => parts.last_mut()?.2 = value.trim().parse().ok(),
            _ => (),
        }
    }
    close(&mut lines, &mut parts);
    // A song without a single time isn't timed.
    lines.iter().any(|l| l.start_ms > 0).then(|| {
        lines.sort_by_key(|l| l.start_ms);
        lines
    })
}

/// A song's words in the listener's language.
#[derive(Clone)]
pub enum Said {
    Working,
    /// One per line of the lyrics; none if they're in that language already.
    Ready(Arc<Vec<String>>),
    Same,
    Failed,
}
/// The language code the models know the language of some lines by, all in one alphabet, and
/// whether it's sure.
fn language(lines: &[&str]) -> Option<(&'static str, bool)> {
    use whatlang::Lang::*;
    const KNOWN: [whatlang::Lang; 38] = [
        Eng, Spa, Por, Fra, Ita, Deu, Nld, Cat, Rus, Ukr, Pol, Ces, Slk, Slv, Hrv, Srp, Bul, Ron, Hun, Fin, Swe, Dan, Nob, Est, Lav, Lit, Ell, Tur, Ara, Heb, Pes, Hin, Ben, Tam, Tel, Vie, Ind, Tha,
    ];
    let info = whatlang::Detector::with_allowlist(KNOWN.to_vec()).detect(&lines.join(". "))?;
    let sure = info.is_reliable() || info.confidence() >= 0.35;
    let code = match info.lang() {
        Eng => "en", Spa => "es", Por => "pt", Fra => "fr", Ita => "it", Deu => "de", Nld => "nl", Cat => "ca",
        Rus => "ru", Ukr => "uk", Pol => "pl", Ces => "cs", Slk => "sk", Slv => "sl", Hrv => "hr", Srp => "sr", Bul => "bg",
        Ron => "ro", Hun => "hu", Fin => "fi", Swe => "sv", Dan => "da", Nob => "nb", Est => "et", Lav => "lv", Lit => "lt",
        Ell => "el", Tur => "tr", Ara => "ar", Heb => "he", Pes => "fa", Hin => "hi", Ben => "bn", Tam => "ta", Tel => "te",
        Vie => "vi", Ind => "id", Tha => "th",
        _ => return None,
    };
    Some((code, sure))
}
/// The lines of a song by their language: a song in Japanese may say a few in English. Those
/// in `to` already, or in who knows which, aren't there.
fn tongues<'a>(l: &'a lyrics::Lyrics, first: usize, to: &str) -> Vec<(&'static str, Vec<&'a str>)> {
    let mut by: [Vec<&str>; 8] = Default::default();
    let mut seen: HashSet<&str> = HashSet::new();
    // A chorus is translated once, and always the same.
    for line in l.lines[first..].iter().chain(&l.lines[..first]) {
        let w = line.words.trim();
        if w.chars().any(char::is_alphabetic) && seen.insert(w) {
            by[script(w) as usize].push(w);
        }
    }
    let size = |v: &Vec<&str>| v.iter().map(|w| w.chars().count()).sum::<usize>();
    let main = (0..8).max_by_key(|&i| (size(&by[i]), 8 - i)).unwrap_or(0);
    let kana = by[4].iter().any(|w| w.contains(|c| ('\u{3041}'..='\u{30fa}').contains(&c)));
    let known = l.language.as_deref().and_then(|c| c.get(..2));
    let mut out = Vec::new();
    for (i, lines) in by.into_iter().enumerate().filter(|(_, l)| !l.is_empty()) {
        let from = match i {
            1 => "el",
            4 if kana => "ja",
            4 => "zh-Hans",
            5 => "ko",
            _ => match language(&lines) {
                Some((code, true)) => code,
                // A few words in a song in another alphabet are nearly always English.
                _ if i == 0 && main != 0 => "en",
                Some((code, false)) if known == Some(code) => code,
                Some((_, false)) if known == Some("en") && i == 0 => "en",
                _ => continue,
            },
        };
        // Spotify's word on the language counts too, when it's said to be the listener's own.
        if from == to || i == main && known == Some(to) && l.provider.as_deref() != Some("lrclib") {
            continue;
        }
        out.push((i != main, from, lines));
    }
    // What most of it is in goes first.
    out.sort_by_key(|o| o.0);
    out.into_iter().map(|(_, from, lines)| (from, lines)).collect()
}
struct Net(tokio::runtime::Handle);
impl fxtranslate::fetch::Fetch for Net {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        let mut out = std::io::Cursor::new(Vec::new());
        self.get_to(url, 0, &mut out, &mut |_, _| ()).map_err(|e| e.message)?;
        Ok(out.into_inner())
    }
    fn get_to(
        &self,
        url: &str,
        range_from: u64,
        sink: &mut dyn fxtranslate::fetch::Sink,
        on_progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<fxtranslate::fetch::DownloadOutcome, fxtranslate::fetch::FetchError> {
        use fxtranslate::fetch::{status_is_retryable, DownloadOutcome, FetchError};
        let fail = |message: String, retryable| FetchError { message, retryable };
        self.0.block_on(async {
            // Its own client: these are big, so there's no limit on the whole of it.
            static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
            let client = CLIENT.get_or_init(|| {
                reqwest::Client::builder()
                    .connect_timeout(PATIENCE)
                    .read_timeout(Duration::from_secs(25))
                    .build()
                    .unwrap_or_default()
            });
            let mut request = client.get(url);
            if range_from > 0 {
                request = request.header("Range", format!("bytes={range_from}-"));
            }
            let mut answer = request.send().await.map_err(|e| fail(e.to_string(), true))?;
            let status = answer.status();
            if !status.is_success() {
                return Err(fail(status.to_string(), status_is_retryable(status.as_u16())));
            }
            let resumed = status.as_u16() == 206;
            let mut have = if resumed { range_from } else { 0 };
            let total = answer.content_length().map(|n| n + have);
            sink.seek(std::io::SeekFrom::Start(have)).map_err(|e| fail(e.to_string(), false))?;
            while let Some(chunk) = answer.chunk().await.map_err(|e| fail(e.to_string(), true))? {
                sink.write_all(&chunk).map_err(|e| fail(e.to_string(), false))?;
                have += chunk.len() as u64;
                on_progress(have, total);
            }
            Ok(DownloadOutcome { resumed, total })
        })
    }
}
/// The last translator used, let go when it hasn't been for a while.
struct Loaded {
    pair: (String, String),
    engine: Arc<fxtranslate::engine::Translation>,
    used: Instant,
}
static ENGINE: Mutex<Option<Loaded>> = Mutex::new(None);
pub fn rest() {
    if let Ok(mut e) = ENGINE.try_lock() {
        if e.as_ref().is_some_and(|e| e.used.elapsed() > Duration::from_secs(240)) {
            *e = None;
        }
    }
}
/// Translates a few lines at a time, telling what there is as each few are done. `hands` is how
/// many of them are done at once. Those not done yet are None.
fn translate(texts: &[&str], from: &str, to: &str, rt: tokio::runtime::Handle, hands: usize, done: impl Fn(&[Option<String>]) + Sync) -> Result<Vec<String>, String> {
    use fxtranslate::{cache::Cache, engine::Translation, loader::load_translation};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let pair = (from.to_owned(), to.to_owned());
    // Only kept while it's looked for: the song being heard never waits for the next one's.
    let engine = {
        let mut slot = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        let engine = match slot.as_ref().filter(|l| l.pair == pair) {
            Some(l) => l.engine.clone(),
            None => {
                let cache = Cache::with_root(user_data::data_dir().join("translate"));
                Arc::new(load_translation(&Net(rt), &cache, from, to)?)
            }
        };
        *slot = Some(Loaded { pair, engine: engine.clone(), used: Instant::now() });
        engine
    };
    const FEW: usize = 2;
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<String>>> = Mutex::new(vec![None; texts.len()]);
    let work = || {
        loop {
            // In their order: the first are the ones being sung.
            let at = next.fetch_add(FEW, Ordering::Relaxed);
            let Some(some) = texts.get(at..(at + FEW).min(texts.len())).filter(|s| !s.is_empty()) else { return };
            let new = match engine.as_ref() {
                Translation::Direct(e) => e.translate_batch(some),
                Translation::Pivot { first, second, .. } => {
                    let mid = first.translate_batch(some);
                    second.translate_batch(&mid.iter().map(String::as_str).collect::<Vec<_>>())
                }
            };
            let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
            for (i, (said, asked)) in new.iter().zip(some).enumerate() {
                out[at + i] = Some(clean(said, asked));
            }
            done(&out);
        }
    };
    std::thread::scope(|s| {
        for _ in 1..hands.min(texts.len().div_ceil(FEW)) {
            s.spawn(work);
        }
        work();
    });
    let out = out.into_inner().unwrap_or_else(|e| e.into_inner());
    out.into_iter().collect::<Option<Vec<_>>>().ok_or_else(|| "translation".into())
}
/// How many of the processor's hands a translation takes: many for the song being heard, few
/// for the ones that come next.
fn hands(now: bool) -> usize {
    let all = std::thread::available_parallelism().map_or(2, |n| n.get());
    if now { (all / 2).clamp(1, 8) } else { (all / 8).clamp(1, 2) }
}
/// The alphabet most of a text is written in: Latin, Cyrillic, Chinese signs and so on.
fn script(text: &str) -> u8 {
    let mut count = [0usize; 8];
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        count[match c {
            '\u{0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => 0,
            '\u{370}'..='\u{3ff}' => 1,
            '\u{400}'..='\u{52f}' => 2,
            '\u{590}'..='\u{6ff}' => 3,
            '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' => 4,
            '\u{ac00}'..='\u{d7af}' => 5,
            '\u{900}'..='\u{e7f}' => 6,
            _ => 7,
        }] += 1;
    }
    (0..8).max_by_key(|&i| (count[i], 7 - i)).unwrap_or(0) as u8
}
/// A line that goes from one alphabet to another, like "말해줘, say it back", in pieces of one
/// each. Those of a single alphabet aren't cut.
fn halves(line: &str) -> Vec<(u8, String)> {
    let far = |s: u8| matches!(s, 4 | 5);
    let mut out: Vec<(u8, String)> = Vec::new();
    for c in line.chars() {
        let of = c.is_alphabetic().then(|| script(c.encode_utf8(&mut [0; 4])));
        match (out.last_mut(), of) {
            (Some((_, text)), None) => text.push(c),
            (Some((s, text)), Some(of)) if far(*s) == far(of) => text.push(c),
            (_, of) => out.push((of.unwrap_or(0), c.to_string())),
        }
    }
    let says = |s: u8, text: &str| text.chars().filter(|c| c.is_alphabetic()).count() > if far(s) { 0 } else { 1 };
    // A sign alone, or a single letter, isn't a piece of its own.
    if out.len() < 2 || !out.iter().any(|(s, t)| far(*s) && says(*s, t)) || !out.iter().any(|(s, t)| !far(*s) && says(*s, t)) {
        return Vec::new();
    }
    out
}
#[test]
fn a_line_in_two_alphabets_is_cut() {
    let cut = |l: &str| halves(l).into_iter().map(|(s, t)| (s, t.trim().to_owned())).collect::<Vec<_>>();
    assert_eq!(cut("말해줘, say it back"), [(5, "말해줘,".to_owned()), (0, "say it back".to_owned())]);
    assert_eq!(cut("努力 未来 a beautiful star").len(), 2);
    assert!(cut("Say it back").is_empty() && cut("二人だけの空が").is_empty() && cut("「Uno」").is_empty());
}
/// A model's answer made readable. What it couldn't write comes as raw bytes like
/// "<0xE5>"; a line with any of that, or that says nothing new, shows no translation.
fn clean(said: &str, asked: &str) -> String {
    if said.contains("<0x") || said.contains(['\u{2047}', '\u{fffd}']) || said.contains("<unk>") {
        return String::new();
    }
    // Far longer than what was asked means the model lost its way.
    if said.chars().count() > asked.chars().count() * 4 + 40 {
        return String::new();
    }
    // Or it got stuck on a word that wasn't said over and over.
    let words: Vec<String> = said.split_whitespace().map(youtube::normalized).collect();
    let stuck = words.windows(4).any(|w| !w[0].is_empty() && w.iter().all(|x| *x == w[0]));
    if stuck {
        let signs: HashSet<char> = asked.chars().filter(|c| c.is_alphanumeric()).collect();
        if signs.len() * 2 > asked.chars().filter(|c| c.is_alphanumeric()).count() {
            return String::new();
        }
    }
    said.trim().to_owned()
}
/// The whole song's words in `to`, kept on disk.
/// `at` is where the song is, for its lines to come first, or None if it isn't being heard; `tell` gets what there is so far.
async fn say(uri: String, l: Arc<Page>, to: &'static str, at: Option<u64>, tell: impl Fn(Said) + Send + Sync + 'static) -> Said {
    let path = file(&uri, &format!("{to}.4.json"));
    let rt = tokio::runtime::Handle::current();
    let work = tokio::task::spawn_blocking(move || {
        let Page::Lyrics(l) = l.as_ref() else { return Said::Failed };
        // Kept by what each line says, whichever lines there are around it.
        let mut known: HashMap<String, String> = read(&path, KEEP).unwrap_or_default();
        let lines = |known: &HashMap<String, String>| -> Arc<Vec<String>> {
            let line = |l: &lyrics::LyricLine| {
                let w = l.words.trim();
                let said = known.get(w).map_or("", |s| s.trim());
                // "Oh, oh, oh" says nothing new.
                if youtube::normalized(said) == youtube::normalized(w) { String::new() } else { said.to_owned() }
            };
            Arc::new(l.lines.iter().map(line).collect())
        };
        let first = l.lines.iter().rposition(|l| l.start_ms <= at.unwrap_or(0)).unwrap_or(0);
        let all = tongues(l, first, to);
        if all.is_empty() {
            return Said::Same;
        }
        let (mut new, mut failed) = (false, false);
        // Each piece of a line in two alphabets is in the language of its own.
        let far = all.iter().find(|(from, _)| matches!(*from, "ja" | "ko" | "zh-Hans")).map(|(from, _)| *from);
        let mut mixed: Vec<(&str, Vec<(u8, String)>)> = Vec::new();
        for w in all.iter().flat_map(|(_, asked)| asked) {
            let cut = halves(w);
            if !cut.is_empty() && !known.contains_key(*w) {
                mixed.push((w, cut));
            }
        }
        for (from, mut asked) in all {
            asked.retain(|w| !known.contains_key(*w) && !mixed.iter().any(|(m, _)| m == w));
            if asked.is_empty() {
                continue;
            }
            let so_far = |done: &[Option<String>]| {
                let mut known = known.clone();
                known.extend(asked.iter().zip(done).filter_map(|(w, d)| Some((w.to_string(), d.clone()?))));
                tell(Said::Ready(lines(&known)));
            };
            let hands = hands(at.is_some());
            match translate(&asked, from, to, rt.clone(), hands, so_far) {
                Ok(done) => {
                    known.extend(asked.iter().zip(done).map(|(w, d)| (w.to_string(), d)));
                    new = true;
                }
                Err(_) => {
                    failed = true;
                    continue;
                }
            }
            // The ones that came out wrong are tried again piece by piece.
            let pieces = |w: &str| w.split(['\u{3000}', ' ', '、', ',', '。']).map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect::<Vec<_>>();
            for w in asked.iter().filter(|w| known.get(**w).is_some_and(|k| k.is_empty())).copied().collect::<Vec<_>>() {
                let parts = pieces(w);
                if !(2..9).contains(&parts.len()) || script(w) == 0 {
                    continue;
                }
                let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
                if let Ok(done) = translate(&parts, from, to, rt.clone(), 1, |_| ()) {
                    if done.iter().all(|d| !d.is_empty()) {
                        known.insert(w.to_owned(), done.join(", "));
                    }
                }
            }
        }
        let mut said: HashMap<String, String> = HashMap::new();
        for there in [true, false] {
            let from = match (there, mixed.first()) {
                (_, None) => break,
                (true, Some((_, cut))) => far.unwrap_or(if cut.iter().any(|c| c.0 == 5) { "ko" } else { "ja" }),
                (false, _) => "en",
            };
            let mut parts: Vec<&str> = mixed.iter().flat_map(|(_, cut)| cut).filter(|(s, _)| matches!(s, 4 | 5) == there).map(|(_, t)| t.trim()).filter(|t| t.chars().any(char::is_alphabetic)).collect();
            parts.sort_unstable();
            parts.dedup();
            if from == to || parts.is_empty() {
                continue;
            }
            match translate(&parts, from, to, rt.clone(), hands(at.is_some()), |_| ()) {
                Ok(done) => said.extend(parts.iter().zip(done).map(|(p, d)| (p.to_string(), d))),
                Err(_) => failed = true,
            }
        }
        if !said.is_empty() {
            for (w, cut) in &mixed {
                let whole: Vec<&str> = cut.iter().map(|(_, t)| t.trim()).filter(|t| !t.is_empty()).map(|t| said.get(t).map(String::as_str).filter(|s| !s.is_empty()).unwrap_or(t)).collect();
                known.insert(w.to_string(), whole.join(" "));
            }
            new = true;
        }
        if new {
            write(&path, &known);
        }
        if failed && !new { Said::Failed } else { Said::Ready(lines(&known)) }
    });
    work.await.unwrap_or(Said::Failed)
}
/// How the lines of a song are read, kept on disk. One per line, empty for those that need none.
async fn read_out(l: Arc<Page>) -> Vec<rustify_core::readings::LineReading> {
    let Page::Lyrics(l) = l.as_ref() else { return Vec::new() };
    let lines: Vec<String> = l.lines.iter().map(|line| line.words.clone()).collect();
    tokio::task::spawn_blocking(move || rustify_core::readings::read(&lines)).await.unwrap_or_default()
}

impl Desk {
    /// The translation of a song's lyrics, asked for the first time it's wanted.
    pub fn said(&mut self, uri: &str) -> Option<Said> {
        if self.extra.translate_off {
            return None;
        }
        match self.v.said.get(uri) {
            // It may have been the network's fault: it's asked for again, later each time.
            Some(Said::Failed) => {
                let (at, times) = self.v.unsaid.entry(uri.to_owned()).or_insert((Instant::now(), 0));
                if *times > 4 || at.elapsed() < Duration::from_secs(6 << *times) {
                    return Some(Said::Failed);
                }
                (*at, *times) = (Instant::now(), *times + 1);
            }
            Some(s) => return Some(s.clone()),
            None => (),
        }
        let page = self.pages.get(&Route::Lyrics(uri.to_owned()))?.clone();
        if !matches!(page.as_ref(), Page::Lyrics(l) if !l.lines.is_empty()) {
            return None;
        }
        self.v.said.insert(uri.to_owned(), Said::Working);
        let (jobs, uri, to) = (self.jobs.clone(), uri.to_owned(), i18n::current().code());
        let at = self.current(&uri).then_some(self.audio.position_ms);
        tokio::spawn(async move {
            let tell = {
                let (jobs, uri) = (jobs.clone(), uri.clone());
                move |said| jobs.send(Event::Said(uri.clone(), said))
            };
            let said = say(uri.clone(), page, to, at, tell).await;
            jobs.send(Event::Said(uri, said));
        });
        Some(Said::Working)
    }
    /// How each line of a song is read in Latin letters, if any needs it: it's looked for the
    /// first time it's wanted.
    pub fn read_as(&mut self, uri: &str) -> Option<Arc<Vec<rustify_core::readings::LineReading>>> {
        if self.extra.reading_off {
            return None;
        }
        if let Some(r) = self.v.read_as.get(uri) {
            return r.clone();
        }
        let page = self.pages.get(&Route::Lyrics(uri.to_owned()))?.clone();
        let Page::Lyrics(l) = page.as_ref() else { return None };
        self.v.read_as.insert(uri.to_owned(), None);
        if l.lines.iter().any(|l| matches!(script(&l.words), 4 | 5) || l.words.chars().any(|c| ('\u{3040}'..='\u{9fff}').contains(&c))) {
            let (jobs, uri) = (self.jobs.clone(), uri.to_owned());
            tokio::spawn(async move {
                let read = read_out(page).await;
                if read.iter().any(|r| !r.roman.is_empty() || !r.ruby.is_empty()) {
                    jobs.send(Event::ReadAs(uri, read));
                }
            });
        }
        None
    }
    /// Has the lyrics of the song being heard, and the next one's, ready before they're
    /// opened.
    pub fn lyrics_ahead(&mut self) {
        // Nobody reads them with the phone away; only the best moments are told by them.
        if rustify_core::data::is_away() && !self.extra.star_mode {
            return;
        }
        let a = self.audio.clone();
        let open = self.v.pane == Pane::Lyrics || self.v.expanded && self.v.stage.mode == 1 || self.floating(floats::Kind::Lyrics);
        self.v.sings |= open;
        // Not finding them may have been the network's fault: they're looked for again.
        if let Some(uri) = a.now_playing.as_ref().map(|t| t.uri.clone()).filter(|u| self.errors.contains_key(&Route::Lyrics(u.clone()))) {
            match &mut self.v.unsung {
                Some((of, at, times)) if *of == uri => {
                    if *times < 3 && at.elapsed() > Duration::from_secs(15 * (*times as u64 + 1)) {
                        (*at, *times) = (Instant::now(), *times + 1);
                        self.reload(Route::Lyrics(uri));
                    }
                }
                other => *other = Some((uri, Instant::now(), 0)),
            }
        }
        let wanted = self.v.sings || self.v.expanded;
        // Those that come next, once this one has its own: whichever is chosen has them at once.
        let done = a.now_playing.as_ref().is_none_or(|t| {
            let r = Route::Lyrics(t.uri.clone());
            self.pages.contains_key(&r) || self.errors.contains_key(&r)
        });
        let (many, after) = if wanted { (4, 1_000) } else { (2, 12_000) };
        let next = a.upcoming.iter().take(many).map(|u| &u.track).filter(|_| done && a.is_playing() && a.position_ms > after);
        for t in a.now_playing.iter().filter(|_| a.position_ms > 600 || wanted).chain(next) {
            if youtube::is_track(&t.uri) && t.narration.is_none() {
                self.know(t);
                self.ensure(&Route::Lyrics(t.uri.clone()));
                // And in the listener's language, if they read lyrics.
                if self.v.sings {
                    self.said(&t.uri);
                    self.read_as(&t.uri);
                }
            }
        }
    }
    /// Notes a song, for the jobs that only get its URI.
    pub fn know(&self, t: &Track) {
        if let Ok(mut known) = self.jobs.tracks.lock() {
            if !known.contains_key(&t.uri) {
                known.insert(t.uri.clone(), t.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_words_with_their_times() {
        let file = "version: \"1.0\"\nmetadata:\n  title: X\nlines:\n- text: \"I'm here \"\n  start_ms: 1000\n  end_ms: 2000\n  words:\n  - text: \"I'm \"\n    start_ms: 1000\n    end_ms: 1300\n  - text: \"here \"\n    start_ms: 1300\n    end_ms: 1900\n- text: ''\n  start_ms: 2500\n- text: Adiós: ya\n  start_ms: 3000\nplain: x\n";
        let l = parse_file(file).unwrap();
        assert_eq!(l.iter().map(|l| (l.start_ms, l.words.as_str())).collect::<Vec<_>>(), [(1000, "I'm here"), (2500, ""), (3000, "Adiós: ya")]);
        assert_eq!(l[0].syllables.iter().map(|s| (s.start, s.start_ms, s.end_ms)).collect::<Vec<_>>(), [(0, 1000, Some(1300)), (4, 1300, Some(1900))]);
        // Words that don't fit the line leave it timed as a whole.
        assert!(parse_file(&file.replace("\"here \"", "\"there \"")).unwrap()[0].syllables.is_empty());
        assert!(parse_file("lines:\n- text: |\n    a\n").is_none());
    }
    #[test]
    fn reads_netease() {
        let v = serde_json::json!({
            "yrc": { "lyric": "{\"t\":0,\"c\":[{\"tx\":\"作词: \"}]}\n[900,50](900,50,0)作曲 : X\n[1000,900](1000,300,0)Bon (1300,100,0) (1400,500,0)voyage\n[2000,900](2000,300,0)(la) (2300,600,0)uno\n[3000,900](3000,300,0)踊(3300,600,0)れ" },
            "lrc": { "lyric": "[00:01.00]Bon voyage" }
        });
        let l = from_netease(&v, true).unwrap();
        assert_eq!(l.lines.iter().map(|l| l.words.as_str()).collect::<Vec<_>>(), ["Bon  voyage", "(la) uno", "踊れ"]);
        assert_eq!(l.lines[0].syllables.iter().map(|s| (s.start, s.start_ms)).collect::<Vec<_>>(), [(0, 1000), (5, 1400)]);
        assert_eq!(l.lines[1].syllables.iter().map(|s| (s.start, s.start_ms)).collect::<Vec<_>>(), [(0, 2000), (5, 2300)]);
        assert_eq!(rank(&l), 3);
        // Another cut has the words, but not at these times.
        assert_eq!(from_netease(&v, false).unwrap().sync_type, "UNSYNCED");
        assert!(is_credit("作词 : Lucas") && !is_credit("She said: go") && !is_credit("Dime"));
        let none = serde_json::json!({ "lrc": { "lyric": "[00:00.00]纯音乐，请欣赏" } });
        assert!(from_netease(&none, true).unwrap().lines.is_empty());
    }
    #[test]
    fn reads_timed_lines() {
        let l = parse_lrc("[ar:X]\n[00:12.50] Uno\n[00:20.1][00:05.00]Dos\nsuelto\n");
        assert_eq!(l.iter().map(|l| (l.start_ms, l.words.as_str())).collect::<Vec<_>>(), [(5000, "Dos"), (12500, "Uno"), (20100, "Dos")]);
    }
    #[test]
    fn looks_for_the_song_not_the_video() {
        let t = |title: &str| Track { title: title.into(), artist_names: "The Weeknd".into(), ..Default::default() };
        let shown = |title: &str| Song::new(&t(title)).title.shown;
        assert_eq!(shown("The Weeknd - Blinding Lights (Official Video)"), "Blinding Lights");
        assert_eq!(shown("Blinding Lights - Remastered"), "Blinding Lights");
    }
    /// How many songs of the account's lists get lyrics, how good and how fast.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "uses the current Spotify session and the network"]
    async fn live_coverage() {
        let session = AuthSession::from_default().await.ok().expect("session");
        let api = ApiClient::from_session(&session);
        let (pf, sp) = (Pathfinder::new(api.clone()), SpClient::new(api.clone()));
        let library = load_library_v3(&pf, None).await.ok().unwrap();
        let mut songs = Vec::new();
        for i in library.items.iter().filter(|i| matches!(i.kind, LibraryKind::Playlist)) {
            if let Ok(p) = load_playlist_for(&sp, &api, &i.uri, None).await {
                songs.extend(p.tracks);
            }
        }
        let step = (songs.len() / 48).max(1);
        let slots = Arc::new(tokio::sync::Semaphore::new(4));
        let mut tasks = tokio::task::JoinSet::new();
        for t in songs.into_iter().step_by(step).filter(|t| t.uri.starts_with("spotify:track:")) {
            let (api, slots) = (api.clone(), slots.clone());
            tasks.spawn(async move {
                let _one = slots.acquire_owned().await;
                let start = Instant::now();
                let own = of(&api, &t.uri).await.map_or(0, |l| 1 + rank(&l));
                let alone = start.elapsed();
                let start = Instant::now();
                let all = load(&api, &t.uri, Some(t.clone()), |_| ()).await.ok();
                let took = start.elapsed();
                let from = all.as_ref().and_then(|l| l.provider_display_name.clone()).unwrap_or_default();
                let all = all.map_or(0, |l| 1 + rank(&l));
                (t, own, all, from, alone, took)
            });
        }
        let (mut n, mut had, mut have, mut time) = (0, 0, 0, Vec::new());
        while let Some(Ok((t, own, all, from, alone, took))) = tasks.join_next().await {
            n += 1;
            had += u32::from(own > 2);
            have += u32::from(all > 2);
            time.push(took);
            println!("{own} {all} {from:14} {alone:.1?} {took:.1?}  {} · {} {}", t.title, t.artist_names, t.uri);
        }
        time.sort();
        println!("{n} songs: {had} timed on Spotify alone, {have} timed in all; half within {:?}, slowest {:?}", time[n / 2], time[n - 1]);
    }
    #[test]
    fn a_video_says_the_song_somewhere() {
        assert_eq!(names_in("Umayuru: Full Gate! Full Ending Lyrics [JP/ROM/ENG] | yuruyuru SAMBA")[0], "yuruyuru SAMBA");
        assert_eq!(names_in("[Umamusume] — YURUYURU SAMBA (Sub. español)")[0], "YURUYURU SAMBA");
        assert!(names_in("YOASOBI「アイドル」 Official Music Video").contains(&"アイドル".to_owned()));
    }
    /// The words of songs in videos put up by anyone.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses a signed-in session and the network"]
    async fn live_uploads() {
        let api = ApiClient::from_session(&AuthSession::from_default().await.unwrap());
        for q in ["yuru yuru samba", "idol yoasobi lyrics", "unravel tokyo ghoul lyrics", "bad bunny dtmf letra", "blinding lights lyrics"] {
            let q = q.to_owned();
            let found = engine().run(async move { ytm::search_videos(engine().api(), &q, false).await }).await.unwrap();
            for t in convert::tracks(&found).into_iter().take(4) {
                let start = Instant::now();
                let l = upload_words(&api, &t).await;
                println!("{:?} {:?} {:.1?} {} · {}", l.as_ref().map(|l| (rank(l), l.lines.len())), l.as_ref().and_then(|l| l.lines.get(1).map(|l| l.words.clone())), start.elapsed(), t.title, t.artist_names);
            }
        }
    }
    /// Asks the real services for a well-known song.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "uses the network"]
    async fn live_words_and_translation() {
        let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
        assert!(user_data::data_dir().starts_with(&dir));
        let song = Track { uri: "youtube:track:x".into(), title: "The Weeknd - Blinding Lights (Official Audio)".into(), artist_names: "The Weeknd".into(), duration_ms: 201_000, ..Default::default() };
        let start = Instant::now();
        let l = library(&song).await.unwrap();
        println!("lyrics {} lines, rank {}, {:?}", l.lines.len(), rank(&l), start.elapsed());
        assert!(rank(&l) == 3 && language(&l.lines.iter().map(|l| l.words.as_str()).collect::<Vec<_>>()).is_some_and(|k| k.0 == "en"));
        let page = Arc::new(Page::Lyrics(l));
        for _ in 0..2 {
            let start = Instant::now();
            let Said::Ready(said) = say("x".into(), page.clone(), "es", Some(0), |_| ()).await else { panic!("not translated") };
            println!("{:?} {} lines translated", start.elapsed(), said.iter().filter(|s| !s.is_empty()).count());
            assert!(said.iter().filter(|s| !s.is_empty()).count() > said.len() / 2);
        }
        for text in ["Bonjour, comment vas-tu mon ami ?", "Die Nacht ist kurz und der Tag ist lang"] {
            let from = if text.starts_with('B') { "fr" } else { "de" };
            let rt = tokio::runtime::Handle::current();
            println!("{:?}", tokio::task::spawn_blocking(move || translate(&[text], from, "es", rt, 1, |_| ())).await.unwrap());
        }
    }
}

#[tokio::test]
#[ignore = "uses the network"]
async fn live_last_resorts() {
    for (title, by, ms) in [("Persiana Americana", "Soda Stereo", 292_310), ("Tití Me Preguntó", "Bad Bunny", 243_716), ("Motion Sickness", "Phoebe Bridgers", 229_760)] {
        let t = Track { title: title.into(), artist_names: by.into(), duration_ms: ms, ..Default::default() };
        let (a, b) = tokio::join!(kugou(&t), ovh(&t));
        let say = |l: &Option<lyrics::Lyrics>| l.as_ref().map(|l| (rank(l), l.lines.len(), l.lines.iter().find(|l| !l.words.is_empty()).map(|l| (l.start_ms, l.words.clone()))));
        println!("{title}: {:?} / {:?}", say(&a), say(&b));
    }
}
/// Songs in Japanese and Korean, from their name to their reading and translation.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the network and downloads the language models"]
async fn live_japanese() {
    let dir = PathBuf::from(std::env::var_os("RUSTIFY_MIX_FIXTURE").unwrap());
    assert!(user_data::data_dir().starts_with(&dir));
    for (title, by, ms) in [("夜に駆ける", "YOASOBI", 261_000), ("うっせぇわ", "Ado", 204_000), ("KICK BACK", "米津玄師", 193_000), ("Ditto", "NewJeans", 185_000)] {
        let t = Track { uri: format!("youtube:track:{ms}"), title: title.into(), artist_names: by.into(), artists: vec![ArtistRef { name: by.into(), ..Default::default() }], duration_ms: ms, ..Default::default() };
        let (a, b) = tokio::join!(library(&t), netease(&t));
        let Some(l) = a.into_iter().chain(b).max_by_key(rank) else { println!("{title}: none"); continue };
        let l = rests(l, ms);
        let gaps: Vec<_> = l.lines.iter().filter(|l| l.words.is_empty()).map(|l| (l.start_ms / 1000, l.end_ms.unwrap_or(0) / 1000)).collect();
        println!("== {title}: rank {}, {} lines, rests {gaps:?}", rank(&l), l.lines.len());
        println!("{:?}", tongues(&l, 0, "es").iter().map(|(k, l)| (*k, l.len())).collect::<Vec<_>>());
        let page = Arc::new(Page::Lyrics(l.clone()));
        let start = Instant::now();
        let read = read_out(page.clone()).await;
        println!("read in {:.1?}", start.elapsed());
        let start = Instant::now();
        let said = match say(t.uri.clone(), page, "es", Some(0), |_| ()).await { Said::Ready(s) => s, _ => { println!("no translation"); Arc::new(vec![String::new(); l.lines.len()]) } };
        println!("said in {:.1?}", start.elapsed());
        for (i, line) in l.lines.iter().enumerate().filter(|(_, l)| !l.words.is_empty()).take(26) {
            println!("  {} | {} | {}", line.words, read.get(i).map_or("", |s| s.roman.as_str()), said[i]);
        }
        let without = l.lines.iter().zip(said.iter()).filter(|(l, s)| !l.words.is_empty() && s.is_empty()).map(|(l, _)| l.words.clone()).collect::<Vec<_>>();
        println!("  without: {without:?}");
    }
}
#[test]
fn rests_are_found_where_nobody_sings() {
    let line = |start_ms, words: &str| lyrics::LyricLine { start_ms, words: words.into(), ..Default::default() };
    let l = lyrics::Lyrics {
        sync_type: "LINE_SYNCED".into(),
        lines: vec![line(12_000, "Uno dos tres"), line(15_000, "♪"), line(16_000, "Cuatro cinco"), line(18_000, ""), line(30_000, "Seis siete ocho"), line(33_000, "Nueve"), line(60_000, "Diez")],
        ..Default::default()
    };
    let l = rests(l, 100_000);
    let all: Vec<_> = l.lines.iter().map(|l| (l.start_ms, l.words.as_str())).collect();
    // The intro, one it said, one worked out and the end; the one of a second isn't one.
    assert_eq!(all.iter().filter(|l| l.1.is_empty()).count(), 4, "{all:?}");
    assert_eq!((all[0], all[2], all[3]), ((0, ""), (16_000, "Cuatro cinco"), (18_000, "")));
    assert_eq!(l.lines[1].end_ms, Some(15_000));
    // Once done, it's done.
    let again = rests(l.clone(), 100_000);
    assert_eq!(again.lines.len(), l.lines.len());
}
#[test]
fn each_alphabet_has_its_language() {
    let line = |words: &str| lyrics::LyricLine { words: words.into(), ..Default::default() };
    let song = |lines: &[&str]| lyrics::Lyrics { lines: lines.iter().map(|l| line(l)).collect(), ..Default::default() };
    let l = song(&["沈むように溶けてゆくように", "二人", "Baby, kiss me", "二人"]);
    assert_eq!(tongues(&l, 0, "es"), [("ja", vec!["沈むように溶けてゆくように", "二人"]), ("en", vec!["Baby, kiss me"])]);
    assert_eq!(tongues(&song(&["너를 사랑해"]), 0, "es"), [("ko", vec!["너를 사랑해"])]);
    assert!(tongues(&song(&["Dejé mi sombra en la orilla del mar", "Y vino la marea pidiendo más"]), 0, "es").is_empty());
}
#[test]
fn raw_bytes_are_never_shown_as_a_translation() {
    assert_eq!(clean("no no no no no", "君のことを考えて"), "");
    assert_eq!(clean("(<0xE5><0x96> <0xE5>)", "(喂 奶奶你好嗎?)"), "");
    assert_eq!(clean(" Hola ", "Hello"), "Hola");
    assert_eq!((script("Hello there"), script("喂 奶奶你好嗎?")), (0, 4));
}
