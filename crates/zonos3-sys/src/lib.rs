//! Raw FFI declarations for the ZONOS3-Mini C ABI (native/zonos3_capi.h).
//!
//! Everything here is `unsafe` to call; use the `zonos3` crate for the safe
//! API. The layout of the structs matches native/zonos3_capi.h exactly and is
//! checked by static assertions in tests.
#![allow(non_camel_case_types)]
#![allow(clippy::missing_safety_doc)]

use core::ffi::{c_char, c_float, c_int, c_uint};

#[repr(C)]
pub struct zonos3_laci_heads_entry {
    pub language: *const c_char,
    pub path: *const c_char,
}

#[repr(C)]
pub struct zonos3_config {
    pub backbone_path: *const c_char,
    pub zac_path: *const c_char,
    pub spk_encoder_path: *const c_char,
    pub laci_heads: *const zonos3_laci_heads_entry,
    pub laci_heads_count: usize,
    pub batch_slots: c_int,
    pub max_frames: c_int,
    pub zac_threads: c_int,
    pub warmup: c_int,
}

#[repr(C)]
pub struct zonos3_synth_request {
    pub text: *const c_char,
    pub language: *const c_char,
    pub seed: u32,
    pub temperature: c_float,
    pub max_frames: c_int,
    pub has_seed: u8,
    pub laci: u8,
    pub text_normalization: u8,
    pub reserved: u8,
}

#[repr(C)]
pub struct zonos3_pcm {
    pub samples: *mut c_float,
    pub len: usize,
    pub sample_rate: u32,
    pub eos_frame: c_int,
    pub read_frame: c_int,
    pub laci_record: *mut c_char,
}

#[repr(C)]
pub struct zonos3_engine {
    _private: [u8; 0],
}

// Steering surface (experimental), versioned apart from ABI v1 by
// zonos3_steer_abi_version; the v1 structs above keep their layout.
#[repr(C)]
pub struct zonos3_steer_control {
    pub id: *const c_char,
    pub dose: f64,
}

#[repr(C)]
pub struct zonos3_steer_span {
    pub start: i32,
    pub end: i32,
    pub controls: *const zonos3_steer_control,
    pub controls_count: usize,
}

#[repr(C)]
pub struct zonos3_steer_request {
    pub controls: *const zonos3_steer_control,
    pub controls_count: usize,
    pub spans: *const zonos3_steer_span,
    pub spans_count: usize,
    pub span_rate: f64,
    pub follow_reading: u8,
    pub reserved: [u8; 7],
}

#[repr(C)]
pub struct zonos3_steer_direction_info {
    pub id: *const c_char,
    pub set: *const c_char,
    pub name: *const c_char,
    pub norm: f64,
    pub source: i32,
    pub hidden: u8,
    pub axis: u8,
    pub reserved: [u8; 2],
}

pub const ZONOS3_OK: c_int = 0;
pub const ZONOS3_ERR_ARG: c_int = 1;
pub const ZONOS3_ERR_STATE: c_int = 2;
pub const ZONOS3_ERR_MODEL: c_int = 3;
pub const ZONOS3_ERR_AUDIO: c_int = 4;
pub const ZONOS3_ERR_REQUEST: c_int = 5;
pub const ZONOS3_ERR_GENERATION: c_int = 6;
pub const ZONOS3_ERR_INTERNAL: c_int = 7;

extern "C" {
    pub fn zonos3_abi_version() -> u32;
    pub fn zonos3_engine_load(config: *const zonos3_config, out_engine: *mut *mut zonos3_engine) -> c_int;
    pub fn zonos3_engine_free(engine: *mut zonos3_engine);
    pub fn zonos3_static_error() -> *const c_char;
    pub fn zonos3_last_error(engine: *const zonos3_engine) -> *const c_char;
    pub fn zonos3_speaker_set_pcm(
        engine: *mut zonos3_engine,
        samples: *const c_float,
        len: usize,
        sample_rate: c_uint,
    ) -> c_int;
    pub fn zonos3_speaker_embedding(
        engine: *const zonos3_engine,
        out: *mut c_float,
        len_io: *mut usize,
    ) -> c_int;
    pub fn zonos3_speaker_set_embedding(
        engine: *mut zonos3_engine,
        embedding: *const c_float,
        len: usize,
    ) -> c_int;
    pub fn zonos3_synthesize(
        engine: *mut zonos3_engine,
        request: *const zonos3_synth_request,
        out_pcm: *mut zonos3_pcm,
    ) -> c_int;
    pub fn zonos3_pcm_free(pcm: *mut zonos3_pcm);
    pub fn zonos3_steer_abi_version() -> u32;
    pub fn zonos3_engine_load_steer(
        config: *const zonos3_config,
        steer_path: *const c_char,
        out_engine: *mut *mut zonos3_engine,
    ) -> c_int;
    pub fn zonos3_steer_count(engine: *const zonos3_engine, out_count: *mut usize) -> c_int;
    pub fn zonos3_steer_directions(
        engine: *const zonos3_engine,
        out: *mut zonos3_steer_direction_info,
        len_io: *mut usize,
    ) -> c_int;
    pub fn zonos3_synthesize_steer(
        engine: *mut zonos3_engine,
        request: *const zonos3_synth_request,
        steer: *const zonos3_steer_request,
        out_pcm: *mut zonos3_pcm,
    ) -> c_int;
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn pcm_layout() {
        // zonos3_pcm { float*; size_t; u32; i32; i32; char* }
        assert_eq!(offset_of!(zonos3_pcm, samples), 0);
        assert_eq!(offset_of!(zonos3_pcm, len), 8);
        assert_eq!(offset_of!(zonos3_pcm, sample_rate), 16);
        assert_eq!(offset_of!(zonos3_pcm, eos_frame), 20);
        assert_eq!(offset_of!(zonos3_pcm, read_frame), 24);
        assert_eq!(offset_of!(zonos3_pcm, laci_record), 32);
        assert_eq!(size_of::<zonos3_pcm>(), 40);
    }

    #[test]
    fn request_layout() {
        assert_eq!(offset_of!(zonos3_synth_request, text), 0);
        assert_eq!(offset_of!(zonos3_synth_request, language), 8);
        assert_eq!(offset_of!(zonos3_synth_request, seed), 16);
        assert_eq!(offset_of!(zonos3_synth_request, temperature), 20);
        assert_eq!(offset_of!(zonos3_synth_request, max_frames), 24);
        assert_eq!(offset_of!(zonos3_synth_request, has_seed), 28);
        assert_eq!(size_of::<zonos3_synth_request>(), 32);
    }

    #[test]
    fn abi_version_is_one() {
        assert_eq!(unsafe { zonos3_abi_version() }, 1);
    }

    #[test]
    fn steer_layouts() {
        // zonos3_steer_control { const char*; double }
        assert_eq!(offset_of!(zonos3_steer_control, dose), 8);
        assert_eq!(size_of::<zonos3_steer_control>(), 16);
        // zonos3_steer_span { i32; i32; const zonos3_steer_control*; size_t }
        assert_eq!(offset_of!(zonos3_steer_span, end), 4);
        assert_eq!(offset_of!(zonos3_steer_span, controls), 8);
        assert_eq!(offset_of!(zonos3_steer_span, controls_count), 16);
        assert_eq!(size_of::<zonos3_steer_span>(), 24);
        // zonos3_steer_request { ptr; size_t; ptr; size_t; double; u8; u8[7] }
        assert_eq!(offset_of!(zonos3_steer_request, controls_count), 8);
        assert_eq!(offset_of!(zonos3_steer_request, spans), 16);
        assert_eq!(offset_of!(zonos3_steer_request, spans_count), 24);
        assert_eq!(offset_of!(zonos3_steer_request, span_rate), 32);
        assert_eq!(offset_of!(zonos3_steer_request, follow_reading), 40);
        assert_eq!(offset_of!(zonos3_steer_request, reserved), 41);
        assert_eq!(size_of::<zonos3_steer_request>(), 48);
        // zonos3_steer_direction_info { char*; char*; char*; double; i32; u8; u8; u8[2] }
        assert_eq!(offset_of!(zonos3_steer_direction_info, name), 16);
        assert_eq!(offset_of!(zonos3_steer_direction_info, norm), 24);
        assert_eq!(offset_of!(zonos3_steer_direction_info, source), 32);
        assert_eq!(offset_of!(zonos3_steer_direction_info, hidden), 36);
        assert_eq!(offset_of!(zonos3_steer_direction_info, axis), 37);
        assert_eq!(size_of::<zonos3_steer_direction_info>(), 40);
    }

    #[test]
    fn steer_abi_version_is_one() {
        assert_eq!(unsafe { zonos3_steer_abi_version() }, 1);
    }
}
