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
//!
//! Steering (experimental, research): with a `steer.gguf` loaded, a request
//! may carry [`Control`]s for the whole phrase and [`ControlSpan`]s over text
//! fragments. The names and shapes of these items may still change.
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

fn c_str_to_string(p: *const std::ffi::c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
}

/// One steering control (experimental): a direction of the loaded bundle and
/// its dose. Positive and negative doses are the two poles of a direction.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// Direction id, `"<set>.<name>"` as listed by [`Engine::steer_directions`].
    pub id: String,
    /// Dose along the direction. 0 leaves the direction out; the core rejects
    /// a non-finite dose.
    pub dose: f64,
}

impl Control {
    pub fn new(id: impl Into<String>, dose: f64) -> Self {
        Control {
            id: id.into(),
            dose,
        }
    }
}

/// A control over a text fragment (experimental): only hidden-space
/// directions take spans; raw ones move the speaker embedding of the whole
/// phrase and are rejected on a span.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlSpan {
    /// First code point (Unicode scalar value) of the fragment, 0-based.
    pub start: usize,
    /// One past the last code point: `start < end <= text code points`.
    pub end: usize,
    pub controls: Vec<Control>,
}

/// How the core places [`ControlSpan`]s in time (experimental).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpanFollow {
    /// A character-rate schedule (one codec frame per character by default).
    #[default]
    Rate,
    /// The reading position from the language's alignment heads; without
    /// heads for the language the core falls back to the rate schedule.
    Reading,
}

/// A direction of the loaded steering bundle (experimental).
#[derive(Debug, Clone, PartialEq)]
pub struct SteerDirection {
    /// `"<set>.<name>"`.
    pub id: String,
    pub set: String,
    pub name: String,
    /// L2 norm of the direction vector.
    pub norm: f64,
    /// Full AttnRes bank source of a hidden direction; `None` for a raw one.
    pub source: Option<i32>,
    /// Hidden space: added to the model's internal states of every generated
    /// frame, so it may vary inside a request (takes spans). Raw: moves the
    /// speaker embedding before generation.
    pub hidden: bool,
    /// An axis direction rather than a named one.
    pub axis: bool,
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
    /// steer.gguf (experimental); enables steering controls. Without it a
    /// request with controls is rejected and the engine renders as before.
    pub steer: Option<PathBuf>,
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
            steer: None,
            batch_slots: 0,
            max_frames: 0,
            zac_threads: 0,
            warmup: true,
        }
    }
}

/// A synthesis request. Defaults: registry sampling, LACI and normalization on,
/// no steering.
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
    /// Steering of the whole phrase (experimental); raw and hidden directions.
    pub controls: Vec<Control>,
    /// Steering of text fragments (experimental); hidden directions only,
    /// the ranges may not overlap.
    pub control_spans: Vec<ControlSpan>,
    /// Placement of `control_spans` (experimental). Default rate schedule.
    pub control_span_follow: SpanFollow,
    /// Frames per code point of the rate schedule (experimental). None -> the
    /// core's default of 1.0, a rough estimate; a rate measured on an earlier
    /// take of the same text places the spans where the words are spoken.
    pub control_span_rate: Option<f64>,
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
            controls: Vec::new(),
            control_spans: Vec::new(),
            control_span_follow: SpanFollow::Rate,
            control_span_rate: None,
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
    /// Add a whole-phrase steering control (experimental). A repeated id
    /// keeps its last dose.
    pub fn control(mut self, id: impl Into<String>, dose: f64) -> Self {
        let control = Control::new(id, dose);
        self.controls.retain(|c| c.id != control.id);
        self.controls.push(control);
        self
    }
    /// Add a steering span over the code points `[start, end)` of the text
    /// (experimental). Indexes are Unicode scalar values of the request text
    /// as given, before normalization; the core rejects a range outside the
    /// text or overlapping another span.
    pub fn span(
        mut self,
        start: usize,
        end: usize,
        controls: impl IntoIterator<Item = Control>,
    ) -> Self {
        self.control_spans.push(ControlSpan {
            start,
            end,
            controls: controls.into_iter().collect(),
        });
        self
    }
    /// How the spans are placed (experimental).
    pub fn span_follow(mut self, follow: SpanFollow) -> Self {
        self.control_span_follow = follow;
        self
    }
    /// The rate schedule's frames per code point (experimental); 0 is the
    /// core's default. A negative or non-finite rate is [`Error::Arg`].
    pub fn span_rate(mut self, frames_per_char: f64) -> Self {
        self.control_span_rate = Some(frames_per_char);
        self
    }
    fn steered(&self) -> bool {
        !self.controls.is_empty() || !self.control_spans.is_empty()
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
        let steer = match &config.steer {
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
        // Without a bundle the v1 loader: the neutral engine as before.
        let status = match &steer {
            Some(path) => guarded(|| unsafe {
                sys::zonos3_engine_load_steer(&cfg, path.as_ptr(), &mut engine)
            })?,
            None => guarded(|| unsafe { sys::zonos3_engine_load(&cfg, &mut engine) })?,
        };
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

    /// The steering directions of the loaded bundle in file order
    /// (experimental); empty when the engine was loaded without one.
    pub fn steer_directions(&self) -> Result<Vec<SteerDirection>, Error> {
        let mut count: usize = 0;
        let status = guarded(|| unsafe { sys::zonos3_steer_count(self.ptr, &mut count) })?;
        map_status(self.ptr, status)?;
        let mut raw: Vec<sys::zonos3_steer_direction_info> =
            (0..count).map(|_| unsafe { std::mem::zeroed() }).collect();
        let mut len = count;
        let status = guarded(|| unsafe { sys::zonos3_steer_directions(self.ptr, raw.as_mut_ptr(), &mut len) })?;
        map_status(self.ptr, status)?;
        raw.truncate(len);
        Ok(raw
            .iter()
            .map(|d| {
                let c = |p| c_str_to_string(p);
                SteerDirection {
                    id: c(d.id),
                    set: c(d.set),
                    name: c(d.name),
                    norm: d.norm,
                    source: (d.source >= 0).then_some(d.source),
                    hidden: d.hidden != 0,
                    axis: d.axis != 0,
                }
            })
            .collect())
    }

    /// Run a synthesis to completion. Blocks the calling thread; the engine
    /// processes one request at a time. A request without steering goes
    /// through the v1 entry point; one with controls or spans through the
    /// steering one, which the engine rejects (`Error::Request`) when it was
    /// loaded without a bundle.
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
        let status = match FfiSteer::new(request)? {
            Some(steer) => guarded(|| unsafe {
                sys::zonos3_synthesize_steer(self.ptr, &ffi_req, &steer.request, &mut raw)
            })?,
            None => guarded(|| unsafe { sys::zonos3_synthesize(self.ptr, &ffi_req, &mut raw) })?,
        };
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

/// The steering arrays of a request in the ABI shape, owning the storage they
/// point into (the id strings and the per-span control arrays): every pointer
/// stays valid for the duration of the call that borrows `request`.
struct FfiSteer {
    // Storage the arrays of `request` point into; never read through the
    // struct again, hence the underscores: dropping them would dangle the ABI.
    _ids: Vec<CString>,
    _controls: Vec<sys::zonos3_steer_control>,
    _span_controls: Vec<Vec<sys::zonos3_steer_control>>,
    _spans: Vec<sys::zonos3_steer_span>,
    request: sys::zonos3_steer_request,
}

impl FfiSteer {
    /// `Ok(None)` for a request without steering: the v1 entry point serves it.
    fn new(request: &SynthRequest) -> Result<Option<Self>, Error> {
        if !request.steered() {
            return Ok(None);
        }
        fn controls_ffi(
            controls: &[Control],
            ids: &mut Vec<CString>,
        ) -> Result<Vec<sys::zonos3_steer_control>, Error> {
            controls
                .iter()
                .map(|c| {
                    let id = CString::new(c.id.as_str())
                        .map_err(|_| Error::Arg("control id contains a NUL byte".into()))?;
                    ids.push(id);
                    Ok(sys::zonos3_steer_control {
                        id: ids.last().unwrap().as_ptr(),
                        dose: c.dose,
                    })
                })
                .collect()
        }
        let mut ids = Vec::new();
        let controls = controls_ffi(&request.controls, &mut ids)?;
        let mut span_controls = Vec::with_capacity(request.control_spans.len());
        for span in &request.control_spans {
            span_controls.push(controls_ffi(&span.controls, &mut ids)?);
        }
        let mut spans = Vec::with_capacity(request.control_spans.len());
        for (span, ffi) in request.control_spans.iter().zip(&span_controls) {
            // The core indexes the text in i32 code points; a range beyond
            // that cannot be inside any text it accepts.
            let (start, end) = match (i32::try_from(span.start), i32::try_from(span.end)) {
                (Ok(start), Ok(end)) => (start, end),
                _ => {
                    return Err(Error::Arg(format!(
                        "control span [{}, {}) is out of range",
                        span.start, span.end
                    )));
                }
            };
            spans.push(sys::zonos3_steer_span {
                start,
                end,
                controls: ffi.as_ptr(),
                controls_count: ffi.len(),
            });
        }
        let request = sys::zonos3_steer_request {
            controls: controls.as_ptr(),
            controls_count: controls.len(),
            spans: spans.as_ptr(),
            spans_count: spans.len(),
            span_rate: request.control_span_rate.unwrap_or(0.0),
            follow_reading: u8::from(request.control_span_follow == SpanFollow::Reading),
            reserved: [0; 7],
        };
        Ok(Some(FfiSteer {
            _ids: ids,
            _controls: controls,
            _span_controls: span_controls,
            _spans: spans,
            request,
        }))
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
        assert_eq!(config.steer, None);
        assert_eq!(config.batch_slots, 0);
        assert_eq!(config.max_frames, 0);
        assert_eq!(config.zac_threads, 0);
    }

    #[test]
    fn synth_request_default_is_not_steered() {
        let request = SynthRequest::new("Проверка.");
        assert!(!request.steered());
        assert!(request.controls.is_empty());
        assert!(request.control_spans.is_empty());
        assert_eq!(request.control_span_follow, SpanFollow::Rate);
        assert_eq!(request.control_span_rate, None);
    }

    #[test]
    fn control_builder_keeps_the_last_dose_of_an_id() {
        let request = SynthRequest::new("Проверка.")
            .control("delivery.loud", 0.5)
            .control("emotions.happy", 1.0)
            .control("delivery.loud", 2.0);
        assert!(request.steered());
        assert_eq!(
            request.controls,
            vec![
                Control::new("emotions.happy", 1.0),
                Control::new("delivery.loud", 2.0)
            ]
        );
    }

    #[test]
    fn span_builder_records_ranges_in_code_points() {
        let request = SynthRequest::new("Скажи тихо, потом повтори.")
            .span(6, 10, [Control::new("delivery.whisper", 0.5)])
            .span_follow(SpanFollow::Reading);
        assert_eq!(request.control_spans.len(), 1);
        assert_eq!(request.control_spans[0].start, 6);
        assert_eq!(request.control_spans[0].end, 10);
        assert_eq!(request.control_span_follow, SpanFollow::Reading);
        // The fragment behind [6, 10) in code points.
        let fragment: String = request.text.chars().skip(6).take(4).collect();
        assert_eq!(fragment, "тихо");
    }

    // The `!Sync` half of the contract is enforced by the `compile_fail`
    // doctest on `Engine`.
    #[test]
    fn engine_is_send() {
        fn assert_send<T: Send>() {}

        assert_send::<Engine>();
    }
}
