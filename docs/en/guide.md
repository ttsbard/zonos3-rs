# zonos3-rs guide

[Russian guide](../ru/guide.md) · [README](../../README.md)

## What it is

zonos3-rs is a native Rust library for
[ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini) (built through ggml) that
synthesizes speech in-process on a Windows x64 CPU — no server, network,
Python or FFmpeg at runtime. The synthesis is multilingual; the default
language in `SynthRequest::new` and the `speak` example is Russian (`ru`) —
see [Choosing a language](#choosing-a-language).

Architecture: a Cargo workspace with two crates — `zonos3-sys` (a narrow C ABI
over the server's C++ pipeline) and `zonos3` (the safe API, WAV I/O, tests and
the `speak` example).

**Status: prototype.** Whole-phrase synthesis works; streaming output,
cancellation and part of the model's feature set are not connected yet — see
[Limitations](#limitations).

## Requirements

- Windows x64;
- Rust (rustup toolchain `stable-x86_64-pc-windows-msvc`);
- PowerShell 7 (all commands below are PowerShell);
- CMake ≥ 3.24 and Visual Studio Build Tools with the VC++ toolset;
- git in PATH;
- a CPU with AVX2: on MSVC the ggml CPU core is built with `/arch:AVX2`.

The build is driven by cargo: the `zonos3-sys` build.rs invokes CMake, which
builds ggml/zonos3 and the Rust textnorm crate. The first build takes a while.
All commands below are run from the repository root.

## Models

Download three GGUF files from
[Zyphra/ZONOS3-Mini → gguf](https://huggingface.co/Zyphra/ZONOS3-Mini/tree/8843977b1f3340c2bd8d7082692809ad5189e33c/gguf)
and put them in one folder:

| File | Purpose |
| --- | --- |
| `backbone-ptq.gguf` | main synthesis model |
| `zac-keep2.gguf` | ZAC audio decoder |
| `spk-encoder.gguf` | reference-voice encoder |

The folder path is set in `ZONOS3_MODELS_DIR` (see below).

## Vendor tree and patches

The build uses the pinned ZONOS3-Mini core in `vendor/ZONOS3-Mini` with patches
0002–0004 from `patches/`. Use `git fetch`, not `git clone --depth 1`: a shallow
clone downloads only the tip of the default branch, and checking out an older
SHA on it usually fails (`reference is not a tree`) — the object simply is not
in the shallow history. `fetch --depth 1 origin <SHA>` returns exactly the
needed commit (GitHub allows fetch by SHA).

From the repository root:

```powershell
git init vendor/ZONOS3-Mini
git -C vendor/ZONOS3-Mini remote add origin https://github.com/Zyphra/ZONOS3-Mini
git -C vendor/ZONOS3-Mini fetch --depth 1 origin 9d9dfaae33f8b8303f22966e7b047fb976f261b2
git -C vendor/ZONOS3-Mini checkout --detach FETCH_HEAD
git -C vendor/ZONOS3-Mini submodule update --init --depth 1 servers/ggml/ggml third_party/zyphra-textnorm
git -C vendor/ZONOS3-Mini apply ..\..\patches\0002-retake-an-ending-left-unread.patch
git -C vendor/ZONOS3-Mini apply ..\..\patches\0003-textnorm-staticlib-artifact-path.patch
git -C vendor/ZONOS3-Mini apply ..\..\patches\0004-engine-options.patch
```

Patch order matters: 0004 applies on top of context created by 0002.

Patch `0001-read-a-ready-wav-without-ffmpeg` is **not applied** on purpose: WAV
files are read by the Rust layer (`zonos3::read_wav`), so FFmpeg is not needed
at all.

What the patches do:

- `0002-retake-an-ending-left-unread`: LACI retakes the take if the read ends
  before the last text token; the retake threshold is read from
  `ZONOS3_LACI_UNREAD_TOKENS`. Adds `read_frame` to the LACI record — the moment
  the text was read to the end.
- `0003-textnorm-staticlib-artifact-path`: on MSVC no copy step is needed —
  cargo places the textnorm static artifact directly as
  `release/zyphra_textnorm.lib`, exactly where CMake expects it, and only that
  file is linked; the copy step remains only for non-MSVC, where old cargo
  leaves only a hash-named `release/deps/libzyphra_textnorm-<hash>.a`. The
  second half of the patch is `CARGO_PROFILE_RELEASE_LTO=off` instead of
  `RUSTFLAGS -C lto=no`: the profile's `lto=fat` together with the command-line
  flag leaves cargo-built dependencies as LLVM bitcode that MSVC link.exe
  cannot resolve (LNK2019); the profile variable disables LTO for the whole
  build, and every crate compiles to machine code.
- `0004-engine-options`: engine options become per-engine instead of
  process-wide variables: `warmup` (warms the backbone graph and the ZAC lanes;
  `ZONOS3_NO_WARMUP` in the environment disables it regardless of the option)
  and `laci_unread_tokens` (the 0002 retake threshold; a value < 0 means the
  environment rule applies). Sibling engines in one process no longer affect
  each other.

Verified configuration: ggml is static and built without OpenMP (the shim in
`crates/zonos3-sys/native/CMakeLists.txt` forces `BUILD_SHARED_LIBS=OFF`,
`GGML_BACKEND_DL=OFF`, `GGML_OPENMP=OFF`, so at runtime neither `ggml*.dll` nor
an OpenMP library is needed), the MSVC CPU core targets `/arch:AVX2`, and the
runtime is MSVC.

Then everything is built by cargo:

```powershell
.\scripts\cargo.ps1 build --workspace
.\scripts\cargo.ps1 test --workspace
```

`scripts/cargo.ps1` builds a sanitized environment: raw Windows environments can
carry case-duplicate variables (e.g. `HTTP_PROXY`/`http_proxy`) that crash
MSBuild with MSB6001, and truncated `GIT_CONFIG_*` overrides that break git. The
wrapper deduplicates the environment, imports the MSVC x64 toolset (VsDevCmd),
resolves the rustup stable `x86_64-pc-windows-msvc` toolchain and forwards all
arguments verbatim to cargo.

## Environment variables

The library only reads environment variables and never writes them. The three
required ones are set from the repository root in PowerShell:

```powershell
$env:ZONOS3_MODELS_DIR = 'C:\models\zonos3-mini'
$env:ZONOS3_LACI_RU    = (Resolve-Path 'vendor/ZONOS3-Mini/assets/laci_heads/zonos3_mini_heads_ru.json').Path
$env:ZONOS3_REF_WAV    = 'C:\audio\my-voice.wav'
```

- `ZONOS3_MODELS_DIR` — the folder with the three GGUF files
  (`backbone-ptq.gguf`, `zac-keep2.gguf`, `spk-encoder.gguf`), see
  [Models](#models).
- `ZONOS3_LACI_RU` — the Russian LACI heads. An absolute path is required;
  `Resolve-Path` expands the relative path of the file in the vendor tree into
  an absolute one.
- `ZONOS3_REF_WAV` — your voice reference (a recording you have the right to
  use; required for the `speak` example and the model tests): RIFF/WAVE, PCM16
  or float32, mono or stereo (downmixed to mono), 44100 or 16000 Hz, no
  resampling.

Optional:

- `ZONOS3_OUT_DIR` — where the tests write WAVs (default `target/smoke`).
- `SPK_THREADS` — speaker-encoder threads. By default the engine uses at most 4
  CPU threads for it; a value set before engine load overrides this.
- `ZAC_THREADS` — number of ZAC threads on the CPU (default: all hardware
  threads).
- `ZONOS3_NO_WARMUP` — disable graph warmup at load.
- `ZONOS3_LACI_UNREAD_TOKENS` — the LACI retake threshold (patch 0002; the capi
  reads the value once at engine load: a variable set before load wins,
  otherwise the threshold is 0).

Build environment (build.rs, usually not needed): `ZONOS3_UPSTREAM` — path to
`servers/ggml` (default `vendor/ZONOS3-Mini/servers/ggml`);
`ZONOS3_CMAKE_GENERATOR`, `ZONOS3_CMAKE_TOOLSET` — override generator/toolset
detection (default: the latest VS with a VC++ toolset, newest PlatformToolset).

## Quick check

```powershell
.\scripts\cargo.ps1 run -p zonos3 --release --example speak '--' 'На горе стоял старый замок.' out.wav
```

The `'--'` must be quoted: Windows PowerShell strips a bare `--` (it is treated
as an end-of-parameters marker) before the wrapper sees it, and the text would
then be parsed as cargo flags. The wrapper re-inserts a stripped separator
automatically for `cargo test` invocations, but not for `run`. The text is
quoted for the same reason — it contains spaces. The second argument (the WAV
path) is optional; without it the file is written as `speak.wav` in the current
folder. The example synthesizes with seed 42 and temperature 0.65 and the voice
from `ZONOS3_REF_WAV`; it reports an error on missing models, a missing voice or
a bad WAV.

## Choosing a language

The default language is Russian (`ru`) — in `SynthRequest::new` and in the
`speak` example. Any of the 44 codes in the pinned core's
[language registry](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/model/src/zonos3/registries/languages.json)
can be passed to `SynthRequest::language`; `en_us` and `en_gb` are two codes
of the same language (English). PCM generation is verified for ru and de with
LACI and for en_us without LACI; quality and the remaining languages are not
verified.

```rust
let request = zonos3::SynthRequest::new("Hello, world!").language("en_us").laci(false);
```

LACI is enabled by default and requires a matching (language, JSON) pair in
`EngineConfig.laci_heads`. `ZONOS3_LACI_RU` (see
[Environment variables](#environment-variables)) belongs to the Russian
`speak` example and the model tests. For a language without heads, turn LACI
off (`.laci(false)`).

## Tests

Unit tests, no model needed:

```powershell
.\scripts\cargo.ps1 test --workspace
```

Model tests use the same environment variables; result WAVs are written to
`ZONOS3_OUT_DIR` (default `target/smoke`). Run the targets one at a time, in
sequence; `negative` is single-threaded (`--test-threads=1`):

```powershell
.\scripts\cargo.ps1 test -p zonos3 --release --test smoke -- --ignored --nocapture
.\scripts\cargo.ps1 test -p zonos3 --release --test negative -- --ignored --nocapture --test-threads=1
.\scripts\cargo.ps1 test -p zonos3 --release --test lifecycle -- --ignored --nocapture
```

- `smoke`: the phrase «На горе стоял старый замок, а на двери висел замок.»,
  seed 42, temperature 0.65, LACI enabled; checks format, energy, NaN and the
  LACI record; saves a WAV.
- `negative`: a missing file, an incompatible model (ZAC as backbone and vice
  versa), a broken WAV, NaN/sample-rate PCM, synthesis without a voice, a bad
  language.
- `lifecycle`: two consecutive syntheses, shutdown and reload; measures load
  time, time to PCM, RTF, peak working set and private bytes.

## Repository layout

```
crates/zonos3-sys     build.rs + native/ (C ABI: zonos3_capi.{h,cpp})
crates/zonos3         safe API, WAV I/O, tests, the speak example
vendor/ZONOS3-Mini    pinned core 9d9dfaa + ggml, textnorm submodules
patches/              patches applied to vendor
scripts/              cargo.ps1 — cargo with a sanitized MSVC x64 environment
```

## API contract

For embedding into applications.

**Threads.** `zonos3::Engine` is `Send` but deliberately `!Sync`: all ABI calls
are serialized by the engine's internal mutex (one synthesis at a time), but the
safe layer reads `zonos3_last_error` after the native mutex is released, so two
threads sharing an `&Engine` could race on the last-error text. Keep an engine
on one thread at a time: move it by value or guard it with
`std::sync::Mutex<Engine>`. `Drop` from any thread is fine —
`zonos3_engine_free` first joins the scheduler and ZAC lane threads and only
then frees the models. Both properties are pinned by doc-tests (`assert_send`
and a `compile_fail` on `Sync`).

**Warmup.** `EngineConfig::default()` enables `warmup: true`: at load, the
backbone graph and the ZAC lanes are warmed up so the first request does not pay
JIT compilation. The option is per-engine; `ZONOS3_NO_WARMUP` in the environment
disables warmup regardless of it.

**PCM ownership.** On the ABI, `zonos3_pcm` owns `samples` and `laci_record`;
free it only via `zonos3_pcm_free`, and the engine keeps no pointers into it.
The safe layer copies the data into its own `Vec<f32>` / `Option<String>` and
calls `zonos3_pcm_free` immediately, so `zonos3::Pcm` is plain owning data with
no lifetimes.

**Cancellation.** There is none, on the ABI or in the safe API. `synthesize`
blocks the calling thread until the final audio; a running synthesis cannot be
interrupted from outside — you can only wait for it to end or kill the process.
Dropping the engine does not cancel a running synthesis: calls are serialized by
the mutex. At the C ABI, `zonos3_engine_free` does not lock the engine mutex.
Wait for every call to return before freeing the engine. Concurrent use and
free are forbidden.

**Error types.** `zonos3::Error` is an enum with `Display` and
`std::error::Error`; the text is the engine's last message:

- `Arg` — bad argument on the safe layer or the ABI itself;
- `State` — wrong call order (synthesis without a voice, etc.);
- `Model` — the model failed to load or is incompatible;
- `Audio` — bad speaker audio (empty, NaN, sample rate);
- `Request` — the request was rejected (text, language, markers);
- `Generation` — the scheduler reported a failure;
- `Internal` — a Rust panic or an unknown native failure at the boundary;
- `Io` — failed to read or write a file; `Wav` — wrong WAV format.

**Inputs.** Text is non-empty and free of NUL bytes (otherwise `Arg`); the
language is a tag like `"ru"` (default `"ru"`); optionally a seed (`None` —
random), temperature (`None` — engine default, `0.0` — greedy) and max_frames;
LACI is enabled by default (heads for the language are required), text
normalization too. Engine config: the backbone and zac paths are required
(empty ones are rejected with `Arg`), spk-encoder is optional (enables voice
from audio), laci_heads is a list of (language, JSON path) pairs;
`batch_slots`/`max_frames`/`zac_threads` ≤ 0 mean native defaults. Voice:
`set_speaker_pcm` — mono f32, 44100 or 16000 Hz, non-empty and finite (`Audio`
otherwise); `set_speaker_wav` — the same constraints as `ZONOS3_REF_WAV` above
(anything else — `Wav`). A voice must be set before the first synthesis,
otherwise `State`.

## Limitations

- Windows x64 CPU only (`use_gpu = false` is the default on Windows).
- Whole-phrase synthesis: streaming PCM, cancellation, stress tests and
  packaging are not done yet. One synthesis at a time per engine (internal
  mutex); use several engines for parallel requests.
- The reference encoder (reference codes via zac-encoder + ssl-teacher),
  the CFG twin, accents and speech editing are not connected. Steering (steer.gguf)
  is experimental in `v0.2.0` and not described here yet: [steering.md](steering.md).
- Boundary protection is not absolute: `guarded` in `zonos3` and the guard in
  `zonos3_capi.cpp` turn Rust panics and C++ exceptions into error codes /
  `Error::Internal`, but abort paths kill the whole process and cannot be
  caught: `GGML_ABORT` inside ggml (invariant violations), `std::terminate`
  (e.g. an exception in a pool-thread destructor). Surviving such failures
  requires a separate process per synthesis.

## See also

- [Russian guide](../ru/guide.md) · [README](../../README.md)
- [ZONOS3-Mini](https://github.com/Zyphra/ZONOS3-Mini) — the model;
  [GGUF files](https://huggingface.co/Zyphra/ZONOS3-Mini/tree/8843977b1f3340c2bd8d7082692809ad5189e33c/gguf)
- [TTSBard](https://github.com/ttsbard/TTSBard) — the application this library
  is built for.
