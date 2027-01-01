// zonos3_capi.h — narrow C ABI over the ZONOS3-Mini ggml server pipeline.
//
// Ownership and threading:
//  - zonos3_engine_load yields an exclusively owned handle: the caller owns
//    exactly one engine per successful load and must release it with exactly
//    one zonos3_engine_free. Ownership never transfers implicitly — no other
//    function frees or re-parents the engine, and copies of the pointer are
//    not owners. zonos3_engine_free joins the scheduler's threads; after it
//    returns the pointer is invalid, including for zonos3_last_error.
//  - One zonos3_engine owns one ServerState (backbone, ZAC decoder, speaker
//    encoder, text normalizer, scheduler with its worker thread and ZAC lanes).
//  - Every function takes the engine's internal mutex: calls are serialized,
//    one synthesis at a time per engine. Functions are safe to call from any
//    thread, but never concurrently on the same engine.
//  - Strings returned by zonos3_last_error are borrowed from the engine:
//    valid until the NEXT call on the same engine (any entry point may
//    overwrite the message). zonos3_static_error is thread-local: valid
//    until the next error store on the calling thread. Neither must be
//    freed.
//  - zonos3_pcm owns its `samples` and `laci_record`; release them ONLY with
//    zonos3_pcm_free. The engine never keeps pointers into it.
//  - Steering (experimental): a zonos3_steer_request and its arrays are read
//    during the call only (copied into the generation request; no pointer into
//    them is kept). The strings of a zonos3_steer_direction_info are borrowed from
//    the engine's loaded bundle, which never changes after load: valid until
//    zonos3_engine_free. Must not be freed.
//  - No C++ exception and no Rust panic crosses this boundary: every function
//    catches everything and reports through the return code + last-error; if
//    a diagnostic itself cannot be built or stored (out of memory), a fixed
//    non-allocating fallback buffer carries a truncated copy.
#pragma once

#include <stddef.h>
#include <stdint.h>

#if defined(_WIN32) && defined(ZONOS3_CAPI_BUILD_DLL)
#define ZONOS3_CAPI __declspec(dllexport)
#else
#define ZONOS3_CAPI
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef struct zonos3_engine zonos3_engine;

typedef enum zonos3_status {
    ZONOS3_OK = 0,
    ZONOS3_ERR_ARG = 1,       // null/invalid argument at the ABI itself
    ZONOS3_ERR_STATE = 2,     // wrong call order (e.g. synthesize without speaker)
    ZONOS3_ERR_MODEL = 3,     // backbone/decoder/encoder failed to load or is incompatible
    ZONOS3_ERR_AUDIO = 4,     // bad speaker PCM (NaN, wrong rate, empty)
    ZONOS3_ERR_REQUEST = 5,   // the generation request was rejected (bad text, language, ...)
    ZONOS3_ERR_GENERATION = 6,// the scheduler reported a failed generation
    ZONOS3_ERR_INTERNAL = 7   // anything else (std::exception or unknown)
} zonos3_status;

typedef struct zonos3_laci_heads_entry {
    const char * language; // e.g. "ru" (lowercase; '-' is folded to '_')
    const char * path;     // LACI heads JSON for that language
} zonos3_laci_heads_entry;

typedef struct zonos3_config {
    const char * backbone_path;     // required: backbone-ptq.gguf
    const char * zac_path;          // required: zac-keep2.gguf decoder
    const char * spk_encoder_path;  // optional: enables zonos3_speaker_set_pcm
    const zonos3_laci_heads_entry * laci_heads; // optional
    size_t laci_heads_count;
    int32_t batch_slots;   // <= 0 -> 1
    int32_t max_frames;    // <= 0 -> the checkpoint registry default (2000)
    int32_t zac_threads;   // <= 0 -> 1 decoder lane
    int32_t warmup;        // != 0 -> warm backbone graphs and ZAC lanes at load
} zonos3_config;

typedef struct zonos3_synth_request {
    const char * text;      // required, UTF-8
    const char * language;  // NULL -> "en_us"; e.g. "ru"
    uint32_t seed;          // used only when has_seed != 0
    float temperature;      // < 0 -> registry default; 0 -> greedy
    int32_t max_frames;     // <= 0 -> engine default
    uint8_t has_seed;
    uint8_t laci;               // != 0 -> LACI on (needs heads for the language)
    uint8_t text_normalization; // 0 -> off; anything else on
    uint8_t reserved;           // must be 0
} zonos3_synth_request;

typedef struct zonos3_pcm {
    float * samples;        // mono, owned; free with zonos3_pcm_free
    size_t len;
    uint32_t sample_rate;
    int32_t eos_frame;      // stream frame of the end-of-audio, -1 when unknown
    int32_t read_frame;     // frame at which the text counted as read, -1 when unknown
    char * laci_record;     // LACI session record JSON (owned) or NULL
} zonos3_pcm;

// ABI version of this header; bump on any layout change.
ZONOS3_CAPI uint32_t zonos3_abi_version(void);

// Load the model kit and start the scheduler. On failure returns != ZONOS3_OK
// and *out_engine stays NULL: any scheduler threads a partial start (or a
// failed scheduler worker) left behind are joined before returning, and the
// reason is available as zonos3_static_error() (thread-local copy, valid
// until the next failing call) — there is no engine handle to query.
ZONOS3_CAPI zonos3_status zonos3_engine_load(const zonos3_config * config, zonos3_engine ** out_engine);
ZONOS3_CAPI void zonos3_engine_free(zonos3_engine * engine);
ZONOS3_CAPI const char * zonos3_static_error(void);
ZONOS3_CAPI const char * zonos3_last_error(const zonos3_engine * engine);

// Set the current speaker from mono float32 PCM (44100 or 16000 Hz). The
// embedding is computed eagerly and kept inside the engine.
ZONOS3_CAPI zonos3_status zonos3_speaker_set_pcm(zonos3_engine * engine, const float * samples,
                                                 size_t len, uint32_t sample_rate);
// Export the current speaker embedding (writes exactly `len` floats, at most
// *len_io; on return *len_io is the embedding dimension). NULL engine->ERR_ARG.
ZONOS3_CAPI zonos3_status zonos3_speaker_embedding(const zonos3_engine * engine, float * out,
                                                   size_t * len_io);
// Set the current speaker from a raw embedding (must match the checkpoint's
// speaker_dim). Values must be finite.
ZONOS3_CAPI zonos3_status zonos3_speaker_set_embedding(zonos3_engine * engine, const float * embedding,
                                                       size_t len);

ZONOS3_CAPI zonos3_status zonos3_synthesize(zonos3_engine * engine, const zonos3_synth_request * request,
                                            zonos3_pcm * out_pcm);
ZONOS3_CAPI void zonos3_pcm_free(zonos3_pcm * pcm);

// ---- Steering (experimental; versioned apart from ABI v1) ----
//
// The ABI v1 surface above is not extended: its structs keep their layout and
// zonos3_abi_version stays 1. Steering (the optional steer.gguf direction
// bundle of the upstream core) has its own entry points and structs, versioned
// by zonos3_steer_abi_version. Names and shapes may still change.

typedef struct zonos3_steer_control {
    const char * id; // "<set>.<name>", UTF-8, NUL-terminated
    double dose;     // finite; 0 = the direction is not applied
} zonos3_steer_control;

typedef struct zonos3_steer_span {
    int32_t start; // first code point (Unicode scalar value) of the span in the request text, 0-based
    int32_t end;   // one past the last code point: 0 <= start < end <= text code points
    const zonos3_steer_control * controls; // hidden-space directions only (raw ones move the speaker embedding)
    size_t controls_count;
} zonos3_steer_span;

typedef struct zonos3_steer_request {
    const zonos3_steer_control * controls; // whole-phrase controls (raw and hidden)
    size_t controls_count;
    const zonos3_steer_span * spans; // hidden-space controls over text ranges; spans may not overlap
    size_t spans_count;
    // Frames per text code point of the rate schedule; 0 -> the core's default, 1.0 (a
    // rough estimate: a rate measured on an earlier take of the same text, audio frames /
    // code points, places the spans where the words are spoken). Negative or non-finite
    // is ZONOS3_ERR_ARG.
    double span_rate;
    uint8_t follow_reading; // != 0 -> spans follow the reading position when the language has alignment heads
    uint8_t reserved[7];    // must be 0
} zonos3_steer_request;

typedef struct zonos3_steer_direction_info {
    const char * id;   // "<set>.<name>"
    const char * set;
    const char * name;
    double norm;       // L2 norm of the direction vector
    int32_t source;    // hidden: Full AttnRes bank source; raw: -1
    uint8_t hidden;    // 1 = hidden space (takes spans); 0 = raw (moves the speaker embedding)
    uint8_t axis;      // 1 = axis direction; 0 = named
    uint8_t reserved[2];
} zonos3_steer_direction_info;

// Version of the steering surface above; bump on any layout change of it.
ZONOS3_CAPI uint32_t zonos3_steer_abi_version(void);

// zonos3_engine_load with a steering bundle: `steer_path` (steer.gguf) is
// loaded after the backbone, with its compatibility checks, and before the
// scheduler starts. A NULL path loads exactly like zonos3_engine_load. A
// missing or incompatible file fails the load with ZONOS3_ERR_MODEL and the
// reason in zonos3_static_error (no half-started engine is left behind).
ZONOS3_CAPI zonos3_status zonos3_engine_load_steer(const zonos3_config * config, const char * steer_path,
                                                   zonos3_engine ** out_engine);

// Number of directions of the loaded bundle (0 without one) in *out_count.
ZONOS3_CAPI zonos3_status zonos3_steer_count(const zonos3_engine * engine, size_t * out_count);

// Export the direction list in bundle order (writes the `count` entries into
// `out` when it is not NULL and *len_io >= count; on return *len_io is the
// count, so a NULL `out` queries it). Without a bundle the count is 0.
ZONOS3_CAPI zonos3_status zonos3_steer_directions(const zonos3_engine * engine, zonos3_steer_direction_info * out,
                                                  size_t * len_io);

// zonos3_synthesize with steering. `steer` NULL, or with no controls and no
// spans, renders exactly like zonos3_synthesize (the neutral path). Controls
// or spans without a loaded bundle, an unknown id, a raw control on a span,
// overlapping spans or a span outside the text are rejected before any
// generation with ZONOS3_ERR_REQUEST and the reason in zonos3_last_error.
ZONOS3_CAPI zonos3_status zonos3_synthesize_steer(zonos3_engine * engine, const zonos3_synth_request * request,
                                                  const zonos3_steer_request * steer, zonos3_pcm * out_pcm);

#ifdef __cplusplus
} // extern "C"
#endif
