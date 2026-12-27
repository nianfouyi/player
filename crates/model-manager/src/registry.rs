use av_core_types::{HardwareTier, ModelKind, ModelSpec};

/// Curated offline model registry for Japanese -> Simplified Chinese subtitle generation,
/// with ordered mirror URLs (HF-Mirror -> ModelScope -> HuggingFace official) for reliable
/// downloads in mainland China and overseas.
pub struct ModelRegistry;

impl ModelRegistry {
    /// Returns the curated catalog of offline VAD, Japanese ASR, and JA->ZH LLM translator models.
    pub fn default_japanese_catalog() -> Vec<ModelSpec> {
        vec![
            ModelSpec {
                id: "silero-vad-v6".to_string(),
                display_name: "Silero VAD v6.2".to_string(),
                kind: ModelKind::Vad,
                tier: HardwareTier::CpuFallback,
                file_name: "ggml-silero-v6.2.0.bin".to_string(),
                size_bytes: 885_000,
                min_ram_mb: 128,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin".to_string(),
                    "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin".to_string(),
                ],
                description: "过滤喘息与杂音，大幅减少幻觉复读".to_string(),
            },
            ModelSpec {
                id: "whisper-large-v2-q5".to_string(),
                display_name: "Whisper Large-v2 (Q5_0)".to_string(),
                kind: ModelKind::AsrJapanese,
                tier: HardwareTier::Enthusiast,
                file_name: "ggml-large-v2-q5_0.bin".to_string(),
                size_bytes: 1_080_000_000,
                min_ram_mb: 6_144,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main/ggml-large-v2-q5_0.bin".to_string(),
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v2-q5_0.bin".to_string(),
                ],
                description: "WhisperJAV 主力模型，完整 32 层解码器，抗幻觉最稳".to_string(),
            },
            ModelSpec {
                id: "kotoba-whisper-v2-q5".to_string(),
                display_name: "Kotoba-Whisper v2.0".to_string(),
                kind: ModelKind::AsrJapanese,
                tier: HardwareTier::Standard,
                file_name: "ggml-kotoba-whisper-v2.0.bin".to_string(),
                size_bytes: 1_516_000_000,
                min_ram_mb: 4_096,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/kotoba-tech/kotoba-whisper-v2.0-ggml/resolve/main/ggml-kotoba-whisper-v2.0.bin".to_string(),
                    "https://huggingface.co/kotoba-tech/kotoba-whisper-v2.0-ggml/resolve/main/ggml-kotoba-whisper-v2.0.bin".to_string(),
                ],
                description: "日语专精微调，日常对话快且自然".to_string(),
            },
            ModelSpec {
                id: "whisper-large-v3-turbo-q8".to_string(),
                display_name: "Whisper Large-v3-Turbo (Q8_0)".to_string(),
                kind: ModelKind::AsrJapanese,
                tier: HardwareTier::Standard,
                file_name: "ggml-large-v3-turbo-q8_0.bin".to_string(),
                size_bytes: 874_000_000,
                min_ram_mb: 6_144,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin".to_string(),
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin".to_string(),
                ],
                description: "极速 4 层解码器，清晰人声极快，嘈杂音较易出幻觉".to_string(),
            },
            ModelSpec {
                id: "whisper-small-q5".to_string(),
                display_name: "Whisper Small (Q5_1)".to_string(),
                kind: ModelKind::AsrJapanese,
                tier: HardwareTier::CpuFallback,
                file_name: "ggml-small-q5_1.bin".to_string(),
                size_bytes: 190_000_000,
                min_ram_mb: 2_048,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin".to_string(),
                    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin".to_string(),
                ],
                description: "超轻量模型，无独显纯 CPU 兜底".to_string(),
            },
            ModelSpec {
                id: "sakura-7b-qwen2.5-iq4xs".to_string(),
                display_name: "SakuraLLM 7B (IQ4_XS)".to_string(),
                kind: ModelKind::TranslatorJaZh,
                tier: HardwareTier::Standard,
                file_name: "sakura-7b-qwen2.5-v1.0-iq4xs.gguf".to_string(),
                size_bytes: 4_450_000_000,
                min_ram_mb: 8_192,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/SakuraLLM/Sakura-7B-Qwen2.5-v1.0-GGUF/resolve/main/sakura-7b-qwen2.5-v1.0-iq4xs.gguf".to_string(),
                    "https://huggingface.co/SakuraLLM/Sakura-7B-Qwen2.5-v1.0-GGUF/resolve/main/sakura-7b-qwen2.5-v1.0-iq4xs.gguf".to_string(),
                ],
                description: "日译中旗舰，上下文连贯、口语自然无审查".to_string(),
            },
            ModelSpec {
                id: "sakura-1.5b-qwen2.5-q4".to_string(),
                display_name: "SakuraLLM 1.5B (FP16)".to_string(),
                kind: ModelKind::TranslatorJaZh,
                tier: HardwareTier::Compact,
                file_name: "sakura-1.5b-qwen2.5-v1.0-fp16.gguf".to_string(),
                size_bytes: 3_090_000_000,
                min_ram_mb: 4_096,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/SakuraLLM/Sakura-1.5B-Qwen2.5-v1.0-GGUF/resolve/main/sakura-1.5b-qwen2.5-v1.0-fp16.gguf".to_string(),
                    "https://huggingface.co/SakuraLLM/Sakura-1.5B-Qwen2.5-v1.0-GGUF/resolve/main/sakura-1.5b-qwen2.5-v1.0-fp16.gguf".to_string(),
                ],
                description: "轻量日译中专精，适合 8GB 内存快速翻译".to_string(),
            },
            ModelSpec {
                id: "qwen2.5-1.5b-instruct-q4".to_string(),
                display_name: "Qwen2.5 1.5B (Q4_K_M)".to_string(),
                kind: ModelKind::TranslatorJaZh,
                tier: HardwareTier::CpuFallback,
                file_name: "qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
                size_bytes: 1_120_000_000,
                min_ram_mb: 4_096,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
                    "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
                ],
                description: "通用超轻量小模型，纯 CPU 设备兜底".to_string(),
            },
            ModelSpec {
                id: "uvr-mdx-kim-vocal-2".to_string(),
                display_name: "UVR MDX-Net 人声分离 (Kim_Vocal_2)".to_string(),
                kind: ModelKind::AudioEnhancement,
                tier: HardwareTier::Standard,
                file_name: "Kim_Vocal_2.onnx".to_string(),
                size_bytes: 66_759_214,
                min_ram_mb: 1_536,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/seanghay/uvr_models/resolve/main/Kim_Vocal_2.onnx".to_string(),
                    "https://hf-mirror.com/Derur/UVR-models/resolve/main/Kim_Vocal_2.onnx".to_string(),
                    "https://huggingface.co/seanghay/uvr_models/resolve/main/Kim_Vocal_2.onnx".to_string(),
                ],
                description: "ONNX 强力剥离 BGM 与伴奏，嘈杂/重配乐视频专用".to_string(),
            },
            ModelSpec {
                id: "rnnoise-sh".to_string(),
                display_name: "RNNoise 神经语音降噪 (sh.rnnn)".to_string(),
                kind: ModelKind::AudioEnhancement,
                tier: HardwareTier::CpuFallback,
                file_name: "sh.rnnn".to_string(),
                size_bytes: 120_000,
                min_ram_mb: 64,
                sha256: None,
                mirror_urls: vec![
                    "https://hf-mirror.com/thepytales/rnnoise-somnolent-hogwash-lora-edition/resolve/main/sh.rnnn".to_string(),
                    "https://huggingface.co/thepytales/rnnoise-somnolent-hogwash-lora-edition/resolve/main/sh.rnnn".to_string(),
                    "https://raw.githubusercontent.com/richardpl/arnndn-models/master/sh.rnnn".to_string(),
                ],
                description: "超轻量 RNN 语音降噪，抑制环境白噪、风声与底噪".to_string(),
            },
        ]
    }

    /// Finds a model spec in the default catalog by its unique `id`.
    pub fn find_by_id(model_id: &str) -> Option<ModelSpec> {
        Self::default_japanese_catalog()
            .into_iter()
            .find(|m| m.id == model_id)
    }

    /// Returns the exact 3 recommended models (1 VAD + 1 Japanese ASR + 1 JA->ZH Translator)
    /// tailored to the given [`HardwareTier`].
    pub fn recommended_bundle(tier: HardwareTier) -> Vec<ModelSpec> {
        let ids: [&str; 3] = match tier {
            HardwareTier::Enthusiast => [
                "silero-vad-v6",
                "whisper-large-v2-q5",
                "sakura-7b-qwen2.5-iq4xs",
            ],
            HardwareTier::Standard => [
                "silero-vad-v6",
                "kotoba-whisper-v2-q5",
                "sakura-7b-qwen2.5-iq4xs",
            ],
            HardwareTier::Compact => [
                "silero-vad-v6",
                "kotoba-whisper-v2-q5",
                "sakura-1.5b-qwen2.5-q4",
            ],
            HardwareTier::CpuFallback => [
                "silero-vad-v6",
                "whisper-small-q5",
                "qwen2.5-1.5b-instruct-q4",
            ],
        };

        let catalog = Self::default_japanese_catalog();
        ids.into_iter()
            .filter_map(|id| catalog.iter().find(|m| m.id == id).cloned())
            .collect()
    }
}
