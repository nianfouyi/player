use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use av_ai_engine::{
    LlamaCliTranslatorEngine, MockAsrEngine, MockTranslatorEngine, WhisperCliAsrEngine,
};
use av_audio_pipeline::{EnergyVadEngine, FfmpegAudioExtractor};
use av_core_types::{
    AsrEngine, AudioExtractor, AvError, AvResult, CoverageMap, DownloadProgress, GpuBackend,
    HardwareProfile, MediaSessionInfo, ModelKind, ModelSpec, PipelineConfig, SchedulerEvent,
    SubtitleSegment, TranslatorEngine, VadEngine,
};
use av_model_manager::{HardwareProbe, ModelManager, ModelRegistry};
use av_scheduler::{SeekFirstScheduler, SubtitleCache};
use directories::ProjectDirs;
use tokio::sync::broadcast;

/// Runtime singleton holding the active Seek-First scheduler, model manager, and hardware profile.
pub struct AvPlayerBackend {
    pub scheduler: Arc<SeekFirstScheduler>,
    pub model_manager: Arc<ModelManager>,
    pub hardware: HardwareProfile,
    pub use_mock_engines: bool,
    pub asr_cli: Option<Arc<WhisperCliAsrEngine>>,
    pub config_path: PathBuf,
}

static BACKEND: OnceLock<RwLock<Option<Arc<AvPlayerBackend>>>> = OnceLock::new();

fn backend_slot() -> &'static RwLock<Option<Arc<AvPlayerBackend>>> {
    BACKEND.get_or_init(|| RwLock::new(None))
}

fn get_backend() -> AvResult<Arc<AvPlayerBackend>> {
    let guard = backend_slot()
        .read()
        .map_err(|e| AvError::Storage(format!("Backend lock poisoned: {e}")))?;
    guard.as_ref().cloned().ok_or_else(|| {
        AvError::InvalidInput("Backend not initialized. Call init_backend() first.".into())
    })
}

fn resolve_data_dir(app_data_dir: &str) -> PathBuf {
    let trimmed = app_data_dir.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    if let Some(proj) = ProjectDirs::from("com", "kotosub", "kotosub") {
        return proj.data_local_dir().to_path_buf();
    }
    std::env::temp_dir().join("kotosub")
}

/// Automatically migrates downloaded models, saved settings (`config.json`), and subtitle cache
/// from legacy `av_player` / `com.avplayer.avPlayerDesktop` directories into the new KotoSub
/// data directory on first launch after renaming, using instant same-volume moves.
fn migrate_legacy_data_dir_if_needed(target_dir: &Path) {
    let mut legacy_candidates: Vec<PathBuf> = Vec::new();

    if let Some(parent) = target_dir.parent() {
        // macOS: ~/Library/Application Support/com.avplayer.avPlayerDesktop
        legacy_candidates.push(parent.join("com.avplayer.avPlayerDesktop"));
        // Linux: ~/.local/share/com.avplayer.av_player_desktop
        legacy_candidates.push(parent.join("com.avplayer.av_player_desktop"));
        if let Some(grandparent) = parent.parent() {
            // Windows: %APPDATA%\com.avplayer\av_player_desktop
            legacy_candidates.push(grandparent.join("com.avplayer").join("av_player_desktop"));
        }
    }
    if let Some(proj) = ProjectDirs::from("com", "avplayer", "av_player") {
        legacy_candidates.push(proj.data_local_dir().to_path_buf());
    }

    const MIGRATE_ENTRIES: &[&str] = &[
        "models",
        "config.json",
        "subtitle_cache.sqlite",
        "subtitle_cache.sqlite-wal",
        "subtitle_cache.sqlite-shm",
    ];

    for legacy_dir in legacy_candidates {
        if legacy_dir == target_dir || !legacy_dir.exists() {
            continue;
        }
        let mut migrated_any = false;
        for entry in MIGRATE_ENTRIES {
            let src = legacy_dir.join(entry);
            let dst = target_dir.join(entry);
            if src.exists() && !dst.exists() {
                if let Err(err) = std::fs::rename(&src, &dst) {
                    tracing::warn!(
                        src = %src.display(),
                        dst = %dst.display(),
                        error = %err,
                        "Failed to migrate legacy data entry"
                    );
                } else {
                    migrated_any = true;
                }
            }
        }
        if migrated_any {
            tracing::info!(
                from = %legacy_dir.display(),
                to = %target_dir.display(),
                "Migrated legacy app data into KotoSub data directory"
            );
            break;
        }
    }
}

/// Initializes (or re-initializes) the Rust player backend with SQLite cache,
/// model manager, hardware-aware default config, and real or mock inference engines.
pub fn init_backend(app_data_dir: String, use_mock_engines: bool) -> AvResult<HardwareProfile> {
    let base_dir = resolve_data_dir(&app_data_dir);
    std::fs::create_dir_all(&base_dir)?;
    migrate_legacy_data_dir_if_needed(&base_dir);

    let models_dir = base_dir.join("models");
    let db_path = base_dir.join("subtitle_cache.sqlite");
    let config_path = base_dir.join("config.json");

    let hardware = HardwareProbe::detect();
    let model_manager = Arc::new(ModelManager::new(models_dir.clone()));
    let cache = Arc::new(SubtitleCache::open(&db_path)?);

    let config = load_persisted_config(&config_path, hardware.recommended_memory_mode);

    let extractor: Arc<dyn AudioExtractor> =
        Arc::new(FfmpegAudioExtractor::new().with_models_dir(models_dir));
    let vad: Arc<dyn VadEngine> = Arc::new(EnergyVadEngine::new());

    let use_gpu = hardware.gpu_backend != GpuBackend::CpuOnly;
    let (asr, asr_cli, translator): (
        Arc<dyn AsrEngine>,
        Option<Arc<WhisperCliAsrEngine>>,
        Arc<dyn TranslatorEngine>,
    ) = if use_mock_engines {
        (
            Arc::new(MockAsrEngine::new()),
            None,
            Arc::new(MockTranslatorEngine::new()),
        )
    } else {
        let cli = Arc::new(WhisperCliAsrEngine::from_env(use_gpu));
        let asr_dyn: Arc<dyn AsrEngine> = Arc::clone(&cli) as Arc<dyn AsrEngine>;
        (
            asr_dyn,
            Some(cli),
            Arc::new(LlamaCliTranslatorEngine::from_env(use_gpu, 4096)),
        )
    };

    let scheduler = Arc::new(SeekFirstScheduler::new(
        extractor, vad, asr, translator, cache, config,
    ));

    let instance = Arc::new(AvPlayerBackend {
        scheduler,
        model_manager,
        hardware: hardware.clone(),
        use_mock_engines,
        asr_cli,
        config_path,
    });

    let mut guard = backend_slot()
        .write()
        .map_err(|e| AvError::Storage(format!("Backend lock poisoned: {e}")))?;
    if let Some(prev) = guard.take() {
        prev.scheduler.shutdown();
    }
    *guard = Some(instance);

    Ok(hardware)
}

/// Probes host CPU/RAM/GPU capabilities without requiring backend initialization.
pub fn detect_hardware() -> HardwareProfile {
    HardwareProbe::detect()
}

/// Lists all cataloged models together with their local installation status.
pub fn list_models() -> AvResult<Vec<(ModelSpec, DownloadProgress)>> {
    let backend = get_backend()?;
    Ok(backend.model_manager.list_statuses())
}

/// Returns the recommended VAD + Japanese ASR + Ja->Zh LLM model bundle for the host hardware tier.
pub fn recommended_models() -> AvResult<Vec<ModelSpec>> {
    let tier = backend_slot()
        .read()
        .ok()
        .and_then(|g| g.as_ref().map(|b| b.hardware.tier))
        .unwrap_or_else(|| HardwareProbe::detect().tier);
    Ok(ModelRegistry::recommended_bundle(tier))
}

/// Downloads a cataloged model with mirror fallback and returns its local file path.
pub async fn download_model(model_id: String) -> AvResult<String> {
    download_model_with_progress(model_id, None).await
}

/// Downloads a cataloged model while streaming real [`DownloadProgress`] updates.
pub async fn download_model_with_progress(
    model_id: String,
    progress_tx: Option<tokio::sync::mpsc::Sender<DownloadProgress>>,
) -> AvResult<String> {
    let backend = get_backend()?;
    let path = backend
        .model_manager
        .download_model(&model_id, progress_tx)
        .await?;
    Ok(path.to_string_lossy().to_string())
}

/// Imports a pre-downloaded local model file into the managed models directory.
pub fn import_offline_model(model_id: String, source_path: String) -> AvResult<String> {
    let backend = get_backend()?;
    let path = backend
        .model_manager
        .import_offline_model(&model_id, Path::new(&source_path))?;
    Ok(path.to_string_lossy().to_string())
}

/// Scans a local directory for files matching cataloged offline models and imports them.
pub fn import_offline_directory(directory_path: String) -> AvResult<Vec<ModelSpec>> {
    let backend = get_backend()?;
    let dir = Path::new(&directory_path);
    if !dir.is_dir() {
        return Err(AvError::InvalidInput(format!(
            "Offline import path is not a directory: {}",
            directory_path
        )));
    }

    let entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| p.is_file())
        .collect();

    let mut imported = Vec::new();
    for spec in backend.model_manager.catalog().to_vec() {
        let target_name = spec.file_name.to_lowercase();
        if let Some(matched) = entries.iter().find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.to_lowercase() == target_name)
                .unwrap_or(false)
        }) {
            backend
                .model_manager
                .import_offline_model(&spec.id, matched)?;
            imported.push(spec);
        }
    }
    Ok(imported)
}

/// Removes a locally installed model from disk.
pub fn delete_model(model_id: String) -> AvResult<()> {
    let backend = get_backend()?;
    backend.model_manager.delete_model(&model_id)
}

/// Shuts down the active video session scheduler cleanly (keeping models warm across video switches).
pub fn close_session() -> AvResult<()> {
    let backend = get_backend()?;
    backend.scheduler.shutdown();
    Ok(())
}

/// Shuts down the scheduler AND unloads resident ASR + LLM models (`whisper-server` / `llama-server`)
/// cleanly when the application exits.
pub async fn shutdown_backend() {
    let backend = backend_slot()
        .write()
        .ok()
        .and_then(|mut guard| guard.take());
    if let Some(backend) = backend {
        backend.scheduler.shutdown_and_unload().await;
    }
}

/// Returns the managed local models directory path.
pub fn models_dir() -> AvResult<String> {
    let backend = get_backend()?;
    Ok(backend.model_manager.models_dir().to_string_lossy().to_string())
}

/// Opens a local video file in the Seek-First scheduler, automatically resolving
/// installed Silero VAD, Japanese ASR, and Ja->Zh LLM model paths from the model manager.
pub async fn open_video(file_path: String) -> AvResult<MediaSessionInfo> {
    let backend = get_backend()?;
    let (vad_model_path, asr_model_path, llm_model_path) =
        resolve_installed_model_paths(&backend);
    if let Some(ref asr_cli) = backend.asr_cli {
        asr_cli.set_vad_model_path(vad_model_path.clone()).await;
    }
    backend
        .scheduler
        .open_video(Path::new(&file_path), asr_model_path, llm_model_path)
        .await
}

/// Reports periodic video playback position (ms) to keep Seek-First anchor and resume cache current.
pub fn notify_playback_position(position_ms: u64) -> AvResult<()> {
    let backend = get_backend()?;
    backend.scheduler.notify_playback_position(position_ms);
    Ok(())
}

/// Reports a user seek event (ms), triggering 800ms debounced P0 preemption when targeting a pending chunk.
pub fn notify_seek(position_ms: u64) -> AvResult<()> {
    let backend = get_backend()?;
    backend.scheduler.notify_seek(position_ms);
    Ok(())
}

/// Returns the active `PipelineConfig`.
pub fn get_config() -> AvResult<PipelineConfig> {
    let backend = get_backend()?;
    Ok(backend.scheduler.get_config())
}

/// Replaces the active `PipelineConfig`, persists it to `config.json`, and wakes the scheduler.
pub fn update_config(config: PipelineConfig) -> AvResult<()> {
    let backend = get_backend()?;
    if let Err(err) = save_persisted_config(&backend.config_path, &config) {
        tracing::warn!(
            path = %backend.config_path.display(),
            error = %err,
            "Failed persisting PipelineConfig to disk"
        );
    }
    backend.scheduler.update_config(config);
    Ok(())
}

fn load_persisted_config(
    config_path: &Path,
    recommended_memory_mode: av_core_types::MemoryMode,
) -> PipelineConfig {
    if let Ok(raw) = std::fs::read_to_string(config_path) {
        if let Ok(mut parsed) = serde_json::from_str::<PipelineConfig>(&raw) {
            // Timing offset is per-video; start fresh at 0ms while keeping all user preferences.
            parsed.subtitle_offset_ms = 0;
            return parsed;
        }
    }
    let mut cfg = PipelineConfig::default();
    cfg.memory_mode = recommended_memory_mode;
    cfg
}

fn save_persisted_config(config_path: &Path, config: &PipelineConfig) -> AvResult<()> {
    if let Some(parent) = config_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut to_save = config.clone();
    to_save.subtitle_offset_ms = 0;
    let payload = serde_json::to_string_pretty(&to_save)?;
    let tmp_path = config_path.with_extension("json.tmp");
    std::fs::write(&tmp_path, payload)?;
    std::fs::rename(&tmp_path, config_path)?;
    Ok(())
}

/// Returns all currently available bilingual subtitle segments for the open video.
pub fn get_segments() -> AvResult<Vec<SubtitleSegment>> {
    let backend = get_backend()?;
    Ok(backend.scheduler.get_segments())
}

/// Returns the active session's chunk readiness map for rendering the 3px coverage bar.
pub fn get_coverage() -> AvResult<Option<CoverageMap>> {
    let backend = get_backend()?;
    Ok(backend.scheduler.get_coverage())
}

/// Manually edits a subtitle cue's Japanese/Chinese text and persists the change to SQLite.
pub fn edit_segment(
    segment_id: String,
    ja_text: String,
    zh_text: Option<String>,
) -> AvResult<SubtitleSegment> {
    let backend = get_backend()?;
    backend
        .scheduler
        .edit_segment(&segment_id, ja_text, zh_text)
}

/// Marks a specific chunk as `Pending` to force re-transcription/re-translation.
pub fn reprocess_chunk(chunk_index: u32) -> AvResult<()> {
    let backend = get_backend()?;
    backend.scheduler.reprocess_chunk(chunk_index)
}

/// Exports the active session's subtitles to `.srt` (defaults to `<video_stem>.ja-zh.srt`).
pub fn export_srt(output_path: Option<String>) -> AvResult<String> {
    let backend = get_backend()?;
    let path_ref = output_path.as_deref().map(Path::new);
    let written = backend.scheduler.export_srt(path_ref)?;
    Ok(written.to_string_lossy().to_string())
}

/// Subscribes to real-time `SchedulerEvent` updates (`CoverageUpdated`, `SegmentsReady`, `StatusMessage`, `AutoExported`).
pub fn subscribe_events() -> AvResult<broadcast::Receiver<SchedulerEvent>> {
    let backend = get_backend()?;
    Ok(backend.scheduler.subscribe())
}

fn resolve_installed_model_paths(
    backend: &AvPlayerBackend,
) -> (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) {
    let cfg = backend.scheduler.get_config();
    let mut candidates = ModelRegistry::recommended_bundle(backend.hardware.tier);
    candidates.extend(ModelRegistry::default_japanese_catalog());

    let mut vad_path = backend.model_manager.model_path("silero-vad-v6");
    let mut asr_path = cfg
        .selected_asr_model_id
        .as_deref()
        .and_then(|id| backend.model_manager.model_path(id));
    let mut llm_path = cfg
        .selected_llm_model_id
        .as_deref()
        .and_then(|id| backend.model_manager.model_path(id));

    for spec in candidates {
        match spec.kind {
            ModelKind::Vad if vad_path.is_none() => {
                vad_path = backend.model_manager.model_path(&spec.id);
            }
            ModelKind::AsrJapanese if asr_path.is_none() => {
                asr_path = backend.model_manager.model_path(&spec.id);
            }
            ModelKind::TranslatorJaZh if llm_path.is_none() => {
                llm_path = backend.model_manager.model_path(&spec.id);
            }
            _ => {}
        }
        if vad_path.is_some() && asr_path.is_some() && llm_path.is_some() {
            break;
        }
    }

    (vad_path, asr_path, llm_path)
}
