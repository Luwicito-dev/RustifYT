//! YouTube's audio as Symphonia readers and decoders, so RustifYT's player takes it like
//! any other song: Opus in WebM, AAC in MP4, and AAC in HLS segments.

use bytes::Bytes;
use rustify_audio::StreamDecoder;
use rusty_opus::OpusDecoder;
use symphonia::core::audio::{AsAudioBufferRef, AudioBuffer, AudioBufferRef, Channels, Signal, SignalSpec};
use symphonia::core::codecs::{CODEC_TYPE_AAC, CODEC_TYPE_OPUS, CodecDescriptor, CodecParameters, Decoder, DecoderOptions, FinalizeResult};
use symphonia::core::errors::{Error, Result, SeekErrorKind, decode_error, seek_error, unsupported_error};
use symphonia::core::formats::{Cue, FormatOptions, FormatReader, Packet, SeekMode, SeekTo, SeekedTo, Track};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{Metadata, MetadataLog};
use symphonia::core::units::TimeBase;
use symphonia::default::codecs::AacDecoder;
use symphonia::default::formats::MkvReader;

use crate::buffer::Buffer;

/// Opus always decodes at 48 kHz.
const RATE: u32 = 48_000;
/// The longest Opus packet: 120 ms at 48 kHz, per channel.
const MAX_FRAME: usize = 5760;
/// Where WebM's end trim is looked for.
const TAIL_BYTES: usize = 8192;

/// The decoder of a file YouTube sends (WebM with Opus, else MP4 with AAC). Waits for the
/// start of it.
pub fn file(buffer: &Buffer) -> std::result::Result<StreamDecoder, String> {
    let webm = buffer.block(0).map_err(|e| e.to_string())?.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]);
    if !webm {
        return StreamDecoder::source(Box::new(buffer.reader()), "m4a");
    }
    let mss = MediaSourceStream::new(Box::new(buffer.reader()), Default::default());
    let format = MkvReader::try_new(mss, &FormatOptions::default()).map_err(|e| format!("webm: {e}"))?;
    let track = format.tracks().iter().find(|t| t.codec_params.codec == CODEC_TYPE_OPUS).ok_or("no Opus track")?;
    let decoder = Opus::try_new(&track.codec_params, &DecoderOptions::default()).map_err(|e| format!("opus: {e}"))?;
    let format = Webm { inner: format, buffer: buffer.clone(), pending: None, ended: None };
    StreamDecoder::from_parts(Box::new(format), Box::new(decoder))
}

/// The decoder of HLS segments, which start at `starts` (s).
pub fn segments(buffer: &Buffer, starts: Vec<f64>) -> std::result::Result<StreamDecoder, String> {
    let format = Hls::new(buffer.clone(), starts)?;
    let decoder = AacDecoder::try_new(&format.tracks[0].codec_params, &DecoderOptions::default()).map_err(|e| format!("aac: {e}"))?;
    StreamDecoder::from_parts(Box::new(format), Box::new(decoder))
}

/// Symphonia's WebM reader, a packet ahead of it: the last one is cut where the song ends,
/// which that reader leaves out (`DiscardPadding`).
struct Webm {
    inner: MkvReader,
    buffer: Buffer,
    pending: Option<Packet>,
    ended: Option<Error>,
}

impl FormatReader for Webm {
    fn try_new(_: MediaSourceStream, _: &FormatOptions) -> Result<Self> {
        unsupported_error("opened through media::file")
    }
    fn cues(&self) -> &[Cue] {
        self.inner.cues()
    }
    fn metadata(&mut self) -> Metadata<'_> {
        self.inner.metadata()
    }
    fn tracks(&self) -> &[Track] {
        self.inner.tracks()
    }
    fn seek(&mut self, mode: SeekMode, to: SeekTo) -> Result<SeekedTo> {
        self.pending = None;
        self.ended = None;
        self.inner.seek(mode, to)
    }
    fn next_packet(&mut self) -> Result<Packet> {
        let mut packet = match (self.pending.take(), self.ended.take()) {
            (Some(p), ended) => {
                self.ended = ended;
                p
            }
            (None, Some(e)) => return Err(e),
            (None, None) => self.inner.next_packet()?,
        };
        if self.ended.is_none() {
            match self.inner.next_packet() {
                Ok(p) => self.pending = Some(p),
                Err(e) => {
                    if matches!(&e, Error::IoError(e) if e.kind() == std::io::ErrorKind::UnexpectedEof) {
                        packet.trim_end = discard_padding_frames(&self.buffer.tail(TAIL_BYTES), &packet.data) as u32;
                    }
                    self.ended = Some(e);
                }
            }
        }
        Ok(packet)
    }
    fn into_inner(self: Box<Self>) -> MediaSourceStream {
        Box::new(self.inner).into_inner()
    }
}

/// Opus, which Symphonia has no decoder for.
struct Opus {
    decoder: OpusDecoder,
    params: CodecParameters,
    channels: usize,
    /// The encoder's delay, dropped from the song's first packet.
    pre_skip: usize,
    pcm: Vec<f32>,
    out: AudioBuffer<f32>,
}

fn layout(channels: usize) -> Channels {
    if channels == 1 { Channels::FRONT_LEFT } else { Channels::FRONT_LEFT | Channels::FRONT_RIGHT }
}

impl Decoder for Opus {
    fn try_new(params: &CodecParameters, _: &DecoderOptions) -> Result<Self> {
        // OpusHead (RFC 7845 §5.1): channel count at byte 9, pre-skip at 10-11.
        let head = params.extra_data.as_deref().unwrap_or_default();
        let channels = head.get(9).map_or(2, |&c| c as usize);
        if !matches!(channels, 1 | 2) {
            return unsupported_error("only mono and stereo Opus");
        }
        let pre_skip = head.get(10..12).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize);
        let Ok(decoder) = OpusDecoder::new(RATE as i32, channels) else { return unsupported_error("opus") };
        Ok(Self {
            decoder,
            params: params.clone(),
            channels,
            pre_skip,
            pcm: vec![0.0; MAX_FRAME * channels],
            out: AudioBuffer::new(MAX_FRAME as u64, SignalSpec::new(RATE, layout(channels))),
        })
    }
    fn supported_codecs() -> &'static [CodecDescriptor] {
        &[]
    }
    fn reset(&mut self) {
        // A fresh one: nothing from before a jump carries over.
        if let Ok(d) = OpusDecoder::new(RATE as i32, self.channels) {
            self.decoder = d;
        }
    }
    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }
    fn decode(&mut self, packet: &Packet) -> Result<AudioBufferRef<'_>> {
        self.out.clear();
        let Ok(n) = self.decoder.decode(&packet.data, MAX_FRAME, &mut self.pcm) else { return decode_error("opus: damaged packet") };
        let end = n.saturating_sub(packet.trim_end as usize);
        let from = if packet.ts() <= self.params.start_ts { self.pre_skip.min(end) } else { 0 };
        self.out.render_reserved(Some(end - from));
        for c in 0..self.channels {
            for (to, frame) in self.out.chan_mut(c).iter_mut().zip(self.pcm[from * self.channels..end * self.channels].chunks_exact(self.channels)) {
                *to = frame[c];
            }
        }
        Ok(self.out.as_audio_buffer_ref())
    }
    fn finalize(&mut self) -> FinalizeResult {
        Default::default()
    }
    fn last_decoded(&self) -> AudioBufferRef<'_> {
        self.out.as_audio_buffer_ref()
    }
}

/// AAC frames in HLS segments (ADTS after an ID3 tag with the segment's time).
struct Hls {
    buffer: Buffer,
    starts: Vec<f64>,
    tracks: Vec<Track>,
    metadata: MetadataLog,
    rate: u32,
    segment: usize,
    data: Bytes,
    off: usize,
    /// The first segment's ID3 time: the others' are taken relative to it.
    base: Option<f64>,
    ts: u64,
}

impl Hls {
    fn new(buffer: Buffer, starts: Vec<f64>) -> std::result::Result<Self, String> {
        let data = buffer.block(0).map_err(|e| e.to_string())?;
        let (off, base) = id3(&data);
        let first = (off..data.len().min(off + 4096)).find_map(|o| adts_at(&data, o)).ok_or("no AAC frames in the first HLS segment")?;
        if !matches!(first.channels, 1 | 2) {
            return Err("only mono and stereo AAC".into());
        }
        let mut params = CodecParameters::new();
        params.for_codec(CODEC_TYPE_AAC).with_sample_rate(first.rate).with_channels(layout(first.channels as usize)).with_time_base(TimeBase::new(1, first.rate));
        let rate = first.rate;
        Ok(Self { buffer, starts, tracks: vec![Track::new(0, params)], metadata: Default::default(), rate, segment: 0, data, off, base, ts: 0 })
    }

    /// Goes to the start of segment `k`.
    fn load(&mut self, k: usize) -> Result<()> {
        self.data = self.buffer.block(k)?;
        self.segment = k;
        let (off, time) = id3(&self.data);
        self.off = off;
        let start = match (time, self.base) {
            (Some(t), Some(b)) => t - b,
            _ => self.starts[k],
        };
        self.ts = (start.max(0.0) * self.rate as f64).round() as u64;
        Ok(())
    }
}

impl FormatReader for Hls {
    fn try_new(_: MediaSourceStream, _: &FormatOptions) -> Result<Self> {
        unsupported_error("opened through media::segments")
    }
    fn cues(&self) -> &[Cue] {
        &[]
    }
    fn metadata(&mut self) -> Metadata<'_> {
        self.metadata.metadata()
    }
    fn tracks(&self) -> &[Track] {
        &self.tracks
    }
    fn seek(&mut self, _: SeekMode, to: SeekTo) -> Result<SeekedTo> {
        let wanted = match to {
            SeekTo::TimeStamp { ts, .. } => ts,
            SeekTo::Time { time, .. } => ((time.seconds as f64 + time.frac) * self.rate as f64) as u64,
        };
        if self.starts.is_empty() {
            return seek_error(SeekErrorKind::Unseekable);
        }
        let at = wanted as f64 / self.rate as f64;
        let k = self.starts.partition_point(|&s| s <= at).saturating_sub(1);
        self.load(k)?;
        // The playlist's times are rounded: the segment may really start just after.
        if self.ts > wanted && k > 0 {
            self.load(k - 1)?;
        }
        Ok(SeekedTo { track_id: 0, required_ts: wanted, actual_ts: self.ts })
    }
    fn next_packet(&mut self) -> Result<Packet> {
        loop {
            if let Some(f) = adts_at(&self.data, self.off) {
                self.off = f.next;
                let packet = Packet::new_from_slice(0, self.ts, FRAME, &self.data[f.payload]);
                self.ts += FRAME;
                return Ok(packet);
            }
            // A damaged frame: pick up at the next sync word, or go on to the next segment.
            let resync = (self.off + 1..self.data.len().saturating_sub(1)).find(|&i| self.data[i] == 0xFF && self.data[i + 1] & 0xF6 == 0xF0);
            match resync {
                Some(i) => self.off = i,
                None if self.segment + 1 >= self.starts.len() => return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into()),
                None => self.load(self.segment + 1)?,
            }
        }
    }
    fn into_inner(self: Box<Self>) -> MediaSourceStream {
        MediaSourceStream::new(Box::new(std::io::Cursor::new(Vec::new())), Default::default())
    }
}

/// AAC's sample rates, by ADTS index.
const RATES: [u32; 13] = [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];
/// Samples per AAC frame, per channel.
const FRAME: u64 = 1024;
/// The ID3 frame owner that carries a segment's start (a 33-bit, 90 kHz MPEG timestamp).
const TIMESTAMP_OWNER: &[u8] = b"com.apple.streaming.transportStreamTimestamp\0";

/// One ADTS frame in a segment.
#[derive(Debug, PartialEq)]
struct Adts {
    payload: std::ops::Range<usize>,
    rate: u32,
    channels: u16,
    /// Where the next frame starts.
    next: usize,
}

/// The ADTS frame at `off` in `data`, if one starts there and fits.
fn adts_at(data: &[u8], off: usize) -> Option<Adts> {
    let h = data.get(off..off + 7)?;
    // Sync word, then layer 0.
    if h[0] != 0xFF || h[1] & 0xF6 != 0xF0 {
        return None;
    }
    // Without CRC protection the header is 7 bytes, with it 9.
    let header = if h[1] & 1 == 1 { 7 } else { 9 };
    let rate = *RATES.get(((h[2] >> 2) & 0xF) as usize)?;
    let channels = (((h[2] & 1) << 2) | (h[3] >> 6)) as u16;
    let len = (((h[3] & 3) as usize) << 11) | ((h[4] as usize) << 3) | ((h[5] as usize) >> 5);
    // One AAC frame per ADTS frame, as YouTube writes them.
    if len < header || off + len > data.len() || h[6] & 3 != 0 {
        return None;
    }
    Some(Adts { payload: off + header..off + len, rate, channels, next: off + len })
}

/// Where a segment's frames start (after its ID3 tag), and the start time the tag gives.
fn id3(data: &[u8]) -> (usize, Option<f64>) {
    if data.len() < 10 || &data[..3] != b"ID3" {
        return (0, None);
    }
    let size = data[6..10].iter().fold(0usize, |n, &b| (n << 7) | (b & 0x7F) as usize);
    let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
    let end = (10 + size + footer).min(data.len());
    let tag = &data[10..end];
    let ts = tag.windows(TIMESTAMP_OWNER.len()).position(|w| w == TIMESTAMP_OWNER).and_then(|i| {
        let b = tag.get(i + TIMESTAMP_OWNER.len()..i + TIMESTAMP_OWNER.len() + 8)?;
        let pts = u64::from_be_bytes(b.try_into().ok()?) & ((1 << 33) - 1);
        Some(pts as f64 / 90_000.0)
    });
    (end, ts)
}

/// Reads an EBML VINT: element ID (`keep_marker = true`, up to 4 bytes) or data size
/// (`keep_marker = false`, up to 8 bytes, rejecting unknown all-ones lengths).
fn ebml_vint(bytes: &[u8], keep_marker: bool) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    let len = first.leading_zeros() as usize + 1;
    let max_len = if keep_marker { 4 } else { 8 };
    if len > max_len || bytes.len() < len {
        return None;
    }
    let mask = if keep_marker { 0xFF } else if len == 8 { 0 } else { (1u8 << (8 - len)) - 1 };
    let val = bytes[1..len].iter().fold((first & mask) as u64, |v, &b| (v << 8) | b as u64);
    if !keep_marker && val == (1u64 << (7 * len)) - 1 {
        return None;
    }
    Some((val, len))
}

/// Parses one Matroska `BlockGroup` body (`0xA0`); returns trailing 48 kHz frames to trim
/// if its `Block` (`0xA1`) carries `last_packet`.
fn parse_block_group(mut body: &[u8], last_packet: &[u8]) -> Option<usize> {
    let (mut matched, mut discard_ns) = (false, None);
    while !body.is_empty() {
        let (id, id_len) = ebml_vint(body, true)?;
        let (len, sz_len) = ebml_vint(&body[id_len..], false)?;
        let len = usize::try_from(len).ok()?;
        let data = body.get(id_len + sz_len..id_len + sz_len + len)?;
        body = &body[id_len + sz_len + len..];
        match id {
            0xA1 => {
                // Block header: TrackNumber VINT (1..=4) + 2-byte timecode + 1-byte flags.
                if let Some((_, tn)) = ebml_vint(data, false)
                    && tn <= 4
                    && data.get(tn + 3..) == Some(last_packet)
                {
                    matched = true;
                }
            }
            0x75A2 if !data.is_empty() && data.len() <= 8 => {
                let sign = if data[0] & 0x80 != 0 { -1i64 } else { 0 };
                discard_ns = Some(data.iter().fold(sign, |v, &b| (v << 8) | b as i64));
            }
            _ => {}
        }
    }
    matched.then(|| match discard_ns {
        Some(ns) if ns > 0 => ((ns as u128 * RATE as u128 + 500_000_000) / 1_000_000_000) as usize,
        _ => 0,
    })
}

/// Extracts trailing 48 kHz frames to trim from the last Opus packet by locating its
/// Matroska `BlockGroup` (`0xA0`) in `tail` and reading `DiscardPadding` (`0x75A2`, ns).
fn discard_padding_frames(tail: &[u8], last_packet: &[u8]) -> usize {
    if last_packet.is_empty() {
        return 0;
    }
    for i in (0..tail.len()).rev() {
        if tail[i] != 0xA0 {
            continue;
        }
        let Some((len, sz_len)) = ebml_vint(&tail[i + 1..], false) else { continue };
        let Some(body) = usize::try_from(len).ok().and_then(|l| tail.get(i + 1 + sz_len..i + 1 + sz_len + l)) else { continue };
        if let Some(frames) = parse_block_group(body, last_packet) {
            return frames;
        }
    }
    0
}

