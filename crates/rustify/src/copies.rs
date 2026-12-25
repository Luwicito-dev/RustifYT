//! The same song on both services: which copy sounds, how good it is next to the other, and
//! going from one to the other without losing the place.
use super::*;
use crate::global_search::{logo_sized, On};
use rustify_player::copies::{self, Choice};
use rustify_player::twin::{self, Service};
use rustify_youtube::engine;

/// The two copies of the song that's playing, as far as they're known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Both {
    pub spotify: Option<String>,
    pub youtube: Option<String>,
}
impl Both {
    fn of(uri: &str, twin: Option<String>) -> Self {
        match Service::of(uri) {
            Some(Service::Spotify) => Self { spotify: Some(uri.to_owned()), youtube: twin },
            Some(Service::YouTube) => Self { spotify: twin, youtube: Some(uri.to_owned()) },
            None => Self::default(),
        }
    }
    pub fn get(&self, s: Service) -> Option<&String> {
        if s == Service::Spotify { self.spotify.as_ref() } else { self.youtube.as_ref() }
    }
}
/// The four bars: all of them are the best there is of this song for these accounts. With
/// fewer, there's a better one.
pub fn bars(heard: f32, best: f32) -> usize {
    if heard <= 0. {
        0
    } else if heard * 1.12 >= best {
        4
    } else {
        ((heard / best * 4.).floor() as usize).clamp(1, 3)
    }
}
pub fn on(s: Service) -> On {
    if s == Service::Spotify { On::Spotify } else { On::YouTube }
}
fn name(s: Service) -> &'static str {
    if s == Service::Spotify { "Spotify" } else { "YouTube" }
}
pub fn premium(plan: &str) -> bool {
    plan.to_lowercase().contains("premium")
}

/// The search for the other copy of the song that plays.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub uri: String,
    busy: bool,
    pub done: bool,
    tries: u8,
    at: f64,
}

/// The mark of what magic shuffle chose: the sparks of its button, lit. They open as the
/// song arrives, and one shines after the other.
pub fn spark(ui: &mut Ui, c: Vec2, size: f32, key: impl std::hash::Hash) {
    let id = ui.make_id(("sparks", key));
    let still = ui.ctx.theme.reduce_motion;
    let open = if still { 1. } else { ui.ctx.animate_bool(id, true, Tuning::BOUNCY).clamp(0., 1.25) };
    let green = Color::hex(GREEN);
    // The large one a bit to the left and down, so both together are in the middle.
    let (big, small) = (c + vec2(-size * 0.1, size * 0.08), c + vec2(size * 0.36, -size * 0.34));
    let mut p = ui.painter();
    p.shadow(Rect::from_center_size(big, Vec2::splat(size * 0.42)), Corner::Capsule, size * 0.5, green.fade(0.75 * open.min(1.)));
    p.icon(big, size * 1.02 * open, Icon::Spark, green.lerp(WHITE, 0.12));
    p.icon(big, size * 0.44 * open, Icon::Spark, WHITE.fade(0.9));
    p.icon(small, size * 0.5 * (open * 1.6 - 0.6).max(0.), Icon::Spark, green.lerp(WHITE, 0.55));
}
/// A title, with its spark after the last letter if it was `chosen`.
/// Says where the spark is.
pub fn titled(ui: &mut Ui, a: Rect, title: &str, size: f32, weight: Weight, c: Color, chosen: bool) -> Option<Rect> {
    if !chosen {
        text(ui, a, title, size, weight, c);
        return None;
    }
    let (mark, gap) = ((size * 1.16).round(), size * 0.34);
    let room = (a.width() - mark - gap).max(10.);
    text(ui, rect(a.left(), a.top(), room, a.height()), title, size, weight, c);
    let wide = ui.ctx.measure(title, size, weight).x.min(room);
    let at = vec2(a.left() + wide + gap + mark * 0.5, a.center().y);
    spark(ui, at, mark, title);
    Some(Rect::from_center_size(at, Vec2::splat(mark + 6.)))
}
impl Desk {
    /// Over the spark, why the song was chosen.
    pub fn tell_why(&mut self, ui: &mut Ui, at: Option<Rect>, t: &Track) {
        let Some(at) = at else { return };
        let why = dj::why(self.reason(t), &t.title, &t.artist_names);
        let r = ui.interact(ui.make_id(("why", &t.uri)), at, Sense::Hover);
        if r.hovered {
            tooltip(ui.ctx, r.id, at, &why);
        }
    }
    /// What each service gives, and what was chosen by hand.
    fn account_choice(&self) -> Choice {
        let asks: f32 = match self.extra.audio_quality {
            AudioQuality::Low => 96.,
            AudioQuality::Normal => 160.,
            _ => 320.,
        };
        let spotify = match self.v.spotify_kbps {
            // One song that has less doesn't lower what Premium gives to the rest.
            seen if self.extra.spotify_premium => asks.max(seen.unwrap_or_default() as f32),
            Some(seen) => seen as f32,
            None => asks.min(160.),
        };
        // As `copies::score` counts them: AAC at 256 kbps, or Opus near 130.
        let youtube = if engine().is_premium() { 282. } else { 161. };
        let auto = !self.extra.own_copy && self.extra.audio_quality != AudioQuality::Low;
        Choice { auto, spotify, youtube, always: self.extra.service, picks: self.extra.copies.clone() }
    }
    /// Tells the player how to choose between copies, when that changes.
    pub fn prefer_sound(&mut self) {
        let old = &self.v.choice;
        let same = old.as_ref().is_some_and(|c| c.picks == self.extra.copies);
        let new = self.account_choice();
        if !same || old.as_ref().is_some_and(|c| (c.auto, c.spotify, c.youtube, c.always) != (new.auto, new.spotify, new.youtube, new.always)) {
            self.v.choice = Some(new.clone());
            self.player.send(PlayerCommand::Prefer(new));
        }
    }
    /// The service whose music sounds clearly better with these accounts, if either does.
    pub fn better_service(&self) -> Option<Service> {
        let c = self.v.choice.as_ref()?;
        if c.youtube > c.spotify * 1.12 {
            Some(Service::YouTube)
        } else if c.spotify > c.youtube * 1.12 {
            Some(Service::Spotify)
        } else {
            None
        }
    }
    /// YouTube's copies sound clearly better: they stand for the song in searches and mixes.
    pub fn youtube_better(&self) -> bool {
        !self.extra.mix_manual && match self.extra.service {
            Some(s) => s == Service::YouTube,
            None => self.extra.audio_quality != AudioQuality::Low && self.better_service() == Some(Service::YouTube),
        }
    }
    /// Notes the rate Spotify really gives.
    pub fn note_quality(&mut self) {
        if self.audio.opened.starts_with("spotify:track:") && self.v.connect_remote.is_empty() {
            if let Some(v) = copies::score(&self.audio.format_label) {
                self.v.spotify_kbps = Some(v as u32);
            }
        }
    }
    /// The service of the copy that sounds, which may not be the one it was chosen from. With
    /// nothing open yet, as when the app comes back paused, the one that will.
    pub fn heard_from(&self) -> Option<Service> {
        Service::of(&self.audio.opened).or_else(|| {
            let t = self.audio.now_playing.as_ref()?;
            let own = Service::of(&t.uri)?;
            if let Some(s) = self.extra.copies.get(&t.uri) {
                return Some(*s);
            }
            let both = self.both();
            Some(self.v.choice.as_ref().map_or(own, |c| c.plain(own, both.spotify.as_deref(), both.youtube.as_deref())))
        })
    }
    pub fn both(&self) -> Both {
        let Some(t) = &self.audio.now_playing else { return Both::default() };
        let twin = twin::known(&t.uri).flatten().map(|t| t.uri).or_else(|| {
            // What's open is another copy already.
            Some(self.audio.opened.clone()).filter(|o| *o != t.uri && Service::of(o).is_some() && Service::of(o) != Service::of(&t.uri))
        });
        Both::of(&t.uri, twin.filter(|_| !self.v.lone.contains(&t.uri)))
    }
    /// Finds the other copy once a song is really being heard, and measures both when it's asked.
    /// A song that sounds with nothing about to happen that has to be on time.
    pub fn steady(&self) -> bool {
        let a = &self.audio;
        // The card has the next song as soon as it begins.
        a.position_ms + 3_000 < a.duration_ms
            && a.is_playing() && !a.audio_loading && !a.switching && !self.extra.star_mode && self.v.best.is_none() && !self.dj.open && self.v.connect_remote.is_empty()
    }
    pub fn copies_tick(&mut self, ctx: &mut Context) {
        let failed = self.audio.switch_failed;
        if failed != self.v.switch_failed {
            if failed > self.v.switch_failed {
                if let Some(t) = &self.audio.now_playing {
                    self.extra.copies.remove(&t.uri);
                    self.v.lone.insert(t.uri.clone());
                }
                let sp = self.audio.now_playing.as_ref().and_then(|t| Both::of(&t.uri, twin::known(&t.uri).flatten().map(|w| w.uri)).spotify);
                let no = sp.is_some_and(|uri| self.audio.opened != uri && rustify_player::pace::refused(&uri));
                ctx.toast(Some(Icon::Info), if no { "Spotify no entrega esta canción: sigue con la de YouTube" } else { "La otra copia no está disponible: sigue sonando esta" });
            }
            self.v.switch_failed = failed;
        }
        // Chosen by hand and not here yet: it says so once, so that nobody presses again.
        if !self.audio.switching {
            self.v.switch_since = 0.;
        } else if self.v.switch_since == 0. {
            self.v.switch_since = ctx.time;
            ctx.request_repaint_after(Duration::from_millis(1600));
        } else if self.v.switch_since > 0. && ctx.time > self.v.switch_since + 1.5 {
            self.v.switch_since = -1.;
            let rest = rustify_core::spclient::resting().map_or(0, |r| r.as_secs() + 1);
            let say = if rest > 2 {
                tf("Spotify la entrega en unos {n} s: esta canción cambia sola", &[("n", &rest.to_string())])
            } else {
                tr("Trayendo la otra copia: esta canción cambia sola en cuanto llegue").to_owned()
            };
            ctx.toast(Some(Icon::Repeat), &say);
        }
        let Some(t) = self.audio.now_playing.clone() else { return };
        if !self.v.connect_remote.is_empty() || self.jobs.guest || Service::of(&t.uri).is_none() || t.narration.is_some() {
            return;
        }
        let l = &mut self.v.looked;
        if l.uri != t.uri {
            *l = Look { uri: t.uri.clone(), ..Default::default() };
        }
        // Songs passed over quickly aren't worth asking for. One that failed is asked again.
        let ready = !self.audio.audio_loading && self.audio.position_ms > 400;
        if l.busy || l.done || l.tries >= 4 || !ready || ctx.time < l.at {
            return;
        }
        (l.busy, l.tries) = (true, l.tries + 1);
        // Some lists don't say how long a song is; the one playing does.
        let mut t = t;
        if t.duration_ms == 0 {
            t.duration_ms = self.audio.duration_ms;
        }
        self.jobs.copies(t);
    }
    /// The search for the other copy ended, well or not.
    pub fn copies_looked(&mut self, ctx: &mut Context, uri: &str) {
        let l = &mut self.v.looked;
        if l.uri == uri {
            l.busy = false;
            l.done = twin::known(uri).is_some();
            l.at = ctx.time + 3. * l.tries as f64;
        }
    }
    /// What a copy is: as it was measured, or what the account gets from that service.
    fn what_it_is(&self, s: Service, uri: &str) -> String {
        if let Some(l) = copies::label(uri) {
            return l.replace("Ogg Vorbis", "Ogg");
        }
        let c = self.account_choice();
        match s {
            Service::Spotify => format!("Ogg {:.0} kbps", c.spotify),
            _ if c.youtube > 240. => "Opus 256 kbps".into(),
            _ => "Opus 128 kbps".into(),
        }
    }
    /// Goes on with that service's copy, from the same instant.
    pub fn switch_copy(&mut self, ctx: &mut Context, to: Service) {
        let Some(t) = self.audio.now_playing.clone() else { return };
        if !self.v.connect_remote.is_empty() {
            ctx.toast(Some(Icon::Info), "Suena en otro dispositivo: cámbialo desde aquí");
            return;
        }
        if self.heard_from() == Some(to) && !self.audio.switching {
            return;
        }
        let both = self.both();
        let c = self.account_choice();
        self.v.lone.remove(&t.uri);
        // What would play by itself needs no note.
        let own = Service::of(&t.uri).unwrap_or(to);
        if c.plain(own, both.spotify.as_deref(), both.youtube.as_deref()) == to {
            self.extra.copies.remove(&t.uri);
        } else {
            if self.extra.copies.len() > 4000 {
                self.extra.copies.clear();
            }
            self.extra.copies.insert(t.uri.clone(), to);
        }
        self.player.send(PlayerCommand::Switch(to));
        self.save();
    }
    /// Where songs are heard from: the best copy, one service for all, or as each was chosen.
    pub fn listen_on(&mut self, ui: &mut Ui, b: Rect) {
        let e = &self.extra;
        let mut at = if e.own_copy { 3 } else { [None, Some(Service::Spotify), Some(Service::YouTube)].iter().position(|s| *s == e.service).unwrap_or(0) };
        let last = if b.width() < 330. { "Original" } else { "La que elija" };
        let names = ["La mejor", "Spotify", "YouTube", last];
        if !ui.in_rect("listen-on", b, |ui| ui.add(Segmented::new(&mut at, &names).width(b.width()))).changed() {
            return;
        }
        self.extra.own_copy = at == 3;
        self.extra.service = [None, Some(Service::Spotify), Some(Service::YouTube), None][at];
        let song = self.audio.now_playing.clone().filter(|t| Service::of(&t.uri).is_some());
        if let Some(t) = &song {
            // It counts for the one playing too, whatever was said of it before.
            self.extra.copies.remove(&t.uri);
            self.v.lone.remove(&t.uri);
        }
        self.prefer_sound();
        // The best of the two at once too, when both are known.
        let both = self.both();
        let best = self.v.choice.as_ref().filter(|_| at == 0 && both.spotify.is_some() && both.youtube.is_some());
        let own = song.as_ref().and_then(|t| Service::of(&t.uri));
        let to = self.extra.service.or_else(|| Some(best?.plain(own?, both.spotify.as_deref(), both.youtube.as_deref())));
        if let (Some(s), true) = (to.filter(|_| song.is_some()), self.v.connect_remote.is_empty()) {
            if self.heard_from() != Some(s) {
                self.player.send(PlayerCommand::Switch(s));
            }
        }
        self.save();
    }
    /// Whether the best of the two copies is the other one, still on its way.
    pub fn better_coming(&self) -> Option<Service> {
        let both = self.both();
        let best = self.account_choice().best(both.spotify.as_ref()?, both.youtube.as_ref()?);
        let heard = self.heard_from()?;
        let free = self.extra.service.is_none() && !self.extra.own_copy;
        let by_hand = self.audio.now_playing.as_ref().is_some_and(|t| self.extra.copies.contains_key(&t.uri));
        (free && !by_hand && best != heard).then_some(best)
    }
    /// How what's heard compares with the best these accounts could have of this song.
    pub fn sound_level(&self) -> usize {
        let Some(heard) = copies::score(&self.audio.format_label) else { return 0 };
        let c = self.account_choice();
        let both = self.both();
        let mut best = heard;
        if let Some(s) = &both.spotify {
            best = best.max(c.sound(s));
            // A lower quality chosen in the settings leaves a better one out.
            if self.extra.audio_quality != AudioQuality::Lossless && self.extra.audio_quality != AudioQuality::Auto {
                best = best.max(if premium(&self.v.plan) { 320. } else { 160. });
            }
        }
        if let Some(y) = &both.youtube {
            best = best.max(c.sound(y));
        }
        bars(heard, best)
    }
    /// Both copies, what each one is, and which one sounds. One press goes to the other.
    pub fn copies_card(&mut self, ui: &mut Ui) {
        let both = self.both();
        let Some(t) = self.audio.now_playing.clone() else { return };
        if Service::of(&t.uri).is_none() || !self.v.connect_remote.is_empty() {
            return;
        }
        let heard = self.heard_from();
        let c = self.account_choice();
        let best = match (&both.spotify, &both.youtube) {
            (Some(s), Some(y)) => Some(c.best(s, y)),
            _ => None,
        };
        let a = row(ui, 66.);
        surface(ui, a, 20., 0.);
        let half = (a.width() - 12.) * 0.5;
        // A drop of the accent under the one that sounds.
        let at = if heard == Some(Service::YouTube) { 1. } else { 0. };
        let x = ui.ctx.animate(ui.make_id("copy-drop"), at, Tuning::new(0.34, 0.74));
        let drop = sub(a, 4. + x * (half + 4.), 4., half, 58.);
        if self.audio.switching {
            let k = 0.5 + 0.5 * (ui.ctx.time * 5.).sin() as f32;
            ui.painter().stroke(drop.expand(1.), 17., 1.6, accent_color().fade(0.3 + 0.6 * k));
            ui.ctx.request_repaint();
        }
        ui.painter().fill(drop, 16., accent_color().fade(0.2));
        ui.painter().stroke(drop, 16., 1.2, accent_color().fade(0.7));
        for (i, s) in [Service::Spotify, Service::YouTube].into_iter().enumerate() {
            let b = sub(a, 4. + i as f32 * (half + 4.), 4., half, 58.);
            let uri = both.get(s);
            let (r, h) = hit(ui, ("copy", i), b, &tf("Escuchar en {name}", &[("name", name(s))]));
            let there = uri.is_some() || heard == Some(s);
            if heard != Some(s) && there {
                ui.painter().fill(b, 16., Color::white(0.07 * h));
            }
            let base = ui.opacity;
            ui.opacity = base * if there { 1. } else { 0.45 };
            logo_sized(ui, vec2(b.left() + 21., b.center().y), on(s), 22.);
            let w = b.width() - 44.;
            text(ui, sub(b, 40., 9., w, 20.), name(s), 14., Weight::Semibold, WHITE);
            let what = match uri {
                Some(u) => self.what_it_is(s, u),
                None if self.v.lone.contains(&t.uri) => tr("No la encontramos").into(),
                None if self.v.looked.uri == t.uri && !self.v.looked.busy && (self.v.looked.done || self.v.looked.tries >= 4) => tr("Pulsa para buscarla").into(),
                None => tr("Buscando…").into(),
            };
            text(ui, sub(b, 40., 29., w, 18.), &what, 12., Weight::Regular, MUTED);
            if best == Some(s) {
                ui.painter().icon(vec2(b.right() - 14., b.top() + 17.), 12., Icon::Star, accent_color());
            }
            ui.opacity = base;
            if r.clicked() {
                if !there {
                    twin::again(&t.uri);
                }
                self.switch_copy(ui.ctx, s);
            }
        }
    }
    /// The two logos beside the song: the one that sounds is lit, and a press goes to the other.
    pub fn copy_switch(&mut self, ui: &mut Ui, at: Vec2, h: f32) -> f32 {
        let both = self.both();
        // One logo with both in it, as the song is one.
        let of_both = self.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_none() && Service::of(&t.uri).is_some());
        if !of_both || !self.v.connect_remote.is_empty() {
            return 0.;
        }
        let known = both.spotify.is_some() && both.youtube.is_some();
        let heard = self.heard_from();
        let w = h + 2.;
        let b = rect(at.x, at.y, w, h);
        let other = if heard == Some(Service::Spotify) { Service::YouTube } else { Service::Spotify };
        let (r, hot) = hit(ui, "copy-switch", b.expand(2.), &tf("Pasar a {name}", &[("name", name(other))]));
        let x = ui.ctx.animate(ui.make_id("copy-at"), (heard == Some(Service::YouTube)) as u32 as f32, Tuning::new(0.32, 0.7));
        let down = press(ui, &r);
        let base = ui.opacity;
        ui.opacity = base * if self.audio.switching { 0.45 + 0.55 * (ui.ctx.time * 6.).sin().abs() as f32 } else { 1. };
        ui.painter().shadow(Rect::from_center_size(b.center(), vec2(h * 0.7, h * 0.7)), Corner::Capsule, h * 0.4, Color::hex(if x > 0.5 { 0xff0033 } else { GREEN }).fade(0.18 + 0.3 * hot));
        if known {
            // The cut leans to the one that doesn't sound, and slides over to change.
            brand::switch(ui, b.center(), h - down, x);
        } else {
            logo_sized(ui, b.center(), if x > 0.5 { On::YouTube } else { On::Spotify }, h - down);
        }
        ui.opacity = base;
        if self.audio.switching {
            ui.ctx.request_repaint();
        }
        if r.clicked() {
            self.switch_copy(ui.ctx, other);
        }
        w
    }
    /// Opens the settings where that is.
    pub fn settings_at(&mut self, ctx: &mut Context, tab: usize) {
        self.v.pop = None;
        self.v.expanded = false;
        self.v.fullscreen = false;
        self.v.settings_tab = tab;
        if self.route != Route::Settings {
            self.v.next_transition = Some(Transition::SlideX(1.0));
            self.go(Route::Settings);
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn four_bars_are_the_best_there_is() {
        // Free on both: neither has anything better.
        assert_eq!((bars(160., 161.), bars(161., 161.)), (4, 4));
        // A lower quality chosen, and Premium's FLAC left aside for YouTube's.
        assert_eq!(bars(96., 160.), 2);
        assert_eq!(bars(161., 1000.), 1);
        assert_eq!(bars(161., 282.), 2);
        assert_eq!(bars(0., 160.), 0);
        assert_eq!(bars(1000., 1000.), 4);
    }
    #[test]
    fn each_copy_goes_with_its_service() {
        let b = Both::of("youtube:track:a", Some("spotify:track:b".into()));
        assert_eq!(b.get(Service::Spotify).unwrap(), "spotify:track:b");
        assert_eq!(b.get(Service::YouTube).unwrap(), "youtube:track:a");
        assert_eq!(Both::of("local:x", None), Both::default());
    }
}
