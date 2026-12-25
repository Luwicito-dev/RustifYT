//! What the search box knows before asking anyone: the listener's own music, forgiving a
//! wrong letter, how what's being typed may go on, and orders for the app itself.
use super::*;
use youtube::normalized;

pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’').map(normalized).filter(|w| !w.is_empty()).collect()
}
/// How many letters are wrong, missing, extra or swapped; more than `room` is too many.
fn off(a: &[char], b: &[char], room: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > room {
        return None;
    }
    let mut two: Vec<usize> = vec![];
    let mut one: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut now = vec![i];
        for j in 1..=b.len() {
            let mut n = (one[j] + 1).min(now[j - 1] + 1).min(one[j - 1] + (a[i - 1] != b[j - 1]) as usize);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                n = n.min(two[j - 2] + 1);
            }
            now.push(n);
        }
        if now.iter().min() > Some(&room) {
            return None;
        }
        two = std::mem::replace(&mut one, now);
    }
    Some(one[b.len()]).filter(|n| *n <= room)
}
/// How well one word typed goes with one of a name, from 0 to 1.
pub fn alike(typed: &str, word: &str) -> f32 {
    if word == typed {
        return 1.;
    }
    if word.starts_with(typed) {
        return 0.78 + 0.2 * typed.len() as f32 / word.len() as f32;
    }
    let (a, b): (Vec<char>, Vec<char>) = (typed.chars().collect(), word.chars().collect());
    let room = match a.len() {
        0..=4 => 0,
        5..=7 => 1,
        _ => 2,
    };
    // The word may be half typed.
    let start = &b[..b.len().min(a.len())];
    match off(&a, &b, room).filter(|_| room > 0 && a[0] == b[0]).or_else(|| off(&a, start, room).filter(|_| room > 0 && a[0] == b[0])) {
        Some(n) => 0.72 - 0.12 * n as f32,
        None if a.len() >= 4 && word.contains(typed) => 0.45,
        None => 0.,
    }
}
/// Whether what's typed is in a name and what's said of it letter by letter, and how well
/// it goes with them. Every word has to be there.
fn closeness(typed: &[String], name: &[String], about: &[String]) -> Option<(bool, f32)> {
    let mut sum = 0.;
    let mut named = 0;
    let mut wrong = false;
    for w in typed {
        let best = |list: &[String]| list.iter().map(|x| alike(w, x)).fold(0., f32::max);
        let (a, b) = (best(name), best(about) * 0.8);
        if a.max(b) < 0.44 {
            return None;
        }
        wrong |= a.max(b / 0.8) < 0.77;
        named += (a >= b) as usize;
        sum += a.max(b);
    }
    if typed.is_empty() || name.is_empty() {
        return None;
    }
    let first = alike(&typed[0], &name[0]) > 0.7;
    // A short name that is all typed goes before a long one that has it somewhere.
    let whole = (named as f32 / name.len() as f32).min(1.);
    Some((!wrong, sum / typed.len() as f32 + 0.1 * whole + if first { 0.12 } else { 0. }))
}

type Run = fn(&mut Desk, &mut Context);
/// Orders for the app: what they answer to, how they're shown, and what they do.
const ORDERS: &[(&str, &str, Icon, Run)] = &[
    ("ajustes configuracion opciones settings", "Ajustes", Icon::Gear, |d, _| settings(d, 0)),
    ("cuentas cuenta sesion spotify youtube", "Cuentas", Icon::User, |d, _| settings(d, 5)),
    ("mejor momento parte estribillo repetido", "Ir al mejor momento", Icon::Star, |d, c| d.go_best(c)),
    ("estrella mi mejor momento propia climax star", "Tu estrella en esta canción", Icon::Spark, |d, c| d.open_my_star(None, c.time)),
    ("estilo estrella forma color brillo", "Estilo de la estrella", Icon::Star, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6)),
    ("sonido calidad ecualizador audio graves equalizer", "Sonido y ecualizador", Icon::Volume, |d, _| settings(d, 0)),
    ("personalizar estilos estilo tema temas colores apariencia", "Personalizar la app", Icon::Sparkles, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 0)),
    ("agrandar ventana grande maximizar pantalla completa unir barra", "Al agrandar la ventana", Icon::Window, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 8)),
    ("color colores paleta textos botones tarjetas", "Color por color", Icon::Palette, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 2)),
    ("fondo portada video oscuridad", "Fondo", Icon::Photo, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 3)),
    ("ondas onda espectro", "Ondas", Icon::Volume, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 4)),
    ("cristal transparencia borde desenfoque", "Cristal", Icon::Drop, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 5)),
    ("reproductor barra botones bpm tonalidad linea", "Reproductor", Icon::Play, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 6)),
    ("menu cabecera barra lateral", "Menú y cabecera", Icon::Home, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 7)),
    ("tipografia fuente tamaño texto", "Tipos y tamaño", Icon::Pencil, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 11)),
    ("movimiento animaciones velocidad saltos", "Movimiento", Icon::Flash, |d, _| (d.v.pane, d.v.studio.zone) = (Pane::Studio, 12)),
    ("velocidad tono ritmo tempo pitch", "Velocidad y tono", Icon::Gauge, |d, c| d.open_tempo(c.time)),
    ("ecualizador cancion graves agudos equalizer eq bass treble", "Ecualizador de esta canción", Icon::Equalizer, |d, c| d.open_eq(c.time)),
    ("temporizador dormir apagar descanso sleep timer", "Temporizador para apagarse", Icon::Clock, |d, _| d.v.pane = Pane::Sleep),
    ("letra letras lyrics", "Letra de la canción", Icon::Mic, |d, _| d.v.pane = Pane::Lyrics),
    ("cola queue siguientes", "Cola", Icon::Queue, |d, _| d.v.pane = Pane::Queue),
    ("magico aleatorio magic shuffle", "Aleatorio mágico", Icon::Shuffle, |d, _| d.set_mix(if d.audio.magic { 1 } else { 2 })),
    ("mini reproductor flotante miniplayer", "Mini reproductor flotante", Icon::Window, |d, _| d.toggle_float(floats::Kind::Mini)),
    ("letra flotante ventana", "Letra flotante", Icon::Window, |d, _| d.toggle_float(floats::Kind::Lyrics)),
    ("cola flotante ventana", "Cola flotante", Icon::Window, |d, _| d.toggle_float(floats::Kind::Queue)),
    ("pantalla completa fullscreen", "Pantalla completa", Icon::Expand, |d, _| {
        d.v.expanded = true;
        d.v.fullscreen ^= true
    }),
    ("ampliar cancion grande portada", "Ampliar la canción", Icon::Expand, |d, _| d.v.expanded = true),
    ("video videoclip canvas fondo", "Vídeo de fondo", Icon::Photo, |d, _| {
        d.extra.canvas ^= true;
        d.save()
    }),
    ("pausa pausar parar reproducir continuar play", "Pausar o seguir", Icon::Play, |d, _| d.toggle()),
    ("siguiente saltar next", "Siguiente canción", Icon::Forward, |d, _| d.skip(1)),
    ("anterior previous", "Canción anterior", Icon::Backward, |d, _| d.skip(-1)),
    ("favoritas gustan likes corazon", "Canciones que te gustan", Icon::Heart, |d, _| d.go(Route::item(LIKED))),
    ("biblioteca library", "Tu biblioteca", Icon::Library, |d, _| d.go(Route::library())),
    ("shazam momentos estribillo mejor parte clip probar descubrir", "Shazam", Icon::Star, |d, _| d.go(Route::Moments)),
    ("mixtas mezcla listas playlists", "Playlists mixtas", Icon::Both, |d, _| d.go(Route::Mixes)),
    ("sin conexion descargas descargadas offline guardada avion internet", "Sin conexión", Icon::Download, |d, _| d.go(Route::Downloads)),
    ("archivos locales carpeta mp3", "Archivos locales", Icon::Folder, |d, _| d.go(Route::Files)),
];
fn settings(d: &mut Desk, tab: usize) {
    d.v.settings_tab = tab;
    d.go(Route::Settings);
}

#[derive(Clone)]
enum Act {
    Open(String),
    Play(Track),
    Order(Run),
    Style(usize),
    Sleep(u64),
}
#[derive(Clone)]
struct Hint {
    name: String,
    about: String,
    art: Option<ImageSet>,
    round: bool,
    icon: Icon,
    act: Act,
}
/// Something of the listener's, ready to be compared.
struct Own {
    name: Vec<String>,
    about: Vec<String>,
    hint: Hint,
    /// Which goes first of two that fit the same.
    weight: f32,
}
#[derive(Default)]
pub struct Finder {
    own: Arc<Vec<Own>>,
    uris: Arc<HashSet<String>>,
    /// How much there was when they were gathered.
    of: (usize, usize),
    query: String,
    hints: Arc<Vec<Hint>>,
    /// The one the arrows are on.
    pub at: Option<usize>,
    /// The search box has the keyboard.
    pub typing: bool,
}
fn sleep_order(typed: &[String]) -> Option<u64> {
    let n = typed.iter().find_map(|w| w.parse::<u64>().ok()).filter(|n| (1..=600).contains(n))?;
    let rest = |list: &[&str]| typed.iter().any(|w| list.iter().any(|x| w.len() >= 3 && x.starts_with(w.as_str())));
    // In the five languages of the program, whichever it is in.
    let hours = ["horas", "hours", "stunden", "godziny", "godzin", "часов", "часа"];
    let sleep = ["dormir", "apagar", "temporizador", "para", "horas", "sleep", "timer", "turn", "schlafen", "ausschalten", "wyłącz", "wylacz", "spać", "выключить", "сон"];
    if rest(&hours) && rest(&sleep) && n <= 10 {
        return Some(n * 60);
    }
    rest(&["minutos", "minutes", "minuten", "minuty", "минуты"]).then_some(n)
}
fn orders(typed: &[String], styles: &[(String, style::Style)]) -> Vec<Hint> {
    let plain = |name: String, about: &str, icon, act| Hint { name, about: tr(about).into(), art: None, round: false, icon, act };
    let mut out = vec![];
    if let Some(m) = sleep_order(typed) {
        out.push(plain(tf("Apagar en {m} min", &[("m", &m.to_string())]), "Temporizador", Icon::Clock, Act::Sleep(m)));
    }
    // What's typed has to be an order from start to end: it's music that's looked for here.
    let whole = typed.iter().map(|w| w.chars().count()).sum::<usize>() >= 4;
    if !whole {
        return out;
    }
    for (i, (name, _)) in styles.iter().enumerate() {
        let names = words(name);
        let styled = typed.len() > 1 && typed[0].len() >= 4 && ["estilo", "style", "stil", "styl", "стиль"].iter().any(|x| x.starts_with(typed[0].as_str()));
        if styled && closeness(&typed[1..], &names, &[]).is_some() {
            out.push(plain(tf("Estilo {name}", &[("name", name)]), "Uno de los tuyos", Icon::Sparkles, Act::Style(i)));
        }
    }
    let mut found: Vec<(f32, Hint)> = ORDERS
        .iter()
        // A phone has no windows of its own to open.
        .filter(|o| !cfg!(target_os = "android") || o.2 != Icon::Window)
        .filter_map(|(answers, name, icon, run)| {
            let mut answers = words(answers);
            answers.extend(words(tr(name)));
            let fit: f32 = typed.iter().map(|w| answers.iter().map(|x| alike(w, x)).fold(0., f32::max)).fold(1., f32::min);
            (fit > 0.8).then(|| (fit, plain(tr(name).to_string(), "Orden", *icon, Act::Order(*run))))
        })
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.extend(found.into_iter().map(|f| f.1));
    out.truncate(3);
    out
}
/// Which order those words name, if one does.
pub fn order(said: &str) -> Option<usize> {
    const SMALL: [&str; 14] = ["el", "la", "los", "las", "mi", "mis", "the", "my", "a", "al", "de", "del", "die", "das"];
    let typed: Vec<String> = words(said).into_iter().filter(|w| !SMALL.contains(&w.as_str())).collect();
    let fit = |(answers, name, ..): &(&str, &str, Icon, Run)| {
        let mut answers = words(answers);
        answers.extend(words(tr(name)));
        typed.iter().map(|w| answers.iter().map(|x| alike(w, x)).fold(0., f32::max)).fold(1f32, f32::min)
    };
    let best = ORDERS.iter().map(fit).enumerate().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))?;
    (!typed.is_empty() && best.1 > 0.8).then_some(best.0)
}
/// The rest of `name` when it begins like what's typed.
fn rest(typed: &str, name: &str) -> Option<String> {
    let mut left = name.chars();
    for c in typed.chars() {
        let d = left.next()?;
        if normalized(&c.to_string()) != normalized(&d.to_string()) || c.is_whitespace() != d.is_whitespace() {
            return None;
        }
    }
    Some(left.collect()).filter(|r: &String| !r.trim().is_empty())
}

impl Desk {
    fn gather_own(&mut self) {
        let songs = |p: &Page| match p {
            Page::List(l) => l.tracks.len(),
            _ => 0,
        };
        let of = (self.library().len(), self.pages.values().map(|p| songs(p)).sum());
        if self.v.finder.of == of && !self.v.finder.own.is_empty() {
            return;
        }
        let mut own = vec![];
        let mut uris = HashSet::new();
        for i in self.library() {
            if i.kind == LibraryKind::Folder || !uris.insert(i.uri.clone()) {
                continue;
            }
            let kind = match i.kind {
                LibraryKind::Playlist => "Tu playlist",
                LibraryKind::Album => "Álbum guardado",
                _ => "Artista que sigues",
            };
            own.push(Own {
                name: words(&i.name),
                about: if i.kind == LibraryKind::Album { words(&i.subtitle) } else { vec![] },
                weight: 0.1,
                hint: Hint {
                    name: i.name.clone(),
                    about: kind.into(),
                    art: Some(i.art.clone()),
                    round: i.kind == LibraryKind::Artist,
                    icon: Icon::Music,
                    act: Act::Open(i.uri.clone()),
                },
            });
        }
        // The songs of the lists seen, with the liked ones first.
        let liked = Route::item(LIKED);
        let mut lists: Vec<(&Route, &Arc<Page>)> = self.pages.iter().collect();
        lists.sort_by_key(|(r, _)| **r != liked);
        for (r, p) in lists {
            let Page::List(l) = p.as_ref() else { continue };
            for t in &l.tracks {
                if own.len() > 12_000 || t.uri.is_empty() || !uris.insert(t.uri.clone()) {
                    continue;
                }
                own.push(Own {
                    name: words(&t.title),
                    about: words(&t.artist_names),
                    weight: if *r == liked { 0.05 } else { 0. },
                    hint: Hint {
                        name: t.title.clone(),
                        about: t.artist_names.clone(),
                        art: Some(t.art.clone()),
                        round: false,
                        icon: Icon::Music,
                        act: Act::Play(t.clone()),
                    },
                });
            }
        }
        let f = &mut self.v.finder;
        f.own = Arc::new(own);
        f.uris = Arc::new(uris);
        f.of = of;
        f.query.clear();
    }
    /// The songs and lists of the listener's own.
    pub fn own_uris(&self) -> Arc<HashSet<String>> {
        self.v.finder.uris.clone()
    }
    fn find_own(&mut self, query: &str) {
        self.gather_own();
        let f = &mut self.v.finder;
        if f.query == query {
            return;
        }
        f.query = query.to_owned();
        f.at = None;
        let typed = words(query);
        let mut hints = orders(&typed, &self.extra.styles);
        // With a letter or two everything fits.
        if typed.iter().map(|w| w.chars().count()).sum::<usize>() >= 2 {
            let mut found: Vec<(f32, &Own)> = vec![];
            let mut near = vec![];
            for o in f.own.iter() {
                if let Some((right, score)) = closeness(&typed, &o.name, &o.about) {
                    if right { &mut found } else { &mut near }.push((score + o.weight, o));
                }
            }
            // A wrong letter is only thought of when nothing goes with it as it is.
            if found.is_empty() {
                found = near;
            }
            found.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut names = HashSet::new();
            hints.extend(found.into_iter().filter(|(_, o)| names.insert((o.hint.name.to_lowercase(), o.hint.about.to_lowercase()))).take(6).map(|(_, o)| o.hint.clone()));
        }
        hints.truncate(6);
        f.hints = Arc::new(hints);
    }
    /// How what's being typed may go on.
    pub fn completion(&mut self) -> Option<String> {
        let typed = self.v.query.trim_start().to_owned();
        if typed.chars().count() < 2 {
            return None;
        }
        self.find_own(typed.trim());
        let hints = self.v.finder.hints.clone();
        let own = hints.iter().filter(|h| !matches!(h.act, Act::Order(_) | Act::Style(_) | Act::Sleep(_))).map(|h| h.name.as_str());
        let past = self.extra.history.iter().map(String::as_str);
        let artists = hints.iter().filter(|h| matches!(h.act, Act::Play(_))).map(|h| h.about.as_str());
        past.chain(own).chain(self.search_words().iter().map(String::as_str)).chain(artists).find_map(|n| rest(&typed, n))
    }
    /// The arrows move over what was found and Enter opens it.
    pub fn finder_keys(&mut self, ctx: &mut Context) {
        let n = self.v.finder.hints.len();
        if n == 0 || !matches!(self.route, Route::Search(_)) || self.v.search_filter > 0 {
            return;
        }
        let f = &mut self.v.finder;
        if ctx.input.take_key(Key::Down) {
            f.at = Some(f.at.map_or(0, |i| (i + 1) % n));
        }
        if ctx.input.take_key(Key::Up) {
            f.at = f.at.and_then(|i| i.checked_sub(1));
        }
        let Some(hint) = f.at.and_then(|i| f.hints.get(i).cloned()).filter(|_| ctx.input.key(Key::Enter)) else {
            return;
        };
        ctx.input.take_key(Key::Enter);
        self.run_hint(ctx, hint);
    }
    /// Does it, and says what it's called.
    pub fn run_order(&mut self, ctx: &mut Context, i: usize) -> &'static str {
        let (_, name, _, run) = ORDERS[i];
        run(self, ctx);
        tr(name)
    }
    /// The list of the listener's that's called like that, or the words themselves.
    pub fn own_list(&self, name: &str) -> Result<(String, String), String> {
        let typed = words(name);
        let best = self.library().iter().filter(|i| i.kind != LibraryKind::Folder).filter_map(|i| {
            let (right, score) = closeness(&typed, &words(&i.name), &words(&i.subtitle))?;
            Some((score + if right { 0.3 } else { 0. }, i))
        });
        best.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| (i.uri.clone(), i.name.clone())).ok_or_else(|| name.to_owned())
    }
    fn run_hint(&mut self, ctx: &mut Context, hint: Hint) {
        self.v.finder.at = None;
        self.v.search_at = None;
        ctx.set_focus(None);
        let q = self.v.query.trim().to_owned();
        match hint.act {
            Act::Open(uri) => {
                self.extra.remember(&q);
                self.open(ctx, &uri)
            }
            Act::Play(t) => {
                self.extra.remember(&q);
                self.remember_history(recent_item_from_track(&t));
                self.single(&t)
            }
            Act::Order(run) => {
                run(self, ctx);
                ctx.toast(Some(hint.icon), &hint.name);
            }
            Act::Style(i) => {
                if let Some((_, s)) = self.extra.styles.get(i).cloned() {
                    self.put_style(ctx, s);
                    ctx.toast(Some(hint.icon), &hint.name);
                }
            }
            Act::Sleep(m) => self.set_sleep_secs(ctx, m as u64 * 60),
        }
    }
    /// Above the results: other ways to go on, and what's the listener's own.
    pub fn finder(&mut self, ui: &mut Ui, query: &str) {
        // While it's typed, the box is ahead of the results.
        let now = if self.v.finder.typing { self.v.query.trim().to_owned() } else { query.trim().to_owned() };
        self.find_own(&now);
        let full = ui.available_width() - if self.v.phone { 0. } else { 10. };
        let current = query.trim().to_lowercase();
        let mut go = None;
        let mut chips: Vec<String> = self.search_words().iter().filter(|w| w.to_lowercase() != current).take(7).cloned().collect();
        if let Some((words, done)) = self.search_spelling().filter(|(w, _)| w.to_lowercase() != current) {
            let said = tf(if done { "YouTube Music buscó «{words}»" } else { "¿Querías decir «{words}»?" }, &[("words", &words)]);
            chips.retain(|c| c.to_lowercase() != words.to_lowercase());
            if ui.link(&said).clicked {
                go = Some(words);
            }
        }
        if !chips.is_empty() {
            let a = row(ui, 34.);
            let mut x = a.left();
            for (i, c) in chips.iter().enumerate() {
                let w = ui.ctx.measure(c, 13., Weight::Medium).x + 26.;
                if x + w > a.left() + full {
                    break;
                }
                let b = rect(x, a.top() + 1., w, 31.);
                let (r, h) = hit(ui, ("go-on", i), b, c);
                ui.painter().stroke(b, Corner::Capsule, 1., Color::white(0.16 + 0.2 * h));
                ui.painter().fill(b, Corner::Capsule, Color::white(0.03 + 0.07 * h));
                center(ui, b, c, 13., Weight::Medium, muted_color().lerp(text_color(), h));
                if r.clicked() {
                    go = Some(c.clone());
                }
                x += w + 7.;
            }
        }
        if let Some(q) = go {
            self.v.query = q.clone();
            self.v.search_at = None;
            self.route = Route::Search(q);
            let r = self.route.clone();
            self.ensure(&r);
        }
        let hints = self.v.finder.hints.clone();
        if hints.is_empty() {
            return;
        }
        let columns = ((full / 250.).floor() as usize).clamp(1, 3);
        let w = (full - 8. * (columns - 1) as f32) / columns as f32;
        let mut run = None;
        // On a narrow window they'd push the results out of sight.
        for (r, line) in hints.chunks(columns).take(if columns == 1 { 3 } else { 2 }).enumerate() {
            let a = row(ui, 58.);
            for (n, hint) in line.iter().enumerate() {
                let i = r * columns + n;
                let b = sub(a, (w + 8.) * n as f32, 0., w, 56.);
                let (res, h) = hit(ui, ("own", i), b, &hint.name);
                let on = self.v.finder.at == Some(i);
                ui.painter().fill(b, 14., if on { accent_color().fade(0.22) } else { Color::white(0.045 + 0.07 * h) });
                if on {
                    ui.painter().stroke(b, 14., 1.5, accent_color());
                }
                let pic = sub(b, 8., 8., 40., 40.);
                match &hint.art {
                    Some(art) => self.cover(ui, pic, art, hint.round, hint.icon),
                    None => {
                        ui.painter().fill(pic, 11., accent_color().fade(0.2));
                        glyph(ui, pic.center(), 19., hint.icon, accent_color());
                    }
                }
                text(ui, sub(b, 58., 8., w - 68., 21.), &hint.name, 14., Weight::Semibold, text_color());
                text(ui, sub(b, 58., 29., w - 68., 18.), &hint.about, 12., Weight::Regular, muted_color());
                if res.clicked() {
                    run = Some(hint.clone());
                }
                if let Act::Play(t) = &hint.act {
                    self.v.right_targets.push((b, menus::Menu::track(t.clone(), None)));
                }
            }
        }
        if let Some(hint) = run {
            self.run_hint(ui.ctx, hint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fit(typed: &str, name: &str, about: &str) -> Option<f32> {
        closeness(&words(typed), &words(name), &words(about)).map(|c| c.1)
    }
    #[test]
    fn forgives_a_wrong_letter_but_not_another_word() {
        assert!(fit("bliding ligths", "Blinding Lights", "The Weeknd").is_some());
        assert!(fit("titi me pregunto", "Tití Me Preguntó", "Bad Bunny").is_some());
        assert!(fit("weeknd blin", "Blinding Lights", "The Weeknd").is_some());
        assert!(fit("shakra", "Suerte", "Shakira").is_some());
// Short words have too many neighbours to guess.
        assert!(fit("love", "Live Forever", "Oasis").is_none());
        assert!(fit("love", "Love Me Do", "The Beatles") > fit("love", "Lovely", ""));
        assert!(fit("tierra", "Guerra", "").is_none());
        assert!(!closeness(&words("marea"), &words("Octubre"), &words("Marta")).unwrap().0);
        assert!(fit("rosa", "Risas", "Ana").is_none());
        assert!(fit("blinding stars", "Blinding Lights", "The Weeknd").is_none());
        // The whole name before one that only has it.
        assert!(fit("amor", "Amor", "") > fit("amor", "El amor de su vida", ""));
    }
    #[test]
    fn goes_on_with_what_is_typed() {
        assert_eq!(rest("titi me", "Tití Me Preguntó").as_deref(), Some(" Preguntó"));
        assert_eq!(rest("Bad B", "bad bunny").as_deref(), Some("unny"));
        assert_eq!(rest("bad bunny", "bad bunny"), None);
        assert_eq!(rest("bunny", "bad bunny"), None);
    }
    #[test]
    fn orders_are_understood_and_music_is_not_taken_for_one() {
        let names = |q: &str| orders(&words(q), &[("Noche de playa".to_owned(), style::Style::default())]).into_iter().map(|h| h.name).collect::<Vec<_>>();
        assert_eq!(names("30 minutos"), ["Turn off in 30 min"]);
        assert_eq!(names("sleep 2 hours"), ["Turn off in 120 min"]);
        assert_eq!(names("dormir 1 hora"), ["Turn off in 60 min"]);
        assert_eq!(names("estilo noche"), ["Style Noche de playa"]);
        assert_eq!(names("ecualizador")[0], "Sound and equalizer");
        assert_eq!(names("equalizer")[0], "Sound and equalizer");
        assert_eq!(names("letra flotante")[0], "Floating lyrics");
        for song in ["blinding lights", "tu", "505", "7 rings", "24 horas", "marea alta", "noche estrellada", "let"] {
            assert!(names(song).is_empty(), "{song}: {:?}", names(song));
        }
    }
}
