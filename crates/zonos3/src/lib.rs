//! Safe Rust API to ZONOS3-Mini speech synthesis.
//!
//! One [`Engine`] owns the native pipeline (backbone + ZAC decoder + speaker
//! encoder + text normalizer + scheduler). An engine is [`Send`] but
//! deliberately `!Sync`: drive it from one thread at a time (move it by
//! value, or guard a shared one with a mutex). A synthesis blocks the
//! calling thread until the audio is final.
//! The consumer runs in-process: no server, no network, no Python, no FFmpeg.
//!
//! Stage-1 scope (see README): Windows x64 CPU, whole-utterance PCM f32 mono
//! 44100 Hz, Russian text with normalization and LACI.
use std::ffi::{c_float, CString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::ptr;

use zonos3_sys as sys;

mod wav;
pub use wav::read_wav;

/// What the native side reported; the message is the engine's last-error text.
#[derive(Debug)]
pub enum Error {
    /// Invalid argument at the safe layer or the ABI itself.
    Arg(String),
    /// Wrong call order (e.g. synthesize before a speaker is set).
    State(String),
    /// Backbone / decoder / encoder failed to load or is incompatible.
    Model(String),
    /// Bad speaker audio (NaN, wrong sample rate, empty).
    Audio(String),
    /// The generation request was rejected (text, language, markers).
    Request(String),
    /// The scheduler reported a failed generation.
    Generation(String),
    /// A Rust panic or an unknown native failure crossed toward the ABI.
    Internal(String),
    /// File reading or writing failed.
    Io(std::io::Error),
    /// The WAV file is not a supported shape (PCM16 or float32, mono or
    /// stereo mixed down, 44100 or 16000 Hz).
    Wav(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Arg(m) => write!(f, "invalid argument: {m}"),
            Error::State(m) => write!(f, "state: {m}"),
            Error::Model(m) => write!(f, "model: {m}"),
            Error::Audio(m) => write!(f, "audio: {m}"),
            Error::Request(m) => write!(f, "request: {m}"),
            Error::Generation(m) => write!(f, "generation: {m}"),
            Error::Internal(m) => write!(f, "internal: {m}"),
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Wav(m) => write!(f, "wav: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

fn map_status(engine: *const sys::zonos3_engine, status: i32) -> Result<(), Error> {
    if status == sys::ZONOS3_OK {
        return Ok(());
    }
    let message = last_error(engine);
    Err(match status {
        sys::ZONOS3_ERR_ARG => Error::Arg(message),
        sys::ZONOS3_ERR_STATE => Error::State(message),
        sys::ZONOS3_ERR_MODEL => Error::Model(message),
        sys::ZONOS3_ERR_AUDIO => Error::Audio(message),
        sys::ZONOS3_ERR_REQUEST => Error::Request(message),
        sys::ZONOS3_ERR_GENERATION => Error::Generation(message),
        _ => Error::Internal(message),
    })
}

fn last_error(engine: *const sys::zonos3_engine) -> String {
    unsafe {
        let p = if engine.is_null() {
            sys::zonos3_static_error()
        } else {
            sys::zonos3_last_error(engine)
        };
        if p.is_null() {
            return "unknown error".to_string();
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// Run one FFI call under [`std::panic::catch_unwind`].
///
/// The guard covers exactly the closure — the Rust-to-native edge of the
/// boundary: a panic raised inside it is caught before it can unwind
/// through the native call frames and is reported as [`Error::Internal`].
/// Code outside these closures has no native frames under it and keeps
/// unwinding normally.
///
/// [`AssertUnwindSafe`] is fine here: on a caught panic no Rust invariant
/// is broken — the engine handle stays owned, the borrowed buffers simply
/// go out of scope.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .map_err(|_| Error::Internal("a panic reached the FFI boundary".into()))
}

fn c_string(text: &str) -> Result<CString, Error> {
    CString::new(text).map_err(|_| Error::Arg("text contains a NUL byte".into()))
}

fn c_path(path: &Path) -> Result<CString, Error> {
    let s = path
        .to_str()
        .ok_or_else(|| Error::Arg(format!("path is not valid UTF-8: {}", path.display())))?;
    c_string(s)
}

/// Engine configuration: paths to the model kit and LACI heads.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// backbone-ptq.gguf (required).
    pub backbone: PathBuf,
    /// zac-keep2.gguf decoder (required).
    pub zac: PathBuf,
    /// spk-encoder.gguf; enables speaker embeddings from audio.
    pub spk_encoder: Option<PathBuf>,
    /// (language, heads JSON) pairs; "ru" needs zonos3_mini_heads_ru.json.
    pub laci_heads: Vec<(String, PathBuf)>,
    /// Scheduler slots; <= 0 -> 1.
    pub batch_slots: i32,
    /// Frame budget of a request; <= 0 -> the checkpoint registry default.
    pub max_frames: i32,
    /// ZAC decoder lanes; <= 0 -> 1.
    pub zac_threads: i32,
    /// Warm backbone graphs and ZAC lanes at load (default true).
    pub warmup: bool,
}

/// Defaults: empty paths (the loader rejects them with [`Error::Arg`]),
/// zero numeric fields — each documented above as "use the native default"
/// — and `warmup: true`, unlike the `bool` default, so a plain
/// `EngineConfig::default()` warms the graphs and lanes as documented.
impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            backbone: PathBuf::new(),
            zac: PathBuf::new(),
            spk_encoder: None,
            laci_heads: Vec::new(),
            batch_slots: 0,
            max_frames: 0,
            zac_threads: 0,
            warmup: true,
        }
    }
}

/// A synthesis request. Defaults: registry sampling, LACI and normalization on.
#[derive(Debug, Clone)]
pub struct SynthRequest {
    pub text: String,
    /// Language tag such as "en_us"; [`SynthRequest::new`] defaults to
    /// "ru" — the stage-1 scope of this crate.
    pub language: String,
    /// None -> the engine picks a random seed.
    pub seed: Option<u32>,
    /// None -> the checkpoint registry default (0.75); 0.0 -> greedy.
    pub temperature: Option<f32>,
    /// None -> the engine default.
    pub max_frames: Option<i32>,
    /// LACI alignment (needs heads for the language). Default true.
    pub laci: bool,
    /// Text normalization. Default true.
    pub text_normalization: bool,
}

impl SynthRequest {
    pub fn new(text: impl Into<String>) -> Self {
        SynthRequest {
            text: text.into(),
            language: "ru".into(),
            seed: None,
            temperature: None,
            max_frames: None,
            laci: true,
            text_normalization: true,
        }
    }

    pub fn language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into();
        self
    }
    pub fn seed(mut self, seed: u32) -> Self {
        self.seed = Some(seed);
        self
    }
    pub fn temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }
    pub fn max_frames(mut self, max_frames: i32) -> Self {
        self.max_frames = Some(max_frames);
        self
    }
    pub fn laci(mut self, laci: bool) -> Self {
        self.laci = laci;
        self
    }
    pub fn text_normalization(mut self, on: bool) -> Self {
        self.text_normalization = on;
        self
    }
}

/// Final PCM of one synthesis: mono f32, usually 44100 Hz.
#[derive(Debug, Clone)]
pub struct Pcm {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// Stream frame of the end of audio.
    pub eos_frame: Option<i32>,
    /// Frame at which the text counted as read (runtime patch 0002).
    pub read_frame: Option<i32>,
    /// LACI session record JSON, when the request ran with LACI.
    pub laci_record: Option<String>,
}

impl Pcm {
    pub fn duration_secs(&self) -> f64 {
        self.samples.len() as f64 / self.sample_rate as f64
    }

    /// Every sample must be finite; checked by the lifecycle tests.
    pub fn all_finite(&self) -> bool {
        self.samples.iter().all(|v| v.is_finite())
    }

    /// Mean absolute value; nonzero energy is the minimal sanity check.
    pub fn mean_abs(&self) -> f64 {
        if self.samples.is_empty() {
            return 0.0;
        }
        self.samples.iter().map(|v| v.abs() as f64).sum::<f64>() / self.samples.len() as f64
    }

    /// Write a 16-bit PCM mono WAV (NaN -> 0, clipped to [-1, 1]).
    pub fn save_wav(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        wav::write_wav_pcm16(path.as_ref(), &self.samples, self.sample_rate)?;
        Ok(())
    }
}

/// The loaded engine.
///
/// # Thread safety
///
/// `Engine` is [`Send`] and deliberately `!Sync`.
///
/// `Send` holds because all state lives behind the native handle:
/// nothing is bound to the creating thread, the native core serializes
/// every call behind its own mutex, and [`Drop`] may run on any thread —
/// `zonos3_engine_free` joins the scheduler and ZAC lanes before freeing
/// the models.
///
/// That join is not mutual exclusion against callers: under direct FFI,
/// `zonos3_engine_free` must not be called in parallel with any other use
/// of the engine — free the engine only after every other call has
/// returned. The safe API guarantees this by construction: [`Drop`] takes
/// `&mut self`, so it cannot overlap a call.
///
/// `Sync` does *not* hold: the shared-access (`&self`) methods end with a
/// last-error read, `zonos3_last_error`, that happens *after* the native
/// mutex around the call has already been released. Two threads sharing
/// an `&Engine` could race on that unsynchronized read, so the type must
/// be `!Sync`. To use one engine from several threads, guard it with
/// [`std::sync::Mutex`] or move it between threads by value.
///
/// Both properties are pinned by checks:
///
/// ```
/// fn assert_send<T: Send>() {}
///
/// assert_send::<zonos3::Engine>();
/// ```
///
/// ```compile_fail
/// fn assert_sync<T: Sync>() {}
///
/// assert_sync::<zonos3::Engine>();
/// ```
pub struct Engine {
    ptr: *mut sys::zonos3_engine,
}

// Sound: see "Thread safety" above — no thread-bound state, native calls
// serialize behind the engine's own mutex, and dropping joins the workers
// on whichever thread owns the engine last. `Sync` is intentionally not
// implemented: `last_error` is read after the native mutex is released.
unsafe impl Send for Engine {}

impl Engine {
    /// Load the model kit and start the scheduler (blocking; seconds to minutes).
    pub fn load(config: &EngineConfig) -> Result<Self, Error> {
        if config.backbone.as_os_str().is_empty() {
            return Err(Error::Arg("backbone path is required".into()));
        }
        if config.zac.as_os_str().is_empty() {
            return Err(Error::Arg("zac path is required".into()));
        }
        let backbone = c_path(&config.backbone)?;
        let zac = c_path(&config.zac)?;
        let spk = match &config.spk_encoder {
            Some(p) => Some(c_path(p)?),
            None => None,
        };
        let laci_storage: Vec<(CString, CString)> = config
            .laci_heads
            .iter()
            .map(|(lang, path)| Ok((c_string(lang)?, c_path(path)?)))
            .collect::<Result<_, Error>>()?;
        let laci_entries: Vec<sys::zonos3_laci_heads_entry> = laci_storage
            .iter()
            .map(|(lang, path)| sys::zonos3_laci_heads_entry {
                language: lang.as_ptr(),
                path: path.as_ptr(),
            })
            .collect();
        let cfg = sys::zonos3_config {
            backbone_path: backbone.as_ptr(),
            zac_path: zac.as_ptr(),
            spk_encoder_path: spk.as_ref().map_or(ptr::null(), |p| p.as_ptr()),
            laci_heads: laci_entries.as_ptr(),
            laci_heads_count: laci_entries.len(),
            batch_slots: config.batch_slots,
            max_frames: config.max_frames,
            zac_threads: config.zac_threads,
            warmup: i32::from(config.warmup),
        };
        let mut engine: *mut sys::zonos3_engine = ptr::null_mut();
        let status = guarded(|| unsafe { sys::zonos3_engine_load(&cfg, &mut engine) })?;
        map_status(ptr::null_mut(), status)?;
        if engine.is_null() {
            return Err(Error::Internal(
                "engine_load succeeded but returned null".into(),
            ));
        }
        Ok(Engine { ptr: engine })
    }

    /// Set the current speaker from mono f32 PCM at 44100 or 16000 Hz.
    pub fn set_speaker_pcm(&mut self, samples: &[c_float], sample_rate: u32) -> Result<(), Error> {
        if samples.is_empty() {
            return Err(Error::Audio("empty speaker audio".into()));
        }
        let status = guarded(|| unsafe {
            sys::zonos3_speaker_set_pcm(self.ptr, samples.as_ptr(), samples.len(), sample_rate)
        })?;
        map_status(self.ptr, status)
    }

    /// Read a WAV (PCM16 or float32, mono or stereo mixed down, 44100 or
    /// 16000 Hz) and set it as the speaker.
    pub fn set_speaker_wav(&mut self, path: impl AsRef<Path>) -> Result<(), Error> {
        let wav = read_wav(path.as_ref())?;
        self.set_speaker_pcm(&wav.samples, wav.sample_rate)
    }

    /// Export the current speaker embedding.
    pub fn speaker_embedding(&self) -> Result<Vec<f32>, Error> {
        let mut dim: usize = 0;
        let status = guarded(|| unsafe {
            sys::zonos3_speaker_embedding(self.ptr, ptr::null_mut(), &mut dim)
        })?;
        map_status(self.ptr, status)?;
        let mut out = vec![0.0f32; dim];
        let mut len = dim;
        let status = guarded(|| unsafe {
            sys::zonos3_speaker_embedding(self.ptr, out.as_mut_ptr(), &mut len)
        })?;
        map_status(self.ptr, status)?;
        out.truncate(len);
        Ok(out)
    }

    /// Set the speaker from a previously exported embedding.
    pub fn set_speaker_embedding(&mut self, embedding: &[f32]) -> Result<(), Error> {
        if embedding.is_empty() {
            return Err(Error::Arg("empty embedding".into()));
        }
        let status = guarded(|| unsafe {
            sys::zonos3_speaker_set_embedding(self.ptr, embedding.as_ptr(), embedding.len())
        })?;
        map_status(self.ptr, status)
    }

    /// Run a synthesis to completion. Blocks the calling thread; the engine
    /// processes one request at a time.
    pub fn synthesize(&self, request: &SynthRequest) -> Result<Pcm, Error> {
        if request.text.trim().is_empty() {
            return Err(Error::Arg("empty text".into()));
        }
        let text = c_string(&request.text)?;
        let language = c_string(&request.language)?;
        let ffi_req = sys::zonos3_synth_request {
            text: text.as_ptr(),
            language: language.as_ptr(),
            seed: request.seed.unwrap_or(0),
            temperature: request.temperature.unwrap_or(-1.0),
            max_frames: request.max_frames.unwrap_or(0),
            has_seed: u8::from(request.seed.is_some()),
            laci: u8::from(request.laci),
            text_normalization: u8::from(request.text_normalization),
            reserved: 0,
        };
        let mut raw = sys::zonos3_pcm {
            samples: ptr::null_mut(),
            len: 0,
            sample_rate: 0,
            eos_frame: -1,
            read_frame: -1,
            laci_record: ptr::null_mut(),
        };
        let status = guarded(|| unsafe { sys::zonos3_synthesize(self.ptr, &ffi_req, &mut raw) })?;
        map_status(self.ptr, status)?;
        if raw.samples.is_null() || raw.len == 0 {
            unsafe { sys::zonos3_pcm_free(&mut raw) };
            return Err(Error::Internal("synthesize returned empty pcm".into()));
        }
        let samples = unsafe { std::slice::from_raw_parts(raw.samples, raw.len) }.to_vec();
        let laci_record = if raw.laci_record.is_null() {
            None
        } else {
            Some(
                unsafe { std::ffi::CStr::from_ptr(raw.laci_record) }
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        let pcm = Pcm {
            samples,
            sample_rate: raw.sample_rate,
            eos_frame: (raw.eos_frame >= 0).then_some(raw.eos_frame),
            read_frame: (raw.read_frame >= 0).then_some(raw.read_frame),
            laci_record,
        };
        unsafe { sys::zonos3_pcm_free(&mut raw) };
        Ok(pcm)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // Safe on any thread: joins the scheduler thread and the ZAC
            // lanes first, then frees the models. Errors are swallowed —
            // `drop` must not panic and has nowhere to report them.
            let _ = guarded(|| unsafe { sys::zonos3_engine_free(self.ptr) });
            self.ptr = ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_config_default_enables_warmup() {
        let config = EngineConfig::default();
        assert!(config.warmup);
        assert!(config.backbone.as_os_str().is_empty());
        assert!(config.zac.as_os_str().is_empty());
        assert_eq!(config.spk_encoder, None);
        assert!(config.laci_heads.is_empty());
        assert_eq!(config.batch_slots, 0);
        assert_eq!(config.max_frames, 0);
        assert_eq!(config.zac_threads, 0);
    }

    // The `!Sync` half of the contract is enforced by the `compile_fail`
    // doctest on `Engine`.
    #[test]
    fn engine_is_send() {
        fn assert_send<T: Send>() {}

        assert_send::<Engine>();
    }
}
