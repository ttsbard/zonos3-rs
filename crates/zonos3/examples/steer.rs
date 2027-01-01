//! steer.rs — steering experiment harness of research/steering (not an API example).
//!
//! Renders the fixtures of experiments/steering/cases.json and extra probes on
//! one voice and seed, with and without steer.gguf, writes the WAVs and a
//! report (report.json), and checks the invariants of docs/ru/steering.md:
//!   Г1  neutral without the file == neutral with it (bit-exact, same seed),
//!       and every control at dose 0 == neutral;
//!   Г2  the trial controls change the audio;
//!   Г3  a span leaves the audio before its onset bit-identical to neutral;
//!   Г4  after steered calls the neutral take equals the baseline;
//!   the error matrix of control requests;
//!   the v0.1.0 WAVs of a reference directory, when one is given.
//!
//! Usage:
//!   cargo run -p zonos3 --release --example steer -- [--out DIR] [--cases FILE]
//!       [--reference-dir DIR] [--quick]
//!
//! Required env:
//!   ZONOS3_MODELS_DIR  model kit dir (backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf)
//!   ZONOS3_STEER_GGUF  steer.gguf
//!   ZONOS3_LACI_RU     Russian LACI heads JSON
//!   ZONOS3_REF_WAV     reference speaker WAV
//! Optional env:
//!   ZONOS3_OUT_DIR         default of --out
//!   ZONOS3_REFERENCE_DIR   default of --reference-dir (castle-ru-seed42.wav and
//!                          metro-ru-seed42.wav as the v0.1.0 smoke test wrote them)
//!
//! Exit status 1 when a check fails.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use serde_json::{json, Value};

use zonos3::{Control, Engine, EngineConfig, Error, Pcm, SpanFollow, SteerDirection, SynthRequest};

const SEED: u32 = 42;
const TEMPERATURE: f32 = 0.65;
const TRIAL: [&str; 4] = ["delivery.whisper", "delivery.loud", "delivery.tempo", "emotions.happy"];
const TRIAL_TEXT: &str = "Сегодня мы встретимся у старого моста.";
const SPAN_WORD_TEXT: &str = "Скажи тихо, потом повтори.";
const CASTLE: &str = "На горе стоял старый замок, а на двери висел замок.";
const METRO: &str = "Привет! Ты уже дома? Я думала, мы встретимся у метро.";
const SAMPLES_PER_FRAME: f64 = 2940.0; // 44100 Hz at the codec's 15 frames/s
const RAMP_FRAMES: f64 = 3.0; // the core's span ramp
/// The codec's stream is sheared: the step that generates a frame's semantic codebook also
/// produces the residual codebooks of the 9 frames before it (zonos3_slot_sample), so a span's
/// delta reaches the audio up to that many frames before the span's own first frame.
const CODEBOOK_DELAY_FRAMES: f64 = 9.0;

// ---- fixtures ----

/// One rendering: a text with whole-phrase controls and spans, at the fixed seed.
#[derive(Debug, Clone)]
struct Case {
    id: String,
    text: String,
    controls: Vec<Control>,
    spans: Vec<(usize, usize, Vec<Control>)>,
    follow: SpanFollow,
    /// Frames per code point of the rate schedule; None: the core's default.
    span_rate: Option<f64>,
    /// None: the fixture seed.
    seed: Option<u32>,
}

impl Case {
    fn plain(id: &str, text: &str) -> Self {
        Case {
            id: id.into(),
            text: text.into(),
            controls: Vec::new(),
            spans: Vec::new(),
            follow: SpanFollow::Rate,
            span_rate: None,
            seed: None,
        }
    }

    fn at_seed(mut self, seed: u32) -> Self {
        self.seed = Some(seed);
        self
    }

    fn at_rate(mut self, frames_per_char: f64) -> Self {
        self.span_rate = Some(frames_per_char);
        self
    }

    fn control(mut self, id: &str, dose: f64) -> Self {
        self.controls.push(Control::new(id, dose));
        self
    }

    fn follow(mut self, follow: SpanFollow) -> Self {
        self.follow = follow;
        self
    }

    /// A span over the code points `[start, end)`, as given.
    fn span(mut self, start: usize, end: usize, controls: impl IntoIterator<Item = Control>) -> Self {
        self.spans.push((start, end, controls.into_iter().collect()));
        self
    }

    /// A span over the code points of the first occurrence of `target`.
    fn span_on(mut self, target: &str, controls: Vec<Control>) -> Self {
        let (start, end) = char_range(&self.text, target);
        self.spans.push((start, end, controls));
        self
    }

    fn request(&self) -> SynthRequest {
        let mut request = SynthRequest::new(&self.text)
            .seed(self.seed.unwrap_or(SEED))
            .temperature(TEMPERATURE)
            .span_follow(self.follow);
        for c in &self.controls {
            request = request.control(c.id.clone(), c.dose);
        }
        for (start, end, controls) in &self.spans {
            request = request.span(*start, *end, controls.clone());
        }
        if let Some(rate) = self.span_rate {
            request = request.span_rate(rate);
        }
        request
    }

    fn label(&self) -> String {
        let mut parts: Vec<String> = self.controls.iter().map(|c| format!("{} {}", c.id, c.dose)).collect();
        for (start, end, controls) in &self.spans {
            let ids: Vec<String> = controls.iter().map(|c| format!("{} {}", c.id, c.dose)).collect();
            parts.push(format!("[{start},{end}) {}", ids.join("+")));
        }
        match (self.follow, self.span_rate) {
            (SpanFollow::Reading, _) => parts.push("reading".into()),
            (SpanFollow::Rate, Some(r)) => parts.push(format!("rate {r:.2}")),
            (SpanFollow::Rate, None) => {}
        }
        if parts.is_empty() {
            "neutral".into()
        } else {
            parts.join("; ")
        }
    }

    fn steered(&self) -> bool {
        !self.controls.is_empty() || !self.spans.is_empty()
    }

    /// Every dose is 0: the core drops such controls, so the take must equal neutral.
    fn zero_dose(&self) -> bool {
        self.controls.iter().chain(self.spans.iter().flat_map(|(_, _, c)| c.iter())).all(|c| c.dose == 0.0)
    }

    /// The earliest frame a span's ramp can touch: min(start) in frames of the
    /// rate schedule, minus the ramp.
    fn earliest_frame(&self) -> f64 {
        if self.spans.is_empty() {
            return 0.0;
        }
        self.spans
            .iter()
            .map(|(start, _, _)| (*start as f64 - RAMP_FRAMES).max(0.0))
            .fold(f64::INFINITY, |m, v| m.min(v))
    }
}

/// The code point range of the first occurrence of `target` in `text`.
fn char_range(text: &str, target: &str) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let want: Vec<char> = target.chars().collect();
    let start = (0..=chars.len().saturating_sub(want.len()))
        .find(|&i| chars[i..i + want.len()] == want[..])
        .unwrap_or_else(|| panic!("{target:?} is not in {text:?}"));
    (start, start + want.len())
}

fn controls_of(value: &Value) -> Vec<Control> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, dose)| Control::new(id.clone(), dose.as_f64().expect("dose")))
        .collect()
}

/// The fixtures of cases.json, each span target checked against its range first.
fn load_cases(path: &Path) -> Vec<Case> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let json: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
    assert_eq!(json["language"], "ru", "cases.json language");
    assert_eq!(json["seed"], SEED, "cases.json seed");
    assert_eq!(json["temperature"].as_f64().unwrap() as f32, TEMPERATURE, "cases.json temperature");
    json["cases"]
        .as_array()
        .expect("cases.json cases")
        .iter()
        .map(|case| {
            let text = case["text"].as_str().expect("text").to_string();
            let chars: Vec<char> = text.chars().collect();
            let mut out = Case::plain(case["id"].as_str().expect("id"), &text);
            out.controls = controls_of(&case["controls"]);
            if case["control_span_follow"] == "reading" {
                out = out.follow(SpanFollow::Reading);
            }
            for span in case["control_spans"].as_array().into_iter().flatten() {
                let start = span["start"].as_u64().expect("start") as usize;
                let end = span["end"].as_u64().expect("end") as usize;
                let target = span["target"].as_str().expect("target");
                let found: String = chars[start..end].iter().collect();
                assert_eq!(found, target, "{}: [{start}, {end}) is {found:?}", case["id"]);
                out.spans.push((start, end, controls_of(&span["controls"])));
            }
            out
        })
        .collect()
}

/// Probes beyond cases.json: the neutral twin of every span text, the
/// rate-schedule twins of its reading spans, two-span requests given out of
/// text order (which the core sorts) and the whole-phrase dose ladders.
fn extra_cases(cases: &[Case], quick: bool) -> Vec<Case> {
    let mut extra = Vec::new();
    for id in ["span-reading-whisper-word", "span-reading-whisper-secret"] {
        let twin = cases
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("{id} missing from cases.json"));
        extra.push(Case::plain(&id.replace("span-reading", "neutral"), &twin.text));
        extra.push(Case {
            id: id.replace("reading", "rate"),
            follow: SpanFollow::Rate,
            ..twin.clone()
        });
    }
    // Controls for the scoping check: a span at dose 0 walks the span code path without a
    // delta (it must render exactly like neutral), and a late span shows whether the first
    // difference moves with the ramp.
    let word = &cases.iter().find(|c| c.id == "span-reading-whisper-word").expect("fixture").text;
    extra.push(Case::plain("span-rate-zero-dose-word", word).span_on("тихо", vec![Control::new("delivery.whisper", 0.0)]));
    extra.push(Case::plain("span-rate-whisper-late-word", word).span_on("повтори", vec![Control::new("delivery.whisper", 0.5)]));
    let two = "Сначала скажи это тихо, а потом громко.";
    extra.push(Case::plain("neutral-two", two));
    // Spans in reverse text order: accepted, sorted by the core.
    let two_reading = Case::plain("span-two-reading", two)
        .span_on("громко", vec![Control::new("delivery.loud", 2.0)])
        .span_on("тихо", vec![Control::new("delivery.whisper", 2.0)])
        .follow(SpanFollow::Reading);
    extra.push(Case { id: "span-two-rate".into(), follow: SpanFollow::Rate, ..two_reading.clone() });
    extra.push(two_reading);
    // The illustration of docs/ru/steering.md.
    let docs = "Тише. А теперь скажи это громко и радостно.";
    extra.push(Case::plain("neutral-docs", docs));
    extra.push(
        Case::plain("span-docs-reading", docs)
            .span_on("радостно", vec![Control::new("emotions.happy", 1.5)])
            .span_on("громко", vec![Control::new("delivery.loud", 2.0)])
            .follow(SpanFollow::Reading),
    );
    if !quick {
        // The doses follow the bundle's own calibration (zonos3_steer.ui): whisper x2 halves the
        // voicing, loud x2 is +7 dB and x4 +16 dB, pace is safe within +-2, happy is heard at x4.
        let ladders: [(&str, &[f64]); 4] = [
            ("delivery.whisper", &[1.0, 2.0, 3.0]),
            ("delivery.loud", &[1.0, 2.0, 4.0]),
            ("delivery.tempo", &[-2.0, -1.0, 1.0, 2.0]),
            ("emotions.happy", &[2.0, 4.0, 6.0]),
        ];
        for (id, doses) in ladders {
            for dose in doses {
                // Three takes per dose: one take's spread is as large as a small effect.
                for seed in LADDER_SEEDS {
                    extra.push(
                        Case::plain(&format!("ladder-{}-{dose}-s{seed}", id.replace('.', "-")), TRIAL_TEXT)
                            .control(id, *dose)
                            .at_seed(seed),
                    );
                }
            }
        }
    }
    extra
}

const LADDER_SEEDS: [u32; 3] = [SEED, 1, 2];

// ---- measurements ----

#[derive(Debug, Clone, Copy, Default)]
struct Metrics {
    seconds: f64,
    chars_per_sec: f64,
    peak_db: f64,
    rms_db: f64,
    clipped: usize,
    zcr: f64,
    hf_ratio: f64,
    voiced: f64,
    finite: bool,
}

const FRAME: usize = 882; // 20 ms at 44100 Hz
const HOP: usize = 441; // 10 ms
const ACTIVE_DB: f64 = -50.0;

/// Level, rate and timbre proxies over the active 20 ms frames of a clip:
/// RMS (speech level), zero-crossing rate and the energy ratio of the first
/// difference (both rise with high-frequency content, as in whisper), and the
/// share of frames with a periodicity peak at a pitch lag (voicing, which
/// whisper lacks). Proxies for the tables, not perceptual measures.
fn metrics(pcm: &Pcm, chars: usize) -> Metrics {
    let x = &pcm.samples;
    let finite = pcm.all_finite();
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs())) as f64;
    let clipped = x.iter().filter(|v| v.abs() >= 0.999).count();
    let floor = 10f64.powf(ACTIVE_DB / 20.0);
    let (mut active, mut power, mut crossings, mut e_sig, mut e_diff, mut voiced) =
        (0usize, 0.0, 0usize, 0.0, 0.0, 0usize);
    let mut at = 0;
    while at + FRAME <= x.len() {
        let f = &x[at..at + FRAME];
        let p: f64 = f.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / FRAME as f64;
        if p.sqrt() >= floor {
            active += 1;
            power += p;
            crossings += f.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count();
            e_sig += p * FRAME as f64;
            e_diff += f
                .windows(2)
                .map(|w| {
                    let d = (w[1] - w[0]) as f64;
                    d * d
                })
                .sum::<f64>();
            if voiced_frame(f) {
                voiced += 1;
            }
        }
        at += HOP;
    }
    let seconds = pcm.duration_secs();
    let db = |v: f64| if v > 0.0 { 20.0 * v.log10() } else { f64::NEG_INFINITY };
    Metrics {
        seconds,
        chars_per_sec: if seconds > 0.0 { chars as f64 / seconds } else { 0.0 },
        peak_db: db(peak),
        rms_db: if active > 0 { db((power / active as f64).sqrt()) } else { f64::NEG_INFINITY },
        clipped,
        zcr: if active > 0 { crossings as f64 / (active * FRAME) as f64 * 44100.0 } else { 0.0 },
        hf_ratio: if e_sig > 0.0 { e_diff / e_sig } else { 0.0 },
        voiced: if active > 0 { voiced as f64 / active as f64 } else { 0.0 },
        finite,
    }
}

/// Whether a 20 ms frame carries a periodicity peak (normalized correlation
/// above 0.5) at a lag of 70..400 Hz, with the energies of the two halves as
/// the normalizer so a level change inside the frame does not pass for pitch.
fn voiced_frame(f: &[f32]) -> bool {
    let (lo, hi) = ((44100.0 / 400.0) as usize, (44100.0 / 70.0) as usize);
    let mut best = 0.0f64;
    let mut lag = lo;
    while lag <= hi {
        let n = f.len() - lag;
        let (mut r, mut e0, mut e1) = (0.0, 0.0, 0.0);
        for i in 0..n {
            let (a, b) = (f[i] as f64, f[i + lag] as f64);
            r += a * b;
            e0 += a * a;
            e1 += b * b;
        }
        let norm = (e0 * e1).sqrt();
        if norm > 0.0 {
            best = best.max(r / norm);
        }
        lag += 2;
    }
    best > 0.5
}

/// FNV-1a over the sample bits: equal hashes mean bit-identical clips.
fn fnv1a(samples: &[f32]) -> u64 {
    samples.iter().fold(0xcbf29ce484222325u64, |h, v| {
        v.to_le_bytes()
            .iter()
            .fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
    })
}

/// The first sample where two clips differ (None when one is a prefix of the other).
fn first_diff(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits())
}

const AUDIBLE: f32 = 1e-3; // about -60 dBFS

/// The first sample where two clips differ by more than `AUDIBLE`, and the
/// largest absolute difference before it: bit-level noise or a real signal.
fn first_audible_diff(a: &[f32], b: &[f32]) -> (Option<usize>, f32) {
    let mut noise = 0.0f32;
    let at = a.iter().zip(b).position(|(x, y)| {
        let d = (x - y).abs();
        if d > AUDIBLE {
            true
        } else {
            noise = noise.max(d);
            false
        }
    });
    (at, noise)
}

#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}

#[link(name = "psapi")]
extern "system" {
    fn GetProcessMemoryInfo(process: *mut core::ffi::c_void, counters: *mut ProcessMemoryCounters, cb: u32) -> i32;
    fn GetCurrentProcess() -> *mut core::ffi::c_void;
}

#[derive(Clone, Copy, Default)]
struct Mem {
    working_set: usize,
    private_bytes: usize,
}

fn mem_sample() -> Mem {
    let mut counters = ProcessMemoryCounters::default();
    counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    assert!(ok != 0, "GetProcessMemoryInfo failed");
    Mem {
        working_set: counters.working_set_size,
        private_bytes: counters.private_usage,
    }
}

fn gib(bytes: usize) -> f64 {
    bytes as f64 / 1024.0 / 1024.0 / 1024.0
}

/// Samples the process memory every 50 ms and keeps the maximum.
struct Peak {
    stop: Arc<AtomicBool>,
    max: Arc<Mutex<Mem>>,
    poller: Option<JoinHandle<()>>,
}

impl Peak {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let max = Arc::new(Mutex::new(Mem::default()));
        let (stop_thread, max_thread) = (stop.clone(), max.clone());
        let poller = std::thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                let s = mem_sample();
                let mut max = max_thread.lock().unwrap();
                max.working_set = max.working_set.max(s.working_set);
                max.private_bytes = max.private_bytes.max(s.private_bytes);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
        Peak {
            stop,
            max,
            poller: Some(poller),
        }
    }

    fn finish(mut self) -> Mem {
        self.stop.store(true, Ordering::Relaxed);
        self.poller.take().unwrap().join().unwrap();
        *self.max.lock().unwrap()
    }
}

// ---- the run ----

struct Rendered {
    stage: &'static str,
    case: Case,
    wav: PathBuf,
    wall: f64,
    metrics: Metrics,
    hash: u64,
    samples: Vec<f32>,
    laci_attempts: Option<usize>,
    read_frame: Option<i32>,
}

/// The checks and the error matrix; the renderings live beside it so a check can cite two rows.
struct Report {
    out: PathBuf,
    checks: Vec<Value>,
    matrix: Vec<Value>,
}

impl Report {
    fn check(&mut self, name: &str, ok: bool, detail: String) {
        eprintln!("  [{}] {name}: {detail}", if ok { "ok" } else { "FAIL" });
        self.checks.push(json!({ "name": name, "ok": ok, "detail": detail }));
    }

    /// A rejected request: `expected` is "request" or "arg" (the Error variant).
    fn rejected(&mut self, name: &str, expected: &str, result: &Result<Rendered, Error>) -> bool {
        let ok = match result {
            Err(Error::Request(_)) => expected == "request",
            Err(Error::Arg(_)) => expected == "arg",
            Err(_) => false,
            Ok(_) => false,
        };
        let (status, message) = match result {
            Err(e) => (format!("{e:?}").split('(').next().unwrap_or("?").to_string(), e.to_string()),
            Ok(r) => ("accepted".into(), format!("rendered {} samples although it had to be rejected", r.samples.len())),
        };
        self.matrix.push(json!({ "name": name, "expected": expected, "status": status, "message": message, "ok": ok }));
        eprintln!("  [{}] {name}: {status}: {message}", if ok { "ok" } else { "FAIL" });
        ok
    }

    fn failures(&self) -> usize {
        self.checks
            .iter()
            .chain(&self.matrix)
            .filter(|c| c["ok"] == json!(false))
            .count()
    }

    fn write(&self, meta: Value, inventory: &[SteerDirection], rows: &[Rendered], diffs: &[(String, String, Option<usize>)]) {
        let renderings: Vec<Value> = rows
            .iter()
            .map(|r| {
                let m = r.metrics;
                json!({
                    "stage": r.stage,
                    "id": r.case.id,
                    "text": r.case.text,
                    "controls": r.case.label(),
                    "chars": r.case.text.chars().count(),
                    "wav": r.wav.display().to_string(),
                    "samples": r.samples.len(),
                    "seconds": m.seconds,
                    "wall_s": r.wall,
                    "rtf": if m.seconds > 0.0 { r.wall / m.seconds } else { 0.0 },
                    "chars_per_s": m.chars_per_sec,
                    "peak_dbfs": m.peak_db,
                    "rms_dbfs": m.rms_db,
                    "clipped": m.clipped,
                    "zcr_per_s": m.zcr,
                    "hf_ratio": m.hf_ratio,
                    "voiced": m.voiced,
                    "finite": m.finite,
                    "fnv1a": format!("{:016x}", r.hash),
                    "laci_attempts": r.laci_attempts,
                    "read_frame": r.read_frame,
                })
            })
            .collect();
        let directions: Vec<Value> = inventory
            .iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "space": if d.hidden { "hidden" } else { "raw" },
                    "kind": if d.axis { "axis" } else { "named" },
                    "source": d.source,
                    "norm": d.norm,
                })
            })
            .collect();
        let first_diffs: Vec<Value> = diffs
            .iter()
            .map(|(steered, neutral, at)| {
                json!({ "steered": steered, "neutral": neutral, "first_diff_sample": at,
                        "first_diff_s": at.map(|s| s as f64 / 44100.0) })
            })
            .collect();
        let report = json!({
            "meta": meta,
            "directions": directions,
            "renderings": renderings,
            "first_differences": first_diffs,
            "checks": self.checks,
            "matrix": self.matrix,
        });
        std::fs::write(
            self.out.join("report.json"),
            serde_json::to_string_pretty(&report).expect("serialize report"),
        )
        .expect("write report.json");
    }
}

fn find<'a>(rows: &'a [Rendered], stage: &str, id: &str) -> &'a Rendered {
    rows.iter()
        .find(|r| r.stage == stage && r.case.id == id)
        .unwrap_or_else(|| panic!("{stage}/{id} was not rendered"))
}

/// Bit-exact equality of two renderings.
fn same(report: &mut Report, name: &str, a: &Rendered, b: &Rendered) {
    let ok = a.hash == b.hash && a.samples.len() == b.samples.len();
    report.check(
        name,
        ok,
        format!(
            "{}/{} vs {}/{}: {} ({:016x} vs {:016x}, {} vs {} samples)",
            a.stage,
            a.case.id,
            b.stage,
            b.case.id,
            if ok { "bit-identical" } else { "DIFFERENT" },
            a.hash,
            b.hash,
            a.samples.len(),
            b.samples.len()
        ),
    );
}

fn differs(report: &mut Report, name: &str, a: &Rendered, b: &Rendered) {
    report.check(name, a.hash != b.hash, format!(
        "{}/{} vs {}/{}: {}",
        a.stage, a.case.id, b.stage, b.case.id, if a.hash != b.hash { "different audio" } else { "IDENTICAL audio" }
    ));
}

fn render(engine: &Engine, out: &Path, stage: &'static str, case: Case) -> Result<Rendered, Error> {
    let request = case.request();
    let started = Instant::now();
    let pcm = engine.synthesize(&request)?;
    let wall = started.elapsed().as_secs_f64();
    let wav = out.join(stage).join(format!("{}.wav", case.id));
    std::fs::create_dir_all(wav.parent().unwrap())?;
    pcm.save_wav(&wav)?;
    let m = metrics(&pcm, case.text.chars().count());
    let laci_attempts = pcm
        .laci_record
        .as_deref()
        .and_then(|record| serde_json::from_str::<Value>(record).ok())
        .and_then(|record| record["attempts"].as_u64())
        .map(|n| n as usize);
    eprintln!(
        "  {stage}/{}: {:.2}s audio in {wall:.2}s (rtf {:.3}), rms {:.1} dBFS, voiced {:.2}, {}",
        case.id,
        m.seconds,
        if m.seconds > 0.0 { wall / m.seconds } else { 0.0 },
        m.rms_db,
        m.voiced,
        case.label()
    );
    Ok(Rendered {
        stage,
        wall,
        metrics: m,
        hash: fnv1a(&pcm.samples),
        samples: pcm.samples,
        laci_attempts,
        read_frame: pcm.read_frame,
        case,
        wav,
    })
}

/// The Markdown table of the renderings, for experiments/steering/README.md.
fn print_table(rows: &[Rendered], diffs: &[(String, String, Option<usize>)]) {
    let diff_of = |stage: &str, id: &str| {
        diffs
            .iter()
            .find(|(s, _, _)| *s == format!("{stage}/{id}"))
            .and_then(|(_, _, at)| *at)
            .map_or("-".into(), |s| format!("{:.2}", s as f64 / 44100.0))
    };
    println!();
    println!("| stage/case | controls | audio, s | chars/s | RTF | peak, dBFS | RMS, dBFS | clipped | ZCR/s | HF ratio | voiced | first diff vs neutral, s | LACI attempts | fnv1a |");
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|");
    for r in rows {
        let m = r.metrics;
        println!(
            "| {}/{} | {} | {:.2} | {:.2} | {:.3} | {:.1} | {:.1} | {} | {:.0} | {:.3} | {:.2} | {} | {} | {:016x} |",
            r.stage,
            r.case.id,
            r.case.label(),
            m.seconds,
            m.chars_per_sec,
            if m.seconds > 0.0 { r.wall / m.seconds } else { 0.0 },
            m.peak_db,
            m.rms_db,
            m.clipped,
            m.zcr,
            m.hf_ratio,
            m.voiced,
            diff_of(r.stage, &r.case.id),
            r.laci_attempts.map_or("-".into(), |n| n.to_string()),
            r.hash
        );
    }
}

/// Blind listening pairs of docs/ru/steering.md: every steered rendering of the
/// trials, the ladders and the spans beside the neutral take of its text, the
/// sides shuffled by a fixed-seed generator, the key in key.json.
fn write_listening_pairs(out: &Path, rows: &[Rendered]) -> Value {
    let directory = out.join("listening");
    std::fs::create_dir_all(&directory).expect("create listening dir");
    let find_row = |stage: &str, id: &str| find(rows, stage, id);
    let mut pairs: Vec<(&Rendered, &Rendered)> = Vec::new();
    for id in TRIAL.iter().map(|d| format!("trial-{}", d.replace('.', "-"))) {
        pairs.push((find_row("b", &id), find_row("b", "neutral-start")));
    }
    // The ladders at the fixture seed only: one pair per dose.
    for r in rows.iter().filter(|r| r.stage == "c" && r.case.steered() && r.case.seed.unwrap_or(SEED) == SEED) {
        pairs.push((r, find_row("b", "neutral-start")));
    }
    // Every span rendering beside the neutral take of its text (neutral-<what>, see the span loop).
    let mut neutral_ids: Vec<(String, String)> = Vec::new();
    for r in rows.iter().filter(|r| r.stage == "b" && r.case.id.starts_with("neutral-") && r.case.label() == "neutral") {
        neutral_ids.push((r.case.text.clone(), r.case.id.clone()));
    }
    for r in rows.iter().filter(|r| r.stage == "b" && r.case.id.starts_with("span-") && !r.case.zero_dose()) {
        let neutral = neutral_ids
            .iter()
            .find(|(text, _)| *text == r.case.text)
            .map(|(_, id)| id.clone())
            .unwrap_or_else(|| panic!("no neutral take of {:?}", r.case.text));
        pairs.push((r, find_row("b", &neutral)));
    }
    // A 64-bit LCG with a fixed seed: the same shuffle on every run.
    let mut state = 0x2027_0131_5EED_42u64;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    let save = |r: &&Rendered, path: PathBuf| {
        Pcm {
            samples: r.samples.clone(),
            sample_rate: 44100,
            eos_frame: None,
            read_frame: None,
            laci_record: None,
        }
        .save_wav(path)
        .expect("save a listening WAV");
    };
    let mut key = Vec::new();
    for (i, (steered, neutral)) in pairs.iter().enumerate() {
        let steered_is_b = next() % 2 == 1;
        let (a, b) = if steered_is_b { (*neutral, *steered) } else { (*steered, *neutral) };
        save(&a, directory.join(format!("{i:02}-A.wav")));
        save(&b, directory.join(format!("{i:02}-B.wav")));
        key.push(json!({
            "pair": format!("{i:02}"),
            "text": steered.case.text,
            "steered_is": if steered_is_b { "B" } else { "A" },
            "steered": steered.case.label(),
            "steered_id": format!("{}/{}", steered.stage, steered.case.id),
        }));
    }
    let key = json!({ "instruction": "For every pair mark where the take is louder / faster / a whisper / more cheerful, or 'no difference'.", "pairs": key });
    std::fs::write(directory.join("key.json"), serde_json::to_string_pretty(&key).expect("serialize key")).expect("write key.json");
    eprintln!("  listening pairs: {} in {}", key["pairs"].as_array().map(Vec::len).unwrap_or(0), directory.display());
    key
}

fn env_required(name: &str, what: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => {
            eprintln!("error: env var {name} is not set (expected {what}); see the header of this file");
            std::process::exit(2);
        }
    }
}

fn config(steer: Option<&Path>) -> EngineConfig {
    let models = PathBuf::from(env_required(
        "ZONOS3_MODELS_DIR",
        "dir with backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf",
    ));
    EngineConfig {
        backbone: models.join("backbone-ptq.gguf"),
        zac: models.join("zac-keep2.gguf"),
        spk_encoder: Some(models.join("spk-encoder.gguf")),
        laci_heads: vec![(
            "ru".into(),
            PathBuf::from(env_required("ZONOS3_LACI_RU", "path to the Russian LACI heads JSON")),
        )],
        steer: steer.map(Path::to_path_buf),
        ..Default::default()
    }
}

/// The range of a metric over the neutral takes (the fixture seed and stage n).
fn neutral_band(rows: &[Rendered], metric: fn(&Metrics) -> f64) -> (f64, f64) {
    rows.iter()
        .filter(|r| (r.stage == "n") || (r.stage == "b" && r.case.id == "neutral-start"))
        .map(|r| metric(&r.metrics))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// One line per ladder dose: the three takes' min / mean / max of each metric against the
/// neutral band (six takes), and whether every take left the band the same way.
fn print_ladders(rows: &[Rendered]) -> Value {
    let metrics: [(&str, fn(&Metrics) -> f64, fn(f64) -> String); 4] = [
        ("RMS dBFS", |m| m.rms_db, |v| format!("{v:.1}")),
        ("duration x neutral", |m| m.seconds, |v| format!("{:.2}", v / NEUTRAL_SECONDS.with(std::cell::Cell::get))),
        ("voiced", |m| m.voiced, |v| format!("{v:.2}")),
        ("HF ratio", |m| m.hf_ratio, |v| format!("{v:.3}")),
    ];
    let mut doses: Vec<(String, f64)> = Vec::new();
    for r in rows.iter().filter(|r| r.stage == "c" && r.case.steered()) {
        let (id, dose) = (r.case.controls[0].id.clone(), r.case.controls[0].dose);
        if !doses.iter().any(|(i, d)| *i == id && *d == dose) {
            doses.push((id, dose));
        }
    }
    let mut out = Vec::new();
    for (id, dose) in doses {
        let takes: Vec<&Rendered> = rows
            .iter()
            .filter(|r| r.stage == "c" && r.case.controls.len() == 1 && r.case.controls[0].id == id && r.case.controls[0].dose == dose)
            .collect();
        let mut line = json!({ "id": id, "dose": dose, "takes": takes.len() });
        let mut text = String::new();
        for (name, metric, fmt) in metrics {
            let (lo, hi) = neutral_band(rows, metric);
            let values: Vec<f64> = takes.iter().map(|r| metric(&r.metrics)).collect();
            let (vmin, vmax) = values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
            let mean = values.iter().sum::<f64>() / values.len() as f64;
            let outside = if vmin > hi { "all HIGH" } else if vmax < lo { "all LOW" } else { "within" };
            line[name] = json!({ "min": vmin, "mean": mean, "max": vmax, "neutral_min": lo, "neutral_max": hi, "verdict": outside });
            text.push_str(&format!("  {name}: {} .. {} .. {} (mean {}), neutral {} .. {} -> {outside}
", fmt(vmin), fmt(mean), fmt(vmax), fmt(mean), fmt(lo), fmt(hi)));
        }
        println!();
        println!("{id} x {dose} ({} takes):", takes.len());
        print!("{text}");
        out.push(line);
    }
    Value::Array(out)
}

thread_local! {
    /// The neutral take's duration at the fixture seed, for the duration ratio column.
    static NEUTRAL_SECONDS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = std::env::var_os("ZONOS3_OUT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(".work/ai/steering/out"));
    let mut cases_path = root.join("experiments/steering/cases.json");
    let mut reference_dir = std::env::var_os("ZONOS3_REFERENCE_DIR").map(PathBuf::from);
    let mut quick = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => out = PathBuf::from(args.next().expect("--out DIR")),
            "--cases" => cases_path = PathBuf::from(args.next().expect("--cases FILE")),
            "--reference-dir" => reference_dir = Some(PathBuf::from(args.next().expect("--reference-dir DIR"))),
            "--quick" => quick = true,
            other => {
                eprintln!("unknown argument {other}; see the header of this file");
                std::process::exit(2);
            }
        }
    }
    std::fs::create_dir_all(&out).expect("create out dir");
    let steer = PathBuf::from(env_required("ZONOS3_STEER_GGUF", "path to steer.gguf"));
    let reference_wav = env_required("ZONOS3_REF_WAV", "path to the reference speaker WAV");
    let cases = load_cases(&cases_path);
    let extras = extra_cases(&cases, quick);
    let (spans, ladders): (Vec<Case>, Vec<Case>) = extras.into_iter().partition(|c| !c.id.starts_with("ladder-"));
    let base_mem = mem_sample();
    let peak = Peak::start();
    let started_all = Instant::now();
    let mut report = Report {
        out: out.clone(),
        checks: Vec::new(),
        matrix: Vec::new(),
    };
    let mut rows: Vec<Rendered> = Vec::new();
    let mut diffs: Vec<(String, String, Option<usize>)> = Vec::new();

    // ---- A: without steer.gguf — the v0.1.0 pipeline, the baseline ----
    eprintln!("== A: engine without steer.gguf ==");
    let started = Instant::now();
    let mut engine = Engine::load(&config(None)).expect("engine load A");
    let load_a = started.elapsed().as_secs_f64();
    let mem_load_a = mem_sample();
    engine.set_speaker_wav(&reference_wav).expect("speaker");
    let inventory = engine.steer_directions().expect("steer_directions");
    report.check(
        "A: an engine without steer.gguf lists no directions",
        inventory.is_empty(),
        format!("{} directions", inventory.len()),
    );
    let without_bundle = render(&engine, &out, "a", cases[2].clone());
    report.rejected("controls without a loaded bundle", "request", &without_bundle);
    for case in [&cases[0], &cases[6]] {
        rows.push(render(&engine, &out, "a", case.clone()).expect("render A"));
    }
    if let Some(dir) = &reference_dir {
        // The smoke test's order: castle, then metro on the same engine, seed 42.
        for (id, text) in [("castle-ru-seed42", CASTLE), ("metro-ru-seed42", METRO)] {
            let pcm = engine
                .synthesize(&SynthRequest::new(text).seed(SEED).temperature(TEMPERATURE).laci(true))
                .expect("reference rendering");
            let path = out.join("a").join(format!("{id}.wav"));
            pcm.save_wav(&path).expect("save the reference rendering");
            let old = std::fs::read(dir.join(format!("{id}.wav"))).expect("read the v0.1.0 WAV");
            let new = std::fs::read(&path).expect("read the rendering");
            let first = old.iter().zip(&new).position(|(x, y)| x != y);
            report.check(
                &format!("regression: a/{id}.wav == the v0.1.0 WAV of {}", dir.display()),
                old == new,
                format!(
                    "{} vs {} bytes, first differing byte {:?}",
                    old.len(),
                    new.len(),
                    first
                ),
            );
        }
    }
    let mem_a = mem_sample();
    drop(engine);
    eprintln!(
        "  [A] load {load_a:.1}s; after load ws {:.2} GiB, private {:.2} GiB; after the stage ws {:.2} GiB, private {:.2} GiB",
        gib(mem_load_a.working_set),
        gib(mem_load_a.private_bytes),
        gib(mem_a.working_set),
        gib(mem_a.private_bytes)
    );

    // ---- B: with steer.gguf ----
    eprintln!("== B: engine with steer.gguf ==");
    let started = Instant::now();
    let mut engine = Engine::load(&config(Some(&steer))).expect("engine load B");
    let load_b = started.elapsed().as_secs_f64();
    let mem_load_b = mem_sample();
    engine.set_speaker_wav(&reference_wav).expect("speaker");
    let inventory = engine.steer_directions().expect("steer_directions");
    let hidden = inventory.iter().filter(|d| d.hidden).count();
    let raw = inventory.len() - hidden;
    report.check(
        "B: inventory 65 directions = 39 hidden + 26 raw",
        inventory.len() == 65 && hidden == 39 && raw == 26,
        format!("{} directions: {} hidden, {} raw", inventory.len(), hidden, raw),
    );
    for id in TRIAL {
        let found = inventory.iter().find(|d| d.id == id);
        report.check(
            &format!("B: {id} is a hidden direction with a non-zero norm"),
            found.is_some_and(|d| d.hidden && d.norm > 0.0),
            found.map_or("missing".into(), |d| format!("source {:?}, norm {:.6}", d.source, d.norm)),
        );
    }
    let raw_id = inventory
        .iter()
        .find(|d| !d.hidden)
        .map(|d| d.id.clone())
        .expect("the bundle has a raw direction");
    let mut sets: Vec<(String, usize, usize)> = Vec::new();
    for d in &inventory {
        match sets.iter_mut().find(|(s, _, _)| *s == d.set) {
            Some(e) => {
                if d.hidden {
                    e.1 += 1;
                } else {
                    e.2 += 1;
                }
            }
            None => sets.push((d.set.clone(), usize::from(d.hidden), usize::from(!d.hidden))),
        }
    }
    eprintln!("  [B] sets: {}", sets.iter().map(|(s, h, r)| format!("{s} ({h} hidden, {r} raw)")).collect::<Vec<_>>().join(", "));

    // The fixtures, then the span probes: every steered rendering is compared with the neutral of its text.
    for case in cases.iter().chain(spans.iter()) {
        rows.push(render(&engine, &out, "b", case.clone()).expect("render B"));
    }
    // The same spans at the rate measured on the neutral take (audio frames / code points), the
    // client's measurement the reference asks for.
    let word_chars = SPAN_WORD_TEXT.chars().count() as f64;
    let measured = find(&rows, "b", "neutral-whisper-word").samples.len() as f64 / SAMPLES_PER_FRAME / word_chars;
    eprintln!("  [B] measured rate of «{SPAN_WORD_TEXT}»: {measured:.2} frames per code point");
    let mut measured_cases = Vec::new();
    for (what, target) in [("word", "тихо"), ("late-word", "повтори")] {
        let case = Case::plain(&format!("span-rate-measured-whisper-{what}"), SPAN_WORD_TEXT)
            .span_on(target, vec![Control::new("delivery.whisper", 0.5)])
            .at_rate(measured);
        rows.push(render(&engine, &out, "b", case.clone()).expect("render B"));
        measured_cases.push(case);
    }
    let a_start = find(&rows, "a", "neutral-start").hash;
    let a_repeat = find(&rows, "a", "neutral-repeat").hash;
    report.check(
        "A: neutral-repeat == neutral-start on the engine without the bundle",
        a_start == a_repeat,
        format!("{a_start:016x} vs {a_repeat:016x}"),
    );
    same(
        &mut report,
        "Г1: neutral with steer.gguf == neutral without it",
        find(&rows, "a", "neutral-start"),
        find(&rows, "b", "neutral-start"),
    );
    same(
        &mut report,
        "Г1: four controls at dose 0 == neutral without the bundle",
        find(&rows, "a", "neutral-start"),
        find(&rows, "b", "zero-dose"),
    );
    same(
        &mut report,
        "B: neutral-repeat == neutral-start on the engine with the bundle",
        find(&rows, "b", "neutral-start"),
        find(&rows, "b", "neutral-repeat"),
    );
    for case in cases.iter().filter(|c| c.id.starts_with("trial-")) {
        let pcm_ok = |r: &Rendered| r.metrics.finite && r.metrics.rms_db > -40.0 && r.samples.len() > 44100 / 2;
        let r = find(&rows, "b", &case.id);
        report.check(
            &format!("PCM: b/{} is finite and non-silent", case.id),
            pcm_ok(r),
            format!("{:.2}s, rms {:.1} dBFS, {} clipped", r.metrics.seconds, r.metrics.rms_db, r.metrics.clipped),
        );
        differs(&mut report, &format!("Г2: {} 0.5 changes the audio", case.id), find(&rows, "b", "neutral-start"), r);
    }
    // The span probes: accepted, finite, different from the neutral of their text, and untouched before the onset.
    for case in spans.iter().chain(measured_cases.iter()).filter(|c| c.steered()) {
        // span-{reading|rate-}<what> -> neutral-<what>, the neutral twin extra_cases added.
        let what = case
            .id
            .strip_prefix("span-")
            .and_then(|rest| rest.strip_prefix("reading-").or(Some(rest)))
            .and_then(|rest| rest.strip_prefix("rate-").or(Some(rest)))
            .and_then(|rest| rest.strip_suffix("-reading").or(Some(rest)))
            .and_then(|rest| rest.strip_suffix("-rate").or(Some(rest)))
            .unwrap_or(&case.id);
        // The controls of the word text share its neutral twin.
        let neutral_id = match case.id.as_str() {
            id if id.ends_with("-word") || id.ends_with("-late-word") => "neutral-whisper-word".to_string(),
            _ => format!("neutral-{what}"),
        };
        let r = find(&rows, "b", &case.id);
        let neutral = find(&rows, "b", &neutral_id);
        report.check(
            &format!("spans: b/{} accepted, finite and non-silent", case.id),
            r.metrics.finite && r.metrics.rms_db > -40.0,
            format!("{:.2}s, rms {:.1} dBFS, LACI attempts {:?}", r.metrics.seconds, r.metrics.rms_db, r.laci_attempts),
        );
        let at = first_diff(&neutral.samples, &r.samples);
        diffs.push((format!("b/{}", case.id), format!("b/{neutral_id}"), at));
        let secs = |s: Option<usize>| s.map_or("never".into(), |s| format!("{:.3}s", s as f64 / 44100.0));
        if case.zero_dose() {
            same(
                &mut report,
                &format!("control: {} (dose 0 on the span) == the neutral of its text", case.id),
                neutral,
                r,
            );
            continue;
        }
        differs(
            &mut report,
            &format!("Г3: {} differs from the neutral of its text", case.id),
            neutral,
            r,
        );
        let (audible, noise) = first_audible_diff(&neutral.samples, &r.samples);
        if case.follow == SpanFollow::Rate {
            // The rate schedule is fixed by the characters, so the span's first frame is known,
            // and the codes before its ramp are the neutral ones. The sheared stream lets the
            // delta reach the audio up to CODEBOOK_DELAY_FRAMES earlier (residual codebooks), so
            // the bound is at the bit level; the audible onset is recorded beside it.
            let onset_frames = case.earliest_frame();
            let bound = ((onset_frames - CODEBOOK_DELAY_FRAMES).max(0.0) * SAMPLES_PER_FRAME) as usize;
            let ok = at.is_none_or(|s| s >= bound);
            report.check(
                &format!("Г3: {} differs from neutral no earlier than the codebook delay before its ramp (frame {onset_frames:.0})", case.id),
                ok,
                format!(
                    "first bit difference {} (>= {:.2}s required); first audible (>{AUDIBLE}) difference {};                      largest sub-audible difference before it {noise:.2e}",
                    secs(at),
                    bound as f64 / 44100.0,
                    secs(audible)
                ),
            );
        } else {
            // The reading position is the model's, so only the differences are recorded.
            report.check(
                &format!("Г3: {} (reading) differs from the neutral of its text", case.id),
                true,
                format!(
                    "first audible (>{AUDIBLE}) difference {}; first bit difference {};                      largest sub-audible difference before it {noise:.2e}",
                    secs(audible),
                    secs(at)
                ),
            );
        }
    }
    // First differences of the whole-phrase trials against the neutral of the same text.
    for case in cases.iter().filter(|c| c.id.starts_with("trial-")) {
        let at = first_diff(&find(&rows, "b", "neutral-start").samples, &find(&rows, "b", &case.id).samples);
        diffs.push((format!("b/{}", case.id), "b/neutral-start".into(), at));
    }
    // Г4: the steered calls above leave no trace in a later neutral take.
    rows.push(render(&engine, &out, "b", Case::plain("neutral-after-steered", TRIAL_TEXT)).expect("render"));
    same(
        &mut report,
        "Г4: neutral after the steered calls == the baseline without the bundle",
        find(&rows, "a", "neutral-start"),
        find(&rows, "b", "neutral-after-steered"),
    );

    // ---- the error matrix ----
    eprintln!("== B: error matrix ==");
    let span_text = "Скажи тихо, потом повтори.";
    let whisper = Control::new("delivery.whisper", 0.5);
    let matrix: Vec<(&str, &str, Case)> = vec![
        (
            "unknown direction id",
            "request",
            Case::plain("matrix", TRIAL_TEXT).control("delivery.nosuch", 1.0),
        ),
        (
            "raw control on a span",
            "request",
            Case::plain("matrix", span_text).span_on("тихо", vec![Control::new(&raw_id, 0.5)]),
        ),
        (
            "overlapping spans [9,15) and [6,10)",
            "request",
            Case::plain("matrix", span_text).span(9, 15, [whisper.clone()]).span(6, 10, [whisper.clone()]),
        ),
        (
            "span outside the text [0,1000)",
            "request",
            Case::plain("matrix", span_text).span(0, 1000, [whisper.clone()]),
        ),
        (
            "empty span [10,6)",
            "request",
            Case::plain("matrix", span_text).span(10, 6, [whisper.clone()]),
        ),
        (
            "non-finite dose",
            "request",
            Case::plain("matrix", TRIAL_TEXT).control("delivery.loud", f64::NAN),
        ),
        (
            "control id with a NUL byte",
            "arg",
            Case::plain("matrix", TRIAL_TEXT).control("delivery.loud\0", 1.0),
        ),
    ];
    for (name, expected, case) in matrix {
        report.rejected(name, expected, &render(&engine, &out, "rejected", case));
    }
    rows.push(render(&engine, &out, "b", Case::plain("neutral-after-matrix", TRIAL_TEXT)).expect("render"));
    same(
        &mut report,
        "matrix: neutral after the rejected requests == the baseline",
        find(&rows, "a", "neutral-start"),
        find(&rows, "b", "neutral-after-matrix"),
    );

    // ---- N: the noise band — the neutral phrase at other seeds ----
    // Sampling at 0.65 varies every take; this is the range a steered take has to leave to count as an effect.
    eprintln!("== N: neutral at other seeds ==");
    let noise_seeds = [1u32, 2, 3, 4, 5];
    for seed in noise_seeds {
        let case = Case::plain(&format!("neutral-seed-{seed}"), TRIAL_TEXT).at_seed(seed);
        let before = rows.len();
        rows.push(render(&engine, &out, "n", case).expect("render N"));
        let at = first_diff(&find(&rows, "b", "neutral-start").samples, &rows[before].samples);
        diffs.push((format!("n/neutral-seed-{seed}"), "b/neutral-start".into(), at));
    }

    // ---- C: the dose ladders on the same engine ----
    if !ladders.is_empty() {
        eprintln!("== C: dose ladders ==");
        for case in &ladders {
            rows.push(render(&engine, &out, "c", case.clone()).expect("render C"));
            let at = first_diff(&find(&rows, "b", "neutral-start").samples, &rows.last().unwrap().samples);
            diffs.push((format!("c/{}", case.id), "b/neutral-start".into(), at));
        }
        let ladders: Vec<&Rendered> = rows.iter().filter(|r| r.stage == "c").collect();
        let bad: Vec<String> = ladders
            .iter()
            .filter(|r| !(r.metrics.finite && r.metrics.rms_db > -40.0 && r.metrics.clipped == 0))
            .map(|r| format!("{} ({:.1} dBFS, {} clipped)", r.case.id, r.metrics.rms_db, r.metrics.clipped))
            .collect();
        report.check(
            "PCM: every ladder take is finite, non-silent and unclipped",
            bad.is_empty(),
            format!("{} takes{}", ladders.len(), if bad.is_empty() { String::new() } else { "; ".to_string() + &bad.join("; ") }),
        );
        rows.push(render(&engine, &out, "c", Case::plain("neutral-after-ladders", TRIAL_TEXT)).expect("render"));
        same(
            &mut report,
            "Г4: neutral after the ladders == the baseline",
            find(&rows, "a", "neutral-start"),
            find(&rows, "c", "neutral-after-ladders"),
        );
    }
    let mem_b = mem_sample();
    drop(engine);
    let listening = write_listening_pairs(&out, &rows);
    let peak_mem = peak.finish();
    let total = started_all.elapsed().as_secs_f64();
    eprintln!(
        "  [B] load {load_b:.1}s; after load ws {:.2} GiB, private {:.2} GiB; after the stages ws {:.2} GiB, private {:.2} GiB; peak ws {:.2} GiB, private {:.2} GiB; total {total:.0}s",
        gib(mem_load_b.working_set),
        gib(mem_load_b.private_bytes),
        gib(mem_b.working_set),
        gib(mem_b.private_bytes),
        gib(peak_mem.working_set),
        gib(peak_mem.private_bytes)
    );
    NEUTRAL_SECONDS.with(|n| n.set(find(&rows, "b", "neutral-start").metrics.seconds));
    print_table(&rows, &diffs);
    let ladders_report = print_ladders(&rows);
    let rendered: Vec<&Rendered> = rows.iter().collect();
    let total_audio: f64 = rendered.iter().map(|r| r.metrics.seconds).sum();
    let total_wall: f64 = rendered.iter().map(|r| r.wall).sum();
    let rtf_of = |stage: &str| {
        let (a, w): (f64, f64) = rows
            .iter()
            .filter(|r| r.stage == stage)
            .fold((0.0, 0.0), |(a, w), r| (a + r.metrics.seconds, w + r.wall));
        if a > 0.0 { w / a } else { 0.0 }
    };
    println!();
    println!(
        "audio {total_audio:.1}s rendered in {total_wall:.1}s (RTF {:.3}); neutral RTF a {:.3}, b {:.3}, c {:.3}",
        total_wall / total_audio,
        rtf_of("a"),
        rtf_of("b"),
        rtf_of("c")
    );
    println!(
        "memory: baseline ws {:.2} GiB; load A {load_a:.1}s -> ws {:.2} GiB (private {:.2}); load B {load_b:.1}s -> ws {:.2} GiB (private {:.2}); peak ws {:.2} GiB (private {:.2})",
        gib(base_mem.working_set),
        gib(mem_load_a.working_set),
        gib(mem_load_a.private_bytes),
        gib(mem_load_b.working_set),
        gib(mem_load_b.private_bytes),
        gib(peak_mem.working_set),
        gib(peak_mem.private_bytes)
    );
    let meta = json!({
        "seed": SEED,
        "temperature": TEMPERATURE,
        "quick": quick,
        "load_a_s": load_a,
        "load_b_s": load_b,
        "mem_baseline": {"ws": base_mem.working_set, "private": base_mem.private_bytes},
        "mem_after_load_a": {"ws": mem_load_a.working_set, "private": mem_load_a.private_bytes},
        "mem_after_load_b": {"ws": mem_load_b.working_set, "private": mem_load_b.private_bytes},
        "mem_peak": {"ws": peak_mem.working_set, "private": peak_mem.private_bytes},
        "total_s": total,
        "audio_s": total_audio,
        "synthesis_wall_s": total_wall,
        "rtf_all": total_wall / total_audio,
        "rtf_a": rtf_of("a"),
        "rtf_b": rtf_of("b"),
        "rtf_c": rtf_of("c"),
        "noise_band": {
            "seeds": noise_seeds,
            "rms_dbfs": neutral_band(&rows, |m| m.rms_db),
            "seconds": neutral_band(&rows, |m| m.seconds),
            "chars_per_s": neutral_band(&rows, |m| m.chars_per_sec),
            "voiced": neutral_band(&rows, |m| m.voiced),
            "hf_ratio": neutral_band(&rows, |m| m.hf_ratio),
        },
        "ladders": ladders_report,
    });
    let mut meta = meta;
    meta["listening_pairs"] = listening["pairs"].clone();
    report.write(meta, &inventory, &rows, &diffs);
    let failures = report.failures();
    println!();
    println!("{} checks, {} failures; report: {}", report.checks.len() + report.matrix.len(), failures, out.join("report.json").display());
    std::process::exit(if failures == 0 { 0 } else { 1 });
}
