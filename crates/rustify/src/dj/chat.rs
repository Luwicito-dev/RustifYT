//! What is said to it that isn't a request for music: a greeting, thanks, a yes to what it
//! offered. Spotify's DJ takes all of it for a song to look for.
use super::*;

#[derive(Debug, PartialEq)]
pub(super) enum Talk {
    Hello,
    How,
    Thanks,
    Who,
    Yes,
    No,
}

/// Only a whole message of these is talk: anything with a name in it is a request.
pub(super) fn talk(said: &str) -> Option<Talk> {
    let plain: String = said
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().filter(|w| !matches!(*w, "dj" | "x" | "oye" | "pues")).collect();
    Some(match words.join(" ").as_str() {
        "hola" | "holi" | "holaa" | "buenas" | "buenos dias" | "buenas tardes" | "buenas noches" | "hey" | "hello" | "hi" | "ey" | "que onda" => Talk::Hello,
        "como estas" | "hola como estas" | "que tal" | "hola que tal" | "como va" | "como te va" | "todo bien" | "how are you" => Talk::How,
        "gracias" | "muchas gracias" | "gracias crack" | "thanks" | "thank you" => Talk::Thanks,
        "quien eres" | "que eres" | "que puedes hacer" | "que sabes hacer" | "ayuda" | "help" => Talk::Who,
        "si" | "sii" | "dale" | "ok" | "okay" | "vale" | "claro" | "va" | "de una" | "si por favor" | "si porfa" | "yes" => Talk::Yes,
        "no" | "nop" | "nah" | "no gracias" | "mejor no" | "otra cosa" => Talk::No,
        _ => return None,
    })
}

impl Desk {
    /// What it would put on to begin: who is sounding, or what it knows of this hour.
    fn dj_proposal(&mut self) -> String {
        let artist = self.audio.now_playing.as_ref().filter(|t| t.narration.is_none()).map(|t| live::artist(t).to_owned());
        match artist.filter(|a| !a.is_empty()) {
            Some(a) => {
                self.dj.offer = Some(Some(tf("Más como {artist}", &[("artist", &a)])));
                tf("¿Te pongo algo en la línea de {artist}, o prefieres otra cosa?", &[("artist", &a)])
            }
            None => {
                self.dj.offer = Some(None);
                tr("¿Te pongo algo para empezar? También puedes decirme un artista o cómo te sientes.").into()
            }
        }
    }
    /// The first thing it says, when the panel opens without anything said yet.
    pub(super) fn dj_greet(&mut self, now: f64) {
        if !self.dj.prompt.is_empty() || self.dj.greeted || self.audio.context_uri == URI {
            return;
        }
        self.dj.greeted = true;
        let hello = home::greeting().unwrap_or(tr("Hola"));
        let line = format!("¡{hello}! {}", self.dj_proposal());
        self.dj.show_feed(now, Feed::Line(line.into()));
    }
    /// Answers talk. Whether it was.
    pub(super) fn dj_chat(&mut self, ctx: &mut Context, said: &str) -> bool {
        let Some(talk) = talk(said) else { return false };
        let offered = self.dj.offer.take();
        if talk == Talk::Yes {
            // A yes to nothing is left for Spotify.
            let Some(what) = offered else { return false };
            self.dj.draft.clear();
            self.dj_load(ctx, false, what);
            return true;
        }
        let reply = match talk {
            Talk::Hello => format!("¡{}! {}", tr("Hola"), self.dj_proposal()),
            Talk::How => format!("{} {}", tr("Muy bien, con ganas de poner música."), self.dj_proposal()),
            Talk::Thanks => tr("Para eso estoy. Dime cuando quieras cambiar de aires.").into(),
            Talk::Who => tr("Soy tu DJ. Pídeme un artista, una canción, un género o un ánimo, y yo armo la lista.").into(),
            _ => tr("Vale. ¿Qué te apetece entonces?").into(),
        };
        self.dj.draft.clear();
        self.dj.show_prompt(ctx.time, said);
        self.dj.show_feed(ctx.time, Feed::Line(reply.into()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn talk_is_told_apart_from_a_request() {
        assert_eq!(talk("¡Hola, DJ!"), Some(Talk::Hello));
        assert_eq!(talk("¿Cómo estás?"), Some(Talk::How));
        assert_eq!(talk("Sí, dale"), None);
        assert_eq!(talk("sí"), Some(Talk::Yes));
        for request in ["Hola Adele", "no surprises", "pon Gracias a la vida", "Melodic techno", "Yes - Roundabout"] {
            assert_eq!(talk(request), None, "{request}");
        }
    }
}
