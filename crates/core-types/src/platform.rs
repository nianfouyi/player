use std::path::{Path, PathBuf};
use std::process::Command;

/// Win32 process creation flag (`CREATE_NO_WINDOW`) to prevent flashing console windows
/// when spawning CLI helpers (`ffmpeg`, `whisper-cli`, `llama-cli`, `powershell`) from a GUI app.
pub const WIN_CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Configures a `std::process::Command` so it does not spawn a visible console window on Windows.
pub fn configure_std_command_no_window(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _cmd.creation_flags(WIN_CREATE_NO_WINDOW);
    }
}

/// Returns the platform-appropriate executable filename (appends `.exe` on Windows if absent).
pub fn executable_name(stem: &str) -> String {
    #[cfg(windows)]
    {
        if stem.to_ascii_lowercase().ends_with(".exe") {
            stem.to_string()
        } else {
            format!("{stem}.exe")
        }
    }
    #[cfg(not(windows))]
    {
        stem.to_string()
    }
}

/// Cross-platform binary resolver for bundled and system-installed helper tools
/// (`ffmpeg`, `ffprobe`, `whisper-cli`, `llama-cli`).
///
/// Search order:
/// 1. Explicit environment variable (if set and non-empty).
/// 2. Bundled app directories next to `current_exe()` (`<exe_dir>/`, `<exe_dir>/bin/`,
///    macOS `../Resources/` and `../Resources/bin/`).
/// 3. Directories listed in the process `PATH`.
/// 4. Well-known platform install directories (recovers Homebrew paths when macOS GUI apps
///    are launched from Finder, plus Linux `/usr/local/bin` and Windows WinGet/FFmpeg dirs).
/// 5. Fallback to the primary executable name.
pub fn resolve_tool_binary(env_var: Option<&str>, candidate_names: &[&str]) -> PathBuf {
    if let Some(var) = env_var {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    }

    let names: Vec<String> = candidate_names
        .iter()
        .map(|name| executable_name(name))
        .collect();

    let mut search_dirs: Vec<PathBuf> = Vec::new();

    // 1. Bundled locations relative to current executable.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            search_dirs.push(exe_dir.to_path_buf());
            search_dirs.push(exe_dir.join("bin"));
            if let Some(parent) = exe_dir.parent() {
                search_dirs.push(parent.join("Resources"));
                search_dirs.push(parent.join("Resources").join("bin"));
            }
        }
    }

    // 2. Current PATH entries.
    if let Some(path_var) = std::env::var_os("PATH") {
        search_dirs.extend(std::env::split_paths(&path_var));
    }

    // 3. Platform well-known install directories.
    #[cfg(target_os = "macos")]
    {
        search_dirs.push(PathBuf::from("/opt/homebrew/bin"));
        search_dirs.push(PathBuf::from("/usr/local/bin"));
        search_dirs.push(PathBuf::from("/usr/bin"));
    }

    #[cfg(target_os = "linux")]
    {
        search_dirs.push(PathBuf::from("/usr/local/bin"));
        search_dirs.push(PathBuf::from("/usr/bin"));
        if let Ok(home) = std::env::var("HOME") {
            search_dirs.push(PathBuf::from(home).join(".local/bin"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            search_dirs.push(
                PathBuf::from(&local_app_data)
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links"),
            );
        }
        if let Ok(user_profile) = std::env::var("USERPROFILE") {
            search_dirs.push(PathBuf::from(user_profile).join("scoop").join("shims"));
        }
        search_dirs.push(PathBuf::from(r"C:\ProgramData\chocolatey\bin"));
        search_dirs.push(PathBuf::from(r"C:\Program Files\ffmpeg\bin"));
        search_dirs.push(PathBuf::from(r"C:\ffmpeg\bin"));
    }

    for dir in &search_dirs {
        for name in &names {
            let candidate = dir.join(name);
            if is_existing_file(&candidate) {
                return candidate;
            }
        }
    }

    names
        .into_iter()
        .next()
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn is_existing_file(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.is_file()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_tool_binary_respects_env_var_override() {
        let key = "AV_TEST_CUSTOM_TOOL_BIN_98765";
        std::env::set_var(key, "/custom/path/my-tool");
        let resolved = resolve_tool_binary(Some(key), &["nonexistent-tool-xyz"]);
        std::env::remove_var(key);
        assert_eq!(resolved, PathBuf::from("/custom/path/my-tool"));
    }

    #[test]
    fn resolve_tool_binary_falls_back_to_primary_name() {
        let resolved = resolve_tool_binary(None, &["definitely-not-installed-av-tool-999"]);
        assert_eq!(
            resolved,
            PathBuf::from(executable_name("definitely-not-installed-av-tool-999"))
        );
    }
}
