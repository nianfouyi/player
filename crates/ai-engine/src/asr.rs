use async_trait::async_trait;
use av_core_types::{
    resolve_tool_binary, AsrEngine, AvError, AvResult, DefensiveDecodingParams, RawAsrSegment,
};
use serde::Deserialize;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, info, warn};
use uuid::Uuid;

const WHISPER_SERVER_STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const WHISPER_SERVER_POLL_INTERVAL: Duration = Duration::from_millis(100);

struct ResidentWhisperServer {
    child: Child,
    port: u16,
    model_path: PathBuf,
    use_gpu: bool,
    vad_model_path: Option<PathBuf>,
    vad_threshold: f32,
    vad_pad_ms: u64,
}

/// Japanese ASR engine backed by a resident `whisper-server` daemon (with graceful fallback
/// to `whisper-cli` from `whisper.cpp`), applying WhisperJAV-inspired defensive decoding
/// flags and optional native Silero VAD v6.2 to prevent hallucination cascades.
pub struct WhisperCliAsrEngine {
    binary_path: PathBuf,
    model_path: RwLock<Option<PathBuf>>,
    vad_model_path: RwLock<Option<PathBuf>>,
    has_native_vad: AtomicBool,
    preferred_vad_threshold: RwLock<f32>,
    preferred_vad_pad_ms: RwLock<u64>,
    use_gpu: RwLock<bool>,
    threads: Option<usize>,
    server: Mutex<Option<ResidentWhisperServer>>,
    http: reqwest::Client,
}

impl WhisperCliAsrEngine {
    pub fn new(binary_path: impl Into<PathBuf>, use_gpu: bool) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(180))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            binary_path: binary_path.into(),
            model_path: RwLock::new(None),
            vad_model_path: RwLock::new(None),
            has_native_vad: AtomicBool::new(false),
            preferred_vad_threshold: RwLock::new(0.50),
            preferred_vad_pad_ms: RwLock::new(200),
            use_gpu: RwLock::new(use_gpu),
            threads: None,
            server: Mutex::new(None),
            http,
        }
    }

    /// Creates a `WhisperCliAsrEngine` resolving `WHISPER_CLI_BIN`, bundled app dirs, PATH,
    /// and standard platform directories across macOS, Linux, and Windows.
    /// Prefers resident `whisper-server` at model load time and falls back to `whisper-cli`
    /// when `whisper-server` is not installed.
    pub fn from_env(use_gpu: bool) -> Self {
        let bin = resolve_tool_binary(Some("WHISPER_CLI_BIN"), &["whisper-cli", "whisper-cpp"]);
        Self::new(bin, use_gpu)
    }

    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = Some(threads.max(1));
        self
    }

    pub async fn set_use_gpu(&self, use_gpu: bool) {
        *self.use_gpu.write().await = use_gpu;
    }

    pub async fn set_vad_model_path(&self, path: Option<PathBuf>) {
        let effective_vad = path.as_ref().filter(|p| p.is_file()).cloned();
        self.has_native_vad
            .store(effective_vad.is_some(), Ordering::Release);
        *self.vad_model_path.write().await = path;

        let mut server_guard = self.server.lock().await;
        let needs_restart = server_guard
            .as_ref()
            .map(|srv| srv.vad_model_path != effective_vad)
            .unwrap_or(false);

        if needs_restart {
            if let Some(mut srv) = server_guard.take() {
                info!(
                    port = srv.port,
                    previous_vad = ?srv.vad_model_path,
                    new_vad = ?effective_vad,
                    "Stopping resident whisper-server so it restarts cleanly with updated Silero VAD configuration"
                );
                let _ = srv.child.kill().await;
                let _ = srv.child.wait().await;
            }
        }
    }

    pub async fn vad_model_path(&self) -> Option<PathBuf> {
        self.vad_model_path.read().await.clone()
    }

    pub async fn loaded_model(&self) -> Option<PathBuf> {
        self.model_path.read().await.clone()
    }

    #[cfg(feature = "native-whisper")]
    #[allow(dead_code)]
    fn native_whisper_hook_available(&self) -> bool {
        true
    }

    async fn active_server_port(&self) -> Option<u16> {
        let mut guard = self.server.lock().await;
        let Some(srv) = guard.as_mut() else {
            return None;
        };
        match srv.child.try_wait() {
            Ok(None) => Some(srv.port),
            Ok(Some(status)) => {
                warn!(%status, port = srv.port, "Resident whisper-server exited unexpectedly");
                *guard = None;
                None
            }
            Err(err) => {
                warn!(error = %err, port = srv.port, "Failed checking resident whisper-server status");
                *guard = None;
                None
            }
        }
    }

    async fn transcribe_via_server(
        &self,
        port: u16,
        samples: &[f32],
        sample_rate: u32,
        offset_ms: u64,
        params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<RawAsrSegment>> {
        let wav_bytes = encode_wav_pcm16_bytes(samples, sample_rate)?;
        let boundary = format!("----AvWhisperBoundary{}", Uuid::new_v4().simple());
        let body = build_whisper_multipart_body(&boundary, &wav_bytes, params);

        let url = format!("http://127.0.0.1:{}/inference", port);
        debug!(url = %url, wav_bytes = wav_bytes.len(), "Posting audio chunk to resident whisper-server");

        let resp = self
            .http
            .post(&url)
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={}", boundary),
            )
            .body(body)
            .send()
            .await
            .map_err(|e| AvError::Asr(format!("whisper-server HTTP request failed: {}", e)))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            return Err(AvError::Asr(format!(
                "whisper-server returned HTTP {}: {}",
                status,
                err_body.trim()
            )));
        }

        let json_body = resp.text().await.map_err(|e| {
            AvError::Asr(format!("Failed reading whisper-server response body: {}", e))
        })?;

        parse_whisper_verbose_json(&json_body, offset_ms)
    }

    async fn transcribe_via_cli(
        &self,
        model_path: &Path,
        samples: &[f32],
        sample_rate: u32,
        offset_ms: u64,
        params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<RawAsrSegment>> {
        let use_gpu = *self.use_gpu.read().await;

        let job_id = Uuid::new_v4();
        let temp_dir = std::env::temp_dir();
        let wav_path = temp_dir.join(format!("av_asr_{}.wav", job_id));
        let out_prefix = temp_dir.join(format!("av_asr_{}_out", job_id));
        let json_path = temp_dir.join(format!("av_asr_{}_out.json", job_id));

        write_wav_pcm16(&wav_path, samples, sample_rate)?;

        let result = async {
            let effective_bin = if self.binary_path.is_file() {
                self.binary_path.clone()
            } else {
                resolve_tool_binary(Some("WHISPER_CLI_BIN"), &["whisper-cli", "whisper-cpp"])
            };
            let mut cmd = Command::new(&effective_bin);
            #[cfg(windows)]
            cmd.creation_flags(av_core_types::WIN_CREATE_NO_WINDOW);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .arg("-m")
                .arg(model_path)
                .arg("-f")
                .arg(&wav_path)
                .arg("-l")
                .arg(&params.language)
                .arg("-bs")
                .arg(params.beam_size.to_string())
                .arg("-et")
                .arg(format!("{:.2}", params.compression_ratio_threshold))
                .arg("-lpt")
                .arg(format!("{:.2}", params.logprob_threshold))
                .arg("-nth")
                .arg(format!("{:.2}", params.no_speech_threshold))
                .arg("-ml")
                .arg(params.max_tokens_per_segment.to_string())
                .arg("-tp")
                .arg(format!("{:.2}", params.temperature))
                .arg("-tpi")
                .arg(format!("{:.2}", params.temperature_inc))
                .arg("-sns")
                .arg("-ojf")
                .arg("-of")
                .arg(&out_prefix);

            if !params.condition_on_previous_text {
                cmd.arg("-mc").arg("0");
            }

            if let Some(ref prompt) = params.initial_prompt {
                let trimmed = prompt.trim();
                if !trimmed.is_empty() {
                    cmd.arg("--prompt").arg(trimmed);
                }
            }

            if !use_gpu {
                cmd.arg("-ng");
            }

            if let Some(threads) = self.threads {
                cmd.arg("-t").arg(threads.to_string());
            }

            let vad_model_path = self.vad_model_path.read().await.clone();
            if let Some(ref vad_path) = vad_model_path {
                if vad_path.is_file() {
                    cmd.arg("--vad")
                        .arg("-vm")
                        .arg(vad_path)
                        .arg("-vt")
                        .arg(format!("{:.2}", params.vad_threshold))
                        .arg("-vspd")
                        .arg(params.vad_min_speech_ms.to_string())
                        .arg("-vsd")
                        .arg(params.vad_min_silence_ms.to_string())
                        .arg("-vmsd")
                        .arg("8")
                        .arg("-vp")
                        .arg(params.vad_pad_ms.to_string());
                    debug!(
                        vad_model = %vad_path.display(),
                        vad_threshold = params.vad_threshold,
                        "Native Silero VAD active for whisper-cli fallback"
                    );
                }
            }

            debug!(bin = %effective_bin.display(), wav = %wav_path.display(), "Invoking whisper-cli fallback");

            let output = cmd.output().await.map_err(|e| {
                AvError::Asr(format!(
                    "Failed to spawn whisper-cli ({}): {}",
                    effective_bin.display(),
                    e
                ))
            })?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(AvError::Asr(format!(
                    "whisper-cli exited with {}: {}",
                    output.status,
                    stderr.trim()
                )));
            }

            let json_content = tokio::fs::read_to_string(&json_path).await.map_err(|e| {
                AvError::Asr(format!(
                    "Failed to read whisper-cli JSON output {}: {}",
                    json_path.display(),
                    e
                ))
            })?;

            parse_whisper_json(&json_content, offset_ms)
        }
        .await;

        // Best-effort cleanup of temporary files.
        let _ = tokio::fs::remove_file(&wav_path).await;
        let _ = tokio::fs::remove_file(&json_path).await;

        result
    }

    async fn start_whisper_server(
        &self,
        server_bin: &Path,
        model_path: &Path,
        use_gpu: bool,
        vad_model_path: Option<PathBuf>,
        vad_threshold: f32,
        vad_pad_ms: u64,
    ) -> AvResult<ResidentWhisperServer> {
        let port = allocate_free_local_port().map_err(|e| {
            AvError::Asr(format!(
                "Failed to allocate local port for whisper-server: {}",
                e
            ))
        })?;

        let mut cmd = Command::new(server_bin);
        #[cfg(windows)]
        cmd.creation_flags(av_core_types::WIN_CREATE_NO_WINDOW);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .arg("-m")
            .arg(model_path)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-l")
            .arg("ja")
            .arg("-mc")
            .arg("0")
            .arg("-sns")
            .arg("-nth")
            .arg("0.55")
            .arg("-lpt")
            .arg("-0.90")
            .arg("-et")
            .arg("2.20");

        if !use_gpu {
            cmd.arg("-ng");
        }

        if let Some(threads) = self.threads {
            cmd.arg("-t").arg(threads.to_string());
        }

        let active_vad = match vad_model_path {
            Some(ref vad_path) if vad_path.is_file() => {
                cmd.arg("--vad")
                    .arg("-vm")
                    .arg(vad_path)
                    .arg("-vt")
                    .arg(format!("{:.2}", vad_threshold))
                    .arg("-vspd")
                    .arg("250")
                    .arg("-vsd")
                    .arg("300")
                    .arg("-vmsd")
                    .arg("8")
                    .arg("-vp")
                    .arg(vad_pad_ms.to_string());
                info!(
                    vad_model = %vad_path.display(),
                    vad_threshold,
                    vad_pad_ms,
                    port,
                    "Native Silero VAD active for resident whisper-server"
                );
                Some(vad_path.clone())
            }
            _ => None,
        };

        info!(
            bin = %server_bin.display(),
            model = %model_path.display(),
            port,
            use_gpu,
            native_vad = active_vad.is_some(),
            "Spawning resident whisper-server daemon"
        );

        let mut child = cmd.spawn().map_err(|e| {
            AvError::Asr(format!(
                "Failed to spawn whisper-server ({}): {}",
                server_bin.display(),
                e
            ))
        })?;

        let deadline = Instant::now() + WHISPER_SERVER_STARTUP_TIMEOUT;
        let mut ready = false;
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait().map_err(|e| {
                AvError::Asr(format!("Failed polling whisper-server process: {}", e))
            })? {
                return Err(AvError::Asr(format!(
                    "whisper-server exited prematurely during startup with {}",
                    status
                )));
            }

            if TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
                ready = true;
                break;
            }

            tokio::time::sleep(WHISPER_SERVER_POLL_INTERVAL).await;
        }

        if !ready {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(AvError::Asr(format!(
                "Timed out waiting for whisper-server TCP listener on port {} after {}s",
                port,
                WHISPER_SERVER_STARTUP_TIMEOUT.as_secs()
            )));
        }

        info!(
            path = %model_path.display(),
            port,
            native_vad = active_vad.is_some(),
            "Resident whisper-server ready"
        );

        Ok(ResidentWhisperServer {
            child,
            port,
            model_path: model_path.to_path_buf(),
            use_gpu,
            vad_model_path: active_vad,
            vad_threshold,
            vad_pad_ms,
        })
    }
}

impl Drop for WhisperCliAsrEngine {
    fn drop(&mut self) {
        if let Some(mut srv) = self.server.get_mut().take() {
            let _ = srv.child.start_kill();
        }
    }
}

#[async_trait]
impl AsrEngine for WhisperCliAsrEngine {
    fn uses_internal_vad(&self) -> bool {
        self.has_native_vad.load(Ordering::Acquire)
    }

    async fn load_model(&self, model_path: &Path) -> AvResult<()> {
        if !model_path.exists() {
            return Err(AvError::Asr(format!(
                "Whisper model file does not exist: {}",
                model_path.display()
            )));
        }

        let use_gpu = *self.use_gpu.read().await;
        let active_vad = self
            .vad_model_path
            .read()
            .await
            .clone()
            .filter(|p| p.is_file());
        self.has_native_vad
            .store(active_vad.is_some(), Ordering::Release);
        let vad_threshold = *self.preferred_vad_threshold.read().await;
        let vad_pad_ms = *self.preferred_vad_pad_ms.read().await;
        let mut server_guard = self.server.lock().await;

        // If the same model, GPU, & Silero VAD config is already running and listening, reuse it immediately.
        if let Some(ref mut srv) = *server_guard {
            let same_config = srv.model_path == model_path
                && srv.use_gpu == use_gpu
                && srv.vad_model_path == active_vad
                && !server_needs_vad_reconfigure(
                    srv.vad_model_path.is_some(),
                    srv.vad_threshold,
                    srv.vad_pad_ms,
                    vad_threshold,
                    vad_pad_ms,
                );
            let alive = matches!(srv.child.try_wait(), Ok(None));
            if same_config && alive && TcpStream::connect(("127.0.0.1", srv.port)).await.is_ok() {
                *self.model_path.write().await = Some(model_path.to_path_buf());
                debug!(
                    path = %model_path.display(),
                    port = srv.port,
                    native_vad = active_vad.is_some(),
                    "Resident whisper-server already loaded and ready"
                );
                return Ok(());
            }

            let _ = srv.child.kill().await;
            let _ = srv.child.wait().await;
            *server_guard = None;
        }

        let server_bin = resolve_tool_binary(Some("WHISPER_SERVER_BIN"), &["whisper-server"]);
        if server_bin.is_file() {
            let srv = self
                .start_whisper_server(
                    &server_bin,
                    model_path,
                    use_gpu,
                    active_vad,
                    vad_threshold,
                    vad_pad_ms,
                )
                .await?;
            *server_guard = Some(srv);
        } else {
            info!(
                path = %model_path.display(),
                "whisper-server not installed; using whisper-cli fallback"
            );
        }

        *self.model_path.write().await = Some(model_path.to_path_buf());
        Ok(())
    }

    async fn unload_model(&self) -> AvResult<()> {
        let mut server_guard = self.server.lock().await;
        if let Some(mut srv) = server_guard.take() {
            info!(port = srv.port, "Stopping resident whisper-server daemon");
            let _ = srv.child.kill().await;
            let _ = srv.child.wait().await;
        }
        *self.model_path.write().await = None;
        info!("Unloaded Whisper ASR model");
        Ok(())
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

        let model_path = self
            .model_path
            .read()
            .await
            .clone()
            .ok_or_else(|| AvError::Asr("ASR model is not loaded".to_string()))?;

        *self.preferred_vad_threshold.write().await = params.vad_threshold;
        *self.preferred_vad_pad_ms.write().await = params.vad_pad_ms;

        let mut restarted_for_vad = false;
        {
            let mut server_guard = self.server.lock().await;
            let needs_reconfigure = server_guard
                .as_ref()
                .map(|srv| {
                    server_needs_vad_reconfigure(
                        srv.vad_model_path.is_some(),
                        srv.vad_threshold,
                        srv.vad_pad_ms,
                        params.vad_threshold,
                        params.vad_pad_ms,
                    )
                })
                .unwrap_or(false);

            if needs_reconfigure {
                if let Some(mut srv) = server_guard.take() {
                    info!(
                        port = srv.port,
                        previous_threshold = srv.vad_threshold,
                        new_threshold = params.vad_threshold,
                        previous_pad_ms = srv.vad_pad_ms,
                        new_pad_ms = params.vad_pad_ms,
                        "Stopping resident whisper-server to reconfigure native Silero VAD sensitivity"
                    );
                    let _ = srv.child.kill().await;
                    let _ = srv.child.wait().await;
                    restarted_for_vad = true;
                }
            }
        }

        if restarted_for_vad {
            if let Err(err) = self.load_model(&model_path).await {
                warn!(
                    error = %err,
                    "Failed restarting resident whisper-server after VAD sensitivity change; falling back to whisper-cli"
                );
            }
        }

        if let Some(port) = self.active_server_port().await {
            return self
                .transcribe_via_server(port, samples, sample_rate, offset_ms, params)
                .await;
        }

        // If whisper-server is installed (e.g., stopped after a Silero VAD config change),
        // restart it cleanly before falling back to one-shot whisper-cli.
        if !restarted_for_vad {
            let server_bin = resolve_tool_binary(Some("WHISPER_SERVER_BIN"), &["whisper-server"]);
            if server_bin.is_file() {
                match self.load_model(&model_path).await {
                    Ok(()) => {
                        if let Some(port) = self.active_server_port().await {
                            return self
                                .transcribe_via_server(port, samples, sample_rate, offset_ms, params)
                                .await;
                        }
                    }
                    Err(err) => {
                        warn!(error = %err, "Failed restarting resident whisper-server; falling back to whisper-cli");
                    }
                }
            }
        }

        self.transcribe_via_cli(&model_path, samples, sample_rate, offset_ms, params)
            .await
    }
}

fn server_needs_vad_reconfigure(
    srv_vad_active: bool,
    srv_threshold: f32,
    srv_pad_ms: u64,
    req_threshold: f32,
    req_pad_ms: u64,
) -> bool {
    srv_vad_active && ((srv_threshold - req_threshold).abs() > 0.02 || srv_pad_ms != req_pad_ms)
}

fn allocate_free_local_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

fn build_whisper_multipart_body(
    boundary: &str,
    wav_bytes: &[u8],
    params: &DefensiveDecodingParams,
) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav_bytes.len() + 1024);

    // Binary WAV file part
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(wav_bytes);
    body.extend_from_slice(b"\r\n");

    let mut append_field = |name: &str, value: &str| {
        body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{}\"\r\n\r\n", name).as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    };

    append_field("response_format", "verbose_json");
    append_field("language", &params.language);
    append_field("beam_size", &params.beam_size.to_string());
    append_field("temperature", &format!("{:.2}", params.temperature));
    append_field("temperature_inc", &format!("{:.2}", params.temperature_inc));
    append_field(
        "no_speech_thold",
        &format!("{:.2}", params.no_speech_threshold),
    );
    append_field(
        "entropy_thold",
        &format!("{:.2}", params.compression_ratio_threshold),
    );
    append_field(
        "logprob_thold",
        &format!("{:.2}", params.logprob_threshold),
    );

    if let Some(ref prompt) = params.initial_prompt {
        let trimmed = prompt.trim();
        if !trimmed.is_empty() {
            append_field("prompt", trimmed);
        }
    }

    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
    body
}

/// Encodes mono 16-bit PCM WAV bytes in memory from normalized `f32` audio samples (`[-1.0, 1.0]`).
pub fn encode_wav_pcm16_bytes(samples: &[f32], sample_rate: u32) -> AvResult<Vec<u8>> {
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let block_align: u16 = channels * (bits_per_sample / 8);
    let byte_rate: u32 = sample_rate * (block_align as u32);
    let data_len: u32 = (samples.len() * 2)
        .try_into()
        .map_err(|_| AvError::Asr("Audio slice exceeds WAV size limit".to_string()))?;
    let riff_size: u32 = 36u32.saturating_add(data_len);

    let mut buf = Vec::with_capacity(44 + data_len as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    buf.extend_from_slice(&1u16.to_le_bytes()); // AudioFormat = 1 (PCM)
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());

    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * 32767.0).round() as i16;
        buf.extend_from_slice(&pcm.to_le_bytes());
    }

    Ok(buf)
}

/// Writes mono 16-bit PCM WAV from normalized `f32` audio samples (`[-1.0, 1.0]`).
pub fn write_wav_pcm16(path: &Path, samples: &[f32], sample_rate: u32) -> AvResult<()> {
    let buf = encode_wav_pcm16_bytes(samples, sample_rate)?;
    std::fs::write(path, buf)?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct WhisperJsonOutput {
    #[serde(default)]
    transcription: Vec<WhisperJsonSegment>,
}

#[derive(Debug, Deserialize)]
struct WhisperVerboseJsonOutput {
    #[serde(default)]
    segments: Option<Vec<WhisperVerboseSegment>>,
    #[serde(default)]
    transcription: Option<Vec<WhisperJsonSegment>>,
}

#[derive(Debug, Deserialize)]
struct WhisperVerboseSegment {
    #[serde(default)]
    start: f64,
    #[serde(default)]
    end: f64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    avg_logprob: Option<f32>,
    #[serde(default)]
    no_speech_prob: Option<f32>,
    #[serde(default)]
    compression_ratio: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct WhisperJsonSegment {
    #[serde(default)]
    timestamps: Option<WhisperTimestamps>,
    #[serde(default)]
    offsets: Option<WhisperOffsets>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    tokens: Vec<WhisperJsonToken>,
    #[serde(default)]
    avg_logprob: Option<f32>,
    #[serde(default)]
    no_speech_prob: Option<f32>,
    #[serde(default)]
    compression_ratio: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct WhisperTimestamps {
    from: String,
    to: String,
}

#[derive(Debug, Deserialize)]
struct WhisperOffsets {
    from: u64,
    to: u64,
}

#[derive(Debug, Deserialize)]
struct WhisperJsonToken {
    #[serde(default)]
    text: String,
    #[serde(default)]
    p: Option<f32>,
}

/// Parses `whisper-cli -ojf` JSON output into `Vec<RawAsrSegment>` with `offset_ms` applied.
pub fn parse_whisper_json(json_str: &str, offset_ms: u64) -> AvResult<Vec<RawAsrSegment>> {
    let parsed: WhisperJsonOutput = serde_json::from_str(json_str)?;
    Ok(convert_whisper_json_segments(parsed.transcription, offset_ms))
}

/// Parses `whisper-server` `verbose_json` output (OpenAI `segments` format) as well as
/// `whisper.cpp` native `transcription` JSON format, applying `offset_ms` to all timestamps.
pub fn parse_whisper_verbose_json(json_str: &str, offset_ms: u64) -> AvResult<Vec<RawAsrSegment>> {
    let parsed: WhisperVerboseJsonOutput = serde_json::from_str(json_str)?;

    if let Some(segs) = parsed.segments {
        if !segs.is_empty() || parsed.transcription.is_none() {
            let mut out = Vec::with_capacity(segs.len());
            for seg in segs {
                let text = seg.text.trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let rel_start = (seg.start.max(0.0) * 1000.0).round() as u64;
                let rel_end = (seg.end.max(0.0) * 1000.0).round() as u64;
                let avg_logprob = seg.avg_logprob.unwrap_or(-0.25);
                let no_speech_prob = seg.no_speech_prob.unwrap_or(0.05);
                let compression_ratio = seg
                    .compression_ratio
                    .unwrap_or_else(|| estimate_compression_ratio(&text));

                out.push(RawAsrSegment {
                    start_ms: offset_ms.saturating_add(rel_start),
                    end_ms: offset_ms.saturating_add(rel_end.max(rel_start)),
                    text,
                    avg_logprob,
                    no_speech_prob,
                    compression_ratio,
                });
            }
            return Ok(out);
        }
    }

    if let Some(transcription) = parsed.transcription {
        return Ok(convert_whisper_json_segments(transcription, offset_ms));
    }

    Ok(Vec::new())
}

fn convert_whisper_json_segments(
    transcription: Vec<WhisperJsonSegment>,
    offset_ms: u64,
) -> Vec<RawAsrSegment> {
    let mut segments = Vec::with_capacity(transcription.len());

    for seg in transcription {
        let text = seg.text.trim().to_string();
        if text.is_empty() {
            continue;
        }

        let (rel_start, rel_end) = if let Some(offsets) = seg.offsets {
            (offsets.from, offsets.to)
        } else if let Some(ts) = seg.timestamps {
            let s = parse_whisper_timestamp_ms(&ts.from).unwrap_or(0);
            let e = parse_whisper_timestamp_ms(&ts.to).unwrap_or(s);
            (s, e)
        } else {
            warn!("Whisper JSON segment missing both offsets and timestamps; skipping");
            continue;
        };

        let avg_logprob = seg
            .avg_logprob
            .unwrap_or_else(|| estimate_avg_logprob(&seg.tokens));
        let no_speech_prob = seg
            .no_speech_prob
            .unwrap_or_else(|| estimate_no_speech_prob(&seg.tokens));
        let compression_ratio = seg
            .compression_ratio
            .unwrap_or_else(|| estimate_compression_ratio(&text));

        segments.push(RawAsrSegment {
            start_ms: offset_ms.saturating_add(rel_start),
            end_ms: offset_ms.saturating_add(rel_end.max(rel_start)),
            text,
            avg_logprob,
            no_speech_prob,
            compression_ratio,
        });
    }

    segments
}

fn parse_whisper_timestamp_ms(ts: &str) -> Option<u64> {
    // Formats like "00:01:23,450" or "00:01:23.450"
    let normalized = ts.trim().replace(',', ".");
    let mut parts = normalized.split(':');
    let hours: u64 = parts.next()?.parse().ok()?;
    let minutes: u64 = parts.next()?.parse().ok()?;
    let sec_part = parts.next()?;
    let mut sec_split = sec_part.split('.');
    let seconds: u64 = sec_split.next()?.parse().ok()?;
    let millis_str = sec_split.next().unwrap_or("0");
    let millis: u64 = match millis_str.len() {
        0 => 0,
        1 => millis_str.parse::<u64>().ok()? * 100,
        2 => millis_str.parse::<u64>().ok()? * 10,
        _ => millis_str[..3].parse::<u64>().ok()?,
    };
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
}

fn estimate_avg_logprob(tokens: &[WhisperJsonToken]) -> f32 {
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for tok in tokens {
        if tok.text.starts_with("[_") && tok.text.ends_with(']') {
            continue;
        }
        if let Some(p) = tok.p {
            sum += p.clamp(1e-6, 1.0).ln();
            count += 1;
        }
    }
    if count == 0 {
        -0.25
    } else {
        sum / count as f32
    }
}

fn estimate_no_speech_prob(tokens: &[WhisperJsonToken]) -> f32 {
    for tok in tokens {
        if tok.text.contains("NO_SPEECH") || tok.text.contains("NOSPEECH") {
            if let Some(p) = tok.p {
                return p.clamp(0.0, 1.0);
            }
        }
    }
    0.05
}

fn estimate_compression_ratio(text: &str) -> f32 {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.len() < 4 {
        return 1.0;
    }
    let mut unique = std::collections::HashSet::new();
    for c in &chars {
        unique.insert(*c);
    }
    let ratio = chars.len() as f32 / (unique.len().max(1) as f32);
    // Normalize into a typical Whisper compression_ratio scale (~1.0 for normal text, >2.4 for loops).
    (ratio * 0.65).max(1.0)
}

/// Deterministic offline mock Japanese ASR engine for tests and model-free demo mode.
///
/// Emits realistic Japanese dialogue segments plus a simulated Whisper hallucination
/// cue (`ご視聴ありがとうございました`) so downstream subtitle sanitization can be verified offline.
pub struct MockAsrEngine {
    loaded_model: RwLock<Option<PathBuf>>,
}

impl MockAsrEngine {
    pub fn new() -> Self {
        Self {
            loaded_model: RwLock::new(None),
        }
    }
}

impl Default for MockAsrEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl AsrEngine for MockAsrEngine {
    async fn load_model(&self, model_path: &Path) -> AvResult<()> {
        *self.loaded_model.write().await = Some(model_path.to_path_buf());
        Ok(())
    }

    async fn unload_model(&self) -> AvResult<()> {
        *self.loaded_model.write().await = None;
        Ok(())
    }

    async fn transcribe_pcm(
        &self,
        samples: &[f32],
        sample_rate: u32,
        offset_ms: u64,
        _params: &DefensiveDecodingParams,
    ) -> AvResult<Vec<RawAsrSegment>> {
        if samples.is_empty() {
            return Ok(Vec::new());
        }

        let sr = sample_rate.max(1) as u64;
        let duration_ms = ((samples.len() as u64) * 1000 / sr).max(3_000);

        // Pick deterministic dialogue rotation based on chunk offset.
        let scripts: &[(&str, &str)] = &[
            ("ねえ、今日は本当にありがとう。", "また明日も会えるよね？"),
            ("ちょっと待って、そんなこと急に言われても困るよ。", "でも、君の気持ちはちゃんと伝わった。"),
            ("雨が降ってきたね、傘を持ってきてよかった。", "もう少しだけここにいてもいい？"),
        ];
        let idx = ((offset_ms / 10_000) as usize) % scripts.len();
        let (line1, line2) = scripts[idx];

        let seg1_end = (duration_ms / 3).max(1_000).min(duration_ms);
        let seg2_start = (seg1_end + 250).min(duration_ms);
        let seg2_end = ((duration_ms * 2) / 3).max(seg2_start + 500).min(duration_ms);
        let hall_start = (seg2_end + 200).min(duration_ms);
        let hall_end = duration_ms.max(hall_start + 300);

        Ok(vec![
            RawAsrSegment {
                start_ms: offset_ms,
                end_ms: offset_ms + seg1_end,
                text: line1.to_string(),
                avg_logprob: -0.18,
                no_speech_prob: 0.04,
                compression_ratio: 1.15,
            },
            RawAsrSegment {
                start_ms: offset_ms + seg2_start,
                end_ms: offset_ms + seg2_end,
                text: line2.to_string(),
                avg_logprob: -0.22,
                no_speech_prob: 0.06,
                compression_ratio: 1.18,
            },
            // Simulated classic Whisper trailing-silence hallucination for sanitizer tests/demos.
            RawAsrSegment {
                start_ms: offset_ms + hall_start,
                end_ms: offset_ms + hall_end,
                text: "ご視聴ありがとうございました".to_string(),
                avg_logprob: -0.92,
                no_speech_prob: 0.78,
                compression_ratio: 1.30,
            },
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use av_core_types::PipelineConfig;

    #[test]
    fn multipart_body_includes_beam_size_and_defensive_fields() {
        let mut cfg = PipelineConfig::default();
        cfg.custom_glossary = vec![("先輩".to_string(), "前辈".to_string())];
        let params = cfg.defensive_decoding_params();

        let body = build_whisper_multipart_body("TestBoundary", b"RIFFtest", &params);
        let body_str = String::from_utf8_lossy(&body);

        assert!(body_str.contains("name=\"response_format\"\r\n\r\nverbose_json\r\n"));
        assert!(body_str.contains("name=\"language\"\r\n\r\nja\r\n"));
        assert!(body_str.contains("name=\"beam_size\"\r\n\r\n2\r\n"));
        assert!(body_str.contains("name=\"temperature\"\r\n\r\n0.00\r\n"));
        assert!(body_str.contains("name=\"temperature_inc\"\r\n\r\n0.20\r\n"));
        assert!(body_str.contains("name=\"no_speech_thold\"\r\n\r\n0.60\r\n"));
        assert!(body_str.contains("name=\"entropy_thold\"\r\n\r\n2.20\r\n"));
        assert!(body_str.contains("name=\"logprob_thold\"\r\n\r\n-1.00\r\n"));
        assert!(body_str.contains("name=\"prompt\"\r\n\r\n先輩\r\n"));
    }

    #[tokio::test]
    async fn set_vad_model_path_updates_engine_state() {
        let engine = WhisperCliAsrEngine::new("/nonexistent/whisper-cli", true);
        assert!(engine.vad_model_path().await.is_none());

        let vad_path = PathBuf::from("/tmp/ggml-silero-v6.2.0.bin");
        engine.set_vad_model_path(Some(vad_path.clone())).await;
        assert_eq!(engine.vad_model_path().await, Some(vad_path));

        engine.set_vad_model_path(None).await;
        assert!(engine.vad_model_path().await.is_none());
    }

    #[tokio::test]
    async fn uses_internal_vad_tracks_existing_vad_model_file() {
        let engine = WhisperCliAsrEngine::new("/nonexistent/whisper-cli", true);
        assert!(!engine.uses_internal_vad());

        let missing = PathBuf::from("/nonexistent/ggml-silero-v6.2.0.bin");
        engine.set_vad_model_path(Some(missing)).await;
        assert!(!engine.uses_internal_vad());

        let temp_vad = std::env::temp_dir().join(format!("av_test_silero_{}.bin", Uuid::new_v4()));
        std::fs::write(&temp_vad, b"dummy-silero-vad").expect("write temp vad file");

        engine.set_vad_model_path(Some(temp_vad.clone())).await;
        assert!(engine.uses_internal_vad());

        engine.set_vad_model_path(None).await;
        assert!(!engine.uses_internal_vad());

        let _ = std::fs::remove_file(&temp_vad);
    }

    #[test]
    fn server_needs_vad_reconfigure_checks_activity_and_sensitivity_delta() {
        // Inactive native VAD never triggers a restart even if requested params differ.
        assert!(!server_needs_vad_reconfigure(false, 0.50, 200, 0.35, 280));
        assert!(!server_needs_vad_reconfigure(false, 0.50, 200, 0.65, 150));

        // Active native VAD with identical or within-tolerance params does not restart.
        assert!(!server_needs_vad_reconfigure(true, 0.50, 200, 0.50, 200));
        assert!(!server_needs_vad_reconfigure(true, 0.50, 200, 0.515, 200));

        // Active native VAD with threshold delta > 0.02 or pad change triggers restart.
        assert!(server_needs_vad_reconfigure(true, 0.50, 200, 0.35, 200));
        assert!(server_needs_vad_reconfigure(true, 0.50, 200, 0.65, 200));
        assert!(server_needs_vad_reconfigure(true, 0.50, 200, 0.50, 280));
        assert!(server_needs_vad_reconfigure(true, 0.50, 200, 0.65, 150));
    }
}
