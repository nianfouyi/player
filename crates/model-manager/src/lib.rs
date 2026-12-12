pub mod hardware;
pub mod manager;
pub mod registry;

pub use hardware::HardwareProbe;
pub use manager::{compute_file_sha256, ModelManager};
pub use registry::ModelRegistry;

#[cfg(test)]
mod tests {
    use super::*;
    use av_core_types::{DownloadState, GpuBackend, HardwareTier, MemoryMode, ModelKind, ModelSpec};
    use std::path::PathBuf;

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{}_{}_{}", prefix, std::process::id(), nanos));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn hardware_tier_classification_matches_specs() {
        // Apple Silicon 32GB -> Enthusiast + Parallel
        let mac_32 = HardwareProbe::classify(
            "macos".into(),
            "aarch64".into(),
            12,
            32_768,
            24_576,
            GpuBackend::AppleMetal,
        );
        assert_eq!(mac_32.tier, HardwareTier::Enthusiast);
        assert_eq!(mac_32.recommended_memory_mode, MemoryMode::Parallel);
        assert!(mac_32.summary.contains("Apple Silicon"));

        // Apple Silicon 16GB -> Standard + Parallel
        let mac_16 = HardwareProbe::classify(
            "macos".into(),
            "aarch64".into(),
            10,
            16_384,
            12_288,
            GpuBackend::AppleMetal,
        );
        assert_eq!(mac_16.tier, HardwareTier::Standard);
        assert_eq!(mac_16.recommended_memory_mode, MemoryMode::Parallel);

        // Apple Silicon 8GB -> Compact + TimeSliced
        let mac_8 = HardwareProbe::classify(
            "macos".into(),
            "aarch64".into(),
            8,
            8_192,
            6_144,
            GpuBackend::AppleMetal,
        );
        assert_eq!(mac_8.tier, HardwareTier::Compact);
        assert_eq!(mac_8.recommended_memory_mode, MemoryMode::TimeSliced);

        // NVIDIA 16GB VRAM -> Enthusiast + Parallel
        let cuda_16 = HardwareProbe::classify(
            "windows".into(),
            "x86_64".into(),
            16,
            32_768,
            16_384,
            GpuBackend::NvidiaCuda,
        );
        assert_eq!(cuda_16.tier, HardwareTier::Enthusiast);
        assert_eq!(cuda_16.recommended_memory_mode, MemoryMode::Parallel);

        // NVIDIA 8GB VRAM -> Standard + TimeSliced (avoids dual-model VRAM OOM)
        let cuda_8 = HardwareProbe::classify(
            "linux".into(),
            "x86_64".into(),
            8,
            16_384,
            8_192,
            GpuBackend::NvidiaCuda,
        );
        assert_eq!(cuda_8.tier, HardwareTier::Standard);
        assert_eq!(cuda_8.recommended_memory_mode, MemoryMode::TimeSliced);

        // CPU-only -> CpuFallback + TimeSliced
        let cpu = HardwareProbe::classify(
            "linux".into(),
            "x86_64".into(),
            8,
            16_384,
            0,
            GpuBackend::CpuOnly,
        );
        assert_eq!(cpu.tier, HardwareTier::CpuFallback);
        assert_eq!(cpu.recommended_memory_mode, MemoryMode::TimeSliced);
    }

    #[test]
    fn recommended_bundle_has_vad_asr_and_translator_for_every_tier() {
        let tiers = [
            HardwareTier::Enthusiast,
            HardwareTier::Standard,
            HardwareTier::Compact,
            HardwareTier::CpuFallback,
        ];

        for tier in tiers {
            let bundle = ModelRegistry::recommended_bundle(tier);
            assert_eq!(bundle.len(), 3, "Tier {:?} must recommend 3 models", tier);
            assert_eq!(
                bundle.iter().filter(|m| m.kind == ModelKind::Vad).count(),
                1
            );
            assert_eq!(
                bundle
                    .iter()
                    .filter(|m| m.kind == ModelKind::AsrJapanese)
                    .count(),
                1
            );
            assert_eq!(
                bundle
                    .iter()
                    .filter(|m| m.kind == ModelKind::TranslatorJaZh)
                    .count(),
                1
            );
            for model in &bundle {
                assert!(
                    model.mirror_urls.len() >= 2,
                    "Model {} should have HF-Mirror and official HuggingFace/GitHub fallback URLs",
                    model.id
                );
                assert!(model.mirror_urls[0].starts_with("https://hf-mirror.com/"));
            }
        }
    }

    #[test]
    fn offline_import_status_and_delete_roundtrip() {
        let dir = unique_temp_dir("av_model_mgr_import");
        let models_dir = dir.join("models");
        let src_file = dir.join("usb_silero_v6.bin");
        std::fs::write(&src_file, b"fake-ggml-model-weights").unwrap();

        let mgr = ModelManager::new(models_dir.clone());
        assert!(mgr.model_path("silero-vad-v6").is_none());

        let installed_path = mgr
            .import_offline_model("silero-vad-v6", &src_file)
            .unwrap();
        assert!(installed_path.exists());
        assert_eq!(mgr.model_path("silero-vad-v6"), Some(installed_path.clone()));

        let statuses = mgr.list_statuses();
        let (_, vad_status) = statuses
            .iter()
            .find(|(spec, _)| spec.id == "silero-vad-v6")
            .unwrap();
        assert_eq!(vad_status.state, DownloadState::Installed);
        assert_eq!(vad_status.downloaded_bytes, 23);

        mgr.delete_model("silero-vad-v6").unwrap();
        assert!(mgr.model_path("silero-vad-v6").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha256_verification_passes_and_rejects_corrupted_file() {
        let dir = unique_temp_dir("av_model_mgr_sha");
        let models_dir = dir.join("models");
        let src_file = dir.join("weights.bin");
        let payload = b"verified-model-payload-12345";
        std::fs::write(&src_file, payload).unwrap();

        let expected_sha = compute_file_sha256(&src_file).unwrap();
        assert_eq!(expected_sha.len(), 64);

        // Spec with matching SHA-256 succeeds.
        let good_spec = ModelSpec {
            id: "test-model".to_string(),
            display_name: "Test Model".to_string(),
            kind: ModelKind::Vad,
            tier: HardwareTier::CpuFallback,
            file_name: "test_model.bin".to_string(),
            size_bytes: payload.len() as u64,
            min_ram_mb: 128,
            sha256: Some(expected_sha),
            mirror_urls: vec![],
            description: "Test".to_string(),
        };
        let mgr_good = ModelManager::with_catalog(models_dir.clone(), vec![good_spec]);
        let dst = mgr_good
            .import_offline_model("test-model", &src_file)
            .unwrap();
        assert!(dst.exists());

        // Spec with wrong SHA-256 fails and does not leave a final file.
        let models_dir_bad = dir.join("models_bad");
        let bad_spec = ModelSpec {
            id: "test-model-bad".to_string(),
            display_name: "Test Model Bad".to_string(),
            kind: ModelKind::Vad,
            tier: HardwareTier::CpuFallback,
            file_name: "test_model_bad.bin".to_string(),
            size_bytes: payload.len() as u64,
            min_ram_mb: 128,
            sha256: Some("0".repeat(64)),
            mirror_urls: vec![],
            description: "Test".to_string(),
        };
        let mgr_bad = ModelManager::with_catalog(models_dir_bad, vec![bad_spec]);
        let err = mgr_bad.import_offline_model("test-model-bad", &src_file);
        assert!(err.is_err());
        assert!(mgr_bad.model_path("test-model-bad").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
