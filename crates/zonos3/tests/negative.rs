//! Dangerous negative cases, run separately from the unit tests:
//!   .\scripts\cargo.ps1 test -p zonos3 --release --test negative -- --ignored --nocapture
//!
//! Uses the real model dir to construct incompatible-model situations.
//!
//! Required env:
//!   ZONOS3_MODELS_DIR  model kit dir (backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf)
//!   ZONOS3_REF_WAV     reference speaker WAV (bad_wav_and_state_errors only)
use std::path::PathBuf;

fn env_required(name: &str, what: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => panic!("env var {name} is not set (expected {what}); see the header of this file"),
    }
}

fn models() -> PathBuf {
    PathBuf::from(env_required(
        "ZONOS3_MODELS_DIR",
        "dir with backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf",
    ))
}

#[test]
#[ignore = "needs the real model kit"]
fn missing_backbone_is_model_error() {
    let config = zonos3::EngineConfig {
        backbone: models().join("no-such-file.gguf"),
        zac: models().join("zac-keep2.gguf"),
        ..Default::default()
    };
    let err = zonos3::Engine::load(&config).err().expect("missing backbone must fail");
    eprintln!("[neg] missing backbone -> {err}");
    assert!(matches!(err, zonos3::Error::Model(_)), "got {err:?}");
}

#[test]
#[ignore = "needs the real model kit"]
fn decoder_as_backbone_is_incompatible() {
    // The ZAC decoder GGUF is not a backbone: must fail cleanly, not crash.
    let config = zonos3::EngineConfig {
        backbone: models().join("zac-keep2.gguf"),
        zac: models().join("zac-keep2.gguf"),
        ..Default::default()
    };
    let err = zonos3::Engine::load(&config).err().expect("zac as backbone must fail");
    eprintln!("[neg] decoder as backbone -> {err}");
    assert!(matches!(err, zonos3::Error::Model(_)), "got {err:?}");
}

#[test]
#[ignore = "needs the real model kit"]
fn backbone_as_decoder_is_incompatible() {
    let config = zonos3::EngineConfig {
        backbone: models().join("backbone-ptq.gguf"),
        zac: models().join("backbone-ptq.gguf"),
        ..Default::default()
    };
    let err = zonos3::Engine::load(&config).err().expect("backbone as zac must fail");
    eprintln!("[neg] backbone as decoder -> {err}");
    assert!(matches!(err, zonos3::Error::Model(_)), "got {err:?}");
}

#[test]
#[ignore = "needs the real model kit"]
fn bad_wav_and_state_errors() {
    // A WAV that is not a WAV at all.
    let tmp = std::env::temp_dir().join("zonos3-neg-not-a-wav.bin");
    std::fs::write(&tmp, b"this is not a wave file at all").unwrap();
    let mut engine = zonos3::Engine::load(&zonos3::EngineConfig {
        backbone: models().join("backbone-ptq.gguf"),
        zac: models().join("zac-keep2.gguf"),
        spk_encoder: Some(models().join("spk-encoder.gguf")),
        ..Default::default()
    })
    .expect("engine load");
    let err = engine.set_speaker_wav(&tmp).expect_err("garbage wav must fail");
    eprintln!("[neg] garbage wav -> {err}");
    assert!(matches!(err, zonos3::Error::Wav(_)), "got {err:?}");

    // Synthesize before any speaker is set.
    let err = engine
        .synthesize(&zonos3::SynthRequest::new("Проверка состояния."))
        .expect_err("synthesize without speaker must fail");
    eprintln!("[neg] no speaker -> {err}");
    assert!(matches!(err, zonos3::Error::State(_)), "got {err:?}");

    // NaN in the speaker PCM.
    let err = engine
        .set_speaker_pcm(&[0.0, f32::NAN, 0.1], 44100)
        .expect_err("NaN pcm must fail");
    eprintln!("[neg] NaN pcm -> {err}");
    assert!(matches!(err, zonos3::Error::Audio(_)), "got {err:?}");

    // Wrong sample rate.
    let err = engine
        .set_speaker_pcm(&[0.0; 8000], 8000)
        .expect_err("8000 Hz pcm must fail");
    eprintln!("[neg] 8 kHz pcm -> {err}");
    assert!(matches!(err, zonos3::Error::Audio(_)), "got {err:?}");

    // Unsupported language is a request error.
    let ref_wav = env_required("ZONOS3_REF_WAV", "path to the reference speaker WAV");
    engine.set_speaker_wav(&ref_wav).expect("speaker");
    let err = engine
        .synthesize(&zonos3::SynthRequest::new("Hello").language("xx"))
        .expect_err("bad language must fail");
    eprintln!("[neg] language xx -> {err}");
    assert!(matches!(err, zonos3::Error::Request(_)), "got {err:?}");

    std::fs::remove_file(&tmp).ok();
}
