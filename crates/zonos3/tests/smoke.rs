//! Smoke test with the real model kit (stage 1 acceptance).
//!
//! Run:  .\scripts\cargo.ps1 test -p zonos3 --release --test smoke -- --ignored --nocapture
//!
//! Required env:
//!   ZONOS3_MODELS_DIR  model kit dir (backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf)
//!   ZONOS3_LACI_RU     Russian LACI heads JSON
//!   ZONOS3_REF_WAV     reference speaker WAV
//! Optional env:
//!   ZONOS3_OUT_DIR     output dir for the written WAVs
//!                      (default: <workspace>/target/smoke)
use std::path::PathBuf;
use std::time::Instant;

fn env_required(name: &str, what: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => panic!("env var {name} is not set (expected {what}); see the header of this file"),
    }
}

fn models_dir() -> PathBuf {
    PathBuf::from(env_required(
        "ZONOS3_MODELS_DIR",
        "dir with backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf",
    ))
}

fn out_dir() -> PathBuf {
    let dir = match std::env::var("ZONOS3_OUT_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/smoke"),
    };
    std::fs::create_dir_all(&dir).expect("create smoke output dir");
    dir
}

fn engine() -> zonos3::Engine {
    let models = models_dir();
    let laci_ru = env_required("ZONOS3_LACI_RU", "path to the Russian LACI heads JSON");
    let config = zonos3::EngineConfig {
        backbone: models.join("backbone-ptq.gguf"),
        zac: models.join("zac-keep2.gguf"),
        spk_encoder: Some(models.join("spk-encoder.gguf")),
        laci_heads: vec![("ru".into(), PathBuf::from(laci_ru))],
        ..Default::default()
    };
    let started = Instant::now();
    let engine = zonos3::Engine::load(&config).expect("engine load");
    eprintln!("[smoke] engine load: {:.1?}", started.elapsed());
    engine
}

fn check_pcm(pcm: &zonos3::Pcm, what: &str) {
    eprintln!(
        "[smoke] {what}: {:.2}s pcm, {} samples @ {} Hz, mean|x|={:.5}, eos={:?}, read={:?}",
        pcm.duration_secs(),
        pcm.samples.len(),
        pcm.sample_rate,
        pcm.mean_abs(),
        pcm.eos_frame,
        pcm.read_frame
    );
    assert_eq!(pcm.sample_rate, 44100, "{what}: sample rate");
    assert!(!pcm.samples.is_empty(), "{what}: empty pcm");
    assert!(pcm.all_finite(), "{what}: non-finite samples");
    assert!(pcm.mean_abs() > 1e-5, "{what}: silent output");
    assert!(pcm.duration_secs() > 0.5, "{what}: suspiciously short");
}

#[test]
#[ignore = "needs the real model kit"]
fn russian_castle_seed42() {
    let mut engine = engine();
    let ref_wav = env_required("ZONOS3_REF_WAV", "path to the reference speaker WAV");
    let started = Instant::now();
    engine.set_speaker_wav(&ref_wav).expect("speaker from wav");
    eprintln!("[smoke] speaker embed: {:.1?}", started.elapsed());

    let request = zonos3::SynthRequest::new("На горе стоял старый замок, а на двери висел замок.")
        .seed(42)
        .temperature(0.65)
        .laci(true);
    let started = Instant::now();
    let pcm = engine.synthesize(&request).expect("synthesize castle");
    let wall = started.elapsed();
    check_pcm(&pcm, "castle");
    let rtf = wall.as_secs_f64() / pcm.duration_secs();
    eprintln!(
        "[smoke] castle: wall {:.1?}, rtf {:.3}, laci record: {}",
        wall,
        rtf,
        pcm.laci_record.as_deref().unwrap_or("<none>")
    );
    // LACI actually engaged: a session record exists and reports the end.
    let record = pcm.laci_record.as_deref().expect("laci record missing");
    assert!(record.contains("\"attempts\""), "record looks wrong: {record}");
    assert!(record.contains("\"end\""), "record has no end: {record}");

    let out = out_dir().join("castle-ru-seed42.wav");
    pcm.save_wav(&out).expect("save wav");
    eprintln!("[smoke] wrote {}", out.display());

    // A second, different phrase on the same engine (sequential reuse).
    let second = engine
        .synthesize(
            &zonos3::SynthRequest::new("Привет! Ты уже дома? Я думала, мы встретимся у метро.")
                .seed(42)
                .temperature(0.65),
        )
        .expect("second synthesize");
    check_pcm(&second, "metro");
    let out = out_dir().join("metro-ru-seed42.wav");
    second.save_wav(&out).expect("save wav");
    eprintln!("[smoke] wrote {}", out.display());
}
