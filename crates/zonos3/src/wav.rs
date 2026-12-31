//! Minimal WAV I/O for the speaker reference and the example output.
//!
//! Reading is deliberately strict (the Lab's patch 0001 scope): RIFF/WAVE
//! with a `fmt ` chunk and one `data` chunk, PCM16 or float32, mono or stereo
//! (mixed down), 44100 or 16000 Hz — what the speaker encoder consumes
//! without any resampling. Anything else is [`Error::Wav`], not a resample.
use crate::Error;
use std::path::Path;

pub struct WavData {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub float_format: bool,
}

fn u16le(b: &[u8], at: usize) -> Result<u16, Error> {
    let bytes = b
        .get(at..at + 2)
        .ok_or_else(|| Error::Wav("truncated WAV".into()))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32le(b: &[u8], at: usize) -> Result<u32, Error> {
    let bytes = b
        .get(at..at + 4)
        .ok_or_else(|| Error::Wav("truncated WAV".into()))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Read a RIFF/WAVE file into mono f32.
pub fn read_wav(path: &Path) -> Result<WavData, Error> {
    let bytes = std::fs::read(path).map_err(Error::Io)?;
    parse_wav(&bytes)
}

pub fn parse_wav(bytes: &[u8]) -> Result<WavData, Error> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(Error::Wav("not a RIFF/WAVE file".into()));
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None; // (format, channels, rate, bits)
    let mut data: Option<&[u8]> = None;
    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32le(bytes, at + 4)? as usize;
        let body = bytes
            .get(at + 8..at + 8 + size)
            .ok_or_else(|| Error::Wav("truncated WAV chunk".into()))?;
        match id {
            b"fmt " => {
                if size < 16 {
                    return Err(Error::Wav("short fmt chunk".into()));
                }
                fmt = Some((u16le(body, 0)?, u16le(body, 2)?, u32le(body, 4)?, u16le(body, 14)?));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        at += 8 + size + (size & 1); // chunks are 2-aligned
    }
    let (format, channels, sample_rate, bits) =
        fmt.ok_or_else(|| Error::Wav("no fmt chunk".into()))?;
    let data = data.ok_or_else(|| Error::Wav("no data chunk".into()))?;
    if channels != 1 && channels != 2 {
        return Err(Error::Wav(format!("unsupported channel count {channels}")));
    }
    if sample_rate != 44100 && sample_rate != 16000 {
        return Err(Error::Wav(format!(
            "unsupported sample rate {sample_rate} (44100 or 16000 without resampling)"
        )));
    }
    let ch = channels as usize;
    let mut samples = Vec::new();
    match (format, bits) {
        (1, 16) => {
            if data.len() % (2 * ch) != 0 {
                return Err(Error::Wav("unaligned 16-bit data".into()));
            }
            for frame in data.chunks_exact(2 * ch) {
                let mut acc = 0.0f32;
                for c in 0..ch {
                    let v = i16::from_le_bytes([frame[2 * c], frame[2 * c + 1]]);
                    acc += v as f32 / 32768.0;
                }
                samples.push(acc / ch as f32);
            }
        }
        (3, 32) => {
            if data.len() % (4 * ch) != 0 {
                return Err(Error::Wav("unaligned float data".into()));
            }
            for frame in data.chunks_exact(4 * ch) {
                let mut acc = 0.0f32;
                for c in 0..ch {
                    let v = f32::from_le_bytes([
                        frame[4 * c],
                        frame[4 * c + 1],
                        frame[4 * c + 2],
                        frame[4 * c + 3],
                    ]);
                    acc += v;
                }
                samples.push(acc / ch as f32);
            }
        }
        (1, b) => return Err(Error::Wav(format!("unsupported {b}-bit PCM"))),
        (3, b) => return Err(Error::Wav(format!("unsupported {b}-bit float"))),
        (f, _) => return Err(Error::Wav(format!("unsupported WAV format tag {f}"))),
    }
    if samples.is_empty() {
        return Err(Error::Wav("empty audio".into()));
    }
    Ok(WavData {
        samples,
        sample_rate,
        channels,
        bits_per_sample: bits,
        float_format: format == 3,
    })
}

/// Write a 16-bit PCM mono WAV (NaN -> 0, clipped to [-1, 1],
/// round-half-to-even like the server's wav_pcm16_write).
pub fn write_wav_pcm16(path: &Path, samples: &[f32], sample_rate: u32) -> Result<(), Error> {
    let mut out = Vec::<u8>::with_capacity(44 + samples.len() * 2);
    let data_len = (samples.len() * 2) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &v in samples {
        let v = if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) };
        // Round half to even at the integer boundary (matches lrintf behaviour).
        let scaled = (v * 32767.0).round_ties_even();
        out.extend_from_slice(&(scaled as i16).to_le_bytes());
    }
    std::fs::write(path, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_to_existing_directory_is_an_error() {
        // A directory path makes std::fs::write fail (EISDIR / access denied);
        // the error must surface as Error::Io instead of being swallowed.
        let dir = std::env::temp_dir();
        let err = write_wav_pcm16(&dir, &[0.0], 16000)
            .expect_err("write to an existing directory must fail");
        assert!(
            matches!(err, Error::Io(_)),
            "expected Error::Io, got {err:?}"
        );
    }
}
