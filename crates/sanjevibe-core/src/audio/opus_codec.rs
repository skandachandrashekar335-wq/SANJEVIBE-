// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Skanda Chandrashekhar / SanjeVibe contributors.

//! Pure-Rust Opus decoder adapter for Symphonia 0.5 backed by `opus-decoder` (MIT/Apache-2.0,
//! `#![forbid(unsafe_code)]`, zero C/CMake/NDK dependencies). Enables seamless WebM/Opus and
//! Ogg/Opus playback across Android (ARM64/ARMv7), Windows x64, macOS, Linux, and iOS.

use opus_decoder::OpusDecoder;
use std::borrow::Cow;
use std::sync::OnceLock;
use symphonia::core::audio::{AudioBuffer, AudioBufferRef, Channels, Signal, SignalSpec};
use symphonia::core::codecs::{
    CodecDescriptor, CodecParameters, CodecRegistry, Decoder, DecoderOptions, FinalizeResult,
    CODEC_TYPE_OPUS,
};
use symphonia::core::errors::{Error as SymphoniaError, Result as SymphoniaResult};
use symphonia::core::formats::Packet;
use symphonia::core::support_codec;

const OPUS_SAMPLE_RATE: u32 = 48_000;
const OPUS_MAX_FRAME_SAMPLES: usize = OpusDecoder::MAX_FRAME_SIZE_48K; // 5760 (120 ms @ 48 kHz)

/// Pure-Rust Symphonia `Decoder` implementation for RFC 6716 / RFC 7845 Opus streams.
pub struct OpusSymphoniaDecoder {
    params: CodecParameters,
    decoder: OpusDecoder,
    channels: usize,
    spec: SignalSpec,
    pre_skip: usize,
    skip_remaining: usize,
    output_gain_linear: f32,
    interleaved_scratch: Vec<f32>,
    buf: AudioBuffer<f32>,
}

impl OpusSymphoniaDecoder {
    /// Parses optional RFC 7845 `OpusHead` extradata for `(channels, pre_skip, output_gain_q7_8)`.
    fn parse_opus_head(extra: Option<&[u8]>, fallback_ch: usize) -> (usize, usize, f32) {
        let Some(data) = extra else {
            return (fallback_ch, 0, 1.0);
        };
        if data.len() >= 19 && &data[..8] == b"OpusHead" {
            let ch = (data[9] as usize).clamp(1, 2);
            let pre_skip = u16::from_le_bytes([data[10], data[11]]) as usize;
            let gain_q7_8 = i16::from_le_bytes([data[16], data[17]]);
            let gain_db = (gain_q7_8 as f64) / 256.0;
            let linear = if gain_q7_8 == 0 {
                1.0
            } else {
                10.0f64.powf(gain_db / 20.0).clamp(0.0, 16.0) as f32
            };
            return (ch, pre_skip, linear);
        }
        (fallback_ch, 0, 1.0)
    }

    fn channel_layout(channels: usize) -> Channels {
        if channels == 1 {
            Channels::FRONT_LEFT
        } else {
            Channels::FRONT_LEFT | Channels::FRONT_RIGHT
        }
    }
}

impl Decoder for OpusSymphoniaDecoder {
    fn try_new(params: &CodecParameters, _options: &DecoderOptions) -> SymphoniaResult<Self> {
        let fallback_ch = params.channels.map(|c| c.count()).unwrap_or(2).clamp(1, 2);
        let (channels, pre_skip, output_gain_linear) =
            Self::parse_opus_head(params.extra_data.as_deref(), fallback_ch);
        let decoder = OpusDecoder::new(OPUS_SAMPLE_RATE, channels).map_err(|e| {
            SymphoniaError::Unsupported(match e {
                opus_decoder::OpusError::InvalidArgument(_) => "unsupported Opus parameters",
                _ => "failed to initialize Opus decoder",
            })
        })?;
        let spec = SignalSpec::new(OPUS_SAMPLE_RATE, Self::channel_layout(channels));
        let buf = AudioBuffer::new(OPUS_MAX_FRAME_SAMPLES as u64, spec);
        Ok(Self {
            params: params.clone(),
            decoder,
            channels,
            spec,
            pre_skip,
            skip_remaining: pre_skip,
            output_gain_linear,
            interleaved_scratch: vec![0.0f32; OPUS_MAX_FRAME_SAMPLES * channels],
            buf,
        })
    }

    fn supported_codecs() -> &'static [CodecDescriptor] {
        &[support_codec!(CODEC_TYPE_OPUS, "opus", "Opus (Pure Rust)")]
    }

    fn reset(&mut self) {
        self.decoder.reset();
        self.skip_remaining = self.pre_skip;
        self.buf.clear();
    }

    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }

    fn decode(&mut self, packet: &Packet) -> SymphoniaResult<AudioBufferRef<'_>> {
        let data = packet.buf();
        if data.is_empty() {
            self.buf.clear();
            return Ok(AudioBufferRef::F32(Cow::Borrowed(&self.buf)));
        }
        let samples_per_ch = self
            .decoder
            .decode_float(data, &mut self.interleaved_scratch, false)
            .map_err(|_| SymphoniaError::DecodeError("Opus packet decode failed"))?;
        let drop_frames = self.skip_remaining.min(samples_per_ch);
        self.skip_remaining -= drop_frames;
        let out_frames = samples_per_ch.saturating_sub(drop_frames);

        self.buf.clear();
        if out_frames == 0 {
            return Ok(AudioBufferRef::F32(Cow::Borrowed(&self.buf)));
        }
        self.buf.render_reserved(Some(out_frames));
        let gain = self.output_gain_linear;
        let ch_count = self.channels;
        if ch_count == 1 {
            let dst = self.buf.chan_mut(0);
            for (i, d) in dst[..out_frames].iter_mut().enumerate() {
                *d = self.interleaved_scratch[drop_frames + i] * gain;
            }
        } else {
            let (left, right) = self.buf.chan_pair_mut(0, 1);
            for i in 0..out_frames {
                let base = (drop_frames + i) * ch_count;
                left[i] = self.interleaved_scratch[base] * gain;
                right[i] = self.interleaved_scratch[base + 1] * gain;
            }
        }
        let _ = self.spec; // retains SignalSpec metadata
        Ok(AudioBufferRef::F32(Cow::Borrowed(&self.buf)))
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> AudioBufferRef<'_> {
        AudioBufferRef::F32(Cow::Borrowed(&self.buf))
    }
}

/// Shared Symphonia codec registry with all default codecs plus pure-Rust Opus.
pub fn sanjevibe_codec_registry() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut reg = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut reg);
        reg.register_all::<OpusSymphoniaDecoder>();
        reg
    })
}

/// Chooses the accurate cache file extension for a resolved MIME type.
/// Never mislabels WebM/Opus or Ogg/Opus streams as `.m4a`.
pub fn cache_extension_for_mime(mime_type: &str) -> &'static str {
    let m = mime_type.to_ascii_lowercase();
    if m.contains("webm") {
        "webm"
    } else if m.contains("ogg") || (m.contains("opus") && !m.contains("mp4")) {
        "ogg"
    } else if m.contains("aac") && !m.contains("mp4") {
        "aac"
    } else {
        "m4a"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_resolves_opus_and_decodes_celt_silence_packet() {
        let mut params = CodecParameters::new();
        params
            .for_codec(CODEC_TYPE_OPUS)
            .with_sample_rate(48_000)
            .with_channels(Channels::FRONT_LEFT | Channels::FRONT_RIGHT);
        let mut dec = sanjevibe_codec_registry()
            .make(&params, &DecoderOptions::default())
            .expect("pure-Rust Opus decoder registered");

        // Standard RFC 6716 Opus DTX/silence packet (TOC 0xF8 = CELT FB 20 ms mono, code 0 -> stereo padded)
        let pkt = Packet::new_from_slice(0, 0, 960, &[0xFC, 0xFF, 0xFE]);
        let audio = dec.decode(&pkt).expect("decode valid Opus packet");
        assert_eq!(audio.frames(), 960);
        assert_eq!(audio.spec().rate, 48_000);
        assert_eq!(audio.spec().channels.count(), 2);
    }

    #[test]
    fn opus_head_pre_skip_and_extension_mapping() {
        let mut head = vec![0u8; 19];
        head[..8].copy_from_slice(b"OpusHead");
        head[8] = 1; // version
        head[9] = 2; // channels
        head[10..12].copy_from_slice(&312u16.to_le_bytes()); // standard pre-skip
        let (ch, skip, gain) = OpusSymphoniaDecoder::parse_opus_head(Some(&head), 1);
        assert_eq!(ch, 2);
        assert_eq!(skip, 312);
        assert!((gain - 1.0).abs() < 1e-5);

        assert_eq!(
            cache_extension_for_mime("audio/webm; codecs=\"opus\""),
            "webm"
        );
        assert_eq!(
            cache_extension_for_mime("audio/ogg; codecs=\"opus\""),
            "ogg"
        );
        assert_eq!(
            cache_extension_for_mime("audio/mp4; codecs=\"mp4a.40.2\""),
            "m4a"
        );
        assert_eq!(cache_extension_for_mime("audio/aac"), "aac");
    }
}
