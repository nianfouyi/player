use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use av_core_types::{AvResult, MediaFingerprint};
use sha2::{Digest, Sha256};

const SAMPLE_WINDOW_BYTES: usize = 64 * 1024;

/// Computes a fast, rename/move-resilient SHA-256 fingerprint from:
/// `file_size_u64_le || head_64kb || tail_64kb`.
///
/// Fingerprinting even a multi-gigabyte MKV/MP4 takes < 1ms because only the
/// first and last 64 KiB are read.
pub fn compute_media_fingerprint(path: &Path) -> AvResult<MediaFingerprint> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();

    let mut hasher = Sha256::new();
    hasher.update(file_size.to_le_bytes());

    let head_len = (file_size as usize).min(SAMPLE_WINDOW_BYTES);
    if head_len > 0 {
        let mut head_buf = vec![0u8; head_len];
        file.read_exact(&mut head_buf)?;
        hasher.update(&head_buf);
    }

    let tail_len = (file_size as usize).min(SAMPLE_WINDOW_BYTES);
    if tail_len > 0 {
        let tail_offset = file_size.saturating_sub(tail_len as u64);
        file.seek(SeekFrom::Start(tail_offset))?;
        let mut tail_buf = vec![0u8; tail_len];
        file.read_exact(&mut tail_buf)?;
        hasher.update(&tail_buf);
    }

    let digest = hasher.finalize();
    Ok(MediaFingerprint(hex::encode(digest)))
}

/// Checks for an existing sidecar subtitle file next to `media_path` in priority order:
/// `.zh.srt`, `.chs.srt`, `.srt`, `.ass`.
pub fn find_existing_subtitle(media_path: &Path) -> Option<PathBuf> {
    let parent = media_path.parent()?;
    let stem = media_path.file_stem()?.to_str()?;

    const CANDIDATE_SUFFIXES: [&str; 4] = [".zh.srt", ".chs.srt", ".srt", ".ass"];

    for suffix in CANDIDATE_SUFFIXES {
        let candidate = parent.join(format!("{stem}{suffix}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}
