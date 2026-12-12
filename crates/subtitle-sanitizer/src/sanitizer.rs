use av_core_types::{RawAsrSegment, SubtitleSegment};
use tracing::debug;

use crate::hallucinations;

/// Configuration controlling WhisperJAV-inspired Japanese subtitle post-processing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SanitizerConfig {
    /// Drop or fold pure non-verbal vocalizations (`ああああ`, `はぁはぁはぁ`).
    pub fold_non_verbal: bool,
    /// Hard ceiling on a single subtitle cue's duration in milliseconds.
    pub max_segment_duration_ms: u64,
    /// Minimum readable cue duration in milliseconds.
    pub min_segment_duration_ms: u64,
    /// Whisper compression ratio ceiling above which segments are dropped as repetition loops.
    pub max_compression_ratio: f32,
    /// Drop segments whose `no_speech_prob` exceeds this threshold.
    pub max_no_speech_prob: f32,
    /// Drop segments whose `avg_logprob` falls below this threshold.
    pub min_avg_logprob: f32,
    /// Character threshold (excluding whitespace/punctuation) at or below which stricter
    /// short-cue confidence thresholds apply.
    pub short_cue_max_chars: usize,
    /// Minimum `avg_logprob` required for short cues (`<= short_cue_max_chars`).
    pub short_cue_min_avg_logprob: f32,
    /// Maximum `no_speech_prob` allowed for short cues (`<= short_cue_max_chars`).
    pub short_cue_max_no_speech_prob: f32,
}

impl Default for SanitizerConfig {
    fn default() -> Self {
        Self {
            fold_non_verbal: true,
            max_segment_duration_ms: 10_000,
            min_segment_duration_ms: 350,
            max_compression_ratio: 2.2,
            max_no_speech_prob: 0.55,
            min_avg_logprob: -0.95,
            short_cue_max_chars: 6,
            short_cue_min_avg_logprob: -0.65,
            short_cue_max_no_speech_prob: 0.40,
        }
    }
}

/// Summary metrics emitted by `SubtitleSanitizer::sanitize` for observability & testing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SanitizationReport {
    pub input_count: usize,
    pub removed_hallucinations: usize,
    pub collapsed_repetitions: usize,
    pub clamped_timestamps: usize,
    pub removed_out_of_bounds: usize,
    pub output_count: usize,
}

/// Post-processes raw Whisper ASR segments into clean, deduplicated, non-overlapping
/// `SubtitleSegment`s ready for translation and rendering.
#[derive(Debug, Clone)]
pub struct SubtitleSanitizer {
    config: SanitizerConfig,
}

impl Default for SubtitleSanitizer {
    fn default() -> Self {
        Self::new(SanitizerConfig::default())
    }
}

impl SubtitleSanitizer {
    pub fn new(config: SanitizerConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &SanitizerConfig {
        &self.config
    }

    /// Sanitizes raw ASR segments belonging to a chunk with logical boundaries
    /// `[logical_start_ms, logical_end_ms]`:
    /// 1. Drops cues whose midpoint falls outside `[logical_start_ms, logical_end_ms)` to
    ///    deduplicate overlap regions between adjacent chunks.
    /// 2. Drops hallucinations and excessive compression-ratio decoding loops.
    /// 3. Collapses repeated phrases and non-verbal vocalizations (NVVs).
    /// 4. Clamps abnormally long durations based on Japanese character count and eliminates
    ///    overlapping consecutive timestamps.
    pub fn sanitize(
        &self,
        chunk_index: u32,
        raw: &[RawAsrSegment],
        logical_start_ms: u64,
        logical_end_ms: u64,
    ) -> (Vec<SubtitleSegment>, SanitizationReport) {
        let mut report = SanitizationReport {
            input_count: raw.len(),
            ..Default::default()
        };

        let mut segments: Vec<SubtitleSegment> = Vec::with_capacity(raw.len());

        for seg in raw {
            let start_ms = seg.start_ms;
            let mut end_ms = seg.end_ms.max(seg.start_ms);

            // 1. Midpoint bounds check for overlap deduplication.
            let midpoint = start_ms + (end_ms - start_ms) / 2;
            if midpoint < logical_start_ms || midpoint >= logical_end_ms {
                report.removed_out_of_bounds += 1;
                continue;
            }

            // 2. Compression ratio guardrail, confidence gating & hallucination removal.
            if seg.compression_ratio.is_finite()
                && seg.compression_ratio > self.config.max_compression_ratio
            {
                report.removed_hallucinations += 1;
                continue;
            }

            let has_confidence = has_real_confidence(seg.avg_logprob, seg.no_speech_prob);
            if has_confidence
                && ((seg.no_speech_prob.is_finite()
                    && seg.no_speech_prob > self.config.max_no_speech_prob)
                    || (seg.avg_logprob.is_finite()
                        && seg.avg_logprob < self.config.min_avg_logprob))
            {
                report.removed_hallucinations += 1;
                continue;
            }

            if hallucinations::is_hallucination(&seg.text) {
                report.removed_hallucinations += 1;
                continue;
            }

            let cleaned = hallucinations::strip_stray_annotations(&seg.text);
            if cleaned.is_empty() || hallucinations::is_hallucination(&cleaned) {
                report.removed_hallucinations += 1;
                continue;
            }

            if has_confidence {
                let char_count = lexical_char_count(&cleaned);
                if char_count <= self.config.short_cue_max_chars
                    && ((seg.avg_logprob.is_finite()
                        && seg.avg_logprob < self.config.short_cue_min_avg_logprob)
                        || (seg.no_speech_prob.is_finite()
                            && seg.no_speech_prob > self.config.short_cue_max_no_speech_prob))
                {
                    report.removed_hallucinations += 1;
                    continue;
                }

                if hallucinations::is_suspicious_spectral_mimicry(
                    &cleaned,
                    seg.avg_logprob,
                    seg.no_speech_prob,
                ) {
                    report.removed_hallucinations += 1;
                    continue;
                }
            }

            // 3. Repetition & NVV collapsing.
            let (collapsed_opt, was_collapsed) =
                hallucinations::collapse_repetitions(&cleaned, self.config.fold_non_verbal);
            if was_collapsed {
                report.collapsed_repetitions += 1;
            }
            let Some(final_text) = collapsed_opt else {
                continue;
            };

            // 4. Character-count-aware duration clamping.
            let max_allowed_ms = self.max_duration_for_text(&final_text);
            let duration_ms = end_ms.saturating_sub(start_ms);
            if duration_ms > max_allowed_ms {
                end_ms = start_ms.saturating_add(max_allowed_ms);
                report.clamped_timestamps += 1;
            } else if duration_ms < self.config.min_segment_duration_ms {
                end_ms = start_ms.saturating_add(self.config.min_segment_duration_ms);
                report.clamped_timestamps += 1;
            }

            segments.push(SubtitleSegment::new_transcribed(
                chunk_index,
                start_ms,
                end_ms,
                final_text,
                seg.avg_logprob,
                seg.no_speech_prob,
            ));
        }

        // 5. Sort chronologically, collapse cross-segment repetition/alternating loops,
        //    and prevent overlapping consecutive cues.
        segments.sort_by_key(|s| (s.start_ms, s.end_ms));

        segments = self.collapse_cross_segment_repetitions(segments, &mut report);
        segments = collapse_alternating_loops(segments, &mut report);

        for i in 1..segments.len() {
            let prev_start = segments[i - 1].start_ms;
            let prev_end = segments[i - 1].end_ms;
            let curr_start = segments[i].start_ms;

            if prev_end > curr_start {
                if curr_start > prev_start {
                    segments[i - 1].end_ms = curr_start;
                } else {
                    // Identical start timestamp: push current cue to start right after previous.
                    segments[i].start_ms = prev_end;
                    if segments[i].end_ms < segments[i].start_ms {
                        segments[i].end_ms = segments[i].start_ms;
                    }
                }
                report.clamped_timestamps += 1;
            }
        }

        report.output_count = segments.len();

        debug!(
            chunk_index,
            input = report.input_count,
            output = report.output_count,
            hallucinations = report.removed_hallucinations,
            repetitions = report.collapsed_repetitions,
            clamped = report.clamped_timestamps,
            out_of_bounds = report.removed_out_of_bounds,
            "Sanitized chunk ASR segments"
        );

        (segments, report)
    }

    /// Collapses consecutive near-duplicate runs (3+ cue hallucination loops and tight 2-cue
    /// short duplicates) across chronologically sorted segments.
    fn collapse_cross_segment_repetitions(
        &self,
        segments: Vec<SubtitleSegment>,
        report: &mut SanitizationReport,
    ) -> Vec<SubtitleSegment> {
        if segments.len() < 2 {
            return segments;
        }

        let norms: Vec<String> = segments
            .iter()
            .map(|s| hallucinations::normalize_for_dedup(&s.ja_text))
            .collect();

        let mut deduped: Vec<SubtitleSegment> = Vec::with_capacity(segments.len());
        let mut i = 0usize;

        while i < segments.len() {
            let mut run_end = i + 1;
            while run_end < segments.len() {
                let gap_ms = segments[run_end]
                    .start_ms
                    .saturating_sub(segments[run_end - 1].end_ms);
                if gap_ms <= 5_000 && are_near_duplicate(&norms[i], &norms[run_end]) {
                    run_end += 1;
                } else {
                    break;
                }
            }

            let run_len = run_end - i;
            if run_len >= 3 {
                let best_idx = (i..run_end)
                    .max_by(|&a, &b| {
                        let sa = &segments[a];
                        let sb = &segments[b];
                        sa.avg_logprob
                            .total_cmp(&sb.avg_logprob)
                            .then_with(|| sb.no_speech_prob.total_cmp(&sa.no_speech_prob))
                            .then_with(|| b.cmp(&a))
                    })
                    .unwrap_or(i);

                let best = &segments[best_idx];
                let strong_or_synthetic = !has_real_confidence(best.avg_logprob, best.no_speech_prob)
                    || (best.avg_logprob >= -0.50 && best.no_speech_prob <= 0.25);
                if strong_or_synthetic {
                    deduped.push(best.clone());
                }
                report.collapsed_repetitions += 1;
            } else if run_len == 2 {
                let first = &segments[i];
                let second = &segments[i + 1];
                let gap_ms = second.start_ms.saturating_sub(first.end_ms);
                let norm_len = norms[i].chars().count().max(norms[i + 1].chars().count());

                if gap_ms <= 2_500 && norm_len <= 10 {
                    let pick_second = second.avg_logprob > first.avg_logprob
                        || (second.avg_logprob == first.avg_logprob
                            && second.no_speech_prob < first.no_speech_prob);
                    let mut kept = if pick_second {
                        second.clone()
                    } else {
                        first.clone()
                    };
                    let max_end = kept
                        .start_ms
                        .saturating_add(self.max_duration_for_text(&kept.ja_text));
                    kept.end_ms = kept.end_ms.max(second.end_ms).min(max_end);
                    deduped.push(kept);
                    report.collapsed_repetitions += 1;
                } else {
                    deduped.push(first.clone());
                    deduped.push(second.clone());
                }
            } else {
                deduped.push(segments[i].clone());
            }

            i = run_end;
        }

        deduped
    }

    /// Computes a sensible maximum cue duration based on Japanese lexical character count.
    ///
    /// Example: a 4-character utterance (`おはよう`) gets `1500 + 4 * 450 = 3300 ms` rather
    /// than stretching over 15 seconds of silence.
    fn max_duration_for_text(&self, text: &str) -> u64 {
        let char_count = lexical_char_count(text) as u64;

        let estimated_max = 1_500u64.saturating_add(char_count.saturating_mul(450));
        estimated_max
            .min(self.config.max_segment_duration_ms)
            .max(self.config.min_segment_duration_ms)
    }
}

fn has_real_confidence(avg_logprob: f32, no_speech_prob: f32) -> bool {
    (avg_logprob.is_finite() && avg_logprob < 0.0)
        || (no_speech_prob.is_finite() && no_speech_prob > 0.0)
}

fn lexical_char_count(text: &str) -> usize {
    text.chars()
        .filter(|c| !c.is_whitespace() && !is_punct(*c))
        .count()
}

fn are_near_duplicate(a_norm: &str, b_norm: &str) -> bool {
    if a_norm.is_empty() || b_norm.is_empty() {
        return false;
    }
    if a_norm == b_norm {
        return true;
    }
    let a_len = a_norm.chars().count();
    let b_len = b_norm.chars().count();
    let (shorter, shorter_len, longer, longer_len) = if a_len <= b_len {
        (a_norm, a_len, b_norm, b_len)
    } else {
        (b_norm, b_len, a_norm, a_len)
    };
    shorter_len >= 2 && shorter_len * 10 >= longer_len * 7 && longer.contains(shorter)
}

/// Detects alternating 2-phrase loops (`A, B, A, B, A, ...` with >= 5 cues within <= 4s gaps)
/// and keeps at most the first `A, B` pair.
fn collapse_alternating_loops(
    segments: Vec<SubtitleSegment>,
    report: &mut SanitizationReport,
) -> Vec<SubtitleSegment> {
    if segments.len() < 5 {
        return segments;
    }

    let norms: Vec<String> = segments
        .iter()
        .map(|s| hallucinations::normalize_for_dedup(&s.ja_text))
        .collect();

    let mut out: Vec<SubtitleSegment> = Vec::with_capacity(segments.len());
    let mut i = 0usize;

    while i < segments.len() {
        if i + 4 < segments.len()
            && !norms[i].is_empty()
            && !norms[i + 1].is_empty()
            && !are_near_duplicate(&norms[i], &norms[i + 1])
            && segments[i + 1].start_ms.saturating_sub(segments[i].end_ms) <= 4_000
        {
            let a_norm = &norms[i];
            let b_norm = &norms[i + 1];
            let mut end = i + 2;

            while end < segments.len() {
                let gap_ms = segments[end]
                    .start_ms
                    .saturating_sub(segments[end - 1].end_ms);
                if gap_ms > 4_000 {
                    break;
                }
                let expected = if (end - i) % 2 == 0 { a_norm } else { b_norm };
                if are_near_duplicate(&norms[end], expected) {
                    end += 1;
                } else {
                    break;
                }
            }

            if end - i >= 5 {
                out.push(segments[i].clone());
                out.push(segments[i + 1].clone());
                report.collapsed_repetitions += 1;
                i = end;
                continue;
            }
        }

        out.push(segments[i].clone());
        i += 1;
    }

    out
}

fn is_punct(c: char) -> bool {
    matches!(
        c,
        '。' | '、'
            | '！'
            | '？'
            | '!'
            | '?'
            | '.'
            | ','
            | '…'
            | '・'
            | '「'
            | '」'
            | '『'
            | '』'
            | '('
            | ')'
            | '（'
            | '）'
            | '-'
            | 'ー'
            | '~'
            | '〜'
    )
}
