pub mod cache;
pub mod chunking;
pub mod engine;
pub mod fingerprint;
pub mod priority;

pub use cache::{CachedSession, SubtitleCache};
pub use chunking::{find_optimal_silence_split_ms, trim_chunk_samples_to_end_ms};
pub use engine::{
    build_clean_asr_prompt, coalesce_clamped_segments, deduplicate_leading_chunk_segments,
    detect_missing_runtime_message, split_semantic_batches, SeekFirstScheduler,
};
pub use fingerprint::{compute_media_fingerprint, find_existing_subtitle};
pub use priority::{select_next_chunk, ChunkPriority};

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;
    use av_ai_engine::{MockAsrEngine, MockTranslatorEngine};
    use av_audio_pipeline::EnergyVadEngine;
    use av_core_types::{
        AudioChunk, AudioExtractor, AvResult, CoverageMap, CoverageState, PipelineConfig,
        SchedulerEvent, SubtitleSegment, SubtitleStatus,
    };
    use uuid::Uuid;

    use super::*;

    struct MockAudioExtractor {
        duration_ms: u64,
        sample_rate: u32,
        amplitude: f32,
    }

    #[async_trait]
    impl AudioExtractor for MockAudioExtractor {
        async fn probe_duration_ms(&self, _media_path: &Path) -> AvResult<u64> {
            Ok(self.duration_ms)
        }

        async fn extract_chunk(
            &self,
            _media_path: &Path,
            chunk_index: u32,
            logical_start_ms: u64,
            logical_end_ms: u64,
            overlap_ms: u64,
        ) -> AvResult<AudioChunk> {
            let extract_start_ms = logical_start_ms.saturating_sub(overlap_ms);
            let extract_end_ms = (logical_end_ms + overlap_ms).min(self.duration_ms);
            let total_ms = extract_end_ms.saturating_sub(extract_start_ms);
            let total_samples = ((total_ms as usize) * (self.sample_rate as usize)) / 1000;

            // Generate a clear 440Hz tone in the middle so EnergyVadEngine detects speech.
            let mut samples = vec![0.0f32; total_samples];
            let active_start = total_samples / 5;
            let active_end = (total_samples * 4) / 5;
            for (i, sample) in samples
                .iter_mut()
                .enumerate()
                .take(active_end)
                .skip(active_start)
            {
                let t = i as f32 / self.sample_rate as f32;
                *sample = self.amplitude * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
            }

            Ok(AudioChunk {
                chunk_index,
                extract_start_ms,
                logical_start_ms,
                logical_end_ms,
                sample_rate: self.sample_rate,
                samples,
            })
        }
    }

    fn temp_test_dir(prefix: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn fingerprint_is_deterministic_and_survives_rename() {
        let dir = temp_test_dir("av_fp");
        let path_a = dir.join("movie_a.mkv");
        let path_b = dir.join("renamed_movie_b.mkv");

        // Write 200 KiB payload (> 2 * 64 KiB) to exercise head + tail reads.
        let payload: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path_a, &payload).unwrap();

        let fp1 = compute_media_fingerprint(&path_a).unwrap();
        std::fs::rename(&path_a, &path_b).unwrap();
        let fp2 = compute_media_fingerprint(&path_b).unwrap();

        assert_eq!(fp1, fp2);
        assert_eq!(fp1.as_str().len(), 64);

        // Verify sidecar subtitle detection priority: .zh.srt > .chs.srt > .srt > .ass
        let srt_plain = dir.join("renamed_movie_b.srt");
        let srt_zh = dir.join("renamed_movie_b.zh.srt");
        std::fs::write(&srt_plain, "1\n00:00:00,000 --> 00:00:01,000\nhi\n").unwrap();
        assert_eq!(find_existing_subtitle(&path_b), Some(srt_plain));

        std::fs::write(&srt_zh, "1\n00:00:00,000 --> 00:00:01,000\n你好\n").unwrap();
        assert_eq!(find_existing_subtitle(&path_b), Some(srt_zh));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_cache_roundtrip_and_edits() {
        let cache = SubtitleCache::open_in_memory().unwrap();
        let fp = av_core_types::MediaFingerprint("deadbeef".repeat(8));

        cache.upsert_session(&fp, "/videos/demo.mp4", 120_000).unwrap();
        cache.save_playback_position(&fp, 42_500).unwrap();

        let mut seg = SubtitleSegment::new_transcribed(
            1,
            45_000,
            48_000,
            "こんにちは".to_string(),
            -0.25,
            0.05,
        );
        seg.zh_text = Some("你好".to_string());
        seg.status = SubtitleStatus::Translated;

        cache
            .save_chunk_result(&fp, 1, CoverageState::Ready, &[seg.clone()])
            .unwrap();
        cache
            .save_chunk_result(&fp, 0, CoverageState::NoSpeech, &[])
            .unwrap();

        let loaded = cache.load_session_cache(&fp).unwrap();
        assert_eq!(loaded.last_position_ms, 42_500);
        assert_eq!(loaded.chunk_states.get(&0), Some(&CoverageState::NoSpeech));
        assert_eq!(loaded.chunk_states.get(&1), Some(&CoverageState::Ready));
        assert_eq!(loaded.segments.len(), 1);
        assert_eq!(loaded.segments[0].zh_text.as_deref(), Some("你好"));

        let updated = cache
            .update_segment(&fp, &seg.id, "こんばんは", Some("晚上好"))
            .unwrap();
        assert!(updated);

        let reloaded = cache.load_session_cache(&fp).unwrap();
        assert_eq!(reloaded.segments[0].ja_text, "こんばんは");
        assert_eq!(reloaded.segments[0].zh_text.as_deref(), Some("晚上好"));
        assert_eq!(reloaded.segments[0].status, SubtitleStatus::Edited);

        cache.clear_session(&fp).unwrap();
        let cleared = cache.load_session_cache(&fp).unwrap();
        assert_eq!(cleared.last_position_ms, 0);
        assert!(cleared.segments.is_empty());
        assert!(cleared.chunk_states.is_empty());
    }

    #[test]
    fn seek_first_priority_selects_p0_then_p1_then_p2() {
        // 20 minutes video with 45s chunks -> 27 chunks
        let mut coverage = CoverageMap::new(20 * 60 * 1000, 45_000);
        // Anchor at 5:00 (300_000 ms):
        // P0 = [297_000, 345_000] -> overlaps chunks 6 (270k..315k), 7 (315k..360k)
        // P1 = [345_000, 600_000] -> overlaps chunks 8 (360k..405k)..=13 (585k..630k)
        let anchor = 300_000;

        assert_eq!(
            select_next_chunk(&coverage, anchor),
            Some((6, ChunkPriority::P0Immediate))
        );

        coverage.chunks[6].state = CoverageState::Ready;
        assert_eq!(
            select_next_chunk(&coverage, anchor),
            Some((7, ChunkPriority::P0Immediate))
        );

        // Once all P0 chunks are done, P1 starts at chunk 8 (360k..405k)
        coverage.chunks[7].state = CoverageState::Ready;
        assert_eq!(
            select_next_chunk(&coverage, anchor),
            Some((8, ChunkPriority::P1Lookahead))
        );

        // Mark all P1 chunks (8..=13) complete -> should fall back to P2 from chunk 0!
        for idx in 8..=13 {
            coverage.chunks[idx].state = CoverageState::Ready;
        }
        assert_eq!(
            select_next_chunk(&coverage, anchor),
            Some((0, ChunkPriority::P2Backfill))
        );

        // Mark all chunks complete -> None
        for chunk in &mut coverage.chunks {
            chunk.state = CoverageState::Ready;
        }
        assert_eq!(select_next_chunk(&coverage, anchor), None);

        // Verify with default 18s chunks: anchor 300_000 -> P0=[297k, 345k] covers chunks 16..=19
        let mut coverage_18s = CoverageMap::new(20 * 60 * 1000, 18_000);
        for idx in 16..=19 {
            assert_eq!(
                select_next_chunk(&coverage_18s, anchor),
                Some((idx, ChunkPriority::P0Immediate))
            );
            coverage_18s.chunks[idx as usize].state = CoverageState::Ready;
        }
        assert_eq!(
            select_next_chunk(&coverage_18s, anchor),
            Some((20, ChunkPriority::P1Lookahead))
        );
    }

    #[test]
    fn coalesce_clamped_segments_merges_within_gap_and_pads_exact_silence() {
        use av_audio_pipeline::ClampedSpeechSegment;

        let sr = 16_000u32;
        // 3 segments:
        // [1000ms..2000ms] (1s), gap 500ms -> [2500ms..3500ms] (1s), gap 2000ms -> [5500ms..6500ms] (1s)
        let seg1 = ClampedSpeechSegment {
            absolute_start_ms: 1_000,
            samples: vec![0.5; 16_000],
            sample_rate: sr,
        };
        let seg2 = ClampedSpeechSegment {
            absolute_start_ms: 2_500,
            samples: vec![-0.5; 16_000],
            sample_rate: sr,
        };
        let seg3 = ClampedSpeechSegment {
            absolute_start_ms: 5_500,
            samples: vec![0.25; 16_000],
            sample_rate: sr,
        };

        let merged = coalesce_clamped_segments(vec![seg1, seg2, seg3], 1_200, 16_000);
        assert_eq!(merged.len(), 2);

        // First merged span: 1000ms..3500ms = 2500ms = 40_000 samples (16k speech + 8k zeros + 16k speech)
        assert_eq!(merged[0].absolute_start_ms, 1_000);
        assert_eq!(merged[0].duration_ms(), 2_500);
        assert_eq!(merged[0].samples.len(), 40_000);
        assert!(merged[0].samples[..16_000].iter().all(|&s| (s - 0.5).abs() < 1e-6));
        assert!(merged[0].samples[16_000..24_000].iter().all(|&s| s == 0.0));
        assert!(merged[0].samples[24_000..].iter().all(|&s| (s + 0.5).abs() < 1e-6));

        // Third segment stays separate because gap is 2000ms > 1200ms
        assert_eq!(merged[1].absolute_start_ms, 5_500);
        assert_eq!(merged[1].duration_ms(), 1_000);

        // Respect max_merged_ms cap
        let a = ClampedSpeechSegment {
            absolute_start_ms: 0,
            samples: vec![0.1; 16_000 * 10], // 10s
            sample_rate: sr,
        };
        let b = ClampedSpeechSegment {
            absolute_start_ms: 10_500,
            samples: vec![0.2; 16_000 * 7], // 7s -> total 17.5s > 16s cap
            sample_rate: sr,
        };
        let capped = coalesce_clamped_segments(vec![a, b], 1_200, 16_000);
        assert_eq!(capped.len(), 2);
    }

    #[test]
    fn detect_missing_runtime_message_recognizes_server_and_cli_binaries() {
        for err in [
            "Failed to spawn whisper-server: No such file or directory",
            "Failed to spawn whisper-cli: No such file or directory",
            "Failed to spawn llama-server: No such file or directory",
            "Failed to spawn llama-completion: No such file or directory",
            "Failed to spawn llama-cli: No such file or directory",
            "failed to spawn `ffmpeg`: No such file or directory",
            "ASR model is not loaded",
        ] {
            assert!(
                detect_missing_runtime_message(err).is_some(),
                "expected missing runtime detection for: {err}"
            );
        }
        assert!(detect_missing_runtime_message("random decode failure").is_none());
    }

    #[tokio::test]
    async fn parallel_prewarm_streaming_minibatch_and_clean_unload() {
        use av_core_types::{
            AsrEngine, ContextPair, DefensiveDecodingParams, RawAsrSegment, TranslationStyle,
            TranslatorEngine,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Mutex as StdMutex;

        struct TrackingAsr {
            loads: AtomicUsize,
            unloads: AtomicUsize,
        }

        #[async_trait]
        impl AsrEngine for TrackingAsr {
            async fn load_model(&self, _model_path: &Path) -> AvResult<()> {
                self.loads.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(30)).await;
                Ok(())
            }
            async fn unload_model(&self) -> AvResult<()> {
                self.unloads.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
            async fn transcribe_pcm(
                &self,
                _samples: &[f32],
                _sample_rate: u32,
                chunk_offset_ms: u64,
                _params: &DefensiveDecodingParams,
            ) -> AvResult<Vec<RawAsrSegment>> {
                // Produce 10 segments so streaming mini-batch (size 6) executes 2 batches (6 + 4).
                Ok((0..10)
                    .map(|i| RawAsrSegment {
                        start_ms: chunk_offset_ms + i * 1_000,
                        end_ms: chunk_offset_ms + i * 1_000 + 800,
                        text: format!("テスト発話{i}です。"),
                        avg_logprob: -0.2,
                        no_speech_prob: 0.05,
                        compression_ratio: 1.1,
                    })
                    .collect())
            }
        }

        struct TrackingTranslator {
            loads: AtomicUsize,
            unloads: AtomicUsize,
            batch_sizes: StdMutex<Vec<usize>>,
            context_lens: StdMutex<Vec<usize>>,
        }

        #[async_trait]
        impl TranslatorEngine for TrackingTranslator {
            async fn load_model(&self, _model_path: &Path) -> AvResult<()> {
                self.loads.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(30)).await;
                Ok(())
            }
            async fn unload_model(&self) -> AvResult<()> {
                self.unloads.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
            async fn translate_batch(
                &self,
                lines: &[(String, String)],
                context: &[ContextPair],
                _style: TranslationStyle,
                _glossary: &[(String, String)],
            ) -> AvResult<Vec<(String, Option<String>)>> {
                self.batch_sizes.lock().unwrap().push(lines.len());
                self.context_lens.lock().unwrap().push(context.len());
                Ok(lines
                    .iter()
                    .map(|(id, ja)| (id.clone(), Some(format!("译:{ja}"))))
                    .collect())
            }
        }

        let dir = temp_test_dir("av_sched_stream");
        let video_path = dir.join("stream_test.mp4");
        std::fs::write(&video_path, vec![7u8; 4096]).unwrap();

        let cache = Arc::new(SubtitleCache::open_in_memory().unwrap());
        let extractor = Arc::new(MockAudioExtractor {
            duration_ms: 15_000, // single 18s chunk
            sample_rate: 16_000,
            amplitude: 0.4,
        });
        let vad = Arc::new(EnergyVadEngine::new());
        let asr = Arc::new(TrackingAsr {
            loads: AtomicUsize::new(0),
            unloads: AtomicUsize::new(0),
        });
        let translator = Arc::new(TrackingTranslator {
            loads: AtomicUsize::new(0),
            unloads: AtomicUsize::new(0),
            batch_sizes: StdMutex::new(Vec::new()),
            context_lens: StdMutex::new(Vec::new()),
        });

        let mut cfg = PipelineConfig::default();
        cfg.auto_export_srt = false;

        let scheduler = SeekFirstScheduler::new(
            extractor,
            vad,
            Arc::clone(&asr) as Arc<dyn AsrEngine>,
            Arc::clone(&translator) as Arc<dyn TranslatorEngine>,
            cache,
            cfg,
        );
        let mut rx = scheduler.subscribe();

        scheduler
            .open_video(
                &video_path,
                Some(dir.join("asr.bin")),
                Some(dir.join("llm.gguf")),
            )
            .await
            .unwrap();

        let mut translated_counts = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                Ok(Ok(SchedulerEvent::SegmentsReady { segments, .. })) => {
                    let count = segments.iter().filter(|s| s.zh_text.is_some()).count();
                    translated_counts.push(count);
                    if count == 10 {
                        break;
                    }
                }
                Ok(Ok(_)) => {}
                _ => break,
            }
        }

        // Expect initial JA-only emit (0), first mini-batch emit (6), and final emit (10).
        assert_eq!(translated_counts, vec![0, 6, 10]);
        assert_eq!(*translator.batch_sizes.lock().unwrap(), vec![6, 4]);
        // First mini-batch has 0 context pairs; second mini-batch gets capped 5-pair rolling context.
        assert_eq!(*translator.context_lens.lock().unwrap(), vec![0, 5]);
        assert_eq!(asr.loads.load(Ordering::SeqCst), 1);
        assert_eq!(translator.loads.load(Ordering::SeqCst), 1);

        // Normal shutdown keeps models warm; shutdown_and_unload unloads both.
        scheduler.shutdown();
        assert_eq!(asr.unloads.load(Ordering::SeqCst), 0);
        assert_eq!(translator.unloads.load(Ordering::SeqCst), 0);

        scheduler.shutdown_and_unload().await;
        assert_eq!(asr.unloads.load(Ordering::SeqCst), 1);
        assert_eq!(translator.unloads.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn end_to_end_scheduler_processes_chunks_and_exports_srt() {
        let dir = temp_test_dir("av_sched_e2e");
        let video_path = dir.join("episode01.mp4");
        std::fs::write(&video_path, vec![1u8; 4096]).unwrap();

        let cache = Arc::new(SubtitleCache::open_in_memory().unwrap());
        let extractor = Arc::new(MockAudioExtractor {
            duration_ms: 40_000, // single 45s chunk
            sample_rate: 16_000,
            amplitude: 0.4,
        });
        let vad = Arc::new(EnergyVadEngine::new());
        let asr = Arc::new(MockAsrEngine::new());
        let translator = Arc::new(MockTranslatorEngine::new());

        let mut cfg = PipelineConfig::default();
        cfg.auto_export_srt = true;

        let scheduler = SeekFirstScheduler::new(extractor, vad, asr, translator, cache, cfg);
        let mut rx = scheduler.subscribe();

        let info = scheduler.open_video(&video_path, None, None).await.unwrap();
        assert_eq!(info.duration_ms, 40_000);
        assert_eq!(info.cached_segment_count, 0);

        // Wait for AutoExported event (or timeout)
        let mut saw_segments = false;
        let mut auto_exported_path: Option<String> = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(500), rx.recv()).await {
                Ok(Ok(SchedulerEvent::SegmentsReady { segments, .. })) => {
                    if !segments.is_empty() {
                        saw_segments = true;
                    }
                }
                Ok(Ok(SchedulerEvent::AutoExported { srt_path, .. })) => {
                    auto_exported_path = Some(srt_path);
                    break;
                }
                Ok(Ok(_)) => {}
                _ => break,
            }
        }

        assert!(saw_segments, "expected SegmentsReady event");
        let exported = auto_exported_path.expect("expected AutoExported event");
        assert!(Path::new(&exported).is_file());

        let segments = scheduler.get_segments();
        assert!(!segments.is_empty());
        assert!(segments.iter().all(|s| s.zh_text.is_some()));

        // Test manual edit + export_srt
        let first_id = segments[0].id.clone();
        let edited = scheduler
            .edit_segment(&first_id, "編集済み".into(), Some("已编辑".into()))
            .unwrap();
        assert_eq!(edited.status, SubtitleStatus::Edited);

        let custom_srt = dir.join("custom.srt");
        let out = scheduler.export_srt(Some(&custom_srt)).unwrap();
        assert_eq!(out, custom_srt);
        let content = std::fs::read_to_string(&custom_srt).unwrap();
        assert!(content.contains("已编辑"));

        scheduler.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cross_chunk_boundary_deduplicates_repeated_seam_cues() {
        use av_core_types::{AsrEngine, DefensiveDecodingParams, RawAsrSegment};

        // 1. Direct unit check of deduplicate_leading_chunk_segments helper.
        let prev_chunk = vec![
            SubtitleSegment::new_transcribed(
                0,
                10_000,
                12_000,
                "遠くのセリフ".to_string(),
                -0.2,
                0.05,
            ),
            SubtitleSegment::new_transcribed(
                0,
                16_500,
                17_800,
                "大丈夫？".to_string(),
                -0.2,
                0.05,
            ),
        ];
        let mut next_chunk = vec![
            // Duplicate across seam (gap 400ms <= 3_500ms, normalized "大丈夫" == "大丈夫") -> dropped
            SubtitleSegment::new_transcribed(
                1,
                18_200,
                19_400,
                "大丈夫！".to_string(),
                -0.25,
                0.06,
            ),
            // Distinct next line -> kept
            SubtitleSegment::new_transcribed(
                1,
                20_000,
                22_000,
                "もう平気だよ。".to_string(),
                -0.2,
                0.05,
            ),
        ];
        let dropped = deduplicate_leading_chunk_segments(&prev_chunk, 1, &mut next_chunk);
        assert_eq!(dropped, 1);
        assert_eq!(next_chunk.len(), 1);
        assert_eq!(next_chunk[0].ja_text, "もう平気だよ。");

        // Same text separated by > 3_500ms is NOT dropped.
        let mut far_chunk = vec![SubtitleSegment::new_transcribed(
            1,
            23_000,
            24_500,
            "大丈夫！".to_string(),
            -0.2,
            0.05,
        )];
        let dropped_far = deduplicate_leading_chunk_segments(&prev_chunk, 1, &mut far_chunk);
        assert_eq!(dropped_far, 0);
        assert_eq!(far_chunk.len(), 1);

        // 2. End-to-end 2-chunk scheduler verification across a 36s video (2 x 18s chunks).
        struct SeamDupAsr;

        #[async_trait]
        impl AsrEngine for SeamDupAsr {
            async fn load_model(&self, _model_path: &Path) -> AvResult<()> {
                Ok(())
            }
            async fn unload_model(&self) -> AvResult<()> {
                Ok(())
            }
            async fn transcribe_pcm(
                &self,
                _samples: &[f32],
                _sample_rate: u32,
                chunk_offset_ms: u64,
                _params: &DefensiveDecodingParams,
            ) -> AvResult<Vec<RawAsrSegment>> {
                if chunk_offset_ms < 16_000 {
                    // Chunk 0 (logical [0, 18_000]): ends right near 18s seam with "待ってよ！"
                    Ok(vec![
                        RawAsrSegment {
                            start_ms: 4_000,
                            end_ms: 6_000,
                            text: "最初のセリフです。".to_string(),
                            avg_logprob: -0.2,
                            no_speech_prob: 0.05,
                            compression_ratio: 1.1,
                        },
                        RawAsrSegment {
                            start_ms: 16_200,
                            end_ms: 17_800,
                            text: "待ってよ！".to_string(),
                            avg_logprob: -0.2,
                            no_speech_prob: 0.05,
                            compression_ratio: 1.1,
                        },
                    ])
                } else {
                    // Chunk 1 (logical [18_000, 36_000]): repeats "待ってよ…" across the seam,
                    // followed by a fresh line.
                    Ok(vec![
                        RawAsrSegment {
                            start_ms: 18_300,
                            end_ms: 19_600,
                            text: "待ってよ…".to_string(),
                            avg_logprob: -0.22,
                            no_speech_prob: 0.05,
                            compression_ratio: 1.1,
                        },
                        RawAsrSegment {
                            start_ms: 21_000,
                            end_ms: 23_500,
                            text: "次のシーンに進みましょう。".to_string(),
                            avg_logprob: -0.2,
                            no_speech_prob: 0.05,
                            compression_ratio: 1.1,
                        },
                    ])
                }
            }
        }

        let dir = temp_test_dir("av_sched_seam_dedup");
        let video_path = dir.join("seam_test.mp4");
        std::fs::write(&video_path, vec![3u8; 4096]).unwrap();

        let cache = Arc::new(SubtitleCache::open_in_memory().unwrap());
        let extractor = Arc::new(MockAudioExtractor {
            duration_ms: 36_000, // 2 chunks of 18_000 ms
            sample_rate: 16_000,
            amplitude: 0.4,
        });
        let vad = Arc::new(EnergyVadEngine::new());
        let asr = Arc::new(SeamDupAsr);
        let translator = Arc::new(MockTranslatorEngine::new());

        let mut cfg = PipelineConfig::default();
        cfg.chunk_duration_ms = 18_000;
        cfg.auto_export_srt = false;

        let scheduler = SeekFirstScheduler::new(extractor, vad, asr, translator, cache, cfg);
        let mut rx = scheduler.subscribe();

        scheduler.open_video(&video_path, None, None).await.unwrap();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Some(cov) = scheduler.get_coverage() {
                if cov
                    .chunks
                    .iter()
                    .all(|c| matches!(c.state, CoverageState::Ready | CoverageState::NoSpeech))
                {
                    break;
                }
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await;
        }

        let segments = scheduler.get_segments();
        let ja_lines: Vec<&str> = segments.iter().map(|s| s.ja_text.as_str()).collect();
        assert_eq!(
            ja_lines,
            vec![
                "最初のセリフです。",
                "待ってよ！",
                "次のシーンに進みましょう。",
            ]
        );

        scheduler.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_clean_asr_prompt_filters_stale_low_conf_nvv_and_caps_80_chars() {
        let segs = vec![
            // Stale (> 20_000ms before logical_start_ms = 60_000) -> dropped
            SubtitleSegment::new_transcribed(
                0,
                30_000,
                35_000,
                "これは古いセリフです。".to_string(),
                -0.15,
                0.02,
            ),
            // Low logprob (< -0.45) -> dropped
            SubtitleSegment::new_transcribed(
                1,
                42_000,
                44_000,
                "低信頼度のテキストです。".to_string(),
                -0.60,
                0.05,
            ),
            // High no_speech_prob (> 0.20) -> dropped
            SubtitleSegment::new_transcribed(
                1,
                45_000,
                46_500,
                "無音確率が高いテキスト。".to_string(),
                -0.20,
                0.35,
            ),
            // Non-verbal vocalization prefix -> dropped
            SubtitleSegment::new_transcribed(
                1,
                47_000,
                48_000,
                "（ため息）".to_string(),
                -0.10,
                0.01,
            ),
            SubtitleSegment::new_transcribed(
                1,
                48_100,
                49_000,
                "♪ 音楽が流れる".to_string(),
                -0.10,
                0.01,
            ),
            // Too short (< 4 chars) -> dropped
            SubtitleSegment::new_transcribed(
                1,
                49_500,
                50_000,
                "うん。".to_string(),
                -0.10,
                0.01,
            ),
            // Qualifying #1 (older, dropped when 2 newer qualify)
            SubtitleSegment::new_transcribed(
                1,
                50_500,
                52_000,
                "最初の高信頼セリフ。".to_string(),
                -0.20,
                0.05,
            ),
            // Qualifying #2 (0.0 / 0.0 unknown-metrics fallback allowed)
            SubtitleSegment::new_transcribed(
                1,
                53_000,
                55_000,
                "先輩、今日はありがとう。".to_string(),
                0.0,
                0.0,
            ),
            // Qualifying #3 (most recent)
            SubtitleSegment::new_transcribed(
                1,
                56_000,
                58_500,
                "また明日も会えるよね？".to_string(),
                -0.30,
                0.10,
            ),
            // Future cue (start_ms >= logical_start_ms) -> dropped
            SubtitleSegment::new_transcribed(
                2,
                60_000,
                62_000,
                "未来のチャンクの台詞です。".to_string(),
                -0.10,
                0.01,
            ),
        ];

        let prompt = build_clean_asr_prompt(&segs, 60_000, Some("先輩、桜")).unwrap();
        assert!(prompt.starts_with("先輩、桜。"));
        assert!(prompt.contains("先輩、今日はありがとう。"));
        assert!(prompt.contains("また明日も会えるよね？"));
        assert!(!prompt.contains("古いセリフ"));
        assert!(!prompt.contains("低信頼度"));
        assert!(!prompt.contains("無音確率"));
        assert!(!prompt.contains("ため息"));
        assert!(!prompt.contains("音楽"));
        assert!(!prompt.contains("うん。"));
        assert!(!prompt.contains("最初の高信頼"));
        assert!(!prompt.contains("未来のチャンク"));
        assert!(prompt.chars().count() <= 80);

        // Enforce <= 80 char cap even with long glossary and long cues.
        let long_segs = vec![
            SubtitleSegment::new_transcribed(
                1,
                50_000,
                53_000,
                "とても長い前の台詞で文字数制限の動作を検証していますよ本当に長い文章です。".to_string(),
                -0.10,
                0.01,
            ),
            SubtitleSegment::new_transcribed(
                1,
                54_000,
                58_000,
                "二番目のとても長い台詞で八十文字上限が確実に守られることを確認します。".to_string(),
                -0.10,
                0.01,
            ),
        ];
        let capped = build_clean_asr_prompt(
            &long_segs,
            60_000,
            Some("桜木花道、流川楓、赤木剛憲、宮城リョータ、三井寿"),
        )
        .unwrap();
        assert!(capped.chars().count() <= 80);

        // No qualifying cues and no glossary -> None
        assert_eq!(build_clean_asr_prompt(&segs, 100_000, None), None);
    }

    #[test]
    fn split_semantic_batches_prefers_punct_and_pauses_and_avoids_orphans() {
        let mk = |idx: usize, start_ms: u64, end_ms: u64, text: &str| {
            SubtitleSegment::new_transcribed(
                0,
                start_ms,
                end_ms,
                format!("{text}{idx}"),
                -0.2,
                0.05,
            )
        };

        // Empty -> empty
        assert!(split_semantic_batches(&[]).is_empty());

        // <= 8 lines -> single batch
        let eight: Vec<SubtitleSegment> = (0..8)
            .map(|i| mk(i, i as u64 * 1_000, i as u64 * 1_000 + 800, "台詞"))
            .collect();
        assert_eq!(split_semantic_batches(&eight), vec![0..8]);

        // 12 lines: only line 4 (end = 5) ends with sentence punctuation -> splits at 5 (5 + 7).
        let mut punct_segs: Vec<SubtitleSegment> = (0..12)
            .map(|i| mk(i, i as u64 * 1_000, i as u64 * 1_000 + 800, "途中の句"))
            .collect();
        punct_segs[4].ja_text = "ここで一区切り。".to_string();
        let punct_batches = split_semantic_batches(&punct_segs);
        assert_eq!(punct_batches, vec![0..5, 5..12]);

        // 13 lines: only a >= 1200ms silence pause after line 6 (end = 7) -> splits at 7 (7 + 6).
        let mut pause_segs: Vec<SubtitleSegment> = Vec::new();
        let mut t = 0u64;
        for i in 0..13 {
            let start = t;
            let end = t + 700;
            pause_segs.push(mk(i, start, end, "連続発話"));
            t = if i == 6 { end + 1_500 } else { end + 200 };
        }
        let pause_batches = split_semantic_batches(&pause_segs);
        assert_eq!(pause_batches, vec![0..7, 7..13]);

        // 9 lines: natural boundary ONLY at end = 8 would leave 1-line orphan -> avoid orphan and fall back to 6 + 3.
        let mut orphan_guard: Vec<SubtitleSegment> = (0..9)
            .map(|i| mk(i, i as u64 * 1_000, i as u64 * 1_000 + 800, "連続"))
            .collect();
        orphan_guard[7].ja_text = "終わりの文！".to_string();
        let orphan_batches = split_semantic_batches(&orphan_guard);
        assert_eq!(orphan_batches, vec![0..6, 6..9]);

        // Verify contiguous zero-gap coverage across all batch splits.
        for batches in [&punct_batches, &pause_batches, &orphan_batches] {
            let mut expected_start = 0usize;
            for r in batches {
                assert_eq!(r.start, expected_start);
                assert!(r.end > r.start);
                expected_start = r.end;
            }
        }
    }

    #[tokio::test]
    async fn internal_vad_asr_bypasses_external_vad_and_receives_full_chunk() {
        use av_core_types::{
            AsrEngine, DefensiveDecodingParams, RawAsrSegment, VadEngine, VadSpeechSpan,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Mutex as StdMutex;

        struct CountingVad {
            calls: AtomicUsize,
        }

        impl VadEngine for CountingVad {
            fn detect_speech_spans(
                &self,
                _samples: &[f32],
                _sample_rate: u32,
                _params: &DefensiveDecodingParams,
            ) -> AvResult<Vec<VadSpeechSpan>> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(vec![VadSpeechSpan {
                    start_ms: 0,
                    end_ms: 5_000,
                }])
            }
        }

        struct InternalVadMockAsr {
            transcribe_calls: AtomicUsize,
            received_sample_lens: StdMutex<Vec<usize>>,
            received_offsets: StdMutex<Vec<u64>>,
            saw_condition_on_prev_true: AtomicUsize,
        }

        #[async_trait]
        impl AsrEngine for InternalVadMockAsr {
            async fn load_model(&self, _model_path: &Path) -> AvResult<()> {
                Ok(())
            }
            async fn unload_model(&self) -> AvResult<()> {
                Ok(())
            }
            fn uses_internal_vad(&self) -> bool {
                true
            }
            async fn transcribe_pcm(
                &self,
                samples: &[f32],
                _sample_rate: u32,
                offset_ms: u64,
                params: &DefensiveDecodingParams,
            ) -> AvResult<Vec<RawAsrSegment>> {
                self.transcribe_calls.fetch_add(1, Ordering::SeqCst);
                self.received_sample_lens.lock().unwrap().push(samples.len());
                self.received_offsets.lock().unwrap().push(offset_ms);
                if params.condition_on_previous_text {
                    self.saw_condition_on_prev_true
                        .fetch_add(1, Ordering::SeqCst);
                }
                Ok(vec![RawAsrSegment {
                    start_ms: offset_ms + 1_000,
                    end_ms: offset_ms + 3_000,
                    text: "こんにちは、先輩。".to_string(),
                    avg_logprob: -0.15,
                    no_speech_prob: 0.02,
                    compression_ratio: 1.0,
                }])
            }
        }

        let dir = temp_test_dir("av_sched_internal_vad");
        let video_path = dir.join("internal_vad.mp4");
        std::fs::write(&video_path, vec![9u8; 4096]).unwrap();

        let cache = Arc::new(SubtitleCache::open_in_memory().unwrap());
        let extractor = Arc::new(MockAudioExtractor {
            duration_ms: 15_000, // 15s at 16kHz = 240_000 samples in a single chunk
            sample_rate: 16_000,
            amplitude: 0.4,
        });
        let vad = Arc::new(CountingVad {
            calls: AtomicUsize::new(0),
        });
        let asr = Arc::new(InternalVadMockAsr {
            transcribe_calls: AtomicUsize::new(0),
            received_sample_lens: StdMutex::new(Vec::new()),
            received_offsets: StdMutex::new(Vec::new()),
            saw_condition_on_prev_true: AtomicUsize::new(0),
        });
        let translator = Arc::new(MockTranslatorEngine::new());

        let mut cfg = PipelineConfig::default();
        cfg.auto_export_srt = false;

        let scheduler = SeekFirstScheduler::new(
            extractor,
            Arc::clone(&vad) as Arc<dyn VadEngine>,
            Arc::clone(&asr) as Arc<dyn AsrEngine>,
            translator,
            cache,
            cfg,
        );
        let mut rx = scheduler.subscribe();

        scheduler.open_video(&video_path, None, None).await.unwrap();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Some(cov) = scheduler.get_coverage() {
                if cov
                    .chunks
                    .iter()
                    .all(|c| matches!(c.state, CoverageState::Ready | CoverageState::NoSpeech))
                {
                    break;
                }
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await;
        }

        assert_eq!(
            vad.calls.load(Ordering::SeqCst),
            0,
            "External VadEngine must be bypassed when AsrEngine::uses_internal_vad() is true"
        );
        assert_eq!(asr.transcribe_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            *asr.received_sample_lens.lock().unwrap(),
            vec![15 * 16_000],
            "Full normalized chunk audio should be passed directly to ASR in 1 call"
        );
        assert_eq!(*asr.received_offsets.lock().unwrap(), vec![0]);
        assert_eq!(asr.saw_condition_on_prev_true.load(Ordering::SeqCst), 0);

        let segments = scheduler.get_segments();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].ja_text, "こんにちは、先輩。");
        assert!(segments[0].zh_text.is_some());

        scheduler.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fill_sine_range(
        samples: &mut [f32],
        sample_rate: u32,
        start_ms: u64,
        end_ms: u64,
        amplitude: f32,
    ) {
        let start_idx = ((start_ms as usize) * (sample_rate as usize)) / 1_000;
        let end_idx = (((end_ms as usize) * (sample_rate as usize)) / 1_000).min(samples.len());
        for (i, sample) in samples.iter_mut().enumerate().take(end_idx).skip(start_idx) {
            let t = i as f32 / sample_rate as f32;
            *sample = amplitude * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
        }
    }

    #[test]
    fn find_optimal_silence_split_ms_snaps_to_silence_gap_instead_of_cutting_speech() {
        let sample_rate = 16_000u32;
        let mut samples = vec![0.0f32; (24 * sample_rate) as usize];

        // Active speech across 0..20.5s (including 15s..20.5s right across nominal 18.0s)
        // and 21.1s..24.0s, leaving a clean 600ms silence pause at 20.5s..21.1s.
        fill_sine_range(&mut samples, sample_rate, 0, 20_500, 0.35);
        fill_sine_range(&mut samples, sample_rate, 21_100, 24_000, 0.35);

        let split = find_optimal_silence_split_ms(&samples, sample_rate, 0, 18_000, 14_000, 22_000)
            .expect("expected adaptive split inside 20.5s..21.1s silence gap");

        assert!(
            (20_500..=21_100).contains(&split),
            "expected split in [20_500, 21_100], got {split}"
        );

        // Verify trimming removes the lookahead tail cleanly.
        let mut trimmed = samples.clone();
        trim_chunk_samples_to_end_ms(&mut trimmed, sample_rate, 0, split + 1_500);
        let expected_len = (((split + 1_500) as usize) * (sample_rate as usize)) / 1_000;
        assert_eq!(trimmed.len(), expected_len);
    }

    #[test]
    fn find_optimal_silence_split_ms_also_snaps_earlier_when_pause_precedes_nominal_end() {
        let sample_rate = 16_000u32;
        let mut samples = vec![0.0f32; (24 * sample_rate) as usize];

        // Speech before 15.2s, clean 600ms silence gap at 15.2s..15.8s, and loud speech 15.8s..24.0s.
        fill_sine_range(&mut samples, sample_rate, 0, 15_200, 0.35);
        fill_sine_range(&mut samples, sample_rate, 15_800, 24_000, 0.40);

        let split = find_optimal_silence_split_ms(&samples, sample_rate, 0, 18_000, 14_000, 22_000)
            .expect("expected adaptive split inside 15.2s..15.8s silence gap");

        assert!(
            (15_200..=15_800).contains(&split),
            "expected split in [15_200, 15_800], got {split}"
        );
    }

    #[tokio::test]
    async fn adaptive_chunking_updates_neighbor_start_and_persists_bounds_in_sqlite() {
        struct GapAudioExtractor {
            duration_ms: u64,
            sample_rate: u32,
            gap_start_ms: u64,
            gap_end_ms: u64,
        }

        #[async_trait]
        impl AudioExtractor for GapAudioExtractor {
            async fn probe_duration_ms(&self, _media_path: &Path) -> AvResult<u64> {
                Ok(self.duration_ms)
            }

            async fn extract_chunk(
                &self,
                _media_path: &Path,
                chunk_index: u32,
                logical_start_ms: u64,
                logical_end_ms: u64,
                overlap_ms: u64,
            ) -> AvResult<AudioChunk> {
                let extract_start_ms = logical_start_ms.saturating_sub(overlap_ms);
                let extract_end_ms = (logical_end_ms + overlap_ms).min(self.duration_ms);
                let total_ms = extract_end_ms.saturating_sub(extract_start_ms);
                let total_samples = ((total_ms as usize) * (self.sample_rate as usize)) / 1_000;

                let mut samples = vec![0.0f32; total_samples];
                for (i, sample) in samples.iter_mut().enumerate() {
                    let abs_ms = extract_start_ms + ((i as u64) * 1_000) / (self.sample_rate as u64);
                    if abs_ms >= self.gap_start_ms && abs_ms < self.gap_end_ms {
                        *sample = 0.0;
                    } else {
                        let t = i as f32 / self.sample_rate as f32;
                        *sample = 0.35 * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
                    }
                }

                Ok(AudioChunk {
                    chunk_index,
                    extract_start_ms,
                    logical_start_ms,
                    logical_end_ms,
                    sample_rate: self.sample_rate,
                    samples,
                })
            }
        }

        let dir = temp_test_dir("av_sched_adaptive_chunk");
        let video_path = dir.join("adaptive_test.mp4");
        let db_path = dir.join("cache.sqlite");
        std::fs::write(&video_path, vec![5u8; 4096]).unwrap();

        let extractor = Arc::new(GapAudioExtractor {
            duration_ms: 36_000, // 2 nominal 18s chunks
            sample_rate: 16_000,
            gap_start_ms: 20_600,
            gap_end_ms: 21_200,
        });
        let vad = Arc::new(EnergyVadEngine::new());
        let asr = Arc::new(MockAsrEngine::new());
        let translator = Arc::new(MockTranslatorEngine::new());
        let cache = Arc::new(SubtitleCache::open(&db_path).unwrap());

        let mut cfg = PipelineConfig::default();
        cfg.chunk_duration_ms = 18_000;
        cfg.auto_export_srt = false;

        let scheduler = SeekFirstScheduler::new(
            Arc::clone(&extractor) as Arc<dyn AudioExtractor>,
            Arc::clone(&vad) as Arc<dyn av_core_types::VadEngine>,
            Arc::clone(&asr) as Arc<dyn av_core_types::AsrEngine>,
            Arc::clone(&translator) as Arc<dyn av_core_types::TranslatorEngine>,
            Arc::clone(&cache),
            cfg.clone(),
        );
        let mut rx = scheduler.subscribe();

        scheduler.open_video(&video_path, None, None).await.unwrap();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Some(cov) = scheduler.get_coverage() {
                if cov
                    .chunks
                    .iter()
                    .all(|c| matches!(c.state, CoverageState::Ready | CoverageState::NoSpeech))
                {
                    break;
                }
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await;
        }

        let cov = scheduler.get_coverage().expect("expected coverage map");
        assert_eq!(cov.chunks.len(), 2);
        assert_eq!(cov.chunks[0].start_ms, 0);
        assert_eq!(cov.chunks[0].end_ms, cov.chunks[1].start_ms);
        assert_eq!(cov.chunks[1].end_ms, 36_000);

        let snapped_boundary = cov.chunks[0].end_ms;
        assert!(
            (20_500..=21_300).contains(&snapped_boundary),
            "expected snapped boundary in [20_500, 21_300], got {snapped_boundary}"
        );
        assert_eq!(cov.chunk_index_for_ms(snapped_boundary - 1), Some(0));
        assert_eq!(cov.chunk_index_for_ms(snapped_boundary), Some(1));

        scheduler.shutdown();

        // Reopen from fresh SQLite connection and verify persisted adaptive bounds restore intact.
        let reopened_cache = Arc::new(SubtitleCache::open(&db_path).unwrap());
        let reopened_scheduler = SeekFirstScheduler::new(
            extractor,
            vad,
            asr,
            translator,
            reopened_cache,
            cfg,
        );
        reopened_scheduler
            .open_video(&video_path, None, None)
            .await
            .unwrap();

        let restored = reopened_scheduler
            .get_coverage()
            .expect("expected restored coverage map");
        assert_eq!(restored.chunks.len(), 2);
        assert_eq!(restored.chunks[0].start_ms, 0);
        assert_eq!(restored.chunks[0].end_ms, snapped_boundary);
        assert_eq!(restored.chunks[1].start_ms, snapped_boundary);
        assert_eq!(restored.chunks[1].end_ms, 36_000);
        assert!(matches!(
            restored.chunks[0].state,
            CoverageState::Ready | CoverageState::NoSpeech
        ));
        assert!(matches!(
            restored.chunks[1].state,
            CoverageState::Ready | CoverageState::NoSpeech
        ));

        reopened_scheduler.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
