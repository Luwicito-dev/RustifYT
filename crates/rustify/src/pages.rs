use super::*;
use changes::Change;
use menus::Menu;
use rust_glass::widgets::scroll::{restore_scroll_offset, scroll_offset, scroll_position, scroll_to};
const SEARCH_FILTERS: &[&str] = &[
    "All",
    "Tracks",
    "Albums",
    "Playlists",
    "Profiles",
    "Artists",
    "Podcasts & Shows",
    "Audiobooks",
    "Authors",
];
impl Desk {
    fn search_filters(&mut self, ui: &mut Ui) {
        if self.v.phone {
            let all: Vec<&str> = SEARCH_FILTERS.iter().map(|s| tr(s)).collect();
            phone::strip(ui, "search-filters", &all, &mut self.v.search_filter);
            return;
        }
        let full = ui.available_width();
        let gap = 8.;
        let mut lines: Vec<Vec<(usize, f32)>> = Vec::new();
        let mut line = Vec::new();
        let mut used = 0.;
        for (i, label) in SEARCH_FILTERS.iter().enumerate() {
            let w = ui.ctx.measure(tr(label), 13.5, Weight::Semibold).x + 26.;
            if !line.is_empty() && used + w > full {
                lines.push(std::mem::take(&mut line));
                used = 0.;
            }
            used += w + gap;
            line.push((i, w));
        }
        if !line.is_empty() {
            lines.push(line);
        }
        for line in lines {
            let r = row(ui, 34.);
            let mut x = r.left();
            for (i, w) in line {
                let b = rect(x, r.top() + 1., w, 32.);
                if pill(
                    ui,
                    ("search-filter", i),
                    b,
                    tr(SEARCH_FILTERS[i]),
                    None,
                    self.v.search_filter == i,
                ) {
                    self.v.search_filter = i;
                }
                x += w + gap;
            }
        }
    }
    /// The page of `route` in its scroll area. Search keeps its filters above
    /// the area, and every filter scrolls on its own. Returns how far the
    /// page is scrolled.
    pub fn page_view(&mut self, ui: &mut Ui, route: &Route, p: Option<&Page>, area: Rect) -> f32 {
        let search = matches!(route, Route::Search(q) if !q.is_empty());
        let filter = if search { self.v.search_filter } else { 0 };
        let key = (route.clone(), filter);
        let mut position = 0.;
        ui.in_rect(&key, area, |ui| {
            let mut top = 26.;
            if search {
                ui.spacing = 8.;
                ui.space(top - ui.spacing);
                self.search_filters(ui);
                top = 6.;
                if let Some(place) = self.v.search_scroll.get_mut(&key).filter(|_| p.is_some()) {
                    if place.resized(area.width()) || scroll_offset(ui, "page").y == 0. {
                        restore_scroll_offset(ui, "page", vec2(0., place.y));
                    }
                }
                self.v.search_list = None;
            }
            // Each page is found as far down as it was left.
            if !search && !self.v.rendering_old {
                let ready = p.is_some() || matches!(route, Route::Settings | Route::Moments | Route::Downloads);
                if !ready {
                    self.v.shown_page = None;
                } else if self.v.shown_page.as_ref() != Some(route) {
                    self.v.shown_page = Some(route.clone());
                    if let Some(&y) = self.v.scrolls.get(route).filter(|y| **y > 1.) {
                        restore_scroll_offset(ui, "page", vec2(0., y));
                    }
                }
            }
            if std::mem::take(&mut self.v.go_top) {
                scroll_to(ui, "page", vec2(0., 0.));
            }
            sift::follow(ui, "page");
            let view_top = ui.next_pos().y;
            ScrollArea::new()
                .id("page")
                .height(ui.available_height())
                .fade(14., 36.)
                .insets(top, self.v.frame.low)
                .grip(self.v.phone)
                .show(ui, |ui| {
                    ui.spacing = 10.;
                    self.page(ui, route, p)
                });
            position = scroll_position(ui, "page").y;
            if !search && !self.v.rendering_old && self.v.shown_page.as_ref() == Some(route) {
                let y = scroll_offset(ui, "page").y;
                match self.v.scrolls.get_mut(route) {
                    Some(kept) => *kept = y,
                    None if y > 1. => _ = self.v.scrolls.insert(route.clone(), y),
                    None => (),
                }
            }
            if search && p.is_some() && !self.v.rendering_old {
                let y = scroll_offset(ui, "page").y;
                if y > 0.5 {
                    let list = self
                        .v
                        .search_list
                        .map(|(k, top)| (k, top - view_top + position));
                    let place = self.v.search_scroll.entry(key.clone()).or_default();
                    place.scrolled(y);
                    if place.laid_out(list, area.width()) {
                        // Something above the list changed its height.
                        restore_scroll_offset(ui, "page", vec2(0., place.y));
                        ui.ctx.request_repaint();
                    }
                } else {
                    self.v.search_scroll.remove(&key);
                }
            }
        });
        position
    }
    pub fn page(&mut self, ui: &mut Ui, route: &Route, p: Option<&Page>) {
        if *route == Route::Moments {
            self.moments_page(ui);
            return;
        }
        if *route == Route::Downloads {
            self.downloads_page(ui);
            return;
        }
        if *route == Route::Settings {
            self.settings(ui);
            return;
        }
        if let Route::Recents(_) = route {
            self.recents_page(ui, route, p);
            return;
        }
        if let Route::Search(q) = route {
            if !q.is_empty() && self.v.search_filter <= 1 && !self.v.rendering_old {
                let data=match p {Some(Page::Search(s,_))=>Some(s),_=>None};
                self.mixed_results(ui,q,data);
                if p.is_none() && !self.errors.contains_key(route){return;}
            }
        }
        let Some(p) = p else {
            if let Some(err) = self.errors.get(route) {
                empty(ui, Icon::Wifi, tr("Couldn’t open this page"), err);
                let again = tr("Try again");
                let wide = ui.ctx.measure(again, 14., Weight::Semibold).x + 51.;
                let a = row(ui, 36.);
                let at = Rect::from_center_size(a.center(), vec2(wide, 36.));
                if pill(ui, "page-again", at, again, Some(Icon::Repeat), true) {
                    self.reload(route.clone())
                }
            } else {
                if let Some(prev) = self.v.home_prev.clone().filter(|_| matches!(route, Route::Home(_))) {
                    self.home_header(ui, &prev);
                }
                home::outline(ui, route, self.v.home_prev.is_some());
            }
            return;
        };
        match p {
            Page::Home(h) => self.home(ui, h),
            Page::Browse(cards) => {
                title(ui, tr("Search"));
                self.browse(ui, cards);
            }
            Page::Search(s, _spoken) => {
                let filter = self.v.search_filter.min(SEARCH_FILTERS.len() - 1);
                let mut any = false;
                match filter {
                    0 => {
                        if let Some(TopResult::Card(c))=&s.top {
                            any=true;
                            heading(ui,"Spotify");
                            let a=row(ui,94.);
                            self.quick(ui,a,c);
                        }
                        let artists = self.merged_cards(SearchGroup::Artists, &s.artists);
                        let albums = self.merged_cards(SearchGroup::Albums, &s.albums);
                        let playlists = self.merged_cards(SearchGroup::Playlists, &s.playlists);
                        for (n, (label, cards)) in [
                            (tr("Podcasts & shows"), &s.podcasts),
                            (tr("Episodes"), &s.episodes),
                            (tr("Audiobooks"), &s.audiobooks),
                            (tr("Artists"), artists.as_ref()),
                            (tr("Albums"), albums.as_ref()),
                            (tr("Playlists"), playlists.as_ref()),
                            (tr("Profiles"), &s.profiles),
                            (tr("Authors"), &s.authors),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if !cards.is_empty() {
                                any = true;
                                self.shelf(ui, label, cards, n + 1)
                            }
                        }
                    }
                    1 => {
                        any=true;
                        self.search_more(ui, route, s, SearchGroup::Tracks)
                    }
                    6 => {
                        any = !s.podcasts.is_empty() || !s.episodes.is_empty();
                        if s.episodes.is_empty() {
                            self.grid(ui, tr("Podcasts & shows"), &s.podcasts);
                            self.search_more(ui, route, s, SearchGroup::Podcasts)
                        } else {
                            // Only one list can be endless, so shows stay on a shelf.
                            self.shelf(ui, tr("Podcasts & shows"), &s.podcasts, 5);
                            let id = ui.make_id(("shelf", 5usize));
                            let at = self.v.shelves.get(&id).copied().unwrap_or(0);
                            if at > 0 && at + 20 >= s.podcasts.len() {
                                self.load_more(route, s, SearchGroup::Podcasts)
                            }
                            self.grid(ui, tr("Episodes"), &s.episodes);
                            self.search_more(ui, route, s, SearchGroup::Episodes)
                        }
                    }
                    _ => {
                        let (label, cards, group) = match filter {
                            2 => (tr("Albums"), &s.albums, SearchGroup::Albums),
                            3 => (tr("Playlists"), &s.playlists, SearchGroup::Playlists),
                            4 => (tr("Profiles"), &s.profiles, SearchGroup::Profiles),
                            5 => (tr("Artists"), &s.artists, SearchGroup::Artists),
                            7 => (tr("Audiobooks"), &s.audiobooks, SearchGroup::Audiobooks),
                            _ => (tr("Authors"), &s.authors, SearchGroup::Authors),
                        };
                        let cards = self.merged_cards(group, cards);
                        any = !cards.is_empty();
                        self.grid(ui, label, &cards);
                        self.search_more(ui, route, s, group)
                    }
                }
                if !any && filter != 0 {
                    if filter == 2
                        || filter == 3
                        || filter == 4
                        || filter == 5
                        || filter == 6
                        || filter == 7
                        || filter == 8
                    {
                        let label = tr(SEARCH_FILTERS[filter]);
                        empty(
                            ui,
                            Icon::Search,
                            &tf("No results in {label}", &[("label", label)]),
                            tr("Try another filter or query."),
                        )
                    }
                }
            }
            Page::Library(l) if *route == Route::Mixes => self.mixes_page(ui, l),
            Page::Library(l) => self.library_page(ui,l),
            Page::List(l) => {
                let liked = l.uri == LIKED || route.uri() == LIKED;
                let mut meta = format!("{}   ·   {}", songs(l.total_tracks), format_duration_long(l.total_ms));
                if !l.owner.is_empty() {
                    meta = format!("{}   ·   {meta}", if l.owner == "You" { "Tuya" } else { &l.owner });
                }
                let own = !liked && l.owner == "You" && !l.uri.ends_with(YOUR_EPISODES_PLAYLIST_ID);
                // In a phone the cover is pressed for it: a line that is always there takes the place of a song.
                let ask = own && l.description.is_empty() && !self.v.phone;
                let about = if ask { tr("Añadir una descripción").to_owned() } else { strip_html(&l.description).trim().to_owned() };
                let lines = if about.is_empty() { 0 } else if ui.available_width() > 720. { 2 } else { 1 };
                let cover = self.hero_with(
                    ui,
                    lines as f32 * 20.,
                    if liked {
                        tr("Collection")
                    } else if lists::is_mixed(&l.uri) {
                        "Playlist mixta"
                    } else {
                        tr("Playlist")
                    },
                    &l.title,
                    &meta,
                    &l.art,
                    false,
                    false,
                    liked,
                );
                if own && cover.is_some_and(|c| self.edit_over(ui, c)) {
                    self.edit_list(ui.ctx, l.uri.clone());
                }
                if let Some(c) = cover.filter(|_| lines > 0) {
                    if self.about(ui, c, lines, &about) {
                        if own {
                            self.edit_list(ui.ctx, l.uri.clone());
                        } else {
                            let id = ui.make_id("details");
                            if !self.v.descriptions.remove(&id) {
                                self.v.descriptions.insert(id);
                            }
                        }
                    }
                }
                if !own && self.v.descriptions.contains(&ui.make_id("details")) {
                    para(ui, &about);
                }
                if lists::is_mixed(&l.uri) {
                    if l.tracks.is_empty() {
                        para(ui, "Busca una canción de cualquiera de los dos servicios y, en su menú, elige Añadir a la playlist. También puedes traer una playlist entera desde Playlists mixtas.");
                        if action(ui, "Buscar canciones", Icon::Search, true) {
                            self.v.focus_search = true;
                            self.go(Route::Search(String::new()));
                        }
                    }
                }
                let mut sort = self.playlist_sort_for(&l.uri, liked);
                let mut order = self.order_of(l, sort);
                let mut free = self.controls(
                    ui,
                    &l.title,
                    &l.uri,
                    &l.tracks,
                    Some(&order),
                    if liked {
                        None
                    } else {
                        Some(LibraryKind::Playlist)
                    },
                    &l.art,
                    l.owner == "You",
                );
                if !lists::is_mixed(&l.uri) && !l.tracks.is_empty() {
                    let at = rect(free.left(), free.top(), 38., 38.);
                    if icon(ui, "to-mixed", at, Icon::Both, "Añadir a una playlist mixta", false) {
                        let from = if liked { LIKED } else { &l.uri };
                        self.popup(ui.ctx, Menu::Mixed(from.into(), l.title.clone()));
                    }
                }
                if !lists::is_mixed(&l.uri) && !l.tracks.is_empty() {
                    free = rect(free.left() + 44., free.top(), free.width() - 44., free.height());
                }
                if free.width() < 290. {
                    free = row(ui, 38.);
                }
                let room = if l.tracks.is_empty() { Some(free) } else { self.find_control(ui, free, &l.uri) };
                let picked = room.map_or(sort, |room| self.playlist_sort_control(ui, room, &l.uri, liked));
                if picked != sort {
                    sort = picked;
                    order = self.order_of(l, sort);
                }
                let _ = sort;
                let order = self.find_songs(l, &l.uri, &order);
                if order.is_empty() && !l.tracks.is_empty() {
                    self.find_nothing(ui);
                    return;
                }
                self.tracks(
                    ui,
                    &l.title,
                    &l.uri,
                    &l.tracks,
                    own.then_some(l),
                    Some(&order),
                    None,
                );
                if self.v.find.whole.take().is_some() {
                    return;
                }
                let title = match (liked, self.v.phone) {
                    (true, false) => "Por lo que te gusta, de otras personas",
                    (true, true) => "Por lo que te gusta",
                    (false, false) => "Playlists parecidas de otras personas",
                    (false, true) => "Playlists parecidas",
                };
                self.others_shelf(ui, &l.uri, title, if liked { "" } else { &l.title }, &l.tracks)
            }
            Page::Album(a) => {
                self.hero(
                    ui,
                    tr("Album"),
                    &a.title,
                    &format!(
                        "{}   ·   {}   ·   {}   ·   {}",
                        a.artist_names,
                        a.year,
                        songs(a.tracks.len()),
                        format_duration_long(a.total_ms)
                    ),
                    &a.art,
                    false,
                    false,
                    false,
                );
                let _ = self.controls(
                    ui,
                    &a.title,
                    &a.uri,
                    &a.tracks,
                    None,
                    Some(LibraryKind::Album),
                    &a.art,
                    false,
                );
                if !a.artists.is_empty() {
                    let ar = row(ui, 24.);
                    let mut targets = Vec::new();
                    let hit = artist_links(
                        ui,
                        ui.make_id(("album-artists", &a.uri)),
                        ar,
                        &a.artists,
                        &a.artist_names,
                        14.,
                        Weight::Medium,
                        MUTED,
                        &mut targets,
                    );
                    for (rect, artist) in targets {
                        self.v.right_targets.push((rect, Menu::artist(artist)));
                    }
                    if let Some(hit) = hit {
                        if hit.secondary {
                            self.popup(ui.ctx, Menu::artist(hit.artist));
                        } else {
                            self.open(ui.ctx, &hit.artist.uri);
                        }
                    }
                }
                self.tracks(ui, &a.title, &a.uri, &a.tracks, None, None, None);
                para(ui, &a.copyright);
                self.others_shelf(ui, &a.uri, "Playlists donde suena, de otras personas", "", &a.tracks)
            }
            Page::Artist(a) => {
                self.hero(
                    ui,
                    tr("Artist"),
                    &a.name,
                    &format!(
                        "{}   ·   {} {}",
                        tf("{count} monthly listeners", &[("count", &format_count(a.monthly_listeners))]),
                        format_count(a.followers),
                        tr("Followers").to_lowercase()
                    ),
                    &a.art,
                    true,
                    a.verified,
                    false,
                );
                let _ = self.controls(
                    ui,
                    &a.name,
                    &a.uri,
                    &a.top_tracks,
                    None,
                    Some(LibraryKind::Artist),
                    &a.art,
                    false,
                );
                heading(ui, tr("Popular"));
                self.tracks(ui, &a.name, &a.uri, &a.top_tracks, None, None, None);
                self.shelf(ui, tr("Albums"), &a.albums, 0);
                self.shelf(ui, tr("Singles & EPs"), &a.singles, 1);
                self.others_shelf(ui, &a.uri, "Playlists de otras personas", &a.name, &[]);
                if !a.bio.is_empty() {
                    heading(ui, tr("About"));
                    para(ui, &strip_html(&a.bio))
                }
            }
            Page::Track(t) => {
                self.hero(
                    ui,
                    tr("Song"),
                    &t.title,
                    &t.artist_names,
                    &t.art,
                    false,
                    false,
                    false,
                );
                let _ = self.controls(
                    ui,
                    &t.title,
                    &t.uri,
                    std::slice::from_ref(t),
                    None,
                    None,
                    &t.art,
                    false,
                );
                self.tracks(ui, &t.title, &t.uri, std::slice::from_ref(t), None, None, None)
            }
            Page::Show(s, tracks) => {
                let a = &s.show;
                let book = a.is_audiobook;
                self.hero(
                    ui,
                    if book { tr("Audiobook") } else { tr("Podcast") },
                    &a.name,
                    &a.publisher,
                    &a.art,
                    false,
                    false,
                    false,
                );
                self.description(ui, &a.description);
                self.media_mode(ui);
                if self.v.video == 0 {
                    let _ = self.controls(
                        ui,
                        &a.name,
                        &a.uri,
                        tracks,
                        None,
                        Some(if book {
                            LibraryKind::Audiobook
                        } else {
                            LibraryKind::Show
                        }),
                        &a.art,
                        false,
                    );
                }
                heading(
                    ui,
                    &format!(
                        "{}  ·  {}",
                        if book { tr("Chapters") } else { tr("Episodes") },
                        s.total_episodes
                    ),
                );
                if a.is_podcast {
                    let choices = EpisodeSort::ALL;
                    let labels = choices.map(EpisodeSort::label);
                    let current = self.episode_sort_for(&a.uri);
                    let mut selected = choices.iter().position(|&sort| sort == current).unwrap_or_default();
                    if ComboBox::new(&mut selected, &labels).width(216.).show(ui) {
                        self.set_episode_sort(&a.uri, choices[selected]);
                    }
                    ui.space(8.);
                }
                for (i, e) in s.episodes.iter().enumerate() {
                    let b = row(ui, 82.);
                    if !ui.clip.intersects(&b) {
                        continue;
                    }
                    if let Some(track) = tracks.get(i) {
                        self.v
                            .right_targets
                            .push((b, Menu::track(track.clone(), None)));
                    }
                    let (r, h) = hit(ui, &e.uri, b, &e.name);
                    surface(ui, b, 18., h);
                    self.cover(ui, sub(b, 9., 9., 64., 64.), &e.art, false, Icon::Mic);
                    text(
                        ui,
                        sub(b, 90., 10., b.width() - 162., 29.),
                        &e.name,
                        16.,
                        Weight::Semibold,
                        WHITE,
                    );
                    text(
                        ui,
                        sub(b, 90., 42., b.width() - 162., 24.),
                        &format!(
                            "{}   ·   {}   {}",
                            e.release_date.split('T').next().unwrap_or(""),
                            format_duration_long(e.duration_ms),
                            if e.is_video { tr("Audio + video") } else { "" }
                        ),
                        13.,
                        Weight::Regular,
                        MUTED,
                    );
                    if self.v.video == 0
                        && play(
                            ui,
                            ("play", i),
                            sub(b, b.width() - 57., 21., 40., 40.),
                            self.playing(&e.uri),
                            false,
                        )
                    {
                        self.play_index(&a.name, &a.uri, tracks, i)
                    }
                    if r.clicked() {
                        self.open(ui.ctx, &e.uri)
                    }
                    if r.secondary_clicked {
                        self.popup(ui.ctx, Menu::track(tracks[i].clone(), None))
                    }
                }
                self.paging(ui, s.next_offset, 40);
            }
            Page::Episode(e) => {
                self.hero(
                    ui,
                    tr("Episode / Chapter"),
                    &e.name,
                    &format!(
                        "{}   ·   {}",
                        e.show_name,
                        format_duration_long(e.duration_ms)
                    ),
                    &e.art,
                    false,
                    false,
                    false,
                );
                if ui.link(&e.show_name).clicked() {
                    self.open(ui.ctx, &e.show_uri)
                }
                self.media_mode(ui);
                if self.v.video == 0 {
                    let t = e.as_track();
                    ui.horizontal(|ui| {
                        if action(
                            ui,
                            if self.playing(&e.uri) {
                                tr("Pause")
                            } else {
                                tr("Play audio")
                            },
                            if self.playing(&e.uri) {
                                Icon::Pause
                            } else {
                                Icon::Play
                            },
                            true,
                        ) {
                            if self.current(&e.uri) {
                                self.toggle()
                            } else {
                                self.single(&t)
                            }
                        }
                        if action(ui, tr("Add to queue"), Icon::Queue, false) {
                            self.queue_track_active(&t, false);
                            ui.ctx.toast(Some(Icon::Check), tr("Added to queue"))
                        }
                    });
                    if self.current(&e.uri) {
                        let b = row(ui, 36.);
                        self.progress(ui, b)
                    }
                    if !e.playable {
                        para(
                            ui,
                            tr("Access to this title may require a separate purchase or subscription."),
                        )
                    }
                }
                para(ui, &strip_html(&e.description))
            }
            Page::Files(ts) => self.files(ui, ts),
            Page::User(p) => self.user_page(ui, p),
            _ => (),
        }
    }
    /// The genres and moods to explore.
    fn browse(&mut self, ui: &mut Ui, cards: &[rustify_core::catalog::BrowseCard]) {
        heading(ui, tr("Browse all"));
        // Without an account there are none: these are looked for by their name in both services.
        let usual: Vec<_>;
        let cards = if cards.is_empty() {
            const NAMES: [&str; 16] = ["Pop", "Reggaeton", "Rock", "Hip-Hop", "K-Pop", "J-Pop", "R&B", "Indie", "Lo-fi", "Salsa", "Dance", "Metal", "Jazz", "Soul", "Disco", "Blues"];
            usual = NAMES.iter().enumerate().map(|(i, n)| {
                let [r, g, b, _] = Color::from_hsv(i as f32 * 0.618 % 1., 0.55, 0.72).to_array();
                let hex = [r, g, b].iter().fold(0u32, |a, c| a << 8 | (c * 255.) as u32);
                rustify_core::catalog::BrowseCard { uri: format!("genre:{n}"), title: (*n).into(), color: hex, art: Default::default() }
            }).collect();
            &usual[..]
        } else {
            cards
        };
        let cols = (ui.available_width() / 190.).floor().clamp(2., 8.) as usize;
        // One more or one less, if with it the last row is whole.
        let cols = [cols, cols + 1, cols - 1].into_iter().find(|c| *c > 1 && cards.len() % c == 0 && ui.available_width() / *c as f32 > 150.).unwrap_or(cols);
        for chunk in cards.chunks(cols) {
            let a = row(ui, 84.);
            if !a.intersects(&ui.clip) {
                continue;
            }
            let w = (a.width() + 12.) / cols as f32 - 12.;
            for (i, c) in chunk.iter().enumerate() {
                let b = sub(a, i as f32 * (w + 12.), 0., w, 84.);
                let (r, _) = hit(ui, (&c.uri, &c.title), b, &c.title);
                let h = card_hover(ui, &r);
                let b = b.translate(vec2(0., press(ui, &r) - 2. * h));
                let col = Color::hex(c.color);
                let mask = ui.painter().add_mask(b, 18., false, Default::default());
                ui.painter().gradient(b, 18., col.lerp(WHITE, 0.1 * h).fade(0.92), col.lerp(INK, 0.55).fade(0.86), vec2(0.6, 1.));
                let old = ui.mask;
                ui.mask = mask;
                self.cover(ui, sub(b, w - 58. - 4. * h, 26. - 4. * h, 70., 70.), &c.art, false, Icon::Music);
                ui.mask = old;
                ui.painter().stroke(b, 18., 1., Color::white(0.08 + 0.1 * h));
                let room = w - 78.;
                // A long word goes smaller, never broken in two.
                let word = c.title.split_whitespace().map(|s| ui.ctx.measure(s, 15.5, Weight::Bold).x).fold(1., f32::max);
                let style = TextStyle::new((15.5 * ((room - 1.) / word).min(1.)).max(11.)).weight(Weight::Bold).wrap(room);
                let layout = ui.layout_text(&c.title, &style);
                ui.painter().text(b.min + vec2(14., 11.), &layout, WHITE);
                if r.clicked() {
                    self.go(Route::Search(c.title.clone()))
                }
            }
        }
    }
    fn user_page(&mut self, ui: &mut Ui, p: &UserProfileView) {
        let w = ui.available_width();
        let z = (w * 0.17).clamp(118., 178.);
        let hero = row(ui, z + 16.);
        if hero.intersects(&ui.clip) {
            let pic = rect(hero.left() + 3., hero.top() + 4., z, z);
            if !self.v.rendering_old {
                self.v.hero_current = Some((self.route.clone(), pic));
                if let Some(b) = self.v.morph_back.as_mut() {
                    if b.dest == self.route && b.hero.is_none() {
                        b.hero = Some(pic);
                    }
                }
            }
            if !self.morph_hides_hero(ui.ctx.time) {
                let draw = self.reveal_hero_rect(ui, pic);
                self.cover(ui, draw, &p.image, true, Icon::User);
            }
            let x = pic.right() + 26.;
            let iw = (hero.right() - x).max(120.);
            text(
                ui,
                rect(x, pic.top(), iw, 22.),
                tr("PROFILE"),
                12.,
                Weight::Bold,
                accent_color(),
            );
            let name = if p.display_name.is_empty() {
                p.username.as_str()
            } else {
                p.display_name.as_str()
            };
            text(
                ui,
                rect(x, pic.top() + 23., iw, 54.),
                name,
                38.,
                Weight::Bold,
                WHITE,
            );
            text(
                ui,
                rect(x, pic.top() + 80., iw, 24.),
                &format!(
                    "{} {lists}   ·   {} {}   ·   {}: {}",
                    format_count(
                        p.total_public_playlists
                            .max(p.public_playlists.len() as u64)
                    ),
                    format_count(p.followers),
                    tr("Followers").to_lowercase(),
                    tr("Following"),
                    format_count(p.following),
                    lists = tr("Public playlists").to_lowercase(),
                ),
                14.5,
                Weight::Medium,
                MUTED,
            );
            let mut extra = String::new();
            if !p.pronouns.is_empty() {
                extra.push_str(&p.pronouns);
            }
            if !p.location.is_empty() {
                if !extra.is_empty() {
                    extra.push_str("   ·   ");
                }
                extra.push_str(&p.location);
            }
            if !extra.is_empty() {
                text(
                    ui,
                    rect(x, pic.top() + 108., iw, 22.),
                    &extra,
                    13.5,
                    Weight::Regular,
                    MUTED,
                );
            }
            if !p.is_current_user {
                let on = p.is_following;
                let follow_label = if on { tr("Following") } else { tr("Follow") };
                let follow_w =
                    (ui.ctx.measure(follow_label, 14., Weight::Semibold).x + 34.).max(126.);
                if pill(
                    ui,
                    ("user-follow", &p.uri),
                    rect(x, pic.top() + 136., follow_w, 38.),
                    follow_label,
                    None,
                    on,
                ) {
                    let uri = if !p.uri.is_empty() {
                        p.uri.clone()
                    } else if let Route::User(u) = &self.route {
                        u.clone()
                    } else {
                        String::new()
                    };
                    if !uri.is_empty() {
                        self.change(ui.ctx, Change::Follow(uri, !on));
                    }
                }
            }
        }
        let bio = strip_html(&p.bio);
        if !bio.is_empty() {
            ui.styled_text(&bio, TextStyle::new(14.).wrap(w.min(860.)), MUTED);
            ui.space(4.);
        }
        if p.public_playlists.is_empty() {
            heading(ui, tr("Public playlists"));
            para(ui, tr("No public playlists to show."));
        } else {
            self.shelf(
                ui,
                &format!(
                    "{}  ·  {}",
                    tr("Public playlists"),
                    p.total_public_playlists
                        .max(p.public_playlists.len() as u64)
                ),
                &p.public_playlists,
                0,
            );
        }
        if !p.followers_list.is_empty() {
            self.shelf(ui, tr("Followers"), &p.followers_list, 1);
        }
        if !p.following_list.is_empty() {
            self.shelf(ui, tr("Following"), &p.following_list, 2);
        }
        if !p.recent_artists.is_empty() {
            self.shelf(ui, tr("Recently played"), &p.recent_artists, 3);
        }
    }
    pub fn paging(&mut self, ui: &mut Ui, next: Option<u64>, size: u64) {
        let (u, n) = match &self.route {
            Route::Item(u, n) => (u.clone(), *n),
            Route::Recents(n) => (String::new(), *n),
            _ => return,
        };
        let route = |i| {
            if u.is_empty() {
                Route::Recents(i)
            } else {
                Route::Item(u.clone(), i)
            }
        };
        ui.horizontal(|ui| {
            if n > 0 && action(ui, tr("Previous"), Icon::ChevronLeft, false) {
                self.go(route(n.saturating_sub(size)))
            }
            if let Some(k) = next.filter(|k| *k > n) {
                if action(ui, tr("Next page"), Icon::ChevronRight, true) {
                    self.go(route(k))
                }
            }
        });
    }
    fn media_mode(&mut self, ui: &mut Ui) {
        ui.add(Segmented::new(&mut self.v.video, &[tr("Audio"), tr("Video")]).width(216.));
        if self.v.video == 1 {
            empty(
                ui,
                Icon::Camera,
                tr("Video stream unavailable"),
                tr("Widevine video isn’t supported. Choose Audio to listen."),
            )
        }
    }
    fn description(&mut self, ui: &mut Ui, html: &str) {
        if html.is_empty() {
            return;
        }
        let id = ui.make_id("details");
        let desc = strip_html(html);
        let open = self.v.descriptions.contains(&id);
        let long = desc.chars().count() > 174;
        para(ui, &if open { desc } else { ellipsize(&desc, 174) });
        if long
            && ui
                .link(if open {
                    tr("Show less")
                } else {
                    tr("Read more")
                })
                .clicked()
        {
            if open {
                self.v.descriptions.remove(&id);
            } else {
                self.v.descriptions.insert(id);
            }
        }
    }
    /// What a list says of itself, under its name. True when it's pressed.
    fn about(&mut self, ui: &mut Ui, cover: Rect, lines: usize, words: &str) -> bool {
        let more = lines as f32 * 20.;
        let mut at = vec2(cover.left() + cover.width() + 27., cover.center().y + 2. + 62. - more * 0.5 + 1.);
        let mut wide = (ui.clip.right().min(cover.left() - 3. + ui.available_width()) - at.x - 12.).max(60.);
        if self.v.phone {
            wide = ui.available_width() - 8.;
            at = vec2(cover.center().x - wide * 0.5, cover.bottom() + 74.);
        }
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let style = TextStyle::new(14.).weight(Weight::Regular).wrap(wide.min(760.));
        let most = lines as f32 * 19.5 + 4.;
        let key = ui.make_id(("about", &words, wide as u32, lines));
        let shown = ui.ctx.try_get::<std::rc::Rc<String>>(key).unwrap_or_else(|| {
            let mut n = words.chars().count();
            let mut s = words.clone();
            while n > 8 && ui.layout_text(&s, &style).size.y > most {
                n = n * 9 / 10;
                s = ellipsize(&words, n);
            }
            let s = std::rc::Rc::new(s);
            ui.ctx.set(key, s.clone());
            s
        });
        let size = ui.layout_text(&shown, &style);
        if self.v.phone {
            at.x = cover.center().x - size.size.x * 0.5;
        }
        let b = rect(at.x, at.y, size.size.x.max(40.), size.size.y);
        let (r, h) = hit(ui, "about", b, &words);
        ui.painter().text(at, &size, MUTED.lerp(WHITE, 0.25 + 0.6 * h));
        r.clicked()
    }
    #[allow(clippy::too_many_arguments)]
    fn hero(&mut self, ui: &mut Ui, kind: &str, name: &str, meta: &str, art: &ImageSet, round: bool, verified: bool, liked: bool) -> Option<Rect> {
        self.hero_with(ui, 0., kind, name, meta, art, round, verified, liked)
    }
    /// The cover and the name of a page, with `more` free under them.
    #[allow(clippy::too_many_arguments)]
    fn hero_with(
        &mut self,
        ui: &mut Ui,
        more: f32,
        kind: &str,
        name: &str,
        meta: &str,
        art: &ImageSet,
        round: bool,
        verified: bool,
        liked: bool,
    ) -> Option<Rect> {
        let phone = self.v.phone;
        // A phone has the cover over the name, both as large as they can be.
        let z = if phone { (ui.available_width() * 0.56).min(230.) } else { (ui.available_width() * 0.22).clamp(136., 213.) };
        let a = row(ui, if phone { z + 84. + more } else { z + 16. });
        if !ui.clip.intersects(&a) {
            return None;
        }
        let cover = sub(a, if phone { (a.width() - z) * 0.5 } else { 3. }, 6., z, z);
        if !self.v.rendering_old {
            self.v.hero_current = Some((self.route.clone(), cover));
            if let Some(b) = self.v.morph_back.as_mut() {
                if b.dest == self.route && b.hero.is_none() {
                    b.hero = Some(cover);
                }
            }
        }
        if !self.morph_hides_hero(ui.ctx.time) {
            let draw = self.reveal_hero_rect(ui, cover);
            self.cover(
                ui,
                draw,
                art,
                round,
                if liked { Icon::Heart } else { Icon::Music },
            );
        }
        if phone {
            let name = &*look::cased(name);
            let long = ui.ctx.measure(name, 26., Weight::Bold).x + if verified { 34. } else { 0. };
            let fs = (26. * (a.width() / long.max(1.))).clamp(19., 28.);
            let b = sub(a, 0., z + 14., a.width(), 34.);
            center(ui, b, name, fs, Weight::Bold, WHITE);
            let half = ui.ctx.measure(name, fs, Weight::Bold).x * 0.5;
            if verified && half * 2. + fs * 1.3 <= b.width() {
                verified_badge(ui, vec2(b.center().x + half + fs * 0.6, b.center().y), fs * 0.8);
            }
            center(ui, sub(a, 0., z + 48., a.width(), 24.), if meta.is_empty() { kind } else { meta }, 14., Weight::Medium, MUTED);
            return Some(cover);
        }
        let b = sub(
            a,
            z + 30.,
            a.height() * 0.5 - 62. - more * 0.5,
            a.width() - z - 42.,
            124.,
        );
        text(
            ui,
            sub(b, 0., 0., b.width(), 22.),
            &kind.to_uppercase(),
            12.,
            Weight::Bold,
            accent_color(),
        );
        let name = &*look::cased(name);
        let fs = (b.width() / 13.)
            .clamp(26., 50.)
            .min((b.width() / ui.ctx.measure(name, 40., Weight::Bold).x * 40.).max(26.));
        text(
            ui,
            sub(b, 0., 23., b.width(), 68.),
            name,
            fs,
            Weight::Bold,
            WHITE,
        );
        if verified {
            let name_w = ui.ctx.measure(name, fs, Weight::Bold).x;
            if name_w + fs * 1.3 <= b.width() {
                verified_badge(
                    ui,
                    vec2(b.left() + name_w + fs * 0.55, b.top() + 23. + 34.),
                    fs * 0.86,
                );
            }
        }
        text(
            ui,
            sub(b, 0., 94., b.width(), 26.),
            meta,
            15.,
            Weight::Medium,
            MUTED,
        );
        Some(cover)
    }
    /// The pencil over the cover of an own list. True when it's clicked.
    fn edit_over(&mut self, ui: &mut Ui, b: Rect) -> bool {
        let (r, h) = hit(ui, "edit-cover", b, "Cambiar la foto, el nombre o la descripción");
        if h > 0.01 {
            let mut p = ui.painter();
            p.fill(b, 34., Color::black(0.46 * h));
            p.icon(b.center(), 34., Icon::Pencil, WHITE.fade(h));
        }
        r.clicked()
    }
    fn playlist_sort_control(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        uri: &str,
        liked: bool,
    ) -> PlaylistSortSetting {
        let current = self.playlist_sort_for(uri, liked);
        let choices: &[PlaylistSort] = if liked {
            &LIKED_SORTS
        } else {
            &PLAYLIST_SORTS
        };
        let labels: Vec<&str> = choices
            .iter()
            .map(|k| playlist_sort_label(*k, liked))
            .collect();
        let mut idx = choices
            .iter()
            .position(|k| *k == current.key)
            .unwrap_or(0);
        // At the right end, with room beside it for the direction.
        let combo_w = 208.;
        let (left, combo_w) = if self.v.phone { (0., a.width() - if current.key == PlaylistSort::Custom { 0. } else { 38. }) } else { (a.width() - combo_w - 38., combo_w) };
        let combo = sub(a, left, 2., combo_w, 34.);
        let picked = ui.in_rect(("playlist-sort", uri), combo, |ui| {
            ComboBox::new(&mut idx, &labels)
                .width(combo.width())
                .max_height(230.)
                .show(ui)
        });
        let mut next = current;
        if picked {
            if let Some(key) = choices.get(idx).copied() {
                next = PlaylistSortSetting::new(key);
            }
        }
        if next.key != PlaylistSort::Custom {
            let dir = sub(a, left + combo_w + 6., 3., 32., 32.);
            let label = if next.desc {
                tr("Descending")
            } else {
                tr("Ascending")
            };
            if icon(
                ui,
                ("playlist-sort-dir", uri),
                dir,
                if next.desc {
                    Icon::ArrowDown
                } else {
                    Icon::ArrowUp
                },
                label,
                false,
            ) {
                next.desc = !next.desc;
            }
        }
        if next != current {
            self.extra.playlist_sort.insert(uri.to_string(), next);
            self.save();
        }
        next
    }
    fn controls(
        &mut self,
        ui: &mut Ui,
        name: &str,
        u: &str,
        ts: &[Track],
        order: Option<&[usize]>,
        kind: Option<LibraryKind>,
        art: &ImageSet,
        own: bool,
    ) -> Rect {
        let mut used = 164.;
        let on = self.audio.is_context_active(u);
        let a = row(ui, 58.);
        if !ts.is_empty() {
            if play(
                ui,
                "context",
                sub(a, 0., 4., 50., 50.),
                on && self.audio.is_playing(),
                on && self.audio.audio_loading,
            ) {
                if on {
                    self.toggle()
                } else if let Some(order) = order {
                    let ordered: Vec<Track> = order
                        .iter()
                        .filter_map(|&i| ts.get(i)).cloned()
                        .collect();
                    self.start(name, u, &ordered, 0)
                } else {
                    self.start(name, u, ts, 0)
                }
            }
            if icon(
                ui,
                "random",
                sub(a, 62., 7., 44., 44.),
                if self.audio.magic { Icon::ShuffleMagic } else { Icon::Shuffle },
                if self.audio.magic { "Aleatorio mágico" } else { tr("Shuffle") },
                self.audio.shuffle,
            ) {
                if on {
                    self.toggle_shuffle_active()
                } else {
                    self.player.set_shuffle(true);
                    self.v.mix_next = true;
                    if let Some(order) = order {
                        let ordered: Vec<Track> = order
                            .iter()
                            .filter_map(|&i| ts.get(i)).cloned()
                            .collect();
                        self.start(name, u, &ordered, ui.ctx.frame as usize % ordered.len())
                    } else {
                        self.start(name, u, ts, ui.ctx.frame as usize % ts.len())
                    }
                }
            }
        }
        if !ts.is_empty() {
            self.star_toggle(ui, "from-star", sub(a, 110., 7., 44., 44.));
            if u == LIKED || matches!(kind, Some(LibraryKind::Playlist | LibraryKind::Album)) {
                self.download_button(ui, "download", sub(a, 158., 7., 44., 44.), u, ts);
                used = 212.;
            }
        } else {
            used = 0.;
        }
        if let Some(k) = kind {
            if !own {
                let saved = self.saved(u);
                let follow = matches!(k, LibraryKind::Artist | LibraryKind::Show);
                let label = match (follow, saved) {
                    (true, true) => tr("Following"),
                    (true, false) => tr("Follow"),
                    (false, true) => "En tu biblioteca",
                    (false, false) => "Guardar en tu biblioteca",
                };
                let mark = if saved { Icon::Check } else { Icon::Plus };
                if self.v.phone && !follow {
                    if icon(ui, "save", sub(a, used - 6., 7., 44., 44.), mark, label, saved) {
                        let item = LibraryItem { name: name.into(), uri: u.into(), kind: k, art: art.clone(), ..Default::default() };
                        self.change(ui.ctx, Change::Save(item, !saved))
                    }
                    used += 42.;
                } else {
                // What it is and what pressing it does are said apart.
                let room = a.width() - used - 80.;
                let long = ui.ctx.measure(label, 14., Weight::Semibold).x + 54.;
                let label = if long > room && !follow && !saved { tr("Save") } else { label };
                let pill_w = (ui.ctx.measure(label, 14., Weight::Semibold).x + 54.).clamp(112., room.max(112.));
                used += pill_w + 10.;
                if pill(
                    ui,
                    "save",
                    sub(a, used - pill_w - 10., 10., pill_w, 38.),
                    label,
                    Some(mark),
                    saved,
                ) {
                    self.change(
                        ui.ctx,
                        Change::Save(
                            LibraryItem {
                                name: name.into(),
                                uri: u.into(),
                                kind: k,
                                art: art.clone(),
                                ..Default::default()
                            },
                            !saved,
                        ),
                    )
                }
                }
            }
        }
        if icon(
            ui,
            "more",
            sub(a, a.width() - 46., 7., 44., 44.),
            Icon::Ellipsis,
            tr("More options"),
            false,
        ) {
            self.popup(ui.ctx, Menu::Details(u.into(), name.into(), own))
        }
        // What is left between the buttons.
        rect(a.left() + used, a.top() + 10., (a.width() - used - 56.).max(0.), 38.)
    }
    fn home_header(&mut self, ui: &mut Ui, h: &HomeData) {
        let a = row(ui, 52.);
        let greeting = look::cased(&h.greeting);
        let big = if self.v.phone { 29. } else { 35. };
        let titlew = ui.ctx.measure(&greeting, big, Weight::Bold).x;
        let compact = titlew + 390. > a.width();
        text(ui, a, &greeting, big, Weight::Bold, WHITE);
        let b = if compact && !h.chips.is_empty() { row(ui, 36.) } else { a };
        let mut right = b.right();
        let active = match &self.route {
            Route::Home(f) => f.clone(),
            _ => String::new(),
        };
        let mut chips: Vec<_> = h
            .chips
            .iter()
            .map(|c| (c.id.as_str(), c.label.as_str()))
            .collect();
        if !chips
            .iter()
            .any(|(id, label)| id.is_empty() || label.eq_ignore_ascii_case(tr("All")))
        {
            chips.insert(0, ("", tr("All")))
        }
        // Alone it would choose nothing.
        if chips.len() == 1 {
            chips.clear();
        }
        let all_label = tr("All");
        let old_idx = chips.iter().position(|(id, label)| {
            *id == active || (active.is_empty() && (*label == all_label || *label == "All"))
        });
        let mut pick: Option<(String, f32)> = None;
        if self.v.phone && !chips.is_empty() {
            let names: Vec<&str> = chips.iter().map(|c| c.1).collect();
            let mut at = old_idx.unwrap_or(0);
            if phone::strip_in(ui, b, "home-chips", &names, &mut at) {
                pick = Some((chips[at].0.to_string(), if old_idx.is_none_or(|old| at >= old) { 1. } else { -1. }));
            }
            chips.clear();
        }
        for (idx, (id, label)) in chips.iter().enumerate().rev() {
            let w = ui.ctx.measure(label, 14., Weight::Semibold).x + 32.;
            if right - w < b.left() + if compact { 0. } else { titlew + 15. } {
                break;
            }
            let on =
                active == *id || (active.is_empty() && (*label == all_label || *label == "All"));
            if pill(
                ui,
                ("chip", *id),
                rect(right - w, b.center().y - 17., w, 34.),
                label,
                None,
                on,
            ) && !on
            {
                let dir = if old_idx.is_none_or(|old| idx >= old) {
                    1.
                } else {
                    -1.
                };
                pick = Some(((*id).to_string(), dir));
            }
            right -= w + 8.;
        }
        if let Some((id, dir)) = pick {
            let target = Route::Home(id);
            let wait_for_load = !self.pages.contains_key(&target);
            self.v.home_prev = Some(h.clone());
            self.v.home_dir = dir;
            self.v.home_fade_only = wait_for_load;
            // Start at zero progress for the rest of this frame, otherwise the
            // old body keeps drawing with ease=1 and clears `home_prev` before
            // the new facet ever gets its transition frame.
            self.v.home_at = ui.ctx.time;
            self.v.home_pending = true;
            self.v.next_transition = Some(Transition::None);
            self.go(target);
        }
    }
    fn home_sections(&mut self, ui: &mut Ui, h: &HomeData) {
        let width = ui.available_width();
        let first = &h.sections[0];
        let cols = (width / 285.).floor().clamp(2., 4.) as usize;
        let cols = cols.min(first.cards.len().max(1));
        // On a phone, narrower, one more row.
        let n = first.cards.len().min(cols * if self.v.phone { 3 } else { 2 });
        // Whole rows.
        let n = n - n % cols;
        let w = (width + 12.) / cols as f32 - 12.;
        for chunk in first.cards[..n].chunks(cols) {
            let tall = if self.v.phone { 56. } else { 65. };
            let b = row(ui, tall);
            if ui.clip.intersects(&b) {
                for (i, c) in chunk.iter().enumerate() {
                    self.quick(ui, sub(b, i as f32 * (w + 12.), 0., w, tall), c)
                }
            }
        }
        ui.space(5.);
        for (i, s) in h.sections.iter().enumerate().skip(1) {
            self.shelf(ui, &s.title, &s.cards, i)
        }
        if self.route == Route::home() {
            let all = Route::Search(String::new());
            // Only once someone goes down there.
            if ui.next_pos().y < ui.clip.bottom() + 900. {
                self.ensure(&all);
            }
            if let Some(Page::Browse(cards)) = self.pages.get(&all).cloned().as_deref() {
                self.browse(ui, cards);
            }
        }
    }
    fn home_layer(
        &mut self,
        ui: &mut Ui,
        h: &HomeData,
        off: Vec2,
        alpha: f32,
        top: f32,
        w: f32,
        tag: u8,
    ) -> f32 {
        let (layer, id, clip, mask, opacity, surface) =
            (ui.layer, ui.id, ui.clip, ui.mask, ui.opacity, ui.surface);
        let mut dui = Ui::new(
            ui.ctx,
            layer,
            id.with(("home-layer", tag)),
            rect(ui.max_rect.min.x + off.x, top + off.y, w, 6000.),
        );
        dui.clip = clip;
        dui.mask = mask;
        dui.opacity = opacity * alpha;
        dui.surface = surface;
        dui.spacing = ui.spacing;
        dui.enabled = tag == 1;
        // The outgoing body only crossfades/slides; a fresh-facet page-load
        // reveal must not re-hide the old cards while they fade out.
        let entered = self.v.entered;
        if tag == 0 {
            self.v.entered = f64::NEG_INFINITY;
        }
        if !h.sections.is_empty() {
            self.home_sections(&mut dui, h);
        }
        self.v.entered = entered;
        dui.used().height()
    }
    fn morph_hides_hero(&self, now: f64) -> bool {
        self.v.cover_morph.as_ref().is_some_and(|m| {
            if m.reverse {
                self.v.rendering_old
            } else if !self.v.rendering_old && m.dest_route == self.route {
                let x = if m.at >= 0. {
                    ((now - m.at).max(0.) / MORPH_DURATION).clamp(0., 1.) as f32
                } else {
                    0.
                };
                let fade = if self.v.page_in_at > 0. {
                    ((now - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32
                } else {
                    x
                };
                fade < 0.999
            } else {
                false
            }
        })
    }
    fn morph_target_rect(body: Rect, route: &Route) -> Rect {
        if matches!(route, Route::User(_)) {
            let z = (body.width() * 0.17).clamp(118., 178.);
            rect(body.left() + 3., body.top() + 26. + 4., z, z)
        } else {
            let z = (body.width() * 0.22).clamp(136., 213.);
            rect(body.left() + 3., body.top() + 26. + 6., z, z)
        }
    }
    pub(crate) fn morph_open(
        &mut self,
        route: Route,
        art: ImageSet,
        round: bool,
        fallback: Icon,
        from: Rect,
    ) -> bool {
        self.morph_open_inner(route, art, round, fallback, from, true)
    }
    pub(crate) fn morph_open_overlay(
        &mut self,
        route: Route,
        art: ImageSet,
        round: bool,
        fallback: Icon,
        from: Rect,
    ) -> bool {
        self.morph_open_inner(route, art, round, fallback, from, false)
    }
    fn morph_open_inner(
        &mut self,
        route: Route,
        art: ImageSet,
        round: bool,
        fallback: Icon,
        from: Rect,
        remember: bool,
    ) -> bool {
        // DJ has no catalog page; its card opens the floating panel instead.
        if route.uri() == rustify_core::dj::URI {
            return false;
        }
        if !matches!(route, Route::Item(_, _) | Route::User(_)) || route == self.route {
            return false;
        }
        let origin = self.route.clone();
        self.v.cover_morph = Some(CoverMorph {
            art: art.clone(),
            round,
            fallback,
            from,
            to: Rect::default(),
            dest_route: route.clone(),
            at: -1.,
            reverse: false,
        });
        self.v.morph_back = remember.then(|| MorphBack {
            origin,
            dest: route.clone(),
            art,
            round,
            fallback,
            card: from,
            hero: None,
        });
        self.v.next_transition = Some(Transition::Morph);
        self.go(route);
        true
    }
    fn morph_card(&mut self, _ctx: &mut Context, c: &Card, cover: Rect, fallback: Icon) -> bool {
        if c.track.is_some() {
            return false;
        }
        let Some(route) = Route::link(&c.uri) else {
            return false;
        };
        if !matches!(route, Route::Item(_, _) | Route::User(_)) || route == self.route {
            return false;
        }
        if let Route::Search(q) = &self.route {
            let q = q.clone();
            self.extra.remember(&q);
            self.remember_history(recent_item_from_card(c));
        }
        self.morph_open(route, c.art.clone(), c.round, fallback, cover)
    }
    fn reveal_hero_rect(&self, ui: &mut Ui, a: Rect) -> Rect {
        if self.v.rendering_old
            || self.extra.reduce
            || !matches!(self.v.transition, Transition::Reveal)
            || self.v.entered < 0.
        {
            return a;
        }
        let age = (ui.ctx.time - self.v.entered) as f32;
        let v = (age / SPINNER_FADE as f32).clamp(0., 1.);
        let e = 1. - (1. - v).powi(3);
        if e < 1. {
            ui.ctx.request_repaint();
        }
        let scale = 0.94 + 0.06 * e;
        let c = a.center() + vec2(16. * (1. - e), 0.);
        Rect::from_center_size(c, vec2(a.width() * scale, a.height() * scale))
    }
    pub(crate) fn draw_cover_morph(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        page_ready: bool,
        scroll_y: f32,
    ) {
        if self.extra.reduce {
            self.v.cover_morph = None;
            return;
        }
        if let Some(m) = &mut self.v.cover_morph {
            if m.at < 0. {
                m.at = ui.ctx.time;
            }
            if !m.reverse && m.to.width() < 1. {
                m.to = Self::morph_target_rect(body, &m.dest_route);
            }
        } else {
            return;
        }
        let m = self.v.cover_morph.clone().unwrap();
        let target = if m.reverse {
            m.to
        } else {
            m.to.translate(vec2(0., -scroll_y))
        };
        let x = ((ui.ctx.time - m.at).max(0.) / MORPH_DURATION).clamp(0., 1.) as f32;
        let late_page = self.v.page_in_at > 0.0;
        let fade_t = if page_ready {
            if late_page {
                ((ui.ctx.time - self.v.page_in_at) / MORPH_DURATION).clamp(0., 1.) as f32
            } else {
                x
            }
        } else {
            0.
        };
        if page_ready && late_page && fade_t < 1. {
            ui.ctx.request_repaint();
        }
        if x < 1. {
            ui.ctx.request_repaint();
        }
        let e = 1. - (1. - x).powi(3);
        let lerp = |a: f32, b: f32| a + (b - a) * e;
        let a = Rect {
            min: vec2(
                lerp(m.from.min.x, target.min.x),
                lerp(m.from.min.y, target.min.y),
            ),
            max: vec2(
                lerp(m.from.max.x, target.max.x),
                lerp(m.from.max.y, target.max.y),
            ),
        };
        let _ = fade_t;
        // The morph card belongs to the page, not the floating top bar: clip
        // it to the content viewport (with the page's top fade) so it passes
        // behind the front surface instead of over it.
        let old_clip = ui.clip;
        let old_mask = ui.mask;
        let view = Rect {
            min: vec2(body.min.x - 30., body.min.y),
            max: vec2(body.max.x + 30., body.max.y),
        };
        ui.clip = old_clip.intersect(view);
        ui.mask = ui.painter().add_mask(
            view,
            0.,
            false,
            rust_glass::paint::Feather {
                top: 14.,
                ..Default::default()
            },
        );
        self.morph_cover(ui, a, &m.art, m.round, m.fallback, 1.);
        ui.clip = old_clip;
        ui.mask = old_mask;
    }
    fn home(&mut self, ui: &mut Ui, h: &HomeData) {
        if self.v.home_pending {
            self.v.home_at = if self.v.home_fade_only {
                self.v.loading_done.unwrap_or(ui.ctx.time)
            } else {
                ui.ctx.time
            };
            self.v.home_pending = false;
        }
        self.home_header(ui, h);
        if h.sections.is_empty() {
            self.v.home_prev = None;
            empty(
                ui,
                Icon::Music,
                tr("Nothing here yet"),
                tr("Explore Search or refresh Home."),
            );
            return;
        }
        let w = ui.available_width();
        let top = ui.next_pos().y;
        let reduce = self.extra.reduce;
        let switching = self.v.home_prev.is_some();
        let fade_only = switching && self.v.home_fade_only;
        let t = if switching && !reduce {
            ((ui.ctx.time - self.v.home_at) / 0.24).clamp(0., 1.) as f32
        } else {
            1.
        };
        if t < 1. {
            ui.ctx.request_repaint();
        }
        let dir = if self.v.home_dir == 0. {
            1.
        } else {
            self.v.home_dir
        };
        let ease_out = |x: f32| {
            let x = x.clamp(0., 1.);
            1. - (1. - x).powi(3)
        };
        let eased = ease_out(t);
        // Never draw the previous facet body under the new facet header:
        // a cached facet swaps immediately (with a slight slide), while a
        // facet that had to load fades in only after the spinner finishes.
        let new_alpha = if switching && !reduce {
            if fade_only {
                ease_out(t)
            } else {
                0.84 + 0.16 * eased
            }
        } else {
            1.
        };
        let new_off = if switching && !reduce && !fade_only {
            dir * 12. * (1. - eased)
        } else {
            0.
        };
        let entered = self.v.entered;
        if switching {
            // The whole facet animates; skip the per-card page reveal on top.
            self.v.entered = f64::NEG_INFINITY;
        }
        let new_h = self.home_layer(ui, h, vec2(new_off, 0.), new_alpha, top, w, 1);
        self.v.entered = entered;
        ui.allocate(vec2(w, new_h));
        if t >= 1. {
            self.v.home_prev = None;
            self.v.home_fade_only = false;
        }
        if self.route == Route::home() {
            let asked = self.others_asked("home");
            let heard = if asked { Vec::new() } else { self.v.heard.lately() };
            if asked || !heard.is_empty() {
                self.others_shelf(ui, "home", "Playlists de otras personas para ti", "", &heard);
            }
        }
    }
    fn choose(&mut self, ctx: &mut Context, c: &Card, autoplay: bool) {
        if let Route::Search(q) = &self.route {
            let q = q.clone();
            self.extra.remember(&q);
            self.remember_history(recent_item_from_card(c));
        }
        if let Some(t) = &c.track {
            if self.current(&t.uri) {
                self.toggle()
            } else if self.track_blocked(t) {
                ctx.toast(Some(Icon::Warning), tr("This artist is blocked."));
            } else {
                let page = self.pages.get(&self.route).cloned();
                let context =
                    page.as_deref()
                        .and_then(Page::playback)
                        .and_then(|(label, uri, tracks)| {
                            let idx = tracks.iter().position(|x| x.uri == t.uri)?;
                            (tracks.len() > 1)
                                .then(|| (label.to_string(), uri.to_string(), tracks.to_vec(), idx))
                        });
                if let Some((label, uri, ts, idx)) = context {
                    self.start(&label, &uri, &ts, idx);
                } else {
                    self.single(t);
                }
            }
        } else if autoplay {
            if let Some(r) = Route::link(&c.uri) {
                self.play_route(ctx, r)
            } else if c.uri.starts_with("spotify:author:") || c.uri.starts_with("spotify:genre:") {
                self.go(Route::Search(c.title.clone()))
            } else {
                self.open(ctx, &c.uri)
            }
        } else if c.uri.starts_with("spotify:author:") || c.uri.starts_with("spotify:genre:") {
            self.go(Route::Search(c.title.clone()));
        } else {
            self.open(ctx, &c.uri)
        }
    }
    fn card_menu(&mut self, ctx: &mut Context, c: &Card) {
        let menu = self.card_target(c);
        self.popup(ctx, menu)
    }
    fn reveal(&self, ui: &mut Ui, a: Rect) -> f32 {
        if self.extra.reduce {
            return 1.;
        }
        let age = (ui.ctx.time - self.v.entered) as f32;
        let dx = ((a.center().x - ui.clip.center().x) / ui.clip.width().max(1.)).abs();
        let dy = ((a.center().y - ui.clip.top()) / ui.clip.height().max(1.)).clamp(0., 1.);
        let f = 1. - (1. - ((age - dx * 0.18 - dy * 0.10) / 0.31).clamp(0., 1.)).powi(3);
        if f < 1. {
            ui.ctx.request_repaint();
            ui.opacity *= f
        }
        f
    }
    fn card_play(&self, ui: &mut Ui, id: Id, b: Rect, c: &Card, h: f32) -> bool {
        // Register the same target on every frame, even when the overlay is transparent.
        let u = if c.uri == LIKED_SONGS_URI {
            LIKED
        } else {
            &c.uri
        };
        let on = self.playing(u);
        let busy = self.v.pending_play.as_ref().is_some_and(|r| r.uri() == u);
        let old = ui.opacity;
        let key = id.with("play-overlay");
        if !busy && !on && !ui.ctx.shows_focus(ui.make_id(key)) {
            ui.opacity *= h
        }
        let clicked = play(ui, key, b, on, busy);
        ui.opacity = old;
        clicked
    }
    fn card_target(&self, c: &Card) -> Menu {
        if let Some(t) = &c.track {
            Menu::track(t.clone(), None)
        } else if c.kind == EntityKind::Artist || youtube::is_artist(&c.uri) {
            Menu::artist(ArtistRef {
                uri: c.uri.clone(),
                name: c.title.clone(),
            })
        } else {
            Menu::Details(c.uri.clone(), c.title.clone(), false)
        }
    }

    fn quick(&mut self, ui: &mut Ui, a: Rect, c: &Card) {
        let menu = self.card_target(c);
        self.v.right_targets.push((a, menu));
        let (r, _) = hit(ui, ("quick", &c.uri), a, &c.title);
        let h = card_hover(ui, &r);
        let d = press(ui, &r);
        let opacity = ui.opacity;
        let reveal = self.reveal(ui, a);
        let b = a.translate(vec2(0., d - 2. * h + 8. * (1. - reveal)));
        surface(ui, b, 17., h);
        // On a phone the cover keeps further from the edge, and its corners follow the glass's.
        let pad = if self.v.phone { 8. } else { 5. };
        let z = b.height() - 2. * pad;
        let fallback = if c.uri == COLLECTION_TRACKS_URI || c.uri == LIKED_SONGS_URI {
            Icon::Heart
        } else {
            Icon::Music
        };
        let inner = if self.v.phone { (17f32 * 1.4).min(b.height() * 0.5) - pad } else { 0. };
        let mut draw = || self.cover(ui, sub(b, pad, pad, z, z), &c.art, c.round, fallback);
        if inner > 0. {
            look::nested(inner, draw)
        } else {
            draw()
        }
        if self.v.phone {
            // Only what it is: pressing it opens it, and there it plays.
            let style = TextStyle::new(14.).weight(Weight::Semibold).wrap(b.width() - z - 24.);
            let two = ui.layout_text(&ellipsize(&c.title, 38), &style);
            let y = b.center().y - two.size.y.min(38.) * 0.5;
            ui.painter().text(vec2(b.left() + z + 15., y), &two, WHITE);
            ui.opacity = opacity;
            if r.clicked() && !self.morph_card(ui.ctx, c, sub(b, pad, pad, z, z), fallback) {
                self.choose(ui.ctx, c, false)
            }
            if r.secondary_clicked {
                self.card_menu(ui.ctx, c)
            }
            return;
        }
        let width = b.width() - z - 34. - 45.;
        let badge = self.found_on(&c.uri);
        let inset = if badge.is_some() { 20. } else { 0. };
        if let Some(on) = badge {
            global_search::logo_sized(ui, vec2(b.left() + z + 24.5, b.center().y + 13.), on, 14.);
        }
        text(
            ui,
            sub(b, z + 17., b.height() * 0.5 - 22., width, 25.),
            &c.title,
            15.5,
            Weight::Semibold,
            WHITE,
        );
        let subtitle = if c.subtitle.is_empty() {
            shelf::said(&format!("{:?}", c.kind)).to_owned()
        } else {
            shelf::said(&strip_html(&c.subtitle)).to_owned()
        };
        text(
            ui,
            sub(b, z + 17. + inset, b.height() * 0.5 + 3., width - inset, 20.),
            &subtitle,
            13.,
            Weight::Regular,
            MUTED,
        );
        if self.card_play(
            ui,
            r.id,
            sub(a, a.width() - 53., a.height() * 0.5 - 17., 34., 34.),
            c,
            h.max(0.82),
        ) {
            self.choose(ui.ctx, c, true)
        }
        ui.opacity = opacity;
        if r.clicked() && !self.morph_card(ui.ctx, c, sub(b, 5., 5., z, z), fallback) {
            self.choose(ui.ctx, c, false)
        }
        if r.secondary_clicked {
            self.card_menu(ui.ctx, c)
        }
    }
    pub fn shelf<C: std::borrow::Borrow<Card>>(
        &mut self,
        ui: &mut Ui,
        label: &str,
        cards: &[C],
        number: usize,
    ) {
        if cards.is_empty() {
            return;
        }
        // Each in its own glass, with room for its edge.
        let own = look::style().shelves == 1;
        if own {
            ui.space(12.);
        }
        let inside = |r: Rect| if own { r.shrink2(vec2(16., 0.)) } else { r };
        let header = inside(row(ui, 41.));
        let (count, gap, w) = card_columns(header.width());
        let a = inside(row(ui, w + 59.));
        if own {
            ui.space(12.);
        }
        if !header.union(a).expand(16.).intersects(&ui.clip) {
            return;
        }
        let id = ui.make_id(("shelf", number));
        if own {
            look::piece(ui, ("shelf", number), header.union(a).expand2(vec2(16., 11.)), 26.);
        }
        text(
            ui,
            sub(header, 0., 0., header.width() - if self.v.phone { 0. } else { 96. }, 41.),
            &look::cased(label),
            23.,
            Weight::Bold,
            WHITE,
        );
        let max = cards.len().saturating_sub(count);
        if self.v.phone && max > 0 {
            // It goes with the finger, from side to side of the screen, and rests on whole cards.
            let (each, pad) = (w + gap, if own { 0. } else { 16. });
            let all = cards.len() as f32 * each - gap + pad * 2.;
            let out = a.expand2(vec2(pad, 0.));
            ui.in_rect((id, "cards"), out, |ui| {
                ScrollArea::horizontal().id("cards").height(a.height()).content_width(all).snap(each).show(ui, |ui| {
                    let line = ui.allocate(vec2(all, a.height()));
                    for (i, c) in cards.iter().enumerate() {
                        let b = sub(line, pad + i as f32 * each, 0., w, a.height());
                        if b.right() > out.left() && b.left() < out.right() {
                            self.tile(ui, id.with(("card", i)), b, w, c.borrow());
                        }
                    }
                });
            });
            return;
        }
        let index = self.v.shelves.entry(id).or_default();
        *index = (*index).min(max);
        if max > 0 {
            for (i, ic) in [Icon::ChevronLeft, Icon::ChevronRight]
                .into_iter()
                .enumerate()
            {
                let b = sub(header, header.width() - 76. + i as f32 * 41., 3., 34., 34.);
                surface(ui, b, 17., 0.);
                if icon(
                    ui,
                    (id, i),
                    b,
                    ic,
                    if i == 0 { tr("Previous") } else { tr("Next") },
                    false,
                ) {
                    *index = if i == 0 {
                        index.saturating_sub(count)
                    } else {
                        (*index + count).min(max)
                    }
                }
            }
        }
        let scroll = ui
            .ctx
            .animate(id.with("swipe"), *index as f32, Tuning::new(0.42, 0.96))
            .clamp(0., max as f32);
        let clip = ui.clip;
        ui.clip = clip.intersect(a.expand2(vec2(if own { 15. } else { 34. }, 30.)));
        for (i, c) in cards
            .iter()
            .enumerate()
            .skip(scroll.floor() as usize)
            .take(count + 1)
        {
            let c: &Card = c.borrow();
            let b = sub(a, (i as f32 - scroll) * (w + gap), 0., w, a.height());
            if !b.intersects(&a.shrink(1.)) {
                continue;
            }
            self.tile(ui, id.with(("card", i)), b, w, c)
        }
        ui.clip = clip
    }
    /// Cards in rows that fill the width. Only the visible rows are drawn, so
    /// the length of the list does not matter.
    fn grid(&mut self, ui: &mut Ui, label: &str, cards: &[Card]) {
        if cards.is_empty() {
            return;
        }
        let header = row(ui, 41.);
        text(ui, header, &look::cased(label), 23., Weight::Bold, WHITE);
        let id = ui.make_id(("grid", label));
        let (count, gap, w) = card_columns(header.width());
        let stride = w + 59. + gap;
        let rows = cards.len().div_ceil(count);
        let area = row(ui, rows as f32 * stride - gap);
        self.v.search_list = Some((ListKind::Cards, area.top()));
        // Covers cast a shadow past their row.
        let first = ((ui.clip.top() - 30. - area.top()) / stride)
            .floor()
            .max(0.) as usize;
        let last = ((ui.clip.bottom() + 30. - area.top()) / stride)
            .ceil()
            .max(0.) as usize;
        for n in first..last.min(rows) {
            for (i, c) in cards.iter().enumerate().skip(n * count).take(count) {
                let x = (i - n * count) as f32 * (w + gap);
                let b = sub(area, x, n as f32 * stride, w, w + 59.);
                self.tile(ui, id.with(i), b, w, c)
            }
        }
    }
    /// The end of an endless list: loads the next page before the reader gets
    /// here, and shows progress or a way to try again.
    fn search_more(&mut self, ui: &mut Ui, route: &Route, s: &SearchData, group: SearchGroup) {
        if !s.next.contains_key(&group) {
            return;
        }
        let a = row(ui, 64.);
        let key = (route.clone(), group);
        if let Some(e) = self.v.search_errors.get(&key).copied() {
            text(
                ui,
                sub(a, 0., 12., a.width() - 140., 40.),
                e,
                14.,
                Weight::Medium,
                MUTED,
            );
            let b = sub(a, a.width() - 122., 13., 122., 38.);
            if pill(
                ui,
                ("search-retry", group),
                b,
                tr("Try again"),
                Some(Icon::Repeat),
                false,
            ) {
                self.v.search_errors.remove(&key);
                self.load_more(route, s, group)
            }
            return;
        }
        if a.top() - ui.clip.bottom() < ui.clip.height() * 2. {
            self.load_more(route, s, group)
        }
        if a.intersects(&ui.clip) {
            spinner(ui, a.center(), 0.8)
        }
    }
    fn load_more(&mut self, route: &Route, s: &SearchData, group: SearchGroup) {
        let (Route::Search(q), Some(&offset)) = (route, s.next.get(&group)) else {
            return;
        };
        let key = (route.clone(), group);
        if self.v.rendering_old
            || self.v.search_errors.contains_key(&key)
            || !self.v.search_loading.insert(key)
        {
            return;
        }
        self.jobs
            .search_more(route.clone(), q.clone(), group, offset)
    }
    fn tile(&mut self, ui: &mut Ui, id: Id, b: Rect, w: f32, c: &Card) {
        let menu = self.card_target(c);
        self.v.right_targets.push((b, menu));
        let (r, _) = hit(ui, id, b, &c.title);
        let h = card_hover(ui, &r);
        let d = press(ui, &r);
        let opacity = ui.opacity;
        let reveal = self.reveal(ui, b);
        // On a card, everything keeps away from its edge.
        let card = look::style().cards == 1;
        let inset = if card { 9. } else { 0. };
        if card {
            let all = b.expand2(vec2(0., 0.)).translate(vec2(0., -3. * h)).shrink(d * 2.);
            ui.painter().fill(all, 16., Color::white(0.05 + 0.06 * h));
            let e = ui.ctx.theme.edge;
            if e.width > 0. {
                ui.painter().stroke_gradient(all, 16., e.width.min(2.), e.from.fade(0.4 + 0.6 * h), e.to.fade(0.4 + 0.6 * h));
            }
        }
        let (whole, w) = (b, w - 2. * inset);
        let b = rect(whole.left() + inset, whole.top() + inset, w, whole.height() - inset);
        let cover = sub(b, 0., -4. * h, w, w).shrink(d * 2. + (1. - reveal) * w * 0.044);
        let fallback = if c.uri == COLLECTION_TRACKS_URI || c.uri == LIKED_SONGS_URI {
            Icon::Heart
        } else {
            Icon::Music
        };
        self.cover(ui, cover, &c.art, c.round, fallback);
        let badge = self.found_on(&c.uri);
        let inset = if badge.is_some() { 21. } else { 0. };
        if let Some(on) = badge {
            global_search::logo_sized(ui, vec2(b.left() + 9., b.top() + w + 42.), on, 15.);
        }
        text(
            ui,
            sub(b, 1., w + 9., w - 3., 23.),
            &c.title,
            15.5,
            Weight::Semibold,
            WHITE,
        );
        let subtitle = if c.subtitle.is_empty() {
            shelf::said(&format!("{:?}", c.kind)).to_owned()
        } else {
            shelf::said(&strip_html(&c.subtitle)).to_owned()
        };
        text(
            ui,
            sub(b, 1. + inset, w + 32., w - 3. - inset, 20.),
            &subtitle,
            13.5,
            Weight::Medium,
            MUTED,
        );
        if self.card_play(ui, r.id, sub(b, w - 55., w - 57., 42., 42.), c, h) {
            self.choose(ui.ctx, c, true)
        }
        ui.opacity = opacity;
        if r.clicked() && !self.morph_card(ui.ctx, c, cover, fallback) {
            self.choose(ui.ctx, c, false)
        }
        if r.secondary_clicked {
            self.card_menu(ui.ctx, c)
        }
    }
}
fn card_hover(ui: &mut Ui, r: &Response) -> f32 {
    let inside = ui
        .ctx
        .input
        .pointer
        .is_some_and(|p| r.rect.contains(p) && ui.clip.contains(p));
    ui.ctx
        .animate_bool(
            r.id.with("inside"),
            inside || r.held,
            Tuning::new(0.28, 0.83),
        )
        .clamp(0., 1.)
}
#[test]
fn play_target_survives_hover_and_press() {
    use rust_glass::input::Event::*;
    let mut ctx = Context::new();
    let mut clicks = 0;
    for n in 0..90 {
        let events = match n {
            1 => vec![PointerMoved(vec2(60., 50.))],
            21 => vec![PointerMoved(vec2(170., 50.))],
            60 => vec![PointerDown],
            70 => vec![PointerUp],
            _ => vec![],
        };
        ctx.begin_frame(vec2(400., 200.), 1., n as f64 / 60., &events);
        let a = rect(20., 20., 180., 60.);
        region(&mut ctx, "page", a, |ui| {
            let (r, _) = hit(ui, "song", a, tr("Song"));
            let h = card_hover(ui, &r);
            assert!(!r.clicked());
            if n > 22 {
                assert!(h > 0.95)
            }
            if play(
                ui,
                r.id.with("play-overlay"),
                rect(150., 30., 40., 40.),
                false,
                false,
            ) {
                clicks += 1
            }
        });
        ctx.end_frame()
    }
    assert_eq!(clicks, 1)
}
