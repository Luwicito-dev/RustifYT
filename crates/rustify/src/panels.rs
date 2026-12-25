//! Small glass panels that open from a control: the two accounts, and what's being heard.
use super::*;
use global_search::{logo_sized, On};
use rust_glass::context::Order;
use rustify_youtube::engine;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Pop {
    Accounts,
    Sound,
    Lyrics,
}
impl Desk {
    pub fn toggle_pop(&mut self, pop: Pop, anchor: Rect) {
        self.v.pop_at = anchor;
        self.v.pop = if self.v.pop == Some(pop) { None } else { Some(pop) };
    }
    /// A panel of that size by `v.pop_at`, on the side of it with room.
    fn popover(&mut self, ctx: &mut Context, bar: Rect, pop: Pop, size: Vec2, f: impl FnOnce(&mut Self, &mut Ui)) {
        let open = self.v.pop == Some(pop);
        let t = ctx.animate_bool(Id::new(("pop", pop)), open, Tuning::new(0.26, 0.86));
        if t < 0.004 && !open {
            return;
        }
        let (s, at) = (ctx.screen, self.v.pop_at);
        // Never over the player: the song it's about stays in sight.
        let low = bar.center().y > s.height() * 0.5;
        let (up, down) = if low { (44., bar.top() - 10.) } else { (bar.bottom() + 10., s.height() - 10.) };
        let h = size.y.min(down - up);
        let x = (at.center().x - size.x * 0.5).clamp(14., (s.width() - size.x - 14.).max(14.));
        let above = at.center().y > s.height() * 0.5;
        let y = if above { at.top() - h - 12. } else { at.bottom() + 10. };
        let slide = (1. - t) * if above { 12. } else { -12. };
        // How the lyrics look, beside them: that's what one is trying out.
        let words = self.v.pane_rect;
        let beside = pop == Pop::Lyrics && self.v.pane == Pane::Lyrics && words.width() > 1.;
        let (x, y) = match words.left() - size.x - 10. {
            left if beside && left > 10. => (left, words.top()),
            _ if beside && words.right() + size.x + 20. < s.width() => (words.right() + 10., words.top()),
            _ => (x, y),
        };
        let area = rect(x, y.clamp(up, (down - h).max(up)) + slide, size.x, h);
        // Taken elsewhere by its upper part, it opens there from then on.
        let name = format!("Pop {pop:?}");
        let moves = pop != Pop::Accounts;
        let mut area = area;
        let (w, tall) = (s.width(), s.height());
        if !open {
            self.v.pop_grab = None;
        } else if let Some((grab, p)) = self.v.pop_grab.zip(ctx.input.pointer) {
            let to = p - grab;
            if self.v.panes_at.contains_key(&name) || (to - area.min).length() > 5. {
                self.v.panes_at.insert(name.clone(), ((to.x + size.x * 0.5) / w, to.y / tall));
            }
            ctx.request_repaint();
        }
        let moved = self.v.panes_at.get(&name).copied().filter(|_| moves);
        if let Some((x, y)) = moved {
            let x = (x * w - size.x * 0.5).clamp(10., (w - size.x - 10.).max(10.));
            area = rect(x, (y * tall).clamp(up, (down - h).max(up)), size.x, h);
        }
        if open && moved.is_none() && ctx.pressed_outside(area) && !ctx.input.pointer.is_some_and(|p| at.contains(p)) {
            self.v.pop = None;
        }
        Panel::new(("pop", pop), area)
            .order(Order::Popover)
            .material(ctx.theme.thick)
            .presence(t.clamp(0., 1.))
            .corner(32.)
            .padding(18.)
            .show(ctx, |ui| {
                ui.enabled &= open;
                if moves {
                    let grab = ui.interact(ui.make_id("pop-grab"), rect(area.left(), area.top(), area.width(), 44.), Sense::Drag);
                    if grab.pressed {
                        self.v.pop_grab = ui.ctx.input.pointer.map(|p| p - area.min);
                    }
                    if !grab.held {
                        self.v.pop_grab = None;
                    }
                    let button = ui.ctx.input.pointer.is_some_and(|p| at.contains(p));
                    if self.v.right_twice && (grab.hovered || button) {
                        self.v.panes_at.remove(&name);
                    }
                }
                f(self, ui)
            });
    }
    pub fn pops(&mut self, ctx: &mut Context, bar: Rect) {
        self.popover(ctx, bar, Pop::Accounts, vec2(344., 262.), Self::accounts_panel);
        // As tall as what's in it was last frame, so nothing is cut at the bottom.
        let h = if self.v.sound_height > 0. { self.v.sound_height + 36. } else { 540. };
        self.popover(ctx, bar, Pop::Sound, vec2(344., h), Self::sound_scroll);
        let h = if self.v.lyrics_height > 0. { self.v.lyrics_height + 72. } else { 540. };
        self.popover(ctx, bar, Pop::Lyrics, vec2(356., h), Self::lyrics_panel);
    }

    /// Both accounts, side by side, for the corner of the window.
    pub fn account_faces(&mut self, ui: &mut Ui, right: Vec2) -> Rect {
        let (linked, guest) = (self.linked(), self.jobs.guest);
        let theirs = Rect::from_center_size(right - vec2(20., 0.), vec2(38., 38.));
        let ours = theirs.translate(vec2(-43., 0.));
        let all = ours.union(theirs).expand(3.);
        let (r, h) = hit(ui, "me", all, "Tus cuentas");
        surface(ui, all, 23., h);
        let mine = self.spotify_face().filter(|_| !guest);
        let other = self.youtube_face().filter(|_| linked);
        self.account_face(ui, ours.shrink(2.), On::Spotify, mine, !guest);
        self.account_face(ui, theirs.shrink(2.), On::YouTube, other, linked);
        if r.hovered && self.v.pop.is_none() {
            tooltip(ui.ctx, r.id, all, "Tus cuentas");
        }
        if r.clicked() {
            self.toggle_pop(Pop::Accounts, all);
        }
        all
    }
    /// Whose account it is, with the service's logo under it. With nobody in it, the logo is all there is.
    pub fn account_face(&mut self, ui: &mut Ui, b: Rect, on: On, face: Option<ImageSet>, linked: bool) {
        let (c, size) = (b.center(), b.width());
        let how = look::style().faces;
        if !linked || how == 2 {
            logo_sized(ui, c, on, size);
            if linked {
                let mark = b.max - vec2(size, size) * 0.13;
                ui.painter().fill(Rect::from_center_size(mark, vec2(size, size) * 0.42), Corner::Capsule, Color::hex(0x17151f));
                ui.painter().icon(mark, size * 0.3, Icon::Check, WHITE);
            }
            return;
        }
        match face {
            Some(art) => self.cover(ui, b, &art, true, Icon::User),
            None => {
                ui.painter().fill(b, Corner::Capsule, Color::white(0.1));
                ui.painter().icon(c, size * 0.5, Icon::User, WHITE);
            }
        }
        if how == 0 {
            let mark = b.max - vec2(size, size) * 0.12;
            ui.painter().fill(Rect::from_center_size(mark, vec2(size, size) * 0.46), Corner::Capsule, Color::hex(0x17151f));
            logo_sized(ui, mark, on, size * 0.38);
        }
    }
    pub fn linked(&self) -> bool {
        // The gallery has an invented account.
        engine().signed_in() || cfg!(test) && self.extra.youtube_me.is_some()
    }
    fn spotify_face(&self) -> Option<ImageSet> {
        match self.pages.get(&Route::Profile)?.as_ref() {
            Page::Profile(user) => Some(user.avatar.clone()),
            _ => None,
        }
    }
    pub fn youtube_face(&self) -> Option<ImageSet> {
        let (_, photo) = self.extra.youtube_me.as_ref()?;
        (!photo.is_empty()).then(|| ImageSet {
            sources: vec![rustify_core::catalog::ImageSource { url: photo.clone(), width: None, height: None }],
        })
    }
    /// Asks YouTube whose account it is, to show it.
    pub fn youtube_who(&self) {
        if !engine().signed_in() {
            return;
        }
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let who = engine().run(async { rustify_youtube::ytm::account(engine().api()).await }).await;
            if let Ok((name, photo)) = who {
                jobs.send(Event::YouTubeWho(name.unwrap_or_default(), photo.unwrap_or_default()));
            }
        });
    }
    fn accounts_panel(&mut self, ui: &mut Ui) {
        ui.spacing = 0.;
        let linked = self.linked();
        let a = row(ui, 26.);
        text(ui, a, "Tus cuentas", 18., Weight::Bold, WHITE);
        ui.space(8.);
        let name = match self.pages.get(&Route::Profile).map(AsRef::as_ref) {
            Some(Page::Profile(user)) => user.display_name.clone(),
            _ => "Spotify".into(),
        };
        let guest = self.jobs.guest;
        let plan = if self.v.plan.is_empty() { tr("Connected").into() } else { capital(&self.v.plan) };
        let face = self.spotify_face().filter(|_| !guest);
        let (name, state) = if guest { ("Spotify".into(), tr("Pulsa para iniciar sesión").into()) } else { (name, format!("Spotify · {plan}")) };
        if self.account_row(ui, On::Spotify, &name, &state, face, !guest) {
            if guest {
                self.v.logout = true;
            } else {
                self.settings_at(ui.ctx, 5);
            }
        }
        ui.space(8.);
        let name = self.extra.youtube_me.as_ref().map(|m| m.0.clone()).filter(|n| linked && !n.is_empty());
        let state = if self.v.youtube_busy {
            "Entra en la ventana de Google"
        } else if !linked {
            "Pulsa para iniciar sesión"
        } else if engine().lapsed() {
            "Tu sesión terminó: entra otra vez"
        } else if engine().is_premium() {
            "YouTube Music · Premium"
        } else if engine().standing() == rustify_youtube::Standing::Free {
            "YouTube Music · Sin Premium"
        } else {
            "YouTube Music · Conectada"
        };
        let face = self.youtube_face().filter(|_| linked);
        let name = name.unwrap_or_else(|| "YouTube Music".into());
        if self.account_row(ui, On::YouTube, &name, state, face, linked) {
            if linked && !engine().lapsed() {
                self.settings_at(ui.ctx, 5);
            } else {
                self.youtube_sign_in();
            }
        }
        ui.space(12.);
        let a = row(ui, 38.);
        if pill(ui, "to-settings", a, tr("Settings"), Some(Icon::Gear), false) {
            self.v.pop = None;
            self.settings_at(ui.ctx, 5);
        }
    }
    fn account_row(&mut self, ui: &mut Ui, on: On, name: &str, state: &str, face: Option<ImageSet>, linked: bool) -> bool {
        let a = row(ui, 62.);
        let (r, h) = hit(ui, ("account", name, state), a, name);
        surface(ui, a, 18., h * 0.6);
        let b = sub(a, 11., 9., 44., 44.);
        self.account_face(ui, b, on, face, linked);
        let w = a.width() - 108.;
        text(ui, sub(a, 68., 10., w, 23.), name, 15.5, Weight::Semibold, WHITE);
        text(ui, sub(a, 68., 32., w, 20.), state, 13., Weight::Regular, MUTED);
        if linked {
            ui.painter().icon(vec2(a.right() - 22., a.center().y), 17., Icon::Check, Color::hex(GREEN));
        }
        r.clicked()
    }

    /// Under the artist: where the song comes from and how good it sounds.
    pub fn sound_chip(&mut self, ui: &mut Ui, at: Vec2, width: f32, t: &Track) -> f32 {
        if self.extra.sound_label == 2 {
            return 0.;
        }
        let local = local_files::is_local_uri(&t.uri);
        let format = self.audio.format_label.clone();
        let quality = Quality::of(&format);
        let words = match (&quality, self.extra.sound_label) {
            (Some(_), 1) => format.replace(" · 48.0 kHz", "").replace(" · 44.1 kHz", ""),
            (Some(q), _) => tr(q.name()).to_owned(),
            (None, _) if local => tr("Local Files").to_owned(),
            (None, _) if self.heard_on(&t.uri) == On::YouTube => "YouTube Music".to_owned(),
            (None, _) => "Spotify".to_owned(),
        };

        let w = ui.ctx.measure(&words, 11.5, Weight::Medium).x;
        let lead = if local { 9. } else { 22. };
        let b = rect(at.x, at.y, (w + lead + 10.).min(width), 20.);
        let (r, h) = hit(ui, "sound", b.expand(2.), "Sonido");
        ui.painter().fill(b, Corner::Capsule, Color::white(0.075 + 0.075 * h));
        if !local {
            let on = self.heard_on(&t.uri);
            logo_sized(ui, vec2(b.left() + 11., b.center().y), on, 12.5);
        }
        text(ui, sub(b, lead, 0., b.width() - lead - 6., 20.), &words, 11.5, Weight::Medium, MUTED.lerp(WHITE, h));
        if r.clicked() {
            self.toggle_pop(Pop::Sound, b);
        }
        b.width()
    }
    /// Where the sound comes from, which may not be where the song was chosen.
    fn heard_on(&self, uri: &str) -> On {
        if let Some(s) = self.heard_from() {
            return copies::on(s);
        }
        let format = &self.audio.format_label;
        if ["Opus", "AAC"].iter().any(|f| format.starts_with(f)) {
            On::YouTube
        } else if ["Ogg", "FLAC"].iter().any(|f| format.starts_with(f)) || !youtube::is_youtube(uri) {
            On::Spotify
        } else {
            On::YouTube
        }
    }
    fn sound_panel(&mut self, ui: &mut Ui) {
        ui.spacing = 0.;
        let a = row(ui, 26.);
        text(ui, a, "Sonido", 18., Weight::Bold, WHITE);
        ui.space(6.);
        let Some(t) = self.audio.now_playing.clone() else {
            para(ui, "Pon una canción para ver cómo suena.");
            return;
        };
        let format = self.audio.format_label.clone();
        let quality = Quality::of(&format);
        let a = row(ui, 84.);
        surface(ui, a, 18., 0.1);
        let name = quality.map_or("Preparando…", Quality::name);
        text(ui, sub(a, 16., 10., 200., 28.), name, 20., Weight::Bold, WHITE);
        let on = self.heard_on(&t.uri);
        if !local_files::is_local_uri(&t.uri) {
            logo_sized(ui, vec2(a.right() - 27., a.top() + 25.), on, 24.);
        }
        let swapped = !local_files::is_local_uri(&t.uri) && (on == On::YouTube) != youtube::is_youtube(&t.uri);
        let by_hand = self.extra.copies.contains_key(&t.uri);
        let format = match swapped {
            _ if self.better_coming().is_some() => tf("{format} · viene la de {name}", &[("format", &format), ("name", if self.better_coming() == Some(rustify_player::twin::Service::Spotify) { "Spotify" } else { "YouTube" })]),
            true if !by_hand && self.sound_level() == 4 => tf("{format} · la mejor copia", &[("format", &format)]),
            _ if by_hand => tf("{format} · elegida por ti", &[("format", &format)]),
            _ => format,
        };
        text(ui, sub(a, 16., 37., a.width() - 32., 20.), &format, 13., Weight::Regular, MUTED);
        let level = self.sound_level();
        let gap = 5.;
        let each = (a.width() - 32. - gap * 3.) / 4.;
        for i in 0..4 {
            let b = sub(a, 16. + i as f32 * (each + gap), 66., each, 5.);
            let lit = ui.ctx.animate_bool(ui.make_id(("level", i)), i < level, Tuning::SMOOTH);
            ui.painter().fill(b, Corner::Capsule, Color::white(0.12).lerp(accent_color(), lit.clamp(0., 1.)));
        }
        ui.space(8.);
        self.copies_card(ui);
        ui.space(8.);
        if let Some(why) = self.why_this_sound(&t) {
            para(ui, &why);
            ui.space(8.);
        }
        let a = row(ui, 24.);
        text(ui, a, tr("Streaming quality"), 13., Weight::Semibold, MUTED);
        let mut quality = self.extra.audio_quality.index();
        let labels: Vec<&str> = AudioQuality::ALL.iter().map(|q| tr(q.label())).collect();
        let w = ui.available_width();
        if ComboBox::new(&mut quality, &labels).width(w).max_height(220.).show(ui) {
            self.set_quality(AudioQuality::from_index(quality));
        }
        ui.space(12.);
        let a = row(ui, 24.);
        text(ui, a, "Etiqueta en el reproductor", 13., Weight::Semibold, MUTED);
        let labels = ["Simple", "Detallada", "Oculta"];
        if ui.add(Segmented::new(&mut self.extra.sound_label, &labels).width(w)).changed() {
            self.save();
        }
        ui.space(10.);
        let a = row(ui, 24.);
        text(ui, a, "Escuchar todo en", 13., Weight::Semibold, MUTED);
        let a = row(ui, 36.);
        self.listen_on(ui, a);
        ui.space(12.);
        let a = row(ui, 36.);
        let half = (a.width() - 8.) * 0.5;
        if pill(ui, "pop-eq", sub(a, 0., 0., half, 36.), tr("Equalizer"), Some(Icon::Sliders), self.extra.eq_enabled) {
            self.settings_at(ui.ctx, 0);
        }
        if pill(ui, "pop-out", sub(a, half + 8., 0., half, 36.), "Salida", Some(Icon::Devices), false) {
            self.v.pop = None;
            self.v.pane = Pane::AudioOutput;
            self.jobs.outputs();
        }
    }
    /// What can be done for this song to sound better, if there's something.
    pub fn why_this_sound(&self, t: &Track) -> Option<String> {
        if local_files::is_local_uri(&t.uri) || !(1..4).contains(&self.sound_level()) {
            return None;
        }
        let both = self.both();
        let full = matches!(self.extra.audio_quality, AudioQuality::Auto | AudioQuality::Lossless);
        if !full {
            return Some(tr("Tienes elegida una calidad más baja que la que da tu cuenta.").into());
        }
        (both.spotify.is_some() && both.youtube.is_some()).then(|| {
            let other = if self.heard_on(&t.uri) == On::YouTube { "Spotify" } else { "YouTube" };
            if self.extra.service.is_some() {
                let mine = if other == "Spotify" { "YouTube" } else { "Spotify" };
                return tf("Escuchas todo en {mine}. La copia de {other} suena algo mejor.", &[("mine", mine), ("other", other)]);
            }
            tf("La copia de {other} suena mejor. Púlsala para cambiar.", &[("other", other)])
        })
    }
    /// Scrolls only where the window is too short for all of it.
    fn sound_scroll(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        ScrollArea::new().id("sound-pop").height(h).show(ui, |ui| {
            self.sound_panel(ui);
            let tall = ui.used().height().ceil();
            if (tall - self.v.sound_height).abs() > 0.5 {
                self.v.sound_height = tall;
                ui.ctx.request_repaint();
            }
        });
    }
    fn lyrics_panel(&mut self, ui: &mut Ui) {
        let a = row(ui, 26.);
        text(ui, a, "Estilo de la letra", 18., Weight::Bold, WHITE);
        let h = ui.available_height();
        ScrollArea::new().id("lyric-options").height(h).show(ui, |ui| {
            self.lyric_options(ui);
            let tall = ui.used().height().ceil();
            if (tall - self.v.lyrics_height).abs() > 0.5 {
                self.v.lyrics_height = tall;
                ui.ctx.request_repaint();
            }
        });
    }
    /// A row for a choice: its name beside it, or above where there's little room.
    pub fn choice(&self, ui: &mut Ui, label: &str) -> Rect {
        if ui.available_width() > 420. {
            return self.setting(ui, label);
        }
        ui.spacing = 0.;
        ui.space(8.);
        let a = row(ui, 23.);
        text(ui, a, label, 13., Weight::Semibold, MUTED);
        let a = row(ui, 34.);
        ui.space(4.);
        a
    }
    /// How lyrics look, for the settings and the panel over them.
    pub fn lyric_options(&mut self, ui: &mut Ui) {
        let mut changed = false;
        let mut pick = |ui: &mut Ui, me: &Self, label: &str, value: &mut usize, names: &[&str]| {
            let b = if ui.available_width() > 420. { me.setting_wide(ui, label, names) } else { me.choice(ui, label) };
            changed |= ui.in_rect(label, b, |ui| ui.add(Segmented::new(value, names).width(b.width()))).changed();
        };
        let e = &self.extra;
        let mut said = if e.translate_off { 0 } else { 1 + usize::from(e.translate_only) };
        let (mut size, mut color, mut align) = (e.lyric_size.min(3), e.lyric_color.min(3), e.lyric_align.min(2));
        pick(ui, self, "Traducción", &mut said, &["No", "Debajo", "Sola"]);
        pick(ui, self, tr("Text size"), &mut size, &[tr("Small"), tr("Normal"), tr("Large"), "Enorme"]);
        pick(ui, self, "Color de la letra", &mut color, &["Blanco", "Portada", "El de la app", "El mío"]);
        if color == 3 {
            let own = self.extra.lyric_own.unwrap_or(0xffd76b);
            let new = studio::spectrum(ui, "lyric-own", own);
            if new != own {
                self.extra.lyric_own = Some(new);
                self.touch_style(ui.ctx.time);
            }
        }
        pick(ui, self, "Posición en pantalla completa", &mut align, &["Centro", "Izquierda", "Derecha"]);
        let (mut high, mut air, mut flow) = (self.extra.lyric_high as usize, self.extra.lyric_air.unwrap_or(1).min(2), self.extra.lyric_flow.min(1));
        pick(ui, self, "La línea que suena", &mut high, &["En el centro", "Más arriba"]);
        pick(ui, self, "Espacio entre líneas", &mut air, &["Poco", "Normal", "Mucho"]);
        pick(ui, self, "Movimiento de la letra", &mut flow, &verse::FLOWS);
        self.extra.lyric_high = high == 1;
        self.extra.lyric_air = Some(air);
        self.extra.lyric_flow = flow;
        self.extra.lyric_align = align;
        self.extra.lyric_size = size;
        self.extra.lyric_color = color;
        self.extra.translate_off = said == 0;
        self.extra.translate_only = said == 2;
        if said == 1 {
            let mut look = self.extra.said_look.min(2);
            let b = self.choice(ui, "Estilo de la traducción");
            changed |= ui.in_rect("said-look", b, |ui| ui.add(Segmented::new(&mut look, &verse::SAID).width(b.width()))).changed();
            self.extra.said_look = look;
        }
        let b = self.choice(ui, "Estilo");
        let mut style = self.extra.lyric_style.min(verse::Style::NAMES.len() - 1);
        let w = b.width();
        changed |= ui.in_rect("lyric-style", b, |ui| ComboBox::new(&mut style, &verse::Style::NAMES).width(w).show(ui));
        self.extra.lyric_style = style;
        let b = self.choice(ui, tr("Timing adjustment"));
        let step = |ui: &mut Ui, id: &str, x: f32, i: Icon, tip: &str| icon(ui, id, sub(b, x, 0., 34., 34.), i, tip, false);
        if step(ui, "earlier", 0., Icon::Minus, tr("Delay by 100 ms")) {
            self.extra.offset = (self.extra.offset - 100).max(-5000);
            changed = true;
        }
        if step(ui, "later", b.width() - 34., Icon::Plus, tr("Advance by 100 ms")) {
            self.extra.offset = (self.extra.offset + 100).min(5000);
            changed = true;
        }
        let now = format!("{:+} ms", self.extra.offset);
        if pill(ui, "offset-reset", b.shrink2(vec2(42., 0.)), &now, None, false) {
            self.extra.offset = 0;
            changed = true;
        }
        if let Some(uri) = self.audio.now_playing.as_ref().map(|t| t.uri.clone()) {
            // The lyrics of one song may be made for another recording of it.
            let b = self.choice(ui, "Solo en esta canción");
            let step = |ui: &mut Ui, id: &str, x: f32, i: Icon, tip: &str| icon(ui, id, sub(b, x, 0., 34., 34.), i, tip, false);
            let own = self.extra.lyric_shifts.get(&uri).copied().unwrap_or(0);
            if step(ui, "song-earlier", 0., Icon::Minus, "Atrasa la letra 50 ms") {
                self.set_lyric_shift(&uri, own - 50);
            }
            if step(ui, "song-later", b.width() - 34., Icon::Plus, "Adelanta la letra 50 ms") {
                self.set_lyric_shift(&uri, own + 50);
            }
            if pill(ui, "song-offset-reset", b.shrink2(vec2(42., 0.)), &format!("{own:+} ms"), None, own != 0) {
                self.set_lyric_shift(&uri, 0);
            }
        }
        if self.setting_switch(ui, tr("Progressive highlight"), !self.extra.no_sweep) {
            self.extra.no_sweep ^= true;
            changed = true;
        }
        if !self.extra.no_sweep {
            let b = self.choice(ui, "La palabra que suena");
            let mut mark = self.extra.word_mark.min(3);
            if ui.in_rect("word-mark", b, |ui| ui.add(Segmented::new(&mut mark, &verse::MARKS).width(b.width()))).changed() {
                self.extra.word_mark = mark;
                changed = true;
            }
        }
        if self.setting_switch(ui, "Furigana y romanización (japonés, coreano y chino)", !self.extra.reading_off) {
            self.extra.reading_off ^= true;
            changed = true;
        }
        if self.setting_switch(ui, "Mostrar de dónde viene la letra", self.extra.lyric_source) {
            self.extra.lyric_source ^= true;
            changed = true;
        }
        if changed {
            self.save();
        }
    }
    pub fn set_quality(&mut self, quality: AudioQuality) {
        self.extra.audio_quality = quality;
        rustify_core::spclient::set_audio_quality(quality);
        self.save();
    }
}
/// How good a stream sounds, in words.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quality {
    Normal,
    High,
    VeryHigh,
    Lossless,
}
impl Quality {
    pub fn of(format: &str) -> Option<Self> {
        if format.starts_with("FLAC ") {
            return Some(Self::Lossless);
        }
        let rate = format.split(' ').filter_map(|w| w.parse::<u32>().ok()).find(|n| *n >= 32)?;
        // Opus says as much with fewer bits.
        let rate = if format.starts_with("Opus ") { rate * 5 / 4 } else { rate };
        Some(match rate {
            250.. => Self::VeryHigh,
            150.. => Self::High,
            _ => Self::Normal,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Calidad normal",
            Self::High => "Calidad alta",
            Self::VeryHigh => "Calidad muy alta",
            Self::Lossless => "Sin pérdida",
        }
    }
}
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect()).unwrap_or_default()
}
/// Playlists first, artists last; each kind keeps its order.
pub fn library_rank(i: &LibraryItem) -> u8 {
    match i.kind {
        LibraryKind::LikedSongs => 0,
        _ if i.pinned => 1,
        LibraryKind::Playlist => 2,
        LibraryKind::Folder => 3,
        LibraryKind::Album => 4,
        LibraryKind::Artist => 6,
        _ => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_in_words() {
        for (label, q) in [
            ("FLAC 16-bit · 44.1 kHz", Some(Quality::Lossless)),
            ("Ogg Vorbis 320 kbps", Some(Quality::VeryHigh)),
            ("Ogg Vorbis 160 kbps · 44.1 kHz", Some(Quality::High)),
            ("Opus 129 kbps · 48.0 kHz", Some(Quality::High)),
            ("Opus 256 kbps · 48.0 kHz", Some(Quality::VeryHigh)),
            ("Ogg Vorbis 96 kbps", Some(Quality::Normal)),
            ("Finding more music…", None),
        ] {
            assert_eq!(Quality::of(label), q, "{label}");
        }
    }
}
