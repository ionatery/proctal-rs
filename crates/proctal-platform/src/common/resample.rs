//! Mono f32 at any rate -> 24 kHz PCM16 frames of exactly `FRAME_SAMPLES`.

use audioadapter_buffers::direct::InterleavedSlice;
use bytes::Bytes;
use proctal_core::contracts::{AudioFrame, Speaker, FRAME_SAMPLES, FRAME_SAMPLE_RATE};
use rubato::{Fft, FixedSync, Resampler};

pub struct Framer {
    speaker: Speaker,
    resampler: Option<Fft<f32>>,
    pending: Vec<f32>,
    out: Vec<f32>,
}

impl Framer {
    pub fn new(speaker: Speaker, in_rate: u32) -> Result<Self, String> {
        let resampler = if in_rate == FRAME_SAMPLE_RATE {
            None
        } else {
            Some(
                Fft::<f32>::new(
                    in_rate as usize,
                    FRAME_SAMPLE_RATE as usize,
                    FRAME_SAMPLES,
                    1,
                    FixedSync::Output,
                )
                .map_err(|e| format!("resampler {in_rate}->{FRAME_SAMPLE_RATE}: {e}"))?,
            )
        };
        let out = vec![
            0.0;
            resampler
                .as_ref()
                .map_or(0, |r| r.output_frames_max().max(FRAME_SAMPLES))
        ];
        Ok(Self {
            speaker,
            resampler,
            pending: Vec::new(),
            out,
        })
    }

    /// Feed mono samples; returns every complete frame now available.
    pub fn push(&mut self, mono: &[f32]) -> Vec<AudioFrame> {
        self.pending.extend_from_slice(mono);
        let mut frames = Vec::new();
        loop {
            let samples: Vec<f32> = match self.resampler.as_mut() {
                None => {
                    if self.pending.len() < FRAME_SAMPLES {
                        break;
                    }
                    self.pending.drain(..FRAME_SAMPLES).collect()
                }
                Some(r) => {
                    let need = r.input_frames_next();
                    if self.pending.len() < need {
                        break;
                    }
                    let out_len = self.out.len();
                    let Ok(input) = InterleavedSlice::new(&self.pending[..need], 1, need) else {
                        break;
                    };
                    let Ok(mut output) = InterleavedSlice::new_mut(&mut self.out[..], 1, out_len)
                    else {
                        break;
                    };
                    let (used, produced) = match r.process_into_buffer(&input, &mut output, None) {
                        Ok(v) => v,
                        Err(e) => {
                            tracing::error!("resampler failed: {e}");
                            self.pending.clear();
                            break;
                        }
                    };
                    self.pending.drain(..used.min(self.pending.len()));
                    if produced != FRAME_SAMPLES {
                        continue;
                    }
                    self.out[..FRAME_SAMPLES].to_vec()
                }
            };
            frames.push(to_frame(self.speaker, &samples));
        }
        frames
    }
}

pub fn zero_frame(speaker: Speaker) -> AudioFrame {
    AudioFrame {
        speaker,
        pcm16: Bytes::from(vec![0u8; FRAME_SAMPLES * 2]),
        rms: 0.0,
    }
}

fn to_frame(speaker: Speaker, samples: &[f32]) -> AudioFrame {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    let mut sum = 0.0f64;
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        bytes.extend_from_slice(&v.to_le_bytes());
        let f = f64::from(v) / 32768.0;
        sum += f * f;
    }
    let rms = ((sum / samples.len().max(1) as f64).sqrt() as f32).clamp(0.0, 1.0);
    AudioFrame {
        speaker,
        pcm16: Bytes::from(bytes),
        rms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_exact_for_common_rates() {
        for rate in [48_000u32, 44_100, 24_000, 16_000] {
            let mut f = Framer::new(Speaker::Candidate, rate).unwrap();
            let one_sec: Vec<f32> = (0..rate)
                .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5)
                .collect();
            let mut n = 0;
            for chunk in one_sec.chunks(480) {
                for fr in f.push(chunk) {
                    assert_eq!(fr.pcm16.len(), FRAME_SAMPLES * 2);
                    n += 1;
                }
            }
            assert!((9..=10).contains(&n), "rate {rate}: {n} frames");
        }
    }
}
