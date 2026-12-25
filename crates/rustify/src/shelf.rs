//! The library: the places of one's own on top, and under them everything saved, as a
//! wall of covers or as rows.
use super::*;
use global_search::{logo_sized, On};
use menus::Menu;

const SORTS: [&str; 3] = ["Recientes", "De la A a la Z", "Por tipo"];
const GAP: f32 = 14.;

/// What a kind of saved thing is called, its icon and its place among the filters.
fn sort_of(kind: LibraryKind) -> (&'static str, Icon, usize) {
    use LibraryKind::*;
    match kind {
        Playlist => (tr("Playlist"), Icon::Music, 1),
        LikedSongs => (tr("Collection"), Icon::Heart, 1),
        Album => (tr("Album"), Icon::Music, 2),
        Artist => (tr("Artist"), Icon::User, 3),
        Show => (tr("Podcast"), Icon::Mic, 4),
        YourEpisodes => (tr("Episodes"), Icon::Mic, 4),
        Audiobook => (tr("Audiobook"), Icon::Library, 5),
        Folder => (tr("Folder"), Icon::Folder, 6),
        _ => (tr("Saved"), Icon::Star, 0),
    }
}
/// Where it opens from.
fn address(item: &LibraryItem) -> &str {
    match item.kind {
        LibraryKind::LikedSongs => LIKED,
        LibraryKind::YourEpisodes => "spotify:playlist:37i9dQZF1FgnTBfUlzkeKt",
        _ => &item.uri,
    }
}
/// What the services say with a fixed English word, in the language of the app.
pub fn said(line: &str) -> &str {
    match line {
        "You" => tr("Yours"),
        "Artist" | "Album" | "Playlist" | "Podcast" | "Show" | "Episode" | "Audiobook" | "Profile" | "Collection" | "Genre" | "Author" | "Track" | "Unknown" => tr(line),
        _ => line,
    }
}
/// The line under a name. The service goes as a logo, so its name is left out.
fn under(item: &LibraryItem, kind: &str) -> String {
    let by = item.subtitle.trim_start_matches("YouTube Music").trim_start_matches([' ', '·']);
    let by = said(by);
    if by.is_empty() || by == kind {
        kind.into()
    } else {
        format!("{kind} · {by}")
    }
}

impl Desk {
    pub fn library_page(&mut self, ui: &mut Ui, l: &LibraryV3) {
        if self.v.show_mix {
            self.youtube_settings(ui);
            return;
        }
        let route = self.route.clone();
        let folder = route.uri();
        let label = self.library().iter().find(|x| x.uri == folder).map_or(tr("Your Library"), |x| x.name.as_str()).to_owned();
        let w = ui.available_width();
        let phone = self.v.phone;
        let a = row(ui, if phone { 60. } else { 66. });
        text(ui, sub(a, 0., 0., w - if phone { 100. } else { 280. }, 40.), &look::cased(&label), 33., Weight::Bold, WHITE);
        let count = l.items.len();
        let tally = if count == 1 { tr("1 cosa guardada").to_owned() } else { tf("{count} cosas guardadas", &[("count", &count.to_string())]) };
        text(ui, sub(a, 1., 43., w - 100., 18.), &tally, 12.5, Weight::Medium, MUTED);
        let mix = if phone {
            icon(ui, "my-mix", sub(a, w - 92., 2., 42., 42.), Icon::Sparkles, "Mi mezcla", false)
        } else {
            pill(ui, "my-mix", sub(a, w - 262., 9., 132., 40.), "Mi mezcla", Some(Icon::Sparkles), false)
        };
        if mix {
            self.v.show_mix = true;
        }
        let new = if phone {
            icon(ui, "new", sub(a, w - 44., 2., 42., 42.), Icon::Plus, tr("Create"), true)
        } else {
            pill(ui, "new", sub(a, w - 122., 9., 122., 40.), tr("Create"), Some(Icon::Plus), true)
        };
        if new {
            self.popup(ui.ctx, Menu::Create)
        }
        if folder.is_empty() {
            if phone {
                self.phone_places(ui);
            } else {
                self.shelf_places(ui);
            }
        }
        self.shelf_tools(ui);
        let items = self.shelf_items(l);
        if items.is_empty() {
            let searching = !self.v.lib_search.trim().is_empty() || self.v.filter != 0 || self.v.lib_source != 0;
            if searching {
                empty(ui, Icon::Search, "Nada coincide", "Cambia los filtros o el texto que buscas.")
            } else {
                empty(ui, Icon::Library, tr("Nothing saved here yet"), tr("Find something you like in Search."))
            }
            return;
        }
        self.shelf_wall(ui, l, &items);
    }

    /// The four places that are always there.
    fn shelf_places(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let cols = if w >= 700. { 4 } else { 2 };
        let tile = (w - GAP * (cols - 1) as f32) / cols as f32;
        let area = ui.allocate(vec2(w, (4 / cols) as f32 * (78. + GAP) - GAP + 4.));
        let places = [
            (Icon::Heart, "Me gusta", "Tus canciones", Route::item(LIKED), 0xff5fa8, 0x8a5cff),
            (Icon::Both, "Playlists mixtas", "Las dos apps juntas", Route::Mixes, 0x22d3c5, 0x2f6bff),
            (Icon::Clock, "Recientes", "Lo que sonó", Route::Recents(0), 0xffa24d, 0xff4d6d),
            (Icon::Folder, "En este equipo", "Tus archivos", Route::Files, 0x5fd67a, 0x2a8f8a),
        ];
        for (n, (icon, name, about, to, from, into)) in places.into_iter().enumerate() {
            let at = sub(area, (n % cols) as f32 * (tile + GAP), (n / cols) as f32 * (78. + GAP), tile, 78.);
            let (r, h) = hit(ui, ("shelf-place", n), at, name);
            let lit = at.translate(vec2(0., -2.5 * h));
            let mut p = ui.painter();
            p.gradient(lit, 18., Color::hex(from).fade(0.42 + 0.2 * h), Color::hex(into).fade(0.2 + 0.16 * h), vec2(1., 0.8));
            p.stroke_gradient(lit, 18., 1., Color::white(0.34 + 0.2 * h), Color::white(0.06));
            drop(p);
            glyph(ui, vec2(lit.left() + 30., lit.center().y), 24. + 3. * h, icon, WHITE);
            text(ui, sub(lit, 54., 17., tile - 62., 24.), name, 15.5, Weight::Bold, WHITE);
            text(ui, sub(lit, 54., 42., tile - 62., 20.), about, 12., Weight::Medium, Color::white(0.72));
            if r.clicked() {
                self.go(to);
            }
        }
        ui.space(2.);
    }

    /// Kind, service, order, shape and a search of its own.
    fn shelf_tools(&mut self, ui: &mut Ui) {
        let kinds = [tr("All"), tr("Playlists"), tr("Albums"), tr("Artists"), tr("Podcasts"), tr("Books"), tr("Folders")];
        if self.v.phone {
            phone::strip(ui, "shelf-kinds", &kinds, &mut self.v.filter);
        } else {
            ui.add(Segmented::new(&mut self.v.filter, &kinds).fit().width(650.));
        }
        let w = ui.available_width();
        let wide = w >= 780.;
        let a = row(ui, if wide { 40. } else { 86. });
        let source_w = 250f32.min(w - 204.);
        ui.in_rect("shelf-source", sub(a, 0., 2., source_w, 36.), |ui| {
            ui.add(Segmented::new(&mut self.v.lib_source, &["Todo", "Spotify", "YouTube"]).width(source_w))
        });
        let sort = (self.extra.lib_sort as usize).min(SORTS.len() - 1);
        if pill(ui, "shelf-sort", sub(a, source_w + 10., 2., 148., 36.), SORTS[sort], Some(Icon::ChevronsUpDown), false) {
            self.extra.lib_sort = ((sort + 1) % SORTS.len()) as u8;
            self.save();
        }
        let shape = if self.extra.lib_list { Icon::Grid } else { Icon::Queue };
        let hint = if self.extra.lib_list { "Ver como portadas" } else { "Ver como lista" };
        if icon(ui, "shelf-shape", sub(a, source_w + 164., 2., 36., 36.), shape, hint, false) {
            self.extra.lib_list ^= true;
            self.save();
        }
        let field = if wide { sub(a, source_w + 210., 2., w - source_w - 210., 36.) } else { sub(a, 0., 48., w, 36.) };
        let focused = ui.in_rect("shelf-search", field, |ui| ui.search_field(&mut self.v.lib_search, "Buscar en tu biblioteca").focused);
        self.v.editing |= focused;
        ui.space(6.);
    }

    /// Which of the saved things pass the filters, in the chosen order.
    fn shelf_items(&self, l: &LibraryV3) -> Vec<usize> {
        let q = youtube::normalized(self.v.lib_search.trim());
        let mut items: Vec<usize> = (0..l.items.len())
            .filter(|&i| {
                let item = &l.items[i];
                let kind = sort_of(item.kind).2;
                let source = match self.v.lib_source {
                    1 => !youtube::is_youtube(&item.uri),
                    2 => youtube::is_youtube(&item.uri),
                    _ => true,
                };
                (self.v.filter == 0 || self.v.filter == kind)
                    && source
                    && (q.is_empty() || youtube::normalized(&format!("{} {}", item.name, item.subtitle)).contains(&q))
            })
            .collect();
        match self.extra.lib_sort {
            1 => items.sort_by_cached_key(|&i| (!l.items[i].pinned, youtube::normalized(&l.items[i].name))),
            2 => items.sort_by_key(|&i| (!l.items[i].pinned, sort_of(l.items[i].kind).2)),
            _ => {}
        }
        items
    }

    fn shelf_wall(&mut self, ui: &mut Ui, l: &LibraryV3, items: &[usize]) {
        let w = ui.available_width();
        let list = self.extra.lib_list;
        let cols = if list { 1 } else { (((w + GAP) / (170. + GAP)) as usize).max(2) };
        let tile = (w - GAP * (cols - 1) as f32) / cols as f32;
        let tall = if list { 69. } else { tile + 52. };
        let (step_x, step_y) = (tile + GAP, tall + if list { 4. } else { GAP });
        let rows = items.len().div_ceil(cols);
        ui.spacing = 0.;
        let area = ui.allocate(vec2(w, rows as f32 * step_y + 8.));
        for (n, &i) in items.iter().enumerate() {
            let item = &l.items[i];
            let id = ui.make_id(("shelf", list, &item.uri));
            // Cards glide to their new place when the filters or the order change.
            let x = ui.ctx.animate(id.with("x"), (n % cols) as f32 * step_x, Tuning::new(0.36, 0.9));
            let y = ui.ctx.animate(id.with("y"), (n / cols) as f32 * step_y, Tuning::new(0.36, 0.9));
            let b = rect(area.left() + x, area.top() + y, tile, tall);
            if !b.intersects(&ui.clip) {
                continue;
            }
            let (label, ic, _) = sort_of(item.kind);
            let round = item.kind == LibraryKind::Artist;
            let uri = address(item).to_owned();
            let folder = item.kind == LibraryKind::Folder;
            let on = if lists::is_mixed(&item.uri) { On::Both } else if youtube::is_youtube(&item.uri) { On::YouTube } else { On::Spotify };
            let (r, h) = hit(ui, ("lib", &item.uri), b, &item.name);
            self.v.right_targets.push((b, Menu::library_item(item)));
            let playing = !folder && self.playing(&uri);
            let mut pressed = false;
            if list {
                ui.painter().fill(b, 14., Color::white(0.035 + h * 0.075));
                self.cover(ui, sub(b, 9., 8., 53., 53.), &item.art, round, ic);
                logo_sized(ui, vec2(b.left() + 59., b.bottom() - 11.), on, 15.);
                text(ui, sub(b, 78., 8., tile - 232., 27.), &item.name, 16., Weight::Semibold, WHITE);
                text(ui, sub(b, 78., 35., tile - 232., 24.), &under(item, label), 14., Weight::Regular, MUTED);
                if item.pinned {
                    ui.painter().icon(vec2(b.right() - 134., b.center().y), 18., Icon::Pin, accent_color())
                }
                if !folder && play(ui, ("libplay", &item.uri), sub(b, tile - 100., 16., 37., 37.), playing, false) {
                    pressed = true;
                }
                if icon(ui, ("libmore", &item.uri), sub(b, tile - 53., 14., 41., 41.), Icon::Ellipsis, tr("Options"), false) {
                    self.popup(ui.ctx, Menu::library_item(item));
                    pressed = false;
                }
            } else {
                let lit = b.translate(vec2(0., -3. * h));
                surface(ui, lit, 18., h);
                let art = sub(lit, 9., 9., tile - 18., tile - 18.);
                self.cover(ui, art, &item.art, round, ic);
                text(ui, sub(lit, 12., tile - 2., tile - 24., 22.), &item.name, 14.5, Weight::Semibold, if playing { accent_color() } else { WHITE });
                text(ui, sub(lit, 12., tile + 21., tile - 52., 20.), &under(item, label), 12., Weight::Regular, MUTED);
                logo_sized(ui, vec2(lit.right() - 22., lit.top() + tile + 31.), on, 16.);
                if item.pinned {
                    ui.painter().fill(sub(art, 6., 6., 24., 24.), Corner::Capsule, Color::hex(0x101018).fade(0.7));
                    ui.painter().icon(vec2(art.left() + 18., art.top() + 18.), 13., Icon::Pin, accent_color());
                }
                // The play button rises over the cover when the pointer is on the card.
                if !folder && (h > 0.05 || playing) {
                    let old = ui.opacity;
                    ui.opacity *= if playing { 1. } else { h };
                    let at = sub(art, art.width() - 50., art.height() - 50. + 8. * (1. - h), 42., 42.);
                    pressed = play(ui, ("libplay", &item.uri), at, playing, false);
                    ui.opacity = old;
                }
            }
            if pressed {
                self.play_route(ui.ctx, Route::item(&uri))
            } else if r.secondary_clicked {
                self.popup(ui.ctx, Menu::library_item(item))
            } else if r.clicked() {
                if folder {
                    self.go(Route::Library(uri))
                } else {
                    self.open(ui.ctx, &uri)
                }
            }
        }
    }
}
