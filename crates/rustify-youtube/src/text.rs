//! The engine's few messages, in the language the app is shown in.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static SPANISH: AtomicBool = AtomicBool::new(false);

/// Which language errors and window titles come in: Spanish, or else English.
pub fn set_spanish(on: bool) {
    SPANISH.store(on, Relaxed);
}

pub fn spanish() -> bool {
    SPANISH.load(Relaxed)
}

/// A message by Aeri's id.
pub fn text(id: &str) -> &'static str {
    let (en, es) = match id {
        "backend-channel-account-changed" => ("The account changed meanwhile; pick the channel again", "La cuenta cambió mientras tanto; elige el canal otra vez"),
        "backend-channel-not-saved" => ("Couldn't save the channel choice", "No se pudo guardar la elección de canal"),
        "backend-cookie-no-sapisid" => ("These cookies aren't from a signed-in session; sign in again", "Esas cookies no son de una sesión iniciada; vuelve a iniciar sesión"),
        "backend-http-status" => ("YouTube Music returned HTTP {status}", "YouTube Music devolvió HTTP {status}"),
        "backend-http-status-message" => ("YouTube Music returned HTTP {status}: {message}", "YouTube Music devolvió HTTP {status}: {message}"),
        "backend-region" | "backend-proxy-region" => ("YouTube Music isn't available in the country this connection comes from", "YouTube Music no está disponible en el país de esta conexión"),
        "backend-signed-out" => ("YouTube Music signed this session out; sign in again", "YouTube Music cerró esta sesión; vuelve a iniciar sesión"),
        "backend-bot-check" => ("Google is asking this connection to prove it isn't a bot. Try again later or from another network", "Google pide comprobar que esta conexión no es un robot. Prueba más tarde o desde otra red"),
        "login-youtube" => ("Sign in to YouTube Music", "Iniciar sesión en YouTube Music"),
        "login-menu-edit" => ("Edit", "Edición"),
        "nav-from-library" => ("From your library", "De tu biblioteca"),
        "sign-in-to-play" => ("Sign in to YouTube to play this song", "Inicia sesión en YouTube para reproducir esta canción"),
        "needs-premium" => ("YouTube only plays this song for Premium accounts", "YouTube solo reproduce esta canción con una cuenta Premium"),
        _ => ("YouTube Music error", "Error de YouTube Music"),
    };
    if spanish() { es } else { en }
}

pub fn format(id: &str, args: &[(&str, String)]) -> String {
    args.iter().fold(text(id).to_owned(), |s, (k, v)| s.replace(&format!("{{{k}}}"), v))
}

#[macro_export]
#[doc(hidden)]
macro_rules! tr {
    ($id:literal) => { $crate::text::text($id) };
    ($id:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::text::format($id, &[$((stringify!($name), ($value).to_string())),+])
    };
}
