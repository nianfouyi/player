use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Fast content fingerprint (`file_size + head_64kb + tail_64kb` SHA-256 hex)
/// so cached subtitles remain linked even if the video is renamed or moved.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MediaFingerprint(pub String);

impl MediaFingerprint {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Raw segment returned directly by the ASR engine before sanitization/translation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawAsrSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub avg_logprob: f32,
    pub no_speech_prob: f32,
    pub compression_ratio: f32,
}

/// Lifecycle state of a subtitle cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleStatus {
    /// ASR finished and sanitized; waiting for translation.
    Transcribed,
    /// Both Japanese and Chinese are ready.
    Translated,
    /// Manually edited by user in the transcript sidebar.
    Edited,
    /// Translation failed after retry; displaying raw Japanese fallback.
    FallbackRaw,
}

/// Canonical bilingual subtitle cue shared across Rust cache, scheduler, and Flutter UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleSegment {
    pub id: String,
    pub chunk_index: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub ja_text: String,
    pub zh_text: Option<String>,
    pub avg_logprob: f32,
    pub no_speech_prob: f32,
    pub status: SubtitleStatus,
}

impl SubtitleSegment {
    pub fn new_transcribed(
        chunk_index: u32,
        start_ms: u64,
        end_ms: u64,
        ja_text: String,
        avg_logprob: f32,
        no_speech_prob: f32,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            chunk_index,
            start_ms,
            end_ms,
            ja_text,
            zh_text: None,
            avg_logprob,
            no_speech_prob,
            status: SubtitleStatus::Transcribed,
        }
    }

    /// Indicates low ASR confidence so the UI can subtly highlight cues for user review.
    pub fn is_low_confidence(&self) -> bool {
        self.avg_logprob < -0.75 || self.no_speech_prob > 0.55
    }
}

/// Previous translated cue pair passed as read-only sliding context to local LLM translation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextPair {
    pub ja: String,
    pub zh: String,
}

/// Multi-layer contextual information for Japanese -> Chinese subtitle translation:
/// - `history`: up to 5 recent translated `(ja, zh)` cue pairs (short-term sliding context)
/// - `lookahead_ja`: 1..=2 upcoming raw Japanese lines (read-only SOV syntax lookahead)
/// - `scene_memo`: concise rolling character/relationship/scene summary (long-term memory)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TranslationContext {
    pub history: Vec<ContextPair>,
    pub lookahead_ja: Vec<String>,
    pub scene_memo: Option<String>,
}

/// Processing status of a single logical time chunk in the Seek-First scheduler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageState {
    Pending,
    Processing,
    Ready,
    /// VAD determined no valid Japanese dialogue exists in this chunk.
    NoSpeech,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkCoverage {
    pub chunk_index: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub state: CoverageState,
}

/// Drives the 3px subtitle readiness bar rendered above the Flutter playback slider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageMap {
    pub duration_ms: u64,
    pub chunk_duration_ms: u64,
    pub chunks: Vec<ChunkCoverage>,
}

impl CoverageMap {
    pub fn new(duration_ms: u64, chunk_duration_ms: u64) -> Self {
        let step = chunk_duration_ms.max(5_000);
        let mut chunks = Vec::new();
        let mut idx: u32 = 0;
        let mut start = 0u64;
        while start < duration_ms {
            let end = (start + step).min(duration_ms);
            chunks.push(ChunkCoverage {
                chunk_index: idx,
                start_ms: start,
                end_ms: end,
                state: CoverageState::Pending,
            });
            idx += 1;
            start = end;
        }
        Self {
            duration_ms,
            chunk_duration_ms: step,
            chunks,
        }
    }

    pub fn chunk_index_for_ms(&self, position_ms: u64) -> Option<u32> {
        if self.chunks.is_empty() {
            return None;
        }
        if let Some(chunk) = self
            .chunks
            .iter()
            .find(|c| position_ms >= c.start_ms && position_ms < c.end_ms)
        {
            return Some(chunk.chunk_index);
        }
        if position_ms < self.chunks[0].start_ms {
            Some(self.chunks[0].chunk_index)
        } else {
            self.chunks.last().map(|c| c.chunk_index)
        }
    }

    pub fn completion_ratio(&self) -> f32 {
        if self.chunks.is_empty() {
            return 1.0;
        }
        let done = self
            .chunks
            .iter()
            .filter(|c| matches!(c.state, CoverageState::Ready | CoverageState::NoSpeech))
            .count();
        done as f32 / self.chunks.len() as f32
    }
}

/// Metadata for an opened video session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSessionInfo {
    pub session_id: String,
    pub file_path: String,
    pub file_name: String,
    pub fingerprint: MediaFingerprint,
    pub duration_ms: u64,
    pub existing_subtitle_path: Option<String>,
    pub cached_segment_count: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_index_for_ms_handles_variable_width_chunks() {
        let mut map = CoverageMap::new(54_000, 18_000);
        // Simulate silence-aware snapping: chunk 0 extended to 20_800ms, chunk 1 starts at 20_800ms.
        map.chunks[0].end_ms = 20_800;
        map.chunks[1].start_ms = 20_800;
        map.chunks[1].end_ms = 34_200;
        map.chunks[2].start_ms = 34_200;

        assert_eq!(map.chunk_index_for_ms(0), Some(0));
        assert_eq!(map.chunk_index_for_ms(19_500), Some(0));
        assert_eq!(map.chunk_index_for_ms(20_799), Some(0));
        assert_eq!(map.chunk_index_for_ms(20_800), Some(1));
        assert_eq!(map.chunk_index_for_ms(34_199), Some(1));
        assert_eq!(map.chunk_index_for_ms(34_200), Some(2));
        assert_eq!(map.chunk_index_for_ms(60_000), Some(2));
    }
}
