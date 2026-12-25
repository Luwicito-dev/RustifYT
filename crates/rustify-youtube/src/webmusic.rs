//! Signed-in `/player` call as the YouTube Music web client, for songs the anonymous
//! visionOS client refuses: Music Premium only, age-restricted, and episodes of
//! podcasts added by RSS (whose audio is the feed's own file, see [`Feed`]).
//!
//! Its stream URLs carry challenges that [`crate::jsc`] solves. Premium accounts need
//! no PO token for them, so this path is used only when the account has Premium;
//! otherwise googlevideo cuts the stream off after about 1 MiB.
//! Mirrors yt-dlp's `web_music` client; update together if YouTube changes it.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::Url;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::innertube::{Stream, Want};
use crate::locale::ENGLISH;
use crate::jsc::{Player, Script, Solver};

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
const VERSION: &str = "1.20260707.12.00";

/// `resp` if it succeeded; otherwise its status with the start of what the server said,
/// which says why (a bare status doesn't).
async fn checked(resp: reqwest::Response) -> anyhow::Result<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let body = resp.text().await.unwrap_or_default();
    Err(status_error(status, &body))
}

fn status_error(status: reqwest::StatusCode, body: &str) -> anyhow::Error {
    let said: String = body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
    anyhow::anyhow!("HTTP {status}{}", if said.is_empty() { String::new() } else { format!(": {said}") })
}

/// Whether an upload failed because the account already has that file: YouTube's upload
/// server answers 409 Conflict to the same file a second time (#455).
#[allow(dead_code)]
pub fn already_uploaded(e: &anyhow::Error) -> bool {
    e.to_string().starts_with(&format!("HTTP {}", reqwest::StatusCode::CONFLICT))
}

/// The signed-in Google session: the youtube.com cookies the sign-in window captured,
/// plus which signed-in account and channel they are for.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Session {
    pub cookie: String,
    session_index: u32,
    /// Brand channel to act as (X-Goog-PageId), when it isn't the account's own.
    #[serde(default)]
    page_id: Option<String>,
    /// A local namespace for private playlist metadata. Cookie rotation keeps it;
    /// a new sign-in gets its own even if it uses the same browser account slot.
    #[serde(default)]
    cache_id: String,
    /// The signed-in browser's visitor ID: signed-in requests carry it, as the site's do,
    /// not an anonymous visitor's.
    #[serde(default)]
    pub visitor_data: Option<String>,
    /// The Google account's own ID (from `datasyncId`), the same across sign-ins: what
    /// the local listening history tells accounts apart by. Sessions saved before it
    /// was kept get it on their next check.
    #[serde(default)]
    pub user: Option<String>,
    /// Cookies Google replaced while answering a request made from here (the Premium
    /// check, the web player), for the API to take into the session.
    #[serde(skip)]
    replaced: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Which sign-in this is, in this run: every copy of it (newer cookies, another
    /// channel) has the same, another sign-in never does.
    #[serde(skip, default = "new_login")]
    login: u64,
}

fn new_login() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Google has signed the session out (password change, "sign out everywhere", or a
/// copy it took for stolen).
#[derive(Debug)]
pub struct Revoked;

impl std::fmt::Display for Revoked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Google signed this session out")
    }
}

impl std::error::Error for Revoked {}

/// The credential the session is saved under (see [`crate::vault`]).
const VAULT: &str = "google session";
/// Where versions up to 0.2.12 kept the session, in plain text; moved into the
/// credential store on first launch.
const FILE: &str = "account.json";
/// Where versions up to 0.2.11 kept the session (rustypipe's cache).
const LEGACY: &str = "rustypipe_cache.json";

impl Session {
    pub fn new(cookie: String, session_index: u32, page_id: Option<String>) -> Self {
        Self { cookie, session_index, page_id, cache_id: uuid::Uuid::new_v4().to_string(), visitor_data: None, user: None, replaced: Default::default(), login: new_login() }
    }

    pub fn cache_id(&self) -> &str {
        &self.cache_id
    }

    /// Assign a persistent namespace to sessions saved before offline playlists.
    fn add_cache_id(&mut self) -> bool {
        if self.cache_id.is_empty() {
            self.cache_id = uuid::Uuid::new_v4().to_string();
            true
        } else {
            false
        }
    }

    /// Which account and channel the local listening history files plays under: a short
    /// hash, never the IDs themselves. `None` until the account's ID is known.
    pub fn history_key(&self) -> Option<String> {
        use sha2::Digest;
        let user = self.user.as_deref()?;
        let hash = sha2::Sha256::digest(format!("{user}|{}", self.page_id.as_deref().unwrap_or("")));
        Some(hash[..8].iter().map(|b| format!("{b:02x}")).collect())
    }

    /// The brand channel this session acts as; `None` for the Google account's own.
    pub fn channel(&self) -> Option<&str> {
        self.page_id.as_deref()
    }

    /// The same sign-in acting as another of its channels (`None`: the account's own).
    pub fn on_channel(&self, page_id: Option<String>) -> Self {
        Self { page_id, ..self.clone() }
    }

    /// This session, acting as the same channel as `other`.
    pub fn acting_as(self, other: &Self) -> Self {
        Self { page_id: other.page_id.clone(), ..self }
    }

    /// The same sign-in as the account Google lists in that place: a browser holds several.
    pub fn at_index(&self, n: u32) -> Self {
        Self { session_index: n, page_id: None, ..self.clone() }
    }
    pub fn index(&self) -> u32 {
        self.session_index
    }

    /// `None` when signed out. A session saved by an older version is carried over.
    pub fn load(data_dir: &Path) -> Option<Self> {
        if let Some(mut s) = crate::vault::get(VAULT, data_dir).and_then(|b| serde_json::from_slice::<Self>(&b).ok()) {
            if s.add_cache_id() {
                s.save(data_dir);
            }
            // No plain copy may outlive the move (an interrupted one, or an older version run since).
            Self::forget_plain(data_dir);
            return Some(s);
        }
        if let Some(mut s) = std::fs::read(data_dir.join(FILE)).ok().and_then(|b| serde_json::from_slice::<Self>(&b).ok()) {
            s.add_cache_id();
            // Only delete the plain copies once the credential store has it.
            if s.save(data_dir) {
                Self::forget_plain(data_dir);
                log::info!("signed-in session moved into the credential store");
            }
            return Some(s);
        }
        let cache: Value = serde_json::from_str(&std::fs::read_to_string(data_dir.join(LEGACY)).ok()?).ok()?;
        let auth = &cache["auth_cookie"];
        let index = auth["session_index"].as_u64().or_else(|| auth["session_index"].as_str()?.parse().ok()).unwrap_or(0);
        let s = Self::new(auth["cookie"].as_str()?.to_owned(), index as u32, auth["channel_syncid"].as_str().map(str::to_owned));
        log::info!("signed-in session carried over from the previous version");
        if s.save(data_dir) {
            Self::forget_plain(data_dir);
        }
        Some(s)
    }

    /// Save to the credential store; false when it refused.
    pub fn save(&self, data_dir: &Path) -> bool {
        match crate::vault::set(VAULT, data_dir, &serde_json::to_vec(self).unwrap_or_default()) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("couldn't save the session: {e:#}");
                false
            }
        }
    }

    /// Sign out: forget the session, including an older version's copy of it.
    pub fn remove(data_dir: &Path) {
        crate::vault::delete(VAULT, data_dir);
        Self::forget_plain(data_dir);
    }

    /// Remove the plain-text copies older versions kept.
    fn forget_plain(data_dir: &Path) {
        let _ = std::fs::remove_file(data_dir.join(FILE));
        let legacy = data_dir.join(LEGACY);
        if let Some(mut cache) = std::fs::read(&legacy).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            && let Some(obj) = cache.as_object_mut().filter(|o| o.contains_key("auth_cookie"))
        {
            obj.remove("auth_cookie");
            let _ = std::fs::write(&legacy, serde_json::to_vec(&cache).unwrap_or_default());
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.cookie.split(';').find_map(|kv| kv.trim().strip_prefix(name)?.strip_prefix('='))
    }

    /// Whether the cookie header carries a first-party SAPISID cookie needed by music.youtube.com.
    pub fn has_auth_cookie(&self) -> bool {
        ["SAPISID", "__Secure-1PAPISID"].iter().any(|name| self.get(name).is_some_and(|v| !v.trim().is_empty()))
    }

    /// `SAPISIDHASH` authorization, as the web clients send it.
    fn authorization(&self, origin: &str) -> anyhow::Result<String> {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let parts: Vec<String> = [("SAPISIDHASH", "SAPISID"), ("SAPISID1PHASH", "__Secure-1PAPISID"), ("SAPISID3PHASH", "__Secure-3PAPISID")]
            .iter()
            .filter_map(|(scheme, cookie)| {
                let sid = self.get(cookie)?;
                let hash = Sha1::digest(format!("{ts} {sid} {origin}"));
                Some(format!("{scheme} {ts}_{hash:x}"))
            })
            .collect();
        anyhow::ensure!(!parts.is_empty(), "signed-in session has no SAPISID cookie");
        Ok(parts.join(" "))
    }

    /// Add the signed-in headers for a request to `origin`.
    pub fn sign(&self, req: reqwest::RequestBuilder, origin: &str) -> anyhow::Result<reqwest::RequestBuilder> {
        let mut req = req
            .header("Cookie", &self.cookie)
            .header("Authorization", self.authorization(origin)?)
            .header("X-Goog-AuthUser", self.session_index.to_string());
        if let Some(p) = &self.page_id {
            req = req.header("X-Goog-PageId", p);
        }
        Ok(req)
    }

    /// Google keeps a signed-in session alive by replacing its cookies as it's used
    /// (`__Secure-1PSIDTS`, `SIDCC`, …), and treats a copy that never takes the new
    /// ones as stolen. The session with these `Set-Cookie` headers applied, when they
    /// change anything. Only youtube.com-wide cookies count, and deletions are left out:
    /// a revoked session is noticed by the signed-out answers instead.
    pub fn updated<'a>(&self, set_cookies: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let year = 1970 + crate::unix_secs() / 31_556_952;
        let mut jar: Vec<(String, String)> = self
            .cookie
            .split(';')
            .filter_map(|kv| kv.trim().split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())))
            .collect();
        let mut changed = false;
        for line in set_cookies {
            let mut parts = line.split(';');
            let Some((name, value)) = parts.next().and_then(|kv| kv.trim().split_once('=')) else { continue };
            let attr = |key: &str| parts.clone().find_map(|a| a.trim().split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.trim()));
            let wide = attr("domain").is_some_and(|d| d.trim_start_matches('.').eq_ignore_ascii_case("youtube.com"));
            let gone = value.is_empty()
                || attr("max-age").is_some_and(|a| a.parse::<i64>().is_ok_and(|a| a <= 0))
                || attr("expires").and_then(|e| e.split(|c: char| !c.is_ascii_digit()).find(|t| t.len() == 4)?.parse::<u64>().ok()).is_some_and(|y| y < year);
            if !wide || gone {
                continue;
            }
            match jar.iter_mut().find(|(k, _)| k == name) {
                Some((_, v)) if v == value => {}
                Some((_, v)) => {
                    *v = value.to_owned();
                    changed = true;
                }
                None => {
                    jar.push((name.to_owned(), value.to_owned()));
                    changed = true;
                }
            }
        }
        changed.then(|| Self { cookie: jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "), ..self.clone() })
    }

    /// Ask Google for fresh session cookies, as an open YouTube tab does every few
    /// minutes: the `Set-Cookie` headers it answers with. Fails with [`Revoked`] when
    /// Google no longer knows the session.
    pub async fn rotate(&self, http: &reqwest::Client) -> anyhow::Result<Vec<String>> {
        const ACCOUNTS: &str = "https://accounts.youtube.com";
        let resp = http
            .post(format!("{ACCOUNTS}/RotateCookies"))
            .header("User-Agent", UA)
            .header("Origin", ACCOUNTS)
            .header("Content-Type", "application/json")
            .header("Cookie", &self.cookie)
            .body(r#"[000,"-0000000000000000000"]"#)
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            anyhow::bail!(Revoked);
        }
        Ok(resp.error_for_status()?.headers().get_all("set-cookie").iter().filter_map(|c| c.to_str().ok().map(str::to_owned)).collect())
    }

    /// The `Set-Cookie` lines collected since the last call.
    pub fn take_replaced(&self) -> Vec<String> {
        std::mem::take(&mut *self.replaced.lock().unwrap())
    }

    /// Note a response's `Set-Cookie` lines for the API to take in.
    pub fn note_replaced(&self, headers: &reqwest::header::HeaderMap) {
        let lines: Vec<String> = headers.get_all("set-cookie").iter().filter_map(|c| c.to_str().ok().map(str::to_owned)).collect();
        if !lines.is_empty() {
            self.replaced.lock().unwrap().extend(lines);
        }
    }

    /// The same Google sign-in as `other`, whatever the cookies' age and whichever of
    /// its channels either acts as: the cookies are the sign-in's.
    pub fn same_login(&self, other: &Self) -> bool {
        self.login == other.login
    }

    async fn post(&self, http: &reqwest::Client, origin: &str, endpoint: &str, client: (&str, &str, &str), body: Value) -> anyhow::Result<Value> {
        let (number, version, ua) = client;
        let req = http
            .post(format!("{origin}/youtubei/v1/{endpoint}?prettyPrint=false"))
            .header("User-Agent", ua)
            .header("X-YouTube-Client-Name", number)
            .header("X-YouTube-Client-Version", version)
            .header("Origin", origin)
            .header("X-Origin", origin);
        let resp = self
            .sign(req, origin)?
            // The Premium check's browse page is about 1 MB, slow through Tor.
            .timeout(std::time::Duration::from_secs(10))
            .json(&body)
            .send()
            .await?;
        self.note_replaced(resp.headers());
        Ok(resp.error_for_status()?.json().await?)
    }

    /// Upload an audio file to the account's library, like "Upload music" on
    /// music.youtube.com.
    pub async fn upload(&self, http: &reqwest::Client, path: &Path) -> anyhow::Result<()> {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let p = path.to_owned();
        let bytes = tokio::task::spawn_blocking(move || std::fs::read(p)).await??;
        anyhow::ensure!(bytes.len() <= 300 * 1024 * 1024, "{name} is larger than 300 MB");
        let start = format!("https://upload.youtube.com/upload/usermusic/http?authuser={}", self.session_index);
        self.resumable(http, &start, "https://music.youtube.com/", format!("filename={name}"), bytes, 600).await?;
        Ok(())
    }

    /// Upload a picture as a playlist's cover, as the pencil on its artwork does on
    /// music.youtube.com: the id of the uploaded image, for `ytm::set_playlist_cover`.
    pub async fn upload_playlist_cover(&self, http: &reqwest::Client, playlist_id: &str, jpeg: Vec<u8>) -> anyhow::Result<String> {
        let referer = format!("https://music.youtube.com/playlist?list={playlist_id}");
        let done = self.resumable(http, "https://music.youtube.com/playlist_image_upload/playlist_custom_thumbnail", &referer, String::new(), jpeg, 60).await?;
        let answer: Value = done.json().await?;
        answer["encryptedBlobId"].as_str().map(str::to_owned).ok_or_else(|| anyhow::anyhow!("YouTube Music didn't take the picture"))
    }

    /// A resumable upload, started at `start` and then sent in one go, with the web
    /// client's headers and the visitor ID on both requests. The finishing response.
    async fn resumable(&self, http: &reqwest::Client, start: &str, referer: &str, start_body: String, bytes: Vec<u8>, send_secs: u64) -> anyhow::Result<reqwest::Response> {
        const ORIGIN: &str = "https://music.youtube.com";
        let req = |url: &str| -> anyhow::Result<reqwest::RequestBuilder> {
            let mut req = http
                .post(url)
                .header("User-Agent", UA)
                .header("Origin", ORIGIN)
                .header("X-Origin", ORIGIN)
                .header("Referer", referer)
                .header("X-YouTube-Client-Name", "67")
                .header("X-YouTube-Client-Version", VERSION)
                .header("Content-Type", "application/x-www-form-urlencoded;charset=utf-8")
                .header("X-Goog-Upload-Protocol", "resumable")
                .header("X-Goog-Upload-Header-Content-Length", bytes.len().to_string());
            if let Some(v) = &self.visitor_data {
                req = req.header("X-Goog-Visitor-Id", v);
            }
            self.sign(req, ORIGIN)
        };
        // Said outright: an empty body goes without a length, which Google refuses (411).
        let start = req(start)?.header("X-Goog-Upload-Command", "start").header(reqwest::header::CONTENT_LENGTH, start_body.len());
        let started = checked(start.body(start_body).timeout(std::time::Duration::from_secs(20)).send().await?).await?;
        let url = started
            .headers()
            .get("X-Goog-Upload-URL")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| anyhow::anyhow!("YouTube Music didn't accept the upload"))?
            .to_owned();
        let send = req(&url)?.header("X-Goog-Upload-Command", "upload, finalize").header("X-Goog-Upload-Offset", "0").body(bytes);
        checked(send.timeout(std::time::Duration::from_secs(send_secs)).send().await?).await
    }

    /// Whether the account has Premium, and which check said so: YouTube's top bar logo
    /// (YouTube Premium), or YouTube Music's account menu (YouTube Music Premium, which
    /// the logo doesn't show). Either one saying so is enough. The logo's no stands when
    /// the account menu can't be read, as it did before that check; an error only counts
    /// when the logo's check failed and the menu didn't say yes.
    pub async fn premium(&self, http: &reqwest::Client) -> anyhow::Result<Option<PremiumFrom>> {
        let (youtube, music) = tokio::join!(self.is_premium(http), self.has_music_premium(http));
        match (youtube, music) {
            (Ok(true), _) => Ok(Some(PremiumFrom::YouTube)),
            (_, Ok(true)) => Ok(Some(PremiumFrom::Music)),
            (Ok(false), Ok(false)) => Ok(None),
            (Ok(false), Err(music)) => {
                // Half an answer: it's asked again, instead of taking its Premium away.
                Err(music)
            }
            (Err(e), Ok(false)) => Err(e),
            (Err(youtube), Err(music)) => {
                log::warn!("YouTube Music Premium check failed too: {music:#}");
                Err(if music.is::<crate::ytmapi::NotSignedIn>() { music } else { youtube })
            }
        }
    }

    #[cfg(test)]
    pub fn worn(&self) -> Vec<(&'static str, Self)> {
        let cut = |gone: &dyn Fn(&str) -> bool| Self {
            cookie: self.cookie.split("; ").filter(|kv| !gone(kv.split('=').next().unwrap_or(""))).collect::<Vec<_>>().join("; "),
            ..self.clone()
        };
        let spoilt = |names: &[&str]| Self {
            cookie: self.cookie.split("; ").map(|kv| match kv.split_once('=') {
                Some((k, v)) if names.iter().any(|n| k.ends_with(n)) => format!("{k}={}", v.chars().rev().collect::<String>()),
                _ => kv.to_owned(),
            }).collect::<Vec<_>>().join("; "),
            ..self.clone()
        };
        vec![
            ("whole", self.clone()),
            ("own channel", self.on_channel(None)),
            ("no TS", cut(&|k| k.ends_with("PSIDTS"))),
            ("no TS nor CC", cut(&|k| k.ends_with("PSIDTS") || k.ends_with("SIDCC"))),
            ("spoilt TS", spoilt(&["PSIDTS"])),
            ("spoilt SID", spoilt(&["PSID", "SID"])),
        ]
    }
    #[cfg(test)]
    pub async fn hears(&self, http: &reqwest::Client) -> String {
        let logged = |v: &Value| v["responseContext"]["serviceTrackingParams"].as_array().into_iter().flatten().flat_map(|s| s["params"].as_array().into_iter().flatten()).filter(|p| p["key"] == "logged_in").map(|p| p["value"].to_string()).collect::<Vec<_>>().join(",");
        let ctx = |n: &str, v: &str| json!({"client": {"clientName": n, "clientVersion": v, "hl": ENGLISH.hl, "gl": ENGLISH.gl}});
        let menu = self.post(http, "https://music.youtube.com", "account/account_menu", ("67", VERSION, UA), json!({"context": ctx("WEB_REMIX", VERSION)})).await;
        let menu = match menu {
            Ok(m) => format!("logged {} header {} icons {:?}", logged(&m), m.to_string().contains("activeAccountHeaderRenderer"), m.to_string().split("\"iconType\":\"").skip(1).filter_map(|p| p.split('"').next().map(str::to_owned)).collect::<Vec<_>>()),
            Err(e) => format!("failed {}", e.to_string().chars().take(90).collect::<String>()),
        };
        let web = self.post(http, "https://www.youtube.com", "browse", ("1", "2.20260708.00.00", UA), json!({"context": ctx("WEB", "2.20260708.00.00"), "browseId": "FEwhat_to_watch"})).await;
        let web = match web {
            Ok(w) => format!("logged {} logo {}", logged(&w), w["topbar"]["desktopTopbarRenderer"]["logo"]["topbarLogoRenderer"]["iconImage"]["iconType"]),
            Err(e) => format!("failed {}", e.to_string().chars().take(90).collect::<String>()),
        };
        format!("channel {} index {} | MENU {menu} | WEB {web} | says {:?}", self.page_id.is_some(), self.session_index, self.premium(http).await.map(|p| p.is_some()).map_err(|e| e.to_string().chars().take(80).collect::<String>()))
    }

    /// Whether YouTube hands this account the sound only members get (774 or 141): what its
    /// menus say is only a hint, and some memberships don't show there.
    pub async fn hears_best(&self, http: &reqwest::Client, solver: &Solver) -> anyhow::Result<bool> {
        let player = solver.player(http, Script::Web).await?;
        for id in ["5NV6Rdv1a3I", "fJ9rUzIMcZQ", "dQw4w9WgXcQ"] {
            match self.player(http, id, player.sts).await {
                Ok(resp) => {
                    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
                    if formats.iter().any(|f| matches!(f["itag"].as_u64(), Some(141 | 774))) {
                        return Ok(true);
                    }
                }
                // Not in this country, say: another one tells.
                Err(e) if e.is::<crate::innertube::Refused>() => (),
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }

    /// Whether the account has YouTube Music Premium, from its account menu on
    /// music.youtube.com (`music_premium_in_menu`).
    async fn has_music_premium(&self, http: &reqwest::Client) -> anyhow::Result<bool> {
        let body = json!({"context": {"client": {"clientName": "WEB_REMIX", "clientVersion": VERSION, "hl": ENGLISH.hl, "gl": ENGLISH.gl}}});
        let resp = self.post(http, "https://music.youtube.com", "account/account_menu", ("67", VERSION, UA), body).await?;
        heard_as_the_account(&resp)?;
        music_premium_in_menu(&resp).ok_or_else(|| anyhow::anyhow!("no account menu"))
    }

    /// Whether the account has YouTube Premium, read from the YouTube top bar logo
    /// the way yt-dlp does.
    async fn is_premium(&self, http: &reqwest::Client) -> anyhow::Result<bool> {
        const WEB: &str = "2.20260708.00.00";
        // English: the logo's tooltip is matched as English text below.
        let body = json!({"context": {"client": {"clientName": "WEB", "clientVersion": WEB, "hl": ENGLISH.hl, "gl": ENGLISH.gl}}, "browseId": "FEwhat_to_watch"});
        let resp = self.post(http, "https://www.youtube.com", "browse", ("1", WEB, UA), body).await?;
        heard_as_the_account(&resp)?;
        let logo = &resp["topbar"]["desktopTopbarRenderer"]["logo"]["topbarLogoRenderer"];
        Ok(logo["iconImage"]["iconType"] == "YOUTUBE_PREMIUM_LOGO"
            || logo["tooltipText"].to_string().to_lowercase().contains("premium"))
    }

    /// The web player's answer for `video_id`, if it's playable. `sts`: the player
    /// script's signature timestamp, see [`player_body`].
    async fn player(&self, http: &reqwest::Client, video_id: &str, sts: u32) -> anyhow::Result<Value> {
        let resp = self.post(http, "https://music.youtube.com", "player", ("67", VERSION, UA), player_body(video_id, sts)).await?;
        let status = &resp["playabilityStatus"];
        if status["status"] != "OK" {
            return Err(crate::innertube::Refused {
                status: status["status"].as_str().unwrap_or("UNPLAYABLE").to_owned(),
                reason: status["reason"].as_str().unwrap_or("no reason given").to_owned(),
            }
            .into());
        }
        Ok(resp)
    }

    /// The episode's file when `video_id` is from a podcast added by RSS, `None` for
    /// anything YouTube hosts. Needs no Premium, and nothing solved: only the player
    /// script's signature timestamp, which the web player wants even for a feed's file.
    /// The first lookup after a new player version waits while `solver` prepares it
    /// (~5 s, once for each version); that's bounded by the download's read timeout and
    /// the solver's own time limit, and a failure isn't retried for 10 minutes.
    pub async fn feed(&self, http: &reqwest::Client, solver: &Solver, video_id: &str) -> anyhow::Result<Option<Feed>> {
        let player = solver.player(http, Script::Web).await?;
        feed_of(&self.player(http, video_id, player.sts).await?)
    }

    /// The stream `pick_format` takes for `want`.
    pub async fn audio_stream(&self, http: &reqwest::Client, solver: &Solver, video_id: &str, want: Want) -> anyhow::Result<Audio> {
        let player = solver.player(http, Script::Web).await?;
        let resp = self.player(http, video_id, player.sts).await?;
        if let Some(feed) = feed_of(&resp)? {
            return Ok(Audio::Feed(feed));
        }
        let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
        let f = pick_format(formats, want).ok_or_else(|| anyhow::anyhow!("no audio stream in web player response"))?;
        log::info!("web music: {video_id} itag {} ({} kbps)", f["itag"], f["bitrate"].as_u64().unwrap_or(0) / 1000);
        Ok(Audio::YouTube(solved(solver, &player, &resp, f).await?))
    }
}

/// The stream of `resp`'s format `f`, the challenges on its URL solved with `player`, the
/// one `resp` was asked for with.
pub async fn solved(solver: &Solver, player: &Player, resp: &Value, f: &Value) -> anyhow::Result<Stream> {
    let size = f["contentLength"].as_str().and_then(|s| s.parse().ok()).ok_or_else(|| anyhow::anyhow!("unknown stream size"))?;
    let duration_ms = f["approxDurationMs"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0);
    let loudness_db = crate::innertube::loudness(resp, f);

    // Either a plain URL, or `signatureCipher` = s=<challenge>&sp=<param>&url=<url>.
    let (raw, cipher) = match f["url"].as_str() {
        Some(u) => (u.to_owned(), None),
        None => {
            let c = f["signatureCipher"].as_str().ok_or_else(|| anyhow::anyhow!("format has no URL"))?;
            let q: Vec<(String, String)> = Url::parse(&format!("http://x/?{c}"))?.query_pairs().into_owned().collect();
            let get = |k: &str| q.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
            let url = get("url").ok_or_else(|| anyhow::anyhow!("cipher has no url"))?;
            let s = get("s").ok_or_else(|| anyhow::anyhow!("cipher has no signature"))?;
            (url, Some((s, get("sp").unwrap_or_else(|| "signature".into()))))
        }
    };
    let mut url = Url::parse(&raw)?;
    let mut pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let n = pairs.iter().find(|(k, _)| k == "n").map(|(_, v)| v.clone());
    let (n_out, sig_out) = solver.solve(player, n, cipher.as_ref().map(|(s, _)| s.clone())).await?;
    if let Some(n) = n_out {
        pairs.iter_mut().filter(|(k, _)| k == "n").for_each(|(_, v)| *v = n.clone());
    }
    if let (Some(sig), Some((_, sp))) = (sig_out, cipher) {
        pairs.push((sp, sig));
    }
    url.query_pairs_mut().clear().extend_pairs(pairs);
    let (itag, bitrate) = (f["itag"].as_u64().unwrap_or(0) as u32, crate::innertube::bitrate(f));
    Ok(Stream { url: url.into(), size, duration_ms, loudness_db, opus: is_opus(f), itag, bitrate })
}

/// An answer for nobody says nothing of the account: its session is over, not its Premium.
fn heard_as_the_account(answer: &Value) -> Result<(), crate::ytmapi::NotSignedIn> {
    if crate::ytmapi::logged_out(answer) { Err(crate::ytmapi::NotSignedIn) } else { Ok(()) }
}

pub enum Audio {
    YouTube(Stream),
    Feed(Feed),
}

/// An episode of a podcast YouTube Music took from an RSS feed: the feed's own file
/// (usually MP3), on the podcast host's server, which the web player plays as it is.
pub struct Feed {
    /// As the feed gives it, often through a chain of tracking redirects.
    pub url: String,
    pub duration_ms: u64,
}

/// Which check found the account's Premium (`Session::premium`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PremiumFrom {
    /// YouTube Premium: YouTube's top bar shows the Premium logo.
    YouTube,
    /// YouTube Music Premium: YouTube Music's account menu says so.
    Music,
}

/// Whether YouTube Music's account menu (`account/account_menu`) is a member's: signed
/// in, with no "Get Music Premium" entry (icon `UNLIMITED`, browse id `SPunlimited`,
/// `/music_premium`) and with "Paid memberships" (icon `MONETIZATION_ON`, browse id
/// `SPmemberships`, `/paid_memberships`). Matched by ids and icons, never by the
/// translated titles. Both are asked for: a country without Music Premium offers no
/// upgrade either. `None` when `menu` isn't an account menu at all.
fn music_premium_in_menu(menu: &Value) -> Option<bool> {
    fn all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(o) => {
                for (k, v) in o {
                    if k == key {
                        out.push(v);
                    }
                    all(v, key, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|v| all(v, key, out)),
            _ => {}
        }
    }
    let find = |key: &str| {
        let mut out = Vec::new();
        all(menu, key, &mut out);
        out
    };
    if find("multiPageMenuRenderer").is_empty() {
        return None;
    }
    if find("activeAccountHeaderRenderer").is_empty() {
        return Some(false);
    }
    let links = find("compactLinkRenderer");
    let icon = |icon: &str| links.iter().any(|l| l["icon"]["iconType"] == icon);
    let browse = find("browseEndpoint");
    let page = |id: &str, path: &str| {
        browse.iter().any(|b| b["browseId"] == id || b["canonicalBaseUrl"].as_str().is_some_and(|u| u.starts_with(path)))
            || find("url").iter().any(|u| u.as_str().is_some_and(|u| u.contains(path)))
    };
    let upgrade = icon("UNLIMITED") || page("SPunlimited", "/music_premium");
    let member = icon("MONETIZATION_ON") || page("SPmemberships", "/paid_memberships");
    Some(!upgrade && member)
}

/// The web player's request for `video_id`. Without `sts` (the player script's
/// signature timestamp) it answers "UNPLAYABLE: The page needs to be reloaded", for an
/// episode of a podcast added by RSS too.
fn player_body(video_id: &str, sts: u32) -> Value {
    json!({
        // English: why it can't play is matched as English text (`ui::responses`).
        "context": {"client": {"clientName": "WEB_REMIX", "clientVersion": VERSION, "hl": ENGLISH.hl, "gl": ENGLISH.gl}},
        "videoId": video_id,
        "playbackContext": {"contentPlaybackContext": {"html5Preference": "HTML5_PREF_WANTS", "signatureTimestamp": sts}},
        "contentCheckOk": true,
        "racyCheckOk": true,
    })
}

/// The web player's `isExternallyHostedPodcast`: its one progressive format is the
/// feed's file, without challenges to solve (base.js plays its URL unchanged).
fn feed_of(resp: &Value) -> anyhow::Result<Option<Feed>> {
    if resp["videoDetails"]["isExternallyHostedPodcast"] != true {
        return Ok(None);
    }
    let f = &resp["streamingData"]["formats"][0];
    let url = f["url"].as_str().ok_or_else(|| anyhow::anyhow!("RSS episode without a file URL"))?;
    let duration_ms = f["approxDurationMs"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .or_else(|| resp["videoDetails"]["lengthSeconds"].as_str().and_then(|s| s.parse::<u64>().ok()).map(|s| s * 1000))
        .unwrap_or(0);
    Ok(Some(Feed { url: url.to_owned(), duration_ms }))
}

/// The audio format to play, best first. Premium has 774 (Opus, ~256 kbps) and 141
/// (AAC-LC, ~256 kbps); 251 and 140 are the ~128 kbps pair. Opus sounds better at the
/// same bitrate, but 256 kbps of either beats 128 of the other, to play. A download
/// takes the format it's saved in first: AAC only for an .m4a, Opus first for an .opus.
pub fn pick_format(formats: &[Value], want: Want) -> Option<&Value> {
    let itags: &[u64] = match want {
        Want::Play => &[774, 141, 251, 140, 139],
        Want::Aac => &[141, 140, 139],
        Want::Opus => &[774, 251, 141, 140, 139],
        Want::Light => &[249, 250, 251, 140],
    };
    itags.iter().find_map(|itag| crate::innertube::audio_format(formats, *itag))
}

/// Opus in WebM, the format the Opus decoder reads.
fn is_opus(format: &Value) -> bool {
    format["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/webm") && m.contains("opus"))
}

