//! Talking with the DJ: what it does when it's told, and how it says it. All of it in writing.
use super::*;
use wish::Order;

impl Desk {
    /// How it begins a set.
    pub(super) fn own_hello(&self, first: &Track) -> String {
        let hour = (magic_now() as i64 + heard::local()).rem_euclid(86_400) / 3600;
        let day = tr(match hour {
            5..=11 => "Buenos días",
            12..=18 => "Buenas tardes",
            _ => "Buenas noches",
        });
        let turn = self.dj.own.turn;
        if let Some(title) = &self.dj.own.exact {
            return tf("Aquí tienes «{title}». Después, canciones que van bien con ella.", &[("title", title)]);
        }
        let what = match &self.dj.own.asked {
            Asked::Anything => match turn % 3 {
                0 => tf("{hello}. Estuve pensando en lo que te gusta y armé esto para ti.", &[("hello", day)]),
                1 => tf("{hello}. Aquí tu DJ, con canciones que creo que te van a gustar.", &[("hello", day)]),
                _ => tr("Vamos con una selección hecha a tu medida.").into(),
            },
            Asked::Old => tr("Vamos a recordar tus favoritas de siempre.").into(),
            Asked::New => tr("Hoy toca descubrir. Estos artistas todavía no los conoces.").into(),
            Asked::Mix => tr("Esta es tu mezcla, a mi manera, con alguna sorpresa.").into(),
            Asked::Like(t) => tf("Si te gusta {title}, prueba con estas.", &[("title", t)]),
            Asked::Other => tr("Cambiamos de aires. A ver qué te parece esto.").into(),
            Asked::Words(w) => tf("Me pediste {what}. Vamos con ello.", &[("what", w)]),
        };
        format!("{what} {}", tf("Empezamos con {artist}.", &[("artist", artist(first))]))
    }
    /// Does what it's told, if it's something it can do now.
    pub(super) fn dj_obey(&mut self, ctx: &mut Context, order: Order, said: &str) {
        self.dj.show_prompt(ctx.time, said);
        self.dj.draft.clear();
        let song = self.audio.now_playing.clone().filter(|t| t.narration.is_none());
        let up = order == Order::Louder;
        let line = match (order, song) {
            (Order::Next, _) => {
                self.skip(1);
                tr("Va la siguiente.").to_owned()
            }
            (Order::Back, _) => {
                self.skip(-1);
                tr("Volvemos a la anterior.").to_owned()
            }
            (Order::Pause, _) => {
                self.pause_active();
                tr("En pausa. Dime cuando quieras seguir.").to_owned()
            }
            (Order::Go, _) => {
                self.go_on();
                tr("Seguimos.").to_owned()
            }
            (Order::Volume(v), _) => {
                self.set_volume_active(v as f32 / 100.);
                tf("Volumen al {n} %.", &[("n", &v.to_string())])
            }
            (Order::Sleep(m), _) => {
                self.set_sleep_secs(ctx, m * 60);
                tf("Apago la música en {m} minutos.", &[("m", &m.to_string())])
            }
            (Order::Awake, _) => {
                self.clear_sleep(None);
                tr("Hecho: ya no se apagará sola.").to_owned()
            }
            (Order::Open(i), _) => tf("Aquí lo tienes: {name}.", &[("name", self.run_order(ctx, i))]),
            (Order::List(name, play), _) => {
                let Ok((uri, name)) = self.own_list(&name) else {
                    // It isn't one of theirs: it's music to look for.
                    return if play { self.dj_load(ctx, false, Some(name)) } else { self.dj.show_feed(ctx.time, Feed::Line(tf("No encuentro «{name}» en tu biblioteca.", &[("name", &name)]))) };
                };
                if play {
                    self.play_route(ctx, Route::item(&uri));
                } else {
                    self.go(Route::item(&uri));
                }
                tf(if play { "Va tu playlist «{name}»." } else { "Aquí lo tienes: {name}." }, &[("name", &name)])
            }
            (Order::Queue(what, next), _) => {
                self.dj.show_feed(ctx.time, Feed::Thinking);
                return self.own_fetch(what, next);
            }
            (Order::Save(name), _) => {
                let songs = self.set_songs();
                let name = name.unwrap_or_else(|| tf("DJ · {what}", &[("what", self.dj.own.asked.label().as_str())]));
                match self.save_songs(&name, &songs) {
                    _ if songs.is_empty() => tr("Ahora mismo no suena nada.").to_owned(),
                    true => tf("Guardé {count} canciones en «{name}».", &[("count", &songs.len().to_string()), ("name", &name)]),
                    false => tr("No pude guardar la playlist.").to_owned(),
                }
            }
            (Order::KeepAll, _) => {
                let songs = self.set_songs();
                if songs.is_empty() {
                    tr("Ahora mismo no suena nada.").to_owned()
                } else if let Some(note) = self.may_download(ctx) {
                    songs.iter().for_each(rustify_core::offline::keep_song);
                    if note.is_empty() {
                        tf("Descargo {count} canciones a la máxima calidad. Las tendrás en Sin conexión.", &[("count", &songs.len().to_string())])
                    } else {
                        tr(note).to_owned()
                    }
                } else {
                    tr(downloads::why_not().unwrap_or("No pude descargarla.")).to_owned()
                }
            }
            (Order::Ahead, _) => match self.audio.upcoming.iter().map(|u| &u.track).find(|t| t.narration.is_none()) {
                Some(t) => tf("Después viene «{title}», de {artist}.", &[("title", &t.title), ("artist", artist(t))]),
                None => tr("No hay nada más en la cola.").to_owned(),
            },
            (Order::Louder | Order::Softer, _) => {
                let step = if up { 0.15 } else { -0.15 };
                self.set_volume_active((self.audio.volume + step).clamp(0., 1.));
                tr(if step > 0. { "Un poco más alto." } else { "Un poco más bajo." }).to_owned()
            }
            (_, None) => tr("Ahora mismo no suena nada.").to_owned(),
            (Order::What, Some(t)) => tf("Suena «{title}», de {artist}.", &[("title", &t.title), ("artist", artist(&t))]),
            (Order::Why, Some(t)) => {
                let who = artist(&t).to_owned();
                self.dj.own.why.get(&magic::key(&t)).cloned().unwrap_or_else(|| reason(self.reason(&t), &t.title, &who))
            }
            (Order::SleepSong, Some(_)) => {
                self.set_sleep_songs(ctx, 1);
                tr("Vale, paro cuando acabe esta.").to_owned()
            }
            (Order::Keep, Some(t)) => {
                use rustify_core::offline;
                if offline::state(&t.uri) == offline::State::No {
                    self.download_song(ctx, &t);
                }
                if offline::state(&t.uri) == offline::State::No {
                    tr(downloads::why_not().unwrap_or("No pude descargarla.")).to_owned()
                } else {
                    tf("«{title}» se queda contigo, también sin conexión.", &[("title", &t.title)])
                }
            }
            (Order::Star, Some(t)) => {
                let at = self.audio.position_ms;
                self.put_my_star(&t, at);
                tf("Tu estrella queda en {time}.", &[("time", &tempo::clock(at / 1000))])
            }
            (Order::Love, Some(t)) => {
                self.love(ctx, &t, true);
                tf("Anotado: más como «{title}».", &[("title", &t.title)])
            }
            (Order::Less, Some(t)) => {
                self.magic_clip(&t, 0., false);
                self.dj.own.away.extend(youtube::artists(&t).into_iter().next());
                self.skip(1);
                tf("Entendido, menos de {artist}.", &[("artist", artist(&t))])
            }
        };
        self.dj.show_feed(ctx.time, Feed::Line(line));
    }
    /// What sounds and what's coming, as far as anyone would call it a set.
    fn set_songs(&self) -> Vec<Track> {
        let mut seen = HashSet::new();
        self.audio.now_playing.iter().chain(self.audio.upcoming.iter().map(|u| &u.track)).filter(|t| t.narration.is_none() && youtube::is_track(&t.uri) && seen.insert(t.uri.clone())).take(100).cloned().collect()
    }
    /// A request as someone who doesn't know what's playing would understand it.
    pub(super) fn told(&self, said: String) -> String {
        let Some(t) = self.audio.now_playing.as_ref().filter(|t| t.narration.is_none()) else { return said };
        let about = [("title", t.title.as_str()), ("artist", artist(t))];
        if wish::same_artist(&said) {
            return tf("Canciones de {artist}", &about);
        }
        // Its own sets it knows; of what was playing before them, nothing.
        if let Some(lively) = wish::mood(&said).filter(|_| self.audio.context_uri != URI) {
            return tf(if lively { "Canciones parecidas a «{title}» de {artist}, pero con más energía" } else { "Canciones parecidas a «{title}» de {artist}, pero más tranquilas" }, &about);
        }
        match Asked::from(Some(&said), &Asked::Anything, Some(&t.title)) {
            Asked::Like(_) => tf("Canciones parecidas a «{title}» de {artist}", &about),
            _ => said,
        }
    }
    /// What was asked: an order, or songs.
    pub(crate) fn dj_ask(&mut self, ctx: &mut Context, said: String) {
        if self.dj_chat(ctx, &said) {
            return;
        }
        self.dj.offer = None;
        match wish::Order::from(&said) {
            Some(order) => self.dj_obey(ctx, order, &said),
            None => self.dj_load(ctx, false, Some(said)),
        }
    }
}
fn magic_now() -> u64 {
    heard::now()
}
/// Who sings it, the first of them.
pub(super) fn artist(t: &Track) -> &str {
    t.artists.first().map_or(t.artist_names.as_str(), |a| a.name.as_str())
}
/// Why a song is there, in words.
pub fn reason(r: magic::Reason, title: &str, artist: &str) -> String {
    match r {
        magic::Reason::Back => tf("Hace tiempo que no escuchabas «{title}».", &[("title", title)]),
        magic::Reason::Hour => tf("A esta hora sueles escuchar a {artist}.", &[("artist", artist)]),
        magic::Reason::Liked => tf("{artist}, que siempre te gusta.", &[("artist", artist)]),
        magic::Reason::Because(song) => tf("Va bien con «{title}», que te gusta.", &[("title", &song)]),
        magic::Reason::New => tf("Algo nuevo para ti: {artist}.", &[("artist", artist)]),
    }
}
