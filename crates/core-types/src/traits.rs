use async_trait::async_trait;
use std::path::Path;

use crate::{
    AudioChunk, AudioEnhancementMode, AvResult, ContextPair, DefensiveDecodingParams,
    RawAsrSegment, TranslationContext, TranslationStyle, VadSpeechSpan,
};

/// Probes media duration and extracts arbitrary time-window 16kHz mono PCM audio.
#[async_trait]
pub trait AudioExtractor: Send + Sync {
    async fn probe_duration_ms(&self, media_path: &Path) -> AvResult<u64>;

    async fn extract_chunk(
        &self,
        media_path: &Path,
        chunk_index: u32,
        logical_start_ms: u64,
        logical_end_ms: u64,
        overlap_ms: u64,
    ) -> AvResult<AudioChunk>;

    /// Extracts an audio chunk using the configured `AudioEnhancementMode` (raw, speech
    /// denoising, or neural ONNX vocal separation). Defaults to delegating to `extract_chunk`.
    async fn extract_chunk_with_mode(
        &self,
        media_path: &Path,
        chunk_index: u32,
        logical_start_ms: u64,
        logical_end_ms: u64,
        overlap_ms: u64,
        _mode: AudioEnhancementMode,
    ) -> AvResult<AudioChunk> {
        self.extract_chunk(
            media_path,
            chunk_index,
            logical_start_ms,
            logical_end_ms,
            overlap_ms,
        )
        .await
    }

    /// Returns and clears any non-fatal warning emitted by audio enhancement fallback
    /// (for example, when `VocalSeparation` was requested but `Kim_Vocal_2.onnx` or
    /// `libonnxruntime` is not installed yet).
    fn take_enhancement_warning(&self) -> Option<String> {
        None
    }

    /// Unloads any resident audio enhancement / vocal separation models from memory.
    async fn unload_enhancement_models(&self) {}
}

/// Voice Activity Detection engine (Silero VAD ONNX or lightweight fallback) for VAD clamping.
pub trait VadEngine: Send + Sync {
    fn detect_speech_spans(
        &self,
        samples: &[f32],
        sample_rate: u32,
        params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<VadSpeechSpan>>;
}

/// Japanese Speech-to-Text engine (whisper.cpp / Kotoba-Whisper / Worker IPC / Mock).
#[async_trait]
pub trait AsrEngine: Send + Sync {
    async fn load_model(&self, model_path: &Path) -> AvResult<()>;
    async fn unload_model(&self) -> AvResult<()>;

    /// Returns `true` when the ASR engine performs its own neural VAD internally
    /// (e.g. `whisper-server` / `whisper-cli` with native Silero VAD v6.2 loaded),
    /// allowing the scheduler to bypass coarse energy-based pre-chopping.
    fn uses_internal_vad(&self) -> bool {
        false
    }

    /// Transcribes a VAD-clamped speech slice (or full chunk when internal VAD is active).
    /// Timestamps in returned segments are absolute media timestamps (`offset_ms` already applied).
    async fn transcribe_pcm(
        &self,
        samples: &[f32],
        sample_rate: u32,
        offset_ms: u64,
        params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<RawAsrSegment>>;
}

/// Offline Japanese -> Chinese contextual LLM translator (llama.cpp SakuraLLM/Qwen / Worker IPC / Mock).
#[async_trait]
pub trait TranslatorEngine: Send + Sync {
    async fn load_model(&self, model_path: &Path) -> AvResult<()>;
    async fn unload_model(&self) -> AvResult<()>;

    /// Translates a batch of `(segment_id, ja_text)` lines using previous sliding context.
    /// Returns aligned `(segment_id, Option<zh_text>)`.
    async fn translate_batch(
        &self,
        lines: &[(String, String)],
        context: &[ContextPair],
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> AvResult<Vec<(String, Option<String>)>>;

    /// Extended translation entry point supporting read-only lookahead cues and a rolling
    /// character/scene memo. Defaults to delegating to [`TranslatorEngine::translate_batch`]
    /// with `ctx.history`.
    async fn translate_batch_with_context(
        &self,
        lines: &[(String, String)],
        ctx: &TranslationContext,
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> AvResult<Vec<(String, Option<String>)>> {
        self.translate_batch(lines, &ctx.history, style, glossary)
            .await
    }

    /// Updates a concise rolling character/relationship/scene memo from recent translated
    /// dialogue pairs. Defaults to preserving `existing_memo` unchanged.
    async fn summarize_scene_context(
        &self,
        _recent_pairs: &[ContextPair],
        existing_memo: Option<&str>,
    ) -> AvResult<Option<String>> {
        Ok(existing_memo.map(str::to_string))
    }
}
