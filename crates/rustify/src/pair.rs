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
    Ok(true)
}

/// The phone's part. `None`: that wasn't the code.
fn fetch(at: SocketAddr, code: &str) -> io::Result<Option<Vec<u8>>> {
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
    Ok(open_with(&key, 2, &sealed))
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
                Ok(true) => return set(turn, State::Said("Listo: tu celular ya tiene tus cosas.")),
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

/// Where the computer is: by calling out to the network, or the address that was written.
fn find(address: &str) -> Option<SocketAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.set_broadcast(true).ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(700))).ok()?;
    let to: Ipv4Addr = match address.trim() {
        "" => Ipv4Addr::BROADCAST,
        a => a.parse().ok().filter(|a: &Ipv4Addr| a.is_private())?,
    };
    for _ in 0..4 {
        socket.send_to(ASK, (to, PORT)).ok()?;
        let mut port = [0; 2];
        if let Ok((2, from)) = socket.recv_from(&mut port) {
            return Some(SocketAddr::new(from.ip(), u16::from_be_bytes(port)));
        }
    }
    None
}

/// The address of this computer in its own network. Nothing is sent to find it out.
fn own_address() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.168.0.1:9").and_then(|_| s.local_addr()))
        .map(|a| a.ip().to_string())
        .unwrap_or_default()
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
        let bundle = Bundle { youtube: rustify_youtube::engine().export_account(), lists: read_lists(), styles, update_key: updater::key() };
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
        std::thread::spawn(move || {
            let came = match find(&address) {
                None => State::Said("No encuentro tu PC. Usa el mismo wifi, o escribe la dirección que muestra."),
                Some(at) => match fetch(at, &code) {
                    Ok(Some(bytes)) => serde_json::from_slice(&bytes).map_or(State::Said("Lo que llegó no se entiende. Actualiza las dos apps."), |b| State::Came(Box::new(b))),
                    Ok(None) => State::Said("Ese no es el código."),
                    Err(_) => State::Said("Se cortó la conexión. Inténtalo otra vez."),
                },
            };
            set(turn, came);
        });
    }

    fn pair_keep(&mut self, b: Bundle) {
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
        for r in [Route::library(), Route::Mixes] {
            if self.pages.contains_key(&r) {
                self.reload(r);
            }
        }
        self.save();
        let turn = TURN.load(SeqCst);
        set(turn, State::Said(if account { "Listo: llegaron tu cuenta de YouTube, tus playlists y tus estilos." } else { "Listo: llegaron tus playlists y tus estilos." }));
    }

    /// Its part of the settings.
    pub fn pair_settings(&mut self, ui: &mut Ui) {
        let phone = cfg!(target_os = "android");
        heading(ui, if phone { "Traer mis cosas de la PC" } else { "Pasar mis cosas al celular" });
        let mut came = None;
        let (mut again, mut close, mut editing) = (false, false, false);
        {
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*state, State::Came(_)) {
                if let State::Came(b) = std::mem::take(&mut *state) {
                    came = Some(*b);
                }
            }
            match &*state {
                State::Showing { code, at, since } => {
                    para(ui, "En el celular abre Ajustes, «Traer mis cosas de la PC», y escribe este código. Los dos en el mismo wifi.");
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
                    ui.ctx.request_repaint_after(Duration::from_secs(1));
                }
                State::Looking => {
                    para(ui, "Buscando tu PC…");
                    ui.ctx.request_repaint_after(Duration::from_millis(200));
                }
                other => {
                    if let State::Said(s) = other {
                        para(ui, s);
                    }
                    if phone {
                        para(ui, "En la PC abre Ajustes y pulsa «Vincular el celular». Spotify se conecta aquí con su propio código.");
                        let mut typed = TYPED.lock().unwrap_or_else(|e| e.into_inner());
                        let a = row(ui, 46.);
                        ui.in_rect("pair-code", a, |ui| editing |= ui.add(TextEdit::new(&mut typed.0).hint("Código de 8 números").width(a.width())).focused);
                        let a = row(ui, 46.);
                        ui.in_rect("pair-at", a, |ui| editing |= ui.add(TextEdit::new(&mut typed.1).hint("Dirección de la PC (solo si no la encuentra)").width(a.width())).focused);
                        let a = row(ui, 44.);
                        again = pill(ui, "pair-go", a, "Traer mis cosas", Some(Icon::Download), true);
                    } else {
                        para(ui, "Lleva tu cuenta de YouTube, tus playlists mixtas y tus estilos, directo por tu wifi.");
                        let a = row(ui, 44.);
                        again = pill(ui, "pair-go", a, "Vincular el celular", Some(Icon::Connect), false);
                    }
                }
            }
        }
        self.v.editing |= editing;
        if close {
            TURN.fetch_add(1, SeqCst);
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State::Closed;
        }
        if again {
            if phone {
                self.pair_fetch();
            } else {
                self.pair_show();
            }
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
        let got = fetch(at, typed).unwrap();
        (got, pc.join().unwrap())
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
        let made = Bundle { youtube: None, lists: vec![("abc0-1.json".into(), 1, r#"{"name":"Prueba de vinculo","created":1,"songs":[]}"#.into())], styles: Vec::new(), update_key: None };
        let turn = TURN.fetch_add(1, SeqCst) + 1;
        wait(turn, "24681357".into(), listener, Some(calls), serde_json::to_vec(&made).unwrap());
        let state = STATE.lock().unwrap();
        assert!(matches!(&*state, State::Said(s) if s.starts_with("Listo")));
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
