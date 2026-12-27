use serde::{Deserialize, Serialize};

/// High-level user-facing quality/speed presets (hides raw ML hyperparameters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetMode {
    /// Lowest latency (<10s TTFS), quantized turbo/small ASR + lightweight translator.
    Fast,
    /// Default recommended mode: strong VAD clamping + JA-tuned ASR + contextual LLM.
    Balanced,
    /// Highest accuracy for background archival or difficult acoustic scenes.
    Fidelity,
}

impl Default for PresetMode {
    fn default() -> Self {
        Self::Balanced
    }
}

/// Controls how aggressively VAD and Whisper decode faint speech/whispers vs noise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensitivityLevel {
    /// Strict filtering for heavy BGM / noisy environments.
    Conservative,
    /// Balanced speech vs noise trade-off (default).
    Standard,
    /// Captures faint whispers / low-volume dialogue with anti-collapse guardrails.
    Aggressive,
}

impl Default for SensitivityLevel {
    fn default() -> Self {
        Self::Standard
    }
}

/// Japanese -> Chinese translation tone presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationStyle {
    /// Natural spoken Chinese suitable for movies/drama/anime (default).
    NaturalColloquial,
    /// Closer to literal Japanese structure (helpful for language learners).
    Literal,
    /// Short, punchy subtitles for fast-paced dialogue.
    Concise,
}

impl Default for TranslationStyle {
    fn default() -> Self {
        Self::NaturalColloquial
    }
}

/// Subtitle layout rendered on top of the video player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BilingualLayout {
    ZhOnly,
    ZhTopJaBottom,
    JaTopZhBottom,
    JaOnly,
}

impl Default for BilingualLayout {
    fn default() -> Self {
        Self::ZhTopJaBottom
    }
}

/// Dual-model (ASR + LLM) memory coordination strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMode {
    /// Both ASR and LLM workers stay resident (>= 16GB RAM / >= 12GB VRAM).
    Parallel,
    /// Time-sliced handoff: unload ASR before loading LLM to avoid OOM on 8GB machines.
    TimeSliced,
}

impl Default for MemoryMode {
    fn default() -> Self {
        Self::Parallel
    }
}

/// Audio denoising / neural vocal separation strategy applied before VAD and ASR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioEnhancementMode {
    /// Raw extracted PCM + RMS normalization only (no denoising filter).
    Off,
    /// Fast real-time speech denoising (RNNoise `arnndn` if `.rnnn` installed, else FFmpeg `afftdn` + `speechnorm`).
    Standard,
    /// Full ONNX neural vocal separation (`UVR-MDX-NET Kim_Vocal_2`) to strip BGM/music/SFX before VAD & ASR.
    VocalSeparation,
}

impl Default for AudioEnhancementMode {
    fn default() -> Self {
        Self::Standard
    }
}

/// WhisperJAV-inspired defensive decoding parameters for noisy Japanese audio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefensiveDecodingParams {
    /// Hard-locked to "ja" to prevent mis-detection on whispers/NVVs.
    pub language: String,
    /// Disabled on noisy/NVV audio to prevent hallucination cascades across segments.
    pub condition_on_previous_text: bool,
    /// Filter out low-confidence speech hallucinations.
    pub no_speech_threshold: f32,
    pub logprob_threshold: f32,
    /// Guardrail against Whisper repetition loops ("ああああ...").
    pub compression_ratio_threshold: f32,
    /// Beam search width.
    pub beam_size: u32,
    /// Decoding temperature (0.0 for deterministic greedy/beam first pass).
    pub temperature: f32,
    /// Temperature fallback increment when compression/logprob fails.
    pub temperature_inc: f32,
    /// Maximum tokens per segment (anti-collapse guardrail for Aggressive sensitivity).
    pub max_tokens_per_segment: u32,
    /// VAD speech probability threshold.
    pub vad_threshold: f32,
    /// Padding (ms) added around detected VAD speech spans (VAD clamping).
    pub vad_pad_ms: u64,
    /// Minimum speech duration (ms) to accept as valid speech.
    pub vad_min_speech_ms: u64,
    /// Minimum silence duration (ms) to split speech spans.
    pub vad_min_silence_ms: u64,
    /// Optional domain/character prompt injected into Whisper initial_prompt.
    pub initial_prompt: Option<String>,
}

/// Full runtime pipeline configuration controlled by the user & hardware profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineConfig {
    pub enabled: bool,
    pub preset: PresetMode,
    pub sensitivity: SensitivityLevel,
    /// Collapse pure non-verbal vocalizations / repetitive interjections.
    pub fold_non_verbal: bool,
    pub translation_style: TranslationStyle,
    pub bilingual_layout: BilingualLayout,
    /// Global subtitle timing offset in milliseconds (`[` / `]` ±100ms).
    pub subtitle_offset_ms: i64,
    /// Automatically export `.srt` next to the video when full transcription completes.
    pub auto_export_srt: bool,
    /// Privacy mode: do not persist history or cache to SQLite.
    pub incognito_mode: bool,
    /// Chunk duration for Seek-First scheduling (default 18_000 ms for fast TTFS).
    pub chunk_duration_ms: u64,
    /// Overlap padding (ms) on both ends of each extracted chunk (default 1_000 ms).
    pub chunk_overlap_ms: u64,
    /// Seek debounce duration before preempting lower-priority tasks (default 800 ms).
    pub seek_debounce_ms: u64,
    /// Dual-model memory coordination mode.
    pub memory_mode: MemoryMode,
    /// Audio denoising / neural vocal separation mode applied before VAD & ASR.
    #[serde(default)]
    pub audio_enhancement: AudioEnhancementMode,
    /// Optional user-selected Japanese ASR model ID (`None` = auto-pick best installed).
    #[serde(default)]
    pub selected_asr_model_id: Option<String>,
    /// Optional user-selected JA->ZH translator model ID (`None` = auto-pick best installed).
    #[serde(default)]
    pub selected_llm_model_id: Option<String>,
    /// Optional user glossary / character names for ASR prompt & translation consistency.
    pub custom_glossary: Vec<(String, String)>,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            preset: PresetMode::Balanced,
            sensitivity: SensitivityLevel::Standard,
            fold_non_verbal: true,
            translation_style: TranslationStyle::NaturalColloquial,
            bilingual_layout: BilingualLayout::ZhTopJaBottom,
            subtitle_offset_ms: 0,
            auto_export_srt: true,
            incognito_mode: false,
            chunk_duration_ms: 18_000,
            chunk_overlap_ms: 1_000,
            seek_debounce_ms: 800,
            memory_mode: MemoryMode::Parallel,
            audio_enhancement: AudioEnhancementMode::Standard,
            selected_asr_model_id: None,
            selected_llm_model_id: None,
            custom_glossary: Vec::new(),
        }
    }
}

impl PipelineConfig {
    /// Translates human-friendly `PresetMode` + `SensitivityLevel` into concrete
    /// WhisperJAV-inspired defensive decoding & VAD clamping parameters.
    pub fn defensive_decoding_params(&self) -> DefensiveDecodingParams {
        let beam_size = match self.preset {
            PresetMode::Fast => 1,
            PresetMode::Balanced => 2,
            PresetMode::Fidelity => 5,
        };

        let (vad_threshold, no_speech_threshold, logprob_threshold, vad_pad_ms, max_tokens) =
            match self.sensitivity {
                SensitivityLevel::Conservative => (0.65, 0.70, -0.80, 150, 96),
                SensitivityLevel::Standard => (0.50, 0.60, -1.00, 200, 112),
                // Aggressive captures faint whispers while capping max_tokens to prevent loop collapse.
                SensitivityLevel::Aggressive => (0.35, 0.45, -1.25, 280, 88),
            };

        let initial_prompt = if self.custom_glossary.is_empty() {
            None
        } else {
            let terms: Vec<&str> = self
                .custom_glossary
                .iter()
                .map(|(ja, _)| ja.as_str())
                .collect();
            Some(terms.join("、"))
        };

        DefensiveDecodingParams {
            language: "ja".to_string(),
            condition_on_previous_text: false,
            no_speech_threshold,
            logprob_threshold,
            compression_ratio_threshold: 2.2,
            beam_size,
            temperature: 0.0,
            temperature_inc: 0.2,
            max_tokens_per_segment: max_tokens,
            vad_threshold,
            vad_pad_ms,
            vad_min_speech_ms: 250,
            vad_min_silence_ms: 350,
            initial_prompt,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_uses_low_latency_chunking_and_tuned_beams() {
        let mut cfg = PipelineConfig::default();
        assert_eq!(cfg.chunk_duration_ms, 18_000);
        assert_eq!(cfg.chunk_overlap_ms, 1_000);
        assert_eq!(cfg.defensive_decoding_params().beam_size, 2);

        cfg.preset = PresetMode::Fast;
        assert_eq!(cfg.defensive_decoding_params().beam_size, 1);

        cfg.preset = PresetMode::Fidelity;
        assert_eq!(cfg.defensive_decoding_params().beam_size, 5);
    }
}
