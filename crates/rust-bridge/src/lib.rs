pub mod api;

pub use api::*;

#[cfg(test)]
mod tests {
    use av_core_types::{BilingualLayout, PresetMode, SensitivityLevel, TranslationStyle};

    use super::*;

    #[test]
    fn backend_init_and_config_update_roundtrip() {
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
        cfg.bilingual_layout = BilingualLayout::JaTopZhBottom;
        cfg.subtitle_offset_ms = -200;
        cfg.incognito_mode = true;

        update_config(cfg.clone()).unwrap();

        let fetched = get_config().unwrap();
        assert_eq!(fetched.preset, PresetMode::Fidelity);
        assert_eq!(fetched.sensitivity, SensitivityLevel::Aggressive);
        assert_eq!(fetched.translation_style, TranslationStyle::Concise);
        assert_eq!(fetched.bilingual_layout, BilingualLayout::JaTopZhBottom);
        assert_eq!(fetched.subtitle_offset_ms, -200);
        assert!(fetched.incognito_mode);

        assert!(get_segments().unwrap().is_empty());
        assert!(get_coverage().unwrap().is_none());
        let _rx = subscribe_events().unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }
}
