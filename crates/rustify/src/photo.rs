//! The photo of a list made here: picked from the computer, cut square, and sent to
//! whoever keeps the list.
use super::*;
use rustify_core::catalog::ImageSource;
use std::{io, path::Path};

/// Spotify takes 256 KB at most.
const MOST: usize = 250 * 1024;
const SIDE: u32 = 640;

fn dir() -> PathBuf {
    user_data::data_dir().join("cache").join("photos")
}
/// A picture on this computer, the way covers are named.
pub fn art(path: &Path) -> ImageSet {
    let source = ImageSource { url: format!("file://{}", path.display()), width: Some(SIDE), height: Some(SIDE) };
    ImageSet { sources: vec![source] }
}
/// The file of a cover that's on this computer.
pub fn file(url: &str) -> Option<&Path> {
    url.strip_prefix("file://").map(Path::new)
}
/// The middle of a picture, square, as a JPEG that every service takes.
fn square(data: &[u8]) -> Option<Vec<u8>> {
    square_of(image::load_from_memory(data).ok()?)
}
/// The same for a cover. A video's still has bars, which aren't part of it.
pub fn cover(data: &[u8], still: bool) -> Option<Vec<u8>> {
    let mut img = image::load_from_memory(data).ok()?;
    if still {
        if let Some((x, y, side)) = rustify_youtube::model::square_crop_px(img.width(), img.height()) {
            img = img.crop_imm(x, y, side, side);
        }
    }
    square_of(img)
}
fn square_of(img: image::DynamicImage) -> Option<Vec<u8>> {
    let side = img.width().min(img.height());
    let (x, y) = ((img.width() - side) / 2, (img.height() - side) / 2);
    let img = img.crop_imm(x, y, side, side).resize_exact(SIDE, SIDE, image::imageops::FilterType::CatmullRom);
    // What's see-through is black, not whatever color it hides.
    let mut flat = image::RgbImage::new(SIDE, SIDE);
    for (to, from) in flat.pixels_mut().zip(img.to_rgba8().pixels()) {
        to.0 = [0, 1, 2].map(|c| (from[c] as u16 * from[3] as u16 / 255) as u8);
    }
    [90, 80, 65, 45].into_iter().find_map(|quality| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(&flat).ok()?;
        (out.len() <= MOST).then_some(out)
    })
}
fn prepare(from: &Path) -> io::Result<PathBuf> {
    let jpeg = square(&std::fs::read(from)?).ok_or(io::ErrorKind::InvalidData)?;
    std::fs::create_dir_all(dir())?;
    let to = dir().join(format!("{}.jpg", uuid::Uuid::new_v4()));
    std::fs::write(&to, jpeg)?;
    Ok(to)
}

impl Jobs {
    pub fn pick_photo(&self) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            if let Some(path) = native::pick_photo() {
                j.send(Event::Photo(prepare(Path::new(&path)).ok()));
            }
        });
    }
}
impl Desk {
    pub fn photo_picked(&mut self, ctx: &mut Context, path: Option<PathBuf>) {
        match (path, &mut self.v.menu) {
            (Some(path), Some(menus::Menu::Edit { photo, .. })) => *photo = Some(path),
            (None, _) => ctx.toast(Some(Icon::Warning), "Esa imagen no se puede abrir. Prueba con un JPG o un PNG"),
            _ => (),
        }
        ctx.request_repaint();
    }
    /// The cover in the edit window: what it is now, or the photo just picked. A click picks.
    pub fn photo_field(&mut self, ui: &mut Ui, b: Rect, uri: &str, picked: Option<&Path>) {
        let now = match self.pages.get(&Route::item(uri)).map(AsRef::as_ref) {
            Some(Page::List(l)) => l.art.clone(),
            _ => ImageSet::default(),
        };
        let shown = picked.map(art).unwrap_or(now);
        let empty = shown.sources.is_empty();
        let (r, h) = hit(ui, "photo", b, "Elegir una foto");
        if empty {
            surface(ui, b, 24., 0.35 + h * 0.3);
        } else {
            self.cover(ui, b, &shown, false, Icon::Music);
        }
        let veil = if empty { 1. } else { h };
        if veil > 0.01 {
            let mut p = ui.painter();
            if !empty {
                p.fill(b, 24., Color::black(0.5 * veil));
            }
            p.icon(b.center() - vec2(0., 13.), 26., Icon::Pencil, WHITE.fade(veil));
            drop(p);
            ui.opacity *= veil;
            center(ui, rect(b.left(), b.center().y + 8., b.width(), 24.), if empty { "Poner foto" } else { "Cambiar foto" }, 13., Weight::Semibold, WHITE);
            ui.opacity /= veil;
        }
        if r.clicked() {
            self.jobs.pick_photo();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_photo_is_cut_square_and_small() {
        let mut wide = image::RgbaImage::new(1600, 700);
        for (x, y, p) in wide.enumerate_pixels_mut() {
            p.0 = [(x * 7 % 256) as u8, (y * 13 % 256) as u8, (x * y % 256) as u8, 255];
        }
        let mut png = std::io::Cursor::new(Vec::new());
        wide.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let jpeg = super::square(png.get_ref()).unwrap();
        assert!(jpeg.len() <= super::MOST);
        let back = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((back.width(), back.height()), (super::SIDE, super::SIDE));
        assert!(super::square(b"not a picture").is_none());
    }
}
