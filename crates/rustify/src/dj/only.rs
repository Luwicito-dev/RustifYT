//! What only YouTube has: covers, mashups, remixes and sessions that people upload and that
//! aren't on Spotify. They're looked for by the songs of the set and by what was asked, and
//! each one is checked not to be there.
use super::*;
use rustify_player::twin;
use rustify_youtube::engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Cover,
    Mix,
    Remix,
    Live,
}
/// One of those, and the song it's made from, or the words that led to it.
#[derive(Clone, Debug)]
pub(super) struct Rare {
    pub song: Track,
    pub kind: Kind,
    pub of: String,
    /// Where in the set is the song it's made from, from 0 to 1.
    pub at: f32,
    words: bool,
}
/// Longer than this it's a session of an hour, and shorter, a clip.
const LONG: std::ops::RangeInclusive<u64> = 75_000..=8 * 60_000;
/// Fewer plays than this and nobody has said yet that it's good.
const HEARD: u64 = 15_000;

/// What a video's title says it is. None if it's the song itself, or something that isn't to
/// be listened to: a lesson, a reaction, the song without its voice.
pub(super) fn kind(title: &str) -> Option<Kind> {
    const NOT: &[&str] = &[
        "karaoke", "instrumental", "tutorial", "reaction", "reaccion", "lesson", "how to", "como tocar", "backing track", "drum cover", "bass cover",
        "guitar cover", "piano cover", "tab", "tabs", "cifra", "tik tok", "suno", "udio", "chords", "acordes", "sheet", "8d", "1 hour", "1 hora", "una hora", "loop", "teaser", "trailer", "preview",
        "dance cover", "dance practice", "choreography", "coreografia", "lyrics video", "review", "shorts", "short", "tiktok", "ringtone", "status", "ai cover",
        "ia cover", "cover ia", "cover ai", "sped up", "speed up", "slowed", "nightcore", "bass boosted", "medley", "full album", "playlist", "megamix",
        "off vocal", "inst",
    ];
    let plain = words(title);
    let has = |w: &str| plain.contains(&format!(" {w} "));
    // Made by a machine: "(IA)", "[AI]". Without the brackets it's also somebody's name.
    let low = title.to_lowercase();
    let machine = ["(ia)", "(ai)", "[ia]", "[ai]", "(ia ", "(ai "].iter().any(|w| low.contains(w));
    if machine || NOT.iter().any(|w| has(w)) || title.contains("踊ってみた") || title.contains("弾いてみた") || title.contains("カラオケ") {
        return None;
    }
    if has("mashup") || has("mash up") {
        return Some(Kind::Mix);
    }
    if has("cover") || has("covers") || has("covered") || has("version cover") || title.contains("歌ってみた") {
        return Some(Kind::Cover);
    }
    if has("remix") || has("bootleg") || has("flip") {
        return Some(Kind::Remix);
    }
    (has("live session") || has("acoustic session") || has("sesion en vivo") || has("en sesion") || has("tiny desk") || has("the first take") || has("colors show")).then_some(Kind::Live)
}
/// The words of a title and nothing else, each one between spaces.
fn words(title: &str) -> String {
    let plain: String = wish::plain(title).chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    format!(" {} ", plain.split_whitespace().collect::<Vec<_>>().join(" "))
}
/// The name of a song, without what tells its versions apart.
fn name(t: &Track) -> String {
    let cut = t.title.split(['(', '[', '（', '【']).next().unwrap_or_default().split(" - ").next().unwrap_or_default().trim();
    if cut.is_empty() { t.title.clone() } else { cut.to_owned() }
}
/// Whether a video is of the song `of` by `who`: it says both, or the name stands by itself
/// in the title ("Creep - cover"). "A Little Love" isn't "Little Love".
fn about(video: &Track, of: &str, who: &str) -> bool {
    let (has, of, who) = (words(&video.title), words(of), words(who));
    if of.trim().is_empty() {
        return false;
    }
    if !of.is_ascii() {
        return has.replace(' ', "").contains(&of.replace(' ', ""));
    }
    let alone = || {
        let parts = video.title.split(['-', '–', '—', '|', '/', '(', ')', '[', ']', '"', '“', '”', '┃', ':', '«', '»', '【', '】', '「', '」']);
        parts.map(words).any(|part| {
            // What can go before and after the name without being part of it.
            let rest = part.strip_prefix(of.as_str()).map(|r| r.split(' ').next().unwrap_or_default().to_owned());
            rest.is_some_and(|next| ["", "cover", "covers", "covered", "mashup", "remix", "by", "x", "vs", "live", "acoustic", "version", "en", "in"].contains(&next.as_str()))
        })
    };
    has.contains(&of) && (who.trim().len() > 1 && has.contains(&who) || alone())
}
/// The ones worth it of what a search found, the most heard first.
fn worth(found: Vec<Track>, of: &str, who: &str, words: bool, at: f32) -> Vec<Rare> {
    let mut all: Vec<Rare> = found
        .into_iter()
        .filter(|v| LONG.contains(&v.duration_ms) && v.playcount.is_none_or(|p| p >= HEARD) && (words || about(v, of, who)))
        .filter_map(|v| Some(Rare { kind: kind(&v.title)?, song: v, of: of.to_owned(), at, words }))
        .collect();
    all.sort_by_key(|r| std::cmp::Reverse(r.song.playcount.unwrap_or(0)));
    all
}
/// Looks for them for the songs of a page and for what was asked, before `wait` ends.
pub(super) async fn find(api: ApiClient, page: &[Track], words: Option<String>, wait: Duration) -> Vec<Rare> {
    let end = tokio::time::Instant::now() + wait;
    let songs: Vec<&Track> = page.iter().filter(|t| t.narration.is_none()).collect();
    let count = songs.len().max(1) as f32;
    let step = songs.len().div_ceil(5).max(1);
    let mut asks: Vec<(String, String, String, bool, f32)> = Vec::new();
    for (i, t) in songs.iter().enumerate().step_by(step) {
        let (of, who) = (name(t), youtube::artists(t).into_iter().next().unwrap_or_default());
        let what = ["cover", "mashup", "cover", "remix", "live session"][asks.len() % 5];
        asks.push((format!("{of} {who} {what}"), of, who, false, i as f32 / count));
    }
    if let Some(w) = words {
        asks.push((format!("{w} cover"), w.clone(), String::new(), true, 0.));
        asks.push((format!("{w} mashup"), w, String::new(), true, 0.5));
    }
    let mut tasks = tokio::task::JoinSet::new();
    for (q, of, who, words, at) in asks {
        let api = api.clone();
        tasks.spawn(async move {
            let mut out = Vec::new();
            for r in worth(engine().videos(&q).await.unwrap_or_default(), &of, &who, words, at).into_iter().take(3) {
                // It's there too: then it isn't one of these.
                if twin::find(&api, &r.song).await.is_none() && twin::known(&r.song.uri) .is_some_and(|w| w.is_none()) {
                    out.push(r);
                    break;
                }
            }
            out
        });
    }
    let mut all = Vec::new();
    while let Ok(Some(one)) = tokio::time::timeout_at(end, tasks.join_next()).await {
        all.extend(one.unwrap_or_default());
    }
    all
}
/// The `n` that go in, at most one of each song and of each who sings.
pub(super) fn choose(mut found: Vec<Rare>, skip: &HashSet<String>, n: usize) -> Vec<Rare> {
    // What was asked for goes first, then the most heard.
    found.sort_by_key(|r| (!r.words, std::cmp::Reverse(r.song.playcount.unwrap_or(0))));
    let (mut of, mut who) = (HashSet::new(), HashSet::new());
    found.retain(|r| {
        let by = youtube::artists(&r.song).into_iter().next().unwrap_or_default();
        !skip.contains(&magic::key(&r.song)) && (r.words || of.insert(wish::plain(&r.of))) && who.insert(by)
    });
    found.truncate(n);
    // Far from the song they're made from: half a set away.
    let far = |r: &Rare| (r.at + 0.5) % 1.;
    found.sort_by(|a, b| far(a).total_cmp(&far(b)));
    found
}
/// Spreads them among the others.
pub(super) fn mix(others: Vec<Track>, rare: Vec<Track>) -> Vec<Track> {
    let (n, m) = (others.len(), rare.len());
    let mut out = Vec::with_capacity(n + m);
    let mut rare = rare.into_iter();
    for (i, t) in others.into_iter().enumerate() {
        // The first one after a couple of the usual.
        while out.len() - i < m && (out.len() - i) * n.max(1) + n / 2 < i * m {
            out.extend(rare.next());
        }
        out.push(t);
    }
    out.extend(rare);
    out
}
impl Rare {
    pub(super) fn why(&self) -> String {
        let with = [("title", self.of.as_str())];
        match self.kind {
            _ if self.words => tf("Solo en YouTube, para «{title}».", &with),
            Kind::Cover => tf("Solo en YouTube: un cover de «{title}».", &with),
            Kind::Mix => tf("Solo en YouTube: una mezcla con «{title}».", &with),
            Kind::Remix => tf("Solo en YouTube: un remix de «{title}».", &with),
            Kind::Live => tf("Solo en YouTube: una sesión de «{title}».", &with),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(id: usize, title: &str, who: &str, plays: u64) -> Track {
        Track { uri: format!("youtube:track:{id:011}"), title: title.into(), artist_names: who.into(), duration_ms: 200_000, playable: true, playcount: Some(plays), ..Default::default() }
    }
    #[test]
    fn tells_what_a_video_is() {
        for (title, is) in [
            ("Creep - Radiohead (Cover by Ana)", Some(Kind::Cover)), ("【歌ってみた】夜に駆ける", Some(Kind::Cover)), ("Blinding Lights x Take On Me (Mashup)", Some(Kind::Mix)),
            ("Gasolina (Ana Remix)", Some(Kind::Remix)), ("YOASOBI - THE FIRST TAKE", Some(Kind::Live)), ("Creep (Official Video)", None), ("Creep Guitar Cover + Tabs", None),
            ("Creep (Karaoke Cover)", None), ("Discover", None), ("me rehúso remix (IA)", None), ("夜に駆ける 踊ってみた cover", None),
        ] {
            assert_eq!(kind(title), is, "{title}");
        }
    }
    #[test]
    fn a_name_inside_another_is_another_song() {
        let is = |title: &str, of: &str, who: &str| about(&song(1, title, "x", 1), of, who);
        assert!(is("Clocks / Love Me Again (Mashup) Coldplay vs John Newman", "Love Me Again", "John Newman"));
        assert!(is("LO QUE PASÓ PASÓ - Daddy Yankee (Pop Punk Cover)", "Lo Que Pasó, Pasó", "Daddy Yankee"));
        assert!(is("【歌ってみた】おつかれSUMMER by 花譜", "おつかれSUMMER", "HALCALI") && is("Creep cover", "Creep", "Radiohead"));
        assert!(!is("A little Love (Miyuri Remix - Fiona Fung)", "Little Love", "Golden Jang") && !is("Creepy Nights cover", "Creep", "Radiohead"));
    }
    #[test]
    fn only_what_is_of_the_song_and_has_been_heard() {
        let found = vec![song(1, "Creep (Cover)", "Ana", 90_000), song(2, "Creepy Nights cover", "Eva", 900_000), song(3, "Creep cover", "Leo", 40), song(4, "Creep cover en español", "Mar", 5_000_000)];
        let all = worth(found, "Creep", "Radiohead", false, 0.);
        assert_eq!(all.iter().map(|r| r.song.artist_names.as_str()).collect::<Vec<_>>(), ["Mar", "Ana"]);
        let mut long = song(1, "Creep cover", "Ana", 90_000);
        long.duration_ms = 3_600_000;
        assert!(worth(vec![long], "Creep", "Radiohead", false, 0.).is_empty());
    }
    #[test]
    fn they_go_far_from_their_song_and_not_twice() {
        let rare = |id: usize, of: &str, who: &str, at: f32| Rare { song: song(id, &format!("{of} cover"), who, 100_000 + id as u64), kind: Kind::Cover, of: of.into(), at, words: false };
        let found = vec![rare(1, "Uno", "Ana", 0.), rare(2, "Uno", "Eva", 0.), rare(3, "Dos", "Eva", 0.7), rare(4, "Tres", "Leo", 0.4)];
        let some = choose(found, &HashSet::new(), 2);
        assert_eq!(some.iter().map(|r| r.of.as_str()).collect::<Vec<_>>(), ["Dos", "Tres"]);
        let all: Vec<Track> = (0..8).map(|i| song(10 + i, "x", "y", 1)).collect();
        let out = mix(all, vec![song(1, "a", "b", 1), song(2, "c", "d", 1)]);
        let at: Vec<usize> = out.iter().enumerate().filter(|(_, t)| t.title != "x").map(|(i, _)| i).collect();
        assert!(out.len() == 10 && at[0] > 0 && at[1] - at[0] > 2, "{at:?}");
        assert_eq!(mix(Vec::new(), vec![song(1, "a", "b", 1)]).len(), 1);
    }
}
