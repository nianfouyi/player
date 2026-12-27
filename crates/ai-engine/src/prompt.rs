use av_core_types::{ContextPair, TranslationContext, TranslationStyle};
use serde::{Deserialize, Serialize};

/// Maximum number of previous translated cue pairs included as read-only sliding context.
pub const MAX_CONTEXT_PAIRS: usize = 5;

/// Maximum number of read-only lookahead Japanese lines included for SOV syntax visibility.
pub const MAX_LOOKAHEAD_LINES: usize = 2;

/// Maximum character length of the rolling scene/character memo.
pub const MAX_SCENE_MEMO_CHARS: usize = 60;

/// Single chat message in OpenAI / ChatML format for SakuraLLM-7B-Qwen2.5-v1.0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// Strips leaked LLM control tokens, chat template markers, code fences, and trailing artifacts
/// such as `[end of text]`, `<|endoftext|>`, `<|im_end|>`, `<|im_start|>`, `assistant`,
/// `Translation>`, and `Original>`.
pub fn clean_llm_artifacts(raw: &str) -> String {
    let mut text = raw.replace("\r\n", "\n").replace('\r', "\n");

    // Strip zero-width / BOM characters that sometimes sneak into model outputs.
    text = text.replace(['\u{feff}', '\u{200b}'], "");

    // Strip chat-template and EOS control tokens.
    const CONTROL_TOKENS: &[&str] = &[
        "<|im_start|>assistant",
        "<|im_start|>system",
        "<|im_start|>user",
        "<|im_start|>",
        "<|im_end|>",
        "<|endoftext|>",
        "[end of text]",
        "[END OF TEXT]",
        "</s>",
    ];
    for tok in CONTROL_TOKENS {
        if text.contains(tok) {
            text = text.replace(tok, "");
        }
    }

    let mut cleaned_lines: Vec<String> = Vec::new();
    for raw_line in text.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Skip markdown code fence lines such as ``` or ```text.
        if line.starts_with("```") {
            continue;
        }
        // Strip standalone role echoes or role prefixes.
        if line.eq_ignore_ascii_case("assistant") {
            continue;
        }
        if let Some(rest) = strip_ascii_prefix_ci(line, "assistant:")
            .or_else(|| strip_ascii_prefix_ci(line, "assistant："))
        {
            line = rest.trim();
        }
        // Strip stray `Translation>` / `Original>` tags (both prefix and inline).
        let owned;
        if line.contains("Translation>")
            || line.contains("Original>")
            || line.contains("```")
        {
            owned = line
                .replace("Translation>", "")
                .replace("Original>", "")
                .replace("```", "");
            line = owned.trim();
        }

        if line.is_empty() || line.eq_ignore_ascii_case("assistant") {
            continue;
        }

        cleaned_lines.push(line.to_string());
    }

    cleaned_lines.join("\n")
}

/// Builds official SakuraLLM-7B-Qwen2.5-v1.0 multi-turn ChatML messages for JA -> ZH translation.
///
/// Uses:
/// - Style-tuned Sakura system prompt with gentle ASR homophone correction guidance.
/// - Up to 5 previous `ContextPair`s injected as a prior `(user, assistant)` turn.
/// - Optional Sakura official `src->dst` glossary block when `glossary` is non-empty.
pub fn build_sakura_messages(
    lines: &[(String, String)],
    context: &[ContextPair],
    style: TranslationStyle,
    glossary: &[(String, String)],
) -> Vec<ChatMessage> {
    let ctx = TranslationContext {
        history: context.to_vec(),
        lookahead_ja: Vec::new(),
        scene_memo: None,
    };
    build_sakura_messages_with_context(lines, &ctx, style, glossary)
}

/// Builds SakuraLLM-7B-Qwen2.5-v1.0 multi-turn ChatML messages with 3-layer translation context:
/// 1. Short-term history: up to 5 previous translated `(ja, zh)` cue pairs.
/// 2. Read-only lookahead: up to 2 upcoming Japanese lines for SOV sentence-ending visibility.
/// 3. Long-term rolling scene/character memo combined with optional `src->dst` glossary notes.
pub fn build_sakura_messages_with_context(
    lines: &[(String, String)],
    ctx: &TranslationContext,
    style: TranslationStyle,
    glossary: &[(String, String)],
) -> Vec<ChatMessage> {
    let system_prompt = match style {
        TranslationStyle::NaturalColloquial => {
            "你是一个轻小说翻译模型，可以流畅通顺地以日本轻小说的风格将日文翻译成简体中文，并联系上下文正确使用人称代词，不擅自添加原文中没有的代词。若日文存在明显语音识别同音错字，可结合上下文按合理语义译出，但不得凭空编造内容。每行日文对应输出一行中文，不要添加编号或多余解释。"
        }
        TranslationStyle::Literal => {
            "你是一个精准的日文翻译模型，请忠实准确地将日文逐行翻译成简体中文，联系上下文正确使用人称代词，保留原句语气。若日文存在明显语音识别同音错字，可结合上下文按合理语义译出，但不得凭空编造内容。不要添加编号或多余解释。"
        }
        TranslationStyle::Concise => {
            "你是一个影视字幕翻译模型，请将日文逐行翻译成简洁自然、适合屏幕阅读的简体中文字幕，联系上下文保持人称一致。若日文存在明显语音识别同音错字，可结合上下文按合理语义译出，但不得凭空编造内容。不要添加编号或多余解释。"
        }
    };

    let mut messages = Vec::with_capacity(4);
    messages.push(ChatMessage {
        role: "system".to_string(),
        content: system_prompt.to_string(),
    });

    // Multi-turn sliding context (up to MAX_CONTEXT_PAIRS = 5 pairs).
    if !ctx.history.is_empty() {
        let start = ctx.history.len().saturating_sub(MAX_CONTEXT_PAIRS);
        let mut prev_ja = Vec::new();
        let mut prev_zh = Vec::new();
        for pair in &ctx.history[start..] {
            let ja = pair.ja.replace(['\r', '\n'], " ");
            let zh = pair.zh.replace(['\r', '\n'], " ");
            let ja_t = ja.trim();
            let zh_t = zh.trim();
            if !ja_t.is_empty() && !zh_t.is_empty() {
                prev_ja.push(ja_t.to_string());
                prev_zh.push(zh_t.to_string());
            }
        }
        if !prev_ja.is_empty() {
            messages.push(ChatMessage {
                role: "user".to_string(),
                content: format!("将下面的日文文本翻译成中文：\n{}", prev_ja.join("\n")),
            });
            messages.push(ChatMessage {
                role: "assistant".to_string(),
                content: prev_zh.join("\n"),
            });
        }
    }

    let ja_lines: Vec<String> = lines
        .iter()
        .map(|(_id, ja_text)| ja_text.replace(['\r', '\n'], " ").trim().to_string())
        .collect();
    let ja_joined = ja_lines.join("\n");

    let mut notes_lines: Vec<String> = glossary
        .iter()
        .filter_map(|(src, dst)| {
            let s = src.trim();
            let d = dst.trim();
            if !s.is_empty() && !d.is_empty() {
                Some(format!("{}->{}", s, d))
            } else {
                None
            }
        })
        .collect();

    if let Some(memo) = ctx.scene_memo.as_deref() {
        let sanitized_memo = memo.replace(['\r', '\n'], " ");
        let trimmed_memo = sanitized_memo.trim();
        if !trimmed_memo.is_empty() {
            notes_lines.push(format!("场景与人物备注：{}", trimmed_memo));
        }
    }

    let lookahead_lines: Vec<String> = ctx
        .lookahead_ja
        .iter()
        .filter_map(|line| {
            let sanitized = line.replace(['\r', '\n'], " ");
            let trimmed = sanitized.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        })
        .take(MAX_LOOKAHEAD_LINES)
        .collect();

    let lookahead_block = if lookahead_lines.is_empty() {
        String::new()
    } else {
        format!(
            "【下文预告（仅作语境参考，切勿翻译或输出）】：\n{}\n\n",
            lookahead_lines.join("\n")
        )
    };

    let user_content = if notes_lines.is_empty() {
        format!(
            "{}将下面的日文文本翻译成中文：\n{}",
            lookahead_block, ja_joined
        )
    } else if lookahead_block.is_empty() {
        format!(
            "根据以下术语表（可以为空）：\n{}\n将下面的日文文本根据对应关系和备注翻译成中文：\n{}",
            notes_lines.join("\n"),
            ja_joined
        )
    } else {
        format!(
            "根据以下术语表（可以为空）：\n{}\n\n{}将下面的日文文本根据对应关系和备注翻译成中文：\n{}",
            notes_lines.join("\n"),
            lookahead_block,
            ja_joined
        )
    };

    messages.push(ChatMessage {
        role: "user".to_string(),
        content: user_content,
    });

    messages
}

/// Builds a compact ChatML prompt asking the local LLM to summarize/update a single concise
/// Simplified Chinese line (<= 60 chars) capturing key character names, pronouns, relationships,
/// and scene tone.
pub fn build_scene_memo_messages(
    recent_pairs: &[ContextPair],
    existing_memo: Option<&str>,
) -> Vec<ChatMessage> {
    let system_prompt = "你是影视字幕语境总结助手。请根据近期双语台词与已有备注，用一行不超过60字的简体中文总结关键人物称呼、人称关系与当前场景语气。只输出这一行总结，不要编号、不要标签前缀、不要Markdown或多余解释。";

    let mut user_content = String::new();
    if let Some(memo) = existing_memo {
        let cleaned = memo.replace(['\r', '\n'], " ");
        let trimmed = cleaned.trim();
        if !trimmed.is_empty() {
            user_content.push_str(&format!("已有备注：{}\n\n", trimmed));
        }
    }

    user_content.push_str("近期台词：\n");
    for pair in recent_pairs {
        let ja = pair.ja.replace(['\r', '\n'], " ");
        let zh = pair.zh.replace(['\r', '\n'], " ");
        let ja_t = ja.trim();
        let zh_t = zh.trim();
        if !ja_t.is_empty() && !zh_t.is_empty() {
            user_content.push_str(&format!("日：{} / 中：{}\n", ja_t, zh_t));
        }
    }
    user_content.push_str("\n请输出更新后的一行简体中文备注（不超过60字）：");

    vec![
        ChatMessage {
            role: "system".to_string(),
            content: system_prompt.to_string(),
        },
        ChatMessage {
            role: "user".to_string(),
            content: user_content,
        },
    ]
}

/// Sanitizes raw LLM output for a rolling scene/character memo:
/// strips leaked artifacts, leading label prefixes, and extra whitespace/newlines,
/// rejects empty or invalid outputs, and truncates safely to `<= 60` characters.
pub fn sanitize_scene_memo(raw: &str) -> Option<String> {
    let cleaned = clean_llm_artifacts(raw);
    if cleaned.is_empty() {
        return None;
    }

    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut text = collapsed.trim();

    const LABEL_PREFIXES: &[&str] = &[
        "场景与人物备注：",
        "场景与人物备注:",
        "人物与场景备注：",
        "人物与场景备注:",
        "更新后的备注：",
        "更新后的备注:",
        "场景备注：",
        "场景备注:",
        "备注：",
        "备注:",
        "总结：",
        "总结:",
        "摘要：",
        "摘要:",
        "- ",
        "• ",
    ];

    loop {
        let prev = text;
        for prefix in LABEL_PREFIXES {
            if let Some(rest) = text.strip_prefix(prefix) {
                text = rest.trim();
            }
        }
        if let Some(rest) = strip_ascii_prefix_ci(text, "memo:")
            .or_else(|| strip_ascii_prefix_ci(text, "memo："))
            .or_else(|| strip_ascii_prefix_ci(text, "summary:"))
            .or_else(|| strip_ascii_prefix_ci(text, "summary："))
        {
            text = rest.trim();
        }
        if text == prev {
            break;
        }
    }

    text = text
        .trim_matches(|c| c == '"' || c == '\'' || c == '「' || c == '」')
        .trim();

    if text.is_empty() {
        return None;
    }

    let lower = text.to_ascii_lowercase();
    if lower.contains("end of text")
        || lower.contains("translation>")
        || lower.contains("original>")
        || lower.contains("<|endoftext|>")
        || lower.contains("<|im_end|>")
        || lower.contains("<|im_start|>")
    {
        return None;
    }

    if matches!(text, "无" | "无。" | "暂无" | "暂无。")
        || lower == "none"
        || lower == "n/a"
        || !text.chars().any(|c| c.is_alphanumeric())
    {
        return None;
    }

    let truncated: String = text.chars().take(MAX_SCENE_MEMO_CHARS).collect();
    let final_memo = truncated.trim();
    if final_memo.is_empty() {
        None
    } else {
        Some(final_memo.to_string())
    }
}

/// Formats multi-turn `ChatMessage`s into a raw ChatML prompt string for CLI fallback.
pub fn format_chatml_messages(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for msg in messages {
        out.push_str("<|im_start|>");
        out.push_str(&msg.role);
        out.push('\n');
        out.push_str(&msg.content);
        out.push_str("<|im_end|>\n");
    }
    out.push_str("<|im_start|>assistant\n");
    out
}

/// Parses line-aligned SakuraLLM translation output with WhisperJAV/PySubtrans-inspired
/// artifact cleanup and untranslated-echo quality validation.
pub fn parse_aligned_lines(
    raw_output: &str,
    expected_count: usize,
    original_ja: &[&str],
) -> Result<Vec<String>, String> {
    if expected_count == 0 {
        return Ok(Vec::new());
    }

    let cleaned = clean_llm_artifacts(raw_output);
    let mut lines: Vec<String> = Vec::with_capacity(expected_count);

    for raw_line in cleaned.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Strip accidental leading numbering (`[1] `, `1. `, `1、`, etc.) if the model added any.
        let unnumbered = match parse_numbered_line(trimmed) {
            Some((_idx, text)) => text.trim(),
            None => trimmed,
        };

        // Strip accidental label prefixes like `译文：`, `中文：`, `翻译：`.
        let stripped = strip_translation_label_prefix(unnumbered).trim();
        lines.push(stripped.to_string());
    }

    if lines.len() != expected_count {
        return Err(format!(
            "Aligned line count mismatch: expected {}, got {}",
            expected_count,
            lines.len()
        ));
    }

    for (idx, line) in lines.iter().enumerate() {
        if line.is_empty() {
            return Err(format!("Line {} is empty after sanitization", idx + 1));
        }

        let lower = line.to_ascii_lowercase();
        if lower.contains("end of text")
            || lower.contains("translation>")
            || lower.contains("original>")
            || lower.contains("<|endoftext|>")
            || lower.contains("<|im_end|>")
            || lower.contains("<|im_start|>")
        {
            return Err(format!(
                "Line {} still contains leaked LLM artifact: {:?}",
                idx + 1,
                line
            ));
        }

        // Reject untranslated Japanese echoes (WhisperJAV/PySubtrans heuristic).
        if let Some(orig) = original_ja.get(idx) {
            let orig_trimmed = orig.trim();
            let orig_kana = count_kana(orig_trimmed);
            if orig_kana >= 4 {
                let out_kana = count_kana(line);
                let out_non_ws = line.chars().filter(|c| !c.is_whitespace()).count().max(1);
                let kana_ratio = out_kana as f32 / out_non_ws as f32;
                if (out_kana >= 4 && kana_ratio > 0.5) || line == orig_trimmed {
                    return Err(format!(
                        "Line {} looks like an untranslated Japanese echo (kana={}/{}, ratio={:.2}): {:?}",
                        idx + 1,
                        out_kana,
                        out_non_ws,
                        kana_ratio,
                        line
                    ));
                }
            }
        }
    }

    Ok(lines)
}

fn is_japanese_kana(c: char) -> bool {
    // Hiragana letters (U+3041..=U+3096) and Katakana letters (U+30A1..=U+30FA),
    // excluding middle dot U+30FB (`・`) which can appear in Chinese transliterated names.
    ('\u{3041}'..='\u{3096}').contains(&c) || ('\u{30A1}'..='\u{30FA}').contains(&c)
}

fn count_kana(text: &str) -> usize {
    text.chars().filter(|&c| is_japanese_kana(c)).count()
}

fn strip_ascii_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() || !s.is_char_boundary(prefix.len()) {
        return None;
    }
    if s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn strip_translation_label_prefix(line: &str) -> &str {
    const PREFIXES: &[&str] = &[
        "译文：",
        "译文:",
        "翻译：",
        "翻译:",
        "中文：",
        "中文:",
        "中：",
        "中:",
        "日文：",
        "日文:",
        "日语：",
        "日语:",
        "日：",
        "日:",
        "原文：",
        "原文:",
        "台词：",
        "台词:",
        "Translation:",
        "Translation：",
        "Chinese:",
        "Chinese：",
        "ZH:",
        "ZH：",
        "JA:",
        "JA：",
    ];

    let mut current = line.trim();

    // If the model accidentally echoed `"日：... 中：..."` on one line, keep only the Chinese half.
    if current.starts_with("日：")
        || current.starts_with("日:")
        || current.starts_with("日文：")
        || current.starts_with("原文：")
    {
        for marker in ["中：", "中:", "译文：", "译文:", "中文：", "中文:"] {
            if let Some(pos) = current.rfind(marker) {
                let candidate = current[pos + marker.len()..].trim();
                if !candidate.is_empty() {
                    current = candidate;
                    break;
                }
            }
        }
    }

    loop {
        let prev = current;
        for prefix in PREFIXES {
            if let Some(rest) = current.strip_prefix(prefix) {
                current = rest.trim();
            }
        }
        if current == prev {
            break;
        }
    }
    current
}

/// Builds `(system_prompt, user_prompt)` for contextual Japanese -> Simplified Chinese
/// subtitle translation, optimized for local `SakuraLLM` and `Qwen2.5` models.
///
/// The prompt enforces faithful, uncensored translation for drama/anime subtitles,
/// attaches up to 5 read-only context pairs, injects style and glossary constraints,
/// and requires strict `[1]`, `[2]`, ... numbered line alignment.
pub fn build_ja_to_zh_prompt(
    lines: &[(String, String)],
    context: &[ContextPair],
    style: TranslationStyle,
    glossary: &[(String, String)],
) -> (String, String) {
    let style_instruction = match style {
        TranslationStyle::NaturalColloquial => {
            "翻译风格：自然口语化。请使用贴合中文影视剧与动漫字幕习惯的自然表达，忠实还原人物语气、亲疏称呼、情绪起伏与潜台词。"
        }
        TranslationStyle::Literal => {
            "翻译风格：直译对照。请尽量贴近日语原句语义与结构，减少过度意译与省略，保留原文表达细节，便于双语对照学习。"
        }
        TranslationStyle::Concise => {
            "翻译风格：简洁紧凑。请保持译文简短有力、节奏明快，适合快节奏字幕阅读，去除冗余修饰但不得遗漏关键信息。"
        }
    };

    let mut system_prompt = String::from(
        "你是一名专业的影视剧与动漫字幕翻译专家，负责将日语台词忠实翻译为简体中文字幕。\n\
         核心原则：\n\
         1. 忠实原文、不做任何自我审查或道德说教：无论台词涉及亲密对话、粗口、俚语、情感爆发还是敏感剧情，均须严格按原意与语气如实翻译，不得回避、淡化、删改或拒绝翻译。\n\
         2. 保持人称代词、称呼与上下文连贯，自然衔接前文语境。\n\
         3. 严格遵守编号对齐：输入共有多少行，就必须输出完全相同数量的编号行，格式为 `[1] 译文`、`[2] 译文`……\n\
         4. 严禁合并行、严禁拆分行、严禁遗漏或凭空增加行、严禁复述前文参考内容、严禁输出任何解释、注释或 Markdown 代码块。\n",
    );
    system_prompt.push_str(style_instruction);

    if !glossary.is_empty() {
        system_prompt.push_str("\n\n术语与人名对照表（译文必须严格遵守以下对应关系）：");
        for (ja, zh) in glossary {
            let ja_trimmed = ja.trim();
            let zh_trimmed = zh.trim();
            if !ja_trimmed.is_empty() && !zh_trimmed.is_empty() {
                system_prompt.push_str(&format!("\n- {} -> {}", ja_trimmed, zh_trimmed));
            }
        }
    }

    let mut user_prompt = String::new();

    if !context.is_empty() {
        let start = context.len().saturating_sub(MAX_CONTEXT_PAIRS);
        user_prompt.push_str("【前文参考（仅作语境参考，请勿翻译或重复输出）】\n");
        for pair in &context[start..] {
            user_prompt.push_str(&format!("日：{}\n中：{}\n", pair.ja.trim(), pair.zh.trim()));
        }
        user_prompt.push('\n');
    }

    user_prompt.push_str(&format!(
        "【待翻译日文字幕（共 {} 行，请严格按 [1] 到 [{}] 逐行输出简体中文）】\n",
        lines.len(),
        lines.len()
    ));
    for (idx, (_id, ja_text)) in lines.iter().enumerate() {
        // Collapse internal newlines so each numbered item remains strictly single-line.
        let sanitized = ja_text.replace(['\r', '\n'], " ");
        user_prompt.push_str(&format!("[{}] {}\n", idx + 1, sanitized.trim()));
    }

    (system_prompt, user_prompt.trim_end().to_string())
}

/// Strictly parses LLM numbered output (`[1] ...`, `1. ...`, `1、...`, `1) ...`, `【1】...`).
///
/// Rejects missing lines, out-of-order/duplicate indices, unnumbered extra lines,
/// empty translations, or hallucinated extra numbered lines so the caller can
/// automatically fall back to per-line retry without silent subtitle misalignment.
pub fn parse_numbered_translations(
    raw_output: &str,
    expected_count: usize,
) -> Result<Vec<String>, String> {
    if expected_count == 0 {
        return Ok(Vec::new());
    }

    let cleaned_output = clean_llm_artifacts(raw_output);
    let mut parsed: Vec<(usize, String)> = Vec::with_capacity(expected_count);

    for raw_line in cleaned_output.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Ignore pure markdown fence delimiters if a model wraps the block in ```...```.
        if trimmed.starts_with("```") {
            continue;
        }

        let Some((index, text)) = parse_numbered_line(trimmed) else {
            return Err(format!(
                "Unnumbered or malformed output line detected: {:?}",
                trimmed
            ));
        };

        let cleaned_text = text.trim();
        if cleaned_text.is_empty() {
            return Err(format!("Line [{}] has empty translation content", index));
        }

        parsed.push((index, cleaned_text.to_string()));
    }

    if parsed.len() < expected_count {
        return Err(format!(
            "Missing translated lines: expected {}, got {}",
            expected_count,
            parsed.len()
        ));
    }

    if parsed.len() > expected_count {
        return Err(format!(
            "Hallucinated extra lines: expected {}, got {}",
            expected_count,
            parsed.len()
        ));
    }

    let mut results = Vec::with_capacity(expected_count);
    for (pos, (index, text)) in parsed.into_iter().enumerate() {
        let expected_index = pos + 1;
        if index != expected_index {
            return Err(format!(
                "Line numbering misalignment at position {}: expected [{}], got [{}]",
                pos, expected_index, index
            ));
        }
        results.push(text);
    }

    Ok(results)
}

/// Parses a single numbered line such as:
/// - `[1] 译文`
/// - `【1】译文`
/// - `1. 译文`
/// - `1、译文`
/// - `1) 译文` / `1）译文`
/// - `1: 译文` / `1：译文`
fn parse_numbered_line(line: &str) -> Option<(usize, &str)> {
    // Form 1: `[N] text`
    if let Some(rest) = line.strip_prefix('[') {
        let close = rest.find(']')?;
        let num_str = rest[..close].trim();
        if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let num: usize = num_str.parse().ok()?;
        let after = &rest[close + 1..];
        let after = after
            .strip_prefix(':')
            .or_else(|| after.strip_prefix('：'))
            .unwrap_or(after);
        return Some((num, after.trim()));
    }

    // Form 2: `【N】text`
    if let Some(rest) = line.strip_prefix('【') {
        let close = rest.find('】')?;
        let num_str = rest[..close].trim();
        if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let num: usize = num_str.parse().ok()?;
        let after = &rest[close + '】'.len_utf8()..];
        return Some((num, after.trim()));
    }

    // Form 3: `N. text`, `N、text`, `N) text`, `N）text`, `N: text`, `N：text`
    let digit_end = line
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digit_end == 0 {
        return None;
    }
    let num: usize = line[..digit_end].parse().ok()?;
    let rest = &line[digit_end..];

    let after_delim = rest
        .strip_prefix('.')
        .or_else(|| rest.strip_prefix('、'))
        .or_else(|| rest.strip_prefix(')'))
        .or_else(|| rest.strip_prefix('）'))
        .or_else(|| rest.strip_prefix(':'))
        .or_else(|| rest.strip_prefix('：'))?;

    Some((num, after_delim.trim()))
}

/// Relaxed extractor used ONLY during per-line fallback retries when translating a single cue.
/// Accepts `[1] 译文`, `1. 译文`, or a single clean non-empty line, after stripping LLM artifacts.
pub fn extract_single_line_translation(raw_output: &str) -> Option<String> {
    let cleaned_output = clean_llm_artifacts(raw_output);
    if cleaned_output.is_empty() {
        return None;
    }

    if let Ok(mut lines) = parse_numbered_translations(&cleaned_output, 1) {
        return lines
            .pop()
            .map(|l| strip_translation_label_prefix(&l).trim().to_string())
            .filter(|l| !l.is_empty());
    }

    let non_empty: Vec<&str> = cleaned_output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("```"))
        .collect();

    if non_empty.len() != 1 {
        return None;
    }

    let line = non_empty[0];
    if let Some((_idx, text)) = parse_numbered_line(line) {
        let trimmed = strip_translation_label_prefix(text.trim()).trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        return None;
    }

    let cleaned = strip_translation_label_prefix(line)
        .trim_matches(|c| c == '"' || c == '\'' || c == '「' || c == '」')
        .trim();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}
