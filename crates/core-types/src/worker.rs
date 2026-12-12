use serde::{Deserialize, Serialize};

use crate::{
    ContextPair, CoverageMap, DefensiveDecodingParams, RawAsrSegment, SubtitleSegment,
    TranslationStyle,
};

/// Speech span detected by VAD within an extracted audio chunk (relative to chunk start).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VadSpeechSpan {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Extracted 16kHz mono float32 PCM audio slice ready for VAD/ASR.
#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub chunk_index: u32,
    /// Actual start timestamp in the source video (including leading overlap).
    pub extract_start_ms: u64,
    /// Logical chunk boundaries (without overlap) for deduplication.
    pub logical_start_ms: u64,
    pub logical_end_ms: u64,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

/// Newline-delimited JSON-RPC request sent to the isolated `av-ai-worker` process.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkerRequest {
    HealthCheck,
    LoadAsr {
        model_path: String,
        use_gpu: bool,
    },
    UnloadAsr,
    Transcribe {
        request_id: String,
        /// Base64 or path to temporary f32le PCM file to keep JSON-RPC lightweight.
        pcm_file_path: String,
        sample_rate: u32,
        offset_ms: u64,
        params: DefensiveDecodingParams,
    },
    LoadLlm {
        model_path: String,
        use_gpu: bool,
        context_size: u32,
    },
    UnloadLlm,
    TranslateBatch {
        request_id: String,
        lines: Vec<(String, String)>,
        context: Vec<ContextPair>,
        style: TranslationStyle,
        glossary: Vec<(String, String)>,
    },
    Shutdown,
}

/// Newline-delimited JSON-RPC response from `av-ai-worker`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WorkerResponse {
    Ok {
        message: String,
    },
    Transcribed {
        request_id: String,
        segments: Vec<RawAsrSegment>,
    },
    Translated {
        request_id: String,
        /// `(segment_id, Option<zh_text>)` aligned by segment ID.
        translations: Vec<(String, Option<String>)>,
    },
    Error {
        request_id: Option<String>,
        message: String,
    },
}

/// Real-time events pushed from the Rust scheduler to Flutter UI via `Stream`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SchedulerEvent {
    CoverageUpdated {
        session_id: String,
        coverage: CoverageMap,
    },
    SegmentsReady {
        session_id: String,
        chunk_index: u32,
        segments: Vec<SubtitleSegment>,
    },
    StatusMessage {
        session_id: String,
        level: String,
        message: String,
    },
    AutoExported {
        session_id: String,
        srt_path: String,
    },
}
