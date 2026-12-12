use av_core_types::{AvError, AvResult, BilingualLayout, SubtitleSegment, SubtitleStatus};

/// Applies a signed millisecond offset, clamping negative timestamps to `0`.
pub(crate) fn apply_offset_ms(ms: u64, offset_ms: i64) -> u64 {
    if offset_ms >= 0 {
        ms.saturating_add(offset_ms as u64)
    } else {
        ms.saturating_sub(offset_ms.unsigned_abs())
    }
}

/// Formats milliseconds as an SRT timestamp (`HH:MM:SS,mmm`).
pub fn format_srt_timestamp(ms: u64) -> String {
    let millis = ms % 1_000;
    let total_secs = ms / 1_000;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    format!("{hours:02}:{mins:02}:{secs:02},{millis:03}")
}

/// Parses an SRT timestamp (`HH:MM:SS,mmm` or `HH:MM:SS.mmm`) into milliseconds.
pub fn parse_srt_timestamp(ts: &str) -> AvResult<u64> {
    let trimmed = ts.trim();
    let (hms, ms_str) = trimmed
        .split_once(',')
        .or_else(|| trimmed.split_once('.'))
        .ok_or_else(|| AvError::InvalidInput(format!("invalid SRT timestamp: `{trimmed}`")))?;

    let parts: Vec<&str> = hms.split(':').collect();
    if parts.len() != 3 {
        return Err(AvError::InvalidInput(format!(
            "invalid SRT timestamp H:M:S format: `{trimmed}`"
        )));
    }

    let hours: u64 = parts[0]
        .trim()
        .parse()
        .map_err(|_| AvError::InvalidInput(format!("invalid SRT hours in `{trimmed}`")))?;
    let mins: u64 = parts[1]
        .trim()
        .parse()
        .map_err(|_| AvError::InvalidInput(format!("invalid SRT minutes in `{trimmed}`")))?;
    let secs: u64 = parts[2]
        .trim()
        .parse()
        .map_err(|_| AvError::InvalidInput(format!("invalid SRT seconds in `{trimmed}`")))?;
    let millis: u64 = ms_str
        .trim()
        .parse()
        .map_err(|_| AvError::InvalidInput(format!("invalid SRT millis in `{trimmed}`")))?;

    if mins >= 60 || secs >= 60 || millis >= 1_000 {
        return Err(AvError::InvalidInput(format!(
            "out-of-range SRT timestamp: `{trimmed}`"
        )));
    }

    Ok(((hours * 60 + mins) * 60 + secs) * 1_000 + millis)
}

/// Renders subtitle segments into standard UTF-8 SubRip (`.srt`) format using the chosen
/// bilingual layout and global timing offset.
pub fn export_srt(
    segments: &[SubtitleSegment],
    layout: BilingualLayout,
    offset_ms: i64,
) -> String {
    let mut out = String::new();
    let mut cue_index = 1usize;

    for seg in segments {
        let ja = seg.ja_text.trim();
        let zh = seg
            .zh_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let body = match layout {
            BilingualLayout::ZhOnly => zh.unwrap_or_default().to_string(),
            BilingualLayout::JaOnly => ja.to_string(),
            BilingualLayout::ZhTopJaBottom => match zh {
                Some(zh_line) if !ja.is_empty() => format!("{zh_line}\n{ja}"),
                Some(zh_line) => zh_line.to_string(),
                None => ja.to_string(),
            },
            BilingualLayout::JaTopZhBottom => match zh {
                Some(zh_line) if !ja.is_empty() => format!("{ja}\n{zh_line}"),
                Some(zh_line) => zh_line.to_string(),
                None => ja.to_string(),
            },
        };

        if body.trim().is_empty() {
            continue;
        }

        let start = apply_offset_ms(seg.start_ms, offset_ms);
        let end = apply_offset_ms(seg.end_ms, offset_ms).max(start);

        if cue_index > 1 {
            out.push('\n');
        }
        out.push_str(&format!(
            "{cue_index}\n{} --> {}\n{body}\n",
            format_srt_timestamp(start),
            format_srt_timestamp(end)
        ));
        cue_index += 1;
    }

    out
}

fn contains_japanese_kana(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c as u32, 0x3040..=0x309F | 0x30A0..=0x30FF))
}

/// Parses an `.srt` file into `SubtitleSegment`s.
///
/// Automatically recognizes single-language cues as well as 2-line Japanese/Chinese bilingual
/// cues (regardless of whether Chinese or Japanese is on top).
pub fn parse_srt(content: &str) -> AvResult<Vec<SubtitleSegment>> {
    let normalized = content
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut segments = Vec::new();
    let mut lines = normalized.lines().peekable();

    while lines.peek().is_some() {
        // Skip blank lines between cues.
        while let Some(line) = lines.peek() {
            if line.trim().is_empty() {
                lines.next();
            } else {
                break;
            }
        }
        if lines.peek().is_none() {
            break;
        }

        let mut block: Vec<&str> = Vec::new();
        while let Some(line) = lines.next() {
            if line.trim().is_empty() {
                break;
            }
            block.push(line);
        }

        if block.is_empty() {
            continue;
        }

        // Locate the timestamp line (`START --> END`), allowing an optional numeric index line above it.
        let ts_pos = block
            .iter()
            .position(|l| l.contains("-->"))
            .ok_or_else(|| {
                AvError::InvalidInput(format!(
                    "missing SRT timestamp arrow in block: `{}`",
                    block.join(" | ")
                ))
            })?;

        let ts_line = block[ts_pos];
        let (start_raw, end_raw_with_meta) = ts_line.split_once("-->").ok_or_else(|| {
            AvError::InvalidInput(format!("malformed SRT timestamp line: `{ts_line}`"))
        })?;
        // Strip optional trailing cue settings (e.g. positioning tags after the end timestamp).
        let end_raw = end_raw_with_meta
            .split_whitespace()
            .next()
            .unwrap_or(end_raw_with_meta);

        let start_ms = parse_srt_timestamp(start_raw)?;
        let end_ms = parse_srt_timestamp(end_raw)?;
        if end_ms < start_ms {
            return Err(AvError::InvalidInput(format!(
                "SRT cue end ({end_ms}ms) precedes start ({start_ms}ms)"
            )));
        }

        let text_lines: Vec<&str> = block[ts_pos + 1..]
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();

        if text_lines.is_empty() {
            continue;
        }

        let (ja_text, zh_text, status) = if text_lines.len() == 2 {
            let l0_kana = contains_japanese_kana(text_lines[0]);
            let l1_kana = contains_japanese_kana(text_lines[1]);
            if l1_kana && !l0_kana {
                (
                    text_lines[1].to_string(),
                    Some(text_lines[0].to_string()),
                    SubtitleStatus::Translated,
                )
            } else if l0_kana && !l1_kana {
                (
                    text_lines[0].to_string(),
                    Some(text_lines[1].to_string()),
                    SubtitleStatus::Translated,
                )
            } else {
                // Ambiguous (e.g. both kana or kanji-only): preserve full text as `ja_text`.
                (text_lines.join("\n"), None, SubtitleStatus::Transcribed)
            }
        } else {
            (text_lines.join("\n"), None, SubtitleStatus::Transcribed)
        };

        let mut segment = SubtitleSegment::new_transcribed(0, start_ms, end_ms, ja_text, 0.0, 0.0);
        segment.zh_text = zh_text;
        segment.status = status;
        segments.push(segment);
    }

    Ok(segments)
}
