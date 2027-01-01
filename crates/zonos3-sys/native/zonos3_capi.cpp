// zonos3_capi.cpp — C ABI over the ZONOS3-Mini ggml server pipeline (no HTTP).
//
// The engine mirrors the startup of zonos3-server (server/main.cpp) minus the
// HTTP listener, the Python workers and the studio: backbone -> frame budget
// -> LACI heads -> decoder -> speaker encoder -> scheduler. A synthesis builds
// the same JSON body POST /v2/generate accepts and runs it through
// plan_generate -> make_job -> submit_job, waiting on the job channel like the
// non-streaming HTTP handler does.
//
// Steering (experimental): zonos3_engine_load_steer adds the optional
// steer.gguf (the server's --steer) and zonos3_synthesize_steer carries a
// request's controls / control_spans / control_span_follow into the same JSON
// body, so the core validates and applies them exactly like the server. The
// ABI v1 entry points share this code with a NULL steer argument.
//
// Exception discipline of every exported entry point: nothing that can throw
// (std::string ops, make_unique, vector growth, json, lock_guard, thread
// creation, model loaders) runs outside an outer try/catch that returns a
// zonos3_status, so no exception ever crosses the C boundary. Diagnostics go
// to the engine's last_error first; if storing a diagnostic itself throws
// (bad_alloc inside std::string), a fixed non-allocating fallback buffer
// inside the engine (or the thread-local static buffer for engine-less
// calls) carries a truncated copy, and the ABI still returns a status code.
#define _CRT_SECURE_NO_WARNINGS
#include "zonos3_capi.h"

#include "server/generate.h"
#include "server/http.h"
#include "server/projects.h"
#include "server/scheduler.h"
#include "server/state.h"

#include "ggml-cpu.h"
#include "json.hpp"
#include "spk-encoder.h"
#include "zonos3-generation.h"
#include "zonos3-laci.h"
#include "zonos3-steer.h"

#include <algorithm>
#include <atomic>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <memory>
#include <mutex>
#include <new>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

namespace {

// thread_local, non-allocating last-error for calls that have no engine to
// store it in (argument validation and load failures before *out_engine is
// set). Valid until the next error store on the same thread.
thread_local char g_static_error_buf[512] = {};

// Fixed-capacity non-allocating message builder for paths where even building
// a std::string may fail. Always null-terminates; truncates instead of throwing.
struct NoAllocMsg {
    char buf[512];
    size_t len = 0;

    NoAllocMsg() { buf[0] = '\0'; }

    void append(const char * s) noexcept {
        if (!s) return;
        const size_t n = std::strlen(s);
        const size_t take = std::min(n, sizeof(buf) - 1 - len);   // keep room for '\0'
        std::memcpy(buf + len, s, take);
        len += take;
        buf[len] = '\0';
    }

    void append_num(unsigned long long v) noexcept {
        char tmp[24];
        size_t n = 0;
        if (v == 0) tmp[n++] = '0';
        while (v > 0 && n < sizeof(tmp)) { tmp[n++] = (char) ('0' + (v % 10)); v /= 10; }
        char rev[24];
        for (size_t i = 0; i < n; ++i) rev[i] = tmp[n - 1 - i];
        rev[n] = '\0';
        append(rev);
    }

    const char * c_str() const noexcept { return buf; }
};

void set_static_error_raw(const char * msg) noexcept {
    if (!msg) msg = "";
    const size_t n = std::min(std::strlen(msg), sizeof(g_static_error_buf) - 1);
    std::memcpy(g_static_error_buf, msg, n);
    g_static_error_buf[n] = '\0';
}

struct Engine {
    zs::ServerState state;
    mutable std::mutex mtx;               // serializes every entry point
    mutable std::string last_error;       // primary diagnostic; borrowed by zonos3_last_error
    // Non-allocating fallback for the rare case where assigning last_error
    // itself throws (bad_alloc inside std::string). Guarded by mtx like
    // everything else; while it is live, last_error may still hold the
    // previous message and readers must take the fallback instead.
    mutable char last_error_fallback[512] = {};
    mutable std::atomic<bool> last_error_fallback_live{false};
    std::vector<float> speaker;           // [speaker_dim], valid when has_speaker
    bool has_speaker = false;
    bool spk_loaded = false;
    std::atomic<bool> scheduler_started{false};
};

// Store a diagnostic. Never throws: falls back to the engine's fixed buffer
// (or the thread-local static buffer) if the last_error assignment fails.
void store_error(const Engine * e, const char * msg) noexcept {
    if (!msg) msg = "";
    if (e) {
        e->last_error_fallback_live.store(false);
        try {
            e->last_error.assign(msg);
            return;
        } catch (...) {
        }
        const size_t n = std::min(std::strlen(msg), sizeof(e->last_error_fallback) - 1);
        std::memcpy(e->last_error_fallback, msg, n);
        e->last_error_fallback[n] = '\0';
        e->last_error_fallback_live.store(true);
    } else {
        set_static_error_raw(msg);
    }
}

// Copy the engine's current diagnostic into the thread-local static buffer
// (used when a load fails: the caller has no engine handle to query).
// Honors the fallback buffer: while it is live, last_error holds a stale
// message.
void set_static_error_from_engine(const Engine * e) noexcept {
    if (!e) return;
    set_static_error_raw(e->last_error_fallback_live.load() ? e->last_error_fallback
                                                            : e->last_error.c_str());
}

// Usual diagnostic path: the message is already built (its allocations
// happened in the caller's try block). Never throws: storing falls back to
// the fixed buffers if the assignment itself fails.
zonos3_status set_err(const Engine * e, zonos3_status code, const std::string & msg) noexcept {
    store_error(e, msg.c_str());
    return code;
}

// Non-allocating diagnostic path for exception handlers: the message comes
// from a literal or an exception's what() (byte copy only, truncating).
zonos3_status set_err_raw(const Engine * e, zonos3_status code, const char * msg) noexcept {
    store_error(e, msg);
    return code;
}

std::string lower_language(std::string s) {
    for (char & c : s) {
        c = (char) std::tolower((unsigned char) c);
        if (c == '-') c = '_';
    }
    // strip like lower_ascii(strip(...)) on both ends
    size_t a = 0, b = s.size();
    while (a < b && std::isspace((unsigned char) s[a])) ++a;
    while (b > a && std::isspace((unsigned char) s[b - 1])) --b;
    return s.substr(a, b - a);
}

// ---- speaker_embedding_base64: a .npy v1.0 float32 [D] payload, base64 ----

std::vector<uint8_t> npy_f32(const float * data, size_t n) {
    const std::string shp = std::to_string(n) + ",";
    std::string dict = "{'descr': '<f4', 'fortran_order': False, 'shape': (" + shp + "), }";
    const size_t base = 10 + dict.size() + 1; // magic(6)+ver(2)+hlen(2) + '\n'
    dict.append((64 - (base % 64)) % 64, ' ');
    dict.push_back('\n');
    const uint16_t hlen = (uint16_t) dict.size();
    std::vector<uint8_t> out;
    const unsigned char magic[8] = {0x93, 'N', 'U', 'M', 'P', 'Y', 1, 0};
    out.insert(out.end(), magic, magic + 8);
    out.push_back((uint8_t) (hlen & 0xFF));
    out.push_back((uint8_t) (hlen >> 8));
    out.insert(out.end(), dict.begin(), dict.end());
    const uint8_t * bytes = reinterpret_cast<const uint8_t *>(data);
    out.insert(out.end(), bytes, bytes + n * sizeof(float));
    return out;
}

std::string base64_encode(const uint8_t * data, size_t n) {
    static const char tab[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    std::string out;
    out.reserve((n + 2) / 3 * 4);
    for (size_t i = 0; i < n; i += 3) {
        const uint32_t b0 = data[i];
        const uint32_t b1 = i + 1 < n ? data[i + 1] : 0;
        const uint32_t b2 = i + 2 < n ? data[i + 2] : 0;
        out += tab[(b0 >> 2) & 63];
        out += tab[((b0 << 4) | (b1 >> 4)) & 63];
        out += i + 1 < n ? tab[((b1 << 2) | (b2 >> 6)) & 63] : '=';
        out += i + 2 < n ? tab[b2 & 63] : '=';
    }
    return out;
}

bool all_finite(const float * p, size_t n) {
    for (size_t i = 0; i < n; ++i)
        if (!std::isfinite(p[i])) return false;
    return true;
}

// The generation request failed validation / the scheduler reported failure.
// The reporting side is non-allocating: the diagnostic is assembled into a
// fixed buffer (truncated, never throwing). Extracting the request's own
// "detail" stays on std::string; if that throws, the generic wording remains.
zonos3_status map_request_error(const Engine * e, const zs::HttpError & he) {
    std::string detail;
    try {
        if (he.body.is_object() && he.body.contains("detail")) {
            if (he.body["detail"].is_string()) detail = he.body["detail"].get<std::string>();
            else detail = he.body["detail"].dump();
        }
    } catch (...) {
        detail.clear();   // clear is noexcept; the generic wording stays
    }
    NoAllocMsg msg;
    msg.append("HTTP ");
    msg.append_num((unsigned long long) he.status);
    msg.append(": ");
    msg.append(detail.empty() ? "request rejected" : detail.c_str());
    const zonos3_status code = he.status >= 500 ? ZONOS3_ERR_GENERATION : ZONOS3_ERR_REQUEST;
    store_error(e, msg.c_str());
    return code;
}

// Domain-exception -> status mapping of the guarded region. The handlers
// never throw: diagnostics go through the non-allocating store paths, so an
// error raised while reporting an error cannot escape to the outer net.
template <typename F>
zonos3_status guard(const Engine * e, zonos3_status code, F && f) {
    try {
        return f();
    } catch (const zs::HttpError & he) {
        return map_request_error(e, he);
    } catch (const std::invalid_argument & ia) {
        return set_err_raw(e, ZONOS3_ERR_REQUEST, ia.what());
    } catch (const std::bad_alloc &) {
        return set_err_raw(e, ZONOS3_ERR_INTERNAL, "out of memory");
    } catch (const std::exception & ex) {
        return set_err_raw(e, code, ex.what());
    } catch (...) {
        return set_err_raw(e, ZONOS3_ERR_INTERNAL, "unknown native failure");
    }
}

// Join the scheduler threads of an engine whose load failed after the start
// was armed (start_scheduler threw mid-way). Safe when nothing is running:
// stop_scheduler checks joinable() on the worker and every lane. Never throws
// past this point, so ~ServerState can never run on a joinable thread.
void stop_started_scheduler(Engine * e) noexcept {
    if (!e || !e->scheduler_started.exchange(false)) return;
    try {
        zs::stop_scheduler(e->state);
    } catch (...) {
        // Partial stop: retry once. Idempotent: the stop flag is already set
        // and joined threads are no longer joinable, so at worst the lanes
        // not yet reached are joined now.
        try {
            zs::stop_scheduler(e->state);
        } catch (...) {
        }
    }
}

// ---- steering (experimental) ----

// Structural check of the steering arrays of a zonos3_steer_request: a
// non-zero reserved byte, a count without its array or a NULL id, with the
// reason in `why`. What the controls mean is the core's to reject.
bool steer_arrays_ok(const zonos3_steer_request * steer, std::string & why) {
    auto controls_ok = [&](const zonos3_steer_control * controls, size_t n, const char * what) {
        if (n && !controls) {
            why = std::string(what) + " count without its array";
            return false;
        }
        for (size_t i = 0; i < n; i++)
            if (!controls[i].id) {
                why = std::string(what) + " [" + std::to_string(i) + "]: null id";
                return false;
            }
        return true;
    };
    for (uint8_t r : steer->reserved)
        if (r) {
            why = "steer: reserved bytes must be 0";
            return false;
        }
    // 0 is the documented "core default"; anything else must be a real rate (NaN would
    // otherwise slip past the > 0 test below and silently mean the default).
    if (!std::isfinite(steer->span_rate) || steer->span_rate < 0.0) {
        why = "steer: span_rate must be finite and >= 0 (0 = the core's default), got ";
        why += std::isfinite(steer->span_rate) ? nlohmann::json(steer->span_rate).dump() : "a non-finite value";
        return false;
    }
    if (!controls_ok(steer->controls, steer->controls_count, "steer: controls")) return false;
    if (steer->spans_count && !steer->spans) {
        why = "steer: spans count without its array";
        return false;
    }
    for (size_t i = 0; i < steer->spans_count; i++)
        if (!controls_ok(steer->spans[i].controls, steer->spans[i].controls_count, "steer: control span controls"))
            return false;
    return true;
}

// The body POST /v2/generate accepts, from the v1 request fields.
nlohmann::json request_body(const Engine * e, const zonos3_synth_request * request) {
    nlohmann::json body;
    body["text"] = request->text;
    body["language"] = request->language ? request->language : "en_us";
    body["speaker_mode"] = "embedding";
    const std::vector<uint8_t> npy = npy_f32(e->speaker.data(), e->speaker.size());
    body["speaker_embedding_base64"] = base64_encode(npy.data(), npy.size());
    body["stream"] = false;
    body["format"] = "pcm";
    body["laci"] = request->laci != 0;
    body["text_normalization"] = request->text_normalization != 0;
    if (request->has_seed) body["seed"] = request->seed;
    if (request->temperature >= 0.0f) body["temperature"] = (double) request->temperature;
    if (request->max_frames > 0) body["max_tokens"] = request->max_frames;
    return body;
}

// The steering fields of the body: the server's `controls`, `control_spans`
// and `control_span_follow`. A NULL request adds nothing, so the body is the
// one zonos3_synthesize builds. The arrays are read here and here only.
void add_steer_body(nlohmann::json & body, const zonos3_steer_request * steer) {
    if (!steer) return;
    if (steer->controls_count) {
        nlohmann::json controls = nlohmann::json::object();
        for (size_t i = 0; i < steer->controls_count; i++) controls[steer->controls[i].id] = steer->controls[i].dose;
        body["controls"] = std::move(controls);
    }
    if (steer->spans_count) {
        nlohmann::json spans = nlohmann::json::array();
        for (size_t i = 0; i < steer->spans_count; i++) {
            const zonos3_steer_span & sp = steer->spans[i];
            nlohmann::json controls = nlohmann::json::object();
            for (size_t j = 0; j < sp.controls_count; j++) controls[sp.controls[j].id] = sp.controls[j].dose;
            spans.push_back(nlohmann::json{{"start", sp.start}, {"end", sp.end}, {"controls", std::move(controls)}});
        }
        body["control_spans"] = std::move(spans);
        if (steer->span_rate > 0.0) body["control_span_rate"] = steer->span_rate;
        // Without spans the core ignores the follow mode; it falls back to the
        // character-rate schedule when the language has no alignment heads.
        if (steer->follow_reading) body["control_span_follow"] = "reading";
    }
}

// plan_generate -> make_job -> submit_job, waiting on the job channel like the
// non-streaming HTTP handler does; the final PCM lands in out_pcm. Runs inside
// the caller's guard: plan_generate throws HttpError (400) for a rejected
// request, which the guard maps to ZONOS3_ERR_REQUEST.
zonos3_status run_synthesis(Engine * e, nlohmann::json body, zonos3_pcm * out_pcm) {
    zs::ServerState & s = e->state;
    zs::GeneratePlan plan = zs::plan_generate(s, body, std::nullopt);
    std::shared_ptr<zs::ReqJob> job = zs::make_job(s, std::move(plan));
    const uint32_t sample_rate = (uint32_t) job->gr.decoder->zac.sample_rate;
    zs::submit_job(s, job);

    std::vector<float> pcm;
    {
        std::unique_lock<std::mutex> lk(job->m);
        job->cv.wait(lk, [&] { return job->finished; });
        for (auto & b : job->pcm) pcm.insert(pcm.end(), b.begin(), b.end());
    }
    if (job->failed) return set_err(e, ZONOS3_ERR_GENERATION, "the generation failed");
    if (pcm.empty()) return set_err(e, ZONOS3_ERR_GENERATION, "the generation produced no audio");

    // malloc/memcpy from here on: no throwing op between the allocations and
    // the out_pcm stores, so a failure can never leak a half-filled pcm
    // (out_pcm stays zeroed on every error path).
    float * samples = static_cast<float *>(std::malloc(pcm.size() * sizeof(float)));
    if (!samples) return set_err(e, ZONOS3_ERR_INTERNAL, "out of memory");
    std::memcpy(samples, pcm.data(), pcm.size() * sizeof(float));
    out_pcm->samples = samples;
    out_pcm->len = pcm.size();
    out_pcm->sample_rate = sample_rate;
    out_pcm->eos_frame = job->eos_frame;
    out_pcm->read_frame = job->read_frame;
    if (!job->laci_record.empty()) {
        char * rec = static_cast<char *>(std::malloc(job->laci_record.size() + 1));
        if (rec) {
            std::memcpy(rec, job->laci_record.c_str(), job->laci_record.size() + 1);
            out_pcm->laci_record = rec;
        }
    }
    return ZONOS3_OK;
}

} // namespace

// The handle type needs the complete Engine; the two entry-point bodies below
// need the complete handle (make_unique), so they sit outside the namespace
// with internal linkage.
struct zonos3_engine : Engine {};

// zonos3_synthesize and zonos3_synthesize_steer: the same request, the latter
// with the steering arrays (NULL: the v1 body unchanged). `caller` names the
// entry point in the diagnostics.
static zonos3_status synthesize_impl(zonos3_engine * engine, const zonos3_synth_request * request,
                                     const zonos3_steer_request * steer, zonos3_pcm * out_pcm, const char * caller) {
    if (out_pcm) *out_pcm = zonos3_pcm{};
    // Non-allocating diagnostic "<caller>: <what>"; with no engine it goes to
    // the thread-local static buffer (set_err_raw stores there for a NULL engine).
    const auto raw = [&](zonos3_status code, const char * what) noexcept {
        NoAllocMsg msg;
        msg.append(caller);
        msg.append(": ");
        msg.append(what);
        return set_err_raw(engine, code, msg.c_str());
    };
    if (!engine) return raw(ZONOS3_ERR_ARG, "null engine");
    try {
        std::lock_guard<std::mutex> lock(engine->mtx);
        if (!request || !out_pcm) return set_err(engine, ZONOS3_ERR_ARG, "synthesize: null argument");
        if (!request->text || !*request->text) return set_err(engine, ZONOS3_ERR_ARG, "synthesize: empty text");
        if (!engine->has_speaker) return set_err(engine, ZONOS3_ERR_STATE, "synthesize: no speaker set");
        if (steer) {
            std::string why;
            if (!steer_arrays_ok(steer, why)) return set_err(engine, ZONOS3_ERR_ARG, why);
        }
        return guard(engine, ZONOS3_ERR_GENERATION, [&]() -> zonos3_status {
            nlohmann::json body = request_body(engine, request);
            add_steer_body(body, steer);
            return run_synthesis(engine, std::move(body), out_pcm);
        });
    } catch (const std::bad_alloc &) {
        return raw(ZONOS3_ERR_INTERNAL, "out of memory");
    } catch (const std::exception & ex) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, ex.what());   // the v1 wording: the bare what()
    } catch (...) {
        return raw(ZONOS3_ERR_INTERNAL, "unknown native failure");
    }
}

// zonos3_engine_load and zonos3_engine_load_steer; `steer_path` is the
// latter's bundle (NULL: no steering).
static zonos3_status load_engine(const zonos3_config * config, const char * steer_path, zonos3_engine ** out_engine) {
    if (out_engine) *out_engine = nullptr;
    if (!config || !out_engine) return set_static_error_raw("zonos3_engine_load: null argument"), ZONOS3_ERR_ARG;
    if (!config->backbone_path || !config->zac_path)
        return set_static_error_raw("zonos3_engine_load: backbone_path and zac_path are required"), ZONOS3_ERR_ARG;

    // Out of the try: it must outlive the catch handlers: they stop the
    // threads of a half-started engine through get() before this destructor
    // frees the engine when the function returns. Declaring it inside made
    // the handlers run on an already destructed unique_ptr (use-after-free).
    std::unique_ptr<zonos3_engine> engine_unique;
    try {
        // make_unique can throw (bad_alloc); caught below, *out_engine stays null.
        engine_unique = std::make_unique<zonos3_engine>();
        Engine * e = engine_unique.get();
        const std::string backbone = config->backbone_path;

        const zonos3_status rc = guard(e, ZONOS3_ERR_MODEL, [&]() -> zonos3_status {
            zs::ServerState & s = e->state;
            s.use_gpu = false; // stage 1: Windows x64 CPU only
            s.default_voice_dir.clear();
            s.batch_slots = config->batch_slots > 0 ? config->batch_slots : 1;
            s.zac_threads = config->zac_threads > 0 ? config->zac_threads : 1;
            if (config->max_frames > 0) s.max_frames = config->max_frames;

            std::string err;
            if (!zs::configure_silence_prefill(s, err)) return set_err(e, ZONOS3_ERR_MODEL, err);

            // LACI heads paths (language folded like the server's --laci-heads).
            for (size_t i = 0; i < config->laci_heads_count; ++i) {
                const auto & entry = config->laci_heads[i];
                if (!entry.language || !entry.path) return set_err(e, ZONOS3_ERR_ARG, "laci_heads entry: null field");
                s.laci_heads[lower_language(entry.language)] = entry.path;
            }

            if (!zonos3_model_load(s.model, backbone.c_str(), false))
                return set_err(e, ZONOS3_ERR_MODEL, "failed to load model " + backbone);
            if (!zs::configure_frame_budget(s, err)) return set_err(e, ZONOS3_ERR_MODEL, err);

            // Steering bundle (zonos3_engine_load_steer): like the server's --steer, loaded after the backbone, which
            // checks its hidden size / speaker dim / bank sources, and before start_scheduler, whose batch init takes
            // the bundle's hidden bank sources. Without a path steering stays off: the neutral pipeline as before.
            if (steer_path) {
                if (!zonos3_steer_load(s.steer, steer_path, s.model, err))
                    return set_err(e, ZONOS3_ERR_MODEL,
                                   std::string("failed to load steering bundle ") + steer_path + ": " + err);
                s.steer_path = steer_path;
                s.steer_loaded = true;
            }

            for (const auto & [lang, path] : s.laci_heads) {
                zonos3_laci::LaciHeads heads = zonos3_laci::LaciHeads::load(path);
                for (const auto & h : heads.heads)
                    if (h.layer < 0 || h.layer >= (int) s.model.layers.size() || s.model.layers[h.layer].is_gdn ||
                        h.head < 0 || h.head >= (int) s.model.hp.n_head)
                        return set_err(e, ZONOS3_ERR_MODEL, "laci_heads " + lang + "=" + path + ": head (" +
                                                                std::to_string(h.layer) + ", " + std::to_string(h.head) +
                                                                ") is not an attention head of this model");
                s.laci[lang] = std::move(heads);
            }
            if (!s.laci.empty()) s.probe_max_text = std::min(2048, s.context_capacity);

            if (!zs::load_decoder(s, config->zac_path, false, err)) return set_err(e, ZONOS3_ERR_MODEL, err);

            if (config->spk_encoder_path) {
                if (!spk_load(s.spk, config->spk_encoder_path, false))
                    return set_err(e, ZONOS3_ERR_MODEL,
                                   std::string("failed to load spk-encoder ") + config->spk_encoder_path);
                e->spk_loaded = true;
                // spk_load's no-env default clamps to min(hw_threads, 64), which for these
                // small encoder ops is oversubscription: the smoke embed ran 83s at the
                // 16-thread default of a 5700X and 4s with SPK_THREADS=4. Retune to the
                // sweet spot after load; setdefault semantics: an env set before load
                // still wins (same rule as ZONOS3_LACI_UNREAD_TOKENS below). CPU-only
                // stage: backend_cpu is the backend embed actually runs on.
                if (std::getenv("SPK_THREADS") == nullptr && s.spk.backend_cpu)
                    ggml_backend_cpu_set_n_threads(s.spk.backend_cpu,
                                                   (int) std::clamp(std::thread::hardware_concurrency(), 1u, 4u));
            }

            // Per-engine options (the Lab's patch 0004): the old code pushed
            // both settings through _putenv, which leaked process-wide into
            // sibling engines and the CLI. config->warmup now drives both
            // warmups (backbone graphs and ZAC lanes) via ServerState.
            s.warmup = config->warmup != 0;
            // Patch 0002 parity: a take that ends before the last text token
            // was read is retaken (threshold 0). setdefault semantics: an env
            // set before load still wins.
            if (const char * unread = std::getenv("ZONOS3_LACI_UNREAD_TOKENS"); unread && *unread)
                s.laci_unread_tokens = std::atoi(unread);
            else
                s.laci_unread_tokens = 0;

            // Armed before the first thread starts: any failure from here on
            // (start_scheduler throwing after some threads began, worker
            // startup failing) goes through the rc != OK path below, which
            // joins the threads before ~ServerState frees the lanes.
            e->scheduler_started.store(true);
            zs::start_scheduler(s);   // may throw (std::thread resource errors) mid-way

            // start_scheduler waits for worker_ready. The worker sets
            // worker_failed when batch init or backbone warmup failed (the
            // precise reason is on its stderr); a failed worker never enters
            // its loop and stays joinable, so stop_scheduler must join the
            // worker and the lanes before the failure is reported.
            if (s.worker_failed) {
                zs::stop_scheduler(s);
                e->scheduler_started.store(false);
                return set_err(e, ZONOS3_ERR_MODEL,
                               "scheduler worker failed to start (batch init or backbone warmup failed; see stderr)");
            }
            return ZONOS3_OK;
        });
        if (rc != ZONOS3_OK) {
            // A failure with the flag still armed (start_scheduler threw
            // mid-way) leaves joinable threads: join worker + lanes before
            // ~ServerState (which frees the lanes but never joins).
            stop_started_scheduler(e);
            set_static_error_from_engine(e);   // thread-local copy: the caller has no engine handle
            return rc;                          // engine_unique frees the engine here
        }
        *out_engine = engine_unique.release();
        return ZONOS3_OK;
    } catch (const std::bad_alloc &) {
        stop_started_scheduler(engine_unique.get());   // null when make_unique itself threw
        set_static_error_raw("zonos3_engine_load: out of memory");
        return ZONOS3_ERR_INTERNAL;
    } catch (const std::exception & ex) {
        stop_started_scheduler(engine_unique.get());
        set_static_error_raw(ex.what());   // non-allocating byte copy of the usual diagnostic
        return ZONOS3_ERR_MODEL;
    } catch (...) {
        stop_started_scheduler(engine_unique.get());
        set_static_error_raw("zonos3_engine_load: unknown native failure");
        return ZONOS3_ERR_MODEL;
    }
}

extern "C" {

ZONOS3_CAPI uint32_t zonos3_abi_version(void) { return 1; }

ZONOS3_CAPI uint32_t zonos3_steer_abi_version(void) { return 1; }

ZONOS3_CAPI const char * zonos3_static_error(void) { return g_static_error_buf; }

ZONOS3_CAPI const char * zonos3_last_error(const zonos3_engine * engine) {
    if (!engine) return "";
    // When a diagnostic could not be moved into last_error (bad_alloc at the
    // assignment), the fixed fallback carries it and last_error may still
    // hold the previous message.
    if (engine->last_error_fallback_live.load())
        return engine->last_error_fallback;
    return engine->last_error.c_str();
}

ZONOS3_CAPI zonos3_status zonos3_engine_load(const zonos3_config * config, zonos3_engine ** out_engine) {
    return load_engine(config, nullptr, out_engine);
}

ZONOS3_CAPI zonos3_status zonos3_engine_load_steer(const zonos3_config * config, const char * steer_path,
                                                   zonos3_engine ** out_engine) {
    return load_engine(config, steer_path, out_engine);
}

ZONOS3_CAPI zonos3_status zonos3_steer_count(const zonos3_engine * engine, size_t * out_count) {
    if (!engine || !out_count) return set_static_error_raw("zonos3_steer_count: null argument"), ZONOS3_ERR_ARG;
    try {
        std::lock_guard<std::mutex> lock(engine->mtx);
        const zs::ServerState & s = engine->state;
        *out_count = s.steer_loaded ? s.steer.dirs.size() : 0;
        return ZONOS3_OK;
    } catch (const std::exception & ex) {
        NoAllocMsg msg;
        msg.append("zonos3_steer_count: ");
        msg.append(ex.what());
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, msg.c_str());
    } catch (...) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_steer_count: unknown native failure");
    }
}

ZONOS3_CAPI zonos3_status zonos3_steer_directions(const zonos3_engine * engine, zonos3_steer_direction_info * out,
                                                  size_t * len_io) {
    if (!engine || !len_io) return set_static_error_raw("zonos3_steer_directions: null argument"), ZONOS3_ERR_ARG;
    try {
        std::lock_guard<std::mutex> lock(engine->mtx);
        const zs::ServerState & s = engine->state;
        const size_t n = s.steer_loaded ? s.steer.dirs.size() : 0;
        if (out && *len_io >= n) {
            for (size_t i = 0; i < n; i++) {
                const zonos3_steer_direction & d = s.steer.dirs[i];   // the core's bundle entry
                double norm2 = 0;
                for (float v : d.vec) norm2 += (double) v * (double) v;
                out[i] = zonos3_steer_direction_info{d.id.c_str(), d.set.c_str(), d.name.c_str(), std::sqrt(norm2),
                                                    d.source, (uint8_t) d.hidden, (uint8_t) d.axis, {0, 0}};
            }
        }
        *len_io = n;
        return ZONOS3_OK;
    } catch (const std::exception & ex) {
        NoAllocMsg msg;
        msg.append("zonos3_steer_directions: ");
        msg.append(ex.what());
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, msg.c_str());
    } catch (...) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_steer_directions: unknown native failure");
    }
}

ZONOS3_CAPI void zonos3_engine_free(zonos3_engine * engine) {
    if (!engine) return;
    // Exclusive ownership ends here: join the scheduler threads first
    // (stop_scheduler checks joinable(), so a partially started or already
    // stopped scheduler is safe), then free. ~ServerState frees decoders,
    // encoders and the backbone but never joins threads.
    if (engine->scheduler_started.exchange(false)) {
        try {
            zs::stop_scheduler(engine->state);
        } catch (...) {
            // Retry once so delete can never run on a joinable thread; a
            // partial stop only left the lanes not yet joined joinable.
            try {
                zs::stop_scheduler(engine->state);
            } catch (...) {
            }
        }
    }
    delete engine;
}

ZONOS3_CAPI zonos3_status zonos3_speaker_set_pcm(zonos3_engine * engine, const float * samples, size_t len,
                                                 uint32_t sample_rate) {
    if (!engine) return set_static_error_raw("zonos3_speaker_set_pcm: null engine"), ZONOS3_ERR_ARG;
    try {
        std::lock_guard<std::mutex> lock(engine->mtx);   // lock() can throw; see the outer net
        if (!samples || len == 0) return set_err(engine, ZONOS3_ERR_ARG, "speaker pcm: empty buffer");
        if (sample_rate != 44100 && sample_rate != 16000)
            return set_err(engine, ZONOS3_ERR_AUDIO,
                           "speaker pcm: sample rate must be 44100 or 16000, got " + std::to_string(sample_rate));
        if (!engine->spk_loaded)
            return set_err(engine, ZONOS3_ERR_STATE, "speaker encoder not loaded (spk_encoder_path missing at load)");
        return guard(engine, ZONOS3_ERR_AUDIO, [&]() -> zonos3_status {
            if (!all_finite(samples, len)) return set_err(engine, ZONOS3_ERR_AUDIO, "speaker pcm: non-finite sample");
            std::vector<float> emb;
            if (!spk_embed(engine->state.spk, samples, (int64_t) len, (int) sample_rate, emb) || emb.empty())
                return set_err(engine, ZONOS3_ERR_AUDIO, "spk_embed failed");
            if (emb.size() != engine->state.model.hp.speaker_dim)
                return set_err(engine, ZONOS3_ERR_MODEL, "speaker embedding dim " + std::to_string(emb.size()) +
                                                             " != checkpoint speaker_dim " +
                                                             std::to_string(engine->state.model.hp.speaker_dim));
            if (!all_finite(emb.data(), emb.size()))
                return set_err(engine, ZONOS3_ERR_AUDIO, "speaker embedding has non-finite values");
            engine->speaker = std::move(emb);
            engine->has_speaker = true;
            return ZONOS3_OK;
        });
    } catch (const std::bad_alloc &) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_speaker_set_pcm: out of memory");
    } catch (const std::exception & ex) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, ex.what());
    } catch (...) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_speaker_set_pcm: unknown native failure");
    }
}

ZONOS3_CAPI zonos3_status zonos3_speaker_embedding(const zonos3_engine * engine, float * out, size_t * len_io) {
    if (!engine) return set_static_error_raw("zonos3_speaker_embedding: null engine"), ZONOS3_ERR_ARG;
    try {
        std::lock_guard<std::mutex> lock(engine->mtx);
        if (!len_io) return set_err(engine, ZONOS3_ERR_ARG, "speaker_embedding: null len_io");
        if (!engine->has_speaker) {
            *len_io = 0;
            return set_err(engine, ZONOS3_ERR_STATE, "no speaker set");
        }
        const size_t dim = engine->speaker.size();
        if (out && *len_io >= dim) std::memcpy(out, engine->speaker.data(), dim * sizeof(float));
        *len_io = dim;
        return ZONOS3_OK;
    } catch (const std::bad_alloc &) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_speaker_embedding: out of memory");
    } catch (const std::exception & ex) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, ex.what());
    } catch (...) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_speaker_embedding: unknown native failure");
    }
}

ZONOS3_CAPI zonos3_status zonos3_speaker_set_embedding(zonos3_engine * engine, const float * embedding, size_t len) {
    if (!engine) return set_static_error_raw("zonos3_speaker_set_embedding: null engine"), ZONOS3_ERR_ARG;
    try {
        std::lock_guard<std::mutex> lock(engine->mtx);
        if (!embedding || len == 0) return set_err(engine, ZONOS3_ERR_ARG, "set_embedding: empty buffer");
        return guard(engine, ZONOS3_ERR_AUDIO, [&]() -> zonos3_status {
            const uint32_t dim = engine->state.model.hp.speaker_dim;
            if (dim == 0 || len != dim)
                return set_err(engine, ZONOS3_ERR_MODEL, "set_embedding: expected " + std::to_string(dim) +
                                                             " values, got " + std::to_string(len));
            if (!all_finite(embedding, len))
                return set_err(engine, ZONOS3_ERR_AUDIO, "set_embedding: non-finite value");
            engine->speaker.assign(embedding, embedding + len);
            engine->has_speaker = true;
            return ZONOS3_OK;
        });
    } catch (const std::bad_alloc &) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_speaker_set_embedding: out of memory");
    } catch (const std::exception & ex) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, ex.what());
    } catch (...) {
        return set_err_raw(engine, ZONOS3_ERR_INTERNAL, "zonos3_speaker_set_embedding: unknown native failure");
    }
}

ZONOS3_CAPI zonos3_status zonos3_synthesize(zonos3_engine * engine, const zonos3_synth_request * request,
                                            zonos3_pcm * out_pcm) {
    return synthesize_impl(engine, request, nullptr, out_pcm, "zonos3_synthesize");
}

ZONOS3_CAPI zonos3_status zonos3_synthesize_steer(zonos3_engine * engine, const zonos3_synth_request * request,
                                                  const zonos3_steer_request * steer, zonos3_pcm * out_pcm) {
    return synthesize_impl(engine, request, steer, out_pcm, "zonos3_synthesize_steer");
}

ZONOS3_CAPI void zonos3_pcm_free(zonos3_pcm * pcm) {
    if (!pcm) return;
    std::free(pcm->samples);
    std::free(pcm->laci_record);
    *pcm = zonos3_pcm{};
}

} // extern "C"
