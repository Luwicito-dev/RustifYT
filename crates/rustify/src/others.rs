//! Lists other people made, close to what's on the page: from both services, one of each
//! in turn.
use super::*;
use rustify_core::catalog::{load_search_page, Card, SearchGroup};
use rustify_youtube::{engine, ytm};

const MOST: usize = 18;

#[derive(Default)]
pub struct Others(HashMap<String, Option<Arc<Vec<Card>>>>);

/// What to look for: the title, and who's most in it.
fn questions(title: &str, songs: &[Track]) -> Vec<String> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for a in songs.iter().filter_map(|t| t.artists.first()) {
        *count.entry(a.name.as_str()).or_default() += 1;
    }
    let mut names: Vec<_> = count.into_iter().filter(|(n, _)| !n.is_empty()).collect();
    names.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let mut out: Vec<String> = names.iter().take(2).map(|(n, _)| n.to_string()).collect();
    if !title.is_empty() {
        out.insert(out.len().min(1), title.to_owned());
    }
    out.truncate(3);
    out
}
/// One of each list in turn, without repeats and without `own`.
fn weave(lists: Vec<Vec<Card>>, own: &str) -> Vec<Card> {
    let mut seen: HashSet<String> = [own.to_lowercase()].into();
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..longest {
        for card in lists.iter().filter_map(|l| l.get(i)) {
            if seen.insert(card.title.to_lowercase()) && seen.insert(card.uri.clone()) {
                out.push(card.clone());
            }
        }
    }
    out.truncate(MOST);
    out
}

impl Jobs {
    fn others(&self, key: String, own: String, questions: Vec<String>) {
        let j = self.clone();
        tokio::spawn(async move {
            let asked = questions.into_iter().flat_map(|q| [(q.clone(), true), (q, false)]).map(|(q, spotify)| {
                let api = j.api.clone();
                async move {
                    if spotify {
                        let pf = Pathfinder::new(api);
                        load_search_page(&pf, &q, SearchGroup::Playlists, 0).await.map(|d| d.playlists).unwrap_or_default()
                    } else {
                        engine()
                            .run(async move { Ok(rustify_youtube::convert::cards(&ytm::search_cards(engine().api(), &q, ytm::Filter::Community, false).await?)) })
                            .await
                            .unwrap_or_default()
                    }
                }
            });
            let lists = futures_util::future::join_all(asked).await;
            let mut cards = weave(lists, &own);
            for c in &mut cards {
                // YouTube says how many times it was seen in English.
                if let Some(n) = c.subtitle.strip_suffix(" views") {
                    c.subtitle = tf("{n} vistas", &[("n", n)]);
                }
            }
            j.send(Event::Others(key, cards));
        });
    }
}
impl Desk {
    pub fn others_found(&mut self, key: String, cards: Vec<Card>) {
        self.v.others.0.insert(key, Some(Arc::new(cards)));
    }
    pub fn others_asked(&self, key: &str) -> bool {
        self.v.others.0.contains_key(key)
    }
    /// The shelf, which looks for its lists the first time it's near.
    pub fn others_shelf(&mut self, ui: &mut Ui, key: &str, title: &str, own: &str, songs: &[Track]) {
        let near = ui.next_pos().y < ui.clip.bottom() + if self.fingers() { 120. } else { 900. };
        match self.v.others.0.get(key) {
            Some(Some(cards)) => {
                let cards = cards.clone();
                self.shelf(ui, title, &cards, 40);
            }
            Some(None) => (),
            None if near => {
                let mut questions = questions(own, songs);
                if self.fingers() {
                    // Two searches instead of six.
                    questions.truncate(1);
                }
                if self.v.others.0.len() > 40 {
                    self.v.others.0.clear();
                }
                self.v.others.0.insert(key.to_owned(), None);
                if !questions.is_empty() {
                    self.jobs.others(key.to_owned(), own.to_owned(), questions);
                }
            }
            None => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_who_is_most_in_it() {
        let song = |name: &str| Track { artists: vec![ArtistRef { name: name.into(), ..Default::default() }], ..Default::default() };
        let songs = [song("Uno"), song("Dos"), song("Dos"), song("Tres")];
        assert_eq!(questions("Viaje", &songs), ["Dos", "Viaje", "Tres"]);
        assert_eq!(questions("Viaje", &[]), ["Viaje"]);
        assert!(questions("", &[]).is_empty());
    }
}
#[tokio::test]
#[ignore = "uses the current Spotify session and the network"]
async fn live_covers() {
    let api = ApiClient::from_session(&AuthSession::from_default().await.ok().expect("session"));
    let pf = Pathfinder::new(api.clone());
    let mut seen = 0;
    for q in ["Mili", "Ado", "Limbus Company"] {
        for c in load_search_page(&pf, q, SearchGroup::Playlists, 0).await.unwrap().playlists.iter().take(18) {
            let Some(url) = c.art.pick(300) else { continue };
            let data = api.get_public_bytes(&url, &[("User-Agent", "Spotify/1.3.14.3042")]).await.unwrap();
            assert!(image::load_from_memory(&data).is_ok(), "{url}");
            seen += 1;
        }
    }
    assert!(seen > 20);
}
