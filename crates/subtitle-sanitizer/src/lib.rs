pub mod ass;
pub mod hallucinations;
pub mod sanitizer;
pub mod srt;

pub use ass::{export_ass, format_ass_timestamp};
pub use hallucinations::{is_suspicious_spectral_mimicry, normalize_for_dedup};
pub use sanitizer::*;
pub use srt::{export_srt, format_srt_timestamp, parse_srt, parse_srt_timestamp};

#[cfg(test)]
mod tests {
    use super::*;
    use av_core_types::{BilingualLayout, RawAsrSegment, SubtitleSegment, SubtitleStatus};

    fn raw_seg(start_ms: u64, end_ms: u64, text: &str, compression_ratio: f32) -> RawAsrSegment {
        RawAsrSegment {
            start_ms,
            end_ms,
            text: text.to_string(),
            avg_logprob: -0.35,
            no_speech_prob: 0.10,
            compression_ratio,
        }
    }

    #[test]
    fn test_hallucination_removal_japanese_and_english() {
        let sanitizer = SubtitleSanitizer::new(SanitizerConfig::default());
        let raw = vec![
            raw_seg(1_000, 3_000, "ご視聴ありがとうございました。", 1.2),
            raw_seg(3_500, 5_000, "チャンネル登録と高評価お願いします！", 1.3),
            raw_seg(5_500, 7_000, "[音楽]", 1.0),
            raw_seg(7_500, 9_000, "♪ (拍手) ♪", 1.0),
            raw_seg(9_500, 11_000, "MBCニュース", 1.1),
            raw_seg(11_500, 13_000, "Thank you for watching!", 1.1),
            raw_seg(13_500, 15_000, "Subtitles by Amara.org", 1.1),
            raw_seg(15_500, 17_000, "https://example.jp/video", 1.1),
            raw_seg(17_500, 19_000, "おやすみなさい。", 1.1),
            raw_seg(19_500, 22_000, "今日はいい天気ですね。", 1.2),
            raw_seg(22_500, 25_000, "繰り返しループテスト", 3.1), // exceeds max_compression_ratio
        ];

        let (clean, report) = sanitizer.sanitize(0, &raw, 0, 45_000);
        assert_eq!(report.input_count, 11);
        assert_eq!(report.removed_hallucinations, 10);
        assert_eq!(report.output_count, 1);
        assert_eq!(clean.len(), 1);
        assert_eq!(clean[0].ja_text, "今日はいい天気ですね。");
    }

    #[test]
    fn test_nvv_and_repetition_collapsing() {
        // With fold_non_verbal = true: pure NVVs are dropped, repeated interjections/phrases collapsed.
        let sanitizer_fold = SubtitleSanitizer::new(SanitizerConfig {
            fold_non_verbal: true,
            ..Default::default()
        });

        let raw = vec![
            raw_seg(1_000, 3_000, "ああああああ", 1.5),
            raw_seg(4_000, 6_000, "はぁはぁはぁ", 1.5),
            raw_seg(7_000, 9_000, "うん、うん、うん、うん", 1.5),
            raw_seg(10_000, 12_500, "待って、待って、待って、待って", 1.5),
            raw_seg(13_000, 15_000, "うん", 1.0),
        ];

        let (folded, report_fold) = sanitizer_fold.sanitize(0, &raw, 0, 45_000);
        assert_eq!(report_fold.collapsed_repetitions, 4);
        assert_eq!(folded.len(), 3);
        assert_eq!(folded[0].ja_text, "うん");
        assert_eq!(folded[1].ja_text, "待って、待って");
        assert_eq!(folded[2].ja_text, "うん");

        // With fold_non_verbal = false: pure NVVs are collapsed rather than dropped.
        let sanitizer_keep = SubtitleSanitizer::new(SanitizerConfig {
            fold_non_verbal: false,
            ..Default::default()
        });
        let (kept, report_keep) = sanitizer_keep.sanitize(0, &raw[..3], 0, 45_000);
        assert_eq!(report_keep.collapsed_repetitions, 3);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0].ja_text, "ああ…");
        assert_eq!(kept[1].ja_text, "はぁ…");
        assert_eq!(kept[2].ja_text, "うん、うん");
    }

    #[test]
    fn test_timestamp_clamping_and_non_overlapping_cues() {
        let sanitizer = SubtitleSanitizer::new(SanitizerConfig::default());
        let raw = vec![
            // Short 4-char line stretched across 15s -> must clamp well below 10s (3.3s).
            raw_seg(1_000, 16_000, "おはよう", 1.1),
            // Overlapping cue starting at 3_000ms while previous clamped end is 4_300ms.
            raw_seg(3_000, 3_100, "元気？", 1.1), // also shorter than 350ms -> extended to 350ms
        ];

        let (clean, report) = sanitizer.sanitize(1, &raw, 0, 45_000);
        assert_eq!(clean.len(), 2);
        assert!(report.clamped_timestamps >= 3);
        assert_eq!(clean[0].start_ms, 1_000);
        assert_eq!(clean[0].end_ms, 3_000); // clamped to next cue start, no overlap!
        assert_eq!(clean[1].start_ms, 3_000);
        assert_eq!(clean[1].end_ms, 3_350);
    }

    #[test]
    fn test_overlap_region_deduplication() {
        let sanitizer = SubtitleSanitizer::new(SanitizerConfig::default());
        // Chunk 1 logical window is [45_000, 90_000], extracted with 1.5s overlap [43_500, 91_500].
        let raw = vec![
            raw_seg(43_800, 45_200, "前のチャンクのセリフ", 1.1), // midpoint 44_500 < 45_000 -> drop
            raw_seg(44_800, 46_200, "このチャンクの最初のセリフ", 1.1), // midpoint 45_500 -> keep
            raw_seg(89_000, 91_200, "次のチャンクのセリフ", 1.1), // midpoint 90_100 >= 90_000 -> drop
        ];

        let (clean, report) = sanitizer.sanitize(1, &raw, 45_000, 90_000);
        assert_eq!(report.removed_out_of_bounds, 2);
        assert_eq!(clean.len(), 1);
        assert_eq!(clean[0].ja_text, "このチャンクの最初のセリフ");
    }

    #[test]
    fn test_srt_and_ass_export_and_srt_roundtrip() {
        let segs = vec![
            SubtitleSegment {
                id: "seg-1".to_string(),
                chunk_index: 0,
                start_ms: 1_250,
                end_ms: 3_750,
                ja_text: "こんにちは、元気ですか？".to_string(),
                zh_text: Some("你好，最近好吗？".to_string()),
                avg_logprob: -0.2,
                no_speech_prob: 0.05,
                status: SubtitleStatus::Translated,
            },
            SubtitleSegment {
                id: "seg-2".to_string(),
                chunk_index: 0,
                start_ms: 4_000,
                end_ms: 6_500,
                ja_text: "とても元気です。".to_string(),
                zh_text: Some("我很好。".to_string()),
                avg_logprob: -0.25,
                no_speech_prob: 0.04,
                status: SubtitleStatus::Translated,
            },
        ];

        // Export SRT with +500ms offset in ZhTopJaBottom layout and parse back.
        let srt = export_srt(&segs, BilingualLayout::ZhTopJaBottom, 500);
        assert!(srt.contains("00:00:01,750 --> 00:00:04,250"));
        assert!(srt.contains("你好，最近好吗？\nこんにちは、元気ですか？"));

        let parsed = parse_srt(&srt).expect("SRT roundtrip should parse");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].start_ms, 1_750);
        assert_eq!(parsed[0].end_ms, 4_250);
        assert_eq!(parsed[0].ja_text, "こんにちは、元気ですか？");
        assert_eq!(parsed[0].zh_text.as_deref(), Some("你好，最近好吗？"));
        assert_eq!(parsed[0].status, SubtitleStatus::Translated);

        // Also test JaTopZhBottom roundtrip.
        let srt_ja_top = export_srt(&segs, BilingualLayout::JaTopZhBottom, -250);
        let parsed_ja_top = parse_srt(&srt_ja_top).expect("JaTopZhBottom SRT should parse");
        assert_eq!(parsed_ja_top[0].start_ms, 1_000);
        assert_eq!(parsed_ja_top[0].ja_text, "こんにちは、元気ですか？");
        assert_eq!(parsed_ja_top[0].zh_text.as_deref(), Some("你好，最近好吗？"));

        // Export ASS and verify styles & dialogue events.
        let ass = export_ass(&segs, BilingualLayout::ZhTopJaBottom, 0);
        assert!(ass.contains("[V4+ Styles]"));
        assert!(ass.contains("Style: ZhMain,"));
        assert!(ass.contains("Style: JaSub,"));
        assert!(ass.contains("Dialogue: 0,0:00:01.25,0:00:03.75,ZhMain,,0,0,0,,你好，最近好吗？"));
        assert!(ass.contains("Dialogue: 0,0:00:01.25,0:00:03.75,JaSub,,0,0,0,,こんにちは、元気ですか？"));
    }

    #[test]
    fn test_zh_only_export_skips_untranslated_segments() {
        let segs = vec![
            SubtitleSegment {
                id: "seg-1".to_string(),
                chunk_index: 0,
                start_ms: 1_000,
                end_ms: 3_000,
                ja_text: "こんにちは、元気ですか？".to_string(),
                zh_text: Some("你好，最近好吗？".to_string()),
                avg_logprob: -0.2,
                no_speech_prob: 0.05,
                status: SubtitleStatus::Translated,
            },
            SubtitleSegment {
                id: "seg-2".to_string(),
                chunk_index: 0,
                start_ms: 3_500,
                end_ms: 5_000,
                ja_text: "未翻訳の日本語です。".to_string(),
                zh_text: None,
                avg_logprob: -0.25,
                no_speech_prob: 0.04,
                status: SubtitleStatus::Transcribed,
            },
            SubtitleSegment {
                id: "seg-3".to_string(),
                chunk_index: 0,
                start_ms: 5_500,
                end_ms: 7_000,
                ja_text: "空白だけの翻訳です。".to_string(),
                zh_text: Some("   ".to_string()),
                avg_logprob: -0.25,
                no_speech_prob: 0.04,
                status: SubtitleStatus::FallbackRaw,
            },
            SubtitleSegment {
                id: "seg-4".to_string(),
                chunk_index: 0,
                start_ms: 7_500,
                end_ms: 9_000,
                ja_text: "とても元気です。".to_string(),
                zh_text: Some("我很好。".to_string()),
                avg_logprob: -0.2,
                no_speech_prob: 0.04,
                status: SubtitleStatus::Translated,
            },
        ];

        // SRT in ZhOnly mode must strictly skip untranslated cues and re-index contiguously.
        let srt = export_srt(&segs, BilingualLayout::ZhOnly, 0);
        assert!(srt.contains("1\n00:00:01,000 --> 00:00:03,000\n你好，最近好吗？\n"));
        assert!(srt.contains("2\n00:00:07,500 --> 00:00:09,000\n我很好。\n"));
        assert!(!srt.contains("3\n"));
        assert!(!srt.contains("こんにちは"));
        assert!(!srt.contains("未翻訳の日本語です。"));
        assert!(!srt.contains("空白だけの翻訳です。"));
        assert!(!srt.contains("とても元気です。"));

        // ASS in ZhOnly mode must strictly skip untranslated cues and never emit Japanese text.
        let ass = export_ass(&segs, BilingualLayout::ZhOnly, 0);
        let dialogue_lines: Vec<&str> = ass
            .lines()
            .filter(|l| l.starts_with("Dialogue:"))
            .collect();
        assert_eq!(dialogue_lines.len(), 2);
        assert!(dialogue_lines[0].ends_with(",,你好，最近好吗？"));
        assert!(dialogue_lines[1].ends_with(",,我很好。"));
        assert!(!ass.contains("未翻訳の日本語です。"));
        assert!(!ass.contains("空白だけの翻訳です。"));
        assert!(!ass.contains("こんにちは"));
        assert!(!ass.contains("とても元気です。"));
    }

    fn raw_seg_conf(
        start_ms: u64,
        end_ms: u64,
        text: &str,
        avg_logprob: f32,
        no_speech_prob: f32,
    ) -> RawAsrSegment {
        RawAsrSegment {
            start_ms,
            end_ms,
            text: text.to_string(),
            avg_logprob,
            no_speech_prob,
            compression_ratio: 1.1,
        }
    }

    #[test]
    fn test_spectral_mimicry_filters_low_confidence_onaka_itai_but_keeps_clear_sentence() {
        let sanitizer = SubtitleSanitizer::new(SanitizerConfig::default());

        // Verify normalize_for_dedup consistency across punctuation & prolonged/glottal markers.
        assert_eq!(normalize_for_dedup("痛い！"), "痛い");
        assert_eq!(normalize_for_dedup("痛い、"), "痛い");
        assert_eq!(normalize_for_dedup("いたーい…"), "いたい");
        assert_eq!(normalize_for_dedup("あっ、痛い！"), "あ痛い");

        let raw = vec![
            // Borderline spectral mimicry hallucinations on breaths/groans -> dropped
            raw_seg_conf(1_000, 2_200, "お腹痛い。", -0.58, 0.20),
            raw_seg_conf(3_000, 4_200, "痛い！", -0.35, 0.36),
            raw_seg_conf(5_000, 6_200, "いたーい…", -0.55, 0.18),
            raw_seg_conf(7_000, 8_200, "ごめんなさい。", -0.56, 0.20),
            // Real clear high-confidence short cue -> kept
            raw_seg_conf(9_000, 10_200, "痛い", -0.15, 0.02),
            // Real full sentence with borderline confidence -> kept
            raw_seg_conf(11_000, 14_000, "お腹が痛いので病院に行きます", -0.60, 0.35),
            // Elongated NVV variants -> folded/dropped
            raw_seg_conf(15_000, 16_500, "はぁー", -0.20, 0.05),
            raw_seg_conf(17_000, 18_500, "あー、うー", -0.20, 0.05),
        ];

        let (clean, report) = sanitizer.sanitize(0, &raw, 0, 30_000);
        assert_eq!(report.removed_hallucinations, 4);
        assert_eq!(clean.len(), 2);
        assert_eq!(clean[0].ja_text, "痛い");
        assert_eq!(clean[1].ja_text, "お腹が痛いので病院に行きます");
    }

    #[test]
    fn test_confidence_gating_drops_high_no_speech_and_low_logprob() {
        let sanitizer = SubtitleSanitizer::new(SanitizerConfig::default());
        let raw = vec![
            // Exceeds max_no_speech_prob (0.55) -> dropped
            raw_seg_conf(1_000, 3_000, "今日はいい天気ですね。", -0.25, 0.62),
            // Below min_avg_logprob (-0.95) -> dropped
            raw_seg_conf(3_500, 5_500, "明日は雨が降るらしいよ。", -1.10, 0.10),
            // Short cue (<= 6 lexical chars) below short_cue_min_avg_logprob (-0.65) -> dropped
            raw_seg_conf(6_000, 7_200, "ねむいな", -0.72, 0.15),
            // Short cue above short_cue_max_no_speech_prob (0.40) -> dropped
            raw_seg_conf(7_500, 8_700, "すごいね", -0.35, 0.45),
            // Synthetic 0.0 / 0.0 confidence -> preserved for backward compatibility
            raw_seg_conf(9_000, 10_500, "テスト", 0.0, 0.0),
            // Long cue with moderate confidence (-0.80, 0.45) -> passes global gate & kept
            raw_seg_conf(11_000, 14_000, "これは普通に聞こえる長いセリフです。", -0.80, 0.45),
        ];

        let (clean, report) = sanitizer.sanitize(0, &raw, 0, 20_000);
        assert_eq!(report.removed_hallucinations, 4);
        assert_eq!(clean.len(), 2);
        assert_eq!(clean[0].ja_text, "テスト");
        assert_eq!(clean[1].ja_text, "これは普通に聞こえる長いセリフです。");
    }

    #[test]
    fn test_cross_segment_repetition_loop_collapses_or_drops() {
        let sanitizer = SubtitleSanitizer::new(SanitizerConfig::default());
        let raw = vec![
            // Low-confidence 4-cue loop (passes per-cue short gate, but best cue is < -0.50) -> drop ENTIRE loop!
            raw_seg_conf(1_000, 2_000, "すごいね", -0.58, 0.20),
            raw_seg_conf(2_500, 3_500, "すごいね！", -0.60, 0.22),
            raw_seg_conf(4_000, 5_000, "すごいね…", -0.55, 0.18),
            raw_seg_conf(5_500, 6_500, "すごいね。", -0.62, 0.25),
            // High-confidence 3-cue loop (best cue has -0.18 / 0.04) -> keep ONLY that 1 cue!
            raw_seg_conf(8_000, 9_000, "待ってよ", -0.40, 0.10),
            raw_seg_conf(9_500, 10_500, "待ってよ！", -0.18, 0.04),
            raw_seg_conf(11_000, 12_000, "待ってよ…", -0.35, 0.08),
            // Tight 2-cue short duplicate (gap 500ms <= 2500ms, <= 10 chars) -> keep higher-conf & extend end_ms
            raw_seg_conf(14_000, 15_000, "やめろ", -0.22, 0.05),
            raw_seg_conf(15_500, 16_500, "やめろ！", -0.40, 0.10),
        ];

        let (clean, report) = sanitizer.sanitize(0, &raw, 0, 25_000);
        assert_eq!(report.collapsed_repetitions, 3);
        assert_eq!(clean.len(), 2);
        assert_eq!(clean[0].ja_text, "待ってよ！");
        assert_eq!(clean[0].start_ms, 9_500);
        assert_eq!(clean[1].ja_text, "やめろ");
        assert_eq!(clean[1].start_ms, 14_000);
        assert_eq!(clean[1].end_ms, 16_500);
    }

    #[test]
    fn test_alternating_abab_loop_is_collapsed() {
        let sanitizer = SubtitleSanitizer::new(SanitizerConfig::default());
        let raw = vec![
            raw_seg_conf(1_000, 2_000, "やめて", -0.25, 0.05),
            raw_seg_conf(2_400, 3_400, "どうしたの", -0.25, 0.05),
            raw_seg_conf(3_800, 4_800, "やめて！", -0.30, 0.08),
            raw_seg_conf(5_200, 6_200, "どうしたの？", -0.30, 0.08),
            raw_seg_conf(6_600, 7_600, "やめて…", -0.32, 0.09),
            raw_seg_conf(8_000, 9_000, "どうしたの", -0.35, 0.10),
            raw_seg_conf(10_000, 12_000, "もう大丈夫だから落ち着いて。", -0.20, 0.04),
        ];

        let (clean, report) = sanitizer.sanitize(0, &raw, 0, 20_000);
        assert_eq!(report.collapsed_repetitions, 1);
        assert_eq!(clean.len(), 3);
        assert_eq!(clean[0].ja_text, "やめて");
        assert_eq!(clean[1].ja_text, "どうしたの");
        assert_eq!(clean[2].ja_text, "もう大丈夫だから落ち着いて。");
    }
}
