//! How the words of a song are read, in Latin letters: under each line, for who listens in
//! a writing they can't read.
//!
//! Kana and hangul say how they sound. For the rest, NetEase's lyrics bring it for most
//! songs, syllable by syllable; here they're put back together in words.
use super::*;

/// A piece of a line: what sounds as it's written, a sign whose sound isn't known, a word in
/// Latin letters, or what separates.
#[derive(Clone, PartialEq, Debug)]
enum Unit {
    Kana(String, bool),
    Sign,
    Latin(String),
    Stop,
}
fn hira(c: char) -> char {
    if ('ァ'..='ヶ').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap_or(c) } else { c }
}
fn units(line: &str) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let all: Vec<char> = line.chars().collect();
    let mut twice = false;
    for &c in &all {
        let foreign = ('ァ'..='ヶ').contains(&c);
        match hira(c) {
            'っ' => twice = true,
            'ー' | '～' | '〜' => {
                if let Some(Unit::Kana(s, _)) = out.last_mut() {
                    s.push('-');
                }
            }
            k @ ('ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ょ') if matches!(out.last(), Some(Unit::Kana(s, _)) if s.ends_with(['i', 'u', 'e', 'o']) && s.len() > 1) => {
                if let Some(Unit::Kana(s, _)) = out.last_mut() {
                    s.pop();
                    if matches!(k, 'ゃ' | 'ゅ' | 'ょ') && !s.ends_with("sh") && !s.ends_with("ch") && !s.ends_with('j') {
                        s.push('y');
                    }
                    s.push(match k { 'ゃ' | 'ぁ' => 'a', 'ゅ' | 'ぅ' => 'u', 'ょ' | 'ぉ' => 'o', 'ぃ' => 'i', _ => 'e' });
                }
            }
            k => {
                if let Some(sound) = rustify_core::same::kana(k) {
                    let mut s = String::new();
                    if std::mem::take(&mut twice) {
                        s.push(if sound.starts_with("ch") { 't' } else { sound.chars().next().unwrap_or('t') });
                    }
                    s.push_str(sound);
                    out.push(Unit::Kana(s, foreign));
                } else if c.is_ascii_alphanumeric() || c == '\'' || c == '’' || ('À'..='ɏ').contains(&c) {
                    match out.last_mut() {
                        Some(Unit::Latin(w)) => w.push(c),
                        _ => out.push(Unit::Latin(c.to_string())),
                    }
                } else if c.is_alphabetic() || c == '々' || c == '〆' {
                    out.push(Unit::Sign);
                } else if out.last().is_some_and(|u| *u != Unit::Stop) {
                    out.push(Unit::Stop);
                }
            }
        }
    }
    out
}
/// Long vowels, with their mark: "ra-men" is "rāmen".
fn long(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let mark = match out.chars().last() {
            Some('a') => 'ā',
            Some('i') => 'ī',
            Some('u') => 'ū',
            Some('e') => 'ē',
            Some('o') => 'ō',
            _ => '-',
        };
        match (c, mark) {
            ('-', '-') => (),
            ('-', m) => {
                out.pop();
                out.push(m);
            }
            _ => out.push(c),
        }
    }
    out
}
/// Whether a syllable is what that kana sounds like, as one or the other writes it.
fn sounds(kana: &str, heard: &str) -> bool {
    let plain = kana.replace('-', "");
    let heard: String = heard.chars().filter(|c| *c != '-').collect();
    // A long vowel may be written twice, or with its other letter.
    let drawn = kana.contains('-') && heard.starts_with(&plain) && heard[plain.len()..].chars().all(|c| "aiueo".contains(c));
    plain == heard
        || drawn
        || matches!((plain.as_str(), heard.as_str()), ("ha", "wa") | ("he", "e") | ("wo", "o") | ("o", "wo") | ("n", "m") | ("zu", "du" | "dzu") | ("ji", "di" | "zi") | ("shi", "si") | ("chi", "ti") | ("tsu", "tu") | ("fu", "hu") | ("vu", "bu"))
        || plain.strip_prefix("tch").is_some_and(|r| heard.strip_prefix("cch") == Some(r))
}
/// The syllables somebody wrote for a line, put together in its words. Where they don't
/// follow it, as they came.
fn joined(line: &str, heard: &str) -> String {
    let marks = |c: char| !c.is_alphanumeric() && c != '\'' && c != '’' && c != '-';
    let heard: Vec<String> = heard.split(|c: char| c.is_whitespace() || marks(c)).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let asked = units(line);
    // For each syllable, the piece it belongs to.
    fn fit(u: &[Unit], h: &[String], n: usize, out: &mut Vec<usize>, tries: &mut u32) -> bool {
        *tries += 1;
        if *tries > 20_000 {
            return false;
        }
        let Some(first) = u.first() else { return h.is_empty() };
        let kept = out.len();
        let take = |k: usize, out: &mut Vec<usize>, tries: &mut u32| {
            out.extend(std::iter::repeat_n(n, k));
            let ok = fit(&u[1..], &h[k..], n + 1, out, tries);
            if !ok {
                out.truncate(kept);
            }
            ok
        };
        match first {
            Unit::Stop => take(0, out, tries),
            Unit::Kana(s, _) => h.first().is_some_and(|h| sounds(s, h)) && take(1, out, tries),
            Unit::Latin(w) => {
                let mut all = String::new();
                let want: String = w.to_lowercase();
                (0..h.len().min(12)).any(|k| {
                    all.push_str(&h[k]);
                    all == want && take(k + 1, out, tries)
                })
            }
            // A sign has up to five syllables, most of them two; and may share the one before.
            Unit::Sign => [2, 1, 3, 4, 5, 0].into_iter().any(|k| k <= h.len() && take(k, out, tries)),
        }
    }
    let mut of = Vec::new();
    if asked.is_empty() || !fit(&asked, &heard, 0, &mut of, &mut 0) {
        return heard.join(" ");
    }
    let mut out = String::new();
    let mut last: Option<usize> = None;
    for (s, &n) in heard.iter().zip(&of) {
        if let Some(m) = last.filter(|m| *m != n) {
            let stop = asked[m + 1..n].contains(&Unit::Stop);
            if stop || apart(&asked[n - 1], &asked[n]) {
                out.push(' ');
            }
        }
        match &asked[n] {
            // As the line has it, capitals and all.
            Unit::Latin(w) => {
                if last != Some(n) {
                    out.push_str(w);
                }
            }
            Unit::Kana(k, _) if k.contains('-') && s.contains('-') => out.push_str(&long(s)),
            _ => out.push_str(s),
        }
        last = Some(n);
    }
    out
}
/// Whether a word ends between two pieces: where the writing changes, except into the kana
/// that ends a word begun with signs.
fn apart(a: &Unit, b: &Unit) -> bool {
    match (a, b) {
        (Unit::Kana(..), Unit::Sign) => true,
        (Unit::Sign, Unit::Kana(_, foreign)) => *foreign,
        (Unit::Kana(_, x), Unit::Kana(_, y)) => x != y,
        (Unit::Sign, Unit::Sign) => false,
        _ => true,
    }
}
/// What kana and hangul say by themselves. Nothing if there is any other sign.
fn alone(line: &str) -> Option<String> {
    if line.chars().any(|c| ('가'..='힣').contains(&c)) {
        return Some(korean(line));
    }
    let u = units(line);
    if u.contains(&Unit::Sign) || !u.iter().any(|u| matches!(u, Unit::Kana(..))) {
        return None;
    }
    let mut out = String::new();
    for (n, x) in u.iter().enumerate() {
        if n > 0 && *x != Unit::Stop && apart(&u[n - 1], x) {
            out.push(' ');
        }
        match x {
            Unit::Kana(s, _) => out.push_str(&long(s)),
            Unit::Latin(w) => out.push_str(w),
            _ => (),
        }
    }
    Some(out.trim().to_owned())
}
/// Korean as it's officially written in Latin letters, joining the end of a syllable to the
/// vowel that follows.
fn korean(line: &str) -> String {
    const FIRST: [&str; 19] = ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"];
    const MIDDLE: [&str; 21] = ["a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu", "ui", "i"];
    const LAST: [&str; 28] = ["", "k", "k", "k", "n", "n", "n", "t", "l", "k", "m", "l", "l", "l", "p", "l", "m", "p", "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t"];
    // The same ends, before a vowel.
    const JOIN: [&str; 28] = ["", "g", "kk", "ks", "n", "nj", "n", "d", "r", "lg", "lm", "lb", "ls", "lt", "lp", "r", "m", "b", "ps", "s", "ss", "ng", "j", "ch", "k", "t", "p", ""];
    let parts = |c: char| ('가'..='힣').contains(&c).then(|| {
        let n = c as usize - '가' as usize;
        (n / 588, n / 28 % 21, n % 28)
    });
    let all: Vec<char> = line.chars().collect();
    let mut out = String::new();
    for (i, &c) in all.iter().enumerate() {
        let Some((a, b, z)) = parts(c) else {
            out.push(c);
            continue;
        };
        out.push_str(if FIRST[a] == "r" && out.ends_with('l') { "l" } else { FIRST[a] });
        out.push_str(MIDDLE[b]);
        let next = all.get(i + 1).and_then(|c| parts(*c)).map(|p| p.0);
        out.push_str(match next {
            Some(11) => JOIN[z],
            // Before a nasal, the end is too: "감사합니다", "gamsahamnida".
            Some(2 | 6) => match LAST[z] { "k" => "ng", "t" => "n", "p" => "m", l => l },
            _ => LAST[z],
        });
    }
    out
}
fn foreign(line: &str) -> bool {
    line.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '가'..='힣'))
}

/// The reading of each line that needs one, by its words.
pub(super) async fn of(t: Option<&Track>, l: &lyrics::Lyrics) -> HashMap<String, String> {
    let lines: HashSet<&str> = l.lines.iter().map(|l| l.words.trim()).filter(|w| foreign(w)).collect();
    let mut out: HashMap<String, String> = lines.iter().filter_map(|w| Some((w.to_string(), alone(w)?))).collect();
    let (Some(t), true) = (t, out.len() < lines.len()) else { return out };
    for (gap, id) in super::netease_songs(t).await.into_iter().take(4) {
        let Some(v) = super::netease_words(id).await else { continue };
        let text = |k: &str| v[k]["lyric"].as_str().filter(|t| !t.trim().is_empty());
        let Some(read) = text("romalrc").map(super::parse_lrc).filter(|r| r.iter().filter(|l| !l.words.is_empty()).count() > 2) else { continue };
        let theirs = text("lrc").map(super::parse_lrc).unwrap_or_default();
        let near = |of: &[lyrics::LyricLine], ms: u64, most: u64| {
            of.iter().filter(|l| !l.words.is_empty()).min_by_key(|l| l.start_ms.abs_diff(ms)).filter(|l| l.start_ms.abs_diff(ms) <= most).map(|l| l.words.clone())
        };
        let same = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let known: HashMap<String, String> = theirs.iter().filter_map(|l| Some((same(&l.words), near(&read, l.start_ms, 60)?))).collect();
        for line in &l.lines {
            let w = line.words.trim();
            if !foreign(w) {
                continue;
            }
            // By its words, or when it's sung if it's the same cut and it's cut the same way.
            let heard = known.get(&same(w)).cloned().or_else(|| {
                let there = near(&theirs, line.start_ms, 700).filter(|_| gap <= 2500 && l.sync_type != "UNSYNCED")?;
                let alike = same(&there).chars().filter(|c| w.contains(*c)).count() * 5 >= same(w).chars().count() * 4;
                (alike && same(&there).chars().count() <= same(w).chars().count() + 1).then(|| near(&read, line.start_ms, 700)).flatten()
            });
            if let Some(heard) = heard {
                out.insert(w.to_owned(), joined(w, &heard));
            }
        }
        if out.len() >= lines.len() {
            break;
        }
    }
    out
}

#[test]
fn syllables_become_words() {
    let j = joined;
    assert_eq!(j("沈むように溶けてゆくように", "shi zu mu yo u ni to ke te yu ku yo u ni"), "shizumuyouni toketeyukuyouni");
    assert_eq!(j("「さよなら」だけだった", "「sa yo na ra」da ke da tta"), "sayonara dakedatta");
    assert_eq!(j("フェンス越しに重なっていた", "fe n su go shi ni ka sa na tte i ta"), "fensu goshini kasanatteita");
    assert_eq!(j("Baby 君は", "ba by ki mi wa"), "Baby kimiwa");
    // What doesn't follow the line stays as it came.
    assert_eq!(j("ああ", "ki mi"), "ki mi");
    assert_eq!(alone("ゆらゆら ラーメン"), Some("yurayura rāmen".into()));
    assert_eq!(alone("ちょっとまって Go!"), Some("chottomatte Go".into()));
    assert_eq!((alone("夜に"), alone("Hello")), (None, None));
    assert_eq!(alone("감사합니다 사랑을"), Some("gamsahamnida sarangeul".into()));
}
