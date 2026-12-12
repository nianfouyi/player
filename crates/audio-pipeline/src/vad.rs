use av_core_types::{AudioChunk, AvError, AvResult, DefensiveDecodingParams, VadEngine, VadSpeechSpan};
use tracing::debug;

/// A contiguous VAD-clamped speech slice extracted from an `AudioChunk`, anchored to its
/// absolute media start timestamp.
#[derive(Debug, Clone)]
pub struct ClampedSpeechSegment {
    pub absolute_start_ms: u64,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl ClampedSpeechSegment {
    /// Duration of this clamped speech slice in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            return 0;
        }
        (self.samples.len() as u64 * 1000) / self.sample_rate as u64
    }

    /// Absolute end timestamp in milliseconds.
    pub fn absolute_end_ms(&self) -> u64 {
        self.absolute_start_ms.saturating_add(self.duration_ms())
    }
}

/// Lightweight frame-based (30ms) RMS energy + zero-crossing-rate speech activity detector.
///
/// Used as a zero-dependency fallback when ONNX Runtime / Silero VAD is not enabled,
/// respecting `vad_threshold`, `vad_min_speech_ms`, `vad_min_silence_ms`, and `vad_pad_ms`.
#[derive(Debug, Clone)]
pub struct EnergyVadEngine {
    frame_ms: u64,
}

impl Default for EnergyVadEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl EnergyVadEngine {
    pub fn new() -> Self {
        Self { frame_ms: 30 }
    }

    pub fn with_frame_ms(mut self, frame_ms: u64) -> Self {
        self.frame_ms = frame_ms.max(10);
        self
    }
}

impl VadEngine for EnergyVadEngine {
    fn detect_speech_spans(
        &self,
        samples: &[f32],
        sample_rate: u32,
        params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<VadSpeechSpan>> {
        if sample_rate == 0 {
            return Err(AvError::Vad("sample_rate must be non-zero".to_string()));
        }
        if samples.is_empty() {
            return Ok(Vec::new());
        }

        let frame_len = ((sample_rate as u64 * self.frame_ms) / 1000).max(1) as usize;
        let frame_count = (samples.len() + frame_len - 1) / frame_len;

        let mut frame_rms = Vec::with_capacity(frame_count);
        let mut frame_zcr = Vec::with_capacity(frame_count);

        for chunk in samples.chunks(frame_len) {
            let mut sum_sq = 0.0_f64;
            let mut zero_crossings = 0usize;
            let mut prev = chunk[0];
            sum_sq += (prev as f64) * (prev as f64);

            for &s in &chunk[1..] {
                sum_sq += (s as f64) * (s as f64);
                if (prev >= 0.0) != (s >= 0.0) {
                    zero_crossings += 1;
                }
                prev = s;
            }

            let rms = (sum_sq / chunk.len() as f64).sqrt() as f32;
            let zcr = if chunk.len() > 1 {
                zero_crossings as f32 / (chunk.len() - 1) as f32
            } else {
                0.0
            };

            frame_rms.push(rms);
            frame_zcr.push(zcr);
        }

        // Estimate background noise floor from the 15th percentile of frame RMS values,
        // clamped so all-speech clips do not pull the floor up to speech level.
        let mut sorted_rms = frame_rms.clone();
        sorted_rms.sort_by(|a, b| a.total_cmp(b));
        let p15_idx = ((sorted_rms.len() as f32 * 0.15) as usize).min(sorted_rms.len() - 1);
        let noise_floor = sorted_rms[p15_idx].clamp(0.003, 0.025);

        let threshold = params.vad_threshold.clamp(0.05, 0.99);
        let total_duration_ms = (samples.len() as u64 * 1000) / sample_rate as u64;

        let mut probs = Vec::with_capacity(frame_count);
        for (&rms, &zcr) in frame_rms.iter().zip(frame_zcr.iter()) {
            let prob = compute_frame_speech_prob(rms, zcr, noise_floor);
            probs.push(prob);
        }

        let spans = collect_spans_from_probs(
            &probs,
            self.frame_ms,
            total_duration_ms,
            threshold,
            params.vad_min_speech_ms,
            params.vad_min_silence_ms,
            params.vad_pad_ms,
        );

        debug!(
            frame_count,
            noise_floor,
            threshold,
            span_count = spans.len(),
            "EnergyVadEngine detected speech spans"
        );

        Ok(spans)
    }
}

fn compute_frame_speech_prob(rms: f32, zcr: f32, noise_floor: f32) -> f32 {
    if !rms.is_finite() || rms < 0.002 {
        return 0.0;
    }

    let snr_db = 20.0 * (rms / noise_floor.max(1e-5)).log10();
    let rel_score = ((snr_db - 2.0) / 16.0).clamp(0.0, 1.0);
    let abs_score = ((rms - 0.003) / 0.04).clamp(0.0, 1.0);
    let energy_score = 0.6 * rel_score + 0.4 * abs_score;

    // Speech typically falls in ZCR ~[0.005, 0.35] at 16kHz; penalize DC drift or static noise.
    let zcr_weight = if zcr < 0.005 {
        0.4
    } else if zcr <= 0.35 {
        1.0
    } else {
        (1.0 - ((zcr - 0.35) / 0.30) * 0.7).clamp(0.3, 1.0)
    };

    (energy_score * zcr_weight).clamp(0.0, 1.0)
}

/// Shared post-processing turning per-frame speech probabilities into clean, merged `VadSpeechSpan`s.
fn collect_spans_from_probs(
    probs: &[f32],
    frame_ms: u64,
    total_duration_ms: u64,
    threshold: f32,
    min_speech_ms: u64,
    min_silence_ms: u64,
    pad_ms: u64,
) -> Vec<VadSpeechSpan> {
    let mut raw_spans: Vec<VadSpeechSpan> = Vec::new();
    let mut current_start: Option<u64> = None;

    for (idx, &prob) in probs.iter().enumerate() {
        let frame_start = idx as u64 * frame_ms;
        let frame_end = ((idx as u64 + 1) * frame_ms).min(total_duration_ms);

        if prob >= threshold {
            if current_start.is_none() {
                current_start = Some(frame_start);
            }
        } else if let Some(start) = current_start.take() {
            raw_spans.push(VadSpeechSpan {
                start_ms: start,
                end_ms: frame_start.min(total_duration_ms),
            });
        }

        if idx + 1 == probs.len() {
            if let Some(start) = current_start.take() {
                raw_spans.push(VadSpeechSpan {
                    start_ms: start,
                    end_ms: frame_end,
                });
            }
        }
    }

    if raw_spans.is_empty() {
        return Vec::new();
    }

    // Step 1: bridge short intra-utterance silences (< min_silence_ms).
    let mut bridged: Vec<VadSpeechSpan> = Vec::with_capacity(raw_spans.len());
    for span in raw_spans {
        if let Some(last) = bridged.last_mut() {
            if span.start_ms.saturating_sub(last.end_ms) < min_silence_ms {
                last.end_ms = last.end_ms.max(span.end_ms);
                continue;
            }
        }
        bridged.push(span);
    }

    // Step 2: drop transient noise bursts shorter than min_speech_ms.
    let filtered: Vec<VadSpeechSpan> = bridged
        .into_iter()
        .filter(|s| s.end_ms.saturating_sub(s.start_ms) >= min_speech_ms)
        .collect();

    if filtered.is_empty() {
        return Vec::new();
    }

    // Step 3: merge adjacent spans whose padded windows would touch or overlap.
    let merge_gap_ms = pad_ms.saturating_mul(2);
    let mut merged: Vec<VadSpeechSpan> = Vec::with_capacity(filtered.len());
    for span in filtered {
        if let Some(last) = merged.last_mut() {
            if span.start_ms.saturating_sub(last.end_ms) <= merge_gap_ms {
                last.end_ms = last.end_ms.max(span.end_ms);
                continue;
            }
        }
        merged.push(span);
    }

    merged
}

/// Implements WhisperJAV-style **VAD Clamping**:
/// pads each detected speech span by `pad_ms` on both sides (clamped to chunk bounds),
/// merges overlapping/touching padded spans, and returns only speech-bearing audio slices
/// tagged with their absolute media start timestamps.
pub fn clamp_audio_by_vad(
    chunk: &AudioChunk,
    spans: &[VadSpeechSpan],
    pad_ms: u64,
) -> Vec<ClampedSpeechSegment> {
    if chunk.samples.is_empty() || chunk.sample_rate == 0 || spans.is_empty() {
        return Vec::new();
    }

    let chunk_duration_ms = (chunk.samples.len() as u64 * 1000) / chunk.sample_rate as u64;
    if chunk_duration_ms == 0 {
        return Vec::new();
    }

    let mut padded: Vec<VadSpeechSpan> = spans
        .iter()
        .filter(|s| s.end_ms > s.start_ms)
        .map(|s| VadSpeechSpan {
            start_ms: s.start_ms.saturating_sub(pad_ms).min(chunk_duration_ms),
            end_ms: s.end_ms.saturating_add(pad_ms).min(chunk_duration_ms),
        })
        .filter(|s| s.end_ms > s.start_ms)
        .collect();

    if padded.is_empty() {
        return Vec::new();
    }

    padded.sort_by_key(|s| (s.start_ms, s.end_ms));

    let mut merged: Vec<VadSpeechSpan> = Vec::with_capacity(padded.len());
    for span in padded {
        if let Some(last) = merged.last_mut() {
            if span.start_ms <= last.end_ms {
                last.end_ms = last.end_ms.max(span.end_ms);
                continue;
            }
        }
        merged.push(span);
    }

    let sr = chunk.sample_rate as u64;
    let total_samples = chunk.samples.len();

    merged
        .into_iter()
        .filter_map(|span| {
            let start_sample = ((span.start_ms * sr) / 1000) as usize;
            let end_sample = (((span.end_ms * sr) + 999) / 1000) as usize;
            let start_idx = start_sample.min(total_samples);
            let end_idx = end_sample.min(total_samples);
            if end_idx <= start_idx {
                return None;
            }
            Some(ClampedSpeechSegment {
                absolute_start_ms: chunk.extract_start_ms.saturating_add(span.start_ms),
                samples: chunk.samples[start_idx..end_idx].to_vec(),
                sample_rate: chunk.sample_rate,
            })
        })
        .collect()
}

/// Real Silero VAD v5 ONNX wrapper using `ort` (512-sample windows at 16kHz with persistent
/// `[2, 1, 128]` LSTM `state` tensor).
#[cfg(feature = "onnx-vad")]
pub struct SileroOnnxVadEngine {
    session: std::sync::Mutex<ort::session::Session>,
}

#[cfg(feature = "onnx-vad")]
impl SileroOnnxVadEngine {
    /// Expected window size for Silero VAD v5 at 16kHz (32ms per window).
    pub const WINDOW_SAMPLES_16K: usize = 512;
    /// LSTM hidden state shape `[2, 1, 128]` flattened length for Silero VAD v5.
    pub const STATE_LEN: usize = 2 * 1 * 128;

    /// Loads a Silero VAD v5 ONNX model from `model_path`.
    pub fn from_file(model_path: &std::path::Path) -> AvResult<Self> {
        let session = ort::session::Session::builder()
            .map_err(|e| AvError::Vad(format!("failed to create ort session builder: {e}")))?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
            .map_err(|e| AvError::Vad(format!("failed to set ort optimization level: {e}")))?
            .with_intra_threads(1)
            .map_err(|e| AvError::Vad(format!("failed to set ort intra threads: {e}")))?
            .commit_from_file(model_path)
            .map_err(|e| {
                AvError::Vad(format!(
                    "failed to load Silero VAD ONNX model {}: {e}",
                    model_path.display()
                ))
            })?;

        Ok(Self {
            session: std::sync::Mutex::new(session),
        })
    }
}

#[cfg(feature = "onnx-vad")]
impl VadEngine for SileroOnnxVadEngine {
    fn detect_speech_spans(
        &self,
        samples: &[f32],
        sample_rate: u32,
        params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<VadSpeechSpan>> {
        if sample_rate != 16_000 {
            return Err(AvError::Vad(format!(
                "SileroOnnxVadEngine requires 16000Hz audio, got {sample_rate}Hz"
            )));
        }
        if samples.is_empty() {
            return Ok(Vec::new());
        }

        let mut session = self
            .session
            .lock()
            .map_err(|_| AvError::Vad("Silero VAD session mutex poisoned".to_string()))?;

        let window_size = Self::WINDOW_SAMPLES_16K;
        let frame_ms = (window_size as u64 * 1000) / sample_rate as u64; // 32ms
        let total_duration_ms = (samples.len() as u64 * 1000) / sample_rate as u64;

        let mut state = vec![0.0_f32; Self::STATE_LEN];
        let mut probs = Vec::with_capacity((samples.len() + window_size - 1) / window_size);

        for chunk in samples.chunks(window_size) {
            let mut window = vec![0.0_f32; window_size];
            window[..chunk.len()].copy_from_slice(chunk);

            let input_tensor = ort::value::Tensor::from_array(([1usize, window_size], window))
                .map_err(|e| AvError::Vad(format!("failed to create input tensor: {e}")))?;
            let state_tensor =
                ort::value::Tensor::from_array(([2usize, 1usize, 128usize], state.clone()))
                    .map_err(|e| AvError::Vad(format!("failed to create state tensor: {e}")))?;
            let sr_tensor =
                ort::value::Tensor::from_array(([1usize], vec![sample_rate as i64]))
                    .map_err(|e| AvError::Vad(format!("failed to create sr tensor: {e}")))?;

            let inputs = ort::inputs![
                "input" => input_tensor,
                "state" => state_tensor,
                "sr" => sr_tensor,
            ]
            .map_err(|e| AvError::Vad(format!("failed to build Silero VAD inputs: {e}")))?;

            let outputs = session
                .run(inputs)
                .map_err(|e| AvError::Vad(format!("Silero VAD inference failed: {e}")))?;

            let (_, prob_slice) = outputs["output"]
                .try_extract_raw_tensor::<f32>()
                .map_err(|e| AvError::Vad(format!("failed to extract VAD output tensor: {e}")))?;
            let prob = prob_slice.first().copied().unwrap_or(0.0);
            probs.push(prob);

            let (_, next_state) = outputs["stateN"]
                .try_extract_raw_tensor::<f32>()
                .map_err(|e| AvError::Vad(format!("failed to extract VAD stateN tensor: {e}")))?;
            if next_state.len() == Self::STATE_LEN {
                state.copy_from_slice(next_state);
            }
        }

        let threshold = params.vad_threshold.clamp(0.05, 0.99);
        Ok(collect_spans_from_probs(
            &probs,
            frame_ms,
            total_duration_ms,
            threshold,
            params.vad_min_speech_ms,
            params.vad_min_silence_ms,
            params.vad_pad_ms,
        ))
    }
}
