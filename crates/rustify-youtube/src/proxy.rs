//! The HTTP client YouTube Music and its streams share, and Google's bot check.

use std::sync::OnceLock;
use std::time::Duration;

pub const CONNECT: Duration = Duration::from_secs(15);

/// One client for everything, so searches, pages and audio reuse warm connections.
pub fn http() -> reqwest::Client {
    static HTTP: OnceLock<reqwest::Client> = OnceLock::new();
    HTTP.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(CONNECT)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(8)
            .tcp_nodelay(true)
            // A server that stops sending mid-response; streams have a tighter check.
            .read_timeout(Duration::from_secs(30))
            .redirect(redirects())
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36")
            .build()
            .unwrap_or_default()
    })
    .clone()
}

/// Google's "unusual traffic" check (`google.com/sorry/…`), where it sends an address it
/// flags. Followed without its cookies, it only redirects back and forth until the
/// redirect limit (#1100), so the client stops there and says what it is.
#[derive(Debug)]
pub struct BotCheck;

impl std::fmt::Display for BotCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::tr!("backend-bot-check"))
    }
}

impl std::error::Error for BotCheck {}

/// Whether `u` is Google's bot check (see [`BotCheck`]), on google.com or a country's
/// own Google (google.de, google.co.jp, www.google.com.hk), which some connections get.
fn is_bot_check(u: &url::Url) -> bool {
    let labels: Vec<&str> = u.host_str().unwrap_or_default().split('.').collect();
    let country = |l: &str| l.len() == 2 && l.bytes().all(|b| b.is_ascii_lowercase());
    let google = |suffix: usize| labels.len() > suffix && labels[labels.len() - 1 - suffix] == "google";
    let on_google = match labels.as_slice() {
        [.., "com"] => google(1),
        [.., "com" | "co", cc] if country(cc) && google(2) => true,
        [.., cc] => country(cc) && google(1),
        [] => false,
    };
    on_google && (u.path() == "/sorry" || u.path().starts_with("/sorry/"))
}

/// Whether a request failed at Google's bot check: `e` or what it came from is [`BotCheck`].
pub fn hit_bot_check(e: &(dyn std::error::Error + 'static)) -> bool {
    std::iter::successors(Some(e), |e| e.source()).any(|e| e.is::<BotCheck>())
}

/// reqwest's own redirects (up to 10), except into the bot check.
fn redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|a| if is_bot_check(a.url()) { a.error(BotCheck) } else { reqwest::redirect::Policy::default().redirect(a) })
}
