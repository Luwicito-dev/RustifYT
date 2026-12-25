use super::*;
use menus::Menu;
pub const TABS: [(Icon, &str); 7] = [
    (Icon::Volume, "Sonido"),
    (Icon::Play, "Reproducción"),
    (Icon::Sparkles, "Aspecto"),
    (Icon::Mic, "Letras"),
    (Icon::Gear, "Sistema"),
    (Icon::User, "Cuentas"),
    (Icon::Info, "Acerca de"),
];
impl Desk {
    pub fn current(&self, u: &str) -> bool {
        self.audio.now_playing.as_ref().is_some_and(|t| t.uri == u)
    }
    pub fn playing(&self, u: &str) -> bool {
        self.audio.is_playing() && (self.current(u) || self.audio.is_context_active(u))
    }
    pub fn play_index(&mut self, name: &str, u: &str, ts: &[Track], idx: usize) {
        if ts.get(idx).is_some_and(|t| self.track_blocked(t)) {
            return;
        }
        if self.current(&ts[idx].uri)
            && self.audio.context_uri == u
            && self.audio.context_index == idx
        {
            self.toggle()
        } else {
            self.start(name, u, ts, idx)
        }
    }
    pub fn tracks(
        &mut self,
        ui: &mut Ui,
        name: &str,
        u: &str,
        ts: &[Track],
        editable: Option<&PlaylistPage>,
        order: Option<&[usize]>,
        limit: Option<usize>,
    ) {
        if ts.is_empty() {
            empty(
                ui,
                Icon::Music,
                tr("No tracks yet"),
                tr("Open a song’s menu to add it to a playlist."),
            );
            return;
        }
        let w = ui.available_width();
        let album = w > 680.
            && !u.starts_with("spotify:album:")
            && !u.starts_with("youtube:album:")
            && ts
                .iter()
                .take(30)
                .any(|t| t.album.as_ref().is_some_and(|al| !al.name.is_empty()));
        let shown = self.extra.list_fact;
        let some = match shown {
            0 => ts.iter().any(|t| t.playcount.is_some()),
            n => n + 1 < facts::LISTED.len(),
        };
        let plays = some && if album { w >= 900. } else { w >= 700. };
        // On a phone the cover goes first, and there are only the heart and the menu after it.
        let phone = self.v.phone;
        let lead = if phone { 42. } else { 0. };
        let title_w = if phone {
            w - 102. + lead - 92.
        } else if album {
            (w * 0.43 - 36.).max(120.)
        } else {
            w - 305. - if plays { 151. } else { 0. }
        };
        let head = if phone { row(ui, 1.).translate(vec2(-4000., 0.)) } else { row(ui, 28.) };
        text(
            ui,
            sub(head, 14., 0., 20., 28.),
            "#",
            13.,
            Weight::Medium,
            FAINT,
        );
        text(
            ui,
            sub(head, 46., 0., 160., 28.),
            tr("Title"),
            13.,
            Weight::Medium,
            FAINT,
        );
        if album {
            text(
                ui,
                sub(head, title_w + 119., 0., 120., 28.),
                tr("Album"),
                13.,
                Weight::Medium,
                FAINT,
            )
        }
        if plays {
            center(
                ui,
                sub(head, w - 338., 0., 126., 28.),
                if shown == 0 { tr("Plays") } else { facts::LISTED[shown] },
                13.,
                Weight::Medium,
                FAINT,
            );
        }
        ui.painter().icon(
            vec2(head.right() - 84., head.center().y),
            16.,
            Icon::Clock,
            FAINT,
        );
        ui.painter().fill(
            rect(head.left(), head.bottom(), w, 1.),
            0.,
            Color::white(0.1),
        );
        let len = order.map_or(ts.len(), |o| o.len().min(ts.len()));
        let n = limit.unwrap_or(len).min(len);
        // How far apart the rows are, and how large what's in them.
        let (step, k) = [(46., 0.8), (60., 1.), (74., 1.12)][look::style().density.min(2)];
        let area = row(ui, step * n as f32);
        // One's own list in its own order can be put in another.
        let list = ui.make_id(("carry", u));
        let ids = editable.filter(|l| n == ts.len() && l.uids.len() == n && order.is_none_or(|o| o.iter().enumerate().all(|(i, j)| i == *j)));
        if let Some(l) = ids {
            if let Some((from, to)) = self.carry_step(ui, list, area, step, n, &|i| l.uids[i].clone()) {
                self.move_song(ui.ctx, &l.uri, &l.uids, from, to);
            }
        }
        let first = ((ui.clip.top() - area.top()) / step - 1.).floor().max(0.) as usize;
        let last = (((ui.clip.bottom() - area.top()) / step + 1.).ceil().max(0.) as usize).min(n);
        if phone && last > first && area.intersects(&ui.clip) {
            let mid = ((ui.clip.center().y - area.top()) / step).clamp(0., (n - 1) as f32) as usize;
            ui.ctx.grip_says(format!("{} / {n}", mid + 1));
        }
        let seen = ui.opacity;
        for i in first..last {
            let src = order.map_or(i, |o| o.get(i).copied().unwrap_or(i));
            let t = &ts[src];
            let (give, part) = if ids.is_some() { self.carry_shift(ui, list, i, step) } else { (0., 1.) };
            // What can't be heard now steps back.
            ui.opacity = seen * part * if rustify_core::offline::no_network() && !rustify_core::offline::here(&t.uri) { 0.42 } else { 1. };
            let all = sub(area, 0., step * i as f32 + give, w, step - 2.);
            let id = ui.make_id(("track", limit, i, &t.uri));
            let source = editable.and_then(|l| {
                l.uids
                    .get(src)
                    .filter(|x| !x.is_empty())
                    .map(|x| (u.to_owned(), x.clone()))
            });
            self.sight(t);
            self.v
                .right_targets
                .push((all, Menu::track(t.clone(), source.clone())));
            let (mut r, _) = hit(ui, id, all, &t.title);
            if let Some(uid) = ids.map(|l| &l.uids[src]).filter(|u| !u.is_empty()) {
                self.carry_press(ui, list, i, all, &r, t, uid);
            } else if editable.is_some() && r.held && (ui.ctx.input.pointer.map_or(0., |p| (p - ui.ctx.input.press_origin).y.abs()) > 26.) && !self.v.told_order && self.v.find.whole.is_none() {
                self.v.told_order = true;
                ui.ctx.toast(Some(Icon::Info), "Vuelve al orden de la playlist para mover canciones");
            }
            if self.carried(list) {
                r.clicked = false;
            }
            // Everything in it is placed as in a row of 58, around its middle.
            let b = rect(all.left(), all.center().y - 29., w, 58.);
            let on = self.current(&t.uri);
            let inside = r.hovered
                || ui
                    .ctx
                    .input
                    .pointer
                    .is_some_and(|p| all.contains(p) && ui.clip.contains(p));
            let hover = ui
                .ctx
                .animate_bool(id.with("row-hover"), inside, Tuning::new(0.26, 1.0));
            let active = ui
                .ctx
                .animate_bool(id.with("row-active"), on, Tuning::new(0.34, 1.0));
            if inside && !on {
                self.warm(ui.ctx, t);
            }
            ui.painter().fill(
                if phone { all.expand2(vec2(3., 0.)) } else { all },
                13.,
                Color::white(0.075 * hover).lerp(accent_color().fade(0.115), active),
            );
            let index = sub(b, if phone { -4000. } else { 0. }, 0., 39., 58.);
            let vis = hover.max(active).clamp(0., 1.);
            if vis > 0.01 {
                ui.painter().icon(
                    index.center(),
                    18.,
                    if on && self.audio.is_playing() {
                        Icon::Pause
                    } else {
                        Icon::Play
                    },
                    accent_color().fade(vis),
                );
            }
            if vis < 0.99 {
                center(
                    ui,
                    index,
                    &(i + 1).to_string(),
                    13.,
                    Weight::Regular,
                    FAINT.fade(1. - vis),
                );
            }
            self.cover(ui, Rect::from_center_size(vec2(b.left() + 66. - lead, b.center().y), vec2(44. * k, 44. * k)), &t.art, false, Icon::Music);
            // Songs that don't go as they were recorded say so.
            let mut own = self.extra.tunes.get(&t.uri).map(|k| tempo::said(k.tune()));
            if self.extra.eq_songs.contains_key(&t.uri) {
                own = Some(own.map_or("EQ".into(), |s| s + " · EQ"));
            }
            let cut = own.as_ref().map_or(0., |s| ui.ctx.measure(s, 11., Weight::Bold).x + 22.);
            if let Some(s) = &own {
                let long = ui.ctx.measure(&t.title, 15.5 * (0.5 + 0.5 * k), Weight::Semibold).x.min(title_w - cut);
                let c = rect(b.left() + 102. - lead + long + 9., b.top() + 20. - 12. * k + 5., cut - 8., 18.);
                ui.painter().fill(c, Corner::Capsule, accent_color().fade(0.22));
                center(ui, c, s, 11., Weight::Bold, accent_color());
            }
            text(
                ui,
                sub(b, 102. - lead, 29. - 12. * k - 13., title_w - cut, 26.),
                &t.title,
                15.5 * (0.5 + 0.5 * k),
                Weight::Semibold,
                WHITE.lerp(accent_color(), active),
            );
            let mark = self.download_mark(ui, vec2(b.left() + 102. - lead, b.top() + 29. + 11. * k), &t.uri);
            let artists = sub(b, 102. - lead + mark, 29. + 11. * k - 11., title_w - mark, 22.);
            let mut artist_targets = Vec::new();
            // A finger on a row means the row.
            let links: &[_] = if phone { &[] } else { &t.artists };
            let artist_hit = artist_links(
                ui,
                id.with("artists"),
                artists,
                links,
                &t.artist_names,
                13.5,
                Weight::Regular,
                MUTED,
                &mut artist_targets,
            );
            for (rect, artist) in artist_targets {
                self.v.right_targets.push((rect, Menu::artist(artist)));
            }
            let mut artist_menu = false;
            if let Some(hit) = artist_hit {
                if hit.secondary {
                    self.popup(ui.ctx, Menu::artist(hit.artist));
                    artist_menu = true;
                } else {
                    self.open(ui.ctx, &hit.artist.uri);
                }
            }
            if let Some(al) = t.album.as_ref().filter(|_| album) {
                let album_w = (w - title_w - 331. - if plays { 140. } else { 0. }).max(60.);
                let a = sub(b, title_w + 119., 0., album_w, 58.);
                let (link, h) = hit(ui, id.with("album"), a, &al.name);
                text(ui, a, &al.name, 14., Weight::Regular, MUTED.lerp(WHITE, h));
                if link.clicked() && !al.uri.is_empty() {
                    self.open(ui.ctx, &al.uri)
                }
            }
            if plays {
                if let Some(n) = self.listed(t) {
                    center(
                        ui,
                        sub(b, w - 338., 0., 126., 58.),
                        &n,
                        13.,
                        Weight::Regular,
                        MUTED,
                    );
                }
            }
            let from_star = !phone && self.star_button(ui, id.with("star"), sub(b, w - 200., 11., 36., 36.), t);
            if !local_files::is_local_uri(&t.uri)
            {
                self.heart(ui, id.with("like"), if phone { sub(b, w - 80., 9., 40., 40.) } else { sub(b, w - 164., 11., 36., 36.) }, t);
            }
            center(
                ui,
                sub(b, w - 123., 0., 75., 58.),
                &if t.duration_ms > 0 && !phone { format_ms(t.duration_ms) } else { String::new() },
                13.,
                Weight::Regular,
                MUTED,
            );
            let menu_open = matches!(
                &self.v.menu,
                Some(menus::Menu::Song(song, _)) if song.uri == t.uri
            );
            let dots_vis = ui
                .ctx
                .animate_bool(
                    id.with("dots-vis"),
                    inside || menu_open || phone,
                    Tuning::new(0.22, 1.0),
                )
                .clamp(0., 1.);
            let old_opacity = ui.opacity;
            ui.opacity = old_opacity * dots_vis;
            let dots_clicked = icon(
                ui,
                id.with("dots"),
                if phone { sub(b, w - 40., 9., 40., 40.) } else { sub(b, w - 42., 11., 36., 36.) },
                Icon::Ellipsis,
                tr("Song options"),
                false,
            );
            ui.opacity = old_opacity;
            if dots_clicked || (r.secondary_clicked && !artist_menu) {
                self.popup(ui.ctx, Menu::track(t.clone(), source))
            }
            if from_star && on && !self.audio.audio_loading {
                self.play_from_star(t);
            } else if r.clicked() || from_star {
                if from_star {
                    rustify_player::clip::once(&t.uri);
                }
                if let Route::Search(q) = &self.route {
                    let q = q.clone();
                    self.extra.remember(&q);
                    self.remember_history(recent_item_from_track(t));
                }
                if self.track_blocked(t) {
                    ui.ctx
                        .toast(Some(Icon::Warning), tr("This artist is blocked."));
                } else if let Some(order) = order {
                    // Found by searching the list, the rest of it comes after.
                    let whole = self.v.find.whole.clone();
                    let order = whole.as_ref().map_or(order, |w| w.as_slice());
                    let i = if whole.is_some() { order.iter().position(|&j| j == src).unwrap_or(0) } else { i };
                    let ordered: Vec<Track> = order
                        .iter()
                        .filter_map(|&j| ts.get(j))
                        .cloned()
                        .collect();
                    self.play_index(name, u, &ordered, i)
                } else {
                    self.play_index(name, u, ts, i)
                }
            }
        }
        ui.opacity = seen;
        if ids.is_some() {
            self.carry_draw(ui, list, area, step);
        }
    }
    /// A song that's on screen: its best copy is looked for before it's asked for.
    fn sight(&mut self, t: &Track) {
        // On a phone it'd be dozens of searches for each screen that goes by.
        if !self.fingers() && t.duration_ms > 0 && !self.v.seen_songs.contains(&t.uri) {
            if self.v.seen_songs.len() > 4000 {
                self.v.seen_songs.clear();
            }
            self.v.seen_songs.insert(t.uri.clone());
            self.v.sights.push(t.clone());
        }
    }
    /// Once the list is still, for the songs left in view.
    pub(crate) fn sights_tick(&mut self, ctx: &mut Context) {
        if ctx.input.scroll.y != 0. {
            self.v.scrolled = ctx.time;
        }
        if self.v.sights.is_empty() || cfg!(test) {
            self.v.sights.clear();
            return;
        }
        let left = 0.6 - (ctx.time - self.v.scrolled);
        if left > 0. {
            return ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
        let mut all = std::mem::take(&mut self.v.sights);
        // Those passed by on the way can wait until they're seen again.
        for t in all.drain(..all.len().saturating_sub(14)) {
            self.v.seen_songs.remove(&t.uri);
        }
        self.player.scout(all);
    }
    /// Makes ready the song the pointer rests on, which may be the next one chosen.
    pub(crate) fn warm(&mut self, ctx: &mut Context, t: &Track) {
        if self.fingers() {
            return;
        }
        let (uri, now) = (t.uri.as_str(), ctx.time);
        // Pressing it is asking for it: what's left until the button is up is time won.
        let sure = ctx.input.pressed;
        match &mut self.v.warm {
            // It has to be the same one for a while, without leaving it.
            Some((u, since, last, done)) if u == uri && (now - *last < 0.3 || sure) => {
                *last = now;
                if !*done && (sure || now - *since > 0.09) {
                    *done = true;
                    self.player.point(t);
                } else if !*done {
                    ctx.request_repaint_after(Duration::from_millis(30));
                }
            }
            w => {
                *w = Some((uri.to_owned(), now, now, false));
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
    }
    pub fn files(&mut self, ui: &mut Ui, ts: &[Track]) {
        title(ui, tr("Local Files"));
        para(
            ui,
            tr("MP3, M4A, AAC, FLAC, Ogg and WAV. Drop a folder here or choose one below."),
        );
        ui.horizontal(|ui| {
            if action(ui, tr("Add folder"), Icon::Plus, true) {
                self.jobs.pick_folder()
            }
            if action(
                ui,
                if self.v.scanning {
                    tr("Scanning…")
                } else {
                    tr("Rescan")
                },
                Icon::Repeat,
                false,
            ) {
                self.scan()
            }
        });
        for (i, path) in self.prefs.local_folders.clone().iter().enumerate() {
            let a = row(ui, 36.);
            text(
                ui,
                sub(a, 0., 0., a.width() - 47., 36.),
                path,
                14.,
                Weight::Medium,
                MUTED,
            );
            if !self.v.scanning
                && icon(
                    ui,
                    ("remove", i),
                    sub(a, a.width() - 34., 1., 34., 34.),
                    Icon::Close,
                    tr("Remove folder from library"),
                    false,
                )
            {
                self.prefs.local_folders.retain(|p| p != path);
                self.save();
                let root = PathBuf::from(path);
                let jobs = self.jobs.clone();
                self.v.scanning = true;
                let keep: Vec<_> = self.prefs.local_folders.iter().map(PathBuf::from).collect();
                tokio::task::spawn_blocking(move || {
                    let mut files = local_files::load_registry();
                    files.retain(|f| {
                        !f.path.starts_with(&root) || keep.iter().any(|k| f.path.starts_with(k))
                    });
                    jobs.send(Event::Scanned(local_files::save_registry(&files).is_ok()))
                });
            }
        }
        self.v.editing |= ui
            .search_field(&mut self.v.local_filter, tr("Filter local files"))
            .focused;
        let q = self.v.local_filter.trim().to_lowercase();
        let filter: Vec<Track> = if q.is_empty() {
            vec![]
        } else {
            ts.iter()
                .filter(|t| {
                    t.title.to_lowercase().contains(&q)
                        || t.artist_names.to_lowercase().contains(&q)
                })
                .cloned()
                .collect()
        };
        let songs = if q.is_empty() { ts } else { &filter };
        if songs.is_empty() {
            empty(
                ui,
                Icon::Folder,
                tr("No matching files"),
                tr("Add a music folder or adjust your search."),
            )
        } else {
            self.tracks(ui, tr("Local Files"), LOCAL, songs, None, None, None)
        }
    }
    pub fn settings(&mut self, ui: &mut Ui) {
        title(ui, tr("Settings"));
        // Come from the square code: its part goes first.
        if pair::offered() {
            self.pair_settings(ui);
        }
        let a = row(ui, 42.);
        if self.sift(ui, sub(a, 0., 0., a.width().min(420.), 40.)) {
            self.sifted(ui);
            return;
        }
        let tab = self.v.settings_tab;
        let a = row(ui, 40.);
        look::tabs(ui, "settings-tab", a, &TABS, &mut self.v.settings_tab);
        ui.space(8.);
        match tab {
            0 => self.settings_sound(ui),
            1 => self.settings_playing(ui),
            2 => self.settings_look(ui),
            3 => self.lyric_options(ui),
            4 => self.settings_system(ui),
            5 => self.settings_accounts(ui),
            _ => self.settings_about(ui),
        }
    }
    fn settings_accounts(&mut self, ui: &mut Ui) {
        if !pair::offered() {
            self.pair_settings(ui);
        }
        let (name, face) = match self.pages.get(&Route::Profile).map(AsRef::as_ref) {
            Some(Page::Profile(user)) => (user.display_name.clone(), Some(user.avatar.clone())),
            _ => (tr("Spotify account").to_owned(), None),
        };
        let status = if self.v.plan.is_empty() {
            tr("Signed in with Spotify").into()
        } else {
            let parts = ["Spotify".into(), panels::capital(&self.v.plan), self.v.market.clone()];
            parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
        };
        if self.jobs.guest {
            let status = tr("Adds your playlists and its catalog");
            if self.account_card(ui, global_search::On::Spotify, "Spotify", status, None, (tr("Sign in"), true)) {
                self.v.logout = true;
            }
        } else if self.account_card(ui, global_search::On::Spotify, &name, &status, face, (tr("Sign out"), false)) {
            self.popup(ui.ctx, Menu::Logout)
        }
        self.youtube_account(ui);
        // Discord only listens to the programs of a computer.
        if cfg!(target_os = "android") {
            return;
        }
        heading(ui, tr("Discord Rich Presence"));
        if self.setting_switch(ui, tr("Share listening activity"), self.extra.discord) {
            self.extra.discord ^= true;
            if self.extra.discord {
                self.presence = discord::spawn()
            } else if let Some(p) = self.presence.take() {
                p.clear()
            }
            self.v.last_presence = None;
            self.save();
        }
        para(
            ui,
            if let Some(p) = &self.presence {
                if self.v.last_presence.is_none() {
                    tr("Ready to share when you play music.")
                } else if p.connected() {
                    tr("Discord accepted your listening activity.")
                } else {
                    tr("Waiting for the Discord desktop app.")
                }
            } else if self.extra.discord {
                tr("Waiting for the Discord desktop app.")
            } else {
                tr("Sharing is off.")
            },
        );
    }
    /// An account: whose it is, what it gives, and its button.
    pub fn account_card(&mut self, ui: &mut Ui, on: global_search::On, name: &str, status: &str, face: Option<ImageSet>, (button, main): (&str, bool)) -> bool {
        let a = row(ui, 98.);
        surface(ui, a, 25., 0.);
        // A breath of the service's own color behind its face.
        let ink = Color::hex(if on == global_search::On::Spotify { GREEN } else { 0xff2f45 });
        {
            let mut p = ui.painter();
            let m = p.add_mask(a, 25., false, Default::default());
            p.with_mask(m, |p| p.gradient(rect(a.left(), a.top(), a.width() * 0.55, a.height()), 0., ink.fade(0.2), ink.fade(0.), vec2(1., 0.15)));
        }
        let b = sub(a, 16., 16., 66., 66.);
        // The main button is the one to come in.
        let linked = !main;
        self.account_face(ui, b, on, face, linked);
        let wide = if button.is_empty() { 0. } else { ui.ctx.measure(button, 14., Weight::Semibold).x + 40. };
        let w = a.width() - 98. - wide - 34.;
        text(ui, sub(a, 98., 20., w, 32.), name, 21., Weight::Bold, text_color());
        text(ui, sub(a, 98., 51., w, 24.), status, 14., Weight::Regular, MUTED);
        wide > 0. && pill(ui, ("account-button", name), sub(a, a.width() - wide - 18., 30., wide, 38.), button, None, main)
    }
    fn settings_sound(&mut self, ui: &mut Ui) {
        self.headset_card(ui);
        let a = self.setting(ui, tr("Volume"));
        self.volume(ui, a);
        let b = self.setting(ui, tr("Audio output"));
        if pill(
            ui,
            "output",
            b,
            tr("Choose device"),
            Some(Icon::Devices),
            false,
        ) {
            self.v.pane = Pane::AudioOutput;
            self.jobs.outputs()
        }
        let b = self.setting(ui, tr("Streaming quality"));
        let mut quality = self.extra.audio_quality.index();
        let labels: Vec<&str> = AudioQuality::ALL.iter().map(|q| tr(q.label())).collect();
        let picked = ui.in_rect("streaming-quality", b, |ui| {
            ComboBox::new(&mut quality, &labels)
                .width(b.width())
                .max_height(220.)
                .show(ui)
        });
        if picked {
            self.set_quality(AudioQuality::from_index(quality));
        }
        let format = &self.audio.format_label;
        let badge = playback::stream_badge(format).filter(|_| self.audio.now_playing.is_some());
        if let Some(badge) = badge {
            let a = row(ui, 28.);
            let source = match self.heard_from() {
                Some(rustify_player::twin::Service::YouTube) => "YouTube",
                Some(_) => "Spotify",
                None => tr("Archivo"),
            };
            let line = format!("{source} · {format}");
            let text_w = ui.ctx.measure(&line, 14., Weight::Regular).x;
            text(
                ui,
                rect(a.left(), a.top(), (text_w + 2.).min(a.width()), a.height()),
                &line,
                14.,
                Weight::Regular,
                MUTED,
            );
            let badge_w = ui.ctx.measure(badge, 11.5, Weight::Semibold).x + 22.;
            let bx = (a.left() + text_w + 10.).min((a.right() - badge_w).max(a.left()));
            let b = rect(bx, a.center().y - 11., badge_w, 22.);
            ui.painter().fill(b, Corner::Capsule, Color::hex(0x3b82f6));
            center(ui, b, badge, 11.5, Weight::Semibold, WHITE);
        }
        if let Some(t) = self.audio.now_playing.clone() {
            if let Some(why) = self.why_this_sound(&t) {
                para(ui, &why);
            }
        }
        self.equalizer(ui);
        let b = self.setting_wide(ui, "Escuchar todo en", &["La que elija"; 4]);
        self.listen_on(ui, b);
        if !self.extra.copies.is_empty() {
            let n = self.extra.copies.len();
            if action(ui, &tf("Olvidar las {n} elegidas a mano", &[("n", &n.to_string())]), Icon::Close, false) {
                self.extra.copies.clear();
                self.save();
            }
        }
        let b = self.setting(ui, "Calidad junto a la canción");
        let mut label = self.extra.sound_label.min(2);
        if ui.in_rect("sound-label", b, |ui| ui.add(Segmented::new(&mut label, &["Sencilla", "Detallada", "No"]).width(b.width()))).changed() {
            self.extra.sound_label = label;
            self.save();
        }
    }
    fn settings_playing(&mut self, ui: &mut Ui) {
        let enabled = ui.enabled;
        if self.audio.context_uri == rustify_core::dj::URI {
            para(ui, tr("DJ controls the order of this set. Your playback settings return when you play something else."));
            ui.enabled = false;
        }
        let mut mode = match self.audio.repeat {
            RepeatMode::Off => 0,
            RepeatMode::Context => 1,
            RepeatMode::Track => 2,
        };
        let b = self.setting(ui, tr("Repeat"));
        if ui
            .in_rect("rep", b, |ui| {
                ui.add(
                    Segmented::new(&mut mode, &[tr("Off"), tr("All"), tr("One")]).width(b.width()),
                )
            })
            .changed()
        {
            self.set_repeat_active([RepeatMode::Off, RepeatMode::Context, RepeatMode::Track][mode])
        }
        if self.setting_switch(ui, tr("Shuffle"), self.audio.shuffle) {
            self.set_mix(!self.audio.shuffle as u8)
        }
        if self.setting_switch(ui, "Aleatorio mágico: sugerencias entre tus canciones", self.audio.magic) {
            self.set_mix(if self.audio.magic { 1 } else { 2 })
        }
        if self.audio.magic {
            let names = ["Mitad y mitad", "Mejor sonido", "Más Spotify", "Más YouTube"];
            let b = self.setting_wide(ui, "De dónde trae canciones", &names);
            let mut mix = self.extra.magic_mix.min(3);
            if ui.in_rect("magic-mix", b, |ui| ui.add(Segmented::new(&mut mix, &names).width(b.width()))).changed() {
                self.extra.magic_mix = mix;
                self.save();
            }
            let names = ["Lo que ya me gusta", "Un poco de todo", "Descubrir", "Solo nuevas"];
            let b = self.setting_wide(ui, "Qué busca", &names);
            let mut bold = self.extra.magic_bold.unwrap_or(1).min(3);
            if ui.in_rect("magic-bold", b, |ui| ui.add(Segmented::new(&mut bold, &names).width(b.width()))).changed() {
                self.extra.magic_bold = Some(bold);
                self.save();
            }
            let names = ["2 o 3 canciones", "De 3 a 5", "De 5 a 8"];
            let b = self.setting_wide(ui, "Una sugerencia cada", &names);
            let mut every = self.extra.magic_range.unwrap_or(1).min(2);
            if ui.in_rect("magic-every", b, |ui| ui.add(Segmented::new(&mut every, &names).width(b.width()))).changed() {
                self.extra.magic_range = Some(every);
                self.player.send(magic::every(self.extra.magic_range));
                self.save();
            }
        }
        let (artists, songs) = self.taste_size();
        if songs > 0 {
            let line = row(ui, 48.);
            setting_back(ui, line, &tf("Ya conoce {songs} canciones y {artists} artistas tuyos, solo en este equipo", &[("songs", &songs.to_string()), ("artists", &artists.to_string())]), line.width() - 190.);
            let sure = self.v.forget;
            if pill(ui, "forget-taste", sub(line, line.width() - 164., 7., 150., 34.), if sure { "¿Seguro? Borrar" } else { "Empezar de cero" }, None, sure) {
                self.v.forget = !sure;
                if sure {
                    self.forget_taste();
                    ui.ctx.toast(Some(Icon::Check), "Vuelve a aprender desde ahora");
                }
            }
        }
        if self.setting_switch(ui, tr("Auto-advance"), self.audio.auto_advance) {
            self.player.set_auto_advance(!self.audio.auto_advance)
        }
        const JOINS: [u64; 6] = [0, 2, 4, 6, 8, 12];
        let names = ["No", "2 s", "4 s", "6 s", "8 s", "12 s"];
        let b = self.setting_wide(ui, "Unir cada canción con la siguiente", &names);
        let mut join = JOINS.iter().position(|s| *s >= self.extra.overlap).unwrap_or(0);
        if ui.in_rect("overlap", b, |ui| ui.add(Segmented::new(&mut join, &names).width(b.width()))).changed() {
            self.extra.overlap = JOINS[join];
            self.player.send(PlayerCommand::Overlap(self.extra.overlap * 1000));
            self.save();
        }
        if self.setting_switch(ui, "Saltar silencios largos dentro de las canciones", !self.extra.keep_silence) {
            self.extra.keep_silence ^= true;
            self.player.equalizer().set_trim_silence(!self.extra.keep_silence);
            self.save();
        }
        self.hearing_settings(ui);
        ui.enabled = enabled;
        if self.setting_switch(ui, "Estrella en el mejor momento de la canción", !self.extra.no_star) {
            self.extra.no_star ^= true;
            self.save();
        }
        if self.setting_switch(ui, "Vídeo de fondo al ampliar la canción", self.extra.canvas) {
            self.extra.canvas ^= true;
            self.save();
        }
        if self.extra.canvas {
            let names = ["Videoclip primero", "Canvas primero", "Solo Canvas"];
            let b = self.setting_wide(ui, "Qué vídeo", &names);
            let mut kind = self.extra.video_kind.min(2);
            if ui.in_rect("video-kind", b, |ui| ui.add(Segmented::new(&mut kind, &names).width(b.width()))).changed() {
                self.extra.video_kind = kind;
                self.new_clip(ui.ctx);
                self.save();
            }
            let names = ["En toda la vista", "En el sitio de la portada"];
            let b = self.setting_wide(ui, "Dónde se ve", &names);
            let mut place = self.extra.video_place.min(1);
            if ui.in_rect("video-place", b, |ui| ui.add(Segmented::new(&mut place, &names).width(b.width()))).changed() {
                self.extra.video_place = place;
                self.save();
            }
        }
    }
    fn settings_look(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if action(ui, "Personalizar", Icon::Sparkles, true) {
                (self.v.pane, self.v.studio.zone) = (Pane::Studio, 0);
            }
        });
        let names = facts::LISTED;
        let b = self.setting(ui, "Dato junto a cada canción");
        let mut shown = self.extra.list_fact.min(names.len() - 1);
        if ui.in_rect("list-fact", b, |ui| ComboBox::new(&mut shown, &names).width(b.width()).max_height(240.).show(ui)) {
            self.extra.list_fact = shown;
            self.save();
        }
        if !self.v.phone && self.setting_switch(ui, "Nombre de los botones del reproductor al pasar el cursor", self.extra.tips) {
            self.extra.tips ^= true;
            self.save();
        }
        if self.setting_switch(ui, tr("Reduce motion"), self.extra.reduce) {
            self.extra.reduce ^= true;
            self.save();
        }
        if !self.v.phone && !frame::docked(&self.extra.style) && self.setting_switch(ui, tr("Compact sidebar"), self.extra.compact) {
            self.extra.compact ^= true;
            self.save();
        }
        if !cfg!(target_os = "android") && self.setting_switch(ui, tr("Custom CSS (hot-reload)"), self.extra.custom_css) {
            self.extra.custom_css ^= true;
            self.save();
        }
        if self.extra.custom_css && !cfg!(target_os = "android") {
            let css_path = css::default_css_path();
            para(
                ui,
                &tf(
                    "CSS file: {path}",
                    &[("path", &css_path.display().to_string())],
                ),
            );
            ui.horizontal(|ui| {
                if action(ui, tr("Open folder"), Icon::Folder, false) {
                    css::open_folder(&css_path);
                }
                if action(ui, tr("Open file"), Icon::Pencil, false) {
                    css::open_file(&css_path);
                }
            });
        }
        heading(ui, "Personalizar por partes");
        let columns = (ui.available_width() / 230.).clamp(2., 4.) as usize;
        if let Some(n) = self.zone_tiles(ui, columns) {
            (self.v.pane, self.v.studio.zone) = (Pane::Studio, n);
        }
        if !self.extra.styles.is_empty() {
            heading(ui, "Mis estilos");
            self.style_cards(ui, (ui.available_width() / 230.).clamp(2., 5.) as usize);
        }
    }
    fn settings_system(&mut self, ui: &mut Ui) {
        let b = self.setting(ui, tr("Language"));
        let current = self.extra.language.unwrap_or_else(i18n::current);
        let mut selected = current.index();
        let names: Vec<&str> = Language::ALL.iter().map(|l| l.native_name()).collect();
        let picked = ui.in_rect("language", b, |ui| {
            ComboBox::new(&mut selected, &names)
                .width(b.width())
                .max_height(220.)
                .show(ui)
        });
        if picked {
            let next = Language::from_index(selected);
            if next != current {
                self.extra.language = Some(next);
                rustify_youtube::text::set_spanish(next == Language::Spanish);
                i18n::set(next);
                self.v.lang_at = ui.ctx.time.max(0.001);
                self.save();
                crate::tray::refresh_language();
                ui.ctx.request_repaint();
            }
        }
        let b = self.setting(ui, tr("Frame rate limit"));
        let mut limit = match self.extra.fps_limit {
            FpsLimit::Fps60 => 0,
            FpsLimit::Fps90 => 1,
            FpsLimit::Adaptive => 2,
        };
        if ui
            .in_rect("fps-limit", b, |ui| {
                ui.add(
                    Segmented::new(&mut limit, &[tr("60 fps"), tr("90 fps"), tr("Adaptive")])
                        .width(b.width()),
                )
            })
            .changed()
        {
            self.extra.fps_limit = match limit {
                0 => FpsLimit::Fps60,
                1 => FpsLimit::Fps90,
                _ => FpsLimit::Adaptive,
            };
            self.save();
        }
        if self.setting_switch(ui, "Abrir la app donde la dejé", !self.extra.start_home) {
            self.extra.start_home ^= true;
            self.save();
        }
        #[cfg(windows)]
        for (place, name) in crate::places::ALL {
            let on = crate::places::has(place);
            if self.setting_switch(ui, name, on) {
                if let Err(e) = if cfg!(test) { Ok(()) } else { crate::places::set(place, !on) } {
                    eprintln!("{name}: {e}");
                }
            }
        }
        if cfg!(target_os = "android") && self.setting_switch(ui, "Cuidar los datos móviles", !self.extra.data_freely) {
            self.extra.data_freely ^= true;
            rustify_core::data::freely(self.extra.data_freely);
            self.save();
        }
        if cfg!(target_os = "android") && self.setting_switch(ui, "Ahorro automático con poca batería", !self.extra.saver_off) {
            self.extra.saver_off ^= true;
            self.save();
        }
        if self.setting_switch(ui, tr("Energy saver · 30 fps"), self.extra.eco) {
            self.extra.eco ^= true;
            self.save();
        }
        let close_to_tray = self.extra.close_behavior == CloseBehavior::MinimizeToTray;
        #[cfg(target_os = "android")]
        {
            let b = row(ui, 44.);
            if pill(ui, "widget", b, "Poner el reproductor en la pantalla de inicio", Some(Icon::Plus), false) {
                droid::ask("widget", "");
            }
        }
        if !cfg!(target_os = "android") && self.setting_switch(ui, tr("Close to tray"), close_to_tray) {
            self.extra.close_behavior = if close_to_tray {
                CloseBehavior::Quit
            } else {
                CloseBehavior::MinimizeToTray
            };
            self.save();
        }
        if !cfg!(target_os = "android") && self.setting_switch(ui, tr("Media keys"), !self.extra.no_keys) {
            self.extra.no_keys ^= true;
            self.save();
        }
        if !cfg!(target_os = "android") && !self.extra.no_keys && (self.media.is_none() || self.v.media_error) {
            para(ui, tr("Media session unavailable. Toggle to retry."))
        }
        #[cfg(windows)]
        self.taskbar_settings(ui);
        #[cfg(windows)]
        self.startup_setting(ui);
        if cfg!(windows) {
            let b = self.setting_wide(ui, "Atajos desde cualquier programa", &hotkeys::HELD);
            let mut held = self.extra.hotkeys.min(hotkeys::HELD.len() - 1);
            if ui.in_rect("hotkeys", b, |ui| ui.add(Segmented::new(&mut held, &hotkeys::HELD).width(b.width()))).changed() {
                self.extra.hotkeys = held;
                self.save();
            }
            if held > 0 {
                para(ui, hotkeys::HELP);
                if self.hotkeys.as_ref().is_some_and(|h| h.taken > 0) {
                    para(ui, "Otro programa ya usa alguna de estas combinaciones: prueba con otra.");
                }
            }
        }
        if self.setting_switch(ui, tr("Spotify Connect (beta)"), !self.extra.no_connect) {
            self.extra.no_connect ^= true;
            self.connect.enable(!self.extra.no_connect);
            self.save();
        }
        if !self.extra.no_connect {
            para(ui, tr(&self.connect.status()));
            if cfg!(target_os = "android") {
                if self.setting_switch(ui, "Mostrar en Spotify lo que suena aquí", self.extra.connect_shown) {
                    self.extra.connect_shown ^= true;
                    rustify_core::data::shown(self.extra.connect_shown);
                    self.save();
                }
                para(ui, "Tus otros equipos ven y controlan lo que suena, pero la app de Spotify también pone su propia tarjeta en las notificaciones y gasta más batería.");
            }
        }
        let b = self.setting(ui, "Proxy");
        let r = ui.in_rect("proxy", b, |ui| {
            if self.v.proxy.is_empty() && !self.v.editing {
                self.v.proxy.clone_from(&self.extra.proxy);
            }
            ui.add(TextEdit::new(&mut self.v.proxy).hint("socks5://127.0.0.1:1080").width(b.width()))
        });
        self.v.editing |= r.focused;
        let typed = self.v.proxy.trim().to_owned();
        let fine = typed.is_empty() || session::proxy_address(&typed).is_some();
        if fine && typed != self.extra.proxy && (r.focused || !typed.is_empty()) {
            self.extra.proxy = typed;
            self.v.proxy_new = true;
            self.save();
        } else if !fine {
            para(ui, "Escribe su dirección y su puerto, como 127.0.0.1:8080.");
        }
        if self.v.proxy_new {
            para(ui, "Se usa al volver a abrir RustifYT. Spotify Connect y la ventana de Google van aparte.");
        }
        heading(ui, tr("Storage"));
        let a = self.setting(ui, tr("Cache limit after restart"));
        let limits = [512, 1024, 2048, 4096, 8192];
        let mut i = limits
            .iter()
            .position(|v| *v == self.prefs.audio_cache_limit_mb)
            .unwrap_or(2);
        if ui
            .in_rect("limit", a, |ui| {
                ui.add(Segmented::new(&mut i, &["512", "1G", "2G", "4G", "8G"]).width(a.width()))
            })
            .changed()
        {
            self.prefs.audio_cache_limit_mb = limits[i];
            AudioCache::limit(limits[i] * 1024 * 1024);
            self.save();
        }
        ui.horizontal(|ui| {
            if action(
                ui,
                &tf(
                    "Clear cache  ·  {size} MB",
                    &[(
                        "size",
                        &(self.v.cache_bytes.unwrap_or(0) / 1048576).to_string(),
                    )],
                ),
                Icon::Trash,
                false,
            ) {
                self.popup(ui.ctx, Menu::Clear)
            }
            if action(ui, tr("Local Files"), Icon::Folder, false) {
                self.go(Route::Files)
            }
        });
    }
    fn settings_about(&mut self, ui: &mut Ui) {
        ui.space(10.);
        let a = row(ui, 84.);
        brand::logo(ui, vec2(a.left() + 38., a.center().y), 76.);
        text(ui, sub(a, 96., 14., a.width() - 96., 32.), "RustifYT", 25., Weight::Bold, text_color());
        text(ui, sub(a, 96., 46., a.width() - 96., 24.), "Spotify y YouTube Music en un solo sitio", 14., Weight::Regular, MUTED);
        ui.space(6.);
        let status = row(ui, 26.);
        let checking = self.updater.checking();
        let spinning = checking && !self.extra.reduce;
        if spinning {
            sized_spinner(ui, status.min + vec2(10., 13.), 0.9, 8.);
        }
        let x = if spinning { 28. } else { 0. };
        let summary = if !updater::FOLLOWS || self.v.phone { tf("Versión {version}", &[("version", updater::CURRENT_VERSION)]) } else { tf(
            "Version {version}  ·  {status}",
            &[
                ("version", updater::CURRENT_VERSION),
                ("status", &self.updater.summary()),
            ],
        ) };
        text(
            ui,
            sub(status, x, 0., status.width() - x, 26.),
            &summary,
            14.,
            Weight::Medium,
            MUTED,
        );
        if updater::FOLLOWS && self.v.phone {
            para(ui, &self.updater.summary());
        }
        let actions = |ui: &mut Ui| {
            if action(ui, tr("Check for updates"), Icon::Repeat, false) && !checking {
                self.updater.check_now();
            }
            #[cfg(windows)]
            crate::setup::portable_action(ui, &mut self.setup_child);
        };
        if !updater::FOLLOWS {
        } else if ui.available_width() >= 440. {
            ui.horizontal(actions);
        } else {
            ui.vertical(ui.available_width(), actions);
        }
        ui.space(4.);
        if updater::FOLLOWS {
            let b = self.setting(ui, "Llave de GitHub (si el repositorio es privado)");
            let r = ui.in_rect("update-key", b, |ui| ui.add(TextEdit::new(&mut self.v.update_key).hint("github_pat_…").width(b.width())));
            self.v.editing |= r.focused;
            let typed = self.v.update_key.trim();
            if r.focused && !typed.is_empty() && updater::key().as_deref() != Some(typed) {
                updater::keep_key(typed);
                // Once it's whole, it's tried at once.
                if typed.len() >= 40 {
                    self.updater.check_now();
                }
            }
            if updater::key().is_some() {
                para(ui, "Ya hay una llave guardada. Al vincular otro equipo se le pasa sola.");
            } else {
                ui.hyperlink(tr("Crear la llave en GitHub"), updater::NEW_KEY);
                para(ui, "En esa página elige «Only select repositories», marca RustifYT, pulsa «Generate token» y pega aquí la llave.");
            }
        }
        para(ui, "RustifYT no pertenece a Spotify ni a YouTube. Nació del código libre de Rustify (licencia MIT).");
        para(
            ui,
            tr("PlayPlay resources by SpotiRip-Lossless, CC BY-NC-SA 4.0."),
        );
        ui.hyperlink(
            tr("View license"),
            "https://creativecommons.org/licenses/by-nc-sa/4.0/",
        );
        if !cfg!(target_os = "android") {
            heading(ui, tr("Keyboard shortcuts"));
            shortcuts(ui);
        }
    }
    pub(crate) fn setting(&self, ui: &mut Ui, label: &str) -> Rect {
        if let Some(b) = stacked(ui, label) {
            return b;
        }
        let a = row(ui, 48.);
        let w = a.width();
        let size = (w * 0.47).min(266.);
        setting_back(ui, a, label, w - size - 35.);
        sub(a, w - size - 14., 7., size, 34.)
    }
    /// Help for the ears, and what the sound goes out through.
    fn hearing_settings(&mut self, ui: &mut Ui) {
        heading(ui, "Audífonos y oído");
        let mut h = rustify_player::Hearing::unpack(self.extra.hearing);
        let was = h;
        for (name, on) in [
            ("Como en altavoces (para audífonos)", &mut h.speakers),
            ("Modo noche: sin sobresaltos", &mut h.night),
            ("Graves y brillo a volumen bajo", &mut h.quiet),
            ("Sonido mono", &mut h.mono),
        ] {
            if self.setting_switch(ui, name, *on) {
                *on = !*on;
            }
        }
        const SIDES: [i8; 5] = [-60, -30, 0, 30, 60];
        let names = ["Izq. 60", "Izq. 30", "Centro", "Der. 30", "Der. 60"];
        let b = self.setting_wide(ui, "Equilibrio entre oídos", &names);
        let mut at = SIDES.iter().position(|s| *s >= h.balance).unwrap_or(2);
        if ui.in_rect("balance", b, |ui| ui.add(Segmented::new(&mut at, &names).width(b.width()))).changed() {
            h.balance = SIDES[at];
        }
        if h != was {
            self.extra.hearing = h.pack();
            self.player.equalizer().set_hearing(h);
            self.save();
        }
        let rate = self.player.equalizer().sample_rate() as f32 / 1000.;
        para(ui, &tf("La música sale a {rate} kHz, con cálculo de 32 bits.", &[("rate", &rate.to_string())]));
        #[cfg(windows)]
        {
            para(ui, "La calidad de tus audífonos (24 bits, 96 kHz o más) se elige en Windows; RustifYT usa la que pongas.");
            let a = row(ui, 40.);
            if pill(ui, "windows-sound", a, "Abrir los ajustes de sonido de Windows", Some(Icon::Sliders), false) {
                if !cfg!(test) {
                    let _ = std::process::Command::new("explorer").arg("ms-settings:sound").spawn();
                }
            }
        }
    }
    /// Which buttons show under the window's thumbnail in the taskbar.
    #[cfg(windows)]
    fn taskbar_settings(&mut self, ui: &mut Ui) {
        use crate::taskbar;
        heading(ui, "Botones de la barra de tareas");
        para(ui, "Los que salen al pasar el ratón por el icono de RustifYT. Caben siete.");
        let chosen = taskbar::chosen(&self.extra.taskbar);
        let a = row(ui, 3. * 40. + 2. * 8.);
        let w = (a.width() - 16.) / 3.;
        for (i, name) in taskbar::ACTIONS.iter().enumerate() {
            let b = sub(a, (i % 3) as f32 * (w + 8.), (i / 3) as f32 * 48., w, 40.);
            if pill(ui, ("taskbar", i), b, name, None, chosen.contains(&i)) {
                if taskbar::toggle(&mut self.extra.taskbar, i) {
                    self.save();
                } else {
                    ui.ctx.toast(Some(Icon::Info), "Caben siete: quita uno primero");
                }
            }
        }
    }
    /// With as much room for the choices as their names need.
    #[cfg(windows)]
    fn startup_setting(&mut self, ui: &mut Ui) {
        use crate::autostart::Mode;
        let modes = [Mode::Off, Mode::Normal, Mode::Minimized];
        let labels = ["No", "Sí", "Minimizado"];
        let b = self.setting_wide(ui, "Iniciar RustifYT con Windows", &labels);
        // Refresh external changes without querying the registry every frame.
        let current = match self.startup {
            Some((at, mode)) if at.elapsed() < Duration::from_secs(1) => mode,
            _ => {
                let mode = Mode::current().unwrap_or_default();
                self.startup = Some((Instant::now(), mode));
                mode
            }
        };
        let mut selected = current as usize;
        let picked = ui.in_rect("windows-startup", b, |ui| {
            ComboBox::new(&mut selected, &labels)
                .width(b.width())
                .show(ui)
        });
        let next = modes.get(selected).copied().unwrap_or(current);
        if picked && next != current {
            if next.apply().is_err() {
                ui.ctx.toast(
                    Some(Icon::Warning),
                    "No se pudo cambiar el inicio con Windows.",
                );
            }
            self.startup = None;
        }
    }
    pub fn setting_wide(&self, ui: &mut Ui, label: &str, names: &[&str]) -> Rect {
        if let Some(b) = stacked(ui, label) {
            return b;
        }
        let a = row(ui, 48.);
        let w = a.width();
        let each = names.iter().map(|n| ui.ctx.measure(i18n::literal(n).unwrap_or(n), 13., Weight::Semibold).x).fold(0., f32::max) + 24.;
        let size = (each * names.len() as f32).max((w * 0.47).min(266.)).min(w * 0.66);
        setting_back(ui, a, label, w - size - 35.);
        sub(a, w - size - 14., 7., size, 34.)
    }
    pub(crate) fn setting_switch(&self, ui: &mut Ui, label: &str, mut value: bool) -> bool {
        // Only the switch needs room, so a long name has the rest.
        let style = TextStyle::new(15.).weight(Weight::Medium).wrap(ui.available_width() - 96.);
        let said = i18n::literal(label).unwrap_or(label);
        let tall = (ui.layout_text(said, &style).size.y + 24.).max(48.);
        let line = row(ui, tall);
        let a = sub(line, line.width() - 70., tall * 0.5 - 17., 56., 34.);
        setting_back(ui, line, label, line.width() - 96.);
        named(ui, label, label, sub(a, a.width() - 56., 3.4, 56., 28.), |ui| {
            ui.add(Toggle::new(&mut value).scale(0.86))
        })
        .changed()
    }
}

/// Where there's no room beside its name, what's chosen goes under it.
fn stacked(ui: &mut Ui, label: &str) -> Option<Rect> {
    if ui.available_width() >= 480. {
        return None;
    }
    let a = row(ui, 88.);
    setting_back(ui, a, label, a.width() - 30.);
    Some(sub(a, 12., 44., a.width() - 24., 34.))
}
fn setting_back(ui: &mut Ui, a: Rect, label: &str, room: f32) {
    let lit = ui.interact(Id::new(("setting", label)), a, Sense::Hover).hovered;
    let lit = ui.ctx.animate_bool(Id::new(("setting-lit", label)), lit, Tuning::SMOOTH);
    surface(ui, a, 16., lit * 0.5);
    sift::shine(ui, a, label);
    let said = i18n::literal(label).unwrap_or(label);
    if ui.ctx.measure(said, 15., Weight::Medium).x > room && a.height() != 88. {
        let lines = ui.layout_text(said, &TextStyle::new(15.).weight(Weight::Medium).wrap(room));
        ui.painter().text(vec2(a.left() + 15., a.center().y - lines.size.y * 0.5), &lines, text_color());
        return;
    }
    text(ui, sub(a, 15., 0., room, 48.), label, 15., Weight::Medium, text_color());
}

fn shortcuts(ui: &mut Ui) {
    let items = [
        (tr("Space"), tr("Play / pause")),
        ("Ctrl + ← / →", tr("Previous / next")),
        (tr("Ctrl + F"), "Buscar en la playlist"),
        ("Ctrl + K", tr("Search")),
        ("L", tr("Lyrics")),
        ("Q", tr("Queue")),
        ("Ctrl + M", "Mini reproductor"),
        (tr("F11"), tr("Full screen")),
        (tr("Esc"), tr("Close")),
    ];
    let columns = (ui.available_width() / 220.).floor().clamp(1., 4.) as usize;
    for group in items.chunks(columns) {
        let line = row(ui, 28.);
        let width = line.width() / columns as f32;
        for (i, &(key, label)) in group.iter().enumerate() {
            let x = i as f32 * width;
            let w = (ui.ctx.measure(key, 13., Weight::Semibold).x + 16.).max(28.);
            let cap = sub(line, x, 1., w, 26.);
            ui.painter().fill(cap, 7., Color::white(0.09));
            center(ui, cap, key, 13., Weight::Semibold, text_color());
            let desc = sub(line, x + w + 9., 0., width - w - 14., 28.);
            text(ui, desc, label, 14., Weight::Regular, MUTED);
        }
    }
}
