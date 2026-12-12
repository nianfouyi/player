pub mod extractor;
pub mod vad;

pub use extractor::{
    build_rnnoise_filter_chain, discover_rnnoise_model, escape_ffmpeg_filter_path, normalize_rms,
    FfmpegAudioExtractor, DEFAULT_SAMPLE_RATE, PEAK_LIMIT, SPEECH_DENOISE_FILTER_CHAIN,
    VOCAL_PREFILTER_CHAIN,
};
#[cfg(feature = "onnx-vad")]
pub use vad::SileroOnnxVadEngine;
pub use vad::{clamp_audio_by_vad, ClampedSpeechSegment, EnergyVadEngine};

#[cfg(test)]
mod tests {
    use super::*;
    use av_core_types::{AudioChunk, PipelineConfig, VadEngine, VadSpeechSpan};
    use std::f32::consts::TAU;

    fn sine_wave(freq_hz: f32, sample_rate: u32, duration_ms: u64, amplitude: f32) -> Vec<f32> {
        let len = (sample_rate as u64 * duration_ms / 1000) as usize;
        (0..len)
            .map(|i| {
                let t = i as f32 / sample_rate as f32;
                (TAU * freq_hz * t).sin() * amplitude
            })
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
        (sum_sq / samples.len().max(1) as f64).sqrt() as f32
    }

    #[test]
    fn test_normalize_rms_boosts_quiet_whisper_and_limits_peak() {
        let mut quiet = sine_wave(440.0, 16_000, 500, 0.02);
        let initial_rms = rms(&quiet);
        assert!(initial_rms < 0.02);

        normalize_rms(&mut quiet, 0.10);
        let new_rms = rms(&quiet);
        let peak = quiet.iter().fold(0.0_f32, |a, &b| a.max(b.abs()));
        assert!((new_rms - 0.10).abs() < 0.01, "expected ~0.10, got {new_rms}");
        assert!(peak <= PEAK_LIMIT + 1e-6);

        // Requesting an aggressive target RMS must never exceed PEAK_LIMIT (0.98).
        let mut loud = sine_wave(440.0, 16_000, 500, 0.50);
        normalize_rms(&mut loud, 0.95);
        let loud_peak = loud.iter().fold(0.0_f32, |a, &b| a.max(b.abs()));
        assert!(
            loud_peak <= PEAK_LIMIT + 1e-6,
            "peak {loud_peak} exceeded {PEAK_LIMIT}"
        );

        // Pure silence stays silent (no division-by-zero or noise amplification).
        let mut silence = vec![0.0_f32; 1600];
        normalize_rms(&mut silence, 0.10);
        assert!(silence.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn test_energy_vad_detects_speech_vs_silence() {
        let sr = 16_000;
        let mut samples = Vec::new();
        // 1.0s silence
        samples.extend(vec![0.0_f32; sr as usize]);
        // 1.0s voiced-like tone (440 Hz) -> [1000ms, 2000ms]
        samples.extend(sine_wave(440.0, sr, 1_000, 0.25));
        // 1.5s silence -> [2000ms, 3500ms]
        samples.extend(vec![0.0_f32; (sr as usize * 3) / 2]);
        // 0.8s speech -> [3500ms, 4300ms]
        samples.extend(sine_wave(300.0, sr, 800, 0.20));
        // 0.7s silence
        samples.extend(vec![0.0_f32; (sr as usize * 7) / 10]);

        let vad = EnergyVadEngine::new();
        let params = PipelineConfig::default().defensive_decoding_params();

        let spans = vad
            .detect_speech_spans(&samples, sr, &params)
            .expect("VAD should succeed");

        assert_eq!(spans.len(), 2, "expected 2 speech spans, got {spans:?}");
        assert!(spans[0].start_ms >= 940 && spans[0].start_ms <= 1060);
        assert!(spans[0].end_ms >= 1940 && spans[0].end_ms <= 2060);
        assert!(spans[1].start_ms >= 3440 && spans[1].start_ms <= 3560);
        assert!(spans[1].end_ms >= 4240 && spans[1].end_ms <= 4360);

        // Pure silence returns no speech spans.
        let silent_spans = vad
            .detect_speech_spans(&vec![0.0_f32; sr as usize * 2], sr, &params)
            .expect("VAD on silence should succeed");
        assert!(silent_spans.is_empty());
    }

    #[test]
    fn test_clamp_audio_by_vad_merges_and_preserves_absolute_timestamps() {
        let sr = 16_000;
        let total_ms = 5_000;
        let samples = vec![0.1_f32; (sr as u64 * total_ms / 1000) as usize];

        let chunk = AudioChunk {
            chunk_index: 2,
            extract_start_ms: 88_500, // logical_start 90_000 - overlap 1_500
            logical_start_ms: 90_000,
            logical_end_ms: 135_000,
            sample_rate: sr,
            samples,
        };

        // First two spans are 200ms apart; with 200ms padding they overlap and must merge.
        // Third span is well separated.
        let spans = vec![
            VadSpeechSpan {
                start_ms: 1_000,
                end_ms: 1_500,
            },
            VadSpeechSpan {
                start_ms: 1_700,
                end_ms: 2_200,
            },
            VadSpeechSpan {
                start_ms: 4_000,
                end_ms: 4_500,
            },
        ];

        let clamped = clamp_audio_by_vad(&chunk, &spans, 200);
        assert_eq!(clamped.len(), 2);

        // Merged span 1: [800ms, 2400ms] -> absolute start = 88_500 + 800 = 89_300ms, duration = 1600ms
        assert_eq!(clamped[0].absolute_start_ms, 89_300);
        assert_eq!(clamped[0].duration_ms(), 1_600);
        assert_eq!(clamped[0].samples.len(), (sr as usize * 1_600) / 1000);

        // Span 2: [3800ms, 4700ms] -> absolute start = 88_500 + 3_800 = 92_300ms, duration = 900ms
        assert_eq!(clamped[1].absolute_start_ms, 92_300);
        assert_eq!(clamped[1].duration_ms(), 900);
        assert_eq!(clamped[1].samples.len(), (sr as usize * 900) / 1000);
    }

    #[test]
    fn test_build_extract_args_default_uses_speech_denoise_filter_chain() {
        let extractor = FfmpegAudioExtractor::new()
            .with_sample_rate(16_000)
            .with_rnnoise_model(None);
        let media = std::path::Path::new("/tmp/sample_video.mp4");

        let filtered_args: Vec<String> = extractor
            .build_extract_args(media, 12_500, 18_000, true)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();

        let af_pos = filtered_args
            .iter()
            .position(|a| a == "-af")
            .expect("-af flag must be present when vocal_filter is enabled");
        assert_eq!(filtered_args[af_pos + 1], SPEECH_DENOISE_FILTER_CHAIN);
        assert!(filtered_args[af_pos + 1].contains("afftdn="));
        assert!(filtered_args[af_pos + 1].contains("speechnorm="));
        assert_eq!(
            &filtered_args[af_pos + 2..],
            &["-f", "f32le", "pipe:1"],
            "-af chain must appear immediately before -f f32le pipe:1"
        );
    }

    #[test]
    fn test_build_extract_args_with_rnnoise_model_uses_arnndn() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let temp_model = std::env::temp_dir().join(format!("av_player_test_{unique}.rnnn"));
        std::fs::write(&temp_model, b"dummy rnn model").expect("write temp .rnnn");

        let extractor = FfmpegAudioExtractor::new()
            .with_sample_rate(16_000)
            .with_rnnoise_model(Some(temp_model.clone()));
        let media = std::path::Path::new("/tmp/sample_video.mp4");

        let args: Vec<String> = extractor
            .build_extract_args(media, 0, 10_000, true)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();

        let af_pos = args
            .iter()
            .position(|a| a == "-af")
            .expect("-af flag must be present with rnnoise model");
        let expected_chain = build_rnnoise_filter_chain(&temp_model);
        assert_eq!(args[af_pos + 1], expected_chain);
        assert!(args[af_pos + 1].contains("arnndn=m='"));
        assert!(args[af_pos + 1].contains("':mix=0.85"));

        let _ = std::fs::remove_file(&temp_model);
    }

    #[test]
    fn test_build_extract_args_without_vocal_filter_omits_af() {
        let extractor = FfmpegAudioExtractor::new()
            .with_sample_rate(16_000)
            .with_vocal_filter(false);
        let media = std::path::Path::new("/tmp/sample_video.mp4");

        for use_vocal_filter in [false, true] {
            let raw_args: Vec<String> = extractor
                .build_extract_args(media, 12_500, 18_000, use_vocal_filter)
                .into_iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect();

            assert!(
                !raw_args.iter().any(|a| a == "-af"),
                "-af must not be emitted when with_vocal_filter(false)"
            );
            assert!(!raw_args.iter().any(|a| a == SPEECH_DENOISE_FILTER_CHAIN));
            assert!(!raw_args.iter().any(|a| a == VOCAL_PREFILTER_CHAIN));
            assert_eq!(&raw_args[raw_args.len() - 3..], &["-f", "f32le", "pipe:1"]);
        }
    }

    #[test]
    fn test_escape_ffmpeg_filter_path_windows_colons_and_special_chars() {
        let win_path = std::path::Path::new(r"C:\models\sh.rnnn");
        assert_eq!(escape_ffmpeg_filter_path(win_path), r"C\:/models/sh.rnnn");

        let quoted_path = std::path::Path::new("/tmp/user's/[rnnoise],a;b.rnnn");
        assert_eq!(
            escape_ffmpeg_filter_path(quoted_path),
            r"/tmp/user\'s/\[rnnoise\]\,a\;b.rnnn"
        );
    }

    #[test]
    fn test_discover_rnnoise_model_priority_order() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("av_player_rnnoise_dir_{unique}"));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");

        // Empty directory -> None (unless AV_RNNOISE_MODEL is set in environment).
        if std::env::var_os("AV_RNNOISE_MODEL").is_none() {
            assert!(discover_rnnoise_model(&[temp_dir.as_path()]).is_none());

            let sh_path = temp_dir.join("sh.rnnn");
            std::fs::write(&sh_path, b"sh").expect("write sh.rnnn");
            assert_eq!(
                discover_rnnoise_model(&[temp_dir.as_path()]),
                Some(sh_path.clone())
            );

            // rnnoise.rnnn takes priority over sh.rnnn.
            let rnnoise_path = temp_dir.join("rnnoise.rnnn");
            std::fs::write(&rnnoise_path, b"rnnoise").expect("write rnnoise.rnnn");
            assert_eq!(
                discover_rnnoise_model(&[temp_dir.as_path()]),
                Some(rnnoise_path)
            );
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
