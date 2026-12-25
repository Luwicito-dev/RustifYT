//! Looking for an option by its name, in Ajustes and in Personalizar alike.
use super::*;
use std::cell::{Cell, RefCell};

/// Every option there is, and where: a tab of Ajustes, or from [`STUDIO`] on, a part of Personalizar.
/// `every_option_is_found` tells when one is missing.
const ALL: &[(&str, usize)] = &[
    ("Unir cada canción con la siguiente", 1),
    ("Como en altavoces (para audífonos)", 1),
    ("Modo noche: sin sobresaltos", 1),
    ("Graves y brillo a volumen bajo", 1),
    ("Sonido mono", 1),
    ("Equilibrio entre oídos", 1),
    ("Atajos desde cualquier programa", 4),
    ("Iniciar RustifYT con Windows", 4),
    ("Botones de la barra de tareas", 4),
    ("Proxy", 4),
    ("Tus cuentas", 107),
    ("Tipo de cristal", 105),
    ("Desenfoque", 105),
    ("Refracción", 105),
    ("Tinte", 105),
    ("Viveza de lo de detrás", 105),
    ("Brillo del borde", 105),
    ("Sombra", 105),
    ("Marco", 105),
    ("Color del marco", 105),
    ("Grosor del marco", 105),
    ("Volume", 0),
    ("Audio output", 0),
    ("Streaming quality", 0),
    ("Escuchar todo en", 0),
    ("Calidad junto a la canción", 0),
    ("Repeat", 1),
    ("Shuffle", 1),
    ("Aleatorio mágico: sugerencias entre tus canciones", 1),
    ("De dónde trae canciones", 1),
    ("Qué busca", 1),
    ("Una sugerencia cada", 1),
    ("Auto-advance", 1),
    ("Saltar silencios largos dentro de las canciones", 1),
    ("Estrella en el mejor momento de la canción", 1),
    ("Vídeo de fondo al ampliar la canción", 1),
    ("Qué vídeo", 1),
    ("Dónde se ve", 1),
    ("Dato junto a cada canción", 2),
    ("Nombre de los botones del reproductor al pasar el cursor", 2),
    ("Reduce motion", 2),
    ("Compact sidebar", 2),
    ("Custom CSS (hot-reload)", 2),
    ("Language", 4),
    ("Frame rate limit", 4),
    ("Abrir la app donde la dejé", 4),
    ("Energy saver · 30 fps", 4),
    ("Ahorro automático con poca batería", 4),
    ("Cuidar los datos móviles", 4),
    ("Mostrar en Spotify lo que suena aquí", 4),
    ("Close to tray", 4),
    ("Media keys", 4),
    ("Spotify Connect (beta)", 4),
    ("Cache limit after restart", 4),
    ("Share listening activity", 5),
    ("Traducción", 3),
    ("Text size", 3),
    ("Color de la letra", 3),
    ("Posición en pantalla completa", 3),
    ("La línea que suena", 3),
    ("Espacio entre líneas", 3),
    ("Movimiento de la letra", 3),
    ("Progressive highlight", 3),
    ("Furigana y romanización (japonés, coreano y chino)", 3),
    ("Mostrar de dónde viene la letra", 3),
    ("El color de la app", 102),
    ("Paletas", 102),
    ("A tu medida", 102),
    ("Color principal", 102),
    ("Segundo color, para degradados y ondas", 102),
    ("Color por color", 102),
    ("Claridad", 102),
    ("Fondo", 103),
    ("Sus colores salen de", 103),
    ("Oscuridad", 103),
    ("Elige la onda", 104),
    ("Hacia dónde mira", 104),
    ("Dónde y cómo de grande", 104),
    ("Cuánto ocupa", 104),
    ("Tamaño de sus formas", 104),
    ("Altura", 104),
    ("Centro", 104),
    ("Movimiento y color", 104),
    ("Reacción a la música", 104),
    ("Velocidad", 104),
    ("Fuerza del color", 104),
    ("Arcoíris", 104),
    ("Solo mientras suena", 104),
    ("Lo que tarda en irse", 104),
    ("Color", 104),
    ("Movimiento más fluido (60 por segundo)", 104),
    ("Sitio", 106),
    ("Forma", 106),
    ("Orden de los botones", 106),
    ("La barra", 106),
    ("Portada", 106),
    ("Cristal en", 106),
    ("Hueco entre piezas", 106),
    ("Qué botones tiene", 106),
    ("Menú", 107),
    ("Ancho", 107),
    ("Cristal en", 107),
    ("Hueco entre piezas", 107),
    ("Compact sidebar", 107),
    ("Cabecera", 107),
    ("Buscador", 107),
    ("Hecha de", 107),
    ("Botones de la ventana", 107),
    ("La ventana de la app", 108),
    ("Esquinas redondas", 108),
    ("Al agrandar la ventana", 108),
    ("Desde qué ancho", 108),
    ("Ventanas flotantes", 108),
    ("Siempre encima de lo demás", 108),
    ("Lo que se ve detrás", 108),
    ("Mini reproductor", 108),
    ("Forma", 108),
    ("Portada del mini", 108),
    ("Dentro de la app", 108),
    ("Cola, letra y demás paneles", 108),
    ("Lado de los paneles", 108),
    ("Diseño", 109),
    ("Cómo se abre", 109),
    ("Tamaño de la portada", 109),
    ("Vídeo de la canción", 109),
    ("Ponerlo cuando lo tenga", 109),
    ("Letra de la canción", 109),
    ("Curva de las esquinas", 110),
    ("Portadas", 110),
    ("Tamaño de las portadas", 110),
    ("Canciones y discos", 110),
    ("Filas de las listas", 110),
    ("Huecos", 110),
    ("Aire entre partes", 110),
    ("Secciones de la página", 110),
    ("Contenido en su propio cristal", 110),
    ("Grosor", 111),
    ("Espacio entre letras", 111),
    ("Títulos en mayúsculas", 111),
    ("Velocidad de todo", 112),
    ("Rebote", 112),
    ("Al cambiar de página", 112),
    ("Reduce motion", 112),
    ("La estrella del mejor momento", 106),
    ("Ancho", 106),
    ("Alto", 106),
    ("Contraste", 106),
    ("Contorno", 106),
    ("Tamaño", 106),
    ("Brillo", 106),
];
const STUDIO: usize = 100;

thread_local! {
    /// The option that was looked for, and until when it's lit.
    static LIT: RefCell<(String, f64)> = const { RefCell::new((String::new(), 0.)) };
    /// How far it is from the middle of what's seen.
    static OFF: Cell<Option<f32>> = const { Cell::new(None) };
}
/// Lights an option if it's the one that was looked for. Each one calls this with its row.
pub fn shine(ui: &mut Ui, a: Rect, label: &str) {
    let now = ui.ctx.time;
    let left = LIT.with_borrow(|l| if !l.0.is_empty() && (l.0 == label || shown(&l.0) == label) { (l.1 - now) as f32 } else { 0. });
    if left <= 0. {
        return;
    }
    let clip = ui.clip;
    if left > 1.9 && (a.top() < clip.top() + 20. || a.bottom() > clip.bottom() - 40.) {
        OFF.set(Some(a.center().y - clip.center().y));
    }
    ui.painter().stroke(a.shrink(1.), 15., 2., accent_color().fade(left.min(0.6) / 0.6));
    ui.ctx.request_repaint();
}
/// Takes the area `id` to the option that was looked for, once it's known where it is.
pub fn follow(ui: &mut Ui, id: &'static str) {
    if let Some(off) = OFF.take() {
        let at = rust_glass::widgets::scroll::scroll_position(ui, id);
        rust_glass::widgets::scroll::scroll_to(ui, id, vec2(at.x, at.y + off));
    }
}
fn shown(name: &str) -> &str {
    let s = tr(name);
    i18n::literal(s).unwrap_or(s)
}
fn place(n: usize) -> &'static str {
    let s = if n >= STUDIO { studio::zone_name(n - STUDIO) } else { library::TABS[n].1 };
    i18n::literal(s).unwrap_or(s)
}
/// The options most like what's typed, in either language.
fn found(typed: &str) -> Vec<(&'static str, usize)> {
    let typed = finder::words(typed);
    if typed.is_empty() {
        return vec![];
    }
    let mut out: Vec<(f32, &'static str, usize)> = ALL
        .iter()
        .filter(|(name, at)| !(cfg!(target_os = "android") && matches!(*name, "Media keys" | "Close to tray") || *at == STUDIO + 8 && cfg!(target_os = "android")))
        .filter_map(|&(name, at)| {
            let mut own = finder::words(shown(name));
            own.extend(finder::words(name));
            let near = finder::words(place(at));
            let fit = typed.iter().map(|w| {
                let of = |list: &[String]| list.iter().map(|x| finder::alike(w, x)).fold(0f32, f32::max);
                of(&own).max(of(&near) * 0.9)
            }).fold(1f32, f32::min);
            (fit > 0.8).then_some((fit, name, at))
        })
        .collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|(_, n, at)| (n, at)).take(14).collect()
}
impl Desk {
    /// The field. Whether something is being looked for, and so its answers are shown instead of the rest.
    pub fn sift(&mut self, ui: &mut Ui, a: Rect) -> bool {
        let r = ui.in_rect("sift", a, |ui| ui.add(TextEdit::new(&mut self.v.sift).hint(tr("Buscar una opción")).width(a.width())));
        self.v.editing |= r.focused;
        !self.v.sift.trim().is_empty()
    }
    pub fn sifted(&mut self, ui: &mut Ui) {
        let all = found(&self.v.sift);
        if all.is_empty() {
            para(ui, "No hay ninguna opción con ese nombre.");
        }
        for (n, (name, at)) in all.into_iter().enumerate() {
            let a = row(ui, 48.);
            let (r, h) = hit(ui, ("sifted", n), a, shown(name));
            surface(ui, a, 16., h * 0.6);
            let where_ = place(at);
            let w = ui.ctx.measure(where_, 12.5, Weight::Medium).x;
            text(ui, sub(a, 15., 0., a.width() - w - 40., 48.), shown(name), 15., Weight::Medium, text_color());
            text(ui, sub(a, a.width() - w - 14., 0., w + 4., 48.), where_, 12.5, Weight::Medium, muted_color());
            if r.clicked() {
                self.v.sift.clear();
                self.v.editing = false;
                ui.ctx.set_focus(None);
                LIT.set((name.into(), ui.ctx.time + 2.6));
                if at >= STUDIO {
                    (self.v.pane, self.v.studio.zone) = (Pane::Studio, at - STUDIO);
                } else {
                    self.v.settings_tab = at;
                    if self.route != Route::Settings {
                        self.go(Route::Settings);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_option_is_found() {
        // Whatever is written as a switch, in either place.
        for code in [include_str!("library.rs"), include_str!("studio.rs")] {
            for call in ["setting_switch(ui, \"", "setting_wide(ui, \"", "slide(ui, \"", "combo(ui, \""] {
                for rest in code.split(call).skip(1) {
                    let name = rest.split('"').next().unwrap();
                    assert!(ALL.iter().any(|a| a.0 == name), "falta «{name}» en sift::ALL");
                }
            }
        }
        assert!(found("esquinas").iter().any(|f| f.0 == "Esquinas redondas"));
        assert_eq!(found("agrandar")[0].0, "Al agrandar la ventana");
        assert!(found("xyzw").is_empty());
    }
}
