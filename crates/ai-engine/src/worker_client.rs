use async_trait::async_trait;
use av_core_types::{
    AsrEngine, AvError, AvResult, ContextPair, DefensiveDecodingParams, RawAsrSegment,
    TranslationStyle, TranslatorEngine, WorkerRequest, WorkerResponse,
};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use tracing::{debug, info, warn};
use uuid::Uuid;

/// Configuration for [`SubprocessWorkerClient`].
#[derive(Debug, Clone)]
pub struct WorkerClientConfig {
    /// Path to the `av-ai-worker` binary.
    pub worker_binary: PathBuf,
    /// Whether to request GPU acceleration when loading ASR/LLM models in the worker.
    pub use_gpu: bool,
    /// LLM context window size passed to `LoadLlm`.
    pub llm_context_size: u32,
    /// When true, sets `AV_WORKER_MOCK=1` in the spawned worker process.
    pub mock_mode: bool,
    /// When true (recommended for `MemoryMode::TimeSliced`), terminating/restarting the
    /// worker process on `unload_model` guarantees 100% OS/VRAM reclamation.
    pub hard_reset_on_unload: bool,
}

impl Default for WorkerClientConfig {
    fn default() -> Self {
        Self {
            worker_binary: default_worker_binary(),
            use_gpu: true,
            llm_context_size: 4096,
            mock_mode: false,
            hard_reset_on_unload: false,
        }
    }
}

fn default_worker_binary() -> PathBuf {
    if let Ok(path) = std::env::var("AV_AI_WORKER_BIN") {
        return PathBuf::from(path);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(if cfg!(windows) {
                "av-ai-worker.exe"
            } else {
                "av-ai-worker"
            });
            if sibling.exists() {
                return sibling;
            }
        }
    }
    PathBuf::from("av-ai-worker")
}

struct RunningWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

struct WorkerState {
    worker: Option<RunningWorker>,
    asr_model_path: Option<PathBuf>,
    llm_model_path: Option<PathBuf>,
}

/// Process-isolated AI worker client implementing both [`AsrEngine`] and [`TranslatorEngine`].
///
/// Communicates with `av-ai-worker` over newline-delimited JSON-RPC stdin/stdout,
/// automatically restarts the worker and restores loaded models if the child crashes,
/// and supports full process restart on `unload_model()` for strict VRAM reclamation
/// in `MemoryMode::TimeSliced`.
pub struct SubprocessWorkerClient {
    config: WorkerClientConfig,
    state: Mutex<WorkerState>,
}

impl SubprocessWorkerClient {
    pub fn new(config: WorkerClientConfig) -> Self {
        Self {
            config,
            state: Mutex::new(WorkerState {
                worker: None,
                asr_model_path: None,
                llm_model_path: None,
            }),
        }
    }

    pub async fn health_check(&self) -> AvResult<String> {
        let mut guard = self.state.lock().await;
        match self
            .send_with_auto_restart(&mut guard, &WorkerRequest::HealthCheck)
            .await?
        {
            WorkerResponse::Ok { message } => Ok(message),
            WorkerResponse::Error { message, .. } => Err(AvError::WorkerIpc(message)),
            other => Err(AvError::WorkerIpc(format!(
                "Unexpected response to HealthCheck: {:?}",
                other
            ))),
        }
    }

    /// Gracefully shuts down and terminates the worker child process.
    pub async fn shutdown(&self) -> AvResult<()> {
        let mut guard = self.state.lock().await;
        self.stop_worker_locked(&mut guard, true).await;
        Ok(())
    }

    /// Forces a clean restart of the worker child process (e.g., to guarantee 100% VRAM release).
    pub async fn restart_worker(&self) -> AvResult<()> {
        let mut guard = self.state.lock().await;
        self.stop_worker_locked(&mut guard, true).await;
        self.ensure_spawned_locked(&mut guard).await?;
        self.restore_models_locked(&mut guard).await
    }

    fn spawn_worker(&self) -> AvResult<RunningWorker> {
        let mut cmd = Command::new(&self.config.worker_binary);
        #[cfg(windows)]
        cmd.creation_flags(av_core_types::WIN_CREATE_NO_WINDOW);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);

        if self.config.mock_mode {
            cmd.env("AV_WORKER_MOCK", "1");
        }

        info!(
            bin = %self.config.worker_binary.display(),
            mock = self.config.mock_mode,
            "Spawning isolated av-ai-worker process"
        );

        let mut child = cmd.spawn().map_err(|e| {
            AvError::WorkerIpc(format!(
                "Failed to spawn av-ai-worker ({}): {}",
                self.config.worker_binary.display(),
                e
            ))
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| AvError::WorkerIpc("Failed to capture worker stdin".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AvError::WorkerIpc("Failed to capture worker stdout".to_string()))?;

        Ok(RunningWorker {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    async fn ensure_spawned_locked(&self, state: &mut WorkerState) -> AvResult<()> {
        if let Some(ref mut running) = state.worker {
            match running.child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(status)) => {
                    warn!(%status, "av-ai-worker exited unexpectedly; respawning");
                    state.worker = None;
                }
                Err(err) => {
                    warn!(error = %err, "Failed checking av-ai-worker status; respawning");
                    state.worker = None;
                }
            }
        }

        let running = self.spawn_worker()?;
        state.worker = Some(running);
        Ok(())
    }

    async fn stop_worker_locked(&self, state: &mut WorkerState, graceful: bool) {
        if let Some(mut running) = state.worker.take() {
            if graceful {
                let _ = send_raw_request(&mut running, &WorkerRequest::Shutdown).await;
            }
            let _ = running.child.kill().await;
            let _ = running.child.wait().await;
        }
    }

    async fn restore_models_locked(&self, state: &mut WorkerState) -> AvResult<()> {
        if let Some(asr_path) = state.asr_model_path.clone() {
            let req = WorkerRequest::LoadAsr {
                model_path: asr_path.to_string_lossy().to_string(),
                use_gpu: self.config.use_gpu,
            };
            let running = state
                .worker
                .as_mut()
                .ok_or_else(|| AvError::WorkerIpc("Worker not running".to_string()))?;
            let resp = send_raw_request(running, &req).await?;
            if let WorkerResponse::Error { message, .. } = resp {
                return Err(AvError::Asr(format!(
                    "Failed to reload ASR after worker restart: {}",
                    message
                )));
            }
        }

        if let Some(llm_path) = state.llm_model_path.clone() {
            let req = WorkerRequest::LoadLlm {
                model_path: llm_path.to_string_lossy().to_string(),
                use_gpu: self.config.use_gpu,
                context_size: self.config.llm_context_size,
            };
            let running = state
                .worker
                .as_mut()
                .ok_or_else(|| AvError::WorkerIpc("Worker not running".to_string()))?;
            let resp = send_raw_request(running, &req).await?;
            if let WorkerResponse::Error { message, .. } = resp {
                return Err(AvError::Translation(format!(
                    "Failed to reload LLM after worker restart: {}",
                    message
                )));
            }
        }

        Ok(())
    }

    /// Sends a request to the worker; if an IPC/crash failure occurs, restarts the worker,
    /// reloads any previously active models, and retries the request once.
    async fn send_with_auto_restart(
        &self,
        state: &mut WorkerState,
        request: &WorkerRequest,
    ) -> AvResult<WorkerResponse> {
        self.ensure_spawned_locked(state).await?;

        let first_attempt = {
            let running = state
                .worker
                .as_mut()
                .ok_or_else(|| AvError::WorkerIpc("Worker process unavailable".to_string()))?;
            send_raw_request(running, request).await
        };

        match first_attempt {
            Ok(resp) => Ok(resp),
            Err(first_err) => {
                warn!(
                    error = %first_err,
                    "Worker IPC failed (possible crash/OOM); restarting worker and retrying once"
                );
                self.stop_worker_locked(state, false).await;
                self.ensure_spawned_locked(state).await?;
                self.restore_models_locked(state).await?;

                let running = state
                    .worker
                    .as_mut()
                    .ok_or_else(|| AvError::WorkerIpc("Worker process unavailable".to_string()))?;
                send_raw_request(running, request).await
            }
        }
    }
}

async fn send_raw_request(
    running: &mut RunningWorker,
    request: &WorkerRequest,
) -> AvResult<WorkerResponse> {
    let mut json = serde_json::to_string(request)?;
    json.push('\n');

    debug!(payload = %json.trim_end(), "Sending request to av-ai-worker");

    running
        .stdin
        .write_all(json.as_bytes())
        .await
        .map_err(|e| AvError::WorkerIpc(format!("Failed writing to worker stdin: {}", e)))?;
    running
        .stdin
        .flush()
        .await
        .map_err(|e| AvError::WorkerIpc(format!("Failed flushing worker stdin: {}", e)))?;

    let mut line = String::new();
    let bytes_read = running
        .stdout
        .read_line(&mut line)
        .await
        .map_err(|e| AvError::WorkerIpc(format!("Failed reading worker stdout: {}", e)))?;

    if bytes_read == 0 {
        return Err(AvError::WorkerIpc(
            "Worker closed stdout unexpectedly (process exited or crashed)".to_string(),
        ));
    }

    let response: WorkerResponse = serde_json::from_str(line.trim()).map_err(|e| {
        AvError::WorkerIpc(format!(
            "Failed decoding WorkerResponse JSON ({}): {}",
            e,
            line.trim()
        ))
    })?;

    Ok(response)
}

#[async_trait]
impl AsrEngine for SubprocessWorkerClient {
    async fn load_model(&self, model_path: &Path) -> AvResult<()> {
        let mut guard = self.state.lock().await;
        let req = WorkerRequest::LoadAsr {
            model_path: model_path.to_string_lossy().to_string(),
            use_gpu: self.config.use_gpu,
        };

        match self.send_with_auto_restart(&mut guard, &req).await? {
            WorkerResponse::Ok { .. } => {
                guard.asr_model_path = Some(model_path.to_path_buf());
                Ok(())
            }
            WorkerResponse::Error { message, .. } => Err(AvError::Asr(message)),
            other => Err(AvError::WorkerIpc(format!(
                "Unexpected response to LoadAsr: {:?}",
                other
            ))),
        }
    }

    async fn unload_model(&self) -> AvResult<()> {
        let mut guard = self.state.lock().await;
        guard.asr_model_path = None;

        if guard.worker.is_none() {
            return Ok(());
        }

        if self.config.hard_reset_on_unload {
            // Terminate worker to guarantee 100% OS/VRAM release in TimeSliced mode.
            self.stop_worker_locked(&mut guard, true).await;
            if guard.llm_model_path.is_some() {
                self.ensure_spawned_locked(&mut guard).await?;
                self.restore_models_locked(&mut guard).await?;
            }
            return Ok(());
        }

        match self
            .send_with_auto_restart(&mut guard, &WorkerRequest::UnloadAsr)
            .await?
        {
            WorkerResponse::Ok { .. } => Ok(()),
            WorkerResponse::Error { message, .. } => Err(AvError::Asr(message)),
            other => Err(AvError::WorkerIpc(format!(
                "Unexpected response to UnloadAsr: {:?}",
                other
            ))),
        }
    }

    async fn transcribe_pcm(
        &self,
        samples: &[f32],
        sample_rate: u32,
        offset_ms: u64,
        params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<RawAsrSegment>> {
        if samples.is_empty() {
            return Ok(Vec::new());
        }

        let request_id = Uuid::new_v4().to_string();
        let pcm_path = std::env::temp_dir().join(format!("av_worker_pcm_{}.f32le", request_id));
        write_f32le_file(&pcm_path, samples).await?;

        let req = WorkerRequest::Transcribe {
            request_id: request_id.clone(),
            pcm_file_path: pcm_path.to_string_lossy().to_string(),
            sample_rate,
            offset_ms,
            params: params.clone(),
        };

        let result = {
            let mut guard = self.state.lock().await;
            self.send_with_auto_restart(&mut guard, &req).await
        };

        let _ = tokio::fs::remove_file(&pcm_path).await;

        match result? {
            WorkerResponse::Transcribed { segments, .. } => Ok(segments),
            WorkerResponse::Error { message, .. } => Err(AvError::Asr(message)),
            other => Err(AvError::WorkerIpc(format!(
                "Unexpected response to Transcribe: {:?}",
                other
            ))),
        }
    }
}

#[async_trait]
impl TranslatorEngine for SubprocessWorkerClient {
    async fn load_model(&self, model_path: &Path) -> AvResult<()> {
        let mut guard = self.state.lock().await;
        let req = WorkerRequest::LoadLlm {
            model_path: model_path.to_string_lossy().to_string(),
            use_gpu: self.config.use_gpu,
            context_size: self.config.llm_context_size,
        };

        match self.send_with_auto_restart(&mut guard, &req).await? {
            WorkerResponse::Ok { .. } => {
                guard.llm_model_path = Some(model_path.to_path_buf());
                Ok(())
            }
            WorkerResponse::Error { message, .. } => Err(AvError::Translation(message)),
            other => Err(AvError::WorkerIpc(format!(
                "Unexpected response to LoadLlm: {:?}",
                other
            ))),
        }
    }

    async fn unload_model(&self) -> AvResult<()> {
        let mut guard = self.state.lock().await;
        guard.llm_model_path = None;

        if guard.worker.is_none() {
            return Ok(());
        }

        if self.config.hard_reset_on_unload {
            self.stop_worker_locked(&mut guard, true).await;
            if guard.asr_model_path.is_some() {
                self.ensure_spawned_locked(&mut guard).await?;
                self.restore_models_locked(&mut guard).await?;
            }
            return Ok(());
        }

        match self
            .send_with_auto_restart(&mut guard, &WorkerRequest::UnloadLlm)
            .await?
        {
            WorkerResponse::Ok { .. } => Ok(()),
            WorkerResponse::Error { message, .. } => Err(AvError::Translation(message)),
            other => Err(AvError::WorkerIpc(format!(
                "Unexpected response to UnloadLlm: {:?}",
                other
            ))),
        }
    }

    async fn translate_batch(
        &self,
        lines: &[(String, String)],
        context: &[ContextPair],
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> AvResult<Vec<(String, Option<String>)>> {
        if lines.is_empty() {
            return Ok(Vec::new());
        }

        let req = WorkerRequest::TranslateBatch {
            request_id: Uuid::new_v4().to_string(),
            lines: lines.to_vec(),
            context: context.to_vec(),
            style,
            glossary: glossary.to_vec(),
        };

        let mut guard = self.state.lock().await;
        match self.send_with_auto_restart(&mut guard, &req).await? {
            WorkerResponse::Translated { translations, .. } => Ok(translations),
            WorkerResponse::Error { message, .. } => Err(AvError::Translation(message)),
            other => Err(AvError::WorkerIpc(format!(
                "Unexpected response to TranslateBatch: {:?}",
                other
            ))),
        }
    }
}

/// Writes `f32` PCM samples to disk as raw little-endian bytes (`f32le`).
pub async fn write_f32le_file(path: &Path, samples: &[f32]) -> AvResult<()> {
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for &s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    tokio::fs::write(path, bytes).await?;
    Ok(())
}

/// Reads raw little-endian `f32le` PCM samples from disk.
pub async fn read_f32le_file(path: &Path) -> AvResult<Vec<f32>> {
    let bytes = tokio::fs::read(path).await?;
    if bytes.len() % 4 != 0 {
        return Err(AvError::InvalidInput(format!(
            "Invalid f32le PCM byte length ({}) in {}",
            bytes.len(),
            path.display()
        )));
    }
    let mut samples = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.chunks_exact(4) {
        samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(samples)
}
