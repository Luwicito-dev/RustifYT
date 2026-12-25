//! The search inside a playlist: a magnifying glass beside its order that opens into a field.
use super::*;

#[derive(Default)]
pub struct Find {
    /// The list it's for: another one starts without it, going back to this one finds it as it was.
    pub list: String,
    pub open: bool,
    pub text: String,
    focus: bool,
    since: f64,
    /// Which songs match, and what that was worked out from.
    found: (u64, Arc<Vec<usize>>),
    /// The whole list while only some of it shows: what plays goes on through all of it.
    pub whole: Option<Arc<Vec<usize>>>,
}
impl Find {
    pub fn close(&mut self) {
        self.open = false;
        self.text.clear();
    }
}
/// Every word is somewhere in the title, the artists or the album.
fn matching(tracks: &[Track], order: &[usize], text: &str) -> Vec<usize> {
    use youtube::normalized;
    let words: Vec<String> = text.split_whitespace().map(normalized).filter(|w| !w.is_empty()).collect();
    let fits = |t: &Track| {
        let album = t.album.as_ref().map_or("", |a| a.name.as_str());
        let said = [normalized(&t.title), normalized(&t.artist_names), normalized(album)];
        // "Feid ferxxo" as well as "bad bunny" written together.
        let whole = normalized(text);
        said.iter().any(|s| s.contains(&whole)) || words.iter().all(|w| said.iter().any(|s| s.contains(w.as_str())))
    };
    order.iter().copied().filter(|&i| tracks.get(i).is_some_and(fits)).collect()
}

impl Desk {
    /// Opens it on the playlist on screen. False when there's none, or it was already open.
    pub fn find_here(&mut self) -> bool {
        if self.v.find.open && self.v.editing {
            return false;
        }
        let Some(Page::List(l)) = self.pages.get(&self.route).map(AsRef::as_ref) else { return false };
        if l.tracks.is_empty() {
            return false;
        }
        if self.v.find.list != l.uri {
            self.v.find = Find { list: l.uri.clone(), ..Default::default() };
        }
        self.v.find.open = true;
        self.v.find.focus = true;
        self.v.go_top = true;
        true
    }
    /// The button or the field, in what the row leaves free. Gives back the room for the order.
    pub fn find_control(&mut self, ui: &mut Ui, a: Rect, uri: &str) -> Option<Rect> {
        if !self.v.rendering_old && self.v.find.list != uri {
            self.v.find = Find { list: uri.to_owned(), ..Default::default() };
        }
        let mine = self.v.find.list == uri;
        let open = mine && self.v.find.open;
        let t = ui.ctx.animate_bool(ui.make_id(("find-open", uri)), open, Tuning::SMOOTH).clamp(0., 1.);
        // Beside the order if there's room for both, otherwise in its place.
        let beside = a.width() - 256.;
        let (room, apart) = if beside >= 190. { (beside.min(340.), true) } else { (a.width(), false) };
        let at = sub(a, 0., 0., 38. + (room - 38.) * t, 38.);
        if t < 0.02 {
            if icon(ui, ("find", uri), at, Icon::Search, "Buscar en esta playlist", false) && mine {
                self.v.find.open = true;
                self.v.find.focus = true;
            }
        } else if mine {
            let seen = ui.opacity;
            ui.opacity = seen * ((t - 0.1) / 0.5).clamp(0., 1.);
            let r = ui.in_rect(("find-field", uri), sub(at, 0., 1., at.width(), 36.), |ui| ui.search_field(&mut self.v.find.text, "Buscar en esta playlist"));
            ui.opacity = seen;
            if std::mem::take(&mut self.v.find.focus) {
                ui.ctx.set_focus(Some(r.id));
                self.v.find.since = ui.ctx.time;
                ui.ctx.request_repaint();
            } else if open && !r.focused && self.v.find.text.is_empty() && ui.ctx.time > self.v.find.since + 0.4 {
                self.v.find.open = false;
            }
            self.v.editing |= r.focused;
        }
        if apart {
            Some(rect(a.left() + 48., a.top(), a.width() - 48., a.height()))
        } else {
            (t < 0.02).then(|| rect(a.left() + 44., a.top(), a.width() - 44., a.height()))
        }
    }
    /// The songs to show: all of them, or the ones that match what's written.
    pub fn find_songs(&mut self, l: &PlaylistPage, uri: &str, order: &Arc<Vec<usize>>) -> Arc<Vec<usize>> {
        use std::hash::{Hash, Hasher};
        self.v.find.whole = None;
        let f = &mut self.v.find;
        if f.list != uri || !f.open || youtube::normalized(&f.text).is_empty() {
            return order.clone();
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(order) as usize, l.tracks.len(), &f.text).hash(&mut h);
        for t in &l.tracks {
            t.uri.hash(&mut h);
        }
        let key = h.finish();
        if f.found.0 != key {
            f.found = (key, Arc::new(matching(&l.tracks, order, &f.text)));
        }
        f.whole = Some(order.clone());
        f.found.1.clone()
    }
    /// Nothing in the list matches: it can be looked for outside.
    pub fn find_nothing(&mut self, ui: &mut Ui) {
        let text = self.v.find.text.trim().to_owned();
        empty(ui, Icon::Search, &tf("«{name}» no está en esta playlist", &[("name", &text)]), "Puedes buscarla en Spotify y YouTube Music.");
        let wide = ui.ctx.measure("Buscar fuera", 14., Weight::Semibold).x + 54.;
        let a = row(ui, 38.);
        if pill(ui, "find-out", Rect::from_center_size(a.center(), vec2(wide, 38.)), "Buscar fuera", Some(Icon::Search), true) {
            self.go(Route::Search(text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_by_any_of_its_words() {
        let song = |title: &str, by: &str| Track { title: title.into(), artist_names: by.into(), ..Default::default() };
        let list = [song("Canción del Mariachi", "Los Lobos"), song("Tití Me Preguntó", "Bad Bunny"), song("限りなく灰色へ", "すこっぷ")];
        let all = [2, 1, 0];
        assert_eq!(matching(&list, &all, "cancion"), [0]);
        assert_eq!(matching(&list, &all, "bunny titi"), [1]);
        assert_eq!(matching(&list, &all, "badbunny"), [1]);
        assert_eq!(matching(&list, &all, "灰色"), [2]);
        assert_eq!(matching(&list, &all, "o"), [1, 0]);
        assert!(matching(&list, &all, "nada de esto").is_empty());
    }
}
