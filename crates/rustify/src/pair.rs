//! Takes what's set up on the computer to the phone, through the home network: the YouTube
//! account, the mixed playlists and the styles. Nothing goes through anybody's server.
//!
//! The code on the screen is the only secret. Both sides make a key from it with SPAKE2, so
//! whoever listens to the network can't try codes against what was said, and whoever tries to
//! guess it gets three goes before it's thrown away.
use super::*;
use chacha20poly1305::{aead::Aead, ChaCha20Poly1305, KeyInit, Nonce};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PORT: u16 = 47813;
const ASK: &[u8] = b"RustifYT?";
const HELLO: &[u8] = b"RustifYT pair 1";
const OPEN_FOR: Duration = Duration::from_secs(180);
const TRIES: u32 = 3;
const BIG: usize = 16 << 20;

/// What goes across.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Bundle {
    youtube: Option<String>,
    /// Name of the file, when it was last changed, and what it holds.
    lists: Vec<(String, u64, String)>,
    styles: Vec<(String, style::Style)>,
    /// The key that opens the updates, so it isn't typed twice.
    #[serde(default)]
    update_key: Option<String>,
    /// The computer is in Spotify: the phone asks for its own way in, and it's said yes there.
    spotify: bool,
    /// The best loved, the likes kept here, what the magic shuffle learned and what was heard.
    loved: Vec<String>,
    likes: Vec<Track>,
    taste: Option<String>,
    heard: Option<String>,
    /// The covers that were put on the mixed playlists: file name and picture.
    photos: Vec<(String, String)>,
}

/// The page of Spotify where the computer says yes to the phone, when it was asked to.
static PAGE: Mutex<Option<String>> = Mutex::new(None);
/// The phone got into Spotify: the app starts again with that account.
static SPOTIFY_IN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn spotify_came() -> bool {
    SPOTIFY_IN.swap(false, SeqCst)
}

/// Nothing else is opened because a phone says so.
fn spotify_page(url: &str) -> bool {
    ["https://spotify.com/", "https://www.spotify.com/", "https://accounts.spotify.com/"].iter().any(|p| url.starts_with(p)) && url.len() < 400 && !url.contains(char::is_whitespace)
}

/// Waits for the yes that was given on the computer and keeps the session.
async fn enter_spotify(d: rustify_core::login::DeviceCode) {
    use rustify_core::login;
    let end = Instant::now() + Duration::from_secs(d.expires_in.min(900));
    while Instant::now() < end {
        tokio::time::sleep(Duration::from_secs(d.interval.clamp(1, 60))).await;
        match login::poll_device_token(&d.device_code).await {
            Ok(login::DevicePoll::Pending) => (),
            Ok(login::DevicePoll::Approved(mut session)) => {
                session.username = login::fetch_current_username(&session.access_token).await;
                if login::save_stored_session(&session).is_ok() {
                    SPOTIFY_IN.store(true, SeqCst);
                    #[cfg(target_os = "android")]
                    rust_glass::app::wake();
                }
                return;
            }
            _ => return,
        }
    }
}

#[derive(Default)]
enum State {
    #[default]
    Closed,
    /// The computer shows its code.
    Showing { code: String, at: String, since: Instant },
    /// The phone looks for it.
    Looking,
    Came(Box<Bundle>),
    Said(&'static str),
}
static STATE: Mutex<State> = Mutex::new(State::Closed);
/// Which opening is the good one: an older one that's still around leaves when it isn't it.
static TURN: AtomicU32 = AtomicU32::new(0);
/// What's being written on the phone: the code, and the address when it can't be found.
static TYPED: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

fn set(turn: u32, state: State) {
    if TURN.load(SeqCst) == turn {
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = state;
        #[cfg(target_os = "android")]
        rust_glass::app::wake();
    }
}

fn send(to: &mut TcpStream, what: &[u8]) -> io::Result<()> {
    to.write_all(&(what.len() as u32).to_be_bytes())?;
    to.write_all(what)
}
fn receive(from: &mut TcpStream, most: usize) -> io::Result<Vec<u8>> {
    let mut n = [0; 4];
    from.read_exact(&mut n)?;
    let n = u32::from_be_bytes(n) as usize;
    if n > most {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut out = vec![0; n];
    from.read_exact(&mut out)?;
    Ok(out)
}
/// Each message of a key has its own number: none is ever used twice.
fn lock_with(key: &[u8], number: u8, what: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0; 12];
    nonce[0] = number;
    ChaCha20Poly1305::new_from_slice(key).ok()?.encrypt(Nonce::from_slice(&nonce), what).ok()
}
fn open_with(key: &[u8], number: u8, what: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0; 12];
    nonce[0] = number;
    ChaCha20Poly1305::new_from_slice(key).ok()?.decrypt(Nonce::from_slice(&nonce), what).ok()
}
fn sides() -> (Identity, Identity) {
    (Identity::new(b"phone"), Identity::new(b"computer"))
}

/// The computer's part with one that called. `Ok(false)`: it didn't know the code.
fn serve(mut phone: TcpStream, code: &str, bundle: &[u8]) -> io::Result<bool> {
    phone.set_nonblocking(false)?;
    phone.set_read_timeout(Some(Duration::from_secs(10)))?;
    phone.set_write_timeout(Some(Duration::from_secs(20)))?;
    let (a, b) = sides();
    let (mine, out) = Spake2::<Ed25519Group>::start_b(&Password::new(code.as_bytes()), &a, &b);
    let theirs = receive(&mut phone, 128)?;
    send(&mut phone, &out)?;
    let Ok(key) = mine.finish(&theirs) else { return Ok(false) };
    let proof = receive(&mut phone, 256)?;
    if open_with(&key, 1, &proof).as_deref() != Some(HELLO) {
        return Ok(false);
    }
    let sealed = lock_with(&key, 2, bundle).ok_or(io::ErrorKind::InvalidData)?;
    send(&mut phone, &sealed)?;
    // It may ask for the page of Spotify to be opened here. An older one just leaves.
    let asked = receive(&mut phone, 512).ok().and_then(|m| open_with(&key, 3, &m)).and_then(|b| String::from_utf8(b).ok());
    if let Some(url) = asked.filter(|u| spotify_page(u)) {
        *PAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(url);
    }
    Ok(true)
}

/// What came and the way back, to ask for one thing more.
struct Came {
    bytes: Vec<u8>,
    pc: TcpStream,
    key: Vec<u8>,
}
impl Came {
    fn ask(mut self, page: &str) {
        if let Some(sealed) = lock_with(&self.key, 3, page.as_bytes()) {
            let _ = send(&mut self.pc, &sealed);
        }
    }
}

/// The phone's part. `None`: that wasn't the code.
fn fetch(at: SocketAddr, code: &str) -> io::Result<Option<Came>> {
    let mut pc = TcpStream::connect_timeout(&at, Duration::from_secs(5))?;
    pc.set_read_timeout(Some(Duration::from_secs(20)))?;
    pc.set_write_timeout(Some(Duration::from_secs(10)))?;
    let (a, b) = sides();
    let (mine, out) = Spake2::<Ed25519Group>::start_a(&Password::new(code.as_bytes()), &a, &b);
    send(&mut pc, &out)?;
    let theirs = receive(&mut pc, 128)?;
    let Ok(key) = mine.finish(&theirs) else { return Ok(None) };
    let proof = lock_with(&key, 1, HELLO).ok_or(io::ErrorKind::InvalidData)?;
    send(&mut pc, &proof)?;
    // Hung up on: it wasn't the code.
    let Ok(sealed) = receive(&mut pc, BIG) else { return Ok(None) };
    Ok(open_with(&key, 2, &sealed).map(|bytes| Came { bytes, pc, key }))
}

/// Waits for the phone until it comes, the time is over or it fails too often.
fn wait(turn: u32, code: String, listener: TcpListener, calls: Option<UdpSocket>, bundle: Vec<u8>) {
    let port = listener.local_addr().map_or(0, |a| a.port());
    let since = Instant::now();
    let mut wrong = 0;
    let _ = listener.set_nonblocking(true);
    if let Some(u) = &calls {
        let _ = u.set_nonblocking(true);
    }
    while TURN.load(SeqCst) == turn {
        if since.elapsed() > OPEN_FOR {
            return set(turn, State::Said("El código caducó. Pide otro."));
        }
        let mut heard = [0; 32];
        if let Some(Ok((n, from))) = calls.as_ref().map(|u| u.recv_from(&mut heard)) {
            if &heard[..n] == ASK {
                let _ = calls.as_ref().map(|u| u.send_to(&port.to_be_bytes(), from));
            }
        }
        match listener.accept() {
            Ok((phone, _)) => match serve(phone, &code, &bundle) {
                Ok(true) => return set(turn, State::Said("Listo: el otro equipo ya tiene tus cosas.")),
                Ok(false) => {
                    wrong += 1;
                    if wrong >= TRIES {
                        return set(turn, State::Said("Demasiados códigos equivocados. Pide otro."));
                    }
                }
                Err(_) => {}
            },
            Err(_) => std::thread::sleep(Duration::from_millis(60)),
        }
    }
}

/// What the square code on the screen says: the number and where to ask.
fn link(code: &str, at: &str) -> String {
    format!("rustifyt://pair?c={code}&a={at}")
}

/// The code and the addresses of such a link. Nothing but numbers gets through.
pub fn read_link(text: &str) -> Option<(String, String)> {
    let (code, at) = text.strip_prefix("rustifyt://pair?c=")?.split_once("&a=")?;
    let fine = code.len() == 8 && code.chars().all(|c| c.is_ascii_digit()) && at.len() < 80 && at.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',');
    fine.then(|| (code.into(), at.into()))
}

/// A link that came from outside is waiting for the person's yes.
static OFFERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn offered() -> bool {
    OFFERED.load(SeqCst)
}

/// Where the computer is: by calling out to the network, or the addresses that were given.
fn find(addresses: &str) -> Option<SocketAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.set_broadcast(true).ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(700))).ok()?;
    // Only addresses of the home network.
    let mut to: Vec<Ipv4Addr> = addresses.split(',').filter_map(|a| a.trim().parse().ok()).filter(|a: &Ipv4Addr| a.is_private()).collect();
    if to.is_empty() && !addresses.trim().is_empty() {
        return None;
    }
    to.push(Ipv4Addr::BROADCAST);
    for turn in 0..to.len() * 3 {
        let _ = socket.send_to(ASK, (to[turn % to.len()], PORT));
        let mut port = [0; 2];
        if let Ok((2, from)) = socket.recv_from(&mut port) {
            return Some(SocketAddr::new(from.ip(), u16::from_be_bytes(port)));
        }
    }
    None
}

/// The addresses of this computer in its own networks. Nothing is sent to find them out: only
/// which way each would go is asked. With several cards, the phone tries them all.
fn own_address() -> String {
    let mut found: Vec<String> = Vec::new();
    for way in ["8.8.8.8:9", "192.168.0.1:9", "192.168.1.1:9", "10.0.0.1:9"] {
        let at = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect(way).and_then(|_| s.local_addr()));
        if let Ok(std::net::IpAddr::V4(ip)) = at.map(|a| a.ip()) {
            if ip.is_private() && !found.contains(&ip.to_string()) && found.len() < 3 {
                found.push(ip.to_string());
            }
        }
    }
    found.join(",")
}

/// The square code: black on white with its margin, which is what cameras read best.
fn square_code(ui: &mut Ui, text: &str) {
    let Ok(code) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else { return };
    let whole = row(ui, 236.);
    let side = whole.height().min(whole.width());
    let card = sub(whole, (whole.width() - side) / 2., 0., side, side);
    ui.painter().fill(card, 18., WHITE);
    // A whole number of pixels to each little square, or thin lines show between them.
    let unit = (side / (code.size() + 6) as f32).floor().max(1.);
    let edge = (side - unit * code.size() as f32) / 2.;
    for y in 0..code.size() {
        for x in 0..code.size() {
            if code.get_module(x, y) {
                ui.painter().fill(sub(card, edge + x as f32 * unit, edge + y as f32 * unit, unit, unit), 0., Color::BLACK);
            }
        }
    }
}

fn new_code() -> Option<String> {
    let mut n = [0; 4];
    getrandom::getrandom(&mut n).ok()?;
    Some(format!("{:08}", u32::from_le_bytes(n) % 100_000_000))
}

fn lists_dir() -> std::path::PathBuf {
    rustify_core::user_data::data_dir().join("lists")
}

/// Only the app's own file names: nothing that comes from outside says where it's written.
fn plain(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|n| !n.is_empty() && n.len() <= 80 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn read_lists() -> Vec<(String, u64, String)> {
    let Ok(dir) = std::fs::read_dir(lists_dir()) else { return Vec::new() };
    dir.filter_map(|e| {
        let e = e.ok()?;
        let name = e.file_name().into_string().ok().filter(|n| plain(n))?;
        let when = seconds(e.metadata().ok()?.modified().ok()?);
        Some((name, when, std::fs::read_to_string(e.path()).ok()?))
    })
    .collect()
}

/// A cover's file name, and nothing that goes anywhere else.
fn picture(name: &str) -> bool {
    name.strip_suffix(".jpg").is_some_and(|n| !n.is_empty() && n.len() <= 80 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// The covers those lists name, as many as fit in the parcel.
fn read_photos(dir: &std::path::Path, lists: &[(String, u64, String)]) -> Vec<(String, String)> {
    use base64::Engine;
    let mut room = BIG / 2;
    lists
        .iter()
        .filter_map(|(_, _, held)| {
            let name = serde_json::from_str::<serde_json::Value>(held).ok()?.get("photo")?.as_str()?.to_owned();
            let data = picture(&name).then(|| std::fs::read(dir.join(&name)).ok()).flatten()?;
            let text = base64::engine::general_purpose::STANDARD.encode(data);
            room = room.checked_sub(text.len())?;
            Some((name, text))
        })
        .collect()
}

fn keep_photos(dir: &std::path::Path, photos: &[(String, String)]) {
    use base64::Engine;
    let _ = std::fs::create_dir_all(dir);
    for (name, text) in photos {
        let data = base64::engine::general_purpose::STANDARD.decode(text);
        if let Some(data) = data.ok().filter(|_| picture(name) && !dir.join(name).exists()) {
            let _ = rustify_core::user_data::write_whole(&dir.join(name), &data);
        }
    }
}

/// Keeps the lists that are new, or newer than the ones here. How many.
fn keep_lists(dir: &std::path::Path, lists: &[(String, u64, String)]) -> usize {
    let _ = std::fs::create_dir_all(dir);
    lists
        .iter()
        .filter(|(name, when, held)| {
            let at = dir.join(name);
            let older = std::fs::metadata(&at).and_then(|m| m.modified()).map_or(true, |t| seconds(t) < *when);
            plain(name) && older && rustify_core::user_data::write_whole(&at, held.as_bytes()).is_ok()
        })
        .count()
}

impl Desk {
    /// Shows a code and waits for the phone.
    fn pair_show(&mut self) {
        let turn = TURN.fetch_add(1, SeqCst) + 1;
        let mut styles = self.extra.styles.clone();
        styles.retain(|(n, _)| n != "Mi PC");
        styles.push(("Mi PC".into(), self.extra.style.clone()));
        let data = |name: &str| std::fs::read_to_string(rustify_core::user_data::data_dir().join(name)).ok();
        let lists = read_lists();
        let bundle = Bundle {
            youtube: rustify_youtube::engine().export_account(),
            photos: read_photos(&lists_dir(), &lists),
            lists,
            styles,
            update_key: updater::key(),
            spotify: !self.jobs.guest,
            loved: self.extra.loved.iter().cloned().collect(),
            likes: kept::all(),
            taste: data("taste.json"),
            heard: data("heard.json"),
        };
        let ready = (|| {
            let code = new_code()?;
            let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
            // Without it the phone needs the address written by hand.
            let calls = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT)).ok();
            Some((code, listener, calls, serde_json::to_vec(&bundle).ok()?))
        })();
        let Some((code, listener, calls, bundle)) = ready else {
            return set(turn, State::Said("No se pudo abrir la conexión en este equipo."));
        };
        set(turn, State::Showing { code: code.clone(), at: own_address(), since: Instant::now() });
        std::thread::spawn(move || wait(turn, code, listener, calls, bundle));
    }

    fn pair_fetch(&mut self) {
        let (code, address) = TYPED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let code: String = code.chars().filter(char::is_ascii_digit).collect();
        let turn = TURN.fetch_add(1, SeqCst) + 1;
        if code.len() != 8 {
            return set(turn, State::Said("El código tiene 8 números."));
        }
        set(turn, State::Looking);
        // Without Spotify here, it's asked for in the same go.
        let wants = self.jobs.guest;
        let rt = tokio::runtime::Handle::current();
        std::thread::spawn(move || {
            let came = match find(&address) {
                None => State::Said("No encuentro el otro equipo. Usen la misma red, o escribe la dirección que muestra."),
                Some(at) => match fetch(at, &code) {
                    Ok(Some(came)) => match serde_json::from_slice::<Bundle>(&came.bytes) {
                        Ok(b) => {
                            let login = (wants && b.spotify).then(|| rt.block_on(rustify_core::login::start_device_login(rustify_core::login::DEFAULT_SCOPES)).ok()).flatten();
                            let page = login.as_ref().map(|d| if d.verification_uri_complete.is_empty() { d.verification_uri.clone() } else { d.verification_uri_complete.clone() });
                            came.ask(page.as_deref().unwrap_or_default());
                            set(turn, State::Came(Box::new(b)));
                            if let Some(d) = login {
                                rt.block_on(enter_spotify(d));
                            }
                            return;
                        }
                        Err(_) => State::Said("Lo que llegó no se entiende. Actualiza las dos apps."),
                    },
                    Ok(None) => State::Said("Ese no es el código."),
                    Err(_) => State::Said("Se cortó la conexión. Inténtalo otra vez."),
                },
            };
            set(turn, came);
        });
    }

    /// The square code was read. With our own camera it goes at once; a link from anywhere
    /// else only fills the boxes in, and the person says yes.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn pair_link(&mut self, text: &str, ours: bool) {
        let Some((code, at)) = read_link(text) else { return };
        *TYPED.lock().unwrap_or_else(|e| e.into_inner()) = (code, at);
        self.go(Route::Settings);
        OFFERED.store(true, SeqCst);
        if ours {
            self.pair_fetch();
        }
    }

    fn pair_keep(&mut self, b: Bundle) {
        keep_photos(&lists_dir(), &b.photos);
        keep_lists(&lists_dir(), &b.lists);
        if let Some(key) = &b.update_key {
            updater::keep_key(key);
        }
        for (name, look) in b.styles {
            self.extra.styles.retain(|(n, _)| *n != name);
            self.extra.styles.push((name, look));
        }
        let account = b.youtube.is_some();
        if let Some(account) = b.youtube {
            tokio::spawn(async move { rustify_youtube::engine().import_account(account).await });
        }
        self.extra.loved.extend(b.loved);
        for t in b.likes.iter().rev() {
            let _ = kept::set(t, true);
        }
        let dir = rustify_core::user_data::data_dir();
        let _ = std::fs::create_dir_all(&dir);
        for (name, held) in [("taste.json", &b.taste), ("heard.json", &b.heard)] {
            if let Some(held) = held.as_ref().filter(|h| serde_json::from_str::<serde_json::Value>(h).is_ok()) {
                let _ = rustify_core::user_data::write_whole(&dir.join(name), held.as_bytes());
            }
        }
        self.v.magic.reload();
        self.v.heard.reload();
        for r in [Route::library(), Route::Mixes] {
            if self.pages.contains_key(&r) {
                self.reload(r);
            }
        }
        self.save();
        let turn = TURN.load(SeqCst);
        set(turn, State::Said(if b.spotify && self.jobs.guest {
            "Llegaron tus cosas. Pulsa «Aceptar» en la página de Spotify que se abrió en el otro equipo."
        } else if account {
            "Listo: llegaron tu cuenta de YouTube, tus playlists, tus me encanta y tus estilos."
        } else {
            "Listo: llegaron tus playlists, tus me encanta y tus estilos."
        }));
    }

    /// Its part of the settings.
    pub fn pair_settings(&mut self, ui: &mut Ui) {
        let phone = cfg!(target_os = "android");
        heading(ui, if phone { "Traer mis cosas de la PC" } else { "Vincular otra computadora" });
        if let Some(url) = PAGE.lock().unwrap_or_else(|e| e.into_inner()).take() {
            ui.ctx.host_commands.push(rust_glass::context::HostCommand::OpenUrl(url));
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State::Said("Pulsa «Aceptar» en la página de Spotify y el otro equipo entra solo.");
        }
        let mut came = None;
        let (mut show, mut fetch, mut close, mut editing) = (false, false, false, false);
        {
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*state, State::Came(_)) {
                if let State::Came(b) = std::mem::take(&mut *state) {
                    came = Some(*b);
                }
            }
            match &*state {
                State::Showing { code, at, since } => {
                    para(ui, "En la otra computadora abre Ajustes, pulsa «Traer mis cosas» y escribe estos 8 números. Las dos en la misma red.");
                    let a = row(ui, 62.);
                    center(ui, a, &format!("{} {}", &code[..4], &code[4..]), 40., Weight::Bold, WHITE);
                    if !at.is_empty() {
                        para(ui, &tf("Si no lo encuentra, escribe allí esta dirección: {at}", &[("at", at)]));
                    }
                    para(ui, "Si Windows pregunta, permite el acceso en redes privadas.");
                    let left = OPEN_FOR.saturating_sub(since.elapsed()).as_secs();
                    para(ui, &tf("Caduca en {s} segundos.", &[("s", &left.to_string())]));
                    let a = row(ui, 38.);
                    close = pill(ui, "pair-close", a, tr("Cancel"), None, false);
                    para(ui, "Si es un celular, escanea este código.");
                    square_code(ui, &link(code, at));
                    ui.ctx.request_repaint_after(Duration::from_secs(1));
                }
                State::Looking => {
                    para(ui, "Buscando la otra computadora…");
                    ui.ctx.request_repaint_after(Duration::from_millis(200));
                }
                other => {
                    if let State::Said(s) = other {
                        para(ui, s);
                        // Spotify's yes is given over there: this window looks for it by itself.
                        if self.jobs.guest {
                            ui.ctx.request_repaint_after(Duration::from_millis(500));
                        }
                    }
                    para(ui, "Lleva tu cuenta de YouTube, tus playlists mixtas y tus estilos, directo por tu red.");
                    if !phone {
                        let a = row(ui, 44.);
                        let a = sub(a, 0., 0., a.width().min(420.), a.height());
                        show = pill(ui, "pair-show", a, "Pasar mis cosas a otra computadora", Some(Icon::Connect), false);
                    }
                    para(ui, "Para traerlas aquí, escribe el código que muestra la otra computadora:");
                    let mut typed = TYPED.lock().unwrap_or_else(|e| e.into_inner());
                    #[cfg(target_os = "android")]
                    {
                        let a = row(ui, 48.);
                        if pill(ui, "pair-scan", a, "Escanear el código QR", Some(Icon::Connect), true) {
                            droid::ask("scan", "");
                        }
                    }
                    let a = row(ui, 46.);
                    ui.in_rect("pair-code", a, |ui| editing |= ui.add(TextEdit::new(&mut typed.0).hint("Código de 8 números").width(a.width().min(420.))).focused);
                    let a = row(ui, 46.);
                    ui.in_rect("pair-at", a, |ui| editing |= ui.add(TextEdit::new(&mut typed.1).hint("Dirección del otro equipo (solo si no lo encuentra)").width(a.width().min(420.))).focused);
                    let a = row(ui, 44.);
                        let a = sub(a, 0., 0., a.width().min(420.), a.height());
                    fetch = pill(ui, "pair-go", a, "Traer mis cosas", Some(Icon::Download), true);
                }
            }
        }
        self.v.editing |= editing;
        if show || fetch {
            OFFERED.store(false, SeqCst);
        }
        if close {
            TURN.fetch_add(1, SeqCst);
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State::Closed;
        }
        if show {
            self.pair_show();
        }
        if fetch {
            self.pair_fetch();
        }
        if let Some(b) = came {
            self.pair_keep(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn meet(typed: &str) -> (Option<Vec<u8>>, bool) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let pc = std::thread::spawn(move || serve(listener.accept().unwrap().0, "12345678", b"mine").unwrap_or(false));
        let got = fetch(at, typed).unwrap().map(|came| came.bytes);
        (got, pc.join().unwrap())
    }
    #[test]
    fn the_square_code_is_read_back() {
        let said = link("24681357", "192.168.1.20,10.0.0.5");
        let code = qrcodegen::QrCode::encode_text(&said, qrcodegen::QrCodeEcc::Medium).unwrap();
        let side = (code.size() as usize + 8) * 4;
        let mut seen = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| if code.get_module(x as i32 / 4 - 4, y as i32 / 4 - 4) { 0 } else { 255 });
        let (_, text) = seen.detect_grids()[0].decode().unwrap();
        assert_eq!(read_link(&text), Some(("24681357".into(), "192.168.1.20,10.0.0.5".into())));
        for bad in ["rustifyt://pair?c=1234&a=", "rustifyt://pair?c=24681357&a=evil.example", "https://x", "rustifyt://dj"] {
            assert_eq!(read_link(bad), None, "{bad}");
        }
    }
    #[test]
    fn only_spotifys_pages_are_opened_for_a_phone() {
        assert!(spotify_page("https://spotify.com/pair?code=ABC"));
        for bad in ["http://spotify.com/pair", "https://spotify.com.evil.example/", "file:///c:/x", "https://evil.example/"] {
            assert!(!spotify_page(bad), "{bad}");
        }
    }
    #[test]
    fn only_the_right_code_gets_anything() {
        assert_eq!(meet("12345678"), (Some(b"mine".to_vec()), true));
        assert_eq!(meet("12345679"), (None, false));
    }
    /// Stands for the computer so a phone or an emulator can be tried against it, with made-up things.
    #[test]
    #[ignore]
    fn serve_for_a_phone() {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let calls = UdpSocket::bind(("0.0.0.0", PORT)).unwrap();
        let made = Bundle { lists: vec![("abc0-1.json".into(), 1, r#"{"name":"Prueba de vinculo","created":1,"songs":[]}"#.into())], ..Default::default() };
        let turn = TURN.fetch_add(1, SeqCst) + 1;
        wait(turn, "24681357".into(), listener, Some(calls), serde_json::to_vec(&made).unwrap());
        let state = STATE.lock().unwrap();
        assert!(matches!(&*state, State::Said(s) if s.starts_with("Listo")));
    }
    #[test]
    fn a_list_takes_its_cover_with_it() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(from.path().join("abc-1.jpg"), b"picture").unwrap();
        let lists = [("a.json".to_owned(), 1, r#"{"photo":"abc-1.jpg"}"#.to_owned()), ("b.json".to_owned(), 1, r#"{"photo":"../x.jpg"}"#.to_owned())];
        let photos = read_photos(from.path(), &lists);
        assert_eq!(photos.len(), 1);
        keep_photos(to.path(), &photos);
        assert_eq!(std::fs::read(to.path().join("abc-1.jpg")).unwrap(), b"picture");
    }
    #[test]
    fn nothing_from_outside_chooses_where_it_is_written() {
        for bad in ["../x.json", "a/b.json", "C:\\x.json", ".json", "x.txt"] {
            assert!(!plain(bad), "{bad}");
        }
        assert!(plain("mix-17_a.json"));
        let dir = tempfile::tempdir().unwrap();
        let lists = [("a.json".to_owned(), 5, "one".to_owned()), ("../b.json".to_owned(), 5, "two".to_owned())];
        assert_eq!(keep_lists(dir.path(), &lists), 1);
        // What's newer here stays.
        assert_eq!(keep_lists(dir.path(), &lists), 0);
    }
}
