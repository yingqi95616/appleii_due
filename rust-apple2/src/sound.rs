//! Apple II speaker output.
//!
//! The Arduino sketch (`sound.ino`) toggles speaker pin 8 directly on every
//! `$C030` access. On the Apple II the speaker is a mechanical transducer
//! driven by that pin, so the CPU's toggle rate determines the pitch. Here we
//! follow the same model: every `$C030` access toggles the speaker level, and a
//! small synthesizer turns the timestamped toggles into an audio waveform.
//!
//! Audio is sent through a background thread, trying ALSA first (loaded at
//! runtime with `dlopen`) and falling back to a minimal native-protocol
//! PulseAudio client (`pulse.rs`). This lets WSLg/desktop systems without an
//! ALSA card still play the emulated beep without extra build dependencies.

use std::collections::VecDeque;
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Output sample rate in Hz.
const SAMPLE_RATE: u32 = 44_100;

/// Emulated CPU clock rate used for audio timing. The frontends execute
/// 17030 cycles per 60 Hz frame, i.e. exactly 1,021,800 cycles/second, so
/// tying audio to this rate avoids slowly drifting behind the sound server's
/// 44.1 kHz playback clock and underrunning.
const CPU_HZ: f64 = 1_021_800.0;

/// CPU cycles per audio sample. At 1.023 MHz / 44.1 kHz this is ~23.2 cycles.
const CYCLES_PER_SAMPLE: f64 = CPU_HZ / SAMPLE_RATE as f64;

/// Keep the synthesized square wave at a comfortable level.
const VOLUME: f32 = 0.25;

#[derive(Copy, Clone, Debug)]
struct SpeakerEvent {
    cycle: u64,
    state: bool,
}

/// Speaker state and audio synthesis for one Machine.
pub struct Sound {
    output: Option<AudioOutput>,
    events: VecDeque<SpeakerEvent>,
    next_sample_cycle: f64,
    speaker_level: bool,
    input_prev: f32,
    highpass: f32,
}

impl Sound {
    pub fn new() -> Self {
        Self {
            output: None,
            events: VecDeque::new(),
            next_sample_cycle: 0.0,
            speaker_level: true,
            input_prev: 1.0,
            highpass: 0.0,
        }
    }

    /// Start the host audio output. Safe to call when no audio device exists:
    /// in that case the emulator continues silently.
    pub fn enable(&mut self, cycle: u64, initial_level: bool) -> bool {
        if self.output.is_some() {
            return true;
        }
        if let Some(output) = AudioOutput::open() {
            self.output = Some(output);
            self.events.clear();
            self.next_sample_cycle = cycle as f64;
            self.speaker_level = initial_level;
            let x = if initial_level { 1.0 } else { -1.0 };
            self.input_prev = x;
            self.highpass = 0.0;
            true
        } else {
            false
        }
    }

    /// Record a speaker pin transition at the given CPU cycle.
    pub fn toggle(&mut self, cycle: u64, state: bool) {
        if self.output.is_some() {
            self.events.push_back(SpeakerEvent { cycle, state });
            // Normally rendered every frame; bound the queue if a frontend
            // never pumps it.
            if self.events.len() > 262_144 {
                self.events.pop_front();
            }
        }
    }

    /// Synthesize and enqueue all samples up to `cycle`.
    pub fn render(&mut self, cycle: u64) {
        if self.output.is_none() {
            return;
        }
        let target = cycle as f64;
        let mut samples = Vec::with_capacity(736);
        while self.next_sample_cycle + CYCLES_PER_SAMPLE <= target {
            samples.push(self.next_sample());
        }
        if !samples.is_empty() {
            if let Some(output) = &self.output {
                output.send(samples);
            }
        }
    }

    fn next_sample(&mut self) -> i16 {
        let start = self.next_sample_cycle;
        let end = start + CYCLES_PER_SAMPLE;
        let mut cursor = start;
        let mut high_time = 0.0f64;

        // Average the speaker level over this sample period. This behaves like
        // a box filter, preventing toggles faster than the sample rate from
        // aliasing into spurious audible tones.
        while let Some(ev) = self.events.front().copied() {
            let t = ev.cycle as f64;
            if t <= cursor {
                self.speaker_level = ev.state;
                self.events.pop_front();
                continue;
            }
            if t >= end {
                break;
            }
            if self.speaker_level {
                high_time += t - cursor;
            }
            self.speaker_level = ev.state;
            cursor = t;
            self.events.pop_front();
        }
        if self.speaker_level {
            high_time += end - cursor;
        }

        let level = (high_time / (end - start)) as f32; // 0.0 .. 1.0
        let x = level * 2.0 - 1.0;

        // A steady speaker pin produces no sound (DC is blocked), so remove
        // the DC component with a simple one-pole high-pass filter.
        self.highpass = x - self.input_prev + 0.995 * self.highpass;
        self.input_prev = x;
        self.next_sample_cycle = end;

        (self.highpass * VOLUME * i16::MAX as f32).clamp(-32768.0, 32767.0) as i16
    }
}

/// Sends synthesized PCM to the audio backend on a worker thread so a slow or
/// blocked audio device never stalls the emulator loop.
struct AudioOutput {
    tx: Option<SyncSender<Vec<i16>>>,
    handle: Option<JoinHandle<()>>,
}

/// Lazily opens a Pulse stream on the first sound, then keeps the stream open
/// but corked while idle. Corking prevents the server from feeding silence to
/// the sink during long quiet periods, while keeping the connection/stream
/// warm avoids the cold-start delay and frame hitch of reopening it.
struct PulseLazy {
    stream: Option<crate::pulse::Pulse>,
    corked: bool,
    last_sound: Instant,
    last_keepalive: Instant,
    keepalive_until: Option<Instant>,
}

impl PulseLazy {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            stream: None,
            corked: false,
            last_sound: now,
            last_keepalive: now,
            keepalive_until: None,
        }
    }

    fn play(&mut self, samples: &[i16]) -> bool {
        let has_sound = samples.iter().any(|&s| s != 0);
        if has_sound {
            if self.stream.is_none() {
                match crate::pulse::Pulse::open(SAMPLE_RATE) {
                    Ok(pulse) => {
                        self.stream = Some(pulse);
                        self.corked = false;
                    }
                    Err(_) => return true,
                }
            }
            if self.corked {
                if let Some(pulse) = &mut self.stream {
                    if !pulse.set_corked(false) {
                        self.stream = None;
                        self.corked = false;
                        return true;
                    }
                }
                self.corked = false;
            }
            self.last_sound = Instant::now();
            self.keepalive_until = None;
            if let Some(pulse) = &mut self.stream {
                if !pulse.play(samples) {
                    self.stream = None;
                }
            }
            return true;
        }

        if let Some(pulse) = &mut self.stream {
            if self.corked {
                // Keep the RDP sink/channel warm with a very short silent
                // pulse so the Windows audio path does not go cold after a
                // long silence.
                if self.last_keepalive.elapsed() >= Duration::from_millis(500) {
                    if !pulse.set_corked(false) {
                        self.stream = None;
                        self.corked = false;
                        return true;
                    }
                    self.corked = false;
                    self.last_keepalive = Instant::now();
                    self.keepalive_until = Some(Instant::now() + Duration::from_millis(25));
                    if !pulse.play(samples) {
                        self.stream = None;
                    }
                }
                return true;
            }

            if self.last_sound.elapsed() <= Duration::from_millis(150) {
                // Keep sending silence briefly so the sound tail drains.
                if !pulse.play(samples) {
                    self.stream = None;
                }
            } else if let Some(until) = self.keepalive_until {
                if Instant::now() < until {
                    if !pulse.play(samples) {
                        self.stream = None;
                    }
                } else if pulse.pending_empty() {
                    self.keepalive_until = None;
                    if !pulse.set_corked(true) {
                        self.stream = None;
                    } else {
                        self.corked = true;
                        self.last_keepalive = Instant::now();
                    }
                }
            } else if pulse.pending_empty() {
                if !pulse.set_corked(true) {
                    self.stream = None;
                } else {
                    self.corked = true;
                    self.last_keepalive = Instant::now();
                }
            }
        }
        true
    }

    fn pump(&mut self) -> bool {
        if let Some(pulse) = &mut self.stream {
            if !pulse.pump() {
                self.stream = None;
                self.corked = false;
                self.keepalive_until = None;
            }
        }
        true
    }

    fn finish(&mut self) {
        if let Some(pulse) = &mut self.stream {
            pulse.finish();
        }
        self.stream = None;
        self.corked = false;
        self.keepalive_until = None;
    }
}

fn alsa_available() -> bool {
    if let Ok(entries) = std::fs::read_dir("/dev/snd") {
        if entries.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("pcmC")
        }) {
            return true;
        }
    }
    if let Ok(cards) = std::fs::read_to_string("/proc/asound/cards") {
        if cards
            .lines()
            .any(|l| l.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit()))
        {
            return true;
        }
    }
    false
}

enum Backend {
    Alsa(Alsa),
    Pulse(PulseLazy),
}

impl Backend {
    fn open() -> Result<Self, String> {
        if alsa_available() {
            if let Ok(alsa) = Alsa::open() {
                return Ok(Self::Alsa(alsa));
            }
        }
        Ok(Self::Pulse(PulseLazy::new()))
    }

    fn play(&mut self, samples: &[i16]) -> bool {
        match self {
            Self::Alsa(alsa) => alsa.play(samples),
            Self::Pulse(pulse) => pulse.play(samples),
        }
    }

    fn pump(&mut self) -> bool {
        match self {
            Self::Alsa(_) => true,
            Self::Pulse(pulse) => pulse.pump(),
        }
    }

    fn finish(&mut self) {
        match self {
            Self::Alsa(alsa) => alsa.finish(),
            Self::Pulse(pulse) => pulse.finish(),
        }
    }
}

impl AudioOutput {
    fn open() -> Option<Self> {
        // A generous queue absorbs transient audio-thread stalls (stream
        // open/rotation, brief socket backpressure) without dropping frames.
        let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(32);
        let (ready_tx, ready_rx) = mpsc::channel::<bool>();
        let handle = thread::Builder::new()
            .name("apple2-audio".into())
            .spawn(move || match Backend::open() {
                Ok(mut backend) => {
                    let _ = ready_tx.send(true);
                    while let Ok(buf) = rx.recv() {
                        if !backend.play(&buf) {
                            break;
                        }
                        if !backend.pump() {
                            break;
                        }
                    }
                    backend.finish();
                }
                Err(_) => {
                    let _ = ready_tx.send(false);
                }
            })
            .ok()?;

        match ready_rx.recv_timeout(Duration::from_millis(500)) {
            Ok(true) => Some(Self {
                tx: Some(tx),
                handle: Some(handle),
            }),
            Ok(false) => {
                let _ = handle.join();
                None
            }
            Err(_) => None,
        }
    }

    fn send(&self, samples: Vec<i16>) {
        if let Some(tx) = &self.tx {
            // Drop a frame if the audio device is sufficiently behind; the
            // emulator must keep running in real time.
            let _ = tx.try_send(samples);
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "linux")]
mod alsa {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
    use std::ptr;

    use super::SAMPLE_RATE;

    // ALSA enum values from <alsa/pcm.h>.
    const SND_PCM_STREAM_PLAYBACK: c_int = 0;
    const SND_PCM_FORMAT_S16_LE: c_int = 2;
    const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

    type SndPcmOpen = unsafe extern "C" fn(
        *mut *mut c_void,
        *const c_char,
        c_int,
        c_int,
    ) -> c_int;
    type SndPcmSetParams = unsafe extern "C" fn(
        *mut c_void,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_int,
        c_uint,
    ) -> c_int;
    type SndPcmWritei = unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        c_ulong,
    ) -> c_long;
    type SndPcmRecover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
    type SndPcmDrain = unsafe extern "C" fn(*mut c_void) -> c_int;
    type SndPcmClose = unsafe extern "C" fn(*mut c_void) -> c_int;

    unsafe fn symbol<T: Copy>(lib: *mut c_void, name: &[u8]) -> Result<T, String> {
        let ptr = libc::dlsym(lib, name.as_ptr() as *const c_char);
        if ptr.is_null() {
            return Err("missing ALSA symbol".into());
        }
        Ok(std::mem::transmute_copy(&ptr))
    }

    /// Temporarily redirect stderr to /dev/null while probing ALSA. ALSA's
    /// library prints verbose diagnostics directly to stderr when the default
    /// PCM device or card 0 is missing, even when we handle the error.
    struct StderrSilencer {
        saved: c_int,
    }

    impl StderrSilencer {
        fn new() -> Option<Self> {
            unsafe {
                let saved = libc::dup(libc::STDERR_FILENO);
                if saved < 0 {
                    return None;
                }
                let devnull = libc::open(
                    b"/dev/null\0".as_ptr() as *const c_char,
                    libc::O_WRONLY,
                );
                if devnull < 0 {
                    libc::close(saved);
                    return None;
                }
                libc::dup2(devnull, libc::STDERR_FILENO);
                libc::close(devnull);
                Some(Self { saved })
            }
        }
    }

    impl Drop for StderrSilencer {
        fn drop(&mut self) {
            unsafe {
                libc::dup2(self.saved, libc::STDERR_FILENO);
                libc::close(self.saved);
            }
        }
    }

    pub struct Alsa {
        lib: *mut c_void,
        pcm: *mut c_void,
        writei: SndPcmWritei,
        recover: SndPcmRecover,
        drain: SndPcmDrain,
        close: SndPcmClose,
    }

    impl Alsa {
        pub fn open() -> Result<Self, String> {
            let _silence_stderr = StderrSilencer::new();
            unsafe {
                let mut lib = libc::dlopen(
                    b"libasound.so.2\0".as_ptr() as *const c_char,
                    libc::RTLD_NOW,
                );
                if lib.is_null() {
                    lib = libc::dlopen(
                        b"libasound.so\0".as_ptr() as *const c_char,
                        libc::RTLD_NOW,
                    );
                }
                if lib.is_null() {
                    return Err("libasound not available".into());
                }

                let open: SndPcmOpen = symbol(lib, b"snd_pcm_open\0")?;
                let set_params: SndPcmSetParams = symbol(lib, b"snd_pcm_set_params\0")?;
                let writei: SndPcmWritei = symbol(lib, b"snd_pcm_writei\0")?;
                let recover: SndPcmRecover = symbol(lib, b"snd_pcm_recover\0")?;
                let drain: SndPcmDrain = symbol(lib, b"snd_pcm_drain\0")?;
                let close: SndPcmClose = symbol(lib, b"snd_pcm_close\0")?;

                let device = CString::new("default").unwrap();
                let mut pcm = ptr::null_mut();
                let rc = open(
                    &mut pcm,
                    device.as_ptr(),
                    SND_PCM_STREAM_PLAYBACK,
                    0,
                );
                if rc < 0 || pcm.is_null() {
                    libc::dlclose(lib);
                    return Err(format!("snd_pcm_open failed ({rc})"));
                }

                let rc = set_params(
                    pcm,
                    SND_PCM_FORMAT_S16_LE,
                    SND_PCM_ACCESS_RW_INTERLEAVED,
                    1,
                    SAMPLE_RATE,
                    1,
                    60_000,
                );
                if rc < 0 {
                    close(pcm);
                    libc::dlclose(lib);
                    return Err(format!("snd_pcm_set_params failed ({rc})"));
                }

                Ok(Self {
                    lib,
                    pcm,
                    writei,
                    recover,
                    drain,
                    close,
                })
            }
        }

        pub fn play(&mut self, samples: &[i16]) -> bool {
            let mut offset = 0usize;
            while offset < samples.len() {
                let frames = (samples.len() - offset) as c_ulong;
                let ret = unsafe {
                    (self.writei)(
                        self.pcm,
                        samples[offset..].as_ptr() as *const c_void,
                        frames,
                    )
                };
                if ret < 0 {
                    let err = ret as c_int;
                    let rc = unsafe { (self.recover)(self.pcm, err, 1) };
                    if rc < 0 {
                        return false;
                    }
                    continue;
                }
                if ret == 0 {
                    return false;
                }
                offset += ret as usize;
            }
            true
        }

        pub fn finish(&mut self) {
            unsafe {
                (self.drain)(self.pcm);
            }
        }
    }

    impl Drop for Alsa {
        fn drop(&mut self) {
            unsafe {
                (self.close)(self.pcm);
                libc::dlclose(self.lib);
            }
        }
    }
}

#[cfg(target_os = "linux")]
use alsa::Alsa;

#[cfg(not(target_os = "linux"))]
struct Alsa;

#[cfg(not(target_os = "linux"))]
impl Alsa {
    fn open() -> Result<Self, String> {
        Err("audio output not implemented on this platform".into())
    }
    fn play(&mut self, _samples: &[i16]) -> bool {
        false
    }
    fn finish(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_levels(sound: &mut Sound, cycles: u64) -> Vec<i16> {
        let mut out = Vec::new();
        while sound.next_sample_cycle + CYCLES_PER_SAMPLE <= cycles as f64 {
            out.push(sound.next_sample());
        }
        out
    }

    #[test]
    fn steady_speaker_is_silent() {
        let mut sound = Sound::new();
        sound.speaker_level = true;
        sound.input_prev = 1.0;
        let samples = synth_levels(&mut sound, 100_000);
        assert!(!samples.is_empty());
        assert!(samples.iter().all(|&s| s == 0));
    }

    #[test]
    fn toggling_speaker_produces_waveform() {
        let mut sound = Sound::new();
        sound.speaker_level = true;
        sound.input_prev = 1.0;
        // Toggle every ~500 cycles (~1 kHz square wave for 1000 cycles).
        let mut state = true;
        let mut cycle = 0u64;
        while cycle < 200_000 {
            state = !state;
            sound.events.push_back(SpeakerEvent { cycle, state });
            cycle += 511;
        }
        let samples = synth_levels(&mut sound, 200_000);
        assert!(samples.iter().any(|&s| s != 0));
        assert!(samples.iter().all(|&s| s > -20_000 && s < 20_000));
    }
}
