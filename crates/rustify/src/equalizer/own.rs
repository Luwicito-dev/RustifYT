//! The equalizer of each song, apart from the one all the others share.
use super::*;

/// How a song was left.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Own {
    pub(super) profile: Profile,
    /// Whose it is, to list it.
    pub song: Option<Box<Track>>,
}
impl Extras {
    /// Puts in place the equalizer of a song that has its own, or everybody's. The one of the
    /// rest waits in `eq_base` meanwhile. Whether anything changed.
    pub fn eq_follow(&mut self, song: Option<&str>) -> bool {
        let song = song.filter(|u| self.eq_songs.contains_key(*u));
        if self.eq_song.as_deref() == song {
            return false;
        }
        if self.eq_song.take().is_some() {
            if let Some(base) = self.eq_base.take() {
                self.restore_profile(base);
            }
        }
        if let Some(uri) = song {
            self.eq_base = Some(self.profile());
            self.restore_profile(self.eq_songs[uri].profile.clone());
            self.eq_song = Some(uri.to_owned());
        }
        true
    }
    /// What was changed is this song's alone: `before` is still everybody's.
    fn eq_keep(&mut self, song: &Track, before: Profile) {
        if self.eq_song.as_deref() != Some(&song.uri) {
            self.eq_base = Some(before);
            self.eq_song = Some(song.uri.clone());
        }
        self.eq_songs.insert(song.uri.clone(), Own { profile: self.profile(), song: Some(Box::new(song.clone())) });
    }
}
/// The ready made ones that are offered at a touch, by their place in `EQ_PRESETS`.
const QUICK: [(&str, usize); 9] = [("Plano", 0), ("Graves", 2), ("Brillo", 19), ("Voces", 21), ("Pop", 14), ("Rock", 16), ("Electronic", 7), ("Hip-Hop", 8), ("Acoustic", 1)];

impl Desk {
    /// The song that sounds brings its own equalizer, unless everybody's is on screen.
    pub fn follow_eq(&mut self, frame: u64) {
        let general = self.v.eq.general.is_some_and(|f| f + 1 >= frame) || self.remote_target().is_some();
        let song = self.audio.now_playing.as_ref().map(|t| t.uri.clone()).filter(|_| !general);
        if self.extra.eq_follow(song.as_deref()) {
            self.player.equalizer().configure(self.extra.eq_config());
            (self.v.eq.undo, self.v.eq.dragging) = (None, false);
        }
    }
    pub(super) fn general_eq(&mut self, frame: u64) {
        self.v.eq.general = Some(frame);
        self.follow_eq(frame);
    }
    pub fn open_eq(&mut self, now: f64) {
        if !self.v.expanded {
            self.expand_player(now);
        }
        self.v.eq.all = false;
        self.v.pane = Pane::Equalizer;
    }
    pub fn eq_pane(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        ScrollArea::new().id("eq-song").height(h).fade(6., 18.).show(ui, |ui| {
            ui.spacing = 9.;
            self.eq_song(ui);
            self.eq_list(ui);
            ui.space(18.);
        });
    }
    fn eq_song(&mut self, ui: &mut Ui) {
        let song = self.audio.now_playing.clone();
        if song.is_none() || self.remote_target().is_some() {
            para(ui, if song.is_none() { "Pon una canción para darle su propio ecualizador." } else { "La música suena en otro aparato: esto solo cambia en este." });
            self.v.eq.all = true;
        }
        let mut scope = self.v.eq.all as usize;
        let a = row(ui, 36.);
        ui.in_rect("eq-scope", a, |ui| ui.add(Segmented::new(&mut scope, &["Esta canción", "Toda la música"]).width(a.width())));
        if song.is_some() {
            self.v.eq.all = scope == 1;
        }
        let song = song.filter(|_| !self.v.eq.all);
        if song.is_none() {
            self.general_eq(ui.ctx.frame);
        } else {
            self.v.eq.general = None;
            self.follow_eq(ui.ctx.frame);
        }
        let own = song.as_ref().is_some_and(|t| self.extra.eq_song.as_deref() == Some(&t.uri));
        let before = self.extra.profile();
        let mut held = false;

        let a = row(ui, 62.);
        surface(ui, a, 20., 0.);
        let (title, line) = match &song {
            Some(t) => {
                self.cover(ui, sub(a, 8., 8., 46., 46.), &t.art, false, Icon::Music);
                (t.title.as_str(), if own { "Con su propio ecualizador" } else { "Suena como todas" })
            }
            None => {
                ui.painter().icon(vec2(a.left() + 31., a.center().y), 24., Icon::Equalizer, accent_color());
                ("Toda la música", "Las que tienen el suyo no cambian")
            }
        };
        text(ui, sub(a, 66., 10., a.width() - 140., 23.), title, 15., Weight::Semibold, text_color());
        text(ui, sub(a, 66., 32., a.width() - 140., 19.), line, 12.5, Weight::Regular, if own { accent_color() } else { MUTED });
        ui.in_rect("eq-song-on", sub(a, a.width() - 66., 17., 54., 28.), |ui| ui.add(Toggle::new(&mut self.extra.eq_enabled).scale(0.86)));

        let a = row(ui, 235.);
        let on = ui.ctx.animate_bool(ui.make_id("eq-lit"), self.extra.eq_enabled, Tuning::SMOOTH);
        let mut cfg = self.extra.eq_config();
        if self.chart(ui, a, &mut cfg, 0.48 + 0.52 * on, &mut held) {
            self.extra.eq_gains = BASIC.map(|i| cfg.gains[i]);
            if self.extra.eq_pro {
                self.extra.eq_detail = DETAIL.map(|i| cfg.gains[i]);
            }
            (self.extra.eq_name, self.extra.eq_preset, self.extra.eq_enabled) = (None, EQ_CUSTOM, true);
        }
        let a = row(ui, 3. * 58. + 14.);
        let w = (a.width() - 14.) / 3.;
        for (n, (name, i)) in QUICK.into_iter().enumerate() {
            let b = sub(a, (n % 3) as f32 * (w + 7.), (n / 3) as f32 * 65., w, 58.);
            let name = tr(name);
            let (r, h) = hit(ui, ("eq-tile", n), b, name);
            let lit = self.extra.eq_enabled && self.extra.eq_name.is_none() && self.extra.eq_preset == i;
            let b = b.shrink(1.5 * press(ui, &r));
            surface(ui, b, 17., h);
            if lit {
                ui.painter().stroke(b, 17., 1.6, accent_color());
            }
            let ink = if lit { accent_color() } else { WHITE.fade(0.55 + 0.4 * h) };
            let mut p = ui.painter();
            let at = |k: usize| vec2(b.left() + 14. + (b.width() - 28.) * k as f32 / 5., b.top() + 20. - EQ_PRESETS[i].1[k] * 1.9);
            for k in 1..EQ_BANDS {
                p.line(at(k - 1), at(k), 2., ink);
            }
            center(ui, sub(b, 4., 34., b.width() - 8., 20.), name, 12.5, Weight::Semibold, if lit { accent_color() } else { text_color() });
            if r.clicked() {
                self.extra.preset(i);
                self.extra.eq_enabled = true;
            }
        }
        let mut dropped = false;
        let a = row(ui, 38.);
        let half = (a.width() - 7.) * 0.5;
        if own {
            dropped = pill(ui, "eq-drop", sub(a, 0., 0., half, 38.), "Como todas", Some(Icon::Repeat), false);
        }
        let b = if own { sub(a, half + 7., 0., half, 38.) } else { a };
        if pill(ui, "eq-more", b, "Más ajustes", Some(Icon::Sliders), false) {
            self.settings_at(ui.ctx, 0);
        }
        let changed = before != self.extra.profile();
        if dropped {
            if let Some(t) = &song {
                self.extra.eq_songs.remove(&t.uri);
            }
            self.follow_eq(ui.ctx.frame);
            self.save();
        } else if changed {
            if let Some(t) = &song {
                self.extra.eq_keep(t, before);
            }
            self.player.equalizer().configure(self.extra.eq_config());
            ui.ctx.request_repaint();
        }
        if !held && (changed || self.v.eq.dragging) {
            self.save();
        }
        self.v.eq.dragging = held;
    }
    /// The songs that have their own.
    fn eq_list(&mut self, ui: &mut Ui) {
        if self.extra.eq_songs.is_empty() {
            return;
        }
        heading(ui, "Con su propio ecualizador");
        let name = |o: &Own| o.song.as_ref().map(|t| t.title.to_lowercase());
        let mut songs: Vec<(String, Own)> = self.extra.eq_songs.iter().map(|(u, o)| (u.clone(), o.clone())).collect();
        songs.sort_by(|(u, a), (v, b)| (name(a), u).cmp(&(name(b), v)));
        for (uri, own) in songs {
            let a = row(ui, 52.);
            let (true, Some(t)) = (a.intersects(&ui.clip), &own.song) else { continue };
            let (r, h) = hit(ui, ("eq-kept", &uri), a, &t.title);
            surface(ui, a, 16., h * 0.6);
            self.cover(ui, sub(a, 7., 7., 38., 38.), &t.art, false, Icon::Music);
            let w = a.width() - 54. - 96.;
            text(ui, sub(a, 54., 7., w, 21.), &t.title, 13.5, Weight::Semibold, if self.current(&uri) { accent_color() } else { text_color() });
            text(ui, sub(a, 54., 26., w, 18.), &t.artist_names, 12., Weight::Regular, MUTED);
            // Its curve, small.
            let c = own.profile.curve.basic;
            let at = |k: usize| vec2(a.right() - 92. + 9. * k as f32, a.center().y - c[k] * 1.9);
            let mut p = ui.painter();
            for k in 1..c.len() {
                p.line(at(k - 1), at(k), 2., accent_color());
            }
            if icon(ui, ("eq-forget", &uri), sub(a, a.width() - 38., 9., 34., 34.), Icon::Close, "Como todas", false) {
                self.extra.eq_songs.remove(&uri);
                self.follow_eq(ui.ctx.frame);
                self.save();
            } else if r.clicked() {
                self.single(t);
            }
        }
    }
}

#[test]
fn a_song_brings_its_equalizer_and_takes_it_away() {
    let song = |uri: &str| Track { uri: uri.into(), title: uri.into(), ..Default::default() };
    let mut e = Extras::default();
    e.eq_enabled = true;
    e.preset(2);
    let all = e.profile();
    // It's changed while "a" sounds, only for it.
    let before = e.profile();
    e.preset(19);
    e.eq_keep(&song("a"), before);
    let a = e.profile();
    assert!(e.eq_follow(Some("b")) && e.profile() == all);
    assert!(!e.eq_follow(None));
    assert!(e.eq_follow(Some("a")) && e.profile() == a);
    // Closed in the middle of it, and opened again: everybody's is what there is.
    let mut e: Extras = serde_json::from_slice(&serde_json::to_vec(&e).unwrap()).unwrap();
    e.validate_eq();
    assert_eq!(e.profile(), all);
    assert!(e.eq_follow(Some("a")) && e.profile() == a);
    // Another output keeps everybody's, not the song's.
    e.switch_eq_output(Some("Headphones".into()));
    assert_eq!(e.profile(), all);
    e.eq_follow(Some("a"));
    e.eq_songs.remove("a");
    assert!(e.eq_follow(Some("a")) && e.profile() == all);
}
