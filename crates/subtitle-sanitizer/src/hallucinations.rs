use std::sync::OnceLock;

use regex::Regex;

/// Exact-match canonical Japanese & English Whisper hallucination strings (after stripping
/// surrounding whitespace and punctuation).
const EXACT_HALLUCINATIONS: &[&str] = &[
    // Japanese YouTube / broadcast Whisper training artifacts
    "ご視聴ありがとうございました",
    "ご視聴ありがとうございます",
    "視聴ありがとうございました",
    "ご視聴いただきありがとうございました",
    "ご視聴いただきありがとうございます",
    "最後までご視聴ありがとうございました",
    "最後までご視聴いただきありがとうございます",
    "最後までご覧いただきありがとうございました",
    "最後までご覧いただきありがとうございます",
    "ご覧いただきありがとうございました",
    "ご覧いただきありがとうございます",
    "ご覧いただき",
    "チャンネル登録",
    "チャンネル登録お願いします",
    "チャンネル登録よろしくお願いします",
    "チャンネル登録よろしくお願いいたします",
    "チャンネル登録と高評価",
    "チャンネル登録と高評価お願いします",
    "チャンネル登録と高評価よろしくお願いします",
    "高評価",
    "高評価お願いします",
    "高評価よろしくお願いします",
    "いいね",
    "グッドボタン",
    "字幕",
    "字幕作成",
    "字幕提供",
    "日本語字幕",
    "翻訳字幕",
    "おやすみなさい",
    "mbcニュース",
    "mbc",
    "kbsニュース",
    "nhkニュース",
    "ニュースをお伝えしました",
    "提供",
    "提供でお送りしました",
    "提供でお送りします",
    "ご覧のスポンサーの提供でお送りします",
    "ご覧のスポンサーの提供でお送りしました",
    "次回の動画",
    "次の動画",
    "次回の動画でお会いしましょう",
    "また次の動画でお会いしましょう",
    "また次回の動画でお会いしましょう",
    "お疲れ様でした",
    "お疲れさまでした",
    "おつかれさまでした",
    "音楽",
    "拍手",
    "笑い",
    "笑い声",
    "効果音",
    "bgm",
    "無音",
    "エンディング",
    "オープニング",
    // English Whisper phantom strings
    "thank you for watching",
    "thanks for watching",
    "thank you for viewing",
    "thank you",
    "thanks",
    "subtitles by",
    "subtitle by",
    "captions by",
    "translated by",
    "amara.org",
    "amara",
    "subscribe",
    "like and subscribe",
    "please subscribe",
    "mbc news",
    "bye",
    "you",
];

/// Non-verbal vocalization (NVV) syllables/tokens commonly emitted by Whisper on breaths/moans.
const NVV_TOKENS: &[&str] = &[
    "はぁ", "はあ", "はっ", "ふぅ", "ふう", "ふっ", "ひぃ", "ひい", "ひっ", "くぅ", "くう", "くっ",
    "あん", "あっ", "あぁ", "んっ", "んん", "うっ", "うぅ", "いっ", "いぃ", "おっ", "おぉ", "えっ",
    "えぇ", "あー", "うー", "んー", "いー", "おー", "えー", "はぁー", "ふぅー", "ひぃー", "あっあ",
    "んっん", "うんうん", "あああ", "ううう", "ハァ", "ハア", "ハッ", "フゥ", "フウ", "フッ",
    "ヒィ", "ヒイ", "ヒッ", "クゥ", "クウ", "クッ", "アン", "アッ", "アァ", "ンッ", "ンン",
    "ウッ", "ウゥ", "イッ", "イィ", "オッ", "オォ", "エッ", "エェ",
];

/// Classic Whisper noisy-breath/groan spectral-mimicry false positives that should be
/// suppressed when emitted as an isolated cue with borderline confidence.
const SPECTRAL_MIMICRY_PHRASES: &[&str] = &[
    "お腹痛い",
    "おなかいたい",
    "お腹いたい",
    "お腹が痛い",
    "おなかがいたい",
    "お腹がいたい",
    "痛い",
    "いたい",
    "あ痛い",
    "あいたい",
    "ごめんなさい",
    "ありがとう",
    "ありがとうございます",
    "すみません",
    "お疲れ様",
    "おつかれさま",
    "おやすみ",
    "大丈夫",
    "だいじょうぶ",
    "はい",
];

fn hallucination_regexes() -> &'static [Regex] {
    static REGEXES: OnceLock<Vec<Regex>> = OnceLock::new();
    REGEXES.get_or_init(|| {
        let patterns = [
            r"(?i)(https?://|www\.)\S+",
            r"(?i)\b[a-z0-9\-]+\.(com|org|net|jp|tv|co\.jp)\b",
            r"(?i)thank(s|\s+you)\s+for\s+(watching|viewing|listening)",
            r"(?i)(subtitles?|captions?|translated)\s+by\b",
            r"(?i)amara\.org",
            r"(?i)please\s+(like\s+and\s+)?subscribe",
            r"(?i)mbc\s*(ニュース|news)",
            r"ご視聴.*ありがとう",
            r"ご覧いただき",
            r"チャンネル登録",
            r"高評価.*(お願い|よろしく)",
            r"(次回|次)の動画",
            r"提供でお送り(します|しました)",
            r"字幕.*(作成|提供|翻訳|自動生成)",
            r"(作成|提供|翻訳).*字幕",
            r"お疲れ[様さ]でした",
        ];
        patterns
            .iter()
            .map(|p| Regex::new(p).expect("hallucination regex must compile"))
            .collect()
    })
}

fn stray_annotation_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(\[[^\]]{0,24}\]|【[^】]{0,24}】|\((拍手|音楽|笑い|笑い声|効果音|無音|bgm|music|applause|laughter|silence)\)|（(拍手|音楽|笑い|笑い声|効果音|無音|bgm)）|[♪♫♬♩]+)",
        )
        .expect("stray annotation regex must compile")
    })
}

/// Strips stray non-speech annotations like `[音楽]`, `(拍手)`, `【BGM】`, and `♪`.
pub fn strip_stray_annotations(text: &str) -> String {
    let stripped = stray_annotation_regex().replace_all(text, " ");
    collapse_whitespace(&stripped)
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_for_exact_match(text: &str) -> String {
    let trimmed = text.trim().trim_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '。' | '、'
                    | '！'
                    | '？'
                    | '!'
                    | '?'
                    | '.'
                    | ','
                    | '…'
                    | '・'
                    | '「'
                    | '」'
                    | '『'
                    | '』'
                    | '('
                    | ')'
                    | '（'
                    | '）'
                    | '['
                    | ']'
                    | '【'
                    | '】'
                    | '♪'
                    | '♫'
                    | '♬'
                    | '♩'
                    | '~'
                    | '〜'
                    | '-'
                    | 'ー'
                    | '"'
                    | '\''
            )
    });
    trimmed.to_lowercase()
}

/// Normalizes text for cross-segment and cross-chunk duplicate detection by stripping
/// whitespace, punctuation, and prolonged/glottal/small-vowel markers, and lowercasing ASCII.
pub fn normalize_for_dedup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace()
            || matches!(
                c,
                '。' | '、'
                    | '！'
                    | '？'
                    | '!'
                    | '?'
                    | '.'
                    | ','
                    | '，'
                    | '…'
                    | '・'
                    | '「'
                    | '」'
                    | '『'
                    | '』'
                    | '~'
                    | '〜'
                    | '-'
                    | 'ー'
                    | 'っ'
                    | 'ッ'
                    | 'ぁ'
                    | 'ぃ'
                    | 'ぅ'
                    | 'ぇ'
                    | 'ぉ'
            )
        {
            continue;
        }
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Detects classic Whisper noisy-breath/groan *spectral mimicry* hallucinations
/// (e.g., isolated `"お腹痛い"` / `"痛い"` / `"ごめんなさい"` emitted with borderline confidence).
///
/// Only triggers when real confidence metrics are present (`avg_logprob < 0.0 || no_speech_prob > 0.0`)
/// and confidence is borderline (`avg_logprob < -0.50 || no_speech_prob > 0.32`).
/// High-confidence cues and longer real sentences are preserved.
pub fn is_suspicious_spectral_mimicry(
    text: &str,
    avg_logprob: f32,
    no_speech_prob: f32,
) -> bool {
    let has_real_confidence = (avg_logprob.is_finite() && avg_logprob < 0.0)
        || (no_speech_prob.is_finite() && no_speech_prob > 0.0);
    if !has_real_confidence {
        return false;
    }

    let is_borderline = (avg_logprob.is_finite() && avg_logprob < -0.50)
        || (no_speech_prob.is_finite() && no_speech_prob > 0.32);
    if !is_borderline {
        return false;
    }

    let cleaned = strip_stray_annotations(text);
    if cleaned.is_empty() {
        return false;
    }

    let exact_norm = normalize_for_exact_match(&cleaned);
    if SPECTRAL_MIMICRY_PHRASES.contains(&exact_norm.as_str()) {
        return true;
    }

    let dedup_norm = normalize_for_dedup(&cleaned);
    SPECTRAL_MIMICRY_PHRASES.contains(&dedup_norm.as_str())
}

/// Returns `true` if `text` contains no Japanese kana/kanji or alphanumeric speech characters.
fn has_no_lexical_content(text: &str) -> bool {
    !text.chars().any(|c| {
        c.is_alphanumeric()
            || matches!(
                c as u32,
                0x3040..=0x309F | 0x30A0..=0x30FF | 0x4E00..=0x9FFF | 0x3400..=0x4DBF
            )
    })
}

/// Returns `true` if `text` matches known Japanese/English Whisper hallucinations,
/// stray annotation-only cues, URLs, or symbol-only noise.
pub fn is_hallucination(text: &str) -> bool {
    let raw_trimmed = text.trim();
    if raw_trimmed.is_empty() {
        return true;
    }

    // Check raw text against regexes first (catches URLs, phrases, etc.).
    for re in hallucination_regexes() {
        if re.is_match(raw_trimmed) {
            return true;
        }
    }

    let cleaned = strip_stray_annotations(raw_trimmed);
    if cleaned.is_empty() || has_no_lexical_content(&cleaned) {
        return true;
    }

    let normalized = normalize_for_exact_match(&cleaned);
    if normalized.is_empty() {
        return true;
    }

    EXACT_HALLUCINATIONS.contains(&normalized.as_str())
}

fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '、' | ',' | '，' | '。' | '.' | '!' | '！' | '?' | '？' | '…' | '・' | '~' | '〜'
        )
}

fn is_single_vowel_or_nasal(c: char) -> bool {
    matches!(
        c,
        'あ' | 'ぁ'
            | 'い'
            | 'ぃ'
            | 'う'
            | 'ぅ'
            | 'え'
            | 'ぇ'
            | 'お'
            | 'ぉ'
            | 'ん'
            | 'ア'
            | 'ァ'
            | 'イ'
            | 'ィ'
            | 'ウ'
            | 'ゥ'
            | 'エ'
            | 'ェ'
            | 'オ'
            | 'ォ'
            | 'ン'
    )
}

fn canonical_vowel_group(c: char) -> Option<char> {
    match c {
        'あ' | 'ぁ' | 'ア' | 'ァ' => Some('あ'),
        'い' | 'ぃ' | 'イ' | 'ィ' => Some('い'),
        'う' | 'ぅ' | 'ウ' | 'ゥ' => Some('う'),
        'え' | 'ぇ' | 'エ' | 'ェ' => Some('え'),
        'お' | 'ぉ' | 'オ' | 'ォ' => Some('お'),
        'ん' | 'ン' => Some('ん'),
        _ => None,
    }
}

fn is_nvv_piece(piece: &str) -> bool {
    let sep_trimmed = piece.trim_matches(is_separator);
    if sep_trimmed.is_empty() {
        return true;
    }

    if NVV_TOKENS.contains(&sep_trimmed) {
        return true;
    }

    let trimmed = sep_trimmed.trim_matches(|c: char| c == 'ー' || c == 'っ' || c == 'ッ');
    if trimmed.is_empty() {
        return true;
    }

    if NVV_TOKENS.contains(&trimmed) {
        return true;
    }

    // Check if piece is strictly repetitions of a single vowel/nasal (with optional っ/ー),
    // e.g., "ああ", "ああああ", "んんん", "うぅー". Avoids matching real words like "あい" or "うん".
    let core: Vec<char> = piece
        .chars()
        .filter(|&c| !is_separator(c) && c != 'ー' && c != 'っ' && c != 'ッ')
        .collect();
    if core.len() >= 2 && core.iter().all(|&c| is_single_vowel_or_nasal(c)) {
        if let Some(first_group) = canonical_vowel_group(core[0]) {
            if core.iter().all(|&c| canonical_vowel_group(c) == Some(first_group)) {
                return true;
            }
        }
    }

    // Check if piece is composed purely of concatenated NVV_TOKENS (e.g. "はぁはぁ", "あーうー").
    let mut rest = sep_trimmed;
    let mut matched_any = false;
    while !rest.is_empty() {
        let stripped_sep =
            rest.trim_start_matches(|c: char| is_separator(c) || c == 'ー' || c == 'っ' || c == 'ッ');
        if stripped_sep.is_empty() {
            break;
        }
        rest = stripped_sep;
        if let Some(&tok) = NVV_TOKENS
            .iter()
            .filter(|&&t| rest.starts_with(t))
            .max_by_key(|t| t.len())
        {
            rest = &rest[tok.len()..];
            matched_any = true;
        } else {
            return false;
        }
    }

    matched_any
}

/// Detects whether a cue consists exclusively of non-verbal vocalizations (moans, breaths,
/// elongated vowels like `ああああああ`, `はぁはぁはぁ`, `んっ、んっ`).
pub fn is_pure_non_verbal(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    let pieces: Vec<&str> = trimmed
        .split(is_separator)
        .filter(|p| !p.is_empty())
        .collect();

    if pieces.is_empty() {
        return false;
    }

    pieces.iter().all(|p| is_nvv_piece(p))
}

/// Collapses separator-delimited repeated phrases (e.g. `うん、うん、うん、うん` -> `うん、うん`,
/// or `うん` when `fold_non_verbal` is enabled).
fn collapse_delimited_repetitions(text: &str, fold_non_verbal: bool) -> (String, bool) {
    let mut tokens: Vec<&str> = Vec::new();
    let mut seps: Vec<&str> = Vec::new();

    let mut last_idx = 0usize;
    let mut in_sep = false;
    for (idx, c) in text.char_indices() {
        let sep = is_separator(c);
        if idx == 0 {
            in_sep = sep;
            continue;
        }
        if sep != in_sep {
            if in_sep {
                seps.push(&text[last_idx..idx]);
            } else {
                tokens.push(&text[last_idx..idx]);
            }
            last_idx = idx;
            in_sep = sep;
        }
    }
    if last_idx < text.len() {
        if in_sep {
            seps.push(&text[last_idx..]);
        } else {
            tokens.push(&text[last_idx..]);
        }
    }

    if tokens.len() < 3 {
        return (text.to_string(), false);
    }

    let starts_with_sep = text.chars().next().map(is_separator).unwrap_or(false);
    let mut out = String::with_capacity(text.len());
    let mut collapsed = false;

    if starts_with_sep && !seps.is_empty() {
        out.push_str(seps[0]);
    }

    let sep_offset = usize::from(starts_with_sep);
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = tokens[i];
        let mut run_end = i + 1;
        while run_end < tokens.len() && tokens[run_end] == tok {
            run_end += 1;
        }
        let run_len = run_end - i;

        if run_len >= 3 {
            collapsed = true;
            let keep = if fold_non_verbal && (tok == "うん" || is_nvv_piece(tok)) {
                1
            } else {
                2
            };
            for k in 0..keep {
                if k > 0 {
                    if let Some(sep) = seps.get(i + k - 1 + sep_offset) {
                        out.push_str(sep);
                    } else {
                        out.push('、');
                    }
                }
                out.push_str(tok);
            }
            if run_end < tokens.len() {
                if let Some(sep) = seps.get(run_end - 1 + sep_offset) {
                    out.push_str(sep);
                }
            }
        } else {
            for k in i..run_end {
                out.push_str(tokens[k]);
                if let Some(sep) = seps.get(k + sep_offset) {
                    out.push_str(sep);
                }
            }
        }

        i = run_end;
    }

    (out, collapsed)
}

/// Collapses contiguous character runs (`ああああああ` -> `ああ…`) and contiguous multi-char
/// unit loops (`はぁはぁはぁ` -> `はぁ…`, `そうそうそうそう` -> `そうそう…`).
fn collapse_contiguous_repetitions(text: &str) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < 4 {
        return (text.to_string(), false);
    }

    let mut out = String::with_capacity(text.len());
    let mut collapsed = false;
    let mut i = 0usize;

    while i < chars.len() {
        // 1) Check single-character runs of length >= 4 (e.g. "ああああああ", "ーーーー").
        let mut single_end = i + 1;
        while single_end < chars.len() && chars[single_end] == chars[i] {
            single_end += 1;
        }
        if single_end - i >= 4 {
            collapsed = true;
            if matches!(chars[i], 'ー' | '…' | '・' | '.') {
                out.push(chars[i]);
            } else {
                out.push(chars[i]);
                out.push(chars[i]);
                out.push('…');
            }
            i = single_end;
            continue;
        }

        // 2) Check multi-char repeating units (2..=12 chars repeated >= 3 times consecutively).
        let remaining = chars.len() - i;
        let max_unit = (remaining / 3).min(12);
        let mut matched_unit: Option<(usize, usize)> = None;

        for unit_len in 2..=max_unit {
            let unit = &chars[i..i + unit_len];
            // Avoid collapsing whitespace-only chunks here.
            if unit.iter().all(|c| c.is_whitespace()) {
                continue;
            }
            let mut count = 1usize;
            while i + (count + 1) * unit_len <= chars.len()
                && &chars[i + count * unit_len..i + (count + 1) * unit_len] == unit
            {
                count += 1;
            }
            if count >= 3 {
                matched_unit = Some((unit_len, count));
                break;
            }
        }

        if let Some((unit_len, count)) = matched_unit {
            collapsed = true;
            let unit_str: String = chars[i..i + unit_len].iter().collect();
            if is_nvv_piece(&unit_str) {
                out.push_str(&unit_str);
                out.push('…');
            } else {
                out.push_str(&unit_str);
                out.push_str(&unit_str);
                out.push('…');
            }
            i += unit_len * count;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }

    (out, collapsed)
}

/// Detects and collapses repetitive Japanese phrases, syllables, and non-verbal vocalizations.
///
/// Returns `(Option<cleaned_text>, was_collapsed)`.
/// When `fold_non_verbal` is `true` and the cue is a pure non-verbal vocalization
/// (e.g. `ああああああ`, `はぁはぁはぁ`), returns `(None, true)` so the sanitizer drops it.
pub fn collapse_repetitions(text: &str, fold_non_verbal: bool) -> (Option<String>, bool) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return (None, false);
    }

    let pure_nvv_before = is_pure_non_verbal(trimmed);
    let (step1, c1) = collapse_delimited_repetitions(trimmed, fold_non_verbal);
    let (step2, c2) = collapse_contiguous_repetitions(&step1);
    let was_collapsed = c1 || c2;

    if fold_non_verbal && (pure_nvv_before || is_pure_non_verbal(&step2)) {
        return (None, true);
    }

    let final_text = step2.trim().to_string();
    if final_text.is_empty() {
        (None, was_collapsed)
    } else {
        (Some(final_text), was_collapsed)
    }
}
