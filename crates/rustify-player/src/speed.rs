//! Which service is asked first for a song. Asking both every time would download twice, so it's
//! one of them, the one that has been answering sooner on this connection, and the other only
//! when that one takes longer than it usually does. It's all worked out here, from what each
//! song took.
use crate::twin::Service;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Usual {
    /// What each one takes to have a song that can sound, in ms.
    spotify: f32,
    youtube: f32,
}
impl Usual {
    const NEW: Self = Self { spotify: 1600., youtube: 600. };
    fn of(&mut self, s: Service) -> &mut f32 {
        if s == Service::Spotify { &mut self.spotify } else { &mut self.youtube }
    }
    fn took(&mut self, s: Service, ms: f32) {
        // One odd answer doesn't change the order; some in a row do.
        let u = self.of(s);
        *u += (ms.clamp(50., 6000.) - *u) * 0.2;
    }
    fn first(&self) -> Service {
        // YouTube's gives its beginning alone, and it's asked less of: it has to be clearly slower.
        if self.spotify < self.youtube * 0.8 { Service::Spotify } else { Service::YouTube }
    }
    fn enough(&mut self, s: Service) -> Duration {
        Duration::from_millis((*self.of(s) * 1.6).clamp(500., 1400.) as u64)
    }
}
fn path() -> std::path::PathBuf {
    rustify_core::user_data::data_dir().join("cache").join("speed.json")
}
fn usual() -> std::sync::MutexGuard<'static, Usual> {
    static USUAL: OnceLock<Mutex<Usual>> = OnceLock::new();
    USUAL.get_or_init(|| Mutex::new(std::fs::read(path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or(Usual::NEW))).lock().unwrap_or_else(|e| e.into_inner())
}
/// A song came from there in this time, asked for just then.
pub fn took(s: Service, time: Duration) {
    // It was already here.
    if time < Duration::from_millis(120) {
        return;
    }
    let now = {
        let mut u = usual();
        u.took(s, time.as_millis() as f32);
        *u
    };
    if !cfg!(test) {
        if let Ok(data) = serde_json::to_vec(&now) {
            let _ = std::fs::write(path(), data);
        }
    }
}
pub fn first() -> Service {
    usual().first()
}
/// How long that one is waited for before asking the other too.
pub fn enough(s: Service) -> Duration {
    usual().enough(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_one_that_answers_sooner_is_asked_first() {
        let mut u = Usual::NEW;
        assert_eq!(u.first(), Service::YouTube);
        u.took(Service::YouTube, 2500.);
        assert_eq!(u.first(), Service::YouTube, "once isn't enough");
        for _ in 0..12 {
            u.took(Service::YouTube, 3000.);
            u.took(Service::Spotify, 700.);
        }
        assert_eq!(u.first(), Service::Spotify);
        for _ in 0..12 {
            u.took(Service::YouTube, 300.);
        }
        assert_eq!(u.first(), Service::YouTube);
        assert!((500..900).contains(&u.enough(Service::YouTube).as_millis()));
    }
}
