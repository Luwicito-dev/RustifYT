//! What the DJ is told: songs of some kind, or something to do.
use super::*;

/// What songs were asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Asked {
    #[default]
    Anything,
    /// What was liked and hasn't been heard for long.
    Old,
    /// Artists never heard.
    New,
    /// The listener's own mix.
    Mix,
    /// Like the song that was playing, whose title it is.
    Like(String),
    /// Something that isn't like it.
    Other,
    Words(String),
}
/// Something to do now.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Next,
    Back,
    Pause,
    Go,
    Louder,
    Softer,
    /// What's playing.
    What,
    /// Why it is.
    Why,
    Love,
    /// Less of its artist.
    Less,
    /// What comes next.
    Ahead,
    /// From 0 to 100.
    Volume(u8),
    /// The music goes off in so many minutes.
    Sleep(u64),
    SleepSong,
    Awake,
    /// Downloads the song, or all of the set.
    Keep,
    KeepAll,
    /// The listener's own star, where it is now.
    Star,
    /// Makes a list of the set, called like that.
    Save(Option<String>),
    /// Looks for a song to put in the queue: next, or last.
    Queue(String, bool),
    /// One of the listener's lists, to play or to see.
    List(String, bool),
    /// One of the app's own places or tools: see `finder::order`.
    Open(usize),
}
/// Said whole, without accents or marks: es, en, de, pl, ru.
const ORDERS: &[(Order, &[&str])] = &[
    (Order::Next, &["siguiente", "la siguiente", "siguiente cancion", "pasa esta", "pasala", "saltala", "cambiala", "next", "next song", "skip", "skip this", "nachster titel", "uberspringen", "nastepny", "nastepna", "pomin", "следующая", "дальше"]),
    (Order::Back, &["anterior", "la anterior", "cancion anterior", "vuelve a la anterior", "previous", "previous song", "go back", "zuruck", "poprzedni", "poprzednia", "предыдущая", "назад"]),
    (Order::Pause, &["pausa", "para", "parala", "para la musica", "detente", "silencio", "pause", "stop", "stop the music", "anhalten", "zatrzymaj", "пауза", "стоп"]),
    (Order::Go, &["sigue", "continua", "dale", "dale play", "reanuda", "resume", "continue", "play", "go on", "weiter", "graj dalej", "продолжай", "играй"]),
    (Order::Louder, &["sube el volumen", "sube", "subele", "mas alto", "mas fuerte", "louder", "volume up", "turn it up", "lauter", "glosniej", "громче"]),
    (Order::Softer, &["baja el volumen", "baja", "bajale", "mas bajo", "softer", "quieter", "volume down", "turn it down", "leiser", "ciszej", "тише"]),
    (Order::What, &["que suena", "que esta sonando", "que cancion es", "que cancion es esta", "quien canta", "como se llama esta cancion", "whats playing", "what is playing", "what song is this", "who sings", "was lauft gerade", "was lauft", "co gra", "co teraz gra", "что играет", "что сейчас играет"]),
    (Order::Why, &["por que", "por que esta", "por que esta cancion", "por que la elegiste", "por que me pones esto", "why", "why this", "why this song", "warum", "warum dieser titel", "dlaczego", "dlaczego to", "почему", "почему эта"]),
    (Order::Love, &["me gusta", "me gusta esta", "me gusta esta cancion", "me encanta", "me encanta esta", "guardala", "guarda esta", "i like it", "i like this", "i love it", "i love this", "like this song", "save this", "gefallt mir", "podoba mi sie", "нравится", "мне нравится"]),
    (Order::Less, &["no me gusta", "no me gusta esta", "no me gusta esta cancion", "quitala", "quita esta", "menos de este artista", "menos de esto", "i dont like it", "i dont like this", "less of this", "less of this artist", "not this", "gefallt mir nicht", "nie podoba mi sie", "не нравится", "мне не нравится"]),
    (Order::Ahead, &["que sigue", "que viene", "que viene despues", "que viene ahora", "cual sigue", "whats next", "what is next", "whats coming", "was kommt", "was kommt als nachstes", "co dalej", "co bedzie dalej", "что дальше", "что будет дальше"]),
    (Order::SleepSong, &["apaga cuando acabe esta", "apaga cuando termine esta", "para cuando acabe esta", "para cuando termine esta cancion", "stop after this", "stop after this song", "nach diesem titel aufhoren", "zatrzymaj po tym utworze", "останови после этой"]),
    (Order::Awake, &["quita el temporizador", "cancela el temporizador", "no te apagues", "cancel the timer", "turn off the timer", "timer aus", "wylacz minutnik", "отмени таймер"]),
    (Order::Keep, &["descargala", "descarga esta", "descarga esta cancion", "bajame esta", "download this", "download this song", "download it", "lade das herunter", "lade diesen titel herunter", "pobierz to", "pobierz ten utwor", "скачай это", "скачай эту"]),
    (Order::KeepAll, &["descarga este set", "descarga todo", "descarga la cola", "descarga esto", "descargalas", "download this set", "download everything", "download the queue", "lade dieses set herunter", "lade alles herunter", "pobierz ten zestaw", "pobierz wszystko", "скачай этот сет", "скачай все", "скачай всё"]),
    (Order::Star, &["pon mi estrella aqui", "pon la estrella aqui", "marca este momento", "marca aqui", "este es el mejor momento", "put my star here", "mark this moment", "this is the best part", "setz meinen stern hier", "postaw tu moja gwiazdke", "поставь тут мою звезду"]),
];
/// What comes before a name for the list, or nothing.
const SAVE: &[&str] = &[
    "guarda este set", "guarda esta seleccion", "guarda la cola", "guarda esto", "guardalas", "crea una lista con esto", "crea una lista con este set", "crea una lista con la cola", "haz una lista con esto",
    "haz una lista con este set", "save this set", "save the queue", "save these", "make a playlist with this", "make a playlist of this", "speichere dieses set", "speichere die warteschlange", "zapisz ten zestaw", "zapisz kolejke", "сохрани этот сет", "сохрани очередь",
];
const CALLED: &[&str] = &["como", "llamada", "llamado", "con", "el", "nombre", "as", "a", "called", "named", "als", "namens", "jako", "o", "nazwie", "как", "под", "названием", "una", "lista", "playlist", "playliste", "mixta", "eine", "liste", "liste,", "плейлист"];
const SLEEP: &[&str] = &["apaga", "temporizador", "duermete", "despiertame", "para la musica en", "para en", "para dentro de", "sleep in", "sleep timer", "turn off", "turn yourself off", "stop in", "schalte dich", "schlaf", "ausschalten", "wylacz", "uspij", "выключи", "таймер"];
const LOUD: &[&str] = &["volumen", "volume", "lautstarke", "glosnosc", "громкость"];
const OPEN: &[&str] = &["abre", "abreme", "abrir", "ve a", "ve al", "ir a", "muestrame", "ensename", "llevame a", "open", "show me", "show", "go to", "take me to", "offne", "zeig mir", "zeig", "geh zu", "otworz", "pokaz mi", "pokaz", "idz do", "открой", "покажи"];
const LISTS: &[&str] = &["mi lista", "la lista", "mi playlist", "la playlist", "my playlist", "the playlist", "my list", "meine playlist", "die playlist", "moja playliste", "playliste", "мой плейлист", "плейлист"];
const PLAY: &[&str] = &["pon", "ponme", "reproduce", "toca", "play", "put on", "spiel", "spiele", "wlacz", "pusc", "zagraj", "включи", "поставь"];
const QUEUE: &[&str] = &["pon en la cola", "pon a la cola", "anade a la cola", "añade a la cola", "agrega a la cola", "mete en la cola", "queue", "add to the queue", "add to queue", "zur warteschlange", "dodaj do kolejki", "добавь в очередь"];
const QUEUED: &[(&str, bool)] = &[(" a la cola", false), (" en la cola", false), (" to the queue", false), (" to queue", false), (" zur warteschlange hinzu", false), (" do kolejki", false), (" в очередь", false), (" despues de esta", true), (" despues", true), (" a continuacion", true), (" next", true), (" after this", true), (" als nachstes", true), (" jako nastepny", true), (" следующей", true)];
const ADD: &[&str] = &["anade", "añade", "agrega", "mete", "pon", "ponme", "add", "put", "play", "fuge", "spiel", "dodaj", "zagraj", "добавь", "поставь"];
const OLD: &[&str] = &["old favorites", "mis favorit", "my favorite", "de siempre", "favoriten", "lieblings", "ulubione", "любим"];
const NEW: &[&str] = &["new artists", "artistas nuevos", "nuevos artistas", "algo nuevo", "musica nueva", "canciones nuevas", "new music", "new songs", "neue musik", "neue titel", "nowa muzyka", "nowe utwory", "новую музыку", "новые песни", "something new", "sorprendeme", "surprise me", "etwas neues", "neue kunstler", "cos nowego", "nowych wykonawcow", "что-то новое", "новых исполнителей"];
const MIX: &[&str] = &["mi mezcla", "mi mix", "my mix", "mein mix", "meinen mix", "moj miks", "мой микс"];
/// What goes with these is what the listener likes, not the song there is.
const MINE: &[&str] = &["a lo mio", "a lo que escucho", "a lo que me gusta", "a mis gustos", "a mi gusto", "a mi musica", "to my taste", "to what i like", "to what i listen", "like what i", "my kind of", "meinem geschmack", "wie meine musik", "moim gustom", "do tego czego slucham", "на мой вкус", "на то что я слушаю"];
const SAME: &[&str] = &["de este artista", "de esta banda", "de este grupo", "de este cantante", "del mismo artista", "by this artist", "from this artist", "of this artist", "by this band", "von diesem kunstler", "dieses kunstlers", "tego wykonawcy", "tego artysty", "этого исполнителя", "этого артиста"];
const BUT: &[&str] = &["pero sin ", "but without ", "but no ", "aber ohne ", "ale bez ", "но без "];
const LIKE: &[&str] = &["como esta", "como esto", "parecid", "similar", "like this", "wie dies", "ahnlich", "podobne", "похож"];
/// Songs like one that's named, not the one that plays.
const ALIKE_TO: &[&str] = &["parecidas a ", "parecidos a ", "parecido a ", "parecida a ", "similares a ", "similar a ", "similar to ", "ahnlich wie ", "podobne do ", "похожие на ", "похожую на "];
const THIS: &[&str] = &["esta", "este", "esto", "lo", "la", "this", "that", "diese", "dieser", "dieses", "dies", "tego", "tej", "ta", "эту", "это", "эта"];
const OTHER: &[&str] = &["otra cosa", "algo diferente", "algo distinto", "cambia de ritmo", "something else", "something different", "etwas anderes", "cos innego", "что-то другое"];
const CALM: &[&str] = &["mas tranquil", "mas calmad", "mas suave", "mas relajad", "calmer", "more chill", "slower", "ruhiger", "spokojniej", "поспокойнее"];
const MOVE: &[&str] = &["mas energia", "mas movid", "mas ritmo", "mas animad", "mas intens", "more energy", "more upbeat", "faster", "mehr energie", "wiecej energii", "энергичнее"];
/// "Ponme algo de jazz" is looked for as "jazz".
const FILL: &[&str] = &[
    "pon", "ponme", "pone", "buscame", "busca", "dame", "reproduce", "toca", "quiero", "quisiera", "escuchar", "oir", "musica", "canciones", "algo", "de", "del", "un", "una", "poco", "me", "por", "favor", "dj", "oye", "hey",
    "play", "put", "some", "songs", "music", "by", "of", "i", "want", "to", "hear", "listen", "please", "spiel", "musik", "von", "pusc", "muzyke", "включи", "музыку",
];

/// Lower case, without accents or marks.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        out.push(match c {
            'á' | 'à' | 'ä' | 'ą' => 'a',
            'é' | 'è' | 'ë' | 'ę' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            'ł' => 'l',
            'ś' => 's',
            'ć' => 'c',
            'ż' | 'ź' => 'z',
            'ń' => 'n',
            'ß' => 's',
            '\'' | '’' | '¿' | '?' | '¡' | '!' | '.' | ',' => continue,
            c => c,
        });
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
impl Order {
    pub fn from(whole: &str) -> Option<Self> {
        let said = plain(whole);
        let mut s = said.as_str();
        // "Oye DJ, siguiente, por favor".
        for polite in ["oye ", "hey ", "dj "] {
            s = s.strip_prefix(polite).unwrap_or(s);
        }
        for polite in [" por favor", " please", " bitte", " prosze", " пожалуйста"] {
            s = s.strip_suffix(polite).unwrap_or(s);
        }
        if let Some((o, _)) = ORDERS.iter().find(|(_, all)| all.contains(&s)) {
            return Some(o.clone());
        }
        let number = s.split(|c: char| !c.is_ascii_digit()).find_map(|n| n.parse::<u64>().ok());
        if let (Some(n), true) = (number, LOUD.iter().any(|w| s.contains(w))) {
            return Some(Self::Volume(n.min(100) as u8));
        }
        if SLEEP.iter().any(|w| s.starts_with(w)) {
            let word = |some: &[&str]| s.split(' ').any(|w| some.contains(&w));
            let half = s.contains("media hora") || s.contains("half an hour") || s.contains("halben stunde") || s.contains("pol godziny") || s.contains("полчаса");
            let hours = word(&["hora", "horas", "hour", "hours", "stunde", "stunden", "godzine", "godziny", "godzin", "час", "часа", "часов"]);
            let minutes = match (number, half, hours) {
                (_, true, _) => Some(30),
                (n, _, true) => Some(n.unwrap_or(1) * 60),
                (n, ..) => n,
            };
            if let Some(m) = minutes.filter(|m| (1..=720).contains(m)) {
                return Some(Self::Sleep(m));
            }
        }
        if let Some(rest) = SAVE.iter().find_map(|p| after(s, p)) {
            let words: Vec<&str> = rest.split(' ').filter(|w| !w.is_empty()).collect();
            let skip = words.iter().take_while(|w| CALLED.contains(w)).count();
            return Some(Self::Save(Some(tail(whole, words.len() - skip)).filter(|n| !n.is_empty())));
        }
        if let Some(rest) = QUEUE.iter().find_map(|p| after(s, p)).filter(|r| !r.is_empty()) {
            return Some(Self::Queue(tail(whole, rest.split(' ').count()), false));
        }
        for (end, next) in QUEUED {
            if let Some(what) = s.strip_suffix(end).and_then(|s| ADD.iter().find_map(|p| after(s, p))).filter(|w| !w.is_empty()) {
                let (n, end) = (what.split(' ').count(), end.trim().split(' ').count());
                let all: Vec<&str> = whole.split_whitespace().collect();
                return Some(Self::Queue(all[all.len().saturating_sub(n + end)..all.len() - end].join(" "), *next));
            }
        }
        for (verbs, play) in [(PLAY, true), (OPEN, false)] {
            let Some(rest) = verbs.iter().filter_map(|p| after(s, p)).filter(|r| !r.is_empty()).min_by_key(|r| r.len()) else { continue };
            if let Some(name) = LISTS.iter().find_map(|p| after(rest, p)).filter(|n| !n.is_empty()) {
                return Some(Self::List(tail(whole, name.split(' ').count()), play));
            }
            if !play {
                return Some(finder::order(rest).map_or_else(|| Self::List(tail(whole, rest.split(' ').count()), false), Self::Open));
            }
        }
        None
    }
}
/// What follows `start` in `s`, if it begins with those words.
fn after<'a>(s: &'a str, start: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(start)?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim_start())
}
/// The last words of what was said, as they were written.
fn tail(said: &str, n: usize) -> String {
    let all: Vec<&str> = said.split_whitespace().collect();
    all[all.len().saturating_sub(n)..].join(" ").trim_matches(|c: char| "«»\"“”'.!¡¿?".contains(c)).to_owned()
}
/// "20 canciones de salsa", "una hora de jazz": what's asked for, and how many songs.
pub fn amount(said: &str) -> (String, Option<usize>) {
    let all: Vec<&str> = said.split_whitespace().collect();
    let low: Vec<String> = all.iter().map(|w| plain(w)).collect();
    let at = low.iter().position(|w| !FILL.contains(&w.as_str()) || ["una", "un"].contains(&w.as_str())).unwrap_or(low.len());
    let (Some(n), Some(unit)) = (low.get(at), low.get(at + 1)) else { return (said.to_owned(), None) };
    let n = match n.as_str() {
        "una" | "un" | "one" | "an" | "eine" => 1,
        "dos" | "two" | "zwei" | "dwie" => 2,
        n => match n.parse::<usize>() {
            Ok(n) => n,
            Err(_) => return (said.to_owned(), None),
        },
    };
    let songs = match unit.as_str() {
        "canciones" | "temas" | "songs" | "tracks" | "titel" | "lieder" | "utworow" | "utwory" | "песен" | "песни" | "треков" => n,
        // Between three and four minutes each.
        "hora" | "horas" | "hour" | "hours" | "stunde" | "stunden" | "godzina" | "godzine" | "godziny" | "час" | "часа" => n * 17,
        "minutos" | "minutes" | "minuten" | "minut" | "минут" => n.div_ceil(4),
        _ => return (said.to_owned(), None),
    };
    // "10 minutos de más" may be a title, "20 canciones de salsa" isn't.
    let rest = &low[at + 2..];
    if songs == 0 || !rest.is_empty() && !["de", "of", "von", "mit", "z", "que", "para", "con", "like", "como", "nuevas"].contains(&rest[0].as_str()) && !rest[0].is_empty() && unit != "songs" && unit != "canciones" {
        return (said.to_owned(), None);
    }
    (all[at + 2..].join(" "), Some(songs.clamp(3, 60)))
}
/// Whether more is wanted of who's singing.
pub fn same_artist(said: &str) -> bool {
    let low = plain(said);
    SAME.iter().any(|w| low.contains(w))
}
/// Asked only to change the mood of what there is: livelier (true) or calmer.
pub fn mood(said: &str) -> Option<bool> {
    let low = plain(said);
    let has = |all: &[&str]| low.split(' ').count() < 6 && all.iter().any(|w| low.contains(w));
    if has(MOVE) { Some(true) } else { has(CALM).then_some(false) }
}
/// The song that's asked for by its name and its artist's, and nothing else.
pub fn exact<'a>(lists: &'a [Vec<Track>], want: &str) -> Option<&'a Track> {
    let want = plain(&want.replace([',', '-', '–', '"', '«', '»'], " "));
    lists.iter().flatten().find(|t| {
        let title = plain(t.title.split(['(', '[']).next().unwrap_or_default().split(" - ").next().unwrap_or_default());
        let who = plain(live::artist(t));
        if title.is_empty() || who.is_empty() || !want.contains(&title) {
            return false;
        }
        let left = want.replacen(&title, " ", 1);
        left.contains(&who) && left.replacen(&who, " ", 1).split_whitespace().all(|w| FILL.contains(&w) || ["la", "cancion", "song", "the", "tema"].contains(&w))
    })
}
/// How many words name what it has to be like.
fn named(low: &str) -> Option<usize> {
    let name = ALIKE_TO.iter().find_map(|p| low.split_once(p)).map(|(_, n)| n.trim())?;
    let first = name.split(' ').next().filter(|w| !w.is_empty())?;
    let all = name.split(' ').count();
    (!THIS.contains(&first) || all > 2).then_some(all)
}
impl Asked {
    /// `before` is what was being played, for what's said about it.
    pub fn from(prompt: Option<&str>, before: &Self, song: Option<&str>) -> Self {
        let Some(said) = prompt else { return Self::Anything };
        let low = plain(said);
        let has = |all: &[&str]| all.iter().any(|w| low.contains(w));
        match () {
            _ if has(MIX) => return Self::Mix,
            _ if has(OLD) => return Self::Old,
            _ if has(MINE) => return Self::New,
            _ if has(NEW) => {
                // "Algo nuevo de jazz" is about jazz.
                let rest = NEW.iter().find_map(|w| low.split_once(w)).and_then(|(_, r)| ["de ", "of ", "in ", "from ", "von ", "z ", "из "].iter().find_map(|p| r.trim_start().strip_prefix(p)));
                return rest.map_or(Self::New, |r| Self::Words(format!("{r} {}", tr("que no conozca"))));
            }
            _ if has(OTHER) => return Self::Other,
            _ if named(&low).is_some() => return Self::Words(format!("{} {}", tr("como"), tail(said, named(&low).unwrap_or(1)))),
            _ if has(LIKE) && song.is_some() => return Self::Like(song.unwrap_or_default().into()),
            _ => {}
        }
        // "Pero sin Maná": the same as before, without them.
        if let (Self::Words(b), Some(out)) = (before, BUT.iter().find_map(|p| low.strip_prefix(p))) {
            return Self::Words(format!("{b} {} {}", tr("sin"), tail(said, out.split(' ').count())));
        }
        // "Algo más tranquilo" is about what there was, if it was something.
        for (words, mood) in [(CALM, "tranquilo"), (MOVE, "con energía")] {
            if has(words) && low.split(' ').count() < 6 {
                let base = match before {
                    Self::Words(w) => w.trim_end_matches(tr("con energía")).trim_end_matches(tr("tranquilo")).trim().to_owned(),
                    _ => tr("música").to_owned(),
                };
                return Self::Words(format!("{base} {}", tr(mood)));
            }
        }
        let words: Vec<&str> = said.split_whitespace().collect();
        let at = words.iter().position(|w| !FILL.contains(&plain(w).as_str())).unwrap_or(0);
        Self::Words(words[at..].join(" "))
    }
    /// What it's doing, in a few words.
    pub fn label(&self) -> String {
        match self {
            Self::Anything => tr("Eligiendo por lo que te gusta").into(),
            Self::Old => tr("Tus favoritas de siempre").into(),
            Self::New => tr("Descubriéndote artistas").into(),
            Self::Mix => tr("Mezclando tu mezcla").into(),
            Self::Like(t) => tf("Parecidas a «{title}»", &[("title", t)]),
            Self::Other => tr("Cambiando de aires").into(),
            Self::Words(w) => tf("Lo que pediste: {what}", &[("what", w)]),
        }
    }
    pub fn icon(&self) -> Icon {
        match self {
            Self::Anything | Self::Other => Icon::Spark,
            Self::Old => Icon::Heart,
            Self::New => Icon::Search,
            Self::Mix => Icon::Music,
            Self::Like(_) => Icon::Sparkles,
            Self::Words(_) => Icon::Check,
        }
    }
}
/// What's in the words of a request.
#[derive(Debug, Default, PartialEq)]
pub struct Parts {
    pub want: String,
    /// "Rock sin baladas".
    pub without: String,
    /// "Como Soda Stereo": what goes with it, not it.
    pub alike: bool,
    /// "Que no conozca".
    pub fresh: bool,
}
pub fn parts(words: &str) -> Parts {
    const WITHOUT: &[&str] = &["sin", "without", "ohne", "bez", "без"];
    const ALIKE: &[&str] = &["como", "like", "wie", "jak", "как"];
    const FRESH: &[&str] = &["que no conozca", "que no conozco", "que no haya escuchado", "i dont know", "ive never heard", "die ich nicht kenne", "ktorych nie znam", "которые я не знаю", "которых я не знаю"];
    let mut words = words.to_owned();
    let low = plain(&words);
    let fresh = FRESH.iter().find(|f| low.contains(**f));
    if let Some(f) = fresh {
        words = low.replace(f, " ");
    }
    let mut all: Vec<&str> = words.split_whitespace().collect();
    let is = |w: &str, some: &[&str]| some.contains(&plain(w).as_str());
    let without = match all.iter().skip(1).position(|w| is(w, WITHOUT)) {
        Some(at) if at + 2 < all.len() => {
            let tail = all.split_off(at + 1)[1..].join(" ");
            tail
        }
        _ => String::new(),
    };
    let alike = all.len() > 1 && is(all[0], ALIKE);
    Parts { want: all[alike as usize..].join(" "), without, alike, fresh: fresh.is_some() }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn of(s: &str) -> Asked {
        Asked::from(Some(s), &Asked::Anything, Some("Kite"))
    }
    #[test]
    fn it_understands_what_it_is_asked() {
        let w = |s: &str| Asked::Words(s.into());
        assert_eq!(Asked::from(None, &Asked::Old, None), Asked::Anything);
        assert_eq!(of("Ponme algo de jazz tranquilo"), w("jazz tranquilo"));
        assert_eq!(of("Late night synthwave"), w("Late night synthwave"));
        assert_eq!(of("música"), w("música"));
        assert_eq!(of("Pon mis favoritas"), Asked::Old);
        assert_eq!(of("Ponme Mi mezcla"), Asked::Mix);
        assert_eq!(of("Más como esta"), Asked::Like("Kite".into()));
        assert_eq!(of("Canciones parecidas a esta"), Asked::Like("Kite".into()));
        assert_eq!(of("Canciones parecidas a Idol de YOASOBI"), w(&format!("{} Idol de YOASOBI", tr("como"))));
        assert_eq!(of("Pon otra cosa"), Asked::Other);
        assert_eq!(of("Algo nuevo que se parezca a lo mío"), Asked::New);
        assert_eq!(of("algo nuevo de jazz"), w(&format!("jazz {}", tr("que no conozca"))));
        assert_eq!(Asked::from(Some("pero sin Maná"), &w("rock"), None), w(&format!("rock {} Maná", tr("sin"))));
        // Without a song there's nothing to be like.
        assert!(matches!(Asked::from(Some("algo como esta"), &Asked::Anything, None), Asked::Words(_)));
    }
    #[test]
    fn a_request_has_parts() {
        let p = |s: &str| parts(match &of(s) { Asked::Words(w) => w, _ => panic!("{s}") });
        let is = |want: &str, without: &str, alike, fresh| Parts { want: want.into(), without: without.into(), alike, fresh };
        assert_eq!(p("Ponme rock en español sin Maná"), is("rock en español", "Maná", false, false));
        assert_eq!(p("Quiero algo como Soda Stereo"), is("Soda Stereo", "", true, false));
        assert_eq!(p("jazz que no conozca"), is("jazz", "", false, true));
        assert_eq!(p("jazz without vocals I don't know"), is("jazz", "vocals", false, true));
        // Sin Bandera is a group.
        assert_eq!(p("Pon Sin Bandera"), is("Sin Bandera", "", false, false));
    }
    #[test]
    fn a_mood_changes_what_there_was() {
        let calm = Asked::from(Some("Algo más tranquilo"), &Asked::Words("jazz".into()), None);
        assert_eq!(calm, Asked::Words(format!("jazz {}", tr("tranquilo"))));
        let lively = Asked::from(Some("más energía"), &calm, None);
        assert_eq!(lively, Asked::Words(format!("jazz {}", tr("con energía"))));
    }
    #[test]
    fn orders_are_told_from_songs() {
        assert_eq!(Order::from("Oye DJ, siguiente, por favor"), Some(Order::Next));
        assert_eq!(Order::from("¿Qué está sonando?"), Some(Order::What));
        assert_eq!(Order::from("No me gusta esta canción"), Some(Order::Less));
        assert_eq!(Order::from("What's playing?"), Some(Order::What));
        for songs in ["para estudiar", "siguiente nivel de Residente", "play Ado", "pausa de Izal", "Stop de Spice Girls"] {
            assert_eq!(Order::from(songs), None, "{songs}");
        }
    }
    #[test]
    fn it_does_what_it_is_told() {
        let is = |said: &str, o: Order| assert_eq!(Order::from(said), Some(o), "{said}");
        is("Volumen al 40", Order::Volume(40));
        is("Apágate en 30 minutos", Order::Sleep(30));
        is("apaga la música en media hora", Order::Sleep(30));
        is("Turn off in 2 hours", Order::Sleep(120));
        is("Guarda este set como playlist", Order::Save(None));
        is("Guarda este set como Noche de Lluvia", Order::Save(Some("Noche de Lluvia".into())));
        is("Añade Kite de U2 a la cola", Order::Queue("Kite de U2".into(), false));
        is("Pon Zombie después", Order::Queue("Zombie".into(), true));
        is("Pon mi lista Viaje nocturno", Order::List("Viaje nocturno".into(), true));
        is("Abre mi lista Viaje nocturno", Order::List("Viaje nocturno".into(), false));
        is("Descarga este set", Order::KeepAll);
        is("¿Qué sigue?", Order::Ahead);
        assert!(matches!(Order::from("Abre el ecualizador"), Some(Order::Open(_))));
        for songs in ["Ponme salsa", "Pon Sin Bandera", "20 canciones de salsa", "Play Next to You by Chris Brown", "abrazame", "para bailar", "musica para dormir"] {
            assert_eq!(Order::from(songs), None, "{songs}");
        }
    }
    #[test]
    fn it_knows_how_much_and_which_one() {
        let a = |s: &str| amount(s);
        assert_eq!(a("Ponme 20 canciones de salsa"), ("de salsa".into(), Some(20)));
        assert_eq!(a("una hora de jazz tranquilo"), ("de jazz tranquilo".into(), Some(17)));
        assert_eq!(a("Ponme una de U2"), ("Ponme una de U2".into(), None));
        assert_eq!(a("1999 Prince"), ("1999 Prince".into(), None));
        let t = |title: &str, who: &str| Track { title: title.into(), artist_names: who.into(), ..Default::default() };
        let lists = vec![vec![t("Zombie", "Bad Wolves"), t("Zombie (Remastered)", "The Cranberries")], vec![t("Jazz", "Mick Jenkins")]];
        assert_eq!(exact(&lists, "Zombie de The Cranberries").map(|t| t.artist_names.as_str()), Some("The Cranberries"));
        assert!(exact(&lists, "jazz").is_none() && exact(&lists, "The Cranberries").is_none());
        assert!(same_artist("Más de este artista"));
    }
    /// What the panel suggests is understood in every language.
    #[test]
    fn its_own_suggestions_are_understood() {
        for l in [i18n::Language::English, i18n::Language::Spanish, i18n::Language::German, i18n::Language::Polish, i18n::Language::Russian] {
            for s in OWN_SUGGESTIONS {
                let said = i18n::lookup(l, s).unwrap_or(s);
                let right = match *s {
                    "Pon Mi mezcla" => of(said) == Asked::Mix,
                    "Más como esta" => matches!(of(said), Asked::Like(_)),
                    "Play my old favorites" => of(said) == Asked::Old,
                    "Algo nuevo que se parezca a lo mío" => of(said) == Asked::New,
                    "Guarda este set como playlist" => Order::from(said) == Some(Order::Save(None)),
                    "Descarga este set" => Order::from(said) == Some(Order::KeepAll),
                    "Apágate en 30 minutos" => Order::from(said) == Some(Order::Sleep(30)),
                    "¿Qué sigue?" => Order::from(said) == Some(Order::Ahead),
                    "Más de este artista" => same_artist(said) && Order::from(said).is_none(),
                    "Pon otra cosa" => of(said) == Asked::Other,
                    "¿Por qué esta canción?" => Order::from(said) == Some(Order::Why),
                    _ => matches!(of(said), Asked::Words(_)) && Order::from(said).is_none(),
                };
                assert!(right, "{l:?}: {said}");
            }
        }
    }
}
