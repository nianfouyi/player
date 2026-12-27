use std::cmp::Reverse;
use std::collections::HashMap;
use std::future::Future;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use av_audio_pipeline::{clamp_audio_by_vad, normalize_rms, ClampedSpeechSegment};
use av_core_types::{
    AsrEngine, AudioExtractor, AvError, AvResult, ContextPair, CoverageMap, CoverageState,
    MediaFingerprint, MediaSessionInfo, MemoryMode, PipelineConfig, RawAsrSegment, SchedulerEvent,
    SensitivityLevel, SubtitleSegment, SubtitleStatus, TranslationContext, TranslatorEngine,
    VadEngine,
};
use av_subtitle_sanitizer::{
    hallucinations::normalize_for_dedup, srt::export_srt as format_srt, SanitizerConfig,
    SubtitleSanitizer,
};
use tokio::sync::{broadcast, Notify};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::cache::SubtitleCache;
use crate::chunking::{find_optimal_silence_split_ms, trim_chunk_samples_to_end_ms};
use crate::fingerprint::{compute_media_fingerprint, find_existing_subtitle};
use crate::priority::{select_next_chunk, ChunkPriority};

const BROADCAST_CAPACITY: usize = 256;
const TARGET_AUDIO_RMS: f32 = 0.1;
const ADAPTIVE_SPLIT_LOOKBACK_MS: u64 = 4_000;
const ADAPTIVE_SPLIT_LOOKAHEAD_MS: u64 = 4_000;
const ADAPTIVE_MIN_CHUNK_MS: u64 = 12_000;
const ADAPTIVE_MIN_NEXT_CHUNK_MS: u64 = 6_000;
const SLIDING_CONTEXT_WINDOW: usize = 5;
const VAD_COALESCE_MAX_GAP_MS: u64 = 1_200;
const VAD_COALESCE_MAX_MERGED_MS: u64 = 16_000;
const TRANSLATE_MIN_BATCH_SIZE: usize = 4;
const TRANSLATE_TARGET_BATCH_SIZE: usize = 6;
const TRANSLATE_MAX_BATCH_SIZE: usize = 8;
const SEMANTIC_PAUSE_BREAK_MS: u64 = 1_200;
const TRANSLATE_LOOKAHEAD_LINES: usize = 2;
const ASR_ROLLING_CONTEXT_MAX_GAP_MS: u64 = 20_000;
const ASR_ROLLING_CONTEXT_MAX_CHARS: usize = 80;
const SCENE_MEMO_RECENT_PAIRS: usize = 16;
const CROSS_CHUNK_SEAM_WINDOW_MS: u64 = 3_500;
const POSITION_SAVE_INTERVAL: Duration = Duration::from_secs(5);
const POSITION_SAVE_DELTA_MS: u64 = 5_000;

struct ActiveSession {
    session_id: String,
    file_path: PathBuf,
    fingerprint: MediaFingerprint,
    duration_ms: u64,
    asr_model_path: Option<PathBuf>,
    llm_model_path: Option<PathBuf>,
    coverage: CoverageMap,
    segments: Vec<SubtitleSegment>,
    scene_memo: Option<String>,
    chunks_since_memo_update: u32,
    anchor_ms: u64,
    last_saved_pos_ms: u64,
    last_saved_at: Instant,
    auto_exported: bool,
    last_enhancement_warning: Option<String>,
    session_cancel: CancellationToken,
}

#[derive(Clone)]
struct RunningJob {
    chunk_index: u32,
    priority: ChunkPriority,
    cancel: CancellationToken,
}

#[derive(Clone)]
struct WorkerContext {
    extractor: Arc<dyn AudioExtractor>,
    vad: Arc<dyn VadEngine>,
    asr: Arc<dyn AsrEngine>,
    translator: Arc<dyn TranslatorEngine>,
    cache: Arc<SubtitleCache>,
    state: Arc<RwLock<Option<ActiveSession>>>,
    config: Arc<RwLock<PipelineConfig>>,
    events_tx: broadcast::Sender<SchedulerEvent>,
    wake_notify: Arc<Notify>,
    running_job: Arc<Mutex<Option<RunningJob>>>,
    shutdown_requested: Arc<AtomicBool>,
}

/// Seek-First subtitle scheduling engine coordinating extraction, VAD clamping,
/// defensive Japanese ASR, sanitization, contextual Chinese translation, and SQLite caching.
pub struct SeekFirstScheduler {
    extractor: Arc<dyn AudioExtractor>,
    vad: Arc<dyn VadEngine>,
    asr: Arc<dyn AsrEngine>,
    translator: Arc<dyn TranslatorEngine>,
    cache: Arc<SubtitleCache>,
    state: Arc<RwLock<Option<ActiveSession>>>,
    config: Arc<RwLock<PipelineConfig>>,
    events_tx: broadcast::Sender<SchedulerEvent>,
    wake_notify: Arc<Notify>,
    running_job: Arc<Mutex<Option<RunningJob>>>,
    seek_debounce_token: Mutex<Option<CancellationToken>>,
    worker_handle: Mutex<Option<JoinHandle<()>>>,
    shutdown_requested: Arc<AtomicBool>,
}

impl SeekFirstScheduler {
    pub fn new(
        extractor: Arc<dyn AudioExtractor>,
        vad: Arc<dyn VadEngine>,
        asr: Arc<dyn AsrEngine>,
        translator: Arc<dyn TranslatorEngine>,
        cache: Arc<SubtitleCache>,
        config: PipelineConfig,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            extractor,
            vad,
            asr,
            translator,
            cache,
            state: Arc::new(RwLock::new(None)),
            config: Arc::new(RwLock::new(config)),
            events_tx,
            wake_notify: Arc::new(Notify::new()),
            running_job: Arc::new(Mutex::new(None)),
            seek_debounce_token: Mutex::new(None),
            worker_handle: Mutex::new(None),
            shutdown_requested: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns a snapshot of the current runtime `PipelineConfig`.
    pub fn get_config(&self) -> PipelineConfig {
        self.config
            .read()
            .map(|c| c.clone())
            .unwrap_or_default()
    }

    /// Updates runtime `PipelineConfig` and wakes the background worker.
    pub fn update_config(&self, config: PipelineConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = config;
        }
        self.wake_notify.notify_one();
    }

    /// Opens a media file, restores cached subtitles/chunk progress (unless incognito),
    /// detects existing sidecar subtitles, and launches the Seek-First background worker.
    pub async fn open_video(
        &self,
        file_path: &Path,
        asr_model_path: Option<PathBuf>,
        llm_model_path: Option<PathBuf>,
    ) -> AvResult<MediaSessionInfo> {
        let fingerprint = compute_media_fingerprint(file_path)?;
        let duration_ms = self.extractor.probe_duration_ms(file_path).await?;
        let cfg = self.get_config();

        let mut coverage = CoverageMap::new(duration_ms, cfg.chunk_duration_ms);
        let mut cached_segments = Vec::new();
        let mut initial_anchor_ms = 0u64;

        let file_path_str = file_path.to_string_lossy().to_string();
        let file_name = file_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| file_path_str.clone());

        if !cfg.incognito_mode {
            self.cache
                .upsert_session(&fingerprint, &file_path_str, duration_ms)?;
            let cached = self.cache.load_session_cache(&fingerprint)?;
            initial_anchor_ms = cached.last_position_ms.min(duration_ms);

            let mut restored_bounds = vec![false; coverage.chunks.len()];
            for (idx, chunk) in coverage.chunks.iter_mut().enumerate() {
                if let Some(&saved_state) = cached.chunk_states.get(&chunk.chunk_index) {
                    if matches!(saved_state, CoverageState::Ready | CoverageState::NoSpeech) {
                        chunk.state = saved_state;
                        if let Some(&(saved_start, saved_end)) =
                            cached.chunk_bounds.get(&chunk.chunk_index)
                        {
                            let clamped_end = saved_end.min(duration_ms);
                            if saved_start < clamped_end {
                                chunk.start_ms = saved_start;
                                chunk.end_ms = clamped_end;
                                restored_bounds[idx] = true;
                            }
                        }
                    }
                }
            }

            let chunk_len = coverage.chunks.len();
            for i in 0..chunk_len {
                if !restored_bounds[i] {
                    continue;
                }
                let saved_start = coverage.chunks[i].start_ms;
                let saved_end = coverage.chunks[i].end_ms;
                if i + 1 < chunk_len
                    && !restored_bounds[i + 1]
                    && saved_end < coverage.chunks[i + 1].end_ms
                {
                    coverage.chunks[i + 1].start_ms = saved_end;
                }
                if i > 0
                    && !restored_bounds[i - 1]
                    && saved_start > coverage.chunks[i - 1].start_ms
                {
                    coverage.chunks[i - 1].end_ms = saved_start;
                }
            }
            cached_segments = cached.segments;
            sort_segments(&mut cached_segments);
        }

        let existing_subtitle_path =
            find_existing_subtitle(file_path).map(|p| p.to_string_lossy().to_string());

        // Stop any previous active session cleanly before switching (keep models warm).
        self.shutdown_requested.store(false, Ordering::SeqCst);
        self.stop_active_session();

        let session_id = Uuid::new_v4().to_string();
        let session_cancel = CancellationToken::new();
        let cached_segment_count = cached_segments.len();

        let initial_coverage = coverage.clone();
        let session = ActiveSession {
            session_id: session_id.clone(),
            file_path: file_path.to_path_buf(),
            fingerprint: fingerprint.clone(),
            duration_ms,
            asr_model_path,
            llm_model_path,
            coverage,
            segments: cached_segments,
            scene_memo: None,
            chunks_since_memo_update: 0,
            anchor_ms: initial_anchor_ms,
            last_saved_pos_ms: initial_anchor_ms,
            last_saved_at: Instant::now(),
            auto_exported: false,
            last_enhancement_warning: None,
            session_cancel: session_cancel.clone(),
        };

        {
            let mut guard = self
                .state
                .write()
                .map_err(|e| AvError::Storage(format!("session lock poisoned: {e}")))?;
            *guard = Some(session);
        }

        let _ = self.events_tx.send(SchedulerEvent::CoverageUpdated {
            session_id: session_id.clone(),
            coverage: initial_coverage,
        });

        let ctx = WorkerContext {
            extractor: Arc::clone(&self.extractor),
            vad: Arc::clone(&self.vad),
            asr: Arc::clone(&self.asr),
            translator: Arc::clone(&self.translator),
            cache: Arc::clone(&self.cache),
            state: Arc::clone(&self.state),
            config: Arc::clone(&self.config),
            events_tx: self.events_tx.clone(),
            wake_notify: Arc::clone(&self.wake_notify),
            running_job: Arc::clone(&self.running_job),
            shutdown_requested: Arc::clone(&self.shutdown_requested),
        };

        let sid_for_worker = session_id.clone();
        let handle = tokio::spawn(async move {
            worker_loop(ctx, sid_for_worker, session_cancel).await;
        });

        if let Ok(mut guard) = self.worker_handle.lock() {
            *guard = Some(handle);
        }
        self.wake_notify.notify_one();

        Ok(MediaSessionInfo {
            session_id,
            file_path: file_path_str,
            file_name,
            fingerprint,
            duration_ms,
            existing_subtitle_path,
            cached_segment_count,
        })
    }

    /// Updates the playback anchor and periodically persists resume position to SQLite.
    pub fn notify_playback_position(&self, position_ms: u64) {
        let incognito = self.get_config().incognito_mode;
        let mut to_save: Option<(MediaFingerprint, u64)> = None;

        if let Ok(mut guard) = self.state.write() {
            if let Some(session) = guard.as_mut() {
                let clamped = position_ms.min(session.duration_ms);
                session.anchor_ms = clamped;

                if !incognito
                    && (clamped.abs_diff(session.last_saved_pos_ms) >= POSITION_SAVE_DELTA_MS
                        || session.last_saved_at.elapsed() >= POSITION_SAVE_INTERVAL)
                {
                    session.last_saved_pos_ms = clamped;
                    session.last_saved_at = Instant::now();
                    to_save = Some((session.fingerprint.clone(), clamped));
                }
            }
        }

        if let Some((fp, pos)) = to_save {
            if let Err(err) = self.cache.save_playback_position(&fp, pos) {
                warn!("Failed to persist playback position: {err}");
            }
        }
        self.wake_notify.notify_one();
    }

    /// Updates playback anchor on user seek. If the target chunk is `Pending`, starts an
    /// 800ms (configurable) debounce timer cancelling any previous debounce; on expiry,
    /// preempts any running `P1`/`P2` job so the scheduler jumps immediately to the new `P0`.
    pub fn notify_seek(&self, position_ms: u64) {
        let cfg = self.get_config();
        let mut target_pending = false;
        let mut session_cancel: Option<CancellationToken> = None;
        let mut to_save: Option<(MediaFingerprint, u64)> = None;

        if let Ok(mut guard) = self.state.write() {
            if let Some(session) = guard.as_mut() {
                let clamped = position_ms.min(session.duration_ms);
                session.anchor_ms = clamped;
                session_cancel = Some(session.session_cancel.clone());

                if let Some(target_idx) = session.coverage.chunk_index_for_ms(clamped) {
                    if let Some(chunk) = session.coverage.chunks.get(target_idx as usize) {
                        target_pending = chunk.state == CoverageState::Pending;
                    }
                }

                if !cfg.incognito_mode {
                    session.last_saved_pos_ms = clamped;
                    session.last_saved_at = Instant::now();
                    to_save = Some((session.fingerprint.clone(), clamped));
                }
            }
        }

        if let Some((fp, pos)) = to_save {
            if let Err(err) = self.cache.save_playback_position(&fp, pos) {
                warn!("Failed to persist seek position: {err}");
            }
        }

        // Cancel any previously pending debounce timer.
        if let Ok(mut guard) = self.seek_debounce_token.lock() {
            if let Some(prev) = guard.take() {
                prev.cancel();
            }
        }

        let Some(session_cancel) = session_cancel else {
            return;
        };

        if !target_pending {
            self.wake_notify.notify_one();
            return;
        }

        let debounce_token = CancellationToken::new();
        if let Ok(mut guard) = self.seek_debounce_token.lock() {
            *guard = Some(debounce_token.clone());
        }

        let debounce_ms = cfg.seek_debounce_ms;
        let running_job = Arc::clone(&self.running_job);
        let wake_notify = Arc::clone(&self.wake_notify);

        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                tokio::select! {
                    _ = debounce_token.cancelled() => return,
                    _ = session_cancel.cancelled() => return,
                    _ = tokio::time::sleep(Duration::from_millis(debounce_ms)) => {}
                }

                if let Ok(guard) = running_job.lock() {
                    if let Some(job) = guard.as_ref() {
                        if job.priority != ChunkPriority::P0Immediate {
                            debug!(
                                "Seek debounce expired; preempting {:?} chunk {}",
                                job.priority, job.chunk_index
                            );
                            job.cancel.cancel();
                        }
                    }
                }
                wake_notify.notify_one();
            });
        } else {
            self.wake_notify.notify_one();
        }
    }

    /// Edits a subtitle cue's Japanese/Chinese text, marks it `SubtitleStatus::Edited`,
    /// persists the edit to SQLite (unless incognito), and broadcasts `SegmentsReady`.
    pub fn edit_segment(
        &self,
        segment_id: &str,
        ja_text: String,
        zh_text: Option<String>,
    ) -> AvResult<SubtitleSegment> {
        let incognito = self.get_config().incognito_mode;

        let (updated, fp, session_id, chunk_index, chunk_segments) = {
            let mut guard = self
                .state
                .write()
                .map_err(|e| AvError::Storage(format!("session lock poisoned: {e}")))?;
            let session = guard
                .as_mut()
                .ok_or_else(|| AvError::InvalidInput("No active video session".into()))?;

            let seg = session
                .segments
                .iter_mut()
                .find(|s| s.id == segment_id)
                .ok_or_else(|| {
                    AvError::InvalidInput(format!("Subtitle segment not found: {segment_id}"))
                })?;

            seg.ja_text = ja_text;
            seg.zh_text = zh_text;
            seg.status = SubtitleStatus::Edited;

            let updated = seg.clone();
            let chunk_index = updated.chunk_index;
            let chunk_segments: Vec<SubtitleSegment> = session
                .segments
                .iter()
                .filter(|s| s.chunk_index == chunk_index)
                .cloned()
                .collect();

            (
                updated,
                session.fingerprint.clone(),
                session.session_id.clone(),
                chunk_index,
                chunk_segments,
            )
        };

        if !incognito {
            self.cache.update_segment(
                &fp,
                segment_id,
                &updated.ja_text,
                updated.zh_text.as_deref(),
            )?;
        }

        let _ = self.events_tx.send(SchedulerEvent::SegmentsReady {
            session_id,
            chunk_index,
            segments: chunk_segments,
        });

        Ok(updated)
    }

    /// Marks `chunk_index` as `Pending`, cancels it if currently running, and wakes the worker.
    pub fn reprocess_chunk(&self, chunk_index: u32) -> AvResult<()> {
        let (session_id, coverage_snapshot) = {
            let mut guard = self
                .state
                .write()
                .map_err(|e| AvError::Storage(format!("session lock poisoned: {e}")))?;
            let session = guard
                .as_mut()
                .ok_or_else(|| AvError::InvalidInput("No active video session".into()))?;

            let chunk = session
                .coverage
                .chunks
                .get_mut(chunk_index as usize)
                .ok_or_else(|| {
                    AvError::InvalidInput(format!("Chunk index out of bounds: {chunk_index}"))
                })?;

            chunk.state = CoverageState::Pending;
            session.segments.retain(|s| s.chunk_index != chunk_index);
            session.auto_exported = false;

            (session.session_id.clone(), session.coverage.clone())
        };

        if let Ok(guard) = self.running_job.lock() {
            if let Some(job) = guard.as_ref() {
                if job.chunk_index == chunk_index {
                    job.cancel.cancel();
                }
            }
        }

        let _ = self.events_tx.send(SchedulerEvent::CoverageUpdated {
            session_id,
            coverage: coverage_snapshot,
        });

        self.wake_notify.notify_one();
        Ok(())
    }

    /// Exports all current subtitle segments as an SRT file using the configured layout and offset.
    pub fn export_srt(&self, output_path: Option<&Path>) -> AvResult<PathBuf> {
        let cfg = self.get_config();
        let (media_path, segments) = {
            let guard = self
                .state
                .read()
                .map_err(|e| AvError::Storage(format!("session lock poisoned: {e}")))?;
            let session = guard
                .as_ref()
                .ok_or_else(|| AvError::InvalidInput("No active video session".into()))?;
            (session.file_path.clone(), session.segments.clone())
        };

        let target = output_path
            .map(PathBuf::from)
            .unwrap_or_else(|| default_auto_srt_path(&media_path));

        write_srt_file(&target, &segments, cfg.bilingual_layout, cfg.subtitle_offset_ms)?;
        Ok(target)
    }

    /// Returns all currently available subtitle segments for the active session, sorted by time.
    pub fn get_segments(&self) -> Vec<SubtitleSegment> {
        self.state
            .read()
            .ok()
            .and_then(|guard| guard.as_ref().map(|s| s.segments.clone()))
            .unwrap_or_default()
    }

    /// Returns the active session's `CoverageMap`, if a video is open.
    pub fn get_coverage(&self) -> Option<CoverageMap> {
        self.state
            .read()
            .ok()
            .and_then(|guard| guard.as_ref().map(|s| s.coverage.clone()))
    }

    /// Subscribes to real-time `SchedulerEvent` broadcasts.
    pub fn subscribe(&self) -> broadcast::Receiver<SchedulerEvent> {
        self.events_tx.subscribe()
    }

    /// Stops any running worker task and cancels pending debounce timers.
    /// Keeps resident ASR/LLM models warm across video switches unless
    /// [`unload_models`] or [`shutdown_and_unload`] is explicitly called.
    pub fn shutdown(&self) {
        self.stop_active_session();
    }

    /// Explicitly unloads ASR, LLM, and audio enhancement models (terminating resident
    /// `whisper-server` / `llama-server` processes and ONNX vocal separation sessions on app exit).
    pub async fn unload_models(&self) {
        let (asr_res, llm_res, _) = tokio::join!(
            self.asr.unload_model(),
            self.translator.unload_model(),
            self.extractor.unload_enhancement_models(),
        );
        if let Err(err) = asr_res {
            warn!("Failed to unload ASR model: {err}");
        }
        if let Err(err) = llm_res {
            warn!("Failed to unload translator model: {err}");
        }
    }

    /// Stops any active session worker, awaits its termination, and unloads
    /// both ASR and LLM models cleanly for full backend shutdown.
    pub async fn shutdown_and_unload(&self) {
        self.shutdown_requested.store(true, Ordering::SeqCst);

        if let Ok(mut guard) = self.seek_debounce_token.lock() {
            if let Some(tok) = guard.take() {
                tok.cancel();
            }
        }
        if let Ok(mut guard) = self.running_job.lock() {
            if let Some(job) = guard.take() {
                job.cancel.cancel();
            }
        }
        if let Ok(mut guard) = self.state.write() {
            if let Some(prev) = guard.take() {
                prev.session_cancel.cancel();
            }
        }

        let handle = self
            .worker_handle
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(handle) = handle {
            handle.abort();
            let _ = handle.await;
        }

        self.unload_models().await;
    }

    fn stop_active_session(&self) {
        if let Ok(mut guard) = self.seek_debounce_token.lock() {
            if let Some(tok) = guard.take() {
                tok.cancel();
            }
        }
        if let Ok(mut guard) = self.running_job.lock() {
            if let Some(job) = guard.take() {
                job.cancel.cancel();
            }
        }
        if let Ok(mut guard) = self.state.write() {
            if let Some(prev) = guard.take() {
                prev.session_cancel.cancel();
            }
        }
        if let Ok(mut guard) = self.worker_handle.lock() {
            if let Some(handle) = guard.take() {
                handle.abort();
            }
        }
    }
}

impl Drop for SeekFirstScheduler {
    fn drop(&mut self) {
        self.stop_active_session();
    }
}

struct ChunkTaskSpec {
    file_path: PathBuf,
    fingerprint: MediaFingerprint,
    chunk_index: u32,
    logical_start_ms: u64,
    logical_end_ms: u64,
    can_adapt_end_boundary: bool,
    next_chunk_end_ms: Option<u64>,
    priority: ChunkPriority,
    asr_model_path: Option<PathBuf>,
    llm_model_path: Option<PathBuf>,
}

async fn worker_loop(ctx: WorkerContext, session_id: String, session_cancel: CancellationToken) {
    let mut asr_loaded = false;
    let mut llm_loaded = false;

    loop {
        if session_cancel.is_cancelled() {
            break;
        }

        let cfg = ctx.config.read().map(|c| c.clone()).unwrap_or_default();
        if !cfg.enabled {
            tokio::select! {
                _ = session_cancel.cancelled() => break,
                _ = ctx.wake_notify.notified() => continue,
            }
        }

        let next_task = {
            let Ok(mut guard) = ctx.state.write() else {
                break;
            };
            let Some(session) = guard.as_mut() else {
                break;
            };
            if session.session_id != session_id {
                break;
            }

            if let Some((chunk_index, priority)) =
                select_next_chunk(&session.coverage, session.anchor_ms)
            {
                let idx = chunk_index as usize;
                let (can_adapt_end_boundary, next_chunk_end_ms) =
                    if let Some(next_chunk) = session.coverage.chunks.get(idx + 1) {
                        (
                            next_chunk.state == CoverageState::Pending,
                            Some(next_chunk.end_ms),
                        )
                    } else {
                        (false, None)
                    };
                let chunk = &mut session.coverage.chunks[idx];
                chunk.state = CoverageState::Processing;
                let logical_start_ms = chunk.start_ms;
                let logical_end_ms = chunk.end_ms;
                let coverage_snapshot = session.coverage.clone();

                let _ = ctx.events_tx.send(SchedulerEvent::CoverageUpdated {
                    session_id: session_id.clone(),
                    coverage: coverage_snapshot,
                });

                Some(ChunkTaskSpec {
                    file_path: session.file_path.clone(),
                    fingerprint: session.fingerprint.clone(),
                    chunk_index,
                    logical_start_ms,
                    logical_end_ms,
                    can_adapt_end_boundary,
                    next_chunk_end_ms,
                    priority,
                    asr_model_path: session.asr_model_path.clone(),
                    llm_model_path: session.llm_model_path.clone(),
                })
            } else {
                None
            }
        };

        let Some(task) = next_task else {
            maybe_auto_export(&ctx, &session_id, &cfg);
            tokio::select! {
                _ = session_cancel.cancelled() => break,
                _ = ctx.wake_notify.notified() => continue,
            }
        };

        let job_cancel = session_cancel.child_token();
        if let Ok(mut guard) = ctx.running_job.lock() {
            *guard = Some(RunningJob {
                chunk_index: task.chunk_index,
                priority: task.priority,
                cancel: job_cancel.clone(),
            });
        }

        // Parallel ASR + LLM pre-warming: on the first chunk in Parallel memory mode,
        // load whisper-server and llama-server concurrently so VRAM loading overlaps
        // instead of stalling between Japanese ASR and Chinese translation.
        if cfg.memory_mode == MemoryMode::Parallel && !asr_loaded && !llm_loaded {
            if let (Some(asr_path), Some(llm_path)) =
                (task.asr_model_path.as_ref(), task.llm_model_path.as_ref())
            {
                info!(
                    "Pre-warming ASR and LLM models in parallel: asr={}, llm={}",
                    asr_path.display(),
                    llm_path.display()
                );
                let (asr_res, llm_res) = tokio::select! {
                    biased;
                    _ = session_cancel.cancelled() => {
                        if let Ok(mut guard) = ctx.running_job.lock() {
                            *guard = None;
                        }
                        break;
                    }
                    pair = async {
                        tokio::join!(
                            ctx.asr.load_model(asr_path),
                            ctx.translator.load_model(llm_path),
                        )
                    } => pair,
                };

                match llm_res {
                    Ok(()) => {
                        llm_loaded = true;
                    }
                    Err(err) => {
                        warn!("Parallel LLM pre-warm failed (will retry or fallback to JA): {err}");
                    }
                }

                match asr_res {
                    Ok(()) => {
                        asr_loaded = true;
                    }
                    Err(err) => {
                        if let Ok(mut guard) = ctx.running_job.lock() {
                            *guard = None;
                        }
                        if handle_chunk_error(
                            &ctx,
                            &session_id,
                            task.chunk_index,
                            err,
                            &session_cancel,
                        )
                        .await
                        {
                            break;
                        }
                        continue;
                    }
                }
            }
        }

        let result = process_chunk(
            &ctx,
            &session_id,
            &task,
            &job_cancel,
            &mut asr_loaded,
            &mut llm_loaded,
        )
        .await;

        if let Ok(mut guard) = ctx.running_job.lock() {
            *guard = None;
        }

        match result {
            Ok(()) => {
                let latest_cfg = ctx.config.read().map(|c| c.clone()).unwrap_or_default();
                maybe_auto_export(&ctx, &session_id, &latest_cfg);
            }
            Err(AvError::Cancelled) => {
                if session_cancel.is_cancelled() {
                    break;
                }
                // Preempted by a higher-priority seek: return chunk to Pending and immediately loop.
                set_chunk_state(&ctx, &session_id, task.chunk_index, CoverageState::Pending);
            }
            Err(err) => {
                if handle_chunk_error(
                    &ctx,
                    &session_id,
                    task.chunk_index,
                    err,
                    &session_cancel,
                )
                .await
                {
                    break;
                }
            }
        }
    }

    // Keep models warm across video switches; only unload on explicit shutdown.
    if ctx.shutdown_requested.load(Ordering::SeqCst) {
        let _ = tokio::join!(
            ctx.asr.unload_model(),
            ctx.translator.unload_model(),
            ctx.extractor.unload_enhancement_models(),
        );
    }
}

/// Handles chunk processing errors. Returns `true` if `session_cancel` triggered while paused.
async fn handle_chunk_error(
    ctx: &WorkerContext,
    session_id: &str,
    chunk_index: u32,
    err: AvError,
    session_cancel: &CancellationToken,
) -> bool {
    let err_str = err.to_string();
    warn!("Chunk {} failed: {err_str}", chunk_index);

    if let Some(friendly) = detect_missing_runtime_message(&err_str) {
        // Revert to Pending and pause until user installs the runtime / triggers wake.
        set_chunk_state(ctx, session_id, chunk_index, CoverageState::Pending);
        let _ = ctx.events_tx.send(SchedulerEvent::StatusMessage {
            session_id: session_id.to_string(),
            level: "error".to_string(),
            message: friendly,
        });
        return tokio::select! {
            _ = session_cancel.cancelled() => true,
            _ = ctx.wake_notify.notified() => false,
        };
    }

    set_chunk_state(ctx, session_id, chunk_index, CoverageState::Failed);
    let _ = ctx.events_tx.send(SchedulerEvent::StatusMessage {
        session_id: session_id.to_string(),
        level: "error".to_string(),
        message: format!("片段 {} 处理失败：{err_str}", chunk_index),
    });
    false
}

/// Recognizes missing local runtime/model errors (`whisper-server`, `whisper-cli`,
/// `llama-server`, `llama-completion`, `llama-cli`, `ffmpeg`, or unloaded ASR model)
/// and returns a user-facing diagnostic message.
pub fn detect_missing_runtime_message(err_str: &str) -> Option<String> {
    if err_str.contains("ASR model is not loaded") {
        return Some("尚未下载日语 ASR 模型，请先在「模型管家」中下载推荐模型包".to_string());
    }

    let lower = err_str.to_lowercase();
    let is_spawn_err = lower.contains("failed to spawn")
        || (lower.contains("not found") && !lower.contains("model"));
    if !is_spawn_err {
        return None;
    }

    if lower.contains("whisper-server") || lower.contains("whisper-cli") {
        return Some(
            "未检测到本地语音识别引擎 whisper-server / whisper-cli，请先安装 whisper-cpp 后重试"
                .to_string(),
        );
    }
    if lower.contains("llama-server")
        || lower.contains("llama-completion")
        || lower.contains("llama-cli")
    {
        return Some(
            "未检测到本地翻译引擎 llama-server / llama-completion / llama-cli，请先安装 llama.cpp 后重试"
                .to_string(),
        );
    }
    if lower.contains("ffmpeg") {
        return Some(format!("未检测到本地音视频解码工具 ffmpeg：{err_str}"));
    }

    None
}

async fn process_chunk(
    ctx: &WorkerContext,
    session_id: &str,
    task: &ChunkTaskSpec,
    job_cancel: &CancellationToken,
    asr_loaded: &mut bool,
    llm_loaded: &mut bool,
) -> AvResult<()> {
    let cfg = ctx.config.read().map(|c| c.clone()).unwrap_or_default();
    let mut chunk_params = cfg.defensive_decoding_params();
    chunk_params.condition_on_previous_text = false;

    // 1. Extract PCM audio (with optional single-pass lookahead for silence-aware adaptive
    // boundary snapping) -> RMS normalize -> optional external VAD speech detection.
    let adaptive_search_range = if task.can_adapt_end_boundary {
        task.next_chunk_end_ms.and_then(|next_end| {
            let search_start_ms = task
                .logical_end_ms
                .saturating_sub(ADAPTIVE_SPLIT_LOOKBACK_MS)
                .max(task.logical_start_ms.saturating_add(ADAPTIVE_MIN_CHUNK_MS));
            let search_end_ms = task
                .logical_end_ms
                .saturating_add(ADAPTIVE_SPLIT_LOOKAHEAD_MS)
                .min(next_end.saturating_sub(ADAPTIVE_MIN_NEXT_CHUNK_MS));
            if search_end_ms > search_start_ms.saturating_add(400) {
                Some((search_start_ms, search_end_ms))
            } else {
                None
            }
        })
    } else {
        None
    };

    let mut effective_logical_end_ms = task.logical_end_ms;
    let extract_logical_end_ms = adaptive_search_range
        .map(|(_, search_end_ms)| search_end_ms)
        .unwrap_or(task.logical_end_ms);

    let mut audio_chunk = run_cancellable(
        job_cancel,
        ctx.extractor.extract_chunk_with_mode(
            &task.file_path,
            task.chunk_index,
            task.logical_start_ms,
            extract_logical_end_ms,
            cfg.chunk_overlap_ms,
            cfg.audio_enhancement,
        ),
    )
    .await?;

    if let Some(warning) = ctx.extractor.take_enhancement_warning() {
        let should_emit = ctx
            .state
            .write()
            .ok()
            .and_then(|mut guard| {
                let session = guard.as_mut()?;
                if session.session_id == session_id
                    && session.last_enhancement_warning.as_deref() != Some(warning.as_str())
                {
                    session.last_enhancement_warning = Some(warning.clone());
                    Some(true)
                } else {
                    Some(false)
                }
            })
            .unwrap_or(false);

        if should_emit {
            let _ = ctx.events_tx.send(SchedulerEvent::StatusMessage {
                session_id: session_id.to_string(),
                level: "warn".to_string(),
                message: warning,
            });
        }
    }

    if job_cancel.is_cancelled() {
        return Err(AvError::Cancelled);
    }

    if audio_chunk.samples.is_empty() {
        finalize_no_speech(
            ctx,
            session_id,
            task,
            effective_logical_end_ms,
            cfg.incognito_mode,
        )?;
        return Ok(());
    }

    normalize_rms(&mut audio_chunk.samples, TARGET_AUDIO_RMS);

    if let Some((search_start_ms, search_end_ms)) = adaptive_search_range {
        if let Some(snapped_end_ms) = find_optimal_silence_split_ms(
            &audio_chunk.samples,
            audio_chunk.sample_rate,
            audio_chunk.extract_start_ms,
            task.logical_end_ms,
            search_start_ms,
            search_end_ms,
        ) {
            if snapped_end_ms != task.logical_end_ms {
                if let Some(updated_coverage) = try_apply_adaptive_boundary(
                    ctx,
                    session_id,
                    task.chunk_index,
                    snapped_end_ms,
                ) {
                    effective_logical_end_ms = snapped_end_ms;
                    debug!(
                        chunk_index = task.chunk_index,
                        nominal_end_ms = task.logical_end_ms,
                        snapped_end_ms,
                        "Adaptive chunking snapped chunk end boundary to silence pause"
                    );
                    let _ = ctx.events_tx.send(SchedulerEvent::CoverageUpdated {
                        session_id: session_id.to_string(),
                        coverage: updated_coverage,
                    });
                }
            }
        }

        audio_chunk.logical_end_ms = effective_logical_end_ms;
        trim_chunk_samples_to_end_ms(
            &mut audio_chunk.samples,
            audio_chunk.sample_rate,
            audio_chunk.extract_start_ms,
            effective_logical_end_ms.saturating_add(cfg.chunk_overlap_ms),
        );

        if audio_chunk.samples.is_empty() {
            finalize_no_speech(
                ctx,
                session_id,
                task,
                effective_logical_end_ms,
                cfg.incognito_mode,
            )?;
            return Ok(());
        }
    }

    let use_internal_vad = ctx.asr.uses_internal_vad();
    let clamped_segments = if use_internal_vad {
        None
    } else {
        let spans = ctx.vad.detect_speech_spans(
            &audio_chunk.samples,
            audio_chunk.sample_rate,
            &chunk_params,
        )?;

        if spans.is_empty() {
            finalize_no_speech(
                ctx,
                session_id,
                task,
                effective_logical_end_ms,
                cfg.incognito_mode,
            )?;
            return Ok(());
        }

        // 2. VAD clamping -> coalesce nearby speech spans.
        let clamped = clamp_audio_by_vad(&audio_chunk, &spans, chunk_params.vad_pad_ms);
        if clamped.is_empty() {
            finalize_no_speech(
                ctx,
                session_id,
                task,
                effective_logical_end_ms,
                cfg.incognito_mode,
            )?;
            return Ok(());
        }
        Some(coalesce_clamped_segments(
            clamped,
            VAD_COALESCE_MAX_GAP_MS,
            VAD_COALESCE_MAX_MERGED_MS,
        ))
    };

    if cfg.memory_mode == MemoryMode::TimeSliced && *llm_loaded {
        let _ = ctx.translator.unload_model().await;
        *llm_loaded = false;
    }

    if !*asr_loaded {
        if let Some(ref model_path) = task.asr_model_path {
            run_cancellable(job_cancel, ctx.asr.load_model(model_path)).await?;
        }
        *asr_loaded = true;
    }

    // Inject safe, high-confidence rolling Japanese context into initial_prompt
    // while keeping condition_on_previous_text locked to false (-mc 0).
    chunk_params.initial_prompt = collect_clean_asr_prompt(
        ctx,
        session_id,
        task.logical_start_ms,
        chunk_params.initial_prompt.as_deref(),
    );

    let mut raw_segments: Vec<RawAsrSegment> = Vec::new();
    if let Some(clamped) = clamped_segments {
        for seg in &clamped {
            if job_cancel.is_cancelled() {
                return Err(AvError::Cancelled);
            }
            let mut piece = run_cancellable(
                job_cancel,
                ctx.asr.transcribe_pcm(
                    &seg.samples,
                    seg.sample_rate,
                    seg.absolute_start_ms,
                    &chunk_params,
                ),
            )
            .await?;
            raw_segments.append(&mut piece);
        }
    } else {
        if job_cancel.is_cancelled() {
            return Err(AvError::Cancelled);
        }
        raw_segments = run_cancellable(
            job_cancel,
            ctx.asr.transcribe_pcm(
                &audio_chunk.samples,
                audio_chunk.sample_rate,
                audio_chunk.extract_start_ms,
                &chunk_params,
            ),
        )
        .await?;
    }

    if job_cancel.is_cancelled() {
        return Err(AvError::Cancelled);
    }

    let mut san_cfg = SanitizerConfig::default();
    san_cfg.fold_non_verbal = cfg.fold_non_verbal;
    san_cfg.max_compression_ratio = chunk_params.compression_ratio_threshold;
    san_cfg.max_no_speech_prob = chunk_params.no_speech_threshold;
    san_cfg.min_avg_logprob = chunk_params.logprob_threshold;
    match cfg.sensitivity {
        SensitivityLevel::Conservative => {
            san_cfg.short_cue_min_avg_logprob = -0.55;
        }
        SensitivityLevel::Standard => {}
        SensitivityLevel::Aggressive => {
            san_cfg.short_cue_min_avg_logprob = -0.80;
        }
    }
    let sanitizer = SubtitleSanitizer::new(san_cfg);

    let (mut segments, _report) = sanitizer.sanitize(
        task.chunk_index,
        &raw_segments,
        task.logical_start_ms,
        effective_logical_end_ms,
    );

    if !segments.is_empty() {
        let dropped = dedup_chunk_seam(ctx, session_id, task.chunk_index, &mut segments);
        if dropped > 0 {
            debug!(
                chunk_index = task.chunk_index,
                dropped,
                "Dropped cross-chunk seam duplicate leading segment(s)"
            );
        }
    }

    if segments.is_empty() {
        finalize_no_speech(
            ctx,
            session_id,
            task,
            effective_logical_end_ms,
            cfg.incognito_mode,
        )?;
        return Ok(());
    }

    // 3. Emit Japanese segments immediately before translation starts.
    replace_chunk_segments(ctx, session_id, task.chunk_index, &segments);
    let _ = ctx.events_tx.send(SchedulerEvent::SegmentsReady {
        session_id: session_id.to_string(),
        chunk_index: task.chunk_index,
        segments: segments.clone(),
    });

    // 4. Time-sliced memory handoff: unload ASR before loading LLM.
    if cfg.memory_mode == MemoryMode::TimeSliced {
        let _ = ctx.asr.unload_model().await;
        *asr_loaded = false;
    }

    if !*llm_loaded {
        if let Some(ref model_path) = task.llm_model_path {
            run_cancellable(job_cancel, ctx.translator.load_model(model_path)).await?;
        }
        *llm_loaded = true;
    }

    // 5. Gather up to 5 previous translated ContextPairs + rolling scene memo and stream
    // semantic micro-batch translations (4..=8 cues with 1..=2 lines read-only lookahead)
    // so Chinese subtitles appear incrementally without splitting sentences mid-clause.
    let mut context_pairs = collect_sliding_context(ctx, session_id, task.logical_start_ms);
    let current_scene_memo = read_session_scene_memo(ctx, session_id);
    let batches = split_semantic_batches(&segments);
    let total_segments = segments.len();
    let mut translation_warned = false;

    for range in batches {
        if job_cancel.is_cancelled() {
            return Err(AvError::Cancelled);
        }

        let batch_start = range.start;
        let batch_end = range.end;
        let lines: Vec<(String, String)> = segments[batch_start..batch_end]
            .iter()
            .map(|s| (s.id.clone(), s.ja_text.clone()))
            .collect();
        let lookahead_ja: Vec<String> = segments
            [batch_end..(batch_end + TRANSLATE_LOOKAHEAD_LINES).min(total_segments)]
            .iter()
            .map(|s| s.ja_text.clone())
            .collect();
        let translation_ctx = TranslationContext {
            history: context_pairs.clone(),
            lookahead_ja,
            scene_memo: current_scene_memo.clone(),
        };

        let translation_result = run_cancellable(
            job_cancel,
            ctx.translator.translate_batch_with_context(
                &lines,
                &translation_ctx,
                cfg.translation_style,
                &cfg.custom_glossary,
            ),
        )
        .await;

        match translation_result {
            Ok(pairs) => {
                let map: HashMap<String, Option<String>> = pairs.into_iter().collect();
                for seg in &mut segments[batch_start..batch_end] {
                    match map.get(&seg.id).and_then(|opt| opt.as_ref()) {
                        Some(zh) if !zh.trim().is_empty() => {
                            let trimmed = zh.trim().to_string();
                            context_pairs.push(ContextPair {
                                ja: seg.ja_text.clone(),
                                zh: trimmed.clone(),
                            });
                            seg.zh_text = Some(trimmed);
                            seg.status = SubtitleStatus::Translated;
                        }
                        _ => {
                            seg.zh_text = None;
                            seg.status = SubtitleStatus::FallbackRaw;
                        }
                    }
                }
                if context_pairs.len() > SLIDING_CONTEXT_WINDOW {
                    context_pairs.drain(0..context_pairs.len() - SLIDING_CONTEXT_WINDOW);
                }
            }
            Err(AvError::Cancelled) => return Err(AvError::Cancelled),
            Err(err) => {
                warn!(
                    "Translation failed for chunk {} mini-batch {}..{}, falling back to raw JA: {err}",
                    task.chunk_index, batch_start, batch_end
                );
                for seg in &mut segments[batch_start..batch_end] {
                    seg.zh_text = None;
                    seg.status = SubtitleStatus::FallbackRaw;
                }
                if !translation_warned {
                    translation_warned = true;
                    let _ = ctx.events_tx.send(SchedulerEvent::StatusMessage {
                        session_id: session_id.to_string(),
                        level: "warn".to_string(),
                        message: format!(
                            "Translation unavailable for chunk {}; showing Japanese text",
                            task.chunk_index
                        ),
                    });
                }
            }
        }

        // Immediately publish partial translated segments for intermediate mini-batches
        // (the final mini-batch emits right below together with CoverageUpdated).
        if batch_end < total_segments {
            replace_chunk_segments(ctx, session_id, task.chunk_index, &segments);
            let _ = ctx.events_tx.send(SchedulerEvent::SegmentsReady {
                session_id: session_id.to_string(),
                chunk_index: task.chunk_index,
                segments: segments.clone(),
            });
        }
    }

    // Persist to SQLite (unless incognito) and update in-memory session state.
    if !cfg.incognito_mode {
        ctx.cache.save_chunk_result_with_bounds(
            &task.fingerprint,
            task.chunk_index,
            CoverageState::Ready,
            task.logical_start_ms,
            effective_logical_end_ms,
            &segments,
        )?;
    }

    let coverage_snapshot = {
        let mut guard = ctx
            .state
            .write()
            .map_err(|e| AvError::Storage(format!("session lock poisoned: {e}")))?;
        if let Some(session) = guard.as_mut() {
            if session.session_id == session_id {
                session
                    .segments
                    .retain(|s| s.chunk_index != task.chunk_index);
                session.segments.extend(segments.iter().cloned());
                sort_segments(&mut session.segments);

                if let Some(c) = session.coverage.chunks.get_mut(task.chunk_index as usize) {
                    c.state = CoverageState::Ready;
                }
                Some(session.coverage.clone())
            } else {
                None
            }
        } else {
            None
        }
    };

    let _ = ctx.events_tx.send(SchedulerEvent::SegmentsReady {
        session_id: session_id.to_string(),
        chunk_index: task.chunk_index,
        segments,
    });

    if let Some(coverage) = coverage_snapshot {
        let _ = ctx.events_tx.send(SchedulerEvent::CoverageUpdated {
            session_id: session_id.to_string(),
            coverage,
        });
    }

    // 6. Best-effort rolling character/scene memo refresh in Parallel mode.
    if cfg.memory_mode == MemoryMode::Parallel {
        maybe_refresh_scene_memo(ctx, session_id, job_cancel).await;
    }

    Ok(())
}

fn try_apply_adaptive_boundary(
    ctx: &WorkerContext,
    session_id: &str,
    chunk_index: u32,
    snapped_end_ms: u64,
) -> Option<CoverageMap> {
    let mut guard = ctx.state.write().ok()?;
    let session = guard.as_mut()?;
    if session.session_id != session_id {
        return None;
    }
    let idx = chunk_index as usize;
    if idx + 1 >= session.coverage.chunks.len() {
        return None;
    }
    if session.coverage.chunks[idx + 1].state != CoverageState::Pending {
        return None;
    }
    if snapped_end_ms <= session.coverage.chunks[idx].start_ms
        || snapped_end_ms >= session.coverage.chunks[idx + 1].end_ms
    {
        return None;
    }
    session.coverage.chunks[idx].end_ms = snapped_end_ms;
    session.coverage.chunks[idx + 1].start_ms = snapped_end_ms;
    Some(session.coverage.clone())
}

fn finalize_no_speech(
    ctx: &WorkerContext,
    session_id: &str,
    task: &ChunkTaskSpec,
    effective_logical_end_ms: u64,
    incognito: bool,
) -> AvResult<()> {
    if !incognito {
        ctx.cache.save_chunk_result_with_bounds(
            &task.fingerprint,
            task.chunk_index,
            CoverageState::NoSpeech,
            task.logical_start_ms,
            effective_logical_end_ms,
            &[],
        )?;
    }

    let coverage_snapshot = {
        let mut guard = ctx
            .state
            .write()
            .map_err(|e| AvError::Storage(format!("session lock poisoned: {e}")))?;
        if let Some(session) = guard.as_mut() {
            if session.session_id == session_id {
                session
                    .segments
                    .retain(|s| s.chunk_index != task.chunk_index);
                if let Some(c) = session.coverage.chunks.get_mut(task.chunk_index as usize) {
                    c.state = CoverageState::NoSpeech;
                }
                Some(session.coverage.clone())
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some(coverage) = coverage_snapshot {
        let _ = ctx.events_tx.send(SchedulerEvent::CoverageUpdated {
            session_id: session_id.to_string(),
            coverage,
        });
    }
    Ok(())
}

fn maybe_auto_export(ctx: &WorkerContext, session_id: &str, cfg: &PipelineConfig) {
    if !cfg.auto_export_srt || cfg.incognito_mode {
        return;
    }

    let export_job = {
        let Ok(mut guard) = ctx.state.write() else {
            return;
        };
        let Some(session) = guard.as_mut() else {
            return;
        };
        if session.session_id != session_id
            || session.auto_exported
            || session.coverage.chunks.is_empty()
        {
            return;
        }
        let all_done = session
            .coverage
            .chunks
            .iter()
            .all(|c| matches!(c.state, CoverageState::Ready | CoverageState::NoSpeech));
        if !all_done {
            return;
        }

        session.auto_exported = true;
        Some((session.file_path.clone(), session.segments.clone()))
    };

    if let Some((media_path, segments)) = export_job {
        let target = default_auto_srt_path(&media_path);
        match write_srt_file(
            &target,
            &segments,
            cfg.bilingual_layout,
            cfg.subtitle_offset_ms,
        ) {
            Ok(()) => {
                let srt_path = target.to_string_lossy().to_string();
                info!("Auto-exported bilingual SRT to {srt_path}");
                let _ = ctx.events_tx.send(SchedulerEvent::AutoExported {
                    session_id: session_id.to_string(),
                    srt_path,
                });
            }
            Err(err) => {
                warn!("Auto-export SRT failed: {err}");
            }
        }
    }
}

fn replace_chunk_segments(
    ctx: &WorkerContext,
    session_id: &str,
    chunk_index: u32,
    segments: &[SubtitleSegment],
) {
    if let Ok(mut guard) = ctx.state.write() {
        if let Some(session) = guard.as_mut() {
            if session.session_id == session_id {
                session.segments.retain(|s| s.chunk_index != chunk_index);
                session.segments.extend(segments.iter().cloned());
                sort_segments(&mut session.segments);
            }
        }
    }
}

fn set_chunk_state(
    ctx: &WorkerContext,
    session_id: &str,
    chunk_index: u32,
    state: CoverageState,
) {
    let coverage_snapshot = {
        let Ok(mut guard) = ctx.state.write() else {
            return;
        };
        let Some(session) = guard.as_mut() else {
            return;
        };
        if session.session_id != session_id {
            return;
        }
        if let Some(chunk) = session.coverage.chunks.get_mut(chunk_index as usize) {
            chunk.state = state;
        }
        session.coverage.clone()
    };

    let _ = ctx.events_tx.send(SchedulerEvent::CoverageUpdated {
        session_id: session_id.to_string(),
        coverage: coverage_snapshot,
    });
}

fn dedup_chunk_seam(
    ctx: &WorkerContext,
    session_id: &str,
    chunk_index: u32,
    new_segments: &mut Vec<SubtitleSegment>,
) -> usize {
    let Ok(guard) = ctx.state.read() else {
        return 0;
    };
    let Some(session) = guard.as_ref() else {
        return 0;
    };
    if session.session_id != session_id {
        return 0;
    }

    deduplicate_leading_chunk_segments(&session.segments, chunk_index, new_segments)
}

/// Drops leading cue(s) in `new_segments` whose normalized text matches an immediately
/// preceding segment from an earlier chunk ending within `3_500` ms of the new cue's start.
pub fn deduplicate_leading_chunk_segments(
    existing_segments: &[SubtitleSegment],
    chunk_index: u32,
    new_segments: &mut Vec<SubtitleSegment>,
) -> usize {
    if existing_segments.is_empty() || new_segments.is_empty() {
        return 0;
    }

    let mut dropped = 0usize;
    while let Some(curr) = new_segments.first() {
        let curr_norm = normalize_for_dedup(&curr.ja_text);
        if curr_norm.is_empty() {
            break;
        }
        let curr_start_ms = curr.start_ms;

        let is_seam_dup = existing_segments.iter().any(|prev| {
            if prev.chunk_index >= chunk_index {
                return false;
            }
            if curr_start_ms.abs_diff(prev.end_ms) > CROSS_CHUNK_SEAM_WINDOW_MS {
                return false;
            }
            normalize_for_dedup(&prev.ja_text) == curr_norm
        });

        if is_seam_dup {
            new_segments.remove(0);
            dropped += 1;
        } else {
            break;
        }
    }

    dropped
}

fn collect_sliding_context(
    ctx: &WorkerContext,
    session_id: &str,
    logical_start_ms: u64,
) -> Vec<ContextPair> {
    let Ok(guard) = ctx.state.read() else {
        return Vec::new();
    };
    let Some(session) = guard.as_ref() else {
        return Vec::new();
    };
    if session.session_id != session_id {
        return Vec::new();
    }

    let mut pairs: Vec<ContextPair> = session
        .segments
        .iter()
        .filter(|s| s.start_ms < logical_start_ms)
        .filter_map(|s| {
            s.zh_text.as_ref().map(|zh| ContextPair {
                ja: s.ja_text.clone(),
                zh: zh.clone(),
            })
        })
        .collect();

    if pairs.len() > SLIDING_CONTEXT_WINDOW {
        pairs.drain(0..pairs.len() - SLIDING_CONTEXT_WINDOW);
    }
    pairs
}

fn read_session_scene_memo(ctx: &WorkerContext, session_id: &str) -> Option<String> {
    let guard = ctx.state.read().ok()?;
    let session = guard.as_ref()?;
    if session.session_id != session_id {
        return None;
    }
    session.scene_memo.clone()
}

fn collect_clean_asr_prompt(
    ctx: &WorkerContext,
    session_id: &str,
    logical_start_ms: u64,
    base_glossary_prompt: Option<&str>,
) -> Option<String> {
    let guard = ctx.state.read().ok()?;
    let session = guard.as_ref()?;
    if session.session_id != session_id {
        return base_glossary_prompt
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(ASR_ROLLING_CONTEXT_MAX_CHARS).collect());
    }
    build_clean_asr_prompt(&session.segments, logical_start_ms, base_glossary_prompt)
}

async fn maybe_refresh_scene_memo(
    ctx: &WorkerContext,
    session_id: &str,
    job_cancel: &CancellationToken,
) {
    let refresh_input = {
        let Ok(mut guard) = ctx.state.write() else {
            return;
        };
        let Some(session) = guard.as_mut() else {
            return;
        };
        if session.session_id != session_id {
            return;
        }

        session.chunks_since_memo_update = session.chunks_since_memo_update.saturating_add(1);
        let translated_pairs: Vec<ContextPair> = session
            .segments
            .iter()
            .filter_map(|s| {
                let zh = s.zh_text.as_deref()?.trim();
                if zh.is_empty() {
                    None
                } else {
                    Some(ContextPair {
                        ja: s.ja_text.clone(),
                        zh: zh.to_string(),
                    })
                }
            })
            .collect();

        let translated_count = translated_pairs.len();
        let should_refresh = (session.scene_memo.is_none()
            && session.chunks_since_memo_update >= 4
            && translated_count >= 10)
            || session.chunks_since_memo_update >= 8;

        if !should_refresh || translated_count == 0 {
            return;
        }

        let start = translated_count.saturating_sub(SCENE_MEMO_RECENT_PAIRS);
        let recent_pairs = translated_pairs[start..].to_vec();
        (recent_pairs, session.scene_memo.clone())
    };

    let (recent_pairs, existing_memo) = refresh_input;
    match run_cancellable(
        job_cancel,
        ctx.translator
            .summarize_scene_context(&recent_pairs, existing_memo.as_deref()),
    )
    .await
    {
        Ok(updated_memo) => {
            if let Ok(mut guard) = ctx.state.write() {
                if let Some(session) = guard.as_mut() {
                    if session.session_id == session_id {
                        session.scene_memo = updated_memo;
                        session.chunks_since_memo_update = 0;
                    }
                }
            }
        }
        Err(AvError::Cancelled) => {
            debug!("Cancelled optional post-chunk scene memo refresh");
        }
        Err(err) => {
            warn!("Best-effort scene memo refresh failed: {err}");
        }
    }
}

/// Builds a safe, hallucination-resistant Whisper `initial_prompt` combining an optional
/// glossary prompt with up to 2 recent high-confidence Japanese cues from within 20 seconds
/// before `logical_start_ms`, capped cleanly at `<= 80` characters.
pub fn build_clean_asr_prompt(
    existing_segments: &[SubtitleSegment],
    logical_start_ms: u64,
    base_glossary_prompt: Option<&str>,
) -> Option<String> {
    let base = base_glossary_prompt
        .map(|s| s.replace(['\r', '\n'], " "))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut candidates: Vec<&SubtitleSegment> = existing_segments
        .iter()
        .filter(|s| {
            if s.start_ms >= logical_start_ms {
                return false;
            }
            if logical_start_ms.saturating_sub(s.end_ms) > ASR_ROLLING_CONTEXT_MAX_GAP_MS {
                return false;
            }
            let high_conf = (s.avg_logprob >= -0.45 && s.no_speech_prob <= 0.20)
                || (s.avg_logprob == 0.0 && s.no_speech_prob == 0.0);
            if !high_conf {
                return false;
            }
            is_clean_asr_context_text(&s.ja_text)
        })
        .collect();

    candidates.sort_by_key(|s| (s.end_ms, s.start_ms));
    let recent_start = candidates.len().saturating_sub(2);
    let recent_cues: Vec<String> = candidates[recent_start..]
        .iter()
        .map(|s| s.ja_text.replace(['\r', '\n'], " ").trim().to_string())
        .collect();

    if base.is_none() && recent_cues.is_empty() {
        return None;
    }

    let join_parts = |glossary: Option<&str>, cues: &[String]| -> String {
        let cues_joined = cues.join(" ");
        match (glossary, cues_joined.is_empty()) {
            (Some(g), true) => g.to_string(),
            (None, false) => cues_joined,
            (Some(g), false) => {
                let sep = if g.ends_with(['。', '！', '？', '!', '?', ' ']) {
                    " "
                } else {
                    "。"
                };
                format!("{g}{sep}{cues_joined}")
            }
            (None, true) => String::new(),
        }
    };

    let mut combined = join_parts(base.as_deref(), &recent_cues);
    if combined.chars().count() > ASR_ROLLING_CONTEXT_MAX_CHARS && recent_cues.len() == 2 {
        let newest_only = join_parts(base.as_deref(), &recent_cues[1..]);
        if newest_only.chars().count() <= ASR_ROLLING_CONTEXT_MAX_CHARS {
            combined = newest_only;
        }
    }

    if combined.chars().count() > ASR_ROLLING_CONTEXT_MAX_CHARS {
        combined = combined
            .chars()
            .take(ASR_ROLLING_CONTEXT_MAX_CHARS)
            .collect();
    }

    let final_prompt = combined.trim().to_string();
    if final_prompt.is_empty() {
        None
    } else {
        Some(final_prompt)
    }
}

fn is_clean_asr_context_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.chars().count() < 4 {
        return false;
    }
    !trimmed.starts_with(['(', '（', '[', '【', '♪'])
}

/// Splits `segments` into contiguous, non-overlapping semantic micro-batches targeting
/// `4..=8` cues (preferring `6`), breaking on sentence-ending punctuation or `>= 1200ms`
/// silence pauses while avoiding 1-line orphan tail batches.
pub fn split_semantic_batches(segments: &[SubtitleSegment]) -> Vec<Range<usize>> {
    let len = segments.len();
    if len == 0 {
        return Vec::new();
    }

    let mut ranges = Vec::new();
    let mut start = 0usize;

    while start < len {
        let remaining = len - start;
        if remaining <= TRANSLATE_MAX_BATCH_SIZE {
            ranges.push(start..len);
            break;
        }

        let min_end = start + TRANSLATE_MIN_BATCH_SIZE;
        let max_end = (start + TRANSLATE_MAX_BATCH_SIZE).min(len);
        let target_end = start + TRANSLATE_TARGET_BATCH_SIZE;

        let mut best: Option<(usize, Reverse<u8>, usize)> = None;
        for end in min_end..=max_end {
            let rem = len - end;
            if rem == 1 {
                continue;
            }
            let has_punct = ends_with_sentence_boundary(&segments[end - 1].ja_text);
            let has_pause = end < len
                && segments[end]
                    .start_ms
                    .saturating_sub(segments[end - 1].end_ms)
                    >= SEMANTIC_PAUSE_BREAK_MS;
            if !has_punct && !has_pause {
                continue;
            }
            let strength = (has_punct as u8) + (has_pause as u8);
            let candidate = (end.abs_diff(target_end), Reverse(strength), end);
            if best.is_none_or(|b| candidate < b) {
                best = Some(candidate);
            }
        }

        let chosen_end = best.map(|(_, _, end)| end).unwrap_or(target_end);
        ranges.push(start..chosen_end);
        start = chosen_end;
    }

    ranges
}

fn ends_with_sentence_boundary(text: &str) -> bool {
    let trimmed = text.trim_end();
    const ENDINGS: &[&str] = &["。", "！", "？", "!", "?", "…」", "」", "』"];
    ENDINGS.iter().any(|suffix| trimmed.ends_with(suffix))
}

/// Coalesces adjacent VAD-clamped speech segments separated by at most `max_gap_ms`
/// (as long as the merged span does not exceed `max_merged_ms`), inserting exact
/// zero-padded silence samples for the gap so absolute timestamps remain drift-free.
pub fn coalesce_clamped_segments(
    mut clamped: Vec<ClampedSpeechSegment>,
    max_gap_ms: u64,
    max_merged_ms: u64,
) -> Vec<ClampedSpeechSegment> {
    if clamped.len() <= 1 {
        return clamped;
    }

    clamped.sort_by_key(|seg| seg.absolute_start_ms);

    let mut merged: Vec<ClampedSpeechSegment> = Vec::with_capacity(clamped.len());
    for seg in clamped {
        if let Some(last) = merged.last_mut() {
            if last.sample_rate == seg.sample_rate && last.sample_rate > 0 {
                let last_end_ms = last.absolute_end_ms();
                let seg_end_ms = seg.absolute_end_ms();
                let gap_ms = seg.absolute_start_ms.saturating_sub(last_end_ms);
                let candidate_end_ms = seg_end_ms.max(last_end_ms);
                let candidate_duration_ms =
                    candidate_end_ms.saturating_sub(last.absolute_start_ms);

                if gap_ms <= max_gap_ms && candidate_duration_ms <= max_merged_ms {
                    let target_offset_ms =
                        seg.absolute_start_ms.saturating_sub(last.absolute_start_ms);
                    let target_sample_offset =
                        ((target_offset_ms as u128 * last.sample_rate as u128) / 1_000) as usize;

                    if target_sample_offset >= last.samples.len() {
                        last.samples.resize(target_sample_offset, 0.0);
                        last.samples.extend_from_slice(&seg.samples);
                    } else {
                        let overlap_samples = last.samples.len() - target_sample_offset;
                        if overlap_samples < seg.samples.len() {
                            last.samples.extend_from_slice(&seg.samples[overlap_samples..]);
                        }
                    }
                    continue;
                }
            }
        }
        merged.push(seg);
    }

    merged
}

async fn run_cancellable<T, F>(cancel: &CancellationToken, fut: F) -> AvResult<T>
where
    F: Future<Output = AvResult<T>>,
{
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(AvError::Cancelled),
        res = fut => res,
    }
}

fn sort_segments(segments: &mut [SubtitleSegment]) {
    segments.sort_by(|a, b| {
        a.start_ms
            .cmp(&b.start_ms)
            .then_with(|| a.end_ms.cmp(&b.end_ms))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn default_auto_srt_path(media_path: &Path) -> PathBuf {
    let parent = media_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = media_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitles");
    parent.join(format!("{stem}.ja-zh.srt"))
}

fn write_srt_file(
    target: &Path,
    segments: &[SubtitleSegment],
    layout: av_core_types::BilingualLayout,
    offset_ms: i64,
) -> AvResult<()> {
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let content = format_srt(segments, layout, offset_ms);
    std::fs::write(target, content)?;
    Ok(())
}
