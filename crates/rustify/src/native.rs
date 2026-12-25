//! Native platform services: folder picker and Canvas frame decoding.
//! Windows uses shell/Media Foundation; other desktops use desktop dialogs and
//! the cross-platform Canvas decoder (`canvas_codec`).
use super::Arc;

#[cfg(windows)]
use windows::{
    core::Interface,
    Win32::{Media::MediaFoundation::*, System::Com::*, UI::Shell::*},
};

#[cfg(target_os = "android")]
pub fn pick_folder() -> Option<String> {
    // The phone's own music folder: there's only something to allow.
    super::droid::wait("music", "music").and_then(|_| std::env::var("RUSTIFYT_MUSIC").ok())
}
#[cfg(target_os = "android")]
pub fn pick_photo() -> Option<String> {
    super::droid::wait("photo", "photo")
}
/// Whether songs can be seen as well as heard here.
pub const VIDEO: bool = cfg!(any(windows, target_os = "android"));

#[cfg(not(any(windows, target_os = "macos", target_os = "android")))]
pub fn pick_folder() -> Option<String> {
    use std::process::Command;
    for (bin, args) in [
        ("zenity", vec!["--file-selection", "--directory"]),
        ("kdialog", vec!["--getexistingdirectory", "."]),
    ] {
        let Ok(out) = Command::new(bin).args(args).output() else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !path.is_empty() {
            return Some(path);
        }
    }
    None
}

#[cfg(target_os = "macos")]
pub fn pick_folder() -> Option<String> {
    use std::process::Command;
    let script = r#"POSIX path of (choose folder with prompt "Choose a music folder")"#;
    let out = Command::new("osascript")
        .args(["-e", script])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!path.is_empty()).then_some(path)
}

#[cfg(target_os = "android")]
pub use super::film::whole as decode_video;
#[cfg(not(any(windows, target_os = "android")))]
pub fn decode_video(bytes: &[u8], mut each: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    let (w, h) = (288, 512);
    let frames = super::canvas_codec::decode(bytes, w, h, 20.)?;
    for (i, data) in frames.into_iter().enumerate() {
        if !each(i as f64 / 20., Picture { w: w as u32, h: h as u32, data, full: true }) {
            break;
        }
    }
    Some(())
}

/// Whether this Windows can open videos: the "N" editions can't until their owner adds the
/// media pack, and calling what isn't there would close the program.
#[cfg(windows)]
fn has_media() -> bool {
    use windows::{core::w, Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32}};
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| {
        [w!("mfplat.dll"), w!("mfreadwrite.dll")]
            .into_iter()
            .all(|dll| unsafe { LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok())
    })
}
#[cfg(windows)]
struct Apartment;
#[cfg(windows)]
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
#[cfg(windows)]
struct Media;
#[cfg(windows)]
impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}

#[cfg(windows)]
pub fn pick_folder() -> Option<String> {
    if crate::stays_in() {
        return None;
    }
    // A fresh STA avoids inheriting a media worker's MTA.
    std::thread::spawn(|| unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let _apt = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .ok()?;
        dialog.Show(None).ok()?;
        let path = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text
    })
    .join()
    .ok()
    .flatten()
}

/// Asks for a picture of this computer.
#[cfg(windows)]
pub fn pick_photo() -> Option<String> {
    if crate::stays_in() {
        return None;
    }
    use windows::{core::w, Win32::UI::Shell::Common::COMDLG_FILTERSPEC};
    std::thread::spawn(|| unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let _apt = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let kinds = [COMDLG_FILTERSPEC { pszName: w!("Imágenes"), pszSpec: w!("*.jpg;*.jpeg;*.png") }];
        dialog.SetFileTypes(&kinds).ok()?;
        dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST).ok()?;
        dialog.Show(None).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text
    })
    .join()
    .ok()
    .flatten()
}
#[cfg(target_os = "macos")]
pub fn pick_photo() -> Option<String> {
    let script = r#"POSIX path of (choose file of type {"public.jpeg", "public.png"})"#;
    let out = std::process::Command::new("osascript").args(["-e", script]).output().ok()?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !path.is_empty()).then_some(path)
}
#[cfg(not(any(windows, target_os = "macos", target_os = "android")))]
pub fn pick_photo() -> Option<String> {
    [("zenity", vec!["--file-selection"]), ("kdialog", vec!["--getopenfilename", "."])].into_iter().find_map(|(bin, args)| {
        let out = std::process::Command::new(bin).args(args).output().ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !path.is_empty()).then_some(path)
    })
}

/// One picture of a video, as the GPU takes it: rows of light, then of color.
#[derive(Clone)]
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub data: Arc<Vec<u8>>,
    /// From 0 to 255, instead of the usual 16 to 235.
    pub full: bool,
}

/// Decodes a video held in memory, picture by picture: the second each belongs to and the
/// picture, until `each` says no more.
#[cfg(windows)]
pub fn decode_video(bytes: &[u8], mut each: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    if !has_media() {
        return None;
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apt = Apartment;
        MFStartup(MF_VERSION, MFSTARTUP_FULL).ok()?;
        let _mf = Media;
        let mem = SHCreateMemStream(Some(bytes))?;
        let stream = MFCreateMFByteStreamOnStream(&mem).ok()?;
        let reader = MFCreateSourceReaderFromByteStream(&stream, None).ok()?;
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        reader.SetStreamSelection(video, true).ok()?;
        let mt = MFCreateMediaType().ok()?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).ok()?;
        reader.SetCurrentMediaType(video, None, &mt).ok()?;
        let mut size = None;
        let (mut origin, mut tmp) = (None, vec![]);
        loop {
            let (mut flags, mut ts, mut sample) = (0, 0, None);
            reader.ReadSample(video, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).ok()?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return origin.map(|_| ());
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                size = None;
            }
            let Some(s) = sample else { continue };
            if size.is_none() {
                size = Shape::of(&reader.GetCurrentMediaType(video).ok()?);
            }
            let at = ts.saturating_sub(*origin.get_or_insert(ts)) as f64 / 10_000_000.;
            if !each(at, size.as_ref()?.picture(&s, &mut tmp)?) {
                return Some(());
            }
        }
    }
}
/// How a decoder lays its pictures out in memory.
#[cfg(windows)]
struct Shape {
    w: usize,
    h: usize,
    /// The part to see, when it was padded to whole blocks.
    seen: (usize, usize),
    full: bool,
}
#[cfg(windows)]
impl Shape {
    unsafe fn of(t: &IMFMediaType) -> Option<Self> {
        let dims = t.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
        let (w, h) = ((dims >> 32) as usize, dims as u32 as usize);
        let full = t.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).is_ok_and(|r| r == MFNominalRange_0_255.0 as u32);
        let mut area = [0u8; 16];
        let part = t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None).is_ok();
        let at = |i: usize| i32::from_le_bytes([area[i], area[i + 1], area[i + 2], area[i + 3]]).max(0) as usize;
        let seen = if part && at(8) >= 2 && at(12) >= 2 { (at(8).min(w) & !1, at(12).min(h) & !1) } else { (w & !1, h & !1) };
        ((2..=4096).contains(&w) && (2..=4096).contains(&h)).then_some(Self { w, h, seen, full })
    }
    unsafe fn picture(&self, s: &IMFSample, tmp: &mut Vec<u8>) -> Option<Picture> {
        let buf = s.ConvertToContiguousBuffer().ok()?;
        let plane = buf.cast::<IMF2DBuffer>().ok();
        let len = match &plane {
            Some(p) => p.GetContiguousLength().ok()?,
            None => buf.GetCurrentLength().ok()?,
        } as usize;
        let (pitch, rows) = layout(self.w, self.h, len)?;
        tmp.resize(len, 0);
        if let Some(plane) = plane {
            plane.ContiguousCopyTo(tmp).ok()?;
        } else {
            let mut ptr = std::ptr::null_mut();
            let mut size = 0;
            buf.Lock(&mut ptr, None, Some(&mut size)).ok()?;
            let valid = !ptr.is_null() && size as usize == len;
            if valid {
                tmp.copy_from_slice(std::slice::from_raw_parts(ptr, len))
            }
            buf.Unlock().ok()?;
            if !valid {
                return None;
            }
        }
        let (w, h) = self.seen;
        let mut data = Vec::with_capacity(w * h * 3 / 2);
        for y in (0..h).chain(rows..rows + h / 2) {
            data.extend_from_slice(&tmp[y * pitch..][..w]);
        }
        Some(Picture { w: w as u32, h: h as u32, data: Arc::new(data), full: self.full })
    }
}

/// The video inside a transport stream: each picture as it was sent, and its time in
/// ticks of 1/90000 s.
fn unwrap_ts(bytes: &[u8]) -> Vec<(i64, Vec<u8>)> {
    let mut out: Vec<(i64, Vec<u8>)> = vec![];
    let mut video = None;
    for p in bytes.chunks_exact(188).filter(|p| p[0] == 0x47) {
        let pid = u16::from_be_bytes([p[1], p[2]]) & 0x1fff;
        let mut at = 4;
        if p[3] & 0x20 != 0 {
            at += 1 + p[4] as usize;
        }
        if p[3] & 0x10 == 0 || at >= 188 {
            continue;
        }
        let body = &p[at..];
        if p[1] & 0x40 != 0 {
            // A picture starts here, after a heading that says when it goes.
            if body.len() < 14 || body[..3] != [0, 0, 1] || body[3] & 0xf0 != 0xe0 || body[7] & 0x80 == 0 {
                continue;
            }
            video = Some(pid);
            let t = &body[9..14];
            let at = (t[0] as i64 >> 1 & 7) << 30 | (t[1] as i64) << 22 | (t[2] as i64 >> 1) << 15 | (t[3] as i64) << 7 | t[4] as i64 >> 1;
            out.push((at, body.get(9 + body[8] as usize..).unwrap_or_default().to_vec()));
        } else if video == Some(pid) {
            if let Some(last) = out.last_mut() {
                last.1.extend_from_slice(body);
            }
        }
    }
    out
}
/// [`decode_video`] for a piece of a YouTube video, which Windows only opens as part of
/// a whole one: its pictures go straight to the decoder.
#[cfg(windows)]
pub fn decode_piece(bytes: &[u8], mut each: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    let sent = unwrap_ts(bytes);
    let origin = sent.iter().map(|p| p.0).min()?;
    let mut any = false;
    if !has_media() {
        return None;
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let _apt = Apartment;
        MFStartup(MF_VERSION, MFSTARTUP_FULL).ok()?;
        let _mf = Media;
        let decoder: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER).ok()?;
        let mt = MFCreateMediaType().ok()?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).ok()?;
        decoder.SetInputType(0, &mt, 0).ok()?;
        let nv12 = || {
            let mt = (0..).map_while(|i| decoder.GetOutputAvailableType(0, i).ok()).find(|t| t.GetGUID(&MF_MT_SUBTYPE).is_ok_and(|g| g == MFVideoFormat_NV12))?;
            decoder.SetOutputType(0, &mt, 0).ok()?;
            Shape::of(&mt)
        };
        let mut shape = nv12();
        decoder.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).ok()?;
        let mut tmp = vec![];
        // One more turn than pictures, to take out those it still holds.
        for i in 0..=sent.len() {
            if let Some((at, data)) = sent.get(i) {
                let buf = MFCreateMemoryBuffer(data.len() as u32).ok()?;
                let mut ptr = std::ptr::null_mut();
                buf.Lock(&mut ptr, None, None).ok()?;
                std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
                buf.Unlock().ok()?;
                buf.SetCurrentLength(data.len() as u32).ok()?;
                let sample = MFCreateSample().ok()?;
                sample.AddBuffer(&buf).ok()?;
                sample.SetSampleTime((at - origin) * 1000 / 9).ok()?;
                decoder.ProcessInput(0, &sample, 0).ok()?;
            } else {
                decoder.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).ok()?;
            }
            loop {
                let sample = MFCreateSample().ok()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(decoder.GetOutputStreamInfo(0).ok()?.cbSize.max(1)).ok()?).ok()?;
                let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: std::mem::ManuallyDrop::new(Some(sample)), ..Default::default() }];
                let mut status = 0;
                let done = decoder.ProcessOutput(0, &mut out, &mut status);
                let [mut out] = out;
                let sample = std::mem::ManuallyDrop::take(&mut out.pSample);
                drop(std::mem::ManuallyDrop::take(&mut out.pEvents));
                match done {
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => shape = nv12(),
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                    Err(_) => return None,
                    Ok(()) => {
                        let sample = sample?;
                        let at = sample.GetSampleTime().ok()? as f64 / 10_000_000.;
                        any = true;
                        if !each(at, shape.as_ref()?.picture(&sample, &mut tmp)?) {
                            return Some(());
                        }
                    }
                }
            }
        }
    }
    any.then_some(())
}
#[cfg(target_os = "android")]
pub fn decode_piece(bytes: &[u8], each: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    super::film::piece(unwrap_ts(bytes), each)
}
#[cfg(not(any(windows, target_os = "android")))]
pub fn decode_piece(_: &[u8], _: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    None
}
#[test]
fn opens_a_transport_stream() {
    let packet = |start: bool, body: &[u8]| {
        let mut p = vec![0x47, if start { 0x41 } else { 1 }, 0, 0x30, (183 - body.len()) as u8];
        p.resize(188 - body.len(), 0xff);
        p.extend_from_slice(body);
        p
    };
    let mut head = vec![0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5, 0x21, 0, 5, 0xbf, 0x21];
    head.extend(b"one");
    let found = unwrap_ts(&[packet(true, &head), packet(false, b" two")].concat());
    assert_eq!(found, [(90000, b"one two".to_vec())]);
}
// MF may expose coded macroblocks (e.g. 1088 wide) around a 1080px picture.
#[cfg(windows)]
fn layout(w: usize, h: usize, len: usize) -> Option<(usize, usize)> {
    for align in [1, 2, 4, 8, 16, 32, 64, 128, 256] {
        let pitch = w.next_multiple_of(align);
        for rows in [
            h,
            h.next_multiple_of(16),
            h.next_multiple_of(32),
            h.next_multiple_of(64),
        ] {
            if pitch * rows * 3 / 2 == len {
                return Some((pitch, rows));
            }
        }
    }
    None
}
#[cfg(windows)]
#[test]
fn padded_frames() {
    assert_eq!(layout(1080, 1920, 3133440), Some((1088, 1920)));
    assert_eq!(layout(1080, 1920, 42), None);
}
