# Steering: research and prototype plan

[На русском](../ru/steering.md) · [ROADMAP](../../ROADMAP.md) · [Guide](guide.md)

*Question: can one generation, with the same voice, change the delivery of the whole phrase
and its parts without degrading the neutral mode? Below: facts, hypotheses, prototype, stages.*

## Base and status

Research on zonos3-rs `c9ab765`; the prototype was built on branch `research/steering` and
fast-forwarded into `main` (`ca67a29`…`a907aac`); upstream `9d9dfaae33f8b8303f22966e7b047fb976f261b2`:
[zonos3-steer.cpp](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/servers/ggml/src/zonos3-steer.cpp),
[generate.cpp](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/servers/ggml/src/server/generate.cpp),
[scheduler.cpp](https://github.com/Zyphra/ZONOS3-Mini/blob/9d9dfaae33f8b8303f22966e7b047fb976f261b2/servers/ggml/src/server/scheduler.cpp).

- `steer.gguf` (`studio_mect60k_x10`, 204 960 bytes, SHA256
  `6e8e3f86e89a09801ce083b9286f43263ec696acfaff72e25aca537aa9efa90c`) is verified as a file and
  by native load: 65 directions — 39 hidden and 26 raw; hidden_size 1024, every hidden set on
  source 19 but `mandarin_hidden` (15).
- **The prototype through the Rust API has run on Russian** (voice
  `ZONOS3_REF_WAV`, seed 42, temperature 0.65, LACI): neutral without the
  file and with it is bit-identical, so is dose 0; no delivery carries between calls; all four
  controls change the audio; the error matrix is refused before generating. Report with the
  measurements: [experiments/steering/README.md](../../experiments/steering/README.md).
- **Not verified by ear.** The trial dose 0.5 of all four controls stays within the
  seed-to-seed spread of neutral; the bundle suggests testing
  whisper ×2, loud ×2, happy ×4. Blind pairs are rendered; a listener is needed.
- API and ABI are not approved; no dates and no release promises.

## Facts (from the pinned core's code)

- Directions have ids of the form `<set>.<name>` in two spaces. **raw**: a `speaker_dim`
  vector that shifts the speaker embedding before generation; **hidden**: a `hidden_size`
  vector added to the Full AttnRes bank sources of frames, must match the backbone `n_embd`.
- Whole-phrase `controls` — a constant hidden delta and/or an embedding shift.
- `control_spans` — hidden-only: non-overlapping and inside the text; arbitrary order is
  fine — the core sorts (stable_sort), overlap is rejected; indices are code point positions
  of the **source** text `[start, end)`; `control_span_rate` — frames per character; a
  3-frame ramp (~0.2 s) softens span edges.
- The default `control_span_rate` of 1.0 is a rough estimate ("15 characters per second");
  the reference expects the client's measurement from an earlier take. For the reference voice
  1.58 frames per code point were measured on a conversational line and 2.74 on a line with a
  number and an emoji: at the default, spans land clearly before their words. Around numbers
  the schedule is off even with a measured rate — positions count the source text while the
  normalized one is read ("12:30" → "двенадцать тридцать").
- `control_span_follow: "reading"` places spans by the reading position (alignment probe, the
  same heads as LACI): «секрет» in the line with a number and an emoji starts where the word
  is actually read (frame 58 of 85). The `rate` fallback without heads applies only with
  laci=false; a separately requested laci=true without heads is rejected.
- **The sheared codebook stream.** At step `s` the model emits codebooks 0…9 belonging to
  frames `s…s−9` (`zonos3_slot_sample`), so a span's delta reaches up to 9 frames (0.6 s) of
  audio before the span's first frame through the residual codebooks; the semantic codebook
  (0) is scoped by the ramp exactly. A span at dose 0 renders bit-identical to neutral — the
  span path itself perturbs nothing, and the decoder is causal.
- The scheduler places the delta on every frame: the speaker-CFG twin shares it with the
  main pass, the controls twin runs unsteered, the LACI rollback sees the same weights. The
  bundle must load before `start_scheduler`: `zonos3_batch_init` takes the bundle's hidden
  sources.
- The bundle's calibration (`zonos3_steer.ui` in the file): projection — whisper ×2 "halves
  voicing", loud ×2 +7 dB, ×4 +16 dB, safe up to ×2; pace — +2 gives ×0.63 duration, "fast is
  also louder and higher", safe ±2; happy — ×4 is heard as happy on 62/58 % of renders
  (neutral 21/15 %), safe up to ×4. Identity drops with the dose (loud: 0.946 → 0.67 at ×4).
- The neutral spread across seeds (same line, same voice, 6 seeds): duration 2.67–3.33 s,
  RMS −32.7…−23.6 dBFS, voiced 0.82–0.89. Seed 42 is the quietest of the six. One take proves
  no effect: ≥3 seeds per dose, or listening.
- The `steer.gguf` path: not set — steering off, neutral as before; set but the file is
  missing or incompatible — load fails before `start_scheduler`; the core rejects a
  request with `controls` when no bundle is loaded.

## Hypotheses and results

- **H1. The neutral mode does not degrade — confirmed bit-exact.** Without controls, with a
  zero dose (4 controls × 0.0), with and without the file, on a repeat — one hash
  (`ca6860dd4d04d006`, 132 300 samples). Two v0.1.0 WAVs (the main repository's smoke test)
  came out byte-identical on the new build.
- **H2. The signal changes. Audibility is unverified.** Any dose
  changes the audio (different hashes, the delta from frame 0); the PCM is finite and
  unclipped. But at 0.5 all four proxies (RMS, duration, voicing, HF) stay inside the neutral
  seed spread. Ladders along the bundle's calibration × 3 seeds are in the report; the
  verdict belongs to listening.
- **H3. A span changes its part — confirmed with two caveats.** The first difference from
  neutral moves with the span's position and never precedes the ramp by more than 9 frames
  (residual codebooks); the delta reaches full strength from the span's frame. The `rate`
  schedule at the default places the span before the word — a measured `span_rate` or
  `reading` is needed; `reading` is the better one around numbers.
- **H4. No carry-over — confirmed.** After steered calls, after rejected requests and after
  the ladders, neutral with the same seed equals the baseline bit-exact.

## Prototype (implemented, on `main` since `a907aac`; not frozen)

- C++ (`zonos3_capi.{h,cpp}`): the ABI v1 surface is untouched — `zonos3_abi_version` stays 1
  and the v1 structs keep their layout. Steering is separate functions with their own
  `zonos3_steer_abi_version()` = 1: `zonos3_engine_load_steer(config, steer_path, out)` (the
  bundle loads after the backbone and before `start_scheduler`), `zonos3_steer_count`,
  `zonos3_steer_directions` (id, set, name, norm, source, hidden, axis; strings borrowed from
  the engine until `zonos3_engine_free`), `zonos3_synthesize_steer(request, steer)` with
  `zonos3_steer_request { controls[], spans[], span_rate, follow_reading }`. A validation
  rejection is `ZONOS3_ERR_REQUEST` before generation, through the same `plan_generate` the
  server uses.
- A deviation from the plan: not a `steer_path` field in `zonos3_config` but a separate load
  function, so v1 stays byte-for-byte as it was for existing consumers. Lesson: the first
  drafts named the ABI structs `zonos3_control_span` and `zonos3_steer_direction` — the core's
  own type names (`zonos3-steer.h`); MSVC refused the redefinition. They are now
  `zonos3_steer_span` and `zonos3_steer_direction_info`.
- `zonos3-sys`: declarations and layout tests only (16 / 24 / 48 / 40 bytes).
- Rust (`crates/zonos3`): `EngineConfig.steer: Option<PathBuf>`; `Control`, `ControlSpan`,
  `SpanFollow` (`Rate` | `Reading`), `SteerDirection`; `Engine::steer_directions()`; on
  `SynthRequest` — `control(id, dose)`, `span(start, end, controls)`, `span_follow()`,
  `span_rate()`. A request without steering goes through the v1 entry point unchanged;
  indices are in `char` (Unicode scalar values), the semantics (unknown id, raw on a span,
  overlaps, bounds) are the core's to check, Rust returns `Arg` only for structural errors
  (a NUL in an id, an i32 overflow).
- Harness: `.\scripts\cargo.ps1 run -p zonos3 --release --example steer` — the `cases.json` fixtures, spans,
  the error matrix, the noise band, ladders, blind pairs (`out/listening/`, the key apart),
  `report.json`; test: `.\scripts\cargo.ps1 test -p zonos3 --release --test steering -- --ignored --nocapture`.
  In the main repository the build uses its own `vendor/`; `ZONOS3_UPSTREAM` was only needed
  in the research worktree, which had no `vendor/` of its own.

## Request illustration (prototype, trial doses)

```json
{
  "text": "Тише. А теперь скажи это громко и радостно.", "language": "ru",
  "controls": { "delivery.tempo": -2.0 }, "control_span_follow": "reading",
  "control_spans": [
    { "start": 25, "end": 31, "controls": { "delivery.loud": 2.0 } },
    { "start": 34, "end": 42, "controls": { "emotions.happy": 1.5 } } ] }
```

Indices are Unicode code point positions of the source text `[start, end)`, not bytes
and not UTF-16: `громко` — `[25, 31)`, `радостно` — `[34, 42)`, the line is 43 code
points. The spans come in reverse order — the core sorts them. That request (the spans
without the whole-phrase `tempo`) ran as `span-docs-reading`: accepted, it differs from
neutral from 1.37 s — at «громко».

## Stages (small verifiable tasks)

- **S1. Load and inventory.** The list of 65 directions — done (`Engine::steer_directions`).
- **S2. Neutral A/B and whole phrase.** Done: neutral intact bit-exact; the controls change
  the audio; dose 0.5 is within the noise — the doses were raised to the bundle's calibration.
- **S3. Spans.** Done: one span, two spans out of order, the error matrix; the span lands in
  place, the rest stays neutral up to the residual codebooks (9 frames). The stop condition
  "delivery leaks past the ramp" did not trigger: what looks like a leak is the codec's
  property, not the delta's.
- **S4. `reading` with heads and number normalization.** The `ru` heads work: `reading`
  follows the actual reading, «секрет» is in place. With numbers normalized the `rate`
  schedule is off — use `reading`, or spans over the normalized text (not implemented).
- **S5. No style transfer.** Done: after a steered call, rejected requests and the ladders,
  neutral equals the baseline.

## Error matrix (measured)

| Case | Behavior |
| --- | --- |
| Unknown direction id | `Request`: `Unknown control 'delivery.nosuch'; see /v2/controls.` |
| raw inside a span (`identity.gender`) | `Request`: `... moves the speaker embedding and cannot vary inside a request; only hidden-space controls take spans.` |
| Overlapping spans `[9,15)` and `[6,10)` | `Request`: `control spans [6, 10) and [9, ...) overlap.` |
| Arbitrary order of non-overlapping spans | accepted, sorted (`span-two-rate`, `span-two-reading`) |
| Indices outside the text `[0,1000)` | `Request`: `control span [0, 1000) is outside the text (0..26).` |
| Empty span `[10,6)` | `Request`: `control span [10, 6) is outside the text (0..26).` |
| Non-finite dose (NaN) | `Request`: `Control 'delivery.loud' must be finite.` |
| NUL in an id | `Arg` (Rust): `control id contains a NUL byte` |
| Incompatible `steer.gguf` or file missing at the given path | engine load fails with the reason (`ZONOS3_ERR_MODEL`) |
| Path not set | engine without steering — neutral as before, `steer_directions()` empty |
| Request with `controls` and no loaded bundle | `Request`: `This server has no steering bundle (place steer.gguf next to the backbone or pass --steer); 'controls' are unavailable.` |

After every rejection, neutral with the same seed equals the baseline bit-exact.

## Blind listening and measurements

Neutral-vs-steered pairs on one voice and seed, order shuffled (27 pairs in
`.work/ai/steering/out/listening/`, the key in `key.json`): the listener marks where it is
louder / faster / a whisper / more cheerful; the criterion — recognized above chance while
intelligibility holds. Measurements of the final run (71 renderings, 58 checks, 0 failures):
RTF 0.43, neutral 0.47 against 0.43 steered (within the run-to-run spread), the bundle
+20 MiB of memory, engine load about 1 s with and without the file.

Local measurement report: [experiments/steering/README.md](../../experiments/steering/README.md).
Test-case plan: [cases.json](../../experiments/steering/cases.json) — a check plan; the harness
reads it as fixtures.

## Next

- Listen to the blind pairs; decide the ranges for Russian (starting points: whisper 2, loud 2,
  tempo ±1–2, happy 4).
- Spans: pass a measured `span_rate` or use `reading`; decide how TTSBard counts positions
  (source vs normalized text).
- Before a release: fold the ABI into one surface (or keep it apart), fix the names, update
  README/guide.

## Out of scope

Text tags and presets stay on the Bard side; `steer_hold`, the controls-CFG twin, tempo buckets, shouting excluded; nothing promised for a release.
