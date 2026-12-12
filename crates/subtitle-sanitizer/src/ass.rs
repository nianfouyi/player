use av_core_types::{BilingualLayout, SubtitleSegment};

use crate::srt::apply_offset_ms;

/// Formats milliseconds as an ASS timestamp (`H:MM:SS.cc` in centiseconds).
pub fn format_ass_timestamp(ms: u64) -> String {
    let centis = (ms % 1_000) / 10;
    let total_secs = ms / 1_000;
    let secs = total_secs % 60;
    let total_mins = total_secs / 60;
    let mins = total_mins % 60;
    let hours = total_mins / 60;
    format!("{hours}:{mins:02}:{secs:02}.{centis:02}")
}

fn escape_ass_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('{', "\\{")
        .replace('}', "\\}")
        .replace('\n', "\\N")
}

/// Exports subtitle segments into an Advanced SubStation Alpha (`.ass`) script with distinct
/// `ZhMain` (primary Chinese) and `JaSub` (secondary Japanese) styles.
pub fn export_ass(
    segments: &[SubtitleSegment],
    layout: BilingualLayout,
    offset_ms: i64,
) -> String {
    let mut out = String::from(
        "[Script Info]\n\
ScriptType: v4.00+\n\
PlayResX: 1920\n\
PlayResY: 1080\n\
WrapStyle: 0\n\
ScaledBorderAndShadow: yes\n\
\n\
[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: ZhMain,Noto Sans CJK SC,54,&H00FFFFFF,&H000000FF,&H00141414,&H80000000,0,0,0,0,100,100,0,0,1,2.6,1.2,2,48,48,74,1\n\
Style: JaSub,Noto Sans CJK JP,38,&H00E2E8F0,&H000000FF,&H00141414,&H80000000,0,0,0,0,100,100,0,0,1,2.0,1.0,2,48,48,22,1\n\
\n\
[Events]\n\
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
    );

    for seg in segments {
        let ja = seg.ja_text.trim();
        let zh = seg
            .zh_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let start = format_ass_timestamp(apply_offset_ms(seg.start_ms, offset_ms));
        let end = format_ass_timestamp(
            apply_offset_ms(seg.end_ms, offset_ms).max(apply_offset_ms(seg.start_ms, offset_ms)),
        );

        match layout {
            BilingualLayout::ZhOnly => {
                if let Some(zh_line) = zh {
                    out.push_str(&format!(
                        "Dialogue: 0,{start},{end},ZhMain,,0,0,36,,{}\n",
                        escape_ass_text(zh_line)
                    ));
                }
            }
            BilingualLayout::JaOnly => {
                if !ja.is_empty() {
                    out.push_str(&format!(
                        "Dialogue: 0,{start},{end},JaSub,,0,0,36,,{}\n",
                        escape_ass_text(ja)
                    ));
                }
            }
            BilingualLayout::ZhTopJaBottom => {
                if let Some(zh_line) = zh {
                    out.push_str(&format!(
                        "Dialogue: 0,{start},{end},ZhMain,,0,0,0,,{}\n",
                        escape_ass_text(zh_line)
                    ));
                }
                if !ja.is_empty() {
                    out.push_str(&format!(
                        "Dialogue: 0,{start},{end},JaSub,,0,0,0,,{}\n",
                        escape_ass_text(ja)
                    ));
                }
            }
            BilingualLayout::JaTopZhBottom => {
                if !ja.is_empty() {
                    out.push_str(&format!(
                        "Dialogue: 0,{start},{end},JaSub,,0,0,82,,{}\n",
                        escape_ass_text(ja)
                    ));
                }
                if let Some(zh_line) = zh {
                    out.push_str(&format!(
                        "Dialogue: 0,{start},{end},ZhMain,,0,0,22,,{}\n",
                        escape_ass_text(zh_line)
                    ));
                }
            }
        }
    }

    out
}
