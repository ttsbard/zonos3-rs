//! speak.rs — synthesize text to a WAV file.
//!
//! Usage:
//!   cargo run -p zonos3 --release --example speak -- <text> [out.wav]
//!
//! Required env:
//!   ZONOS3_MODELS_DIR  model kit dir (backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf)
//!   ZONOS3_LACI_RU     Russian LACI heads JSON
//!   ZONOS3_REF_WAV     reference speaker WAV
use std::path::PathBuf;
use std::time::Instant;

fn env_required(name: &str, what: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => {
            eprintln!("error: env var {name} is not set (expected {what})");
            std::process::exit(2);
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let text = args.next().unwrap_or_else(|| {
        eprintln!("usage: speak <text> [out.wav]");
        std::process::exit(2);
    });
    let out = args
        .next()
        .unwrap_or_else(|| "speak.wav".into());

    let models = PathBuf::from(env_required(
        "ZONOS3_MODELS_DIR",
        "dir with backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf",
    ));
    let laci_ru = env_required("ZONOS3_LACI_RU", "path to the Russian LACI heads JSON");
    let ref_wav = env_required("ZONOS3_REF_WAV", "path to the reference speaker WAV");

    let t0 = Instant::now();
    let mut engine = zonos3::Engine::load(&zonos3::EngineConfig {
        backbone: models.join("backbone-ptq.gguf"),
        zac: models.join("zac-keep2.gguf"),
        spk_encoder: Some(models.join("spk-encoder.gguf")),
        laci_heads: vec![("ru".into(), PathBuf::from(laci_ru))],
        ..Default::default()
    })
    .expect("engine load");
    eprintln!("engine loaded in {:.1?}", t0.elapsed());

    engine.set_speaker_wav(&ref_wav).expect("speaker");

    let request = zonos3::SynthRequest::new(&text).seed(42).temperature(0.65);
    let t0 = Instant::now();
    let pcm = engine.synthesize(&request).expect("synthesize");
    let wall = t0.elapsed();
    pcm.save_wav(&out).expect("save wav");
    eprintln!(
        "{}: {:.2}s pcm in {:.1?} (rtf {:.3})",
        out,
        pcm.duration_secs(),
        wall,
        wall.as_secs_f64() / pcm.duration_secs()
    );
    if let Some(record) = &pcm.laci_record {
        eprintln!("laci: {record}");
    }
}
