pub mod api;

pub use api::*;

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use av_core_types::{BilingualLayout, PresetMode, SensitivityLevel, TranslationStyle};

    use super::*;

    static BACKEND_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn backend_init_and_config_update_roundtrip() {
        let _guard = BACKEND_TEST_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "av_bridge_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let hw = init_backend(dir.to_string_lossy().to_string(), true).unwrap();
        assert!(hw.cpu_cores >= 1);

        let detected = detect_hardware();
        assert_eq!(detected.os, hw.os);

        let models = list_models().unwrap();
        assert!(!models.is_empty());

        let recommended = recommended_models().unwrap();
        assert!(!recommended.is_empty());

        let mut cfg = get_config().unwrap();
        assert_eq!(cfg.memory_mode, hw.recommended_memory_mode);

        cfg.preset = PresetMode::Fidelity;
        cfg.sensitivity = SensitivityLevel::Aggressive;
        cfg.translation_style = TranslationStyle::Concise;
        cfg.bilingual_layout = BilingualLayout::ZhOnly;
        cfg.subtitle_offset_ms = -200;
        cfg.incognito_mode = true;
        cfg.selected_asr_model_id = Some("whisper-large-v2-q5".to_string());

        update_config(cfg.clone()).unwrap();

        let fetched = get_config().unwrap();
        assert_eq!(fetched.preset, PresetMode::Fidelity);
        assert_eq!(fetched.sensitivity, SensitivityLevel::Aggressive);
        assert_eq!(fetched.translation_style, TranslationStyle::Concise);
        assert_eq!(fetched.bilingual_layout, BilingualLayout::ZhOnly);
        assert_eq!(fetched.subtitle_offset_ms, -200);
        assert!(fetched.incognito_mode);
        assert_eq!(
            fetched.selected_asr_model_id.as_deref(),
            Some("whisper-large-v2-q5")
        );

        // Simulate app restart against the same app_data_dir: persisted preferences must survive!
        init_backend(dir.to_string_lossy().to_string(), true).unwrap();
        let reloaded = get_config().unwrap();
        assert_eq!(reloaded.bilingual_layout, BilingualLayout::ZhOnly);
        assert_eq!(reloaded.preset, PresetMode::Fidelity);
        assert_eq!(reloaded.sensitivity, SensitivityLevel::Aggressive);
        assert_eq!(reloaded.translation_style, TranslationStyle::Concise);
        assert!(reloaded.incognito_mode);
        assert_eq!(
            reloaded.selected_asr_model_id.as_deref(),
            Some("whisper-large-v2-q5")
        );
        // Per-video timing offset resets cleanly to 0 on fresh app launch.
        assert_eq!(reloaded.subtitle_offset_ms, 0);

        assert!(get_segments().unwrap().is_empty());
        assert!(get_coverage().unwrap().is_none());
        let _rx = subscribe_events().unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_av_player_data_dir_into_kotosub() {
        let _guard = BACKEND_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!(
            "kotosub_migrate_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let legacy_dir = root.join("com.avplayer.avPlayerDesktop");
        let new_dir = root.join("com.kotosub.desktop");
        std::fs::create_dir_all(legacy_dir.join("models")).unwrap();
        std::fs::write(legacy_dir.join("models").join("dummy.bin"), b"ok").unwrap();

        let mut legacy_cfg = av_core_types::PipelineConfig::default();
        legacy_cfg.bilingual_layout = BilingualLayout::ZhOnly;
        std::fs::write(
            legacy_dir.join("config.json"),
            serde_json::to_vec(&legacy_cfg).unwrap(),
        )
        .unwrap();

        init_backend(new_dir.to_string_lossy().to_string(), true).unwrap();
        assert!(new_dir.join("models").join("dummy.bin").exists());
        assert_eq!(get_config().unwrap().bilingual_layout, BilingualLayout::ZhOnly);

        let _ = std::fs::remove_dir_all(&root);
    }
}
