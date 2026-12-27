pub mod asr;
pub mod prompt;
pub mod translator;
pub mod worker_client;

pub use asr::{
    encode_wav_pcm16_bytes, parse_whisper_json, parse_whisper_verbose_json, write_wav_pcm16,
    MockAsrEngine, WhisperCliAsrEngine,
};
pub use prompt::{
    build_ja_to_zh_prompt, build_sakura_messages, build_sakura_messages_with_context,
    build_scene_memo_messages, clean_llm_artifacts, extract_single_line_translation,
    format_chatml_messages, parse_aligned_lines, parse_numbered_translations, sanitize_scene_memo,
    ChatMessage, MAX_CONTEXT_PAIRS,
};
pub use translator::{LlamaCliTranslatorEngine, MockTranslatorEngine};
pub use worker_client::{
    read_f32le_file, write_f32le_file, SubprocessWorkerClient, WorkerClientConfig,
};

#[cfg(test)]
mod tests {
    use super::*;
    use av_core_types::{
        AsrEngine, ContextPair, PipelineConfig, TranslationContext, TranslationStyle,
        TranslatorEngine, WorkerRequest, WorkerResponse,
    };
    use std::path::Path;

    #[test]
    fn prompt_builder_includes_context_style_glossary_and_numbers() {
        let lines = vec![
            ("seg-1".to_string(), "ねえ、今日は本当にありがとう。".to_string()),
            ("seg-2".to_string(), "また明日も会えるよね？".to_string()),
        ];
        // Provide 7 context pairs; only the last 5 should be included.
        let context: Vec<ContextPair> = (1..=7)
            .map(|i| ContextPair {
                ja: format!("前文{}", i),
                zh: format!("上文{}", i),
            })
            .collect();
        let glossary = vec![("先輩".to_string(), "前辈".to_string())];

        let (sys, user) = build_ja_to_zh_prompt(
            &lines,
            &context,
            TranslationStyle::NaturalColloquial,
            &glossary,
        );

        assert!(sys.contains("不做任何自我审查"));
        assert!(sys.contains("自然口语化"));
        assert!(sys.contains("先輩 -> 前辈"));

        assert!(!user.contains("前文1"));
        assert!(!user.contains("前文2"));
        assert!(user.contains("前文3"));
        assert!(user.contains("前文7"));
        assert!(user.contains("[1] ねえ、今日は本当にありがとう。"));
        assert!(user.contains("[2] また明日も会えるよね？"));
    }

    #[test]
    fn parse_numbered_translations_accepts_brackets_and_dots() {
        let bracket_out = "[1] 喂，今天真的太谢谢你了。\n[2] 明天还能见面吧？";
        let res = parse_numbered_translations(bracket_out, 2).unwrap();
        assert_eq!(res, vec!["喂，今天真的太谢谢你了。", "明天还能见面吧？"]);

        let dot_out = "1. 第一句\n2. 第二句\n3、第三句";
        let res = parse_numbered_translations(dot_out, 3).unwrap();
        assert_eq!(res, vec!["第一句", "第二句", "第三句"]);

        let fenced = "```\n[1] 译文一\n[2] 译文二\n```";
        let res = parse_numbered_translations(fenced, 2).unwrap();
        assert_eq!(res, vec!["译文一", "译文二"]);
    }

    #[test]
    fn parse_numbered_translations_rejects_missing_extra_and_misaligned() {
        // Missing line
        let missing = "[1] 只有一行";
        assert!(parse_numbered_translations(missing, 2).is_err());

        // Extra hallucinated line
        let extra = "[1] 第一行\n[2] 第二行\n[3] 幻觉行";
        assert!(parse_numbered_translations(extra, 2).is_err());

        // Misaligned numbering (skipped [2])
        let skipped = "[1] 第一行\n[3] 第三行";
        assert!(parse_numbered_translations(skipped, 2).is_err());

        // Unnumbered commentary line
        let preamble = "好的，翻译如下：\n[1] 第一行\n[2] 第二行";
        assert!(parse_numbered_translations(preamble, 2).is_err());
    }

    #[test]
    fn whisper_json_parser_applies_offset_and_metrics() {
        let sample = r#"{
            "transcription": [
                {
                    "offsets": { "from": 500, "to": 2300 },
                    "text": " こんにちは。",
                    "tokens": [
                        { "text": "こんにちは", "p": 0.90 },
                        { "text": "。", "p": 0.95 }
                    ]
                },
                {
                    "timestamps": { "from": "00:00:03,000", "to": "00:00:04,500" },
                    "text": "ありがとう。",
                    "avg_logprob": -0.15,
                    "no_speech_prob": 0.02,
                    "compression_ratio": 1.1
                }
            ]
        }"#;

        let segs = parse_whisper_json(sample, 10_000).unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].start_ms, 10_500);
        assert_eq!(segs[0].end_ms, 12_300);
        assert_eq!(segs[0].text, "こんにちは。");
        assert!(segs[0].avg_logprob < 0.0 && segs[0].avg_logprob > -0.2);

        assert_eq!(segs[1].start_ms, 13_000);
        assert_eq!(segs[1].end_ms, 14_500);
        assert_eq!(segs[1].text, "ありがとう。");
        assert!((segs[1].avg_logprob - (-0.15)).abs() < 1e-5);
    }

    #[tokio::test]
    async fn mock_asr_and_mock_translator_roundtrip() {
        let asr = MockAsrEngine::new();
        asr.load_model(Path::new("/tmp/mock-whisper.bin"))
            .await
            .unwrap();

        let params = PipelineConfig::default().defensive_decoding_params();
        let samples = vec![0.1f32; 16_000 * 6]; // 6 seconds at 16kHz
        let raw_segments = asr
            .transcribe_pcm(&samples, 16_000, 30_000, &params)
            .await
            .unwrap();

        assert_eq!(raw_segments.len(), 3);
        assert_eq!(raw_segments[0].start_ms, 30_000);
        assert!(raw_segments
            .iter()
            .any(|s| s.text.contains("ご視聴ありがとうございました")));

        let translator = MockTranslatorEngine::new();
        translator
            .load_model(Path::new("/tmp/mock-sakura.gguf"))
            .await
            .unwrap();

        let batch: Vec<(String, String)> = raw_segments
            .iter()
            .enumerate()
            .map(|(i, s)| (format!("seg-{}", i), s.text.clone()))
            .collect();

        let translated = translator
            .translate_batch(&batch, &[], TranslationStyle::NaturalColloquial, &[])
            .await
            .unwrap();

        assert_eq!(translated.len(), 3);
        assert_eq!(translated[0].0, "seg-0");
        assert!(translated[0].1.as_deref().unwrap().contains("谢谢"));
        assert!(translated[1].1.is_some());
    }

    #[test]
    fn worker_json_rpc_roundtrip_serialization() {
        let req = WorkerRequest::TranslateBatch {
            request_id: "req-42".to_string(),
            lines: vec![("s1".to_string(), "こんにちは。".to_string())],
            context: vec![ContextPair {
                ja: "おはよう。".to_string(),
                zh: "早上好。".to_string(),
            }],
            style: TranslationStyle::NaturalColloquial,
            glossary: vec![("先輩".to_string(), "前辈".to_string())],
        };

        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("\"op\":\"translate_batch\""));
        let decoded: WorkerRequest = serde_json::from_str(&json).unwrap();
        match decoded {
            WorkerRequest::TranslateBatch {
                request_id, lines, ..
            } => {
                assert_eq!(request_id, "req-42");
                assert_eq!(lines.len(), 1);
            }
            _ => panic!("Unexpected WorkerRequest variant"),
        }

        let resp = WorkerResponse::Translated {
            request_id: "req-42".to_string(),
            translations: vec![("s1".to_string(), Some("你好。".to_string()))],
        };
        let resp_json = serde_json::to_string(&resp).unwrap();
        assert!(resp_json.contains("\"op\":\"translated\""));
        let decoded_resp: WorkerResponse = serde_json::from_str(&resp_json).unwrap();
        match decoded_resp {
            WorkerResponse::Translated {
                request_id,
                translations,
            } => {
                assert_eq!(request_id, "req-42");
                assert_eq!(translations[0].1.as_deref(), Some("你好。"));
            }
            _ => panic!("Unexpected WorkerResponse variant"),
        }
    }

    #[test]
    fn clean_llm_artifacts_strips_control_tokens_and_wrappers() {
        let dirty = "<|im_start|>assistant\n```text\nTranslation> 你好，世界！[end of text]\nOriginal>\n谢谢你。<|im_end|><|endoftext|>\n```\n";
        let cleaned = clean_llm_artifacts(dirty);
        assert_eq!(cleaned, "你好，世界！\n谢谢你。");
        assert!(!cleaned.contains("[end of text]"));
        assert!(!cleaned.contains("<|endoftext|>"));
        assert!(!cleaned.contains("<|im_end|>"));
        assert!(!cleaned.contains("<|im_start|>"));
        assert!(!cleaned.contains("Translation>"));
        assert!(!cleaned.contains("Original>"));
        assert!(!cleaned.contains("```"));

        let single = extract_single_line_translation("译文：早上好。[end of text]<|im_end|>");
        assert_eq!(single.as_deref(), Some("早上好。"));
    }

    #[test]
    fn build_sakura_messages_handles_context_and_glossary() {
        let lines = vec![
            ("s1".to_string(), "おはよう、先輩。".to_string()),
            ("s2".to_string(), "今日もよろしくね。".to_string()),
        ];

        // Without context or glossary
        let msgs_plain = build_sakura_messages(&lines, &[], TranslationStyle::NaturalColloquial, &[]);
        assert_eq!(msgs_plain.len(), 2);
        assert_eq!(msgs_plain[0].role, "system");
        assert!(msgs_plain[0].content.contains("轻小说翻译模型"));
        assert_eq!(msgs_plain[1].role, "user");
        assert!(msgs_plain[1]
            .content
            .starts_with("将下面的日文文本翻译成中文：\n"));
        assert!(msgs_plain[1].content.contains("おはよう、先輩。\n今日もよろしくね。"));

        // With 7 context pairs (only last 5 kept) and glossary
        let context: Vec<ContextPair> = (1..=7)
            .map(|i| ContextPair {
                ja: format!("前の台詞{}", i),
                zh: format!("前一句台词{}", i),
            })
            .collect();
        let glossary = vec![
            ("先輩".to_string(), "学长".to_string()),
            ("桜".to_string(), "樱".to_string()),
        ];

        let msgs_ctx =
            build_sakura_messages(&lines, &context, TranslationStyle::Concise, &glossary);
        assert_eq!(msgs_ctx.len(), 4);
        assert_eq!(msgs_ctx[0].role, "system");
        assert!(msgs_ctx[0].content.contains("影视字幕翻译模型"));
        assert_eq!(msgs_ctx[1].role, "user");
        assert!(!msgs_ctx[1].content.contains("前の台詞2"));
        assert!(msgs_ctx[1].content.contains("前の台詞3"));
        assert!(msgs_ctx[1].content.contains("前の台詞7"));
        assert_eq!(msgs_ctx[2].role, "assistant");
        assert!(msgs_ctx[2].content.contains("前一句台词3"));
        assert!(msgs_ctx[2].content.contains("前一句台词7"));
        assert_eq!(msgs_ctx[3].role, "user");
        assert!(msgs_ctx[3].content.contains("根据以下术语表（可以为空）：\n先輩->学长\n桜->樱"));
        assert!(msgs_ctx[3]
            .content
            .contains("将下面的日文文本根据对应关系和备注翻译成中文：\nおはよう、先輩。\n今日もよろしくね。"));

        let msgs_lit = build_sakura_messages(&lines, &[], TranslationStyle::Literal, &[]);
        assert!(msgs_lit[0].content.contains("精准的日文翻译模型"));
    }

    #[test]
    fn parse_aligned_lines_validates_alignment_and_rejects_kana_echo() {
        let orig = [
            "ねえ、今日は本当にありがとう。",
            "また明日も会えるよね？",
        ];

        // Valid with accidental numbering, prefix, and leaked EOS token
        let raw_ok = "[1] 译文：喂，今天真的太谢谢你了。\n2. 日：明天还能见面吧？[end of text]";
        let parsed = parse_aligned_lines(raw_ok, 2, &orig).unwrap();
        assert_eq!(
            parsed,
            vec!["喂，今天真的太谢谢你了。", "明天还能见面吧？"]
        );

        // Handles combined `"日：... 中：..."` echo cleanly
        let raw_combined = "日：ありがとう。 中：谢谢你。\n日文：明天见！";
        let parsed_combined = parse_aligned_lines(raw_combined, 2, &orig).unwrap();
        assert_eq!(parsed_combined, vec!["谢谢你。", "明天见！"]);

        // Count mismatch rejected
        let raw_short = "只有一行";
        assert!(parse_aligned_lines(raw_short, 2, &orig).is_err());

        // Untranslated Japanese kana echo rejected
        let raw_echo = "ねえ、今日は本当にありがとう。\n明天还能见面吧？";
        assert!(parse_aligned_lines(raw_echo, 2, &orig).is_err());

        // Mostly-kana echo (even slightly modified) rejected
        let raw_kana_heavy = "きょうはほんとうにありがとう。\n明天还能见面吧？";
        assert!(parse_aligned_lines(raw_kana_heavy, 2, &orig).is_err());
    }

    #[test]
    fn parse_whisper_verbose_json_supports_segments_and_transcription_shapes() {
        let verbose_openai = r#"{
            "task": "transcribe",
            "language": "japanese",
            "duration": 4.5,
            "text": "こんにちは。ありがとう。",
            "segments": [
                {
                    "id": 0,
                    "start": 0.50,
                    "end": 2.25,
                    "text": " こんにちは。",
                    "avg_logprob": -0.18,
                    "no_speech_prob": 0.03,
                    "compression_ratio": 1.12
                },
                {
                    "id": 1,
                    "start": 2.60,
                    "end": 4.10,
                    "text": "ありがとう。"
                }
            ]
        }"#;

        let segs = parse_whisper_verbose_json(verbose_openai, 5_000).unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].start_ms, 5_500);
        assert_eq!(segs[0].end_ms, 7_250);
        assert_eq!(segs[0].text, "こんにちは。");
        assert!((segs[0].avg_logprob - (-0.18)).abs() < 1e-5);
        assert_eq!(segs[1].start_ms, 7_600);
        assert_eq!(segs[1].end_ms, 9_100);
        assert_eq!(segs[1].text, "ありがとう。");

        // Also supports whisper.cpp native `transcription` JSON shape
        let whisper_cpp_shape = r#"{
            "transcription": [
                {
                    "offsets": { "from": 100, "to": 1200 },
                    "text": "おはよう。"
                }
            ]
        }"#;
        let segs2 = parse_whisper_verbose_json(whisper_cpp_shape, 2_000).unwrap();
        assert_eq!(segs2.len(), 1);
        assert_eq!(segs2[0].start_ms, 2_100);
        assert_eq!(segs2[0].end_ms, 3_200);
        assert_eq!(segs2[0].text, "おはよう。");
    }

    #[test]
    fn encode_wav_pcm16_bytes_produces_valid_riff_wav() {
        let samples = vec![0.0f32, 0.5, -0.5, 1.5, -1.5];
        let bytes = encode_wav_pcm16_bytes(&samples, 16_000).unwrap();

        assert_eq!(bytes.len(), 44 + samples.len() * 2);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert_eq!(&bytes[36..40], b"data");

        let sample_rate = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
        let data_len = u32::from_le_bytes(bytes[40..44].try_into().unwrap());
        assert_eq!(sample_rate, 16_000);
        assert_eq!(data_len, 10);

        let s0 = i16::from_le_bytes(bytes[44..46].try_into().unwrap());
        let s3 = i16::from_le_bytes(bytes[50..52].try_into().unwrap());
        let s4 = i16::from_le_bytes(bytes[52..54].try_into().unwrap());
        assert_eq!(s0, 0);
        assert_eq!(s3, 32767);
        assert_eq!(s4, -32767);
    }

    #[test]
    fn build_sakura_messages_with_context_includes_memo_lookahead_and_glossary() {
        let lines = vec![
            ("s1".to_string(), "実は昨日からずっと".to_string()),
            ("s2".to_string(), "言おうと思っていたんだ。".to_string()),
        ];
        let ctx = TranslationContext {
            history: vec![ContextPair {
                ja: "どうしたの、先輩？".to_string(),
                zh: "怎么了，学长？".to_string(),
            }],
            lookahead_ja: vec![
                "君のことが好きだって。".to_string(),
                "返事は急がないから。\nゆっくり考えて。".to_string(),
                "この3行目は上限2行なので含まれない。".to_string(),
            ],
            scene_memo: Some("男女主放学后在天台独处，学长略紧张，语气温柔。".to_string()),
        };
        let glossary = vec![("先輩".to_string(), "学长".to_string())];

        let msgs = build_sakura_messages_with_context(
            &lines,
            &ctx,
            TranslationStyle::NaturalColloquial,
            &glossary,
        );

        assert_eq!(msgs.len(), 4);
        assert!(msgs[0].content.contains("轻小说翻译模型"));
        assert!(msgs[0]
            .content
            .contains("若日文存在明显语音识别同音错字，可结合上下文按合理语义译出，但不得凭空编造内容。"));

        let user = &msgs[3].content;
        assert!(user.contains("根据以下术语表（可以为空）：\n先輩->学长\n场景与人物备注：男女主放学后在天台独处，学长略紧张，语气温柔。"));
        assert!(user.contains("【下文预告（仅作语境参考，切勿翻译或输出）】：\n君のことが好きだって。\n返事は急がないから。 ゆっくり考えて。"));
        assert!(!user.contains("この3行目は上限2行なので含まれない"));

        let lookahead_pos = user.find("【下文预告").unwrap();
        let translate_pos = user
            .find("将下面的日文文本根据对应关系和备注翻译成中文：\n実は昨日からずっと\n言おうと思っていたんだ。")
            .unwrap();
        assert!(
            lookahead_pos < translate_pos,
            "lookahead block must appear before the translation instruction"
        );

        // Memo-only (empty glossary) still triggers the notes block.
        let memo_only_ctx = TranslationContext {
            history: Vec::new(),
            lookahead_ja: Vec::new(),
            scene_memo: Some("两人在咖啡店对话，语气轻松。".to_string()),
        };
        let memo_msgs = build_sakura_messages_with_context(
            &lines,
            &memo_only_ctx,
            TranslationStyle::Concise,
            &[],
        );
        assert_eq!(memo_msgs.len(), 2);
        assert!(memo_msgs[1]
            .content
            .contains("根据以下术语表（可以为空）：\n场景与人物备注：两人在咖啡店对话，语气轻松。"));
    }

    #[test]
    fn sanitize_scene_memo_strips_artifacts_labels_newlines_and_caps_60_chars() {
        let dirty = "<|im_start|>assistant\n```text\n场景与人物备注：女主叫小樱，称呼男主为学长，\n两人正在教室商量文化祭。[end of text]<|im_end|>\n```";
        assert_eq!(
            sanitize_scene_memo(dirty).as_deref(),
            Some("女主叫小樱，称呼男主为学长， 两人正在教室商量文化祭。")
        );

        assert_eq!(
            sanitize_scene_memo("总结：两人在雨中告别，情绪克制。").as_deref(),
            Some("两人在雨中告别，情绪克制。")
        );
        assert_eq!(
            sanitize_scene_memo("摘要：  医生向患者说明病情，语气专业冷静。  ").as_deref(),
            Some("医生向患者说明病情，语气专业冷静。")
        );
        assert_eq!(
            sanitize_scene_memo("备注：青梅竹马斗嘴，日常轻松。").as_deref(),
            Some("青梅竹马斗嘴，日常轻松。")
        );

        // Overly long output is safely truncated to <= 60 characters without panicking on UTF-8.
        let long_raw = format!("备注：{}", "角色关系与场景设定非常详细地记录在这里".repeat(5));
        let capped = sanitize_scene_memo(&long_raw).unwrap();
        assert_eq!(capped.chars().count(), 60);

        // Empty or invalid outputs return None.
        assert_eq!(sanitize_scene_memo(""), None);
        assert_eq!(sanitize_scene_memo("   \n\t  "), None);
        assert_eq!(sanitize_scene_memo("备注："), None);
        assert_eq!(sanitize_scene_memo("[end of text]<|im_end|>"), None);
        assert_eq!(sanitize_scene_memo("暂无"), None);

        // Also check build_scene_memo_messages constructs compact system+user ChatML turns.
        let memo_msgs = build_scene_memo_messages(
            &[ContextPair {
                ja: "おはよう、先輩。".to_string(),
                zh: "早上好，学长。".to_string(),
            }],
            Some("两人是同校社团成员。"),
        );
        assert_eq!(memo_msgs.len(), 2);
        assert_eq!(memo_msgs[0].role, "system");
        assert_eq!(memo_msgs[1].role, "user");
        assert!(memo_msgs[1].content.contains("已有备注：两人是同校社团成员。"));
        assert!(memo_msgs[1].content.contains("おはよう、先輩。"));
    }
}
