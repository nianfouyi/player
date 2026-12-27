use serde::{Deserialize, Serialize};

use crate::MemoryMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackend {
    AppleMetal,
    NvidiaCuda,
    Vulkan,
    CpuOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareTier {
    /// >= 24GB unified memory or >= 16GB VRAM.
    Enthusiast,
    /// >= 16GB RAM / 8-12GB VRAM (mainstream recommended).
    Standard,
    /// 8GB RAM / 6-8GB VRAM.
    Compact,
    /// CPU-only fallback.
    CpuFallback,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub os: String,
    pub arch: String,
    pub cpu_cores: usize,
    pub total_ram_mb: u64,
    pub estimated_vram_mb: u64,
    pub gpu_backend: GpuBackend,
    pub tier: HardwareTier,
    pub recommended_memory_mode: MemoryMode,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    Vad,
    AsrJapanese,
    TranslatorJaZh,
    AudioEnhancement,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelSpec {
    pub id: String,
    pub display_name: String,
    pub kind: ModelKind,
    pub tier: HardwareTier,
    pub file_name: String,
    pub size_bytes: u64,
    pub min_ram_mb: u64,
    pub sha256: Option<String>,
    /// Ordered mirror URLs (HF-Mirror / ModelScope / HuggingFace official).
    pub mirror_urls: Vec<String>,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    NotInstalled,
    Downloading,
    Verifying,
    Installed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub model_id: String,
    pub state: DownloadState,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub active_mirror: Option<String>,
    pub error_message: Option<String>,
}
