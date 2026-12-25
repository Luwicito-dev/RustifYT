//! Local audio file decoding/probing (MP3, AAC/M4A, FLAC, Ogg Vorbis, WAV)
//! using Symphonia. Used for local-files playback and scanning.

use crate::ogg::DecodedAudio;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey, StandardVisualKey, Limit, Value};
use symphonia::core::probe::Hint;

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub fn decode_file(path: &Path) -> Result<DecodedAudio, String> {
    StreamDecoder::file(path)?.decode_all()
}

/// Decodes an in-memory audio file. `ext` is a format hint such as `mp3`,
/// `m4a`, `flac`, `ogg`, `wav`.
pub fn decode_file_bytes(data: Vec<u8>, ext: &str) -> Result<DecodedAudio, String> {
    StreamDecoder::open(Box::new(Cursor::new(data)), ext)?.decode_all()
}

struct AudioBytes(Arc<Vec<u8>>, std::ops::Range<usize>);

impl AsRef<[u8]> for AudioBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0[self.1.clone()]
    }
}

/// Keeps only the current decoded packet. The first is decoded synchronously
/// so the output starts with a known rate, channel count and valid audio.
pub struct StreamDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    start_ts: u64,
    packet_ts: u64,
    time_base: Option<symphonia::core::units::TimeBase>,
    packet: Option<SampleBuffer<f32>>,
    skip: usize,
    pub(crate) rate: u32,
    flac_bits: Option<u32>,
    pub(crate) channels: usize,
    pub(crate) duration_ms: u64,
}

impl StreamDecoder {
    pub fn file(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        Self::open(Box::new(file), &extension_of(path))
    }

    pub fn cached(file: File) -> Result<Self, String> {
        let mut source = MediaSourceStream::new(Box::new(file), Default::default());
        let mut header = [0; 27];
        source.read_exact(&mut header).map_err(|e| e.to_string())?;
        if header.starts_with(b"fLaC") {
            source.rewind().map_err(|e| e.to_string())?;
            return Self::probe(source, "flac");
        }
        // Skip any leading Ogg metadata pages without reading the whole episode.
        let mut offset = 0;
        while header.starts_with(b"OggS") {
            let mut lacing = [0u8; 255];
            let segments = &mut lacing[..header[26] as usize];
            source.read_exact(segments).map_err(|e| e.to_string())?;
            let body = segments.iter().map(|&n| n as u64).sum::<u64>();
            let mut magic = [0; 7];
            if body >= 7 {
                source.read_exact(&mut magic).map_err(|e| e.to_string())?;
                if &magic == b"\x01vorbis" {
                    source
                        .seek(SeekFrom::Start(offset))
                        .map_err(|e| e.to_string())?;
                    return Self::probe(source, "ogg");
                }
            }
            offset += 27 + segments.len() as u64 + body;
            source
                .seek(SeekFrom::Start(offset))
                .map_err(|e| e.to_string())?;
            source.read_exact(&mut header).map_err(|e| e.to_string())?;
        }
        Err("unrecognized cached audio".into())
    }

    pub fn audio(data: Arc<Vec<u8>>) -> Result<Self, String> {
        let (range, ext) = if data.starts_with(b"fLaC") {
            (0..data.len(), "flac")
        } else {
            let (start, end) = crate::ogg::ogg_stream_bounds(&data)?;
            (start..end, "ogg")
        };
        Self::open(Box::new(Cursor::new(AudioBytes(data, range))), ext)
    }

    pub fn flac_bits(&self) -> Option<u32> {
        self.flac_bits
    }

    /// What the file says it lasts, or 0.
    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Audio that may still be arriving: reads block until their bytes are here.
    pub fn source(source: Box<dyn MediaSource>, ext: &str) -> Result<Self, String> {
        Self::open(source, ext)
    }

    fn open(source: Box<dyn MediaSource>, ext: &str) -> Result<Self, String> {
        Self::probe(MediaSourceStream::new(source, Default::default()), ext)
    }

    fn probe(mss: MediaSourceStream, ext: &str) -> Result<Self, String> {
        let mut hint = Hint::new();
        if !ext.is_empty() {
            hint.with_extension(ext);
        }
        let format_opts = FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &format_opts, &MetadataOptions::default())
            .map_err(|e| format!("probe: {e}"))?;
        let format = probed.format;
        let track = format
            .default_track()
            .ok_or_else(|| "no audio track in file".to_string())?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| format!("codec: {e}"))?;
        Self::from_parts(format, decoder)
    }

    /// A reader and decoder of the caller's own (YouTube's Opus and HLS).
    pub fn from_parts(
        format: Box<dyn FormatReader>,
        decoder: Box<dyn Decoder>,
    ) -> Result<Self, String> {
        let track = format
            .default_track()
            .ok_or_else(|| "no audio track in file".to_string())?;
        let track_id = track.id;
        let codec_params = track.codec_params.clone();
        let mut stream = Self {
            format,
            decoder,
            track: track_id,
            start_ts: codec_params.start_ts,
            packet_ts: 0,
            time_base: codec_params.time_base,
            packet: None,
            skip: 0,
            rate: 0,
            flac_bits: (codec_params.codec == symphonia::core::codecs::CODEC_TYPE_FLAC)
                .then_some(codec_params.bits_per_sample).flatten(),
            channels: 0,
            duration_ms: 0,
        };
        if !stream.advance()? {
            return Err("decoded zero audio samples".into());
        }
        stream.duration_ms =
            codec_params.n_frames.unwrap_or(0).saturating_mul(1000) / stream.rate as u64;
        Ok(stream)
    }

    pub(crate) fn samples(&self) -> &[f32] {
        self.packet
            .as_ref()
            .map_or(&[], |buf| &buf.samples()[self.skip..])
    }

    pub(crate) fn seek(&mut self, frame: u64) -> Result<bool, String> {
        // Let codecs with overlap (Vorbis, MP3) rebuild their history before
        // the requested frame. Discard the preroll, including the packet prefix.
        let start = frame.saturating_sub(self.rate as u64 / 10);
        let (num, den) = self.time_base.map_or((1, 1), |tb| {
            (tb.numer as u64 * self.rate as u64, tb.denom as u64)
        });
        let ts = self.start_ts + start.saturating_mul(den) / num;
        self.format
            .seek(
                SeekMode::Accurate,
                SeekTo::TimeStamp {
                    ts,
                    track_id: self.track,
                },
            )
            .map_err(|e| format!("seek: {e}"))?;
        self.decoder.reset();
        while self.advance()? {
            // A preroll packet can decode to zero frames (notably Vorbis).
            let packet_frame = self
                .packet_ts
                .saturating_sub(self.start_ts)
                .saturating_mul(num)
                / den;
            let skip = frame.saturating_sub(packet_frame);
            let count = (self.samples().len() / self.channels) as u64;
            if skip < count {
                self.skip = skip as usize * self.channels;
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn advance(&mut self) -> Result<bool, String> {
        self.skip = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false)
                }
                Err(SymError::ResetRequired) => return Ok(false),
                Err(e) => return Err(format!("packet: {e}")),
            };
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let channels = spec.channels.count();
                    if spec.rate == 0
                        || channels == 0
                        || (self.rate != 0 && (spec.rate != self.rate || channels != self.channels))
                    {
                        return Err("invalid or changing audio format".into());
                    }
                    self.rate = spec.rate;
                    self.channels = channels;
                    if decoded.frames() == 0 {
                        continue;
                    }
                    if self
                        .packet
                        .as_ref()
                        .is_none_or(|b| b.capacity() < decoded.frames() * channels)
                    {
                        self.packet = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
                    }
                    let buf = self.packet.as_mut().unwrap();
                    buf.copy_interleaved_ref(decoded);
                    self.packet_ts = packet.ts();
                    return Ok(true);
                }
                Err(SymError::DecodeError(_)) => continue,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false)
                }
                Err(e) => return Err(format!("decode: {e}")),
            }
        }
    }

    pub fn decode_all(mut self) -> Result<DecodedAudio, String> {
        let mut samples = self.samples().to_vec();
        while self.advance()? {
            samples.extend_from_slice(self.samples());
        }
        Ok(DecodedAudio {
            sample_rate: self.rate,
            channels: self.channels as u16,
            samples,
        })
    }
}

/// What a file says about itself. Empty where it says nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

/// Cheaply probes a local audio file for its text tags and duration.
pub fn probe_info(path: &Path) -> Option<AudioInfo> {
    let file = File::open(path).ok()?;
    probe_source(Box::new(file), &extension_of(path))
}

fn probe_source(source: Box<dyn MediaSource>, ext: &str) -> Option<AudioInfo> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if !ext.is_empty() {
        hint.with_extension(ext);
    }
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .ok()?;
    let mut info = AudioInfo::default();
    // The tags of the container come first, then those in front of it, as ID3 is.
    if let Some(rev) = probed.format.metadata().skip_to_latest() {
        info.fill(rev);
    }
    if let Some(rev) = probed.metadata.get().as_mut().and_then(|m| m.skip_to_latest()) {
        info.fill(rev);
    }
    crate::text::repair(&mut [&mut info.title, &mut info.artist, &mut info.album]);
    if let Some(cp) = probed.format.default_track().map(|t| &t.codec_params) {
        let rate = cp.sample_rate.unwrap_or(0) as u64;
        info.duration_ms = cp.n_frames.unwrap_or(0).saturating_mul(1000).checked_div(rate).unwrap_or(0);
    }
    Some(info)
}

impl AudioInfo {
    /// Takes what is still missing.
    fn fill(&mut self, rev: &MetadataRevision) {
        let text = |key: StandardTagKey| {
            let mut all: Vec<String> = Vec::new();
            for tag in rev.tags().iter().filter(|t| t.std_key == Some(key)) {
                let Value::String(value) = &tag.value else { continue };
                let value: String = value.chars().filter(|c| !c.is_control()).take(512).collect();
                let value = value.trim();
                if !value.is_empty() && !all.iter().any(|x| x == value) {
                    all.push(value.to_owned())
                }
            }
            all.join(", ")
        };
        for (field, keys) in [
            (&mut self.title, &[StandardTagKey::TrackTitle][..]),
            (&mut self.artist, &[StandardTagKey::Artist, StandardTagKey::AlbumArtist]),
            (&mut self.album, &[StandardTagKey::Album]),
        ] {
            for &key in keys {
                if field.is_empty() {
                    *field = text(key)
                }
            }
        }
    }
}

/// Cheaply probes a local audio file for its duration in milliseconds.
pub fn probe_duration_ms(path: &Path) -> Option<u64> {
    let duration = probe_info(path)?.duration_ms;
    (duration > 0).then_some(duration)
}

fn embedded_cover_path_allowed(path: &Path) -> bool {
    use std::path::Component;
    let Some(text) = path.to_str() else { return false };
    if !path.is_absolute()
        || text.len() > 32_768
        || text.starts_with("//")
        || text.starts_with("\\\\")
        || text.contains(['\0', '\n', '\r'])
        || path.components().any(|part| part == Component::ParentDir)
    {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        matches!(path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
            && !text.as_bytes().get(2..).is_some_and(|rest| rest.contains(&b':'))
    }
    #[cfg(not(windows))]
    {
        !text.contains(':')
    }
}

fn is_plain_cover_entry(metadata: &std::fs::Metadata, file: bool) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    if file { metadata.is_file() } else { metadata.is_dir() }
}

fn open_embedded_cover_file(path: &Path) -> Option<File> {
    if !embedded_cover_path_allowed(path) {
        return None;
    }
    // Walk root-to-leaf without following links before opening the optional
    // artwork. This deliberately doesn't classify OS-mounted filesystems.
    let ancestors: Vec<_> = path.ancestors().take_while(|p| p.has_root()).collect();
    for entry in ancestors.into_iter().rev() {
        let metadata = std::fs::symlink_metadata(entry).ok()?;
        if !is_plain_cover_entry(&metadata, entry == path) {
            return None;
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Avoid following a replaced leaf or blocking on a swapped-in FIFO.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).ok()?;
    is_plain_cover_entry(&file.metadata().ok()?, true).then_some(file)
}

/// Read a user-provided lyrics sidecar immediately beside an existing local
/// audio file. No scanning, URLs, UNC/device paths, symlinks or special files.
/// Use the same guarded open as embedded artwork and a strict byte bound.
pub fn read_lyric_sidecar(audio: &Path) -> Option<(bool, Vec<u8>)> {
    const MAX: u64 = 128 * 1024;
    // Validate the original path without following a saved link or opening an
    // unsupported host/device path. Never inspect unrelated siblings.
    drop(open_embedded_cover_file(audio)?);
    use std::io::Read;
    for (timed, ext) in [
        (false, "xml"),
        (false, "XML"),
        (true, "lrc"),
        (true, "LRC"),
        (false, "txt"),
        (false, "TXT"),
    ] {
        let path=audio.with_extension(ext);
        if path==audio { continue; }
        let Some(file)=open_embedded_cover_file(&path) else {continue;};
        if file.metadata().ok()?.len()>MAX {continue;}
        let mut bytes=Vec::new();
        if file.take(MAX+1).read_to_end(&mut bytes).is_ok() && bytes.len() as u64<=MAX {
            return Some((timed,bytes));
        }
    }
    None
}

/// Read a bounded embedded JPEG/PNG cover from a user-selected local file.
/// This probes metadata only: no audio decode, provider or network request.
pub fn probe_embedded_cover(path: &Path) -> Option<Vec<u8>> {
    std::panic::catch_unwind(|| read_embedded_cover(path)).ok().flatten()
}

fn read_embedded_cover(path: &Path) -> Option<Vec<u8>> {
    const MAX: usize = 8 * 1024 * 1024;
    fn select(rev: &MetadataRevision) -> Option<Vec<u8>> {
        rev.visuals().iter()
            .filter(|v| v.data.len() <= MAX &&
                matches!(v.media_type.as_str(), "image/jpeg" | "image/png"))
            .min_by_key(|v| v.usage != Some(StandardVisualKey::FrontCover))
            .map(|v| v.data.to_vec())
    }
    let file = open_embedded_cover_file(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    let ext = extension_of(path);
    if !ext.is_empty() { hint.with_extension(&ext); }
    let limits = MetadataOptions {
        limit_metadata_bytes: Limit::Maximum(MAX),
        limit_visual_bytes: Limit::Maximum(MAX),
    };
    let mut probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &limits).ok()?;
    if let Some(cover) = probed.metadata.get().as_mut()
        .and_then(|m| m.skip_to_latest()).and_then(select) { return Some(cover); }
    probed.format.metadata().skip_to_latest().and_then(select)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The WAV of the other tests behind an ID3v2.3 tag of Latin-1 text frames.
    fn tagged(frames: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut tag = Vec::new();
        for (id, text) in frames {
            tag.extend_from_slice(*id);
            tag.extend_from_slice(&(text.len() as u32 + 1).to_be_bytes());
            tag.extend_from_slice(&[0, 0, 0]);
            tag.extend_from_slice(text);
        }
        let n = tag.len() as u32;
        let size = [(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127];
        [b"ID3\x03\0\0".as_slice(), &size, &tag, &wav()].concat()
    }

    #[test]
    fn text_tags_are_read_with_the_duration() {
        let info = |bytes| probe_source(Box::new(Cursor::new(bytes)), "wav").unwrap();
        assert_eq!(info(wav()), AudioInfo { duration_ms: 2000, ..Default::default() });

        let western = info(tagged(&[(b"TIT2", b"D\xe9j\xe0 vu"), (b"TPE1", b"Beyonc\xe9"), (b"TALB", b" B'Day ")]));
        assert_eq!(western, AudioInfo { title: "Déjà vu".into(), artist: "Beyoncé".into(), album: "B'Day".into(), duration_ms: 2000 });

        // Windows-1251 in a frame that says Latin-1.
        let cyrillic = info(tagged(&[(b"TIT2", b"\xc3\xf0\xf3\xef\xef\xe0 \xea\xf0\xee\xe2\xe8"), (b"TPE2", b"\xca\xe8\xed\xee")]));
        assert_eq!((cyrillic.title.as_str(), cyrillic.artist.as_str(), cyrillic.album.as_str()), ("Группа крови", "Кино", ""));
    }

    fn wav() -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend(32036u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(32000u32.to_le_bytes());
        for sample in 0i16..16000 {
            bytes.extend(sample.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn packet_seek_and_rewind_after_eof() {
        let mut stream = StreamDecoder::open(Box::new(Cursor::new(wav())), "wav").unwrap();
        assert_eq!(stream.duration_ms, 2000);
        assert!(stream.samples().len() < 16000);
        for frame in [12345, 80, 15999, 0] {
            assert!(stream.seek(frame).unwrap());
            assert_eq!(stream.samples()[0], frame as f32 / 32768.);
            if frame == 15999 {
                assert_eq!(stream.samples().len(), 1);
                assert!(!stream.advance().unwrap());
            }
        }
    }

    #[test]
    fn full_decode_preserves_packet_boundaries() {
        let audio = decode_file_bytes(wav(), "wav").unwrap();
        assert_eq!(audio.samples.len(), 16000);
        for (i, sample) in audio.samples.iter().enumerate() {
            assert_eq!(*sample, i as f32 / 32768.);
        }
    }

    #[test]
    #[ignore = "requires synthetic FLAC and Vorbis fixtures in RUSTIFY_RAM_DIR"]
    fn cached_streams() {
        let dir = std::path::PathBuf::from(std::env::var("RUSTIFY_RAM_DIR").unwrap());
        for name in ["normal", "large", "vorbis", "prefixed"] {
            let path = dir.join(format!("{name}.ogg"));
            let mut stream = StreamDecoder::cached(File::open(&path).unwrap()).unwrap();
            let first = stream.samples().to_vec();
            assert!(first.iter().any(|s| s.abs() > 0.01));
            let rate = stream.rate as u64;
            let end = rate * if name == "large" { 420 } else { 240 };
            for frame in [rate * 115, rate * 2, end - rate / 3] {
                assert!(stream.seek(frame).unwrap(), "{name} seek to {frame}");
                assert!(stream.samples().iter().any(|s| s.abs() > 0.01));
            }
            let mut remaining = stream.samples().len();
            while stream.advance().unwrap() {
                remaining += stream.samples().len();
            }
            let remaining = (remaining / stream.channels) as u64;
            eprintln!("{name} tail: {remaining} of {}", rate / 3);
            assert_eq!(remaining, rate / 3);
            assert!(stream.seek(0).unwrap(), "{name} rewind");
            assert_eq!(stream.samples().len(), first.len());
            assert!(
                first
                    .iter()
                    .zip(stream.samples())
                    .all(|(a, b)| (a - b).abs() < 1e-5),
                "{name} rewind samples"
            );
        }
    }

    #[test]
    #[ignore = "requires 5s stereo 44.1 kHz fixtures in RUSTIFY_RAM_DIR"]
    fn local_streams() {
        let dir = std::path::PathBuf::from(std::env::var("RUSTIFY_RAM_DIR").unwrap());
        for ext in ["wav", "flac", "ogg", "mp3", "m4a", "aac"] {
            let path = dir.join(format!("local.{ext}"));
            let mut reader = StreamDecoder::file(&path).unwrap();
            assert_eq!((reader.rate, reader.channels), (44100, 2));
            for frame in [132300, 0] {
                assert!(reader.seek(frame).unwrap(), "{ext} at {frame}");
                let mut count = reader.samples().len();
                while reader.advance().unwrap() {
                    count += reader.samples().len();
                }
                eprintln!("{ext} at {frame}: {} frames", count / 2);
                assert!((count as u64 / 2).abs_diff(220500 - frame) < 2500);
            }
        }
    }
}
