//! Tells whether two songs are the same recording, however each service writes them:
//! "Canción - Remastered 2011" and "Artista - Canción (Official Video)" are one, and
//! "Canción (Live)" is another.
use crate::catalog::Track;

/// Lowercase letters and digits, without accents.
pub fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).flat_map(plain).filter(|c| c.is_alphanumeric()).collect()
}
fn plain(c: char) -> impl Iterator<Item = char> {
    let s = match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'é' | 'è' | 'ë' | 'ê' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'í' | 'ì' | 'ï' | 'î' | 'ī' | 'į' | 'ı' => "i",
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' | 'ō' | 'ő' => "o",
        'ú' | 'ù' | 'ü' | 'û' | 'ū' | 'ů' | 'ű' => "u",
        'ñ' | 'ń' | 'ň' => "n",
        'ç' | 'ć' | 'č' => "c",
        'ś' | 'š' | 'ş' | 'ș' => "s",
        'ź' | 'ż' | 'ž' => "z",
        'ý' | 'ÿ' => "y",
        'ł' => "l",
        'ř' => "r",
        'ť' | 'ț' | 'ţ' => "t",
        'ď' | 'đ' => "d",
        'ğ' => "g",
        'ё' => "е",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        '&' => "and",
        // Accents on their own, after a letter.
        '\u{300}'..='\u{36f}' => "",
        _ => return Out::One(Some(c)),
    };
    Out::Text(s.chars())
}
enum Out {
    One(Option<char>),
    Text(std::str::Chars<'static>),
}
impl Iterator for Out {
    type Item = char;
    fn next(&mut self) -> Option<char> {
        match self {
            Self::One(c) => c.take(),
            Self::Text(t) => t.next(),
        }
    }
}
const KANA: &str = "あa いi うu えe おo かka きki くku けke こko がga ぎgi ぐgu げge ごgo さsa しshi すsu せse そso ざza じji ずzu ぜze ぞzo たta ちchi つtsu てte とto だda ぢji づzu でde どdo なna にni ぬnu ねne のno はha ひhi ふfu へhe ほho ばba びbi ぶbu べbe ぼbo ぱpa ぴpi ぷpu ぺpe ぽpo まma みmi むmu めme もmo やya ゆyu よyo らra りri るru れre ろro わwa をo んn ゔvu ぁa ぃi ぅu ぇe ぉo";
/// How a kana of hiragana sounds.
pub fn kana(c: char) -> Option<&'static str> {
    KANA.split(' ').find_map(|k| k.strip_prefix(c))
}
/// What was typed with the words that can be Japanese in its own letters: "yuru yuru samba"
/// is "ゆるゆるsamba". Nothing if no word can.
pub fn in_kana(text: &str) -> Option<String> {
    let word = |w: &str| -> Option<String> {
        let mut out = String::new();
        let mut rest = w;
        while !rest.is_empty() {
            let (c, next) = (rest.as_bytes()[0], rest.as_bytes().get(1).copied());
            if Some(c) == next && !b"aeioun".contains(&c) {
                out.push('っ');
                rest = &rest[1..];
                continue;
            }
            // "kya" and "sha" are "きゃ" and "しゃ".
            let small = |v: u8| match v {
                b'a' => Some('ゃ'),
                b'u' => Some('ゅ'),
                b'o' => Some('ょ'),
                _ => None,
            };
            let two = match rest.as_bytes() {
                [b's', b'h', v, ..] => small(*v).map(|s| ('し', s, 3)),
                [b'c', b'h', v, ..] => small(*v).map(|s| ('ち', s, 3)),
                [b'j', v, ..] => small(*v).map(|s| ('じ', s, 2)),
                [a, b'y', v, ..] if !b"aeiouy".contains(a) => {
                    let i = KANA.split(' ').find(|k| k.chars().skip(1).eq([*a as char, 'i'])).and_then(|k| k.chars().next());
                    i.zip(small(*v)).map(|(i, s)| (i, s, 3))
                }
                _ => None,
            };
            if let Some((a, b, n)) = two {
                out.extend([a, b]);
                rest = &rest[n..];
                continue;
            }
            let (kana, n) = (1..=3).rev().filter_map(|n| rest.get(..n)).find_map(|s| Some((KANA.split(' ').find(|k| k.chars().skip(1).eq(s.chars()))?.chars().next()?, s.len())))?;
            out.push(kana);
            rest = &rest[n..];
        }
        Some(out)
    };
    let low = text.to_lowercase();
    if !low.is_ascii() {
        return None;
    }
    let mut any = false;
    let mut out = String::new();
    for w in low.split_whitespace() {
        match word(w).filter(|_| w.len() > 2) {
            Some(k) => {
                any = true;
                out.push_str(&k);
            }
            None => {
                out.push_str(w);
                out.push(' ');
            }
        }
    }
    any.then(|| out.trim_end().to_owned())
}
/// How a name is read in Latin letters, so that "ゆるゆるSAMBA" and "yuruyuru samba" are the
/// same. Only for kana; other writings stay as they are.
pub fn reading(text: &str) -> String {
    let mut out = String::new();
    let mut twice = false;
    for c in text.chars() {
        // Katakana is hiragana, 0x60 further.
        let c = if ('ァ'..='ヴ').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap_or(c) } else { c };
        let small = match c {
            'ゃ' => "a",
            'ゅ' => "u",
            'ょ' => "o",
            'ぁ' => "a",
            'ぃ' => "i",
            'ぇ' => "e",
            'ぉ' => "o",
            _ => "",
        };
        if c == 'っ' {
            twice = true;
        } else if c == 'ー' {
        } else if !small.is_empty() && out.ends_with(['i', 'u', 'e']) {
            // "し" and "ゃ" are "sha"; "き" and "ゃ", "kya"; "ふ" and "ぁ", "fa".
            let y = c == 'ゃ' || c == 'ゅ' || c == 'ょ';
            out.pop();
            if y && !out.ends_with("sh") && !out.ends_with("ch") && !out.ends_with('j') {
                out.push('y');
            }
            out.push_str(small);
        } else if let Some(sound) = kana(c) {
            if std::mem::take(&mut twice) {
                out.push_str(&sound[..1]);
            }
            out.push_str(sound);
        } else {
            twice = false;
            out.push(c);
        }
    }
    // A long vowel is written in many ways.
    let mut plain = fold(&out).replace("ou", "o");
    for v in ["aa", "ii", "uu", "ee", "oo"] {
        while plain.contains(v) {
            plain = plain.replace(v, &v[..1]);
        }
    }
    plain
}
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\'' | '’' | '&'))
        .map(fold)
        .filter(|w| !w.is_empty())
        .collect()
}

enum Part {
    /// It says nothing about the recording: "Official Video", "2011 Remaster".
    Noise,
    /// Who else is on it.
    Guests(Vec<String>),
    /// Another recording of the song, by its kind.
    Version(String),
    Name,
}
fn part(text: &str) -> Part {
    const NOISE: &[&str] = &[
        "official", "oficial", "video", "videoclip", "clip", "audio", "lyric", "lyrics", "letra", "letras", "visualizer",
        "visualiser", "hd", "hq", "4k", "uhd", "remaster", "remastered", "remasterizado", "remasterizada", "explicit", "clean",
        "mono", "stereo", "original", "mv", "topic", "deluxe", "bonus", "premiere", "music", "musical", "version", "album",
        "single", "mix", "track", "digital", "color", "coded", "sub", "subtitulada", "espanol", "with", "con", "en", "the", "in",
        "anniversary", "edition", "th", "full", "new", "nuevo", "main", "performance", "upgrade",
    ];
    // Only words that give one of these away make the part noise.
    const TELLS: &[&str] = &[
        "official", "oficial", "video", "videoclip", "audio", "lyric", "lyrics", "letra", "letras", "visualizer", "visualiser",
        "hd", "hq", "4k", "uhd", "remaster", "remastered", "remasterizado", "remasterizada", "explicit", "clean", "mono",
        "stereo", "original", "mv", "topic", "deluxe", "bonus", "album", "single",
    ];
    const VERSIONS: &[(&str, &str)] = &[
        ("live", "live"), ("vivo", "live"), ("directo", "live"), ("concierto", "live"), ("concert", "live"),
        ("unplugged", "acoustic"), ("acoustic", "acoustic"), ("acustico", "acoustic"), ("acustica", "acoustic"),
        ("instrumental", "instrumental"), ("karaoke", "karaoke"), ("cover", "cover"), ("demo", "demo"),
        ("sped", "fast"), ("nightcore", "fast"), ("slowed", "slow"), ("reverb", "slow"), ("extended", "extended"),
        ("orchestral", "orchestral"), ("sinfonico", "orchestral"), ("piano", "piano"), ("8d", "8d"), ("reprise", "reprise"),
        ("edit", "edit"), ("mashup", "mashup"), ("acapella", "acapella"), ("cappella", "acapella"),
        ("inst", "instrumental"), ("size", "short"), ("short", "short"),
    ];
    let w = words(text);
    let Some(first) = w.first() else { return Part::Noise };
    if matches!(first.as_str(), "feat" | "ft" | "featuring" | "with" | "con" | "prod") && w.len() > 1 {
        let rest = text.trim_start().split_once(char::is_whitespace).map_or("", |(_, r)| r);
        return Part::Guests(if first == "prod" { Vec::new() } else { names(rest) });
    }
    if w.iter().any(|w| w == "remix" || w == "rmx" || w == "bootleg") {
        let mut by: Vec<&str> = w.iter().map(String::as_str).filter(|w| !matches!(*w, "remix" | "rmx" | "official")).collect();
        by.sort_unstable();
        return Part::Version(format!("remix {}", by.concat()));
    }
    // Where it was heard: "From "Frozen"".
    if first == "from" && w.len() > 1 {
        return Part::Noise;
    }
    if w.len() <= 3 && w.iter().any(|w| w == "vocal" || w == "vocals") && matches!(first.as_str(), "off" | "without" | "no") {
        return Part::Version("instrumental".into());
    }
    if let Some((_, kind)) = VERSIONS.iter().find(|(word, _)| w.iter().any(|w| w == word)) {
        return Part::Version((*kind).into());
    }
    let year = |w: &String| w.len() <= 4 && w.bytes().all(|b| b.is_ascii_digit());
    if w.iter().any(|w| TELLS.contains(&w.as_str())) && w.iter().all(|w| NOISE.contains(&w.as_str()) || year(w)) {
        return Part::Noise;
    }
    Part::Name
}
/// A character and who sings for them, "Name (CV. Singer)": either may be the one credited.
fn voiced(name: &str) -> Vec<&str> {
    let at = name.char_indices().find(|(i, c)| {
        matches!(c, '(' | '（' | '[')
            && name[i + c.len_utf8()..].trim_start().get(..2).is_some_and(|s| s.eq_ignore_ascii_case("cv"))
    });
    let Some((i, c)) = at else { return vec![name] };
    let singer = name[i + c.len_utf8()..].trim_start()[2..].trim_start_matches(['.', ':', '：', ' ']);
    vec![&name[..i], singer.trim_end_matches([')', '）', ']', ' '])]
}
/// The names in a line of artists.
fn names(line: &str) -> Vec<String> {
    let mut rest = line.replace(" and ", ",").replace(" y ", ",").replace(" x ", ",").replace(" X ", ",");
    for sep in [" feat. ", " ft. ", " Feat. ", " Ft. ", " feat ", " ft "] {
        rest = rest.replace(sep, ",");
    }
    rest.split([',', '&', ';', '/', '•', '·', '+']).flat_map(voiced).map(artist).filter(|n| !n.is_empty()).collect()
}
/// An artist's name, or that of their channel: "Maná Oficial" and "QueenVEVO" are Maná and Queen.
fn artist(name: &str) -> String {
    let n = name.trim();
    let mut n = n.strip_suffix("- Topic").unwrap_or(n).trim_end();
    while let Some((before, last)) = n.rsplit_once(char::is_whitespace) {
        if before.trim().is_empty() || !matches!(fold(last).as_str(), "official" | "oficial" | "channel" | "canal" | "vevo" | "公式" | "公式チャンネル") {
            break;
        }
        n = before.trim_end();
    }
    let f = fold(n);
    match f.strip_suffix("vevo") {
        Some(short) if !short.is_empty() => short.to_owned(),
        _ => f,
    }
}
/// The artists of a song, first the main one.
pub fn artists(t: &Track) -> Vec<String> {
    if t.artists.is_empty() {
        names(&t.artist_names)
    } else {
        t.artists.iter().flat_map(|a| voiced(&a.name)).map(artist).filter(|n| !n.is_empty()).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alias {
    pub shown: String,
    pub name: String,
}
/// Whether it's written in letters other than the Latin ones; nothing if it has no letters.
fn foreign(text: &str) -> Option<bool> {
    let mut letters = text.chars().filter(|c| c.is_alphabetic()).peekable();
    letters.peek()?;
    Some(letters.any(|c| c as u32 >= 0x370 && !(0x1e00..0x2000).contains(&(c as u32))))
}

/// A title taken apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Title {
    /// The song's name as people say it.
    pub shown: String,
    pub name: String,
    /// The same name in the other alphabet, when both are written: "うっせぇわ - Usseewa".
    pub alias: Option<Alias>,
    pub versions: Vec<String>,
    guests: Vec<String>,
}
impl Title {
    pub fn new(title: &str) -> Self {
        let mut out = Self::default();
        let mut shown = String::new();
        let mut pieces: Vec<String> = Vec::new();
        let mut take = |text: &str, open: &str, close: &str| match part(text) {
            Part::Noise if !shown.trim().is_empty() => (),
            Part::Guests(g) if !shown.trim().is_empty() => out.guests.extend(g),
            Part::Version(v) if !shown.trim().is_empty() => out.versions.push(v),
            _ => {
                shown.push_str(open);
                shown.push_str(text);
                shown.push_str(close);
                pieces.push(text.trim().to_owned());
            }
        };
        // Brackets first, then what follows a dash or an unbracketed "feat.".
        let mut rest = title;
        while !rest.is_empty() {
            let (plain, next) = match rest.find(['(', '[', '【']) {
                Some(i) => rest.split_at(i),
                None => (rest, ""),
            };
            for (i, piece) in dashes(plain).into_iter().enumerate() {
                take(piece, if i > 0 { " - " } else { "" }, "");
            }
            let Some(open) = next.chars().next() else { break };
            let close = match open {
                '(' => ')',
                '[' => ']',
                _ => '】',
            };
            let inside = &next[open.len_utf8()..];
            let (inside, after) = inside.split_once(close).unwrap_or((inside, ""));
            take(inside, "(", ")");
            rest = after;
        }
        out.versions.sort();
        out.versions.dedup();
        out.name = fold(&shown);
        out.shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        // The original writing is the name, and its Latin one the alias.
        let (own, latin): (Vec<&String>, Vec<&String>) = pieces.iter().filter(|p| foreign(p).is_some()).partition(|p| foreign(p) == Some(true));
        if let ([own], [latin]) = (&own[..], &latin[..]) {
            let (name, alias) = (fold(own), fold(latin));
            if !name.is_empty() && !alias.is_empty() && !own.chars().any(|c| c.is_ascii_digit()) && !latin.chars().any(|c| c.is_ascii_digit()) {
                out.name = name;
                out.shown = own.to_string();
                out.alias = Some(Alias { shown: latin.to_string(), name: alias });
            }
        }
        if out.name.is_empty() {
            out.name = title.trim().to_lowercase();
            out.shown = title.trim().to_owned();
        }
        out
    }
    /// Every way it's written.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.name.as_str()).chain(self.alias.iter().map(|a| a.name.as_str()))
    }
    pub fn called_like(&self, other: &Self) -> bool {
        self.names().any(|a| other.names().any(|b| a == b))
    }
}
fn dashes(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for piece in text.split(" - ").flat_map(|p| p.split(" – ")).flat_map(|p| p.split(" | ")).flat_map(|p| p.split(" / ")).flat_map(|p| p.split(" ／ ")) {
        // "Song feat. Someone" without brackets.
        let low = piece.to_ascii_lowercase();
        let cut = [" feat. ", " ft. ", " featuring ", " feat ", " ft "].iter().filter_map(|m| low.find(m)).min();
        match cut {
            Some(i) if i > 0 => {
                out.push(&piece[..i]);
                out.push(piece[i..].trim_start());
            }
            _ => out.push(piece),
        }
    }
    out
}

/// A song ready to be compared.
#[derive(Clone, Debug)]
pub struct Song {
    pub title: Title,
    pub artists: Vec<String>,
    pub length: u64,
}
impl Song {
    pub fn new(t: &Track) -> Self {
        let mut artists = artists(t);
        // "YOASOBI「アイドル」 Official Music Video": the name is what's in the corners.
        let quoted = quoted(&t.title, &artists);
        let mut title = quoted.as_deref().unwrap_or(t.title.as_str());
        // "【Ado】Song" and "[MV] Song".
        while let Some((inside, after)) = title.trim_start().strip_prefix('【').and_then(|r| r.split_once('】')).or_else(|| title.trim_start().strip_prefix('[')?.split_once(']')) {
            let credit = names(inside).iter().any(|n| artists.iter().any(|a| alike(a, n)));
            if after.trim().is_empty() || !(credit || matches!(part(inside), Part::Noise)) {
                break;
            }
            title = after;
        }
        // "Song / Artist", as Japanese uploads say it.
        if let Some((name, credit)) = title.rsplit_once(" / ").or_else(|| title.rsplit_once(" ／ ")) {
            if !name.trim().is_empty() && names(credit).first().is_some_and(|n| artists.iter().any(|a| alike(a, n))) {
                title = name;
            }
        }
        // A channel's own upload names the artist in the title: "Artist - Title".
        if let Some((credit, name)) = title.split_once(" - ").or_else(|| title.split_once(" – ")) {
            let by = names(credit);
            if !name.trim().is_empty() && by.iter().any(|n| artists.iter().any(|a| alike(a, n))) {
                title = name;
                artists.extend(by);
            }
        }
        let title = Title::new(title);
        for g in &title.guests {
            if !artists.contains(g) {
                artists.push(g.clone());
            }
        }
        Self { title, artists, length: t.duration_ms }
    }
    /// The song as it's credited, and then as its title may credit it: an upload of someone
    /// else says "Artist - Song", "Song / Artist" or the like.
    pub fn readings(t: &Track) -> Vec<Self> {
        let first = Self::new(t);
        let mut out = vec![first];
        for sep in [" - ", " – ", " | ", " / ", " ／ "] {
            let Some((a, b)) = t.title.split_once(sep) else { continue };
            for (by, name) in [(a, b), (b, a)] {
                let by = by.split(['(', '[', '【', '|']).next().unwrap_or("").trim();
                if names(by).is_empty() || matches!(part(by), Part::Noise | Part::Version(_)) || fold(name).is_empty() {
                    continue;
                }
                let read = Self::new(&Track { title: name.trim().to_owned(), artist_names: by.to_owned(), artists: Vec::new(), duration_ms: t.duration_ms, ..Default::default() });
                if !out.iter().any(|s| s.title == read.title && s.artists == read.artists) {
                    out.push(read);
                }
            }
        }
        out
    }
    pub fn same(&self, other: &Self) -> bool {
        if self.length == 0 || other.length == 0 {
            return false;
        }
        let gap = self.length.abs_diff(other.length);
        let (a, b) = (&self.title, &other.title);
        if gap > 4500 {
            return false;
        }
        let exact = a.called_like(b);
        if gap > if exact { 4500 } else { 2500 } || !(exact || close(&a.name, &b.name)) {
            return false;
        }
        // Only one of the services writes "Radio Edit"; the length tells.
        let kinds = |t: &Title| t.versions.iter().filter(|v| gap > 2000 || *v != "edit").cloned().collect::<Vec<_>>();
        kinds(a) == kinds(b)
            && (self.artists.iter().any(|x| other.artists.iter().any(|y| alike(x, y)))
                || exact && gap <= 1500 && self.in_another_alphabet(other))
    }
    /// "宝鐘マリン" and "Houshou Marine": no letters in common to compare. The same name written
    /// in Japanese or the like, to the second, by as many people, is taken as the same song.
    /// Of a whole cast, each service credits as many as it likes.
    fn in_another_alphabet(&self, other: &Self) -> bool {
        let written = |t: &Title| t.alias.is_some() || foreign(&t.name) == Some(true);
        let (n, m) = (self.artists.len(), other.artists.len());
        (written(&self.title) || written(&other.title))
            && (n == m || n.min(m) >= 4)
            && matches!((self.artists.first().and_then(|a| foreign(a)), other.artists.first().and_then(|a| foreign(a))), (Some(a), Some(b)) if a != b)
    }
    /// The song by name, version and main artist, the same on either service.
    pub fn key(&self) -> String {
        let by = self.artists.first().map_or("", String::as_str);
        let kinds: String = self.title.versions.iter().map(|v| format!("|{v}")).collect();
        format!("{by}|{}{kinds}", self.title.name)
    }
}
/// The name between corners in a title, when what's around it is the artist or says nothing.
fn quoted(title: &str, artists: &[String]) -> Option<String> {
    let at = title.find(['「', '『'])?;
    let close = if title[at..].starts_with('「') { '」' } else { '』' };
    let (before, rest) = title.split_at(at);
    let (inside, after) = rest[close.len_utf8()..].split_once(close)?;
    let nothing = |s: &str| fold(s).is_empty() || matches!(part(s), Part::Noise);
    let credit = |s: &str| {
        let s = s.trim().trim_end_matches(['-', '–', '/', '／', ' ']);
        names(s).iter().any(|n| artists.iter().any(|a| alike(a, n))) || artists.iter().any(|a| a.chars().count() > 1 && fold(s).starts_with(a.as_str()))
    };
    (!fold(inside).is_empty() && (nothing(before) || credit(before))).then(|| format!("{} ({})", inside.trim(), after.trim()))
}
pub fn same_recording(a: &Track, b: &Track) -> bool {
    // Most pairs differ in length: no need to read their titles.
    a.duration_ms.abs_diff(b.duration_ms) <= 4500 && Song::new(a).same(&Song::new(b))
}
pub fn key(t: &Track) -> String {
    Song::new(t).key()
}
/// "米津玄師 Kenshi Yonezu" is Kenshi Yonezu, and "The Beatles" are Beatles.
fn alike(a: &str, b: &str) -> bool {
    let bare = |s: &str| s.strip_prefix("the").filter(|r| r.len() > 2).unwrap_or(s).to_owned();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (a, b) = (bare(a), bare(b));
    let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    a == b || short.len() >= 6 && !long.is_ascii() && long.contains(short.as_str()) || close(&a, &b)
}
/// The same but for a letter or two in ten or more.
fn close(a: &str, b: &str) -> bool {
    // Most aren't alike at all, and long lists ask this millions of times.
    if a == b {
        return true;
    }
    if a.len().max(b.len()) < 10 || a.len().abs_diff(b.len()) > 8 {
        return false;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let long = a.len().max(b.len());
    let room = match long {
        0..=9 => 0,
        10..=19 => 1,
        _ => 2,
    };
    if room == 0 || a.len().abs_diff(b.len()) > room {
        return a == b;
    }
    // "Part 1" and "Part 2" are a letter apart too.
    let digits = |s: &[char]| s.iter().filter(|c| c.is_numeric()).collect::<String>();
    if digits(&a) != digits(&b) {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let cost = (before + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            before = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    row[b.len()] <= room
}

#[cfg(test)]
mod tests {
    use super::*;
    fn song(title: &str, by: &str, secs: u64) -> Track {
        Track { title: title.into(), artist_names: by.into(), duration_ms: secs * 1000, ..Default::default() }
    }
    #[test]
    fn same_song_written_differently() {
        for (a, b) in [
            (("Get Lucky (feat. Pharrell Williams)", "Daft Punk, Pharrell Williams"), ("Get Lucky", "Daft Punk")),
            (("Bohemian Rhapsody - Remastered 2011", "Queen"), ("Bohemian Rhapsody", "Queen")),
            (("Rayando el Sol", "Maná"), ("Maná - Rayando El Sol (Video Oficial)", "Mana")),
            (("Come Together - 2019 Mix", "The Beatles"), ("Come Together (2019 Mix)", "Beatles")),
            (("Señorita", "Shawn Mendes, Camila Cabello"), ("Senorita", "Camila Cabello & Shawn Mendes")),
            (("Lemon", "Kenshi Yonezu"), ("Lemon", "米津玄師 Kenshi Yonezu")),
            (("Blinding Lights", "The Weeknd"), ("The Weeknd - Blinding Lights (Official Audio)", "TheWeekndVEVO")),
            (("Rock & Roll", "Ana"), ("Rock and Roll [HD]", "Ana - Topic")),
            (("Satisfaction (I Can't Get No)", "X Ambassadors"), ("Satisfaction (I Can’t Get No)", "X Ambassadors")),
            (("うっせぇわ - Usseewa", "Ado"), ("うっせぇわ", "Ado")),
            (("うっせぇわ - Usseewa", "Ado"), ("【Ado】うっせぇわ", "Ado")),
            (("ひゅるりらぱっぱ - HYURURIRAPAPPA", "tuki."), ("Hyururirapappa", "tuki.")),
            (("踊", "Ado"), ("[MV] 踊 / Ado", "Ado")),
            (("Closer ft. Halsey", "The Chainsmokers"), ("Closer", "The Chainsmokers, Halsey")),
        ] {
            assert!(same_recording(&song(a.0, a.1, 200), &song(b.0, b.1, 202)), "{a:?} {b:?}\n{:?}\n{:?}", Song::new(&song(a.0, a.1, 1)), Song::new(&song(b.0, b.1, 1)));
        }
    }
    #[test]
    fn a_character_and_their_singer_are_the_same_artist() {
        let by = |a: &str| song("Brave Song", a, 240);
        assert!(same_recording(&by("Yui (CV. Aki Toyosaki)"), &by("Aki Toyosaki")));
        assert!(same_recording(&by("結衣（CV：豊崎愛生）"), &by("豊崎愛生")));
        assert!(same_recording(&by("Yui (CV Aki Toyosaki), Mio (CV Yoko Hikasa)"), &by("Yui")));
        assert!(!same_recording(&by("Yui (CV. Aki Toyosaki)"), &by("Yoko Hikasa")));
    }
    #[test]
    fn an_artist_written_in_another_alphabet() {
        for (a, b) in [
            (("幽霊船戦 - Dead Ma’am’s Chest", "Houshou Marine"), ("幽霊船戦", "宝鐘マリン")),
            (("リアライズ - Realize", "Hiiragi Magnetite"), ("Realize", "柊マグネタイト")),
        ] {
            assert!(same_recording(&song(a.0, a.1, 264), &song(b.0, b.1, 264)), "{a:?} {b:?}");
            assert!(!same_recording(&song(a.0, a.1, 264), &song(b.0, b.1, 267)), "{a:?} {b:?} another length");
        }
        // A whole cast, of which one service names nine and the other four.
        let cast = "サイレンススズカ (CV. 高野麻里佳), イナリワン (CV. 井上遥乃), シンコウウインディ (CV. 高田憂希), ウマ娘 プリティーダービー";
        let names = "Silence Suzuka (CV: Marika Kohno), Inari One (CV: Haruno Inoue)";
        assert!(same_recording(&song("ゆるゆるSAMBA", cast, 192), &song("ゆるゆるSAMBA - YURUYURU SAMBA", names, 193)));
        assert!(!same_recording(&song("ゆるゆるSAMBA - Off Vocal", cast, 192), &song("ゆるゆるSAMBA - YURUYURU SAMBA", names, 193)));
        // A cover by a whole group is another recording, and Latin titles prove nothing.
        assert!(!same_recording(&song("幽霊船戦", "宝鐘マリン", 264), &song("幽霊船戦", "Vivid BAD SQUAD, Kobo", 264)));
        assert!(!same_recording(&song("Intro", "宝鐘マリン", 100), &song("Intro", "Someone", 100)));
    }
    #[test]
    fn uploads_that_say_it_all_in_the_title() {
        let any = |a: Track, b: Track| Song::readings(&a).iter().any(|x| x.same(&Song::new(&b)));
        for (title, by, name, artist) in [
            ("Queen - Bohemian Rhapsody (Lyrics)", "LyricSlayer", "Bohemian Rhapsody", "Queen"),
            ("Bohemian Rhapsody | Queen", "Some Channel", "Bohemian Rhapsody", "Queen"),
            ("アイドル / YOASOBI", "someone", "アイドル", "YOASOBI"),
            ("YOASOBI「アイドル」 Official Music Video", "Ayase / YOASOBI", "アイドル", "YOASOBI"),
            ("Rayando el Sol", "Maná Oficial", "Rayando el Sol", "Maná"),
        ] {
            assert!(any(song(title, by, 200), song(name, artist, 201)), "{title}");
            assert!(!any(song(title, by, 200), song(name, "Nadie", 201)), "{title}");
        }
    }
    #[test]
    fn other_recordings_stay_apart() {
        let base = song("Titanium", "David Guetta", 245);
        for (title, by, secs) in [
            ("Titanium (Live)", "David Guetta", 245),
            ("Titanium - Alesso Remix", "David Guetta", 245),
            ("Titanium (Acoustic)", "David Guetta", 245),
            ("Titanium (Sped Up)", "David Guetta", 244),
            ("Titanium", "Boyce Avenue", 245),
            ("Titanium", "David Guetta", 402),
            ("Titanic", "David Guetta", 245),
            ("Titanium (Karaoke Version)", "David Guetta", 245),
        ] {
            assert!(!same_recording(&base, &song(title, by, secs)), "{title} {by}");
        }
        assert!(!same_recording(&song("Titanium (Alesso Remix)", "David Guetta", 245), &song("Titanium (Nicky Romero Remix)", "David Guetta", 245)));
        assert!(!same_recording(&song("Symphony No. 5 Part 1", "Berlin", 245), &song("Symphony No. 5 Part 2", "Berlin", 245)));
        // An unknown length says nothing.
        assert!(!same_recording(&song("A", "B", 0), &song("A", "B", 0)));
    }
    #[test]
    fn kana_and_latin_letters_read_the_same() {
        assert_eq!(in_kana("Yuru yuru samba").as_deref(), Some("ゆるゆるsamba"));
        assert_eq!(in_kana("kyou shashin gakkou").as_deref(), Some("きょうしゃしんがっこう"));
        assert_eq!(in_kana("blinding lights"), None);
        assert_eq!(in_kana("canción"), None);
        for (a, b) in [("ゆるゆるSAMBA", "yuruyuru samba"), ("アイドル", "aidoru"), ("がっこう", "gakkou"), ("しゃべり", "Shaberi"), ("キャット", "kyatto"), ("スーパー", "suupaa"), ("ファン", "fan")] {
            assert_eq!(reading(a), reading(b), "{a}");
        }
    }
    #[test]
    fn titles_as_people_say_them() {
        for (title, shown) in [
            ("Blinding Lights (Official Video)", "Blinding Lights"),
            ("Bad Guy", "Bad Guy"),
            ("Live", "Live"),
            ("(Sittin' On) The Dock of the Bay", "(Sittin' On) The Dock of the Bay"),
            ("Love Story (Taylor’s Version)", "Love Story (Taylor’s Version)"),
            ("Numb [Official Music Video] [4K]", "Numb"),
            ("1999", "1999"),
        ] {
            assert_eq!(Title::new(title).shown, shown);
        }
        assert_eq!(key(&song("Get Lucky (feat. Pharrell)", "Daft Punk", 1)), key(&song("Get Lucky", "Daft Punk, Pharrell", 1)));
        assert_ne!(key(&song("Get Lucky", "Daft Punk", 1)), key(&song("Get Lucky (Live)", "Daft Punk", 1)));
    }
}
