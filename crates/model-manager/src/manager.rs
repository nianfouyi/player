use av_core_types::{AvError, AvResult, DownloadProgress, DownloadState, ModelSpec};
use directories::ProjectDirs;
use futures::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use reqwest::StatusCode;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::Sender;
use tracing::{info, warn};

use crate::registry::ModelRegistry;

/// Manages local offline model storage, resumable multi-mirror HTTP downloads,
/// SHA-256 verification, and air-gapped USB/manual model imports.
pub struct ModelManager {
    models_dir: PathBuf,
    catalog: Vec<ModelSpec>,
    http_client: reqwest::Client,
}

impl ModelManager {
    /// Creates a `ModelManager` backed by `models_dir` and the default Japanese model catalog.
    pub fn new(models_dir: PathBuf) -> Self {
        Self::with_catalog(models_dir, ModelRegistry::default_japanese_catalog())
    }

    /// Creates a `ModelManager` with a custom model catalog (useful for tests or custom builds).
    pub fn with_catalog(models_dir: PathBuf, catalog: Vec<ModelSpec>) -> Self {
        let http_client = reqwest::Client::builder()
            .user_agent("av-player-model-manager/0.1")
            .connect_timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            models_dir,
            catalog,
            http_client,
        }
    }

    /// Returns the default platform-appropriate models directory.
    pub fn default_models_dir() -> PathBuf {
        if let Some(proj_dirs) = ProjectDirs::from("com", "avplayer", "av_player") {
            return proj_dirs.data_local_dir().join("models");
        }
        PathBuf::from(".av_player").join("models")
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    pub fn catalog(&self) -> &[ModelSpec] {
        &self.catalog
    }

    pub fn spec(&self, model_id: &str) -> Option<&ModelSpec> {
        self.catalog.iter().find(|m| m.id == model_id)
    }

    fn final_path_for(&self, spec: &ModelSpec) -> PathBuf {
        self.models_dir.join(&spec.file_name)
    }

    fn part_path_for(&self, spec: &ModelSpec) -> PathBuf {
        self.models_dir.join(format!("{}.part", spec.file_name))
    }

    /// Lists all known catalog models paired with their current local installation/download status.
    pub fn list_statuses(&self) -> Vec<(ModelSpec, DownloadProgress)> {
        self.catalog
            .iter()
            .map(|spec| {
                let final_path = self.final_path_for(spec);
                let part_path = self.part_path_for(spec);

                let progress = if let Ok(meta) = std::fs::metadata(&final_path) {
                    if meta.is_file() && meta.len() > 0 {
                        DownloadProgress {
                            model_id: spec.id.clone(),
                            state: DownloadState::Installed,
                            downloaded_bytes: meta.len(),
                            total_bytes: meta.len().max(spec.size_bytes),
                            speed_bytes_per_sec: 0,
                            active_mirror: None,
                            error_message: None,
                        }
                    } else {
                        not_installed_progress(spec, 0)
                    }
                } else if let Ok(part_meta) = std::fs::metadata(&part_path) {
                    if part_meta.is_file() && part_meta.len() > 0 {
                        not_installed_progress(spec, part_meta.len())
                    } else {
                        not_installed_progress(spec, 0)
                    }
                } else {
                    not_installed_progress(spec, 0)
                };

                (spec.clone(), progress)
            })
            .collect()
    }

    /// Returns `Some(path)` only if the model is present on disk and non-empty.
    pub fn model_path(&self, model_id: &str) -> Option<PathBuf> {
        let spec = self.spec(model_id)?;
        let path = self.final_path_for(spec);
        let meta = std::fs::metadata(&path).ok()?;
        if meta.is_file() && meta.len() > 0 {
            Some(path)
        } else {
            None
        }
    }

    /// Downloads a model using HTTP `Range` resumable download into a `.part` file,
    /// automatically falling back across `spec.mirror_urls`, optionally verifying SHA-256,
    /// and atomically renaming to the final file on completion.
    pub async fn download_model(
        &self,
        model_id: &str,
        progress_tx: Option<Sender<DownloadProgress>>,
    ) -> AvResult<PathBuf> {
        let spec = self
            .spec(model_id)
            .cloned()
            .ok_or_else(|| AvError::ModelManager(format!("Unknown model id: {}", model_id)))?;

        tokio::fs::create_dir_all(&self.models_dir).await?;

        let final_path = self.final_path_for(&spec);
        let part_path = self.part_path_for(&spec);

        // Short-circuit if already installed and valid.
        if let Ok(meta) = tokio::fs::metadata(&final_path).await {
            if meta.is_file() && meta.len() > 0 {
                let valid = match spec.sha256.as_deref() {
                    Some(expected) => verify_file_sha256(&final_path, expected).await.is_ok(),
                    None => true,
                };
                if valid {
                    emit_progress(
                        &progress_tx,
                        DownloadProgress {
                            model_id: spec.id.clone(),
                            state: DownloadState::Installed,
                            downloaded_bytes: meta.len(),
                            total_bytes: meta.len(),
                            speed_bytes_per_sec: 0,
                            active_mirror: None,
                            error_message: None,
                        },
                    )
                    .await;
                    return Ok(final_path);
                }
            }
        }

        if spec.mirror_urls.is_empty() {
            return Err(AvError::ModelManager(format!(
                "Model {} has no configured mirror URLs",
                spec.id
            )));
        }

        let mut last_error: Option<String> = None;

        for mirror_url in &spec.mirror_urls {
            info!(model_id = %spec.id, mirror = %mirror_url, "Attempting model download");
            match self
                .download_from_mirror(&spec, mirror_url, &part_path, &progress_tx)
                .await
            {
                Ok(downloaded_bytes) => {
                    emit_progress(
                        &progress_tx,
                        DownloadProgress {
                            model_id: spec.id.clone(),
                            state: DownloadState::Verifying,
                            downloaded_bytes,
                            total_bytes: downloaded_bytes,
                            speed_bytes_per_sec: 0,
                            active_mirror: Some(mirror_url.clone()),
                            error_message: None,
                        },
                    )
                    .await;

                    if let Some(expected_sha) = spec.sha256.as_deref() {
                        if let Err(err) = verify_file_sha256(&part_path, expected_sha).await {
                            warn!(
                                model_id = %spec.id,
                                mirror = %mirror_url,
                                error = %err,
                                "SHA-256 verification failed; removing corrupted .part file and trying next mirror"
                            );
                            let _ = tokio::fs::remove_file(&part_path).await;
                            last_error = Some(err.to_string());
                            continue;
                        }
                    }

                    // Atomic rename on completion.
                    tokio::fs::rename(&part_path, &final_path).await?;

                    emit_progress(
                        &progress_tx,
                        DownloadProgress {
                            model_id: spec.id.clone(),
                            state: DownloadState::Installed,
                            downloaded_bytes,
                            total_bytes: downloaded_bytes,
                            speed_bytes_per_sec: 0,
                            active_mirror: Some(mirror_url.clone()),
                            error_message: None,
                        },
                    )
                    .await;

                    info!(model_id = %spec.id, path = %final_path.display(), "Model installed successfully");
                    return Ok(final_path);
                }
                Err(err) => {
                    warn!(
                        model_id = %spec.id,
                        mirror = %mirror_url,
                        error = %err,
                        "Mirror download failed; falling back to next mirror"
                    );
                    last_error = Some(err.to_string());
                }
            }
        }

        let err_msg = last_error.unwrap_or_else(|| "All mirrors failed".to_string());
        emit_progress(
            &progress_tx,
            DownloadProgress {
                model_id: spec.id.clone(),
                state: DownloadState::Failed,
                downloaded_bytes: tokio::fs::metadata(&part_path)
                    .await
                    .map(|m| m.len())
                    .unwrap_or(0),
                total_bytes: spec.size_bytes,
                speed_bytes_per_sec: 0,
                active_mirror: None,
                error_message: Some(err_msg.clone()),
            },
        )
        .await;

        Err(AvError::ModelManager(format!(
            "Failed to download model {} from all mirrors: {}",
            spec.id, err_msg
        )))
    }

    async fn download_from_mirror(
        &self,
        spec: &ModelSpec,
        mirror_url: &str,
        part_path: &Path,
        progress_tx: &Option<Sender<DownloadProgress>>,
    ) -> AvResult<u64> {
        let mut existing_bytes = tokio::fs::metadata(part_path)
            .await
            .map(|m| if m.is_file() { m.len() } else { 0 })
            .unwrap_or(0);

        let mut request = self.http_client.get(mirror_url);
        if existing_bytes > 0 {
            request = request.header(RANGE, format!("bytes={}-", existing_bytes));
        }

        let mut response = request
            .send()
            .await
            .map_err(|e| AvError::ModelManager(format!("HTTP request failed: {}", e)))?;

        // If server responds 416 Range Not Satisfiable, reset `.part` and retry from byte 0.
        if response.status() == StatusCode::RANGE_NOT_SATISFIABLE && existing_bytes > 0 {
            let _ = tokio::fs::remove_file(part_path).await;
            existing_bytes = 0;
            response = self
                .http_client
                .get(mirror_url)
                .send()
                .await
                .map_err(|e| AvError::ModelManager(format!("HTTP retry failed: {}", e)))?;
        }

        let status = response.status();
        if status != StatusCode::OK && status != StatusCode::PARTIAL_CONTENT {
            return Err(AvError::ModelManager(format!(
                "Mirror {} returned HTTP {}",
                mirror_url, status
            )));
        }

        let is_resuming = status == StatusCode::PARTIAL_CONTENT && existing_bytes > 0;
        let content_length = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());

        let total_bytes = if is_resuming {
            parse_content_range_total(response.headers().get(CONTENT_RANGE))
                .or_else(|| content_length.map(|len| existing_bytes + len))
                .unwrap_or(spec.size_bytes.max(existing_bytes))
        } else {
            existing_bytes = 0;
            content_length.unwrap_or(spec.size_bytes)
        };

        let mut file = if is_resuming {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)
                .await?
        } else {
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(part_path)
                .await?
        };

        let mut downloaded = existing_bytes;
        let start_time = Instant::now();
        let mut last_emit = Instant::now();
        let mut bytes_since_start: u64 = 0;

        emit_progress(
            progress_tx,
            DownloadProgress {
                model_id: spec.id.clone(),
                state: DownloadState::Downloading,
                downloaded_bytes: downloaded,
                total_bytes,
                speed_bytes_per_sec: 0,
                active_mirror: Some(mirror_url.to_string()),
                error_message: None,
            },
        )
        .await;

        let mut stream = response.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res
                .map_err(|e| AvError::ModelManager(format!("Download stream error: {}", e)))?;
            file.write_all(&chunk).await?;
            let n = chunk.len() as u64;
            downloaded += n;
            bytes_since_start += n;

            if last_emit.elapsed() >= Duration::from_millis(200) {
                let elapsed_secs = start_time.elapsed().as_secs_f64().max(0.001);
                let speed = (bytes_since_start as f64 / elapsed_secs) as u64;
                emit_progress(
                    progress_tx,
                    DownloadProgress {
                        model_id: spec.id.clone(),
                        state: DownloadState::Downloading,
                        downloaded_bytes: downloaded,
                        total_bytes: total_bytes.max(downloaded),
                        speed_bytes_per_sec: speed,
                        active_mirror: Some(mirror_url.to_string()),
                        error_message: None,
                    },
                )
                .await;
                last_emit = Instant::now();
            }
        }

        file.flush().await?;
        drop(file);

        if downloaded == 0 {
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(AvError::ModelManager(
                "Downloaded model file is empty (0 bytes)".to_string(),
            ));
        }

        Ok(downloaded)
    }

    /// Imports an offline model file from USB or local disk into `models_dir`
    /// with optional SHA-256 verification and atomic installation.
    pub fn import_offline_model(&self, model_id: &str, source_path: &Path) -> AvResult<PathBuf> {
        let spec = self
            .spec(model_id)
            .ok_or_else(|| AvError::ModelManager(format!("Unknown model id: {}", model_id)))?;

        let meta = std::fs::metadata(source_path).map_err(|e| {
            AvError::ModelManager(format!(
                "Cannot read source model file {}: {}",
                source_path.display(),
                e
            ))
        })?;

        if !meta.is_file() || meta.len() == 0 {
            return Err(AvError::InvalidInput(format!(
                "Source model file must be a non-empty regular file: {}",
                source_path.display()
            )));
        }

        std::fs::create_dir_all(&self.models_dir)?;

        let part_path = self.part_path_for(spec);
        let final_path = self.final_path_for(spec);

        std::fs::copy(source_path, &part_path)?;

        if let Some(expected_sha) = spec.sha256.as_deref() {
            let actual = compute_file_sha256(&part_path)?;
            if !actual.eq_ignore_ascii_case(expected_sha.trim()) {
                let _ = std::fs::remove_file(&part_path);
                return Err(AvError::ModelManager(format!(
                    "SHA-256 mismatch for {}: expected {}, got {}",
                    spec.id, expected_sha, actual
                )));
            }
        }

        std::fs::rename(&part_path, &final_path)?;
        info!(model_id = %spec.id, dst = %final_path.display(), "Imported offline model");
        Ok(final_path)
    }

    /// Deletes an installed model and any incomplete `.part` download file.
    pub fn delete_model(&self, model_id: &str) -> AvResult<()> {
        let spec = self
            .spec(model_id)
            .ok_or_else(|| AvError::ModelManager(format!("Unknown model id: {}", model_id)))?;

        let final_path = self.final_path_for(spec);
        let part_path = self.part_path_for(spec);

        if final_path.exists() {
            std::fs::remove_file(&final_path)?;
        }
        if part_path.exists() {
            std::fs::remove_file(&part_path)?;
        }
        Ok(())
    }
}

/// Computes the lowercase hex SHA-256 digest of a file on disk using streaming reads.
pub fn compute_file_sha256(path: &Path) -> AvResult<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn verify_file_sha256(path: &Path, expected_hex: &str) -> AvResult<()> {
    let path_owned = path.to_path_buf();
    let expected = expected_hex.trim().to_string();
    let actual = tokio::task::spawn_blocking(move || compute_file_sha256(&path_owned))
        .await
        .map_err(|e| AvError::ModelManager(format!("SHA-256 worker panicked: {}", e)))??;

    if actual.eq_ignore_ascii_case(&expected) {
        Ok(())
    } else {
        Err(AvError::ModelManager(format!(
            "SHA-256 mismatch: expected {}, got {}",
            expected, actual
        )))
    }
}

fn parse_content_range_total(header: Option<&reqwest::header::HeaderValue>) -> Option<u64> {
    // Example: "bytes 1024-2047/4096"
    let s = header?.to_str().ok()?;
    let total_part = s.split('/').nth(1)?.trim();
    total_part.parse::<u64>().ok()
}

fn not_installed_progress(spec: &ModelSpec, downloaded_bytes: u64) -> DownloadProgress {
    DownloadProgress {
        model_id: spec.id.clone(),
        state: DownloadState::NotInstalled,
        downloaded_bytes,
        total_bytes: spec.size_bytes,
        speed_bytes_per_sec: 0,
        active_mirror: None,
        error_message: None,
    }
}

async fn emit_progress(tx: &Option<Sender<DownloadProgress>>, progress: DownloadProgress) {
    if let Some(sender) = tx {
        let _ = sender.send(progress).await;
    }
}
