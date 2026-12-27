use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use av_core_types::{
    resolve_tool_binary, AudioChunk, AudioEnhancementMode, AudioExtractor, AvError, AvResult,
};
use tokio::process::Command;
use tracing::{debug, info, warn};

use crate::mdx_vocal::{discover_mdx_vocal_model, OnnxMdxVocalSeparator, MDX_SAMPLE_RATE};

fn configure_tokio_no_window(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        _cmd.creation_flags(av_core_types::WIN_CREATE_NO_WINDOW);
    }
}

/// Target sample rate expected by Silero VAD and Whisper models.
pub const DEFAULT_SAMPLE_RATE: u32 = 16_000;

/// Peak amplitude ceiling enforced by `normalize_rms`.
pub const PEAK_LIMIT: f32 = 0.98;

/// Vocal-focused FFmpeg pre-filter chain: strips sub-85 Hz rumble and >7.6 kHz hiss/bleed,
/// then applies gentle dynamic range compression so faint whispers remain intelligible for VAD & ASR.
pub const VOCAL_PREFILTER_CHAIN: &str =
    "highpass=f=85,lowpass=f=7600,acompressor=threshold=-20dB:ratio=2.5:attack=10:release=120";

/// Zero-download real-time adaptive FFT spectral denoising chain (`afftdn` with dynamic noise floor
/// tracking `tn=1` and moderate 10 dB reduction to preserve Japanese whispers) followed by
/// speech-aware dynamic leveling (`speechnorm`).
pub const SPEECH_DENOISE_FILTER_CHAIN: &str =
    "highpass=f=85,lowpass=f=7600,afftdn=nr=10:nf=-40:tn=1,speechnorm=e=4:r=0.0005:l=1";

/// Common `.rnnn` RNNoise model filenames searched in priority order.
const RNNOISE_MODEL_FILENAMES: &[&str] = &[
    "rnnoise.rnnn",
    "sh.rnnn",
    "std.rnnn",
    "bd.rnnn",
    "cb.rnnn",
];

/// Escapes a filesystem path for safe embedding inside an FFmpeg filtergraph argument across
/// macOS, Linux, and Windows (normalizes `\` to `/` and escapes `:`, `'`, `[`, `]`, `,`, `;`).
pub fn escape_ffmpeg_filter_path(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut escaped = String::with_capacity(normalized.len() + 8);
    for ch in normalized.chars() {
        match ch {
            ':' | '\'' | '[' | ']' | ',' | ';' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Builds an FFmpeg neural speech-denoising filter chain using `arnndn` with the given `.rnnn`
/// model path (`mix=0.85` preserves natural voice timbre and faint whispers while removing 85%
/// of broadband/ambient noise).
pub fn build_rnnoise_filter_chain(model_path: &Path) -> String {
    format!(
        "highpass=f=85,lowpass=f=7600,arnndn=m='{}':mix=0.85,speechnorm=e=4:r=0.0005:l=1",
        escape_ffmpeg_filter_path(model_path)
    )
}

/// Discovers an optional `.rnnn` RNNoise model file by first checking the `AV_RNNOISE_MODEL`
/// environment variable and then scanning `search_dirs` for common `.rnnn` filenames in priority order.
pub fn discover_rnnoise_model(search_dirs: &[&Path]) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("AV_RNNOISE_MODEL") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let candidate = PathBuf::from(trimmed);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    for dir in search_dirs {
        for filename in RNNOISE_MODEL_FILENAMES {
            let candidate = dir.join(filename);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Extracts 16kHz mono float32 PCM audio chunks from arbitrary media files via `ffmpeg` / `ffprobe`,
/// with optional adaptive spectral/RNNoise denoising and ONNX `UVR-MDX-NET` vocal separation.
#[derive(Debug, Clone)]
pub struct FfmpegAudioExtractor {
    ffmpeg_bin: String,
    ffprobe_bin: String,
    sample_rate: u32,
    normalize_target_rms: Option<f32>,
    vocal_filter: bool,
    rnnoise_model_path: Option<PathBuf>,
    models_dir: Option<PathBuf>,
    vocal_separator: Arc<OnnxMdxVocalSeparator>,
    enhancement_warning: Arc<Mutex<Option<String>>>,
}

impl Default for FfmpegAudioExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl FfmpegAudioExtractor {
    pub fn new() -> Self {
        Self {
            ffmpeg_bin: resolve_tool_binary(Some("FFMPEG_BIN"), &["ffmpeg"])
                .to_string_lossy()
                .to_string(),
            ffprobe_bin: resolve_tool_binary(Some("FFPROBE_BIN"), &["ffprobe"])
                .to_string_lossy()
                .to_string(),
            sample_rate: DEFAULT_SAMPLE_RATE,
            normalize_target_rms: Some(0.08),
            vocal_filter: true,
            rnnoise_model_path: discover_rnnoise_model(&[]),
            models_dir: None,
            vocal_separator: Arc::new(OnnxMdxVocalSeparator::new()),
            enhancement_warning: Arc::new(Mutex::new(None)),
        }
    }

    pub fn with_binaries(
        mut self,
        ffmpeg_bin: impl Into<String>,
        ffprobe_bin: impl Into<String>,
    ) -> Self {
        self.ffmpeg_bin = ffmpeg_bin.into();
        self.ffprobe_bin = ffprobe_bin.into();
        self
    }

    pub fn with_sample_rate(mut self, sample_rate: u32) -> Self {
        self.sample_rate = sample_rate;
        self
    }

    /// Configures optional post-extraction RMS normalization (`None` disables normalization).
    pub fn with_normalize_target_rms(mut self, target_rms: Option<f32>) -> Self {
        self.normalize_target_rms = target_rms;
        self
    }

    /// Enables or disables the speech denoising / vocal pre-filter chain.
    pub fn with_vocal_filter(mut self, enabled: bool) -> Self {
        self.vocal_filter = enabled;
        self
    }

    /// Configures an optional `.rnnn` RNNoise neural denoiser model path for FFmpeg `arnndn`.
    pub fn with_rnnoise_model(mut self, path: Option<PathBuf>) -> Self {
        self.rnnoise_model_path = path;
        self
    }

    /// Configures the managed local models directory so optional `.rnnn` (RNNoise) and
    /// `Kim_Vocal_2.onnx` (UVR MDX-Net) models are discovered live as soon as downloaded.
    pub fn with_models_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        let dir_path = dir.into();
        if self.rnnoise_model_path.is_none() {
            self.rnnoise_model_path = discover_rnnoise_model(&[dir_path.as_path()]);
        }
        self.models_dir = Some(dir_path);
        self
    }

    fn record_enhancement_warning(&self, msg: impl Into<String>) {
        if let Ok(mut guard) = self.enhancement_warning.lock() {
            *guard = Some(msg.into());
        }
    }

    fn resolve_live_rnnoise_model(&self) -> Option<PathBuf> {
        if let Some(ref explicit) = self.rnnoise_model_path {
            if explicit.is_file() {
                return Some(explicit.clone());
            }
        }
        if let Some(ref dir) = self.models_dir {
            return discover_rnnoise_model(&[dir.as_path()]);
        }
        discover_rnnoise_model(&[])
    }

    fn resolve_live_mdx_vocal_model(&self) -> Option<PathBuf> {
        if let Some(ref dir) = self.models_dir {
            return discover_mdx_vocal_model(&[dir.as_path()]);
        }
        discover_mdx_vocal_model(&[])
    }

    /// Returns the primary active FFmpeg `-af` filter chain for this extractor configuration.
    pub fn active_filter_chain(&self) -> Option<String> {
        if !self.vocal_filter {
            return None;
        }
        if let Some(model_path) = self.resolve_live_rnnoise_model() {
            return Some(build_rnnoise_filter_chain(&model_path));
        }
        Some(SPEECH_DENOISE_FILTER_CHAIN.to_string())
    }

    fn filter_fallback_tiers(&self, mode: AudioEnhancementMode) -> Vec<Option<String>> {
        if !self.vocal_filter || mode == AudioEnhancementMode::Off {
            return vec![None];
        }
        let mut tiers = Vec::with_capacity(4);
        if let Some(model_path) = self.resolve_live_rnnoise_model() {
            tiers.push(Some(build_rnnoise_filter_chain(&model_path)));
        }
        tiers.push(Some(SPEECH_DENOISE_FILTER_CHAIN.to_string()));
        tiers.push(Some(VOCAL_PREFILTER_CHAIN.to_string()));
        tiers.push(None);
        tiers
    }

    fn build_extract_args_with_filter(
        &self,
        media_path: &Path,
        extract_start_ms: u64,
        extract_duration_ms: u64,
        filter_chain: Option<&str>,
    ) -> Vec<OsString> {
        let ss_arg = format!("{:.3}", extract_start_ms as f64 / 1000.0);
        let dur_arg = format!("{:.3}", extract_duration_ms as f64 / 1000.0);
        let sr_arg = self.sample_rate.to_string();

        let mut args: Vec<OsString> =
            Vec::with_capacity(if filter_chain.is_some() { 20 } else { 18 });
        args.extend([
            OsString::from("-nostdin"),
            OsString::from("-hide_banner"),
            OsString::from("-loglevel"),
            OsString::from("error"),
            OsString::from("-ss"),
            OsString::from(ss_arg),
            OsString::from("-i"),
            media_path.as_os_str().to_os_string(),
            OsString::from("-t"),
            OsString::from(dur_arg),
            OsString::from("-vn"),
            OsString::from("-ac"),
            OsString::from("1"),
            OsString::from("-ar"),
            OsString::from(sr_arg),
        ]);

        if let Some(chain) = filter_chain {
            args.push(OsString::from("-af"));
            args.push(OsString::from(chain));
        }

        args.extend([
            OsString::from("-f"),
            OsString::from("f32le"),
            OsString::from("pipe:1"),
        ]);

        args
    }

    /// Builds the `ffmpeg` CLI argument vector for extracting a 16kHz mono f32le PCM chunk.
    pub fn build_extract_args(
        &self,
        media_path: &Path,
        extract_start_ms: u64,
        extract_duration_ms: u64,
        use_vocal_filter: bool,
    ) -> Vec<OsString> {
        let filter_chain = if use_vocal_filter {
            self.active_filter_chain()
        } else {
            None
        };
        self.build_extract_args_with_filter(
            media_path,
            extract_start_ms,
            extract_duration_ms,
            filter_chain.as_deref(),
        )
    }

    async fn run_ffmpeg(
        &self,
        media_path: &Path,
        args: &[OsString],
    ) -> AvResult<std::process::Output> {
        let mut cmd = Command::new(&self.ffmpeg_bin);
        configure_tokio_no_window(&mut cmd);
        cmd.args(args).output().await.map_err(|e| {
            AvError::MediaExtraction(format!(
                "failed to spawn `{}` for {}: {e}",
                self.ffmpeg_bin,
                media_path.display()
            ))
        })
    }

    async fn extract_stereo_44k_pcm(
        &self,
        media_path: &Path,
        chunk_index: u32,
        extract_start_ms: u64,
        extract_duration_ms: u64,
    ) -> AvResult<Vec<f32>> {
        let ss_arg = format!("{:.3}", extract_start_ms as f64 / 1000.0);
        let dur_arg = format!("{:.3}", extract_duration_ms as f64 / 1000.0);
        let sr_arg = MDX_SAMPLE_RATE.to_string();

        let args = vec![
            OsString::from("-nostdin"),
            OsString::from("-hide_banner"),
            OsString::from("-loglevel"),
            OsString::from("error"),
            OsString::from("-ss"),
            OsString::from(ss_arg),
            OsString::from("-i"),
            media_path.as_os_str().to_os_string(),
            OsString::from("-t"),
            OsString::from(dur_arg),
            OsString::from("-vn"),
            OsString::from("-ac"),
            OsString::from("2"),
            OsString::from("-ar"),
            OsString::from(sr_arg),
            OsString::from("-f"),
            OsString::from("f32le"),
            OsString::from("pipe:1"),
        ];

        let output = self.run_ffmpeg(media_path, &args).await?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AvError::MediaExtraction(format!(
                "ffmpeg stereo 44.1kHz extraction exited with {} for chunk {chunk_index}: {}",
                output.status,
                stderr.trim()
            )));
        }

        let samples: Vec<f32> = output
            .stdout
            .chunks_exact(4)
            .map(|bytes| {
                let value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                if value.is_finite() {
                    value
                } else {
                    0.0
                }
            })
            .collect();
        Ok(samples)
    }

    async fn extract_mono_filtered_pcm(
        &self,
        media_path: &Path,
        chunk_index: u32,
        extract_start_ms: u64,
        extract_duration_ms: u64,
        mode: AudioEnhancementMode,
    ) -> AvResult<Vec<f32>> {
        let filter_tiers = self.filter_fallback_tiers(mode);
        let mut succeeded_output: Option<std::process::Output> = None;
        let mut last_failed_output: Option<std::process::Output> = None;

        for (tier_idx, filter_chain) in filter_tiers.iter().enumerate() {
            let args = self.build_extract_args_with_filter(
                media_path,
                extract_start_ms,
                extract_duration_ms,
                filter_chain.as_deref(),
            );
            let output = self.run_ffmpeg(media_path, &args).await?;
            if output.status.success() {
                succeeded_output = Some(output);
                break;
            }

            if tier_idx + 1 < filter_tiers.len() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                warn!(
                    chunk_index,
                    path = %media_path.display(),
                    tier = tier_idx + 1,
                    total_tiers = filter_tiers.len(),
                    status = %output.status,
                    stderr = %stderr.trim(),
                    "ffmpeg audio filter tier failed; falling back to next tier"
                );
            }
            last_failed_output = Some(output);
        }

        let output = match succeeded_output {
            Some(out) => out,
            None => {
                let failed = last_failed_output.expect("filter_fallback_tiers is always non-empty");
                let stderr = String::from_utf8_lossy(&failed.stderr);
                return Err(AvError::MediaExtraction(format!(
                    "ffmpeg exited with {} extracting chunk {chunk_index} of {}: {}",
                    failed.status,
                    media_path.display(),
                    stderr.trim()
                )));
            }
        };

        let raw_bytes = &output.stdout;
        if raw_bytes.len() % 4 != 0 {
            warn!(
                chunk_index,
                remainder = raw_bytes.len() % 4,
                "Trailing incomplete f32le PCM bytes from ffmpeg ignored"
            );
        }

        let samples: Vec<f32> = raw_bytes
            .chunks_exact(4)
            .map(|bytes| {
                let value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                if value.is_finite() {
                    value
                } else {
                    0.0
                }
            })
            .collect();

        Ok(samples)
    }
}

#[async_trait]
impl AudioExtractor for FfmpegAudioExtractor {
    async fn probe_duration_ms(&self, media_path: &Path) -> AvResult<u64> {
        debug!(path = %media_path.display(), "Probing media duration with ffprobe");

        let mut cmd = Command::new(&self.ffprobe_bin);
        configure_tokio_no_window(&mut cmd);
        let output = cmd
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "default=noprint_wrappers=1:nokey=1",
            ])
            .arg(media_path)
            .output()
            .await
            .map_err(|e| {
                AvError::MediaExtraction(format!(
                    "failed to spawn `{}` for {}: {e}",
                    self.ffprobe_bin,
                    media_path.display()
                ))
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AvError::MediaExtraction(format!(
                "ffprobe exited with {} for {}: {}",
                output.status,
                media_path.display(),
                stderr.trim()
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let raw = stdout.trim();
        let seconds: f64 = raw.parse().map_err(|e| {
            AvError::MediaExtraction(format!(
                "failed to parse ffprobe duration `{raw}` for {}: {e}",
                media_path.display()
            ))
        })?;

        if !seconds.is_finite() || seconds < 0.0 {
            return Err(AvError::MediaExtraction(format!(
                "invalid media duration `{seconds}` for {}",
                media_path.display()
            )));
        }

        Ok((seconds * 1000.0).round() as u64)
    }

    async fn extract_chunk(
        &self,
        media_path: &Path,
        chunk_index: u32,
        logical_start_ms: u64,
        logical_end_ms: u64,
        overlap_ms: u64,
    ) -> AvResult<AudioChunk> {
        self.extract_chunk_with_mode(
            media_path,
            chunk_index,
            logical_start_ms,
            logical_end_ms,
            overlap_ms,
            AudioEnhancementMode::Standard,
        )
        .await
    }

    async fn extract_chunk_with_mode(
        &self,
        media_path: &Path,
        chunk_index: u32,
        logical_start_ms: u64,
        logical_end_ms: u64,
        overlap_ms: u64,
        mode: AudioEnhancementMode,
    ) -> AvResult<AudioChunk> {
        if logical_end_ms <= logical_start_ms {
            return Err(AvError::InvalidInput(format!(
                "logical_end_ms ({logical_end_ms}) must be greater than logical_start_ms ({logical_start_ms})"
            )));
        }

        let extract_start_ms = logical_start_ms.saturating_sub(overlap_ms);
        let extract_end_ms = logical_end_ms.saturating_add(overlap_ms);
        let extract_duration_ms = extract_end_ms.saturating_sub(extract_start_ms);

        debug!(
            path = %media_path.display(),
            chunk_index,
            extract_start_ms,
            extract_duration_ms,
            sample_rate = self.sample_rate,
            mode = ?mode,
            "Extracting PCM audio chunk with ffmpeg"
        );

        let mut samples = if mode == AudioEnhancementMode::VocalSeparation {
            if let Some(model_path) = self.resolve_live_mdx_vocal_model() {
                match self
                    .extract_stereo_44k_pcm(
                        media_path,
                        chunk_index,
                        extract_start_ms,
                        extract_duration_ms,
                    )
                    .await
                {
                    Ok(stereo_44k) => {
                        let sep = Arc::clone(&self.vocal_separator);
                        let target_sr = self.sample_rate;
                        let model_for_task = model_path.clone();
                        let sep_res = tokio::task::spawn_blocking(move || {
                            sep.separate_interleaved_44k_to_mono(
                                &model_for_task,
                                &stereo_44k,
                                target_sr,
                            )
                        })
                        .await
                        .map_err(|e| {
                            AvError::MediaExtraction(format!(
                                "ONNX vocal separation task panicked: {e}"
                            ))
                        })
                        .and_then(|inner| inner);

                        match sep_res {
                            Ok(vocals_16k) => {
                                info!(
                                    chunk_index,
                                    model = %model_path.display(),
                                    samples = vocals_16k.len(),
                                    "Separated clean vocals via ONNX UVR-MDX-NET"
                                );
                                vocals_16k
                            }
                            Err(err) => {
                                let msg = err.to_string();
                                warn!(
                                    chunk_index,
                                    error = %msg,
                                    "ONNX vocal separation unavailable; falling back to standard speech denoising"
                                );
                                self.record_enhancement_warning(msg);
                                self.extract_mono_filtered_pcm(
                                    media_path,
                                    chunk_index,
                                    extract_start_ms,
                                    extract_duration_ms,
                                    AudioEnhancementMode::Standard,
                                )
                                .await?
                            }
                        }
                    }
                    Err(err) => {
                        warn!(
                            chunk_index,
                            error = %err,
                            "Stereo 44.1kHz extraction failed; falling back to standard speech denoising"
                        );
                        self.extract_mono_filtered_pcm(
                            media_path,
                            chunk_index,
                            extract_start_ms,
                            extract_duration_ms,
                            AudioEnhancementMode::Standard,
                        )
                        .await?
                    }
                }
            } else {
                self.record_enhancement_warning(
                    "未下载人声分离模型 (Kim_Vocal_2.onnx)，请先在「模型管家 → 其他可选模型」中下载；当前暂用标准语音降噪",
                );
                self.extract_mono_filtered_pcm(
                    media_path,
                    chunk_index,
                    extract_start_ms,
                    extract_duration_ms,
                    AudioEnhancementMode::Standard,
                )
                .await?
            }
        } else {
            self.extract_mono_filtered_pcm(
                media_path,
                chunk_index,
                extract_start_ms,
                extract_duration_ms,
                mode,
            )
            .await?
        };

        if let Some(target_rms) = self.normalize_target_rms {
            normalize_rms(&mut samples, target_rms);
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

    fn take_enhancement_warning(&self) -> Option<String> {
        self.enhancement_warning
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    async fn unload_enhancement_models(&self) {
        self.vocal_separator.unload();
    }
}

/// Applies gentle RMS loudness normalization with peak limiting (`<= 0.98`) so quiet or
/// whispered Japanese dialogue is elevated cleanly without clipping or amplifying pure silence.
pub fn normalize_rms(samples: &mut [f32], target_rms: f32) {
    if samples.is_empty() || !target_rms.is_finite() || target_rms <= 0.0 {
        return;
    }

    let mut sum_sq = 0.0_f64;
    let mut peak = 0.0_f32;
    for &s in samples.iter() {
        let v = if s.is_finite() { s } else { 0.0 };
        sum_sq += (v as f64) * (v as f64);
        peak = peak.max(v.abs());
    }

    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    // Guard against boosting digital silence / extreme low-level floor noise.
    if rms < 1e-5 || peak < 1e-5 {
        return;
    }

    // Gentle gain range: up to ~22 dB lift for whispers, up to -12 dB attenuation for hot tracks.
    let mut gain = (target_rms / rms).clamp(0.25, 12.0);
    if peak * gain > PEAK_LIMIT {
        gain = PEAK_LIMIT / peak;
    }

    for s in samples.iter_mut() {
        let scaled = if s.is_finite() { *s * gain } else { 0.0 };
        *s = scaled.clamp(-PEAK_LIMIT, PEAK_LIMIT);
    }
}
