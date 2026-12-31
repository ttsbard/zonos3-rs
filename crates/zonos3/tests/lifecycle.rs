//! Lifecycle + measurements: two sequential syntheses, engine close and
//! reload, memory/timing counters. Run:
//!   .\scripts\cargo.ps1 test -p zonos3 --release --test lifecycle -- --ignored --nocapture
//!
//! Required env:
//!   ZONOS3_MODELS_DIR  model kit dir (backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf)
//!   ZONOS3_LACI_RU     Russian LACI heads JSON
//!   ZONOS3_REF_WAV     reference speaker WAV
//! Optional env:
//!   ZONOS3_OUT_DIR     output dir for the written WAVs (default: <workspace>/target/smoke)
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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
    fn GetProcessMemoryInfo(
        process: *mut core::ffi::c_void,
        counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
    fn GetCurrentProcess() -> *mut core::ffi::c_void;
}

#[derive(Default, Clone, Copy)]
struct MemSample {
    working_set: usize,
    private_bytes: usize,
}

fn mem_sample() -> MemSample {
    let mut counters = ProcessMemoryCounters::default();
    counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    assert!(ok != 0, "GetProcessMemoryInfo failed");
    MemSample {
        working_set: counters.working_set_size,
        private_bytes: counters.private_usage,
    }
}

struct Peak {
    stop: AtomicBool,
    max_ws: std::sync::Mutex<usize>,
    max_private: std::sync::Mutex<usize>,
}

fn fmt_gib(bytes: usize) -> f64 {
    bytes as f64 / 1024.0 / 1024.0 / 1024.0
}

fn env_required(name: &str, what: &str) -> String {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value,
        _ => panic!("env var {name} is not set (expected {what}); see the header of this file"),
    }
}

fn config() -> zonos3::EngineConfig {
    let models = PathBuf::from(env_required(
        "ZONOS3_MODELS_DIR",
        "dir with backbone-ptq.gguf, zac-keep2.gguf, spk-encoder.gguf",
    ));
    let laci_ru = env_required("ZONOS3_LACI_RU", "path to the Russian LACI heads JSON");
    zonos3::EngineConfig {
        backbone: models.join("backbone-ptq.gguf"),
        zac: models.join("zac-keep2.gguf"),
        spk_encoder: Some(models.join("spk-encoder.gguf")),
        laci_heads: vec![("ru".into(), PathBuf::from(laci_ru))],
        ..Default::default()
    }
}

fn check_pcm(pcm: &zonos3::Pcm, what: &str) {
    assert_eq!(pcm.sample_rate, 44100, "{what}: sample rate");
    assert!(!pcm.samples.is_empty(), "{what}: empty pcm");
    assert!(pcm.all_finite(), "{what}: non-finite samples");
    assert!(pcm.mean_abs() > 1e-5, "{what}: silent output");
}

#[test]
#[ignore = "needs the real model kit"]
fn sequential_reload_and_metrics() {
    let out_dir = match std::env::var("ZONOS3_OUT_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/smoke"),
    };
    std::fs::create_dir_all(&out_dir).unwrap();
    let ref_wav = env_required("ZONOS3_REF_WAV", "path to the reference speaker WAV");

    let peak = std::sync::Arc::new(Peak {
        stop: AtomicBool::new(false),
        max_ws: std::sync::Mutex::new(0),
        max_private: std::sync::Mutex::new(0),
    });
    let poller = {
        let peak = peak.clone();
        std::thread::spawn(move || {
            while !peak.stop.load(Ordering::Relaxed) {
                let s = mem_sample();
                {
                    let mut max = peak.max_ws.lock().unwrap();
                    *max = (*max).max(s.working_set);
                }
                {
                    let mut max = peak.max_private.lock().unwrap();
                    *max = (*max).max(s.private_bytes);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        })
    };

    let base = mem_sample();
    eprintln!("[life] start: ws {:.2} GiB, private {:.2} GiB", fmt_gib(base.working_set), fmt_gib(base.private_bytes));

    // ---- first engine: two sequential syntheses
    let t0 = Instant::now();
    let mut engine = zonos3::Engine::load(&config()).expect("engine load");
    let load1 = t0.elapsed();
    let after_load = mem_sample();
    eprintln!(
        "[life] load #1: {:.1?} (ws {:.2} GiB, private {:.2} GiB)",
        load1,
        fmt_gib(after_load.working_set),
        fmt_gib(after_load.private_bytes)
    );

    let t0 = Instant::now();
    engine.set_speaker_wav(&ref_wav).expect("speaker");
    let embed_t = t0.elapsed();

    let castle = zonos3::SynthRequest::new("На горе стоял старый замок, а на двери висел замок.")
        .seed(42)
        .temperature(0.65);
    let t0 = Instant::now();
    let pcm1 = engine.synthesize(&castle).expect("synth 1");
    let synth1 = t0.elapsed();
    check_pcm(&pcm1, "castle");
    let after1 = mem_sample();
    eprintln!(
        "[life] after synth #1: ws {:.2} GiB, private {:.2} GiB",
        fmt_gib(after1.working_set),
        fmt_gib(after1.private_bytes)
    );
    eprintln!(
        "[life] synth #1 castle: {:.1?} -> {:.2}s pcm (rtf {:.3})",
        synth1,
        pcm1.duration_secs(),
        synth1.as_secs_f64() / pcm1.duration_secs()
    );
    pcm1.save_wav(out_dir.join("life-castle-1.wav")).unwrap();

    let t0 = Instant::now();
    let pcm2 = engine
        .synthesize(
            &zonos3::SynthRequest::new("Она звонит по средам и всегда приносит свежие торты.")
                .seed(42)
                .temperature(0.65),
        )
        .expect("synth 2");
    let synth2 = t0.elapsed();
    check_pcm(&pcm2, "cakes");
    eprintln!(
        "[life] synth #2 cakes: {:.1?} -> {:.2}s pcm (rtf {:.3})",
        synth2,
        pcm2.duration_secs(),
        synth2.as_secs_f64() / pcm2.duration_secs()
    );
    pcm2.save_wav(out_dir.join("life-cakes-2.wav")).unwrap();

    drop(engine);
    let after_drop = mem_sample();
    eprintln!(
        "[life] dropped: ws {:.2} GiB, private {:.2} GiB",
        fmt_gib(after_drop.working_set),
        fmt_gib(after_drop.private_bytes)
    );

    // ---- reload and run once more
    let t0 = Instant::now();
    let mut engine = zonos3::Engine::load(&config()).expect("engine reload");
    let load2 = t0.elapsed();
    eprintln!("[life] load #2 (reload): {:.1?}", load2);
    engine.set_speaker_wav(&ref_wav).expect("speaker");
    let pcm3 = engine.synthesize(&castle).expect("synth 3");
    check_pcm(&pcm3, "castle after reload");
    eprintln!("[life] synth #3 after reload: {:.2}s pcm", pcm3.duration_secs());
    drop(engine);

    peak.stop.store(true, Ordering::Relaxed);
    poller.join().unwrap();
    let max_ws = *peak.max_ws.lock().unwrap();
    let max_private = *peak.max_private.lock().unwrap();
    eprintln!("==== metrics ====");
    eprintln!("load #1: {:.1?}; reload: {:.1?}; speaker embed: {:.1?}", load1, load2, embed_t);
    eprintln!(
        "synth #1: {:.1?} (rtf {:.3}); synth #2: {:.1?} (rtf {:.3})",
        synth1,
        synth1.as_secs_f64() / pcm1.duration_secs(),
        synth2,
        synth2.as_secs_f64() / pcm2.duration_secs()
    );
    eprintln!("peak working set: {:.2} GiB; peak private bytes: {:.2} GiB", fmt_gib(max_ws), fmt_gib(max_private));
}
