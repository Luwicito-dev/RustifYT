use crate::auth::AuthSession;
use crate::error::SpotifyError;
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use reqwest::Method;
use serde_json::Value;
use rustify_proto::USER_AGENT as SPOTIFY_UA;

pub const SPOTIFY_DESKTOP_VERSION: &str = rustify_proto::DESKTOP_VERSION;
pub const SPOTIFY_USER_AGENT: &str = SPOTIFY_UA;

static LANGUAGE: std::sync::RwLock<&str> = std::sync::RwLock::new("en");
/// The language Spotify writes its titles and descriptions in.
pub fn set_language(code: &'static str) {
    if let Ok(mut l) = LANGUAGE.write() {
        *l = code;
    }
}
fn language() -> &'static str {
    LANGUAGE.read().map_or("en", |l| *l)
}

/// Thin authenticated HTTP client for Spotify spclient / api-partner.
///
/// Can be built either from a static token (`ApiClient::new`) or from a shared
/// auto-refreshing [`AuthSession`] (`ApiClient::from_session`). With a session,
/// requests refresh near expiry and transparently retry once on HTTP 401.
#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    token: String,
    session: Option<AuthSession>,
}

impl ApiClient {
    pub fn new(token: &str) -> Self {
        Self {
            http: build_http(),
            token: token.to_string(),
            session: None,
        }
    }

    pub fn from_session(session: &AuthSession) -> Self {
        Self {
            http: build_http(),
            token: String::new(),
            session: Some(session.clone()),
        }
    }

    async fn bearer(&self) -> Result<String, SpotifyError> {
        if let Some(session) = &self.session {
            return session.token().await;
        }
        if self.token.is_empty() {
            return Err(SpotifyError::MissingToken);
        }
        Ok(self.token.clone())
    }

    async fn send_auth<F>(&self, build: F) -> Result<reqwest::Response, SpotifyError>
    where
        F: Fn(&str) -> reqwest::RequestBuilder,
    {
        let token = self.bearer().await?;
        let resp = build(&token).send().await?;
        if resp.status().as_u16() == 401 {
            if let Some(session) = &self.session {
                if let Ok(new_token) = session.refresh_after_unauthorized(&token).await {
                    if new_token != token {
                        return Ok(build(&new_token).send().await?);
                    }
                }
            }
        }
        Ok(resp)
    }

    /// Forces a fresh access token from the backing session. Used when a
    /// PlayPlay license call returns 403 for every format, which can happen
    /// when an access token was invalidated by another Spotify process.
    pub async fn force_refresh(&self) -> bool {
        match &self.session {
            Some(session) => session.refresh().await.is_ok(),
            None => false,
        }
    }

    pub async fn get_json(&self, url: &str) -> Result<Value, SpotifyError> {
        let resp = self
            .send_auth(|token| {
                self.http
                    .get(url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(ACCEPT, "application/json")
                    .header(USER_AGENT, SPOTIFY_UA)
                    .header("App-Platform", "Win32")
                    .header(ACCEPT_LANGUAGE, language())
                    .header("Spotify-App-Version", SPOTIFY_DESKTOP_VERSION)
            })
            .await?;
        decode_json(resp).await
    }

    pub async fn get_bytes(&self, url: &str, accept: &str) -> Result<Vec<u8>, SpotifyError> {
        self.get_with_headers(url, &[("Accept", accept)]).await
    }

    pub async fn get_with_headers(&self, url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, SpotifyError> {
        let resp = self
            .send_auth(|token| {
                let mut req = self.http
                    .get(url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(USER_AGENT, SPOTIFY_UA)
                    .header("App-Platform", "Win32")
                    .header(ACCEPT_LANGUAGE, language())
                    .header("Spotify-App-Version", SPOTIFY_DESKTOP_VERSION);
                for (key, value) in headers {
                    req = req.header(*key, *value);
                }
                req
            })
            .await?;
        decode_bytes(resp).await
    }

    pub async fn post_json(&self, url: &str, body: &Value) -> Result<Value, SpotifyError> {
        let resp = self
            .send_auth(|token| {
                self.http
                    .request(Method::POST, url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(ACCEPT, "application/json")
                    .header(CONTENT_TYPE, "application/json")
                    .header(USER_AGENT, SPOTIFY_UA)
                    .header("App-Platform", "Win32")
                    .header(ACCEPT_LANGUAGE, language())
                    .header("Spotify-App-Version", SPOTIFY_DESKTOP_VERSION)
                    .json(body)
            })
            .await?;
        decode_json(resp).await
    }

    /// Authenticated POST with raw bytes and caller-provided headers. A
    /// `User-Agent` in `headers` overrides the default desktop UA.
    pub async fn post_bytes_with_headers(
        &self,
        url: &str,
        body: Vec<u8>,
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, SpotifyError> {
        let has_ua = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
        let body = std::sync::Arc::new(body);
        let resp = self
            .send_auth(|token| {
                let mut req = self
                    .http
                    .request(Method::POST, url)
                    .header(AUTHORIZATION, format!("Bearer {token}"));
                for (k, v) in headers {
                    req = req.header(*k, *v);
                }
                if !has_ua {
                    req = req.header(USER_AGENT, SPOTIFY_UA);
                }
                req.body((*body).clone())
            })
            .await?;
        decode_bytes(resp).await
    }

    /// Unauthenticated GET with caller-provided headers (e.g. CDN audio).
    pub async fn get_public_bytes(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, SpotifyError> {
        let has_ua = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
        let mut req = self.http.request(Method::GET, url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        if !has_ua {
            req = req.header(USER_AGENT, SPOTIFY_UA);
        }
        let resp = req.send().await?;
        decode_bytes(resp).await
    }
}

/// The longest a sign-in request waits: a network that swallows everything (a hotel's page,
/// a dead router) would otherwise hold the program forever.
pub(crate) const PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

fn build_http() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(SPOTIFY_UA)
        .connect_timeout(std::time::Duration::from_secs(15))
        // Between one piece and the next, so a long download can take what it needs.
        .read_timeout(std::time::Duration::from_secs(30))
        // A song lasts longer than the usual minute and a half: the next one finds the line
        // still open instead of opening another. One that died is noticed at once.
        .pool_idle_timeout(std::time::Duration::from_secs(600))
        .http2_keep_alive_interval(std::time::Duration::from_secs(40))
        .http2_keep_alive_timeout(std::time::Duration::from_secs(8))
        .http2_keep_alive_while_idle(!cfg!(target_os = "android"))
        .build()
        .expect("build reqwest client")
}

async fn decode_json(resp: reqwest::Response) -> Result<Value, SpotifyError> {
    let bytes = decode_bytes(resp).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// The seconds Spotify asked to wait the last time it was asked too much, 0 if it didn't say.
pub(crate) static TOLD_TO_WAIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

async fn decode_bytes(resp: reqwest::Response) -> Result<Vec<u8>, SpotifyError> {
    let status = resp.status().as_u16();
    if status == 429 {
        let said = resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok());
        TOLD_TO_WAIT.store(said.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
    }
    let bytes = resp.bytes().await?;
    if !(200..300).contains(&status) {
        let body = String::from_utf8_lossy(&bytes).to_string();
        return Err(SpotifyError::Status { status, body });
    }
    Ok(bytes.to_vec())
}
