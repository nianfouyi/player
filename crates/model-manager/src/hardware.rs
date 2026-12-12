use av_core_types::{
    configure_std_command_no_window, GpuBackend, HardwareProfile, HardwareTier, MemoryMode,
};
use std::process::Command;

/// Local hardware detector that inspects CPU, RAM, and GPU/VRAM capabilities
/// to recommend an optimal offline AI model tier and dual-model memory strategy.
pub struct HardwareProbe;

impl HardwareProbe {
    /// Probes the current machine and returns a classified [`HardwareProfile`].
    pub fn detect() -> HardwareProfile {
        let os = std::env::consts::OS.to_string();
        let arch = std::env::consts::ARCH.to_string();
        let cpu_cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);

        let total_ram_mb = detect_total_ram_mb();
        let (gpu_backend, estimated_vram_mb) = detect_gpu_and_vram(&os, &arch, total_ram_mb);

        Self::classify(
            os,
            arch,
            cpu_cores,
            total_ram_mb,
            estimated_vram_mb,
            gpu_backend,
        )
    }

    /// Pure classification function turning raw hardware metrics into a [`HardwareProfile`].
    pub fn classify(
        os: String,
        arch: String,
        cpu_cores: usize,
        total_ram_mb: u64,
        estimated_vram_mb: u64,
        gpu_backend: GpuBackend,
    ) -> HardwareProfile {
        let (tier, recommended_memory_mode) = match gpu_backend {
            GpuBackend::AppleMetal => {
                // Apple Silicon unified memory: >= 24GB Enthusiast, >= 16GB Standard, >= 8GB Compact.
                if total_ram_mb >= 24_576 {
                    (HardwareTier::Enthusiast, MemoryMode::Parallel)
                } else if total_ram_mb >= 16_384 {
                    (HardwareTier::Standard, MemoryMode::Parallel)
                } else if total_ram_mb >= 8_192 {
                    (HardwareTier::Compact, MemoryMode::TimeSliced)
                } else {
                    (HardwareTier::CpuFallback, MemoryMode::TimeSliced)
                }
            }
            GpuBackend::NvidiaCuda | GpuBackend::Vulkan => {
                if estimated_vram_mb >= 15_000 {
                    let mem_mode = if total_ram_mb >= 16_000 {
                        MemoryMode::Parallel
                    } else {
                        MemoryMode::TimeSliced
                    };
                    (HardwareTier::Enthusiast, mem_mode)
                } else if estimated_vram_mb >= 8_000 {
                    let mem_mode = if estimated_vram_mb >= 11_500 && total_ram_mb >= 16_000 {
                        MemoryMode::Parallel
                    } else {
                        MemoryMode::TimeSliced
                    };
                    (HardwareTier::Standard, mem_mode)
                } else if estimated_vram_mb >= 5_500 {
                    (HardwareTier::Compact, MemoryMode::TimeSliced)
                } else {
                    (HardwareTier::CpuFallback, MemoryMode::TimeSliced)
                }
            }
            GpuBackend::CpuOnly => (HardwareTier::CpuFallback, MemoryMode::TimeSliced),
        };

        let summary = build_chinese_summary(
            gpu_backend,
            total_ram_mb,
            estimated_vram_mb,
            cpu_cores,
            tier,
            recommended_memory_mode,
        );

        HardwareProfile {
            os,
            arch,
            cpu_cores,
            total_ram_mb,
            estimated_vram_mb,
            gpu_backend,
            tier,
            recommended_memory_mode,
            summary,
        }
    }
}

fn detect_total_ram_mb() -> u64 {
    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = Command::new("sysctl").args(["-n", "hw.memsize"]).output() {
            if output.status.success() {
                if let Ok(text) = String::from_utf8(output.stdout) {
                    if let Ok(bytes) = text.trim().parse::<u64>() {
                        let mb = bytes / (1024 * 1024);
                        if mb > 0 {
                            return mb;
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
            for line in meminfo.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    let kb_str = rest.split_whitespace().next().unwrap_or("");
                    if let Ok(kb) = kb_str.parse::<u64>() {
                        let mb = kb / 1024;
                        if mb > 0 {
                            return mb;
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("powershell");
        configure_std_command_no_window(&mut cmd);
        if let Ok(output) = cmd
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
            ])
            .output()
        {
            if output.status.success() {
                if let Ok(text) = String::from_utf8(output.stdout) {
                    if let Ok(bytes) = text.trim().parse::<u64>() {
                        let mb = bytes / (1024 * 1024);
                        if mb > 0 {
                            return mb;
                        }
                    }
                }
            }
        }
    }

    // Safe fallback (8GB) when platform probe is unavailable.
    8_192
}

fn detect_gpu_and_vram(os: &str, arch: &str, total_ram_mb: u64) -> (GpuBackend, u64) {
    if os == "macos" && arch == "aarch64" {
        // Apple Silicon unified memory: ~75% is typically available for Metal GPU allocations.
        let unified_vram_mb = (total_ram_mb.saturating_mul(3)) / 4;
        return (GpuBackend::AppleMetal, unified_vram_mb);
    }

    if let Some(vram_mb) = probe_nvidia_vram_mb() {
        return (GpuBackend::NvidiaCuda, vram_mb);
    }

    if let Some(vram_mb) = probe_vulkan_or_drm_vram_mb(total_ram_mb) {
        return (GpuBackend::Vulkan, vram_mb);
    }

    (GpuBackend::CpuOnly, 0)
}

fn probe_nvidia_vram_mb() -> Option<u64> {
    let mut cmd = Command::new("nvidia-smi");
    configure_std_command_no_window(&mut cmd);
    let output = cmd
        .args(["--query-gpu=memory.total", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8(output.stdout).ok()?;
    let max_vram = stdout
        .lines()
        .filter_map(|line| line.trim().parse::<u64>().ok())
        .max()?;

    if max_vram > 0 {
        Some(max_vram)
    } else {
        None
    }
}

/// Detects non-NVIDIA discrete/integrated GPUs on Linux and Windows (AMD Radeon / Intel Arc)
/// via Linux DRM sysfs (`mem_info_vram_total`) or `vulkaninfo --summary`.
fn probe_vulkan_or_drm_vram_mb(total_ram_mb: u64) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            let mut max_vram_mb: u64 = 0;
            for entry in entries.flatten() {
                let vram_file = entry.path().join("device").join("mem_info_vram_total");
                if let Ok(text) = std::fs::read_to_string(&vram_file) {
                    if let Ok(bytes) = text.trim().parse::<u64>() {
                        let mb = bytes / (1024 * 1024);
                        if mb > max_vram_mb {
                            max_vram_mb = mb;
                        }
                    }
                }
            }
            if max_vram_mb >= 2_048 {
                return Some(max_vram_mb);
            }
        }
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        let mut cmd = Command::new("vulkaninfo");
        configure_std_command_no_window(&mut cmd);
        if let Ok(output) = cmd.arg("--summary").output() {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if stdout.contains("PHYSICAL_DEVICE_TYPE_DISCRETE_GPU") {
                    // Conservative estimate when discrete Vulkan GPU is detected without exact heap query.
                    return Some((total_ram_mb / 2).clamp(6_144, 16_384));
                }
            }
        }
    }

    let _ = total_ram_mb;
    None
}

fn build_chinese_summary(
    gpu_backend: GpuBackend,
    total_ram_mb: u64,
    estimated_vram_mb: u64,
    cpu_cores: usize,
    tier: HardwareTier,
    memory_mode: MemoryMode,
) -> String {
    let ram_gb = (total_ram_mb as f64) / 1024.0;
    let vram_gb = (estimated_vram_mb as f64) / 1024.0;

    let hw_desc = match gpu_backend {
        GpuBackend::AppleMetal => format!(
            "Apple Silicon (Metal) · {:.0}GB 统一内存（约 {:.1}GB 可用显存）· {} 核 CPU",
            ram_gb, vram_gb, cpu_cores
        ),
        GpuBackend::NvidiaCuda => format!(
            "NVIDIA GPU (CUDA) · {:.1}GB 显存 · {:.0}GB 内存 · {} 核 CPU",
            vram_gb, ram_gb, cpu_cores
        ),
        GpuBackend::Vulkan => format!(
            "Vulkan GPU · {:.1}GB 显存 · {:.0}GB 内存 · {} 核 CPU",
            vram_gb, ram_gb, cpu_cores
        ),
        GpuBackend::CpuOnly => format!(
            "纯 CPU 推理模式 · {:.0}GB 内存 · {} 核 CPU",
            ram_gb, cpu_cores
        ),
    };

    let tier_desc = match tier {
        HardwareTier::Enthusiast => "旗舰高精档（Large-v2 + Sakura-7B）",
        HardwareTier::Standard => "标准推荐档（Kotoba-Whisper-v2 + Sakura-7B）",
        HardwareTier::Compact => "轻量流畅档（Kotoba-Whisper-v2 + Sakura-1.5B）",
        HardwareTier::CpuFallback => "CPU 兼容档（Whisper-Small + Qwen2.5-1.5B）",
    };

    let mem_desc = match memory_mode {
        MemoryMode::Parallel => "双模型并行常驻",
        MemoryMode::TimeSliced => "分时接力卸载以防爆显存",
    };

    format!("{}｜推荐：{}（{}）", hw_desc, tier_desc, mem_desc)
}
