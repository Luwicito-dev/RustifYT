//! Changes the speed and the pitch of music, each on its own.

use std::ffi::c_int;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

extern "C" {
    fn rustify_stretch_new(channels: c_int, rate: f32) -> *mut Raw;
    fn rustify_stretch_free(s: *mut Raw);
    fn rustify_stretch_input_latency(s: *const Raw) -> c_int;
    fn rustify_stretch_output_latency(s: *const Raw) -> c_int;
    fn rustify_stretch_pitch(s: *mut Raw, semitones: f32, tonality: f32, voice: c_int);
    fn rustify_stretch_process(s: *mut Raw, channels: c_int, input: *const f32, n: c_int, output: *mut f32, m: c_int);
}

pub struct Stretch {
    raw: *mut Raw,
    channels: usize,
    rate: f32,
}

// It's only ever used by its owner.
unsafe impl Send for Stretch {}

impl Stretch {
    pub fn new(channels: usize, rate: u32) -> Self {
        assert!(channels > 0 && rate > 0);
        let raw = unsafe { rustify_stretch_new(channels as c_int, rate as f32) };
        Self { raw, channels, rate: rate as f32 }
    }
    /// How many frames ahead of what it's working on the input goes.
    pub fn input_latency(&self) -> usize {
        unsafe { rustify_stretch_input_latency(self.raw) as usize }
    }
    /// How many frames behind it the output comes.
    pub fn output_latency(&self) -> usize {
        unsafe { rustify_stretch_output_latency(self.raw) as usize }
    }
    /// Above 8 kHz it moves less: the air of a recording keeps its place.
    /// With `voice`, singers keep the size of their mouth: higher, but not like a cartoon.
    pub fn set_pitch(&mut self, semitones: f32, voice: bool) {
        unsafe { rustify_stretch_pitch(self.raw, semitones, 8000. / self.rate, voice as c_int) }
    }
    /// Takes all the input and fills all the output, both interleaved. The
    /// speed is how much longer one is than the other.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) {
        assert!(input.len() % self.channels == 0 && output.len() % self.channels == 0);
        let c = self.channels;
        unsafe {
            rustify_stretch_process(
                self.raw,
                c as c_int,
                input.as_ptr(),
                (input.len() / c) as c_int,
                output.as_mut_ptr(),
                (output.len() / c) as c_int,
            )
        }
    }
}

impl Drop for Stretch {
    fn drop(&mut self) {
        unsafe { rustify_stretch_free(self.raw) }
    }
}
