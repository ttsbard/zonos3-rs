//! Steering invariants with the real model kit and steer.gguf (research/steering).
//!
//! Run:  .\scripts\cargo.ps1 test -p zonos3 --release --test steering -- --ignored --nocapture
//!
//! Required env:
//!   ZONOS3_MODELS_DIR  model kit dir (backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf)
//!   ZONOS3_STEER_GGUF  steer.gguf
//!   ZONOS3_LACI_RU     Russian LACI heads JSON
//!   ZONOS3_REF_WAV     reference speaker WAV
//! Optional env:
//!   ZONOS3_OUT_DIR     output dir for the WAVs (default: <workspace>/target/steering)
//!
//! Two engines are loaded in turn on one voice and seed: without the bundle
//! (the baseline) and with it. The checks follow docs/ru/steering.md:
//!   Г1  neutral without the file == neutral with it, and dose 0 == neutral (bit-exact);
//!   Г2  the four trial controls change the audio and stay finite;
//!   Г3  a rate-scheduled span's audio differs from neutral no earlier than the
//!       codebook delay before its ramp (the sheared stream's residual codebooks);
//!       a span at dose 0 is bit-identical to neutral;
//!   Г4  after steered calls the neutral take equals the baseline;
//!   the error matrix (docs/ru/steering.md).
use std::path::PathBuf;
use zonos3::{Control, Engine, EngineConfig, Error, Pcm, SpanFollow, SynthRequest};

const SEED: u32 = 42;
const TEXT: &str = "Сегодня мы встретимся у старого моста.";
const SPAN_TEXT: &str = "Скажи тихо, потом повтори.";
const SAMPLES_PER_FRAME: usize = 2940; // 44100 Hz at the codec's 15 frames/s
const RAMP_FRAMES: usize = 3; // the core's span ramp
const CODEBOOK_DELAY: usize = 9; // n_codebooks - 1: a step's residual codebooks belong to the 9 frames before

fn env_required(name: &str, what: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => panic!("env var {name} is not set (expected {what}); see the header of this file"),
    }
}

fn config(steer: Option<PathBuf>) -> EngineConfig {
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
        steer,
        ..Default::default()
    }
}

/// FNV-1a over the sample bits: equal hashes mean bit-identical clips.
fn fnv1a(pcm: &Pcm) -> u64 {
    pcm.samples.iter().fold(0xcbf29ce484222325u64, |h, v| {
        v.to_le_bytes()
            .iter()
            .fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
    })
}

fn request(text: &str) -> SynthRequest {
    SynthRequest::new(text).seed(SEED).temperature(0.65)
}

fn check_pcm(pcm: &Pcm, what: &str) {
    assert_eq!(pcm.sample_rate, 44100, "{what}: sample rate");
    assert!(pcm.all_finite(), "{what}: non-finite samples");
    assert!(pcm.mean_abs() > 1e-5, "{what}: silent output");
    assert!(pcm.duration_secs() > 0.5, "{what}: suspiciously short");
}

/// The first sample where two clips differ.
fn first_diff(a: &Pcm, b: &Pcm) -> Option<usize> {
    a.samples
        .iter()
        .zip(&b.samples)
        .position(|(x, y)| x.to_bits() != y.to_bits())
}

/// The code point range of the first occurrence of `target` in `text`.
fn char_range(text: &str, target: &str) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    let want: Vec<char> = target.chars().collect();
    let start = (0..=chars.len() - want.len())
        .find(|&i| chars[i..i + want.len()] == want[..])
        .expect("target in text");
    (start, start + want.len())
}

fn out_dir() -> PathBuf {
    let dir = match std::env::var("ZONOS3_OUT_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/steering"),
    };
    std::fs::create_dir_all(&dir).expect("create output dir");
    dir
}

fn rejected(engine: &Engine, request: &SynthRequest, what: &str, needle: &str) {
    let err = engine
        .synthesize(request)
        .expect_err(&format!("{what} must be rejected"));
    eprintln!("[steer] {what} -> {err}");
    assert!(matches!(err, Error::Request(_)), "{what}: got {err:?}");
    let message = err.to_string();
    assert!(message.contains(needle), "{what}: expected {needle:?} in {message:?}");
}

#[test]
#[ignore = "needs the real model kit and steer.gguf"]
fn steering_invariants() {
    let steer = PathBuf::from(env_required("ZONOS3_STEER_GGUF", "path to steer.gguf"));
    let ref_wav = env_required("ZONOS3_REF_WAV", "path to the reference speaker WAV");
    let out = out_dir();
    let whisper = Control::new("delivery.whisper", 0.5);

    // ---- A: the baseline, without the bundle ----
    let mut engine = Engine::load(&config(None)).expect("engine load A");
    engine.set_speaker_wav(&ref_wav).expect("speaker");
    let directions = engine.steer_directions().expect("steer_directions");
    assert!(directions.is_empty(), "an engine without steer.gguf listed {} directions", directions.len());
    let baseline = engine.synthesize(&request(TEXT)).expect("baseline");
    check_pcm(&baseline, "baseline");
    let baseline_hash = fnv1a(&baseline);
    baseline.save_wav(out.join("a-neutral.wav")).unwrap();
    // The error matrix: controls without a loaded bundle.
    let err = engine
        .synthesize(&request(TEXT).control("delivery.loud", 1.0))
        .expect_err("controls without a bundle must be rejected");
    eprintln!("[steer] controls without a bundle -> {err}");
    assert!(matches!(err, Error::Request(_)), "got {err:?}");
    drop(engine);

    // ---- B: with the bundle ----
    let mut engine = Engine::load(&config(Some(steer))).expect("engine load B");
    engine.set_speaker_wav(&ref_wav).expect("speaker");
    let directions = engine.steer_directions().expect("steer_directions");
    let hidden = directions.iter().filter(|d| d.hidden).count();
    eprintln!(
        "[steer] inventory: {} directions, {} hidden, {} raw",
        directions.len(),
        hidden,
        directions.len() - hidden
    );
    assert_eq!(directions.len(), 65, "the pinned bundle carries 65 directions");
    assert_eq!(hidden, 39, "39 hidden directions");
    assert_eq!(directions.len() - hidden, 26, "26 raw directions");
    for id in ["delivery.whisper", "delivery.loud", "delivery.tempo", "emotions.happy"] {
        let d = directions
            .iter()
            .find(|d| d.id == id)
            .unwrap_or_else(|| panic!("{id} missing from the bundle"));
        assert!(d.hidden, "{id}: expected a hidden direction");
        assert!(d.norm > 0.0, "{id}: zero norm");
        assert_eq!(d.set, id.split('.').next().unwrap());
        assert_eq!(d.name, id.split('.').nth(1).unwrap());
        assert!(d.source.is_some(), "{id}: a hidden direction has a bank source");
    }
    let raw_id = directions
        .iter()
        .find(|d| !d.hidden)
        .expect("a raw direction")
        .id
        .clone();

    // Г1: the bundle changes nothing by itself, nor do zero doses.
    let neutral = engine.synthesize(&request(TEXT)).expect("neutral with the bundle");
    check_pcm(&neutral, "neutral with the bundle");
    neutral.save_wav(out.join("b-neutral.wav")).unwrap();
    assert_eq!(
        fnv1a(&neutral),
        baseline_hash,
        "Г1: neutral with steer.gguf differs from neutral without it"
    );
    let zero = engine
        .synthesize(
            &request(TEXT)
                .control("delivery.whisper", 0.0)
                .control("delivery.loud", 0.0)
                .control("delivery.tempo", 0.0)
                .control("emotions.happy", 0.0),
        )
        .expect("zero dose");
    assert_eq!(fnv1a(&zero), baseline_hash, "Г1: four controls at dose 0 differ from neutral");
    let again = engine.synthesize(&request(TEXT)).expect("neutral repeat");
    assert_eq!(fnv1a(&again), baseline_hash, "neutral repeat with the same seed differs");

    // Г2: the four trial controls at dose 0.5 change the audio and stay finite.
    for id in ["delivery.whisper", "delivery.loud", "delivery.tempo", "emotions.happy"] {
        let pcm = engine
            .synthesize(&request(TEXT).control(id, 0.5))
            .unwrap_or_else(|e| panic!("{id} 0.5: {e}"));
        check_pcm(&pcm, &format!("{id} 0.5"));
        pcm.save_wav(out.join(format!("b-{}.wav", id.replace('.', "-")))).unwrap();
        assert_ne!(
            first_diff(&neutral, &pcm),
            None,
            "{id} 0.5: identical to the neutral take"
        );
        eprintln!(
            "[steer] {id} 0.5: {:.2}s, first differing sample {:?}",
            pcm.duration_secs(),
            first_diff(&neutral, &pcm)
        );
    }

    // Г3: spans with the rate schedule. A span at dose 0 walks the span path without a delta
    // and must render exactly like neutral; a steered one differs from neutral no earlier than
    // the codebook delay before its ramp (the codes before the ramp are the neutral ones).
    let span_neutral = engine.synthesize(&request(SPAN_TEXT)).expect("neutral span text");
    check_pcm(&span_neutral, "neutral span text");
    span_neutral.save_wav(out.join("b-span-neutral.wav")).unwrap();
    let (start, end) = char_range(SPAN_TEXT, "тихо");
    assert_eq!((start, end), (6, 10), "the fixture range of «тихо»");
    let zero = engine
        .synthesize(&request(SPAN_TEXT).span(start, end, [Control::new("delivery.whisper", 0.0)]))
        .expect("span at dose 0");
    assert_eq!(fnv1a(&zero), fnv1a(&span_neutral), "a span at dose 0 differs from neutral");

    let span = engine
        .synthesize(&request(SPAN_TEXT).span(start, end, [whisper.clone()]))
        .expect("one span");
    check_pcm(&span, "one span");
    span.save_wav(out.join("b-span-whisper-rate.wav")).unwrap();
    let diff = first_diff(&span_neutral, &span).expect("the span take differs from neutral");
    eprintln!("[steer] span [6,10) rate: first differing sample {diff} ({:.3}s)", diff as f64 / 44100.0);

    // A late span has a positive bound: «повтори» opens its ramp at frame 17 - 3, and the
    // residual codebooks of the 9 frames before may carry the delta.
    let (late_start, late_end) = char_range(SPAN_TEXT, "повтори");
    let bound = (late_start - RAMP_FRAMES - CODEBOOK_DELAY) * SAMPLES_PER_FRAME;
    let late = engine
        .synthesize(&request(SPAN_TEXT).span(late_start, late_end, [whisper.clone()]))
        .expect("late span");
    check_pcm(&late, "late span");
    late.save_wav(out.join("b-span-whisper-rate-late.wav")).unwrap();
    let diff = first_diff(&span_neutral, &late).expect("the late span take differs from neutral");
    eprintln!(
        "[steer] span [{late_start},{late_end}) rate: first differing sample {diff} ({:.3}s), bound {bound} ({:.3}s)",
        diff as f64 / 44100.0,
        bound as f64 / 44100.0
    );
    assert!(diff >= bound, "Г3: the span take differs from neutral before {bound} ({diff})");

    // Two spans in reverse text order: accepted (the core sorts them), still within the bound.
    let two = engine
        .synthesize(&request(SPAN_TEXT).span(late_start, late_end, [Control::new("delivery.loud", 2.0)]).span(start, end, [whisper.clone()]))
        .expect("two spans out of order");
    check_pcm(&two, "two spans");
    two.save_wav(out.join("b-span-two-rate.wav")).unwrap();
    assert_ne!(first_diff(&span_neutral, &two), None, "the two-span take equals neutral");
    assert_ne!(first_diff(&span, &two), None, "the loud span on «повтори» changed nothing");

    // The rate measured on the neutral take places the spans where the words are spoken.
    let measured = span_neutral.samples.len() as f64 / SAMPLES_PER_FRAME as f64 / SPAN_TEXT.chars().count() as f64;
    let rated = engine
        .synthesize(&request(SPAN_TEXT).span(start, end, [whisper.clone()]).span_rate(measured))
        .expect("span at the measured rate");
    check_pcm(&rated, "span at the measured rate");
    rated.save_wav(out.join("b-span-whisper-rate-measured.wav")).unwrap();
    let err = engine
        .synthesize(&request(SPAN_TEXT).span(start, end, [whisper.clone()]).span_rate(f64::NAN))
        .expect_err("a non-finite rate must be rejected");
    eprintln!("[steer] non-finite span rate -> {err}");
    assert!(matches!(err, Error::Arg(_)), "got {err:?}");
    assert!(err.to_string().contains("span_rate"), "{err}");

    // The reading follow (the language has heads) is accepted too.
    let reading = engine
        .synthesize(&request(SPAN_TEXT).span(start, end, [whisper.clone()]).span_follow(SpanFollow::Reading))
        .expect("span following the reading");
    check_pcm(&reading, "span following the reading");
    reading.save_wav(out.join("b-span-whisper-reading.wav")).unwrap();
    assert_ne!(first_diff(&span_neutral, &reading), None, "the reading take equals neutral");

    // Г4: none of the steered calls above carries into a later neutral take.
    let after = engine.synthesize(&request(TEXT)).expect("neutral after the steered calls");
    assert_eq!(
        fnv1a(&after),
        baseline_hash,
        "Г4: neutral after the steered calls differs from the baseline"
    );

    // The error matrix: every rejected request is refused before generating, with its reason.
    rejected(
        &engine,
        &request(TEXT).control("delivery.nosuch", 1.0),
        "unknown id",
        "Unknown control",
    );
    rejected(
        &engine,
        &request(SPAN_TEXT).span(start, end, [Control::new(&raw_id, 0.5)]),
        "raw control on a span",
        "cannot vary inside a request",
    );
    rejected(
        &engine,
        &request(SPAN_TEXT).span(9, 15, [whisper.clone()]).span(6, 10, [whisper.clone()]),
        "overlapping spans",
        "overlap",
    );
    rejected(
        &engine,
        &request(SPAN_TEXT).span(0, 1000, [whisper.clone()]),
        "span outside the text",
        "outside the text",
    );
    rejected(
        &engine,
        &request(SPAN_TEXT).span(10, 6, [whisper.clone()]),
        "empty span",
        "outside the text",
    );
    rejected(
        &engine,
        &request(TEXT).control("delivery.loud", f64::NAN),
        "non-finite dose",
        "must be finite",
    );
    let err = engine
        .synthesize(&request(TEXT).control("delivery.loud\0", 1.0))
        .expect_err("a NUL byte in an id must be rejected");
    eprintln!("[steer] NUL byte in an id -> {err}");
    assert!(matches!(err, Error::Arg(_)), "got {err:?}");
    // The engine is intact after the rejections.
    let after = engine.synthesize(&request(TEXT)).expect("neutral after the rejected requests");
    assert_eq!(
        fnv1a(&after),
        baseline_hash,
        "neutral after the rejected requests differs from the baseline"
    );
}
