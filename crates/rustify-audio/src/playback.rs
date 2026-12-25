use crate::eq::{EqRuntime, EqShared, EQ_BANDS};
use crate::tune::{Feed, Made};
use crate::{StreamDecoder, Tune};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const FADE_SECS: f32 = 0.12;

pub struct Player {
    inner: PlayerInner,
    /// Its output is stopped: nothing is sent, and the device may sleep.
    resting: AtomicBool,
}

enum PlayerInner {
    Full(FullInner),
    Stream(StreamInner),
}

struct FullInner {
    _stream: cpal::Stream,
    _device: cpal::Device,
    out_rate: u32,
    src_frames: u64,
    src_rate: u32,
    position: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    gain: Arc<AtomicU32>,
    eq: Arc<EqShared>,
    lost: Arc<AtomicBool>,
}

#[derive(Default)]
struct StreamQueue {
    samples: VecDeque<f32>,
    eof: bool,
    error: Option<String>,
    generation: u64,
    /// Where to jump, in milliseconds.
    target: f64,
    tune: Tune,
    /// The place in the song after the last sample, and what each frame moves it, in milliseconds.
    end: f64,
    per: f64,
    stop: bool,
}

struct StreamShared {
    queue: Mutex<StreamQueue>,
    wake: Condvar,
    /// Milliseconds, as the bits of an `f64`.
    position: AtomicU64,
    playing: AtomicBool,
    finished: AtomicBool,
    volume: AtomicU32,
    gain: AtomicU32,
    /// How many seconds the next fade takes, as the bits of an `f32`; 0 for the usual one.
    glide: AtomicU32,
    eq: Arc<EqShared>,
    facts: Mutex<crate::Facts>,
    /// The output went away under it: nothing more will be heard from this stream.
    lost: Arc<AtomicBool>,
}

struct StreamInner {
    _stream: cpal::Stream,
    _device: cpal::Device,
    shared: Arc<StreamShared>,
    duration_ms: u64,
}

impl Drop for StreamInner {
    fn drop(&mut self) {
        if let Ok(mut q) = self.shared.queue.lock() {
            q.stop = true;
            self.shared.wake.notify_one();
        }
    }
}

/// If a damaged file makes the decoder fall over, the song ends with an error, instead of
/// staying silent forever.
struct Fallen(Arc<StreamShared>);
impl Drop for Fallen {
    fn drop(&mut self) {
        if thread::panicking() {
            let mut q = self.0.queue.lock().unwrap_or_else(|q| q.into_inner());
            q.error = Some("the decoder stopped".into());
            q.eof = true;
        }
    }
}

fn run_stream_producer(mut feed: Feed, shared: Arc<StreamShared>, out_rate: u32, out_channels: u16) {
    let _fallen = Fallen(shared.clone());
    let ch = out_channels as usize;
    let limit = (out_rate as usize / 4).max(1) * ch;
    let mut generation = 0;
    let mut made = Made::default();
    let mut gap = Gap::default();
    let mut study = crate::study::Study::new(out_rate);
    loop {
        let mut q = shared.queue.lock().unwrap();
        while !q.stop && generation == q.generation && (q.samples.len() >= limit || q.eof) {
            q = shared.wake.wait(q).unwrap();
        }
        if q.stop {
            return;
        }
        let current = q.generation;
        let target = q.target;
        let tune = q.tune;
        // In small steps, so that the first of them is ready soon.
        let space = ((limit - q.samples.len()) / ch).clamp(1, out_rate as usize / 40 + 1);
        drop(q);
        if current != generation {
            generation = current;
            gap = Gap::default();
            feed.seek((target * feed.source_rate() as f64 / 1000.) as u64);
        }
        // Everything is computed outside the callback's queue lock.
        feed.make(space, tune, &mut made);
        // Past the first seconds of a silence the rest is read and thrown away.
        let skipped = gap.over(&made.samples, out_rate as usize * ch) && shared.eq.trims_silence();
        // Only as it was made: faster or higher it would be another song.
        if tune == Tune::default() && study.hear(&made.samples, ch) {
            *shared.facts.lock().unwrap() = study.facts();
        }
        let mut q = shared.queue.lock().unwrap();
        if generation == q.generation {
            if !skipped {
                q.samples.extend(made.samples.iter().copied());
            }
            q.end = made.end * 1000. / feed.source_rate() as f64;
            q.per = made.per * 1000. / feed.source_rate() as f64;
            if made.done {
                // Stay asleep at EOF so repeat-one can seek back to the start.
                q.error = feed.error();
                q.eof = true;
            }
        }
    }
}

/// How long it has been silent.
#[derive(Default)]
struct Gap(usize);
impl Gap {
    /// Seconds of silence that are left as they are.
    const KEPT: usize = 3;
    /// Whether this piece falls past what is kept of a silence. `second` is its samples.
    fn over(&mut self, piece: &[f32], second: usize) -> bool {
        // Below -54 dB there is nothing to hear.
        if piece.is_empty() || piece.iter().any(|x| x.abs() > 0.002) {
            self.0 = 0;
            return false;
        }
        self.0 = self.0.saturating_add(piece.len());
        self.0 > second * Self::KEPT
    }
}

/// The output chosen, or the computer's own if that one isn't plugged in now.
fn output(id: Option<&str>) -> Result<(cpal::Device, cpal::SupportedStreamConfig), String> {
    let host = cpal::default_host();
    let mut failed = String::from("audio output device unavailable");
    // Right after headphones are pulled out Windows takes a moment to say what's next.
    for turn in 0..6 {
        if turn > 0 {
            thread::sleep(Duration::from_millis(180));
        }
        let chosen = id.and_then(|raw| raw.parse().ok()).and_then(|id| host.device_by_id(&id));
        for device in chosen.into_iter().chain(host.default_output_device()) {
            match device.default_output_config() {
                Ok(config) => return Ok((device, config)),
                Err(e) => failed = format!("default output config: {e}"),
            }
        }
    }
    Err(failed)
}
/// Notes when the stream is over because its output is: unplugged, changed or asleep.
fn watch(lost: &Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    use cpal::ErrorKind::{DeviceNotAvailable, HostUnavailable, StreamInvalidated};
    let lost = lost.clone();
    move |e| {
        if matches!(e.kind(), DeviceNotAvailable | HostUnavailable | StreamInvalidated) {
            lost.store(true, Ordering::Relaxed);
        }
        eprintln!("audio stream error: {e}");
    }
}

impl Player {
    /// Stable host ID and user-facing name of each local audio output.
    pub fn outputs() -> Vec<(String, String)> {
        let host = cpal::default_host();
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        devices
            .filter_map(|d| {
                Some((
                    d.id().ok()?.to_string(),
                    d.description().ok()?.name().to_owned(),
                ))
            })
            .collect()
    }

    pub fn play(samples: &[f32], sample_rate: u32, channels: u16) -> Result<Self, String> {
        Self::play_on(samples, sample_rate, channels, None)
    }

    pub fn play_on(
        samples: &[f32],
        sample_rate: u32,
        channels: u16,
        id: Option<&str>,
    ) -> Result<Self, String> {
        Self::play_with_eq(
            samples,
            sample_rate,
            channels,
            id,
            Arc::new(EqShared::new()),
        )
    }

    pub fn play_with_eq(
        samples: &[f32],
        sample_rate: u32,
        channels: u16,
        id: Option<&str>,
        eq: Arc<EqShared>,
    ) -> Result<Self, String> {
        Self::play_owned(samples.to_vec(), sample_rate, channels, id, eq, 1.)
    }

    pub fn play_owned(
        source: Vec<f32>,
        sample_rate: u32,
        channels: u16,
        id: Option<&str>,
        eq: Arc<EqShared>,
        initial_volume: f32,
    ) -> Result<Self, String> {
        let (device, supported) = output(id)?;
        let config: cpal::StreamConfig = supported.config();
        let out_rate = config.sample_rate;
        let out_channels = config.channels;
        let src_channels = channels.max(1) as usize;
        let src_rate = sample_rate.max(1);
        let src_frames = (source.len() / src_channels) as u64;
        let total_out_frames = src_frames as u64 * out_rate as u64 / src_rate as u64;
        let ratio = src_rate as f64 / out_rate as f64;
        let position = Arc::new(AtomicU64::new(0));
        let playing = Arc::new(AtomicBool::new(true));
        let finished = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicBool::new(false));
        let volume = Arc::new(AtomicU32::new(initial_volume.clamp(0., 1.5).to_bits()));
        let gain = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let pos = position.clone();
        let plying = playing.clone();
        let fin = finished.clone();
        let vol = volume.clone();
        let gain_state = gain.clone();
        let eq_rt = eq.clone();
        let fade_step = 1.0 / (FADE_SECS * out_rate.max(1) as f32).max(1.0);
        let mut fx = EqRuntime::new(eq_rt, out_rate as f32, out_channels as usize);
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [f32], _| {
                    fx.begin_buffer();
                    let frames = output.len() / out_channels as usize;
                    let out_ch = out_channels as usize;
                    let playing_now = plying.load(Ordering::Relaxed);
                    let mut fade = f32::from_bits(gain_state.load(Ordering::Relaxed));
                    if !playing_now && fade <= 0.0001 {
                        gain_state.store(0f32.to_bits(), Ordering::Relaxed);
                        for x in output.iter_mut() {
                            *x = 0.0;
                        }
                        return;
                    }
                    let target = if playing_now { 1.0 } else { 0.0 };
                    let volume = f32::from_bits(vol.load(Ordering::Relaxed));
                    let mut frame = pos.load(Ordering::Relaxed);
                    for i in 0..frames {
                        if !playing_now && fade <= 0.0001 {
                            for x in &mut output[i * out_ch..] {
                                *x = 0.0;
                            }
                            break;
                        }
                        if fade < target {
                            fade = (fade + fade_step).min(target);
                        } else if fade > target {
                            fade = (fade - fade_step).max(target);
                        }
                        if !playing_now && fade <= 0.0001 {
                            for x in &mut output[i * out_ch..] {
                                *x = 0.0;
                            }
                            break;
                        }
                        if frame >= total_out_frames {
                            fin.store(true, Ordering::Relaxed);
                            for x in &mut output[i * out_ch..] {
                                *x = 0.0;
                            }
                            break;
                        }
                        let src_pos = frame as f64 * ratio;
                        let i0 = src_pos.floor() as u64;
                        let frac = (src_pos - i0 as f64) as f32;
                        let i1 = (i0 + 1).min(src_frames.saturating_sub(1));
                        let base0 = i0 as usize * src_channels;
                        let base1 = i1 as usize * src_channels;
                        let effective = volume * fade;
                        for c in 0..out_ch {
                            let sc = c % src_channels;
                            let s0 = *source.get(base0 + sc).unwrap_or(&0.0);
                            let s1 = *source.get(base1 + sc).unwrap_or(&s0);
                            output[i * out_ch + c] = s0 + (s1 - s0) * frac;
                        }
                        fx.frame(&mut output[i * out_ch..(i + 1) * out_ch], effective);
                        frame += 1;
                    }
                    pos.store(frame, Ordering::Relaxed);
                    gain_state.store(fade.to_bits(), Ordering::Relaxed);
                },
                watch(&lost),
                None,
            )
            .map_err(|e| format!("build output stream: {e}"))?;
        stream.play().map_err(|e| format!("play stream: {e}"))?;
        Ok(Self {
            resting: AtomicBool::new(false),
            inner: PlayerInner::Full(FullInner {
                _stream: stream,
                _device: device,
                out_rate,
                src_frames,
                src_rate,
                position,
                playing,
                finished,
                volume,
                gain,
                eq,
                lost,
            }),
        })
    }

    /// Decode and resample on a worker, buffering at most 250 ms of output.
    pub fn play_stream(data: Arc<Vec<u8>>, duration_ms: u64) -> Result<Self, String> {
        Self::play_stream_on(data, duration_ms, None)
    }

    pub fn play_stream_on(
        data: Arc<Vec<u8>>,
        duration_ms: u64,
        id: Option<&str>,
    ) -> Result<Self, String> {
        Self::play_stream_with_eq(data, duration_ms, id, Arc::new(EqShared::new()))
    }

    pub fn play_stream_with_eq(
        data: Arc<Vec<u8>>,
        duration_ms: u64,
        id: Option<&str>,
        eq: Arc<EqShared>,
    ) -> Result<Self, String> {
        Self::play_decoder(StreamDecoder::audio(data)?, duration_ms, id, eq, 1., Tune::default(), 0)
    }

    /// Starts at `from`, in ms.
    pub fn play_decoder(
        reader: StreamDecoder,
        duration_ms: u64,
        id: Option<&str>,
        eq: Arc<EqShared>,
        initial_volume: f32,
        tune: Tune,
        from: u64,
    ) -> Result<Self, String> {
        let duration_ms = if duration_ms == 0 {
            reader.duration_ms
        } else {
            duration_ms
        };
        let (device, supported) = output(id)?;
        let config: cpal::StreamConfig = supported.config();
        let out_rate = config.sample_rate;
        let out_channels = config.channels;
        let shared = Arc::new(StreamShared {
            queue: Mutex::new(StreamQueue {
                samples: VecDeque::with_capacity(
                    (out_rate as usize / 4).max(1) * out_channels as usize,
                ),
                tune,
                target: from as f64,
                // Its worker begins by going there.
                generation: u64::from(from > 0),
                ..Default::default()
            }),
            wake: Condvar::new(),
            position: AtomicU64::new((from as f64).to_bits()),
            playing: AtomicBool::new(true),
            finished: AtomicBool::new(false),
            volume: AtomicU32::new(initial_volume.clamp(0., 1.5).to_bits()),
            gain: AtomicU32::new(0.0f32.to_bits()),
            glide: AtomicU32::new(0),
            eq,
            facts: Default::default(),
            lost: Default::default(),
        });
        let sh = shared.clone();
        let out_ch = out_channels.max(1) as usize;
        let eq_rt = shared.eq.clone();
        let mut fx = EqRuntime::new(eq_rt, out_rate as f32, out_ch);
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [f32], _| {
                    fx.begin_buffer();
                    let frames = output.len() / out_ch;
                    let playing_now = sh.playing.load(Ordering::Relaxed);
                    let mut fade = f32::from_bits(sh.gain.load(Ordering::Relaxed));
                    let glide = f32::from_bits(sh.glide.load(Ordering::Relaxed));
                    let fade_step = 1.0 / (if glide > 0. { glide } else { FADE_SECS } * out_rate.max(1) as f32).max(1.0);
                    if !playing_now && fade <= 0.0001 {
                        sh.gain.store(0f32.to_bits(), Ordering::Relaxed);
                        for x in output.iter_mut() {
                            *x = 0.0;
                        }
                        return;
                    }
                    let target = if playing_now { 1.0 } else { 0.0 };
                    let volume = f32::from_bits(sh.volume.load(Ordering::Relaxed));
                    let wanted = if playing_now {
                        frames
                    } else {
                        frames.min((fade / fade_step).ceil() as usize)
                    };
                    let Ok(mut q) = sh.queue.lock() else {
                        output.fill(0.);
                        return;
                    };
                    let before = q.samples.len();
                    let count = before.min(wanted * out_ch);
                    let (a, b) = q.samples.as_slices();
                    let first = a.len().min(count);
                    output[..first].copy_from_slice(&a[..first]);
                    output[first..count].copy_from_slice(&b[..count - first]);
                    q.samples.drain(..count);
                    if count > 0 {
                        let at = q.end - (q.samples.len() / out_ch) as f64 * q.per;
                        sh.position.store(at.max(0.).to_bits(), Ordering::Relaxed);
                    }
                    if q.eof && q.samples.is_empty() && playing_now {
                        sh.finished.store(true, Ordering::Relaxed);
                    }
                    let low = (out_rate as usize / 8) * out_ch;
                    if before > low && q.samples.len() <= low {
                        sh.wake.notify_one();
                    }
                    drop(q);
                    output[count..].fill(0.);
                    for frame in output[..count].chunks_exact_mut(out_ch) {
                        fade = if playing_now {
                            (fade + fade_step).min(target)
                        } else {
                            (fade - fade_step).max(target)
                        };
                        fx.frame(frame, volume * fade);
                    }
                    if !playing_now && count < wanted * out_ch {
                        fade = 0.;
                    }
                    sh.gain.store(fade.to_bits(), Ordering::Relaxed);
                    if glide > 0. && fade == target {
                        sh.glide.store(0, Ordering::Relaxed);
                    }
                },
                watch(&shared.lost),
                None,
            )
            .map_err(|e| format!("build output stream: {e}"))?;
        stream.play().map_err(|e| format!("play stream: {e}"))?;
        let producer_shared = shared.clone();
        let feed = Feed::new(reader, out_rate, out_channels as usize);
        thread::spawn(move || run_stream_producer(feed, producer_shared, out_rate, out_channels));
        Ok(Self {
            resting: AtomicBool::new(false),
            inner: PlayerInner::Stream(StreamInner {
                _stream: stream,
                _device: device,
                shared,
                duration_ms,
            }),
        })
    }

    pub fn set_volume(&self, value: f32) {
        let bits = value.clamp(0.0, 1.5).to_bits();
        match &self.inner {
            PlayerInner::Full(f) => f.volume.store(bits, Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.volume.store(bits, Ordering::Relaxed),
        }
    }

    /// Changes the speed and the pitch without stopping.
    pub fn set_tune(&self, tune: Tune) {
        if let PlayerInner::Stream(s) = &self.inner {
            if let Ok(mut q) = s.shared.queue.lock() {
                q.tune = tune;
            }
        }
    }

    pub fn volume(&self) -> f32 {
        let bits = match &self.inner {
            PlayerInner::Full(f) => f.volume.load(Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.volume.load(Ordering::Relaxed),
        };
        f32::from_bits(bits)
    }

    /// Updates the six-band equalizer; changes are picked up smoothly by the
    /// realtime callback without restarting playback.
    pub fn set_equalizer(&self, enabled: bool, gains: &[f32; EQ_BANDS]) {
        match &self.inner {
            PlayerInner::Full(f) => f.eq.set(enabled, gains),
            PlayerInner::Stream(s) => s.shared.eq.set(enabled, gains),
        }
    }

    /// What's been measured of the song so far.
    pub fn facts(&self) -> crate::Facts {
        match &self.inner {
            PlayerInner::Stream(s) => s.shared.facts.lock().map(|f| *f).unwrap_or_default(),
            _ => Default::default(),
        }
    }
    pub fn position_ms(&self) -> u64 {
        match &self.inner {
            PlayerInner::Full(f) => {
                f.position.load(Ordering::Relaxed) * 1000 / f.out_rate.max(1) as u64
            }
            PlayerInner::Stream(s) => {
                f64::from_bits(s.shared.position.load(Ordering::Relaxed)) as u64
            }
        }
    }

    pub fn total_ms(&self) -> u64 {
        match &self.inner {
            PlayerInner::Full(f) => f.src_frames * 1000 / f.src_rate.max(1) as u64,
            PlayerInner::Stream(s) => s.duration_ms,
        }
    }

    /// Whether the output this was playing on is gone, and it has to be opened again.
    pub fn lost(&self) -> bool {
        match &self.inner {
            PlayerInner::Full(f) => f.lost.load(Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.lost.load(Ordering::Relaxed),
        }
    }

    pub fn is_finished(&self) -> bool {
        match &self.inner {
            PlayerInner::Full(f) => f.finished.load(Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.finished.load(Ordering::Relaxed),
        }
    }

    pub fn stream_error(&self) -> Option<String> {
        match &self.inner {
            PlayerInner::Stream(s) => s.shared.queue.lock().ok()?.error.clone(),
            PlayerInner::Full(_) => None,
        }
    }

    /// Stops the output of a player that's paused and already silent. A stream left running,
    /// even with silence, keeps a phone's audio hardware awake and drains its battery.
    pub fn rest(&self) {
        let (playing, gain) = match &self.inner {
            PlayerInner::Full(f) => (f.playing.load(Ordering::Relaxed), f.gain.load(Ordering::Relaxed)),
            PlayerInner::Stream(s) => (s.shared.playing.load(Ordering::Relaxed), s.shared.gain.load(Ordering::Relaxed)),
        };
        if !playing && f32::from_bits(gain) <= 0.0001 && !self.resting.load(Ordering::Relaxed) && self.stream().pause().is_ok() {
            self.resting.store(true, Ordering::Relaxed);
        }
    }
    fn stream(&self) -> &cpal::Stream {
        match &self.inner {
            PlayerInner::Full(f) => &f._stream,
            PlayerInner::Stream(s) => &s._stream,
        }
    }
    fn rouse(&self) {
        if self.resting.swap(false, Ordering::Relaxed) && self.stream().play().is_err() {
            // It can't be started again: it's opened anew, as when the output goes away.
            match &self.inner {
                PlayerInner::Full(f) => f.lost.store(true, Ordering::Relaxed),
                PlayerInner::Stream(s) => s.shared.lost.store(true, Ordering::Relaxed),
            }
        }
    }

    pub fn toggle_pause(&self) -> bool {
        self.rouse();
        match &self.inner {
            PlayerInner::Full(f) => {
                let now = !f.playing.load(Ordering::Relaxed);
                f.playing.store(now, Ordering::Relaxed);
                now
            }
            PlayerInner::Stream(s) => {
                let now = !s.shared.playing.load(Ordering::Relaxed);
                s.shared.playing.store(now, Ordering::Relaxed);
                now
            }
        }
    }

    pub fn pause(&self) {
        match &self.inner {
            PlayerInner::Full(f) => f.playing.store(false, Ordering::Relaxed),
            PlayerInner::Stream(s) => {
                s.shared.glide.store(0, Ordering::Relaxed);
                s.shared.playing.store(false, Ordering::Relaxed)
            }
        }
    }
    /// Comes in little by little.
    pub fn rise(&self, secs: f32) {
        if let PlayerInner::Stream(s) = &self.inner {
            s.shared.glide.store(secs.max(0.).to_bits(), Ordering::Relaxed);
        }
    }
    /// Goes out little by little, while another one comes in.
    pub fn fall(&self, secs: f32) {
        self.pause();
        if let PlayerInner::Stream(s) = &self.inner {
            s.shared.glide.store(secs.max(0.).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn resume(&self) {
        self.rouse();
        match &self.inner {
            PlayerInner::Full(f) => f.playing.store(true, Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.playing.store(true, Ordering::Relaxed),
        }
    }

    /// Fades the current output to silence without cutting the waveform, then
    /// waits up to `wait` for the audio callback to reach zero gain.
    pub fn fade_out(&self, wait: Duration) {
        match &self.inner {
            PlayerInner::Full(f) => f.playing.store(false, Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.playing.store(false, Ordering::Relaxed),
        }
        let start = Instant::now();
        while start.elapsed() < wait {
            let gain = match &self.inner {
                PlayerInner::Full(f) => f32::from_bits(f.gain.load(Ordering::Relaxed)),
                PlayerInner::Stream(s) => f32::from_bits(s.shared.gain.load(Ordering::Relaxed)),
            };
            if gain <= 0.001 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn seek_ms(&self, ms: u64) -> Result<(), String> {
        match &self.inner {
            PlayerInner::Full(f) => {
                let total_out = f.src_frames * f.out_rate as u64 / f.src_rate as u64;
                let frame = (ms * f.out_rate as u64 / 1000).min(total_out);
                f.position.store(frame, Ordering::Relaxed);
                f.finished.store(false, Ordering::Relaxed);
                Ok(())
            }
            PlayerInner::Stream(s) => {
                let target = if s.duration_ms > 0 { ms.min(s.duration_ms) } else { ms } as f64;
                let mut q = s
                    .shared
                    .queue
                    .lock()
                    .map_err(|_| "audio queue unavailable")?;
                q.samples.clear();
                s.shared.position.store(target.to_bits(), Ordering::Relaxed);
                q.target = target;
                q.eof = false;
                q.error = None;
                s.shared.finished.store(false, Ordering::Relaxed);
                q.generation = q.generation.wrapping_add(1);
                s.shared.wake.notify_one();
                Ok(())
            }
        }
    }
}

#[test]
fn only_a_long_silence_is_cut() {
    let (mut gap, quiet, loud) = (Gap::default(), [0f32; 100], [0.5f32; 100]);
    assert!((0..30).all(|_| !gap.over(&quiet, 1000)));
    assert!(gap.over(&quiet, 1000));
    assert!(!gap.over(&loud, 1000) && !gap.over(&quiet, 1000));
}
