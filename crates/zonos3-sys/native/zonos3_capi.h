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

#ifdef __cplusplus
} // extern "C"
#endif
