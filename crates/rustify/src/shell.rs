use super::*;
use menus::Menu;
impl Desk {
    /// Whether the window became big or stopped being it.
    fn grow_tick(&mut self, ctx: &mut Context) {
        let s = &self.extra.style;
        let from = s.grow_at - if self.v.big { 40. } else { 0. };
        let big = !self.v.phone && s.grow > 0 && (ctx.screen.width() >= from || chrome::maximized());
        let wants = big && s.grow == 2 && self.audio.now_playing.is_some();
        if big != self.v.big {
            self.v.big = big;
            // Not the first time: it opens as it's going to be.
            if ctx.frame > 3 && !self.extra.reduce {
                self.v.grew = Some((self.v.frame, ctx.time));
            }
            ctx.request_repaint();
        }
        if wants != self.v.grew_pane {
            // Closed by hand it stays closed until the next time.
            if wants && self.v.pane == Pane::None {
                self.v.pane = Pane::Details;
            } else if !wants && self.v.pane == Pane::Details {
                self.v.pane = Pane::None;
            }
            self.v.grew_pane = wants;
        }
    }
    /// The phone's «back»: it closes what's over the page, goes back a page, then to the first one,
    /// and only then leaves the app, with the music going on.
    pub fn phone_back(&mut self, ctx: &mut Context) {
        if !self.v.phone || !ctx.input.take_back() {
            return;
        }
        let over = self.v.expanded || self.v.fullscreen || self.v.pane != Pane::None || self.v.menu.is_some() || self.v.pop.is_some() || self.v.editing
            || self.v.search_history_open || self.v.artist_modal.is_some() || self.v.ask_accounts || self.dj.open || self.updater.visible() || ctx.any_popup()
            // With the keyboard out, the first «back» only puts it away.
            || phone::edges(ctx).keyboard > 0.;
        if over {
            ctx.input.press(Key::Escape);
        } else if self.v.find.open || !self.v.past.is_empty() {
            ctx.input.go_back();
        } else if !matches!(self.route, Route::Home(_)) {
            self.navigate_side(Route::home(), 0);
            // From here the next one leaves: it would come and go forever.
            self.v.past.clear();
        } else {
            headset::ask("back", "");
        }
    }
    fn keys(&mut self, ctx: &mut Context) {
        if !ctx.input.keys.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if ctx.input.take_key(Key::F11) {
            self.v.fullscreen ^= true;
            if self.v.fullscreen {
                if self.v.pane == Pane::Lyrics {
                    self.show_mode(1, ctx.time)
                }
                self.v.pane = Pane::None;
                self.v.expanded = true;
                self.v.stage.reset = true;
                self.v.stage.jump = false;
            }
        }
        if ctx.input.take_back() {
            if self.v.phone && self.v.find.open && matches!(self.pages.get(&self.route).map(AsRef::as_ref), Some(Page::List(l)) if l.uri == self.v.find.list) {
                self.v.find.close();
                ctx.set_focus(None);
                return;
            }
            self.history_back();
            return;
        }
        if ctx.input.take_forward() {
            self.history_forward();
            return;
        }
        if ctx.input.take_key(Key::Escape) {
            // What's on top goes first.
            if self.v.menu.is_some() {
                self.v.menu = None;
            } else if self.v.pop.is_some() {
                self.v.pop = None;
            } else if ctx.any_popup() {
                ctx.close_popups();
            } else if self.updater.visible() {
                let now = ctx.time;
                self.updater.dismiss(now);
                ctx.set_focus(None)
            } else if self.v.artist_modal.is_some() {
                if self
                    .v
                    .artist_modal
                    .as_ref()
                    .is_some_and(|m| m.closing_at.is_none())
                {
                    let now = ctx.time;
                    self.close_artist_modal(now);
                }
                ctx.set_focus(None)
            } else if self.dj.open {
                self.dj_escape(ctx);
            } else if self.v.search_history_open {
                self.v.search_history_open = false;
                self.v.editing = false;
                ctx.set_focus(None)
            } else if self.v.editing {
                ctx.set_focus(None);
                self.v.editing = false;
                if self.v.find.open && !self.v.finder.typing {
                    self.v.find.close()
                }
            } else if self.v.fullscreen {
                self.v.fullscreen = false
            } else if self.v.pane != Pane::None {
                self.v.pane = Pane::None
            } else {
                self.v.expanded = false
            }
            return;
        }
        if self.updater.visible() || self.dj.editing {
            return;
        }
        if self.v.artist_modal.is_some() {
            return;
        }
        let command = |ctx: &mut Context, k: Key| {
            let keys = &mut ctx.input.keys;
            let count = keys.len();
            keys.retain(|(key, m)| !(*key == k && m.command));
            keys.len() != count
        };
        if command(ctx, Key::Char('m')) {
            self.toggle_float(floats::Kind::Mini);
        }
        let here = command(ctx, Key::Char('f'));
        if (here && !self.find_here()) || command(ctx, Key::Char('k')) {
            self.v.focus_search = true;
            self.v.expanded = false;
        }
        if self.v.editing {
            return;
        }
        if ctx.input.take_key(Key::Space) {
            self.toggle()
        }
        if ctx.input.take_key(Key::Char('l')) {
            if self.v.expanded {
                self.show_mode(if self.v.stage.mode == 1 { 0 } else { 1 }, ctx.time)
            } else {
                self.v.pane = if self.v.pane == Pane::Lyrics {
                    Pane::None
                } else {
                    Pane::Lyrics
                }
            }
        }
        if ctx.input.take_key(Key::Char('g')) {
            self.go_best(ctx);
        }
        if ctx.input.take_key(Key::Char('q')) {
            self.v.pane = if self.v.pane == Pane::Queue {
                Pane::None
            } else {
                Pane::Queue
            }
        }
        if command(ctx, Key::Left) && !ctx.input.held {
            self.skip(-1)
        }
        if command(ctx, Key::Right) && !ctx.input.held {
            self.skip(1)
        }
        if command(ctx, Key::Up) {
            self.set_volume_active((self.audio.volume + 0.05).min(1.))
        }
        if command(ctx, Key::Down) {
            self.set_volume_active((self.audio.volume - 0.05).max(0.))
        }
        if ctx.input.take_key(Key::Char('m')) {
            self.mute()
        }
    }
    pub fn shell(&mut self, ctx: &mut Context, g: ImageId) {
        self.v.right_targets.clear();
        self.grow_tick(ctx);
        let ask = self.asks_accounts();
        let show_news = !ask && self.news.as_ref().is_some_and(|news| {
            news.visible()
                || (matches!(self.route, Route::Home(_))
                    && self.pages.contains_key(&self.route)
                    && self.v.loading_done.is_none()
                    && !self.v.expanded
                    && !self.v.editing
                    && !self.dj.open
                    && self.v.menu.is_none()
                    && !self.updater.visible()
                    && !ctx.any_active())
        });
        if show_news || ask {
            ctx.set_focus(None);
        } else if self.v.menu.is_none() {
            self.keys(ctx);
        }
        if self.v.pop.is_some() && self.v.menu.is_none() && ctx.input.take_key(Key::Escape) {
            self.v.pop = None;
        }
        self.v.editing = false;
        if let Some(at) = ctx.input.pointer.filter(|_| ctx.input.pressed || ctx.input.released) {
            self.v.touched = (at, ctx.time);
        }
        self.note_right(ctx);
        self.moves_tick(ctx);
        let a = ctx.screen;
        let w = a.width();
        let h = a.height();
        let p = self.pages.get(&self.route).cloned();
        let color = self
            .audio
            .now_playing
            .as_ref()
            .and_then(|t| t.color.or_else(|| self.art.color(&t.art)));
        let hint = p.as_deref().and_then(Page::color);
        let from = self.extra.style.back_from;
        let playing = self
            .audio
            .now_playing
            .as_ref()
            .map(|t| &t.art)
            .filter(|a| !a.sources.is_empty());
        let seen = match p.as_deref() {
                Some(Page::Home(h)) => h
                    .sections
                    .iter()
                    .flat_map(|s| &s.cards)
                    .find(|c| !c.art.sources.is_empty())
                    .map(|c| &c.art),
                Some(Page::Artist(a)) => Some(&a.art),
                Some(Page::Album(a)) => Some(&a.art),
                Some(Page::List(a)) => Some(&a.art),
                Some(Page::User(p)) if !p.image.sources.is_empty() => Some(&p.image),
                _ => None,
        };
        let (wall, ink) = match from {
            0 => (playing.or(seen), color.or(hint)),
            1 => (seen.or(playing), hint.or(color)),
            _ => (None, Some(accent_color().to_hex())),
        };
        // The background asks for its own: with the words open nothing else shows the cover, and
        // it stayed on the one of the song they were opened with.
        if let Some(url) = wall.and_then(|art| art.pick(250)) {
            self.art.lookup(ctx, &self.jobs, url);
        }
        self.art.wallpaper(ctx, wall, g, ink.unwrap_or(0x9a60ac));
        let st = look::style();
        if st.back == style::FILM_BACK {
            let (audio, speed) = (self.audio.clone(), self.tune_now().speed);
            self.movie.step(ctx, &audio, speed);
            self.movie.behind(&mut ctx.background(), a, st.veil);
        }
        let top = if self.v.fullscreen { 12. } else { 42. };
        let compact_target = w < 1010. || self.extra.compact;
        let fold = ctx
            .animate_bool(Id::new("side-fold"), compact_target, Tuning::new(0.22, 1.0))
            .clamp(0., 1.);
        let narrow = fold > 0.5;
        let pane = ctx
            .animate_bool(Id::new("drawer"), self.v.pane != Pane::None, Tuning::SMOOTH)
            .clamp(0., 1.);
        let expand = ctx
            .animate_bool(
                Id::new("full"),
                self.v.expanded,
                Tuning::new(if self.v.expanded { 0.53 } else { 0.31 }, 1.),
            )
            .clamp(0., 1.);
        // The big view has its own instead, if it was given one.
        let own = st.waves[style::place::STAGE].kind > 0;
        look::scene(&mut ctx.background(), a, &st.waves[style::place::BACK], style::place::BACK, if own { 1. - expand } else { 1. });
        let hidden = st.side == 4 && !self.v.phone;
        if hidden {
            // It comes when the pointer looks for it at the edge, and leaves with it.
            let over = self.v.frame.side.expand(26.);
            self.v.side_out = !self.v.expanded
                && ctx.input.pointer.is_some_and(|p| {
                    p.x < 7. && p.y > top || self.v.side_out && (over.contains(p) || ctx.input.down)
                });
        }
        let out = ctx.animate_bool(Id::new("side-out"), hidden && self.v.side_out, Tuning::new(0.34, 0.9));
        let loose = st.panes == 0;
        let phone = self.v.phone;
        let edges = phone::edges(ctx);
        let f = if phone {
            phone::frame(vec2(w, h), edges, st.bar_phone)
        } else {
            frame::frame(w, h, top, &st, frame::Now { fold, drawer: if loose { 0. } else { pane }, out, expand })
        };
        let f = match self.v.grew {
            Some((was, at)) => {
                let t = ((ctx.time - at) / look::pace(0.42)).clamp(0., 1.) as f32;
                if t >= 1. {
                    self.v.grew = None;
                } else {
                    ctx.request_repaint();
                }
                was.toward(&f, 1. - (1. - t).powi(3))
            }
            None => f,
        };
        self.v.frame = f;
        let (side, bar, body) = (f.side, f.bar, f.body);
        if let Some(m) = self.v.cover_morph.clone() {
            let ready = p.is_some();
            let x = if m.at >= 0. {
                ((ctx.time - m.at).max(0.) / MORPH_DURATION).clamp(0., 1.) as f32
            } else {
                0.
            };
            let fade = if ready {
                if self.v.page_in_at > 0. {
                    ((ctx.time - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32
                } else {
                    x
                }
            } else {
                0.
            };
            if m.at >= 0. && x >= 1. && ready && fade >= 1. {
                self.v.cover_morph = None;
            }
        }
        let transition = self.v.transition;
        let reveal = matches!(transition, Transition::Reveal);
        if reveal && self.v.entered < 0. {
            self.v.entered = ctx.time;
        }
        let t = if ctx.theme.reduce_motion || !reveal {
            0.
        } else {
            (1. - ((ctx.time - self.v.entered) as f32 / SPINNER_FADE as f32).clamp(0., 1.)).powi(3)
        };
        let slide = match transition {
            Transition::Slide(_) | Transition::SlideX(_) | Transition::Morph
                if !ctx.theme.reduce_motion && st.enter != 3 =>
            {
                if self.v.transition_at < 0. {
                    self.v.transition_at = ctx.time;
                }
                let morph = matches!(transition, Transition::Morph);
                let sign = match transition {
                    Transition::Slide(s) | Transition::SlideX(s) => s,
                    _ => 0.,
                };
                let x = ((ctx.time - self.v.transition_at).max(0.) as f32
                    / if morph { MORPH_DURATION as f32 } else { look::pace(if st.enter == 2 { 0.34 } else { 0.24 }) as f32 })
                .clamp(0., 1.);
                let ease_out = |v: f32| {
                    let v = v.clamp(0., 1.);
                    1. - (1. - v).powi(3)
                };
                let smooth = |v: f32| {
                    let v = v.clamp(0., 1.);
                    v * v * (3. - 2. * v)
                };
                let (out, inn) = if morph {
                    (smooth(x / 0.72), ease_out(x))
                } else {
                    (ease_out(x / 0.26), ease_out((x - 0.20) / 0.80))
                };
                if x < 1. {
                    ctx.request_repaint();
                }
                Some((
                    if morph { 0. } else { sign },
                    out,
                    inn,
                    !morph && matches!(transition, Transition::SlideX(_)),
                ))
            }
            _ => None,
        };
        let (mut new_dx, mut new_dy, old_dx, old_dy, slide_a, old_a) = match slide {
            Some((_, out, inn, _)) if st.enter == 1 && !matches!(transition, Transition::Morph) => (0., 0., 0., 0., inn, 1. - out),
            Some((_, out, inn, _)) if st.enter == 2 && !matches!(transition, Transition::Morph) => (0., 46. * (1. - inn), 0., -10. * out, inn, 1. - out),
            Some((sign, out, inn, true)) => (
                sign * 16. * (1. - inn),
                0.,
                -sign * 8. * out,
                0.,
                inn,
                1. - out,
            ),
            Some((sign, out, inn, false)) => (
                0.,
                sign * 12. * (1. - inn),
                0.,
                -sign * 8. * out,
                inn,
                1. - out,
            ),
            None => (0., 0., 0., 0., 1., 0.),
        };
        if matches!(transition, Transition::Morph) && slide.is_some() {
            new_dx = 19. * (1. - slide_a);
            new_dy = 0.;
        }
        let page_in = if matches!(transition, Transition::Morph) && self.v.page_in_at > 0. {
            let v = ((ctx.time - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32;
            if v < 1. {
                ctx.request_repaint();
            }
            1. - (1. - v).powi(3)
        } else {
            1.
        };
        if t > 0. {
            ctx.request_repaint()
        }
        let chrome = (1. - expand * 2.15).max(0.);
        let lang_ease = if self.v.lang_at > 0. && !self.extra.reduce {
            let v = ((ctx.time - self.v.lang_at) / 0.34).clamp(0., 1.) as f32;
            if v < 1. {
                ctx.request_repaint();
            }
            Some(v * v * (3. - 2. * v))
        } else {
            None
        };
        let lang_alpha = lang_ease.unwrap_or(1.);
        let lang_slide = lang_ease.map_or(0., |e| 8. * (1. - e));
        if slide.is_none() && st.enter == 3 && !matches!(transition, Transition::Reveal) {
            self.v.prev_page = None;
            self.v.prev_route = None;
        }
        if chrome > 0.001 {
            region(ctx, "content", body, |ui| {
                let clip = f.case.unwrap_or(body.expand(42.));
                if let Some(case) = f.case {
                    ui.opacity = chrome;
                    look::piece(ui, "case", case, 28.);
                    ui.opacity = 1.;
                }
                ui.clip = clip;
                if let Some((_, _, inn, _)) = slide {
                    if old_a > 0.001 {
                        if let Some(old_route) = self.v.prev_route.clone() {
                            let old_page = self.v.prev_page.clone();
                            if old_page.is_some() || old_route == Route::Settings {
                                let base_opacity = (1. - t) * chrome;
                                ui.add_enabled(false, |ui| {
                                    ui.opacity = (base_opacity * old_a).clamp(0., 1.);
                                    self.v.rendering_old = true;
                                    self.page_view(
                                        ui,
                                        &old_route,
                                        old_page.as_deref(),
                                        body.translate(vec2(old_dx, old_dy)),
                                    );
                                    self.v.rendering_old = false;
                                });
                            }
                        }
                    }
                    if inn >= 1. {
                        self.v.prev_page = None;
                        self.v.prev_route = None;
                    }
                }
                ui.opacity = (1. - t) * chrome * slide_a * page_in * lang_alpha;
                let route = self.route.clone();
                let area = body.translate(vec2(new_dx, new_dy + lang_slide));
                let page_scroll = self.page_view(ui, &route, p.as_deref(), area);
                if route == Route::home() {
                    self.v.homes.scrolled = page_scroll;
                }
                ui.opacity = 1.;
                self.draw_cover_morph(ui, body, p.is_some(), page_scroll);
            });
            let spinner_alpha = if let Some(done) = self.v.loading_done {
                let v = ((ctx.time - done) / SPINNER_FADE).clamp(0., 1.) as f32;
                if v >= 1. {
                    self.v.loading_done = None;
                    self.v.loading_out_from = 0.;
                    0.
                } else {
                    ctx.request_repaint();
                    self.v.loading_out_from * (1. - v * v * (3. - 2. * v))
                }
            } else if p.is_none() && !matches!(&self.route,Route::Search(q) if !q.is_empty() && self.v.search_filter<=1) {
                if let Some(since) = self.v.loading_since {
                    let v = ((ctx.time - since) / SPINNER_FADE).clamp(0., 1.) as f32;
                    if v < 1. {
                        ctx.request_repaint();
                    }
                    1. - (1. - v).powi(3)
                } else {
                    0.
                }
            } else {
                0.
            };
            if spinner_alpha > 0.002 && !ctx.theme.reduce_motion && !home::has_outline(&self.route) {
                region(ctx, "loading", body, |ui| {
                    spinner(ui, body.center(), spinner_alpha)
                })
            }
            if phone {
                if edges.keyboard < 1. {
                    self.phone_nav(ctx, side, chrome);
                }
            } else if frame::docked(&st) {
                let theme = look::zone(ctx, &st.side_skin);
                self.dock(ctx, side, chrome);
                look::unzone(ctx, theme);
            } else if !hidden || out > 0.01 {
                let pieces = frame::cut_side(side, &st, self.v.side_mid);
                let theme = look::zone(ctx, &st.side_skin);
                Panel::new("sidebar", side)
                    .material(if pieces.len() > 1 { look::nothing() } else { look::panel(ctx) })
                    .order(if hidden { Order::Window } else { Order::Bar })
                    .presence(chrome * if hidden { out.clamp(0., 1.) } else { 1. })
                    .padding(11.)
                    .corner(30.)
                    .show(ctx, |ui| {
                        if pieces.len() > 1 {
                            for (i, p) in pieces.iter().enumerate() {
                                look::piece(ui, i, *p, 30.);
                            }
                        }
                        for p in &pieces {
                            look::wave_in(ui, *p, 30., side, style::place::SIDE, 1.);
                        }
                        let opacity = ui.opacity;
                        ui.opacity = opacity * lang_alpha;
                        self.side(ui, narrow, pieces.len());
                        ui.opacity = opacity;
                    });
                look::unzone(ctx, theme);
            }
            if phone {
                self.phone_tools(ctx, f.tools, chrome);
            } else {
                self.toolbar(ctx, f.tools, chrome);
            }
        }
        if expand > 0.001 {
            ctx.no_tooltips = !self.extra.tips;
            if phone {
                self.phone_full(ctx, f.full, expand);
            } else {
                self.full(ctx, f.full, expand);
            }
            ctx.no_tooltips = false;
        }
        if pane > 0.001 || self.v.pane != Pane::None {
            if phone {
                self.phone_sheet(ctx, f.drawer, pane);
            } else if loose {
                self.loose_pane(ctx, top, bar, pane);
            } else {
                self.drawer(ctx, f.drawer, f.drawer, pane, 28.);
            }
        }
        self.v.seen_pane = self.v.pane;
        if !phone {
            self.square(ctx, top);
        }
        self.search_history(ctx, if st.bar_top { h } else { bar.top() });
        // From side to side it has no corners of its own.
        let corner = if phone { phone::corner(st.bar_phone) } else if st.bar == 1 && !st.boxed && st.bar_cut == 0 { 0. } else if st.bar == 2 && st.bar_cut == 0 { 47. } else { 33. };
        let [one, two] = playback::cuts(bar);
        let pieces = frame::cut_bar(bar, &st, one, two);
        let theme = look::zone(ctx, &st.bar_skin);
        // On a phone it leaves with the page: the whole player has it all.
        let there = if phone { if edges.keyboard > 0. { 0. } else { chrome } } else { 1. };
        Panel::new("player", bar)
            .material(if pieces.len() > 1 { look::nothing() } else { look::panel(ctx) })
            .presence(there)
            .padding(0.)
            .corner(corner)
            .show(ctx, |ui| {
                for (i, p) in pieces.iter().enumerate() {
                    if pieces.len() > 1 {
                        look::piece(ui, i, *p, corner);
                    }
                    // One wave that goes from a piece to the next.
                    look::wave_in(ui, *p, corner, bar, style::place::BAR, 1.);
                }
                let opacity = ui.opacity;
                ui.opacity = opacity * lang_alpha;
                ui.ctx.no_tooltips = !self.extra.tips;
                if !phone {
                    self.bar(ui, bar);
                } else if there > 0.01 {
                    self.phone_bar(ui, bar);
                }
                ui.ctx.no_tooltips = false;
                ui.opacity = opacity;
            });
        look::unzone(ctx, theme);
        self.dj_panel(ctx);
        self.pops(ctx, bar);
        self.menu(ctx);
        self.credits_modal(ctx);
        self.artist_modal(ctx);
        if ask {
            self.accounts_step(ctx);
        } else if show_news {
            if self.news.as_mut().is_some_and(|news| news.show(ctx)) {
                self.news = None;
                ctx.request_repaint();
            }
        } else {
            self.updater.show(ctx, self.extra.reduce);
        }
        self.dj_dismiss(ctx);
    }
    fn search_history(&mut self, ctx: &mut Context, bottom: f32) {
        let mut allowed = self.v.search_history_open
            && !self.v.expanded
            && !self.v.fullscreen
            && self.v.pane == Pane::None
            && self.v.search_rect.width() > 1.;
        if self.v.search_history_open && !allowed {
            self.v.search_history_open = false;
        }
        let screen_w = ctx.screen.width();
        let search = self.v.search_rect;
        let items = self.history_items();
        let row_h = 64.;
        let pad = 14.;
        let pw = search.width().max(540.).min((screen_w - 32.).max(320.));
        let px = (search.center().x - pw * 0.5).clamp(16., (screen_w - 16. - pw).max(16.));
        let py = search.bottom() + 8.;
        let max_bottom = (bottom - 10.).max(py + 120.);
        let max_h = (max_bottom - py).max(150.);
        let natural = if items.is_empty() {
            pad * 2. + 28. + 6. + 48.
        } else {
            pad * 2. + 28. + 6. + items.len() as f32 * row_h + 6. + 36.
        };
        let ph = natural.min(max_h);
        let prect = rect(px, py, pw, ph);
        if allowed {
            let pointer_out = ctx
                .input
                .pointer
                .is_some_and(|p| ctx.input.pressed && !prect.contains(p) && !search.contains(p));
            let keyboard_blur =
                !self.v.editing && !ctx.input.down && !ctx.input.pressed && !ctx.input.released;
            if pointer_out || !ctx.input.focused || keyboard_blur {
                self.v.search_history_open = false;
                allowed = false;
                if pointer_out || keyboard_blur {
                    ctx.set_focus(None);
                }
            }
        }
        let open = allowed;
        let t = ctx.animate_bool(Id::new("search-history-open"), open, Tuning::SMOOTH);
        if t <= 0.001 {
            return;
        }
        let mut remove: Option<String> = None;
        let mut clear = false;
        let mut opened: Option<(RecentItem, Rect, bool, Icon)> = None;
        let loading = self.v.history_loading;
        Panel::new("search-history", prect)
            .presence(t)
            .order(Order::Window)
            .padding(pad)
            .corner(32.)
            .show(ctx, |ui| {
                ui.opacity *= t;
                ui.spacing = 6.;
                let h = row(ui, 28.);
                text(ui, h, tr("Search history"), 17., Weight::Bold, WHITE);
                if items.is_empty() {
                    let a = row(ui, 48.);
                    text(
                        ui,
                        a,
                        if loading {
                            tr("Loading history…")
                        } else {
                            tr("No recent searches yet.")
                        },
                        14.,
                        Weight::Regular,
                        MUTED,
                    );
                } else {
                    let list_h = (ui.available_height() - 48.).max(30.);
                    ScrollArea::new()
                        .id("search-history-list")
                        .height(list_h)
                        .fade(4., 14.)
                        .show(ui, |ui| {
                            ui.spacing = 0.;
                            for (i, item) in items.iter().enumerate() {
                                let b = row(ui, row_h);
                                if !b.intersects(&ui.clip) {
                                    continue;
                                }
                                let (r, hover) =
                                    hit(ui, ("history-row", i, &item.uri), b, &item.title);
                                let inside = ui
                                    .ctx
                                    .input
                                    .pointer
                                    .is_some_and(|p| r.rect.contains(p) && ui.clip.contains(p));
                                ui.painter().fill(
                                    b,
                                    14.,
                                    Color::white(if inside { 1. } else { hover } * 0.09),
                                );
                                let round = item.kind == EntityKind::Artist
                                    || item.uri.starts_with("spotify:user:")
                                    || item.uri.starts_with("spotify:author:");
                                let fallback = if item.uri.starts_with("spotify:user:") {
                                    Icon::User
                                } else if item.uri == LIKED
                                    || item.uri == COLLECTION_TRACKS_URI
                                    || item.uri == LIKED_SONGS_URI
                                {
                                    Icon::Heart
                                } else {
                                    Icon::Music
                                };
                                let art_rect = sub(b, 4., 6., 52., 52.);
                                self.cover(ui, art_rect, &item.art, round, fallback);
                                text(
                                    ui,
                                    sub(b, 66., 9., (b.width() - 112.).max(80.), 25.),
                                    &item.title,
                                    15.5,
                                    Weight::Semibold,
                                    WHITE,
                                );
                                text(
                                    ui,
                                    sub(b, 66., 34., (b.width() - 112.).max(80.), 21.),
                                    shelf::said(&item.subtitle),
                                    13.,
                                    Weight::Regular,
                                    MUTED,
                                );
                                let xa = ui.ctx.animate_bool(
                                    ui.make_id(("history-x", i, &item.uri)),
                                    inside && open,
                                    Tuning::SNAP,
                                );
                                if open && (inside || xa > 0.01) {
                                    let old = ui.opacity;
                                    ui.opacity *= xa.clamp(0., 1.);
                                    if icon(
                                        ui,
                                        ("history-remove", i, &item.uri),
                                        sub(b, b.width() - 44., 14., 36., 36.),
                                        Icon::Close,
                                        tr("Remove from search history"),
                                        false,
                                    ) {
                                        remove = Some(item.uri.clone());
                                    }
                                    ui.opacity = old;
                                }
                                if open && r.clicked() {
                                    opened = Some((item.clone(), art_rect, round, fallback));
                                }
                            }
                        });
                    let f = row(ui, 36.);
                    let (fr, fh) = hit(ui, "clear-search-history", f, tr("Clear search history"));
                    ui.painter().fill(f, 12., Color::white(fh * 0.06));
                    ui.painter().icon(
                        vec2(f.left() + 15., f.center().y),
                        16.,
                        Icon::Trash,
                        MUTED.lerp(WHITE, fh),
                    );
                    text(
                        ui,
                        sub(f, 30., 0., f.width() - 34., 36.),
                        tr("Clear search history"),
                        13.5,
                        Weight::Semibold,
                        MUTED.lerp(WHITE, fh),
                    );
                    if open && fr.clicked() {
                        clear = true;
                    }
                }
            });
        if let Some(uri) = remove {
            self.remove_history_item(&uri);
        }
        if clear {
            self.clear_history();
        }
        if let Some((item, from, round, fallback)) = opened {
            self.v.search_history_open = false;
            self.v.editing = false;
            self.v.query.clear();
            ctx.set_focus(None);
            if let Some(route) = Route::link(&item.uri) {
                if !self.morph_open_overlay(route.clone(), item.art.clone(), round, fallback, from)
                {
                    self.go(route);
                }
            } else {
                self.go(Route::Search(item.title));
            }
        }
    }

    fn toolbar(&mut self, ctx: &mut Context, a: Rect, chrome: f32) {
        let y = a.center().y;
        let x = a.left();
        let st = look::style();
        Panel::new("history", rect(x, y - 21., 86., 42.))
            .material(look::panel(ctx))
            .presence(chrome)
            .corner(Corner::Capsule)
            .padding(0.)
            .show(ctx, |ui| {
                for (i, ic, label, enabled) in [
                    (0, Icon::ChevronLeft, tr("Back"), !self.v.past.is_empty()),
                    (
                        1,
                        Icon::ChevronRight,
                        tr("Forward"),
                        !self.v.forward.is_empty(),
                    ),
                ] {
                    let b = rect(x + 3. + i as f32 * 40., y - 19., 38., 38.);
                    if !enabled {
                        ui.painter().icon(b.center(), 20., ic, Color::white(0.29))
                    } else if icon(ui, label, b, ic, label, false) {
                        if i == 0 {
                            self.history_back()
                        } else {
                            self.history_forward()
                        }
                    }
                }
            });
        let width = (a.width() - 300.).clamp(200., 500.);
        let width = if st.search == 0 { width } else { width.min(420.) };
        let left = match st.search {
            1 => x + 98.,
            // Between the buttons of both ends, which aren't as wide.
            0 => (a.center().x - width * 0.5).max(x + 142.),
            2 => a.right() - 106. - width,
            _ => a.center().x - width * 0.5,
        };
        self.search_box(ctx, rect(left, y - 21., width, 42.), chrome);
        region_in(ctx, "tools", Order::Bar, a, |ui| {
            ui.opacity = chrome;
            if st.head == 1 {
                look::piece(ui, "head", a.expand2(vec2(8., 0.)), 26.);
            }
            self.account_faces(ui, vec2(a.right(), y));
            let on = self.v.pane == Pane::Studio;
            if a.width() > 560. && icon(ui, "studio", rect(if look::style().search == 1 { a.right() - 136. } else { x + 94. }, y - 19., 38., 38.), Icon::Sparkles, "Personalizar", on) {
                (self.v.pane, self.v.studio.zone) = (if on { Pane::None } else { Pane::Studio }, 0);
            }
        });
    }
    pub fn search_box(&mut self, ctx: &mut Context, search: Rect, chrome: f32) {
        self.v.search_rect = search;
        let width = search.width();
        Panel::new("search", search)
            .material(look::panel(ctx))
            .presence(chrome)
            .padding(3.)
            .corner(Corner::Capsule)
            .show(ctx, |ui| {
                let typing = self.v.finder.typing;
                if typing && !self.dj.editing && self.v.menu.is_none() {
                    self.finder_keys(ui.ctx);
                    // Straight to the music, without leaving the keyboard.
                    if ui.ctx.input.modifiers.ctrl && ui.ctx.input.key(Key::Enter) && self.play_first(ui.ctx) {
                        ui.ctx.input.take_key(Key::Enter);
                        ui.ctx.set_focus(None);
                    }
                }
                let rest = if typing { self.completion() } else { None };
                let submit = ui.ctx.input.key(Key::Enter)
                    && !self.dj.editing
                    && matches!(self.route, Route::Search(_))
                    && self.v.menu.is_none();
                let ear = self.can_hear();
                if ear {
                    self.mic_button(ui, rect(search.right() - 39., search.center().y - 17., 34., 34.), Ear::Search);
                }
                let r = ui.add(
                    TextEdit::new(&mut self.v.query)
                        .search()
                        .hint(if width < 365. {
                            "Spotify + YouTube Music"
                        } else {
                            "Buscar en Spotify y YouTube Music"
                        })
                        .completion(rest.as_deref())
                        .width(width - if ear { 44. } else { 6. }),
                );
                if self.v.focus_search {
                    ui.ctx.set_focus(Some(r.id));
                    self.v.focus_search = false;
                    ui.ctx.request_repaint()
                }
                self.v.editing = r.focused;
                self.v.finder.typing = r.focused;
                if r.focused {
                    if self.v.query.trim().is_empty() {
                        if !self.v.search_history_open {
                            self.v.search_history_open = true;
                            self.refresh_history(ui.ctx.time, false);
                        }
                    } else {
                        self.v.search_history_open = false;
                    }
                }
                if r.changed {
                    self.v.search_at = Some(ui.ctx.time + 0.18)
                }
                if submit || self.v.search_at.is_some_and(|at| ui.ctx.time >= at) {
                    let q = self.v.query.trim().to_owned();
                    self.v.search_at = None;
                    self.v.search_history_open = false;
                    if q.is_empty() {
                        // On a phone the search is a place of its own.
                        if self.v.phone {
                            self.go(Route::Search(q))
                        } else if matches!(self.route, Route::Search(_)) {
                            self.go(Route::home())
                        }
                    } else if q.contains("spotify.link/") && !q.contains(' ') {
                        self.jobs.short_link(q);
                        ui.ctx.set_focus(None)
                    } else if let Some(route) = Route::link(&q) {
                        self.go(route);
                        ui.ctx.set_focus(None)
                    } else {
                        let r = Route::Search(q.clone());
                        if matches!(self.route, Route::Search(_)) {
                            self.route = r.clone();
                            self.v.transition = Transition::Reveal;
                            self.v.transition_at = -1.;
                            self.v.entered = -1.;
                            self.ensure(&r);
                        } else {
                            self.go(r)
                        }
                        if submit {
                            self.extra.remember(&q);
                            ui.ctx.set_focus(None)
                        }
                    }
                }
            });
    }
    /// The places of the app: icon, name, where it goes and whether it's there.
    fn links(&self) -> [(Icon, &'static str, Route, bool); 8] {
        [
            (
                Icon::Home,
                tr("Home"),
                Route::home(),
                matches!(self.route, Route::Home(_)),
            ),
            (
                Icon::Library,
                tr("Your Library"),
                Route::library(),
                matches!(self.route, Route::Library(_)),
            ),
            (
                Icon::Heart,
                tr("Liked Songs"),
                Route::item(LIKED),
                self.route.uri() == LIKED,
            ),
            (
                Icon::Star,
                "Shazam",
                Route::Moments,
                self.route == Route::Moments,
            ),
            (
                Icon::Both,
                "Playlists mixtas",
                Route::Mixes,
                self.route == Route::Mixes,
            ),
            (
                Icon::Clock,
                tr("Recents"),
                Route::Recents(0),
                matches!(self.route, Route::Recents(_)),
            ),
            (
                Icon::Download,
                "Sin conexión",
                Route::Downloads,
                self.route == Route::Downloads,
            ),
            (
                Icon::Folder,
                tr("Local Files"),
                Route::Files,
                self.route == Route::Files,
            ),
        ]
    }
    /// The places and the saved covers in a row that grows under the pointer.
    fn dock(&mut self, ctx: &mut Context, a: Rect, t: f32) {
        let mut saved = Vec::new();
        if let Some(Page::Library(l)) = self.pages.get(&Route::library()).map(AsRef::as_ref) {
            let room = ((a.width() - 9. * 48. - 38.) / 48.).max(0.) as usize;
            saved = l.items.iter().filter(|i| i.uri != LIKED && i.uri != LIKED_SONGS_URI && i.kind != LibraryKind::Folder).take(room).cloned().collect();
        }
        const STEP: f32 = 48.;
        let gap = if saved.is_empty() { 0. } else { 20. };
        // The places, with the settings after them.
        let long = (self.links().len() + 1 + saved.len()) as f32 * STEP + gap + 18.;
        let b = Rect::from_center_size(a.center(), vec2(long.min(a.width()), a.height()));
        let still = ctx.theme.reduce_motion;
        let up = look::style().side == 3;
        Panel::new("dock", b).material(look::panel(ctx)).presence(t).padding(0.).corner(25.).show(ctx, |ui| {
            look::wave_in(ui, b, 25., b, style::place::SIDE, 1.);
            let over = ui.ctx.animate_bool(Id::new("dock-over"), ui.ctx.input.pointer.is_some_and(|p| b.expand(6.).contains(p)), Tuning::SMOOTH).clamp(0., 1.);
            let px = ui.ctx.input.pointer.map_or(-999., |p| p.x);
            // How much each one grows: whole under the pointer, nothing two places away.
            let grow = |x: f32| if still { 0. } else { (1. - ((x - px).abs() / (STEP * 2.1))).clamp(0., 1.).powi(2) * over };
            let lift = |s: f32| if up { -(s - 40.) * 0.5 } else { (s - 40.) * 0.5 };
            let mut x = b.left() + 9. + STEP * 0.5;
            let places = self.links().into_iter().chain([(Icon::Gear, tr("Settings"), Route::Settings, self.route == Route::Settings)]);
            let mut go = None;
            for (n, (i, label, route, on)) in places.enumerate() {
                let cell = Rect::from_center_size(vec2(x, b.center().y), vec2(STEP, a.height()));
                let (r, h) = hit(ui, ("dock", n), cell, label);
                let on = ui.ctx.animate_bool(r.id.with("on"), on, Tuning::SMOOTH).clamp(0., 1.);
                let size = 40. * (1. + 0.36 * grow(x)) - 4. * press(ui, &r);
                let tile = Rect::from_center_size(vec2(x, b.center().y + lift(size)), vec2(size, size));
                let mut p = ui.painter();
                p.fill(tile, size * 0.32, Color::white(0.05 + 0.07 * h).lerp(accent_color().fade(0.28), on));
                let c = if i == Icon::Heart { PINK } else { MUTED.lerp(WHITE, h).lerp(accent_color(), on) };
                drop(p);
                glyph(ui, tile.center(), size * 0.54, i, c);
                let mut p = ui.painter();
                let dot = vec2(x, if up { b.bottom() - 5. } else { b.top() + 5. });
                p.fill(Rect::from_center_size(dot, vec2(12. * on, 3.)), Corner::Capsule, accent_color().fade(on));
                if r.hovered {
                    tooltip(ui.ctx, r.id, tile, label);
                }
                if r.clicked() {
                    go = Some((route, n));
                }
                x += STEP;
            }
            if !saved.is_empty() {
                ui.painter().fill(rect(x - STEP * 0.5 + 9.5, b.top() + 14., 1., b.height() - 28.), 0., Color::white(0.18));
                x += gap;
            }
            let mut open = None;
            for item in &saved {
                let cell = Rect::from_center_size(vec2(x, b.center().y), vec2(STEP, a.height()));
                let menu = Menu::library_item(item);
                self.v.right_targets.push((cell, menu.clone()));
                let (r, _) = hit(ui, &item.uri, cell, &item.name);
                let size = 40. * (1. + 0.36 * grow(x)) - 4. * press(ui, &r);
                let tile = Rect::from_center_size(vec2(x, b.center().y + lift(size)), vec2(size, size));
                self.cover(ui, tile, &item.art, item.kind == LibraryKind::Artist, Icon::Music);
                if r.hovered {
                    tooltip(ui.ctx, r.id, tile, &item.name);
                }
                if r.clicked() {
                    open = Some(item.clone());
                }
                if r.secondary_clicked {
                    self.popup(ui.ctx, menu);
                }
                x += STEP;
            }
            if let Some((route, n)) = go {
                self.navigate_side(route, n);
            } else if let Some(item) = open {
                self.open_saved(ui.ctx, &item);
            }
        });
    }
    fn open_saved(&mut self, ctx: &mut Context, item: &LibraryItem) {
        let route = if item.kind == LibraryKind::YourEpisodes {
            Some(Route::item(&format!("spotify:playlist:{YOUR_EPISODES_PLAYLIST_ID}")))
        } else {
            Route::link(&item.uri)
        };
        match route {
            Some(route) => self.navigate_side(route, 8),
            None => self.open(ctx, &item.uri),
        }
    }
    fn side(&mut self, ui: &mut Ui, narrow: bool, pieces: usize) {
        let a = ui.available();
        ui.clip = ui.clip.intersect(a);
        let x = a.left();
        let w = a.width();
        let y = a.top();
        if narrow {
            logo(ui, rect(x + 8., y + 10., 30., 30.))
        }
        if !narrow {
            text(
                ui,
                rect(x + 12., y + 4., (w - 48.).max(0.), 40.),
                tr("Library"),
                22.,
                Weight::Bold,
                WHITE,
            );
            if !self.extra.compact
                && icon(
                    ui,
                    "collapse",
                    rect(a.right() - 35., y + 9., 32., 32.),
                    Icon::ChevronLeft,
                    tr("Collapse sidebar"),
                    false,
                )
            {
                self.extra.compact = true
            }
        } else if hit(ui, "expand-side", rect(x, y, w, 48.), tr("Expand sidebar"))
            .0
            .clicked()
        {
            self.extra.compact = false
        }
        let links = self.links();
        let count = links.len() as f32;
        let top = y + 52.;
        // All of them, above the settings button, also in the smallest window.
        let room = (a.bottom() - 46. - top) / links.len() as f32;
        let step = room.clamp(28., 38.);
        self.v.side_mid = top + step * links.len() as f32 + 6. - (a.top() - 11.);
        let active = links.iter().position(|v| v.3);
        let active_id = ui.make_id("nav-active");
        let target = if let Some(i) = active {
            let t = i as f32;
            ui.ctx.set(active_id, t);
            t
        } else {
            ui.ctx.get(active_id)
        };
        let pos = ui.ctx.animate(ui.make_id("nav"), target, Tuning::SMOOTH);
        let pill = ui
            .ctx
            .animate_bool(ui.make_id("nav-pill"), active.is_some(), Tuning::SMOOTH)
            .clamp(0., 1.);
        if pill > 0.001 {
            let b = rect(x, top + pos * step, w, step - 3.);
            let opacity = ui.opacity;
            ui.opacity *= pill;
            surface(ui, b, 16., 0.8);
            ui.painter().fill(b, 16., accent_color().fade(0.11));
            ui.opacity = opacity;
        }
        for (i, (ic, label, route, on)) in links.into_iter().enumerate() {
            let b = rect(x, top + i as f32 * step, w, step - 3.);
            if nav(ui, b, label, ic, on, narrow) {
                self.navigate_side(route, i);
            }
        }
        let b = rect(x, a.bottom() - 42., w, 42.);
        let settings_on = self.route == Route::Settings;
        let settings_pill = ui
            .ctx
            .animate_bool(ui.make_id("nav-settings-pill"), settings_on, Tuning::SMOOTH)
            .clamp(0., 1.);
        if settings_pill > 0.001 {
            let opacity = ui.opacity;
            ui.opacity *= settings_pill;
            surface(ui, b, 16., 0.8);
            ui.painter().fill(b, 16., accent_color().fade(0.11));
            ui.opacity = opacity;
        }
        if nav(ui, b, tr("Settings"), Icon::Gear, settings_on, narrow) {
            self.navigate_side(Route::Settings, 9)
        }
        // The gap between two pieces takes the place of the line.
        let y = top + step * count + 8. + if pieces > 1 { look::style().seam } else { 0. };
        let b = if pieces > 2 { b.translate(vec2(0., -look::style().seam - 14.)) } else { b };
        if b.top() - y < 45. {
            return;
        }
        if pieces == 1 {
            ui.painter().fill(rect(x + 7., y, w - 14., 1.), 0., Color::white(0.1));
        }
        if !narrow {
            text(
                ui,
                rect(x + 12., y + 12., w - 54., 32.),
                tr("SAVED"),
                11.5,
                Weight::Bold,
                faint_color(),
            )
        }
        if icon(
            ui,
            "create",
            rect(a.right() - 38., y + 10., 36., 36.),
            Icon::Plus,
            tr("Create"),
            false,
        ) {
            self.popup(ui.ctx, Menu::Create)
        }
        if b.top() - y < 88. {
            return;
        }
        if let Some(p) = self.pages.get(&Route::library()).cloned() {
            if let Page::Library(lib) = p.as_ref() {
                let chips = if narrow { 0. } else { 34. };
                if !narrow {
                    let mut cx = x + 4.;
                    let names = ["Playlists", "Álbumes", "Artistas"];
                    // In some languages the three only fit smaller.
                    let long: f32 = names.iter().map(|n| ui.ctx.measure(n, 12., Weight::Semibold).x).sum();
                    let k = ((w - 8. - 10. - 3. * 14.) / long).clamp(0.8, 1.);
                    let around = ((w - 8. - 10. - long * k) / 3.).clamp(8., 18.);
                    for (i, name) in names.into_iter().enumerate() {
                        let on = self.extra.side_filter == i + 1;
                        let cw = ui.ctx.measure(name, 12. * k, Weight::Semibold).x + around;
                        let c = rect(cx, y + 47., cw, 26.);
                        let (r, h) = hit(ui, ("side-filter", i), c, name);
                        let t = ui.ctx.animate_bool(r.id.with("on"), on, Tuning::SMOOTH).clamp(0., 1.);
                        ui.painter().fill(c, Corner::Capsule, Color::white(0.07 + h * 0.06).lerp(accent_color(), t));
                        center(ui, c, name, 12. * k, Weight::Semibold, muted_color().lerp(ink_color(), t));
                        if r.clicked() {
                            self.extra.side_filter = if on { 0 } else { i + 1 };
                        }
                        cx += cw + 5.;
                    }
                }
                let kinds = self.extra.side_filter;
                ui.in_rect("playlists", rect(x, y + 48. + chips, w, b.top() - y - 52. - chips), |ui| {
                    ScrollArea::new().fade(7., 20.).show(ui, |ui| {
                        ui.spacing = 2.;
                        for item in lib
                            .items
                            .iter()
                            .filter(|i| i.uri != LIKED && i.uri != LIKED_SONGS_URI)
                            .filter(|i| {
                                narrow
                                    || match kinds {
                                        1 => matches!(i.kind, LibraryKind::Playlist | LibraryKind::Folder),
                                        2 => i.kind == LibraryKind::Album,
                                        3 => i.kind == LibraryKind::Artist,
                                        _ => true,
                                    }
                            })
                        {
                            let b = row(ui, 50.);
                            if !ui.clip.intersects(&b) {
                                continue;
                            }
                            let menu = Menu::library_item(item);
                            self.v.right_targets.push((b, menu.clone()));
                            let (r, h) = hit(ui, &item.uri, b, &item.name);
                            let on = self.route.uri() == item.uri;
                            let on = ui
                                .ctx
                                .animate_bool(r.id.with("on"), on, Tuning::SMOOTH)
                                .clamp(0., 1.);
                            ui.painter().fill(
                                b,
                                13.,
                                Color::white(0.14 * on + h * 0.08 * (1. - on)),
                            );
                            let cover = sub(b, 6., 6., 38., 38.);
                            if item.kind == LibraryKind::Folder {
                                ui.painter()
                                    .icon(cover.center(), 24., Icon::Folder, accent_color())
                            } else {
                                self.cover(
                                    ui,
                                    cover,
                                    &item.art,
                                    item.kind == LibraryKind::Artist,
                                    Icon::Music,
                                )
                            }
                            if item.kind != LibraryKind::Folder {
                                let on = if lists::is_mixed(&item.uri) {
                                    global_search::On::Both
                                } else if youtube::is_youtube(&item.uri) {
                                    global_search::On::YouTube
                                } else {
                                    global_search::On::Spotify
                                };
                                global_search::logo_sized(ui, cover.max - vec2(5., 5.), on, 13.);
                            }
                            if !narrow {
                                let kind = match item.kind {
                                    LibraryKind::Playlist => "Playlist",
                                    LibraryKind::Album => "Álbum",
                                    LibraryKind::Artist => "Artista",
                                    LibraryKind::Folder => "Carpeta",
                                    _ => "Guardado",
                                };
                                let by = item.subtitle.trim_start_matches("YouTube Music").trim_start_matches(" · ");
                                let by = shelf::said(by);
                                let line = if by.is_empty() || by == kind { kind.to_owned() } else { format!("{kind} · {by}") };
                                text(ui, sub(b, 54., 26., w - 63., 18.), &line, 12., Weight::Regular, faint_color());
                                text(
                                    ui,
                                    sub(b, 54., 6., w - 63., 21.),
                                    &item.name,
                                    14.,
                                    Weight::Medium,
                                    muted_color().lerp(text_color(), on),
                                )
                            }
                            if r.clicked() {
                                self.open_saved(ui.ctx, item);
                            }
                            if r.secondary_clicked {
                                let menu = Menu::library_item(item);
                                self.popup(ui.ctx, menu)
                            }
                        }
                    })
                })
            }
        }
    }
}
fn nav(ui: &mut Ui, b: Rect, label: &str, i: Icon, on: bool, narrow: bool) -> bool {
    let (r, h) = hit(ui, label, b, label);
    let on = ui
        .ctx
        .animate_bool(r.id.with("on"), on, Tuning::SMOOTH)
        .clamp(0., 1.);
    let d = press(ui, &r);
    let txt = text_color();
    let mut_c = muted_color();
    let acc = accent_color();
    let base = mut_c.lerp(txt, h);
    let c = base.lerp(txt, on);
    let hov_bg = css::active()
        .button_hover_bg
        .map(|bg| bg.fade(h * 0.6))
        .unwrap_or_else(|| Color::white(h * 0.08));
    let mut p = ui.painter();
    p.fill(b.shrink(d * 2.), 15., hov_bg);
    drop(p);
    glyph(ui, vec2(b.left() + 23., b.center().y), 21. - d * 2., i, if i == Icon::Heart { PINK } else { base.lerp(acc, on) });
    if narrow {
        if r.hovered {
            tooltip(ui.ctx, r.id, b, label)
        }
    } else {
        text(
            ui,
            sub(b, 46., 0., b.width() - 50., b.height()),
            label,
            15.5,
            Weight::Semibold,
            c,
        )
    }
    r.clicked()
}
