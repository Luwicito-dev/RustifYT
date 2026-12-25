//! Android's own video decoder, which spends far less than doing it by hand: the pictures
//! of a video come out as the GPU takes them.
use crate::native::Picture;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::Arc;

type Handle = *mut c_void;
#[repr(C)]
#[derive(Default)]
struct Info {
    offset: i32,
    size: i32,
    time: i64,
    flags: u32,
}
#[link(name = "mediandk")]
unsafe extern "C" {
    fn AMediaCodec_createDecoderByType(mime: *const c_char) -> Handle;
    fn AMediaCodec_createCodecByName(name: *const c_char) -> Handle;
    fn AMediaCodec_configure(c: Handle, f: Handle, surface: Handle, crypto: Handle, flags: u32) -> i32;
    fn AMediaCodec_start(c: Handle) -> i32;
    fn AMediaCodec_stop(c: Handle) -> i32;
    fn AMediaCodec_delete(c: Handle) -> i32;
    fn AMediaCodec_dequeueInputBuffer(c: Handle, wait: i64) -> isize;
    fn AMediaCodec_getInputBuffer(c: Handle, i: usize, size: *mut usize) -> *mut u8;
    fn AMediaCodec_queueInputBuffer(c: Handle, i: usize, offset: i64, size: usize, time: u64, flags: u32) -> i32;
    fn AMediaCodec_dequeueOutputBuffer(c: Handle, info: *mut Info, wait: i64) -> isize;
    fn AMediaCodec_getOutputBuffer(c: Handle, i: usize, size: *mut usize) -> *mut u8;
    fn AMediaCodec_getOutputFormat(c: Handle) -> Handle;
    fn AMediaCodec_releaseOutputBuffer(c: Handle, i: usize, render: bool) -> i32;
    fn AMediaExtractor_new() -> Handle;
    fn AMediaExtractor_delete(e: Handle) -> i32;
    fn AMediaExtractor_setDataSourceFd(e: Handle, fd: i32, offset: i64, length: i64) -> i32;
    fn AMediaExtractor_getTrackCount(e: Handle) -> usize;
    fn AMediaExtractor_getTrackFormat(e: Handle, i: usize) -> Handle;
    fn AMediaExtractor_selectTrack(e: Handle, i: usize) -> i32;
    fn AMediaExtractor_readSampleData(e: Handle, to: *mut u8, size: usize) -> isize;
    fn AMediaExtractor_getSampleTime(e: Handle) -> i64;
    fn AMediaExtractor_advance(e: Handle) -> bool;
    fn AMediaFormat_new() -> Handle;
    fn AMediaFormat_delete(f: Handle) -> i32;
    fn AMediaFormat_setString(f: Handle, name: *const c_char, v: *const c_char);
    fn AMediaFormat_setInt32(f: Handle, name: *const c_char, v: i32);
    fn AMediaFormat_getInt32(f: Handle, name: *const c_char, v: *mut i32) -> bool;
    fn AMediaFormat_getString(f: Handle, name: *const c_char, v: *mut *const c_char) -> bool;
    fn AMediaFormat_getRect(f: Handle, name: *const c_char, l: *mut i32, t: *mut i32, r: *mut i32, b: *mut i32) -> bool;
}

struct Format(Handle);
impl Drop for Format {
    fn drop(&mut self) {
        unsafe { AMediaFormat_delete(self.0) };
    }
}
impl Format {
    fn int(&self, name: &CStr) -> Option<i32> {
        let mut v = 0;
        unsafe { AMediaFormat_getInt32(self.0, name.as_ptr(), &mut v) }.then_some(v)
    }
    fn mime(&self) -> Option<CString> {
        let mut v = std::ptr::null();
        unsafe { AMediaFormat_getString(self.0, c"mime".as_ptr(), &mut v).then(|| CStr::from_ptr(v).to_owned()) }
    }
}
struct Codec(Handle);
impl Drop for Codec {
    fn drop(&mut self) {
        unsafe {
            AMediaCodec_stop(self.0);
            AMediaCodec_delete(self.0);
        }
    }
}

/// How the decoder lays its pictures out: rows of light, then the two colors together or apart.
struct Shape {
    pitch: usize,
    rows: usize,
    left: usize,
    top: usize,
    w: usize,
    h: usize,
    apart: bool,
    full: bool,
}
impl Shape {
    fn of(f: &Format) -> Option<Self> {
        let (w, h) = (f.int(c"width")? as usize, f.int(c"height")? as usize);
        let apart = match f.int(c"color-format")? {
            19 => true,
            21 => false,
            _ => return None,
        };
        let pitch = f.int(c"stride").map_or(w, |s| (s as usize).max(w));
        let rows = f.int(c"slice-height").map_or(h, |s| (s as usize).max(h));
        let (mut l, mut t, mut r, mut b) = (0, 0, w as i32 - 1, h as i32 - 1);
        unsafe { AMediaFormat_getRect(f.0, c"crop".as_ptr(), &mut l, &mut t, &mut r, &mut b) };
        let (left, top) = (l.max(0) as usize & !1, t.max(0) as usize & !1);
        let (w, h) = (((r + 1).max(0) as usize).min(w).saturating_sub(left) & !1, ((b + 1).max(0) as usize).min(h).saturating_sub(top) & !1);
        ((2..=4096).contains(&w) && (2..=4096).contains(&h)).then_some(Self { pitch, rows, left, top, w, h, apart, full: f.int(c"color-range") == Some(1) })
    }
    fn picture(&self, from: &[u8]) -> Option<Picture> {
        let mut data = Vec::with_capacity(self.w * self.h * 3 / 2);
        for y in self.top..self.top + self.h {
            data.extend_from_slice(from.get(y * self.pitch + self.left..)?.get(..self.w)?);
        }
        let color = self.pitch * self.rows;
        if self.apart {
            let half = self.pitch / 2;
            let second = color + half * self.rows.div_ceil(2);
            for y in self.top / 2..(self.top + self.h) / 2 {
                let at = y * half + self.left / 2;
                let u = from.get(color + at..)?.get(..self.w / 2)?;
                let v = from.get(second + at..)?.get(..self.w / 2)?;
                data.extend(u.iter().zip(v).flat_map(|(u, v)| [*u, *v]));
            }
        } else {
            for y in self.top / 2..(self.top + self.h) / 2 {
                data.extend_from_slice(from.get(color + y * self.pitch + self.left..)?.get(..self.w)?);
            }
        }
        Some(Picture { w: self.w as u32, h: self.h as u32, data: Arc::new(data), full: self.full })
    }
}

enum End {
    Done,
    /// Its pictures come in an order that only its maker knows.
    Strange,
    Failed,
}
/// Every sample, with its time in millionths of a second, through the decoder.
fn run(soft: bool, format: &Format, samples: &[(i64, Vec<u8>)], each: &mut dyn FnMut(f64, Picture) -> bool) -> End {
    let Some(mime) = format.mime() else { return End::Failed };
    let origin = samples.iter().map(|s| s.0).min().unwrap_or(0);
    unsafe {
        // I420, or what's flexible: the maker's own order is no use here.
        AMediaFormat_setInt32(format.0, c"color-format".as_ptr(), if soft { 19 } else { 0x7f42_0888 });
        let c = if soft && mime.as_c_str() == c"video/avc" {
            AMediaCodec_createCodecByName(c"c2.android.avc.decoder".as_ptr())
        } else {
            AMediaCodec_createDecoderByType(mime.as_ptr())
        };
        if c.is_null() {
            return End::Failed;
        }
        let c = Codec(c);
        if AMediaCodec_configure(c.0, format.0, std::ptr::null_mut(), std::ptr::null_mut(), 0) != 0 || AMediaCodec_start(c.0) != 0 {
            return End::Failed;
        }
        let mut coming = samples.iter();
        let (mut fed, mut idle, mut any) = (false, 0, false);
        let mut shape = None;
        loop {
            while !fed {
                let i = AMediaCodec_dequeueInputBuffer(c.0, 0);
                if i < 0 {
                    break;
                }
                let mut size = 0;
                let to = AMediaCodec_getInputBuffer(c.0, i as usize, &mut size);
                match coming.next() {
                    Some((at, data)) => {
                        if to.is_null() || data.len() > size {
                            return End::Failed;
                        }
                        std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
                        AMediaCodec_queueInputBuffer(c.0, i as usize, 0, data.len(), (at - origin) as u64, 0);
                    }
                    None => {
                        AMediaCodec_queueInputBuffer(c.0, i as usize, 0, 0, 0, 4);
                        fed = true;
                    }
                }
            }
            let mut info = Info::default();
            let i = AMediaCodec_dequeueOutputBuffer(c.0, &mut info, 10_000);
            if i >= 0 {
                idle = 0;
                let mut size = 0;
                let from = AMediaCodec_getOutputBuffer(c.0, i as usize, &mut size);
                let mut go = true;
                if !from.is_null() && info.size > 0 {
                    if shape.is_none() {
                        shape = Shape::of(&Format(AMediaCodec_getOutputFormat(c.0)));
                    }
                    let end = (info.offset.max(0) as usize + info.size as usize).min(size);
                    let bytes = std::slice::from_raw_parts(from, end);
                    let Some(p) = shape.as_ref().and_then(|s| s.picture(bytes.get(info.offset.max(0) as usize..)?)) else {
                        AMediaCodec_releaseOutputBuffer(c.0, i as usize, false);
                        return if any { End::Failed } else { End::Strange };
                    };
                    any = true;
                    go = each(info.time as f64 / 1e6, p);
                }
                AMediaCodec_releaseOutputBuffer(c.0, i as usize, false);
                if !go || info.flags & 4 != 0 {
                    return if any { End::Done } else { End::Failed };
                }
            } else if i == -2 {
                shape = None;
            } else if i == -1 {
                idle += 1;
                if idle > 300 {
                    return End::Failed;
                }
            } else if i != -3 {
                return End::Failed;
            }
        }
    }
}
fn through(format: &Format, samples: &[(i64, Vec<u8>)], mut each: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    let any = std::cell::Cell::new(false);
    let mut each = |at: f64, p: Picture| {
        any.set(true);
        each(at, p)
    };
    match run(false, format, samples, &mut each) {
        End::Done => return Some(()),
        // Once some have been seen, beginning again would only repeat them.
        End::Failed if any.get() => return None,
        _ => {}
    }
    matches!(run(true, format, samples, &mut each), End::Done).then_some(())
}

/// See `native::decode_video`.
pub fn whole(bytes: &[u8], each: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};
    struct Open(Handle);
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe { AMediaExtractor_delete(self.0) };
        }
    }
    let mut file = unsafe {
        let fd = libc::memfd_create(c"loop".as_ptr(), libc::MFD_CLOEXEC);
        (fd >= 0).then(|| std::fs::File::from_raw_fd(fd))?
    };
    file.write_all(bytes).ok()?;
    unsafe {
        let e = Open(AMediaExtractor_new());
        (AMediaExtractor_setDataSourceFd(e.0, file.as_raw_fd(), 0, bytes.len() as i64) == 0).then_some(())?;
        let (track, format) = (0..AMediaExtractor_getTrackCount(e.0))
            .map(|i| (i, Format(AMediaExtractor_getTrackFormat(e.0, i))))
            .find(|(_, f)| f.mime().is_some_and(|m| m.to_bytes().starts_with(b"video/")))?;
        AMediaExtractor_selectTrack(e.0, track);
        let mut samples = vec![];
        let mut room = vec![0; 4 << 20];
        loop {
            let n = AMediaExtractor_readSampleData(e.0, room.as_mut_ptr(), room.len());
            if n < 0 {
                break;
            }
            samples.push((AMediaExtractor_getSampleTime(e.0), room[..n as usize].to_vec()));
            if !AMediaExtractor_advance(e.0) {
                break;
            }
        }
        through(&format, &samples, each)
    }
}
/// The pictures of a transport stream, as `native::unwrap_ts` takes them out.
pub fn piece(sent: Vec<(i64, Vec<u8>)>, each: impl FnMut(f64, Picture) -> bool) -> Option<()> {
    let samples: Vec<_> = sent.into_iter().map(|(at, data)| (at * 100 / 9, data)).collect();
    (!samples.is_empty()).then_some(())?;
    let f = unsafe {
        let f = Format(AMediaFormat_new());
        AMediaFormat_setString(f.0, c"mime".as_ptr(), c"video/avc".as_ptr());
        // Only to begin with: what it really measures comes inside.
        AMediaFormat_setInt32(f.0, c"width".as_ptr(), 1280);
        AMediaFormat_setInt32(f.0, c"height".as_ptr(), 720);
        AMediaFormat_setInt32(f.0, c"max-input-size".as_ptr(), 2 << 20);
        f
    };
    through(&f, &samples, each)
}
