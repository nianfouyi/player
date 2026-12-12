use async_trait::async_trait;
use av_core_types::{
    resolve_tool_binary, AvError, AvResult, ContextPair, TranslationContext, TranslationStyle,
    TranslatorEngine,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::prompt::{
    build_sakura_messages_with_context, build_scene_memo_messages, clean_llm_artifacts,
    format_chatml_messages, parse_aligned_lines, sanitize_scene_memo, ChatMessage,
};

const MAX_SINGLE_LINE_RETRIES: usize = 2;
const LLAMA_SERVER_STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const LLAMA_SERVER_POLL_INTERVAL: Duration = Duration::from_millis(150);

struct ResidentLlamaServer {
    child: Child,
    port: u16,
    model_path: PathBuf,
    use_gpu: bool,
    context_size: u32,
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest<'a> {
    messages: &'a [ChatMessage],
    temperature: f32,
    top_p: f32,
    frequency_penalty: f32,
    max_tokens: u32,
    stop: &'a [&'a str],
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    #[serde(default)]
    choices: Vec<ChatCompletionChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionChoice {
    #[serde(default)]
    message: ChatCompletionMessage,
}

#[derive(Debug, Default, Deserialize)]
struct ChatCompletionMessage {
    #[serde(default)]
    content: String,
}

/// Local Japanese -> Chinese contextual LLM translator backed by a resident `llama-server`
/// daemon (with graceful fallback to `llama-completion` / `llama-cli`), optimized for
/// `SakuraLLM-7B-Qwen2.5-v1.0` and `Qwen2.5` GGUF models.
///
/// Automatically falls back to per-line retry (up to 2 retries per line) if batch line
/// alignment or quality validation fails, returning `None` on persistent failure so raw
/// Japanese is preserved.
pub struct LlamaCliTranslatorEngine {
    binary_path: PathBuf,
    model_path: RwLock<Option<PathBuf>>,
    use_gpu: RwLock<bool>,
    context_size: RwLock<u32>,
    threads: Option<usize>,
    server: Mutex<Option<ResidentLlamaServer>>,
    http: reqwest::Client,
}

impl LlamaCliTranslatorEngine {
    pub fn new(binary_path: impl Into<PathBuf>, use_gpu: bool, context_size: u32) -> Self {
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(180))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            binary_path: binary_path.into(),
            model_path: RwLock::new(None),
            use_gpu: RwLock::new(use_gpu),
            context_size: RwLock::new(context_size.max(512)),
            threads: None,
            server: Mutex::new(None),
            http,
        }
    }

    /// Creates a `LlamaCliTranslatorEngine` resolving `LLAMA_CLI_BIN`, bundled app dirs, PATH,
    /// and standard platform directories across macOS, Linux, and Windows.
    /// Prefers resident `llama-server` at model load time and falls back to `llama-completion`
    /// / `llama-cli` when `llama-server` is not installed.
    pub fn from_env(use_gpu: bool, context_size: u32) -> Self {
        let bin = resolve_tool_binary(
            Some("LLAMA_CLI_BIN"),
            &["llama-completion", "llama-cli", "llama"],
        );
        Self::new(bin, use_gpu, context_size)
    }

    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = Some(threads.max(1));
        self
    }

    pub async fn configure(&self, use_gpu: bool, context_size: u32) {
        *self.use_gpu.write().await = use_gpu;
        *self.context_size.write().await = context_size.max(512);
    }

    pub async fn loaded_model(&self) -> Option<PathBuf> {
        self.model_path.read().await.clone()
    }

    #[cfg(feature = "native-llama")]
    #[allow(dead_code)]
    fn native_llama_hook_available(&self) -> bool {
        true
    }

    async fn is_server_healthy(&self, port: u16) -> bool {
        let url = format!("http://127.0.0.1:{}/health", port);
        match self
            .http
            .get(&url)
            .timeout(Duration::from_secs(2))
            .send()
            .await
        {
            Ok(resp) => resp.status().is_success(),
            Err(_) => false,
        }
    }

    async fn active_server_port(&self) -> Option<u16> {
        let mut guard = self.server.lock().await;
        let Some(srv) = guard.as_mut() else {
            return None;
        };
        match srv.child.try_wait() {
            Ok(None) => Some(srv.port),
            Ok(Some(status)) => {
                warn!(%status, port = srv.port, "Resident llama-server exited unexpectedly");
                *guard = None;
                None
            }
            Err(err) => {
                warn!(error = %err, port = srv.port, "Failed checking resident llama-server status");
                *guard = None;
                None
            }
        }
    }

    async fn run_server_chat_completion(
        &self,
        port: u16,
        messages: &[ChatMessage],
        max_tokens: u32,
        temperature: f32,
    ) -> AvResult<String> {
        const STOP_TOKENS: &[&str] = &["<|im_end|>", "<|endoftext|>", "[end of text]"];
        let url = format!("http://127.0.0.1:{}/v1/chat/completions", port);
        let payload = ChatCompletionRequest {
            messages,
            temperature,
            top_p: 0.3,
            frequency_penalty: 0.05,
            max_tokens,
            stop: STOP_TOKENS,
        };

        debug!(url = %url, max_tokens, temperature, "Sending chat completion to resident llama-server");

        let resp = self
            .http
            .post(&url)
            .json(&payload)
            .send()
            .await
            .map_err(|e| AvError::Translation(format!("llama-server HTTP request failed: {}", e)))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AvError::Translation(format!(
                "llama-server returned HTTP {}: {}",
                status,
                body.trim()
            )));
        }

        let parsed: ChatCompletionResponse = resp.json().await.map_err(|e| {
            AvError::Translation(format!("Failed decoding llama-server JSON response: {}", e))
        })?;

        let raw_content = parsed
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .unwrap_or_default();

        Ok(clean_llm_artifacts(&raw_content))
    }

    async fn run_completion(
        &self,
        model_path: &Path,
        messages: &[ChatMessage],
        max_tokens: u32,
        temperature: f32,
    ) -> AvResult<String> {
        if let Some(port) = self.active_server_port().await {
            return self
                .run_server_chat_completion(port, messages, max_tokens, temperature)
                .await;
        }

        self.run_cli_completion(model_path, messages, max_tokens, temperature)
            .await
    }

    async fn run_cli_completion(
        &self,
        model_path: &Path,
        messages: &[ChatMessage],
        max_tokens: u32,
        temperature: f32,
    ) -> AvResult<String> {
        let use_gpu = *self.use_gpu.read().await;
        let ctx_size = *self.context_size.read().await;

        let chatml_prompt = format_chatml_messages(messages);

        // Write ChatML UTF-8 prompt to a temporary file (`-f`) instead of passing inline via `-p`
        // so Windows CJK Unicode codepages and 32KB command-line length limits never corrupt prompts.
        let prompt_path = std::env::temp_dir().join(format!("av_llm_{}.txt", Uuid::new_v4()));
        tokio::fs::write(&prompt_path, chatml_prompt.as_bytes()).await?;

        let result = async {
            let effective_bin = if self.binary_path.is_file() {
                self.binary_path.clone()
            } else {
                resolve_tool_binary(
                    Some("LLAMA_CLI_BIN"),
                    &["llama-completion", "llama-cli", "llama"],
                )
            };
            let is_llama_completion = effective_bin
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.to_ascii_lowercase().contains("llama-completion"))
                .unwrap_or(false);

            let mut cmd = Command::new(&effective_bin);
            #[cfg(windows)]
            cmd.creation_flags(av_core_types::WIN_CREATE_NO_WINDOW);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .arg("-m")
                .arg(model_path)
                .arg("-c")
                .arg(ctx_size.to_string())
                .arg("-ngl")
                .arg(if use_gpu { "99" } else { "0" })
                .arg("-n")
                .arg(max_tokens.to_string())
                .arg("--temp")
                .arg(format!("{:.2}", temperature))
                .arg("--top-p")
                .arg("0.30")
                .arg("--repeat-penalty")
                .arg("1.05")
                .arg("--no-display-prompt")
                .arg("-r")
                .arg("<|im_end|>")
                .arg("-f")
                .arg(&prompt_path);

            if is_llama_completion {
                cmd.arg("-no-cnv");
            } else {
                cmd.arg("-st");
            }

            if let Some(threads) = self.threads {
                cmd.arg("-t").arg(threads.to_string());
            }

            debug!(bin = %effective_bin.display(), model = %model_path.display(), "Invoking llama-cli fallback");

            let output = cmd.output().await.map_err(|e| {
                AvError::Translation(format!(
                    "Failed to spawn llama-cli ({}): {}",
                    effective_bin.display(),
                    e
                ))
            })?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(AvError::Translation(format!(
                    "llama-cli exited with {}: {}",
                    output.status,
                    stderr.trim()
                )));
            }

            let raw = String::from_utf8_lossy(&output.stdout).to_string();
            let before_stop = raw.split("<|im_end|>").next().unwrap_or(&raw);
            Ok(clean_llm_artifacts(before_stop))
        }
        .await;

        let _ = tokio::fs::remove_file(&prompt_path).await;
        result
    }

    async fn translate_single_line_with_retries(
        &self,
        model_path: &Path,
        id: &str,
        ja_text: &str,
        context: &[ContextPair],
        scene_memo: Option<&str>,
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> Option<String> {
        let single = [(id.to_string(), ja_text.to_string())];
        let single_ctx = TranslationContext {
            history: context.to_vec(),
            lookahead_ja: Vec::new(),
            scene_memo: scene_memo.map(str::to_string),
        };
        let messages = build_sakura_messages_with_context(&single, &single_ctx, style, glossary);

        for attempt in 1..=MAX_SINGLE_LINE_RETRIES {
            let temp = if attempt == 1 { 0.1 } else { 0.25 };
            match self
                .run_completion(model_path, &messages, 256, temp)
                .await
            {
                Ok(raw) => {
                    let cleaned = clean_llm_artifacts(&raw);
                    match parse_aligned_lines(&cleaned, 1, &[ja_text]) {
                        Ok(mut lines) => {
                            if let Some(zh) = lines.pop() {
                                return Some(zh);
                            }
                        }
                        Err(reason) => {
                            warn!(
                                segment_id = id,
                                attempt,
                                reason = %reason,
                                "Single-line retry failed validation"
                            );
                        }
                    }
                }
                Err(err) => {
                    warn!(
                        segment_id = id,
                        attempt,
                        error = %err,
                        "Single-line retry LLM invocation failed"
                    );
                }
            }
        }

        None
    }
}

impl Drop for LlamaCliTranslatorEngine {
    fn drop(&mut self) {
        if let Some(mut srv) = self.server.get_mut().take() {
            let _ = srv.child.start_kill();
        }
    }
}

#[async_trait]
impl TranslatorEngine for LlamaCliTranslatorEngine {
    async fn load_model(&self, model_path: &Path) -> AvResult<()> {
        if !model_path.exists() {
            return Err(AvError::Translation(format!(
                "LLM GGUF model file does not exist: {}",
                model_path.display()
            )));
        }

        let use_gpu = *self.use_gpu.read().await;
        let ctx_size = *self.context_size.read().await;

        let mut server_guard = self.server.lock().await;

        // If the same model & config is already running and healthy, reuse it immediately.
        if let Some(ref mut srv) = *server_guard {
            let same_config = srv.model_path == model_path
                && srv.use_gpu == use_gpu
                && srv.context_size == ctx_size;
            let alive = matches!(srv.child.try_wait(), Ok(None));
            if same_config && alive && self.is_server_healthy(srv.port).await {
                *self.model_path.write().await = Some(model_path.to_path_buf());
                debug!(
                    path = %model_path.display(),
                    port = srv.port,
                    "Resident llama-server already loaded and healthy"
                );
                return Ok(());
            }

            // Shut down previous resident server before switching models/config.
            let _ = srv.child.kill().await;
            let _ = srv.child.wait().await;
            *server_guard = None;
        }

        let server_bin = resolve_tool_binary(Some("LLAMA_SERVER_BIN"), &["llama-server"]);
        if server_bin.is_file() {
            let port = allocate_free_local_port().map_err(|e| {
                AvError::Translation(format!(
                    "Failed to allocate local port for llama-server: {}",
                    e
                ))
            })?;

            let mut cmd = Command::new(&server_bin);
            #[cfg(windows)]
            cmd.creation_flags(av_core_types::WIN_CREATE_NO_WINDOW);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .arg("-m")
                .arg(model_path)
                .arg("--host")
                .arg("127.0.0.1")
                .arg("--port")
                .arg(port.to_string())
                .arg("-ngl")
                .arg(if use_gpu { "99" } else { "0" })
                .arg("-c")
                .arg(ctx_size.to_string())
                .arg("-np")
                .arg("1")
                .arg("--no-warmup");

            if let Some(threads) = self.threads {
                cmd.arg("-t").arg(threads.to_string());
            }

            info!(
                bin = %server_bin.display(),
                model = %model_path.display(),
                port,
                use_gpu,
                ctx_size,
                "Spawning resident llama-server daemon"
            );

            let mut child = cmd.spawn().map_err(|e| {
                AvError::Translation(format!(
                    "Failed to spawn llama-server ({}): {}",
                    server_bin.display(),
                    e
                ))
            })?;

            let deadline = Instant::now() + LLAMA_SERVER_STARTUP_TIMEOUT;
            let mut ready = false;
            while Instant::now() < deadline {
                if let Some(status) = child.try_wait().map_err(|e| {
                    AvError::Translation(format!("Failed polling llama-server process: {}", e))
                })? {
                    return Err(AvError::Translation(format!(
                        "llama-server exited prematurely during startup with {}",
                        status
                    )));
                }

                if self.is_server_healthy(port).await {
                    ready = true;
                    break;
                }

                tokio::time::sleep(LLAMA_SERVER_POLL_INTERVAL).await;
            }

            if !ready {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(AvError::Translation(format!(
                    "Timed out waiting for llama-server health check on port {} after {}s",
                    port,
                    LLAMA_SERVER_STARTUP_TIMEOUT.as_secs()
                )));
            }

            info!(
                path = %model_path.display(),
                port,
                "Resident llama-server ready"
            );
            *server_guard = Some(ResidentLlamaServer {
                child,
                port,
                model_path: model_path.to_path_buf(),
                use_gpu,
                context_size: ctx_size,
            });
        } else {
            info!(
                path = %model_path.display(),
                "llama-server not installed; using llama-completion/llama-cli fallback"
            );
        }

        *self.model_path.write().await = Some(model_path.to_path_buf());
        Ok(())
    }

    async fn unload_model(&self) -> AvResult<()> {
        let mut server_guard = self.server.lock().await;
        if let Some(mut srv) = server_guard.take() {
            info!(port = srv.port, "Stopping resident llama-server daemon");
            let _ = srv.child.kill().await;
            let _ = srv.child.wait().await;
        }
        *self.model_path.write().await = None;
        info!("Unloaded LLM GGUF model");
        Ok(())
    }

    async fn translate_batch(
        &self,
        lines: &[(String, String)],
        context: &[ContextPair],
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> AvResult<Vec<(String, Option<String>)>> {
        let ctx = TranslationContext {
            history: context.to_vec(),
            lookahead_ja: Vec::new(),
            scene_memo: None,
        };
        self.translate_batch_with_context(lines, &ctx, style, glossary)
            .await
    }

    async fn translate_batch_with_context(
        &self,
        lines: &[(String, String)],
        ctx: &TranslationContext,
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> AvResult<Vec<(String, Option<String>)>> {
        if lines.is_empty() {
            return Ok(Vec::new());
        }

        let model_path = self
            .model_path
            .read()
            .await
            .clone()
            .ok_or_else(|| AvError::Translation("LLM model is not loaded".to_string()))?;

        let messages = build_sakura_messages_with_context(lines, ctx, style, glossary);
        let original_ja: Vec<&str> = lines.iter().map(|(_, ja)| ja.as_str()).collect();
        let total_chars: usize = lines.iter().map(|(_, ja)| ja.chars().count()).sum();
        let max_tokens = ((total_chars as u32) * 3 + (lines.len() as u32) * 24).clamp(256, 1024);

        match self
            .run_completion(&model_path, &messages, max_tokens, 0.1)
            .await
        {
            Ok(raw_output) => match parse_aligned_lines(&raw_output, lines.len(), &original_ja) {
                Ok(translations) => {
                    return Ok(lines
                        .iter()
                        .zip(translations)
                        .map(|((id, _), zh)| (id.clone(), Some(zh)))
                        .collect());
                }
                Err(parse_err) => {
                    warn!(
                        reason = %parse_err,
                        batch_size = lines.len(),
                        has_lookahead = !ctx.lookahead_ja.is_empty(),
                        "Batch translation alignment/validation failed"
                    );
                }
            },
            Err(err) => {
                warn!(
                    error = %err,
                    batch_size = lines.len(),
                    has_lookahead = !ctx.lookahead_ja.is_empty(),
                    "Batch LLM completion failed"
                );
            }
        }

        // Fast fallback: if lookahead lines were supplied, retry once as a batch without
        // lookahead (keeping history and scene_memo) before falling back to per-line retries.
        if !ctx.lookahead_ja.is_empty() {
            let fallback_ctx = TranslationContext {
                history: ctx.history.clone(),
                lookahead_ja: Vec::new(),
                scene_memo: ctx.scene_memo.clone(),
            };
            let fallback_messages =
                build_sakura_messages_with_context(lines, &fallback_ctx, style, glossary);
            match self
                .run_completion(&model_path, &fallback_messages, max_tokens, 0.1)
                .await
            {
                Ok(raw_output) => {
                    match parse_aligned_lines(&raw_output, lines.len(), &original_ja) {
                        Ok(translations) => {
                            return Ok(lines
                                .iter()
                                .zip(translations)
                                .map(|((id, _), zh)| (id.clone(), Some(zh)))
                                .collect());
                        }
                        Err(parse_err) => {
                            warn!(
                                reason = %parse_err,
                                batch_size = lines.len(),
                                "No-lookahead batch fallback failed validation; falling back to per-line retry"
                            );
                        }
                    }
                }
                Err(err) => {
                    warn!(
                        error = %err,
                        batch_size = lines.len(),
                        "No-lookahead batch fallback completion failed; falling back to per-line retry"
                    );
                }
            }
        }

        // Per-line fallback with up to 2 retries per line using the same hot resident server;
        // preserves scene_memo (without lookahead) and returns `None` on persistent failure so raw JA is preserved.
        let mut results = Vec::with_capacity(lines.len());
        let mut rolling_context: Vec<ContextPair> = ctx.history.clone();

        for (id, ja_text) in lines {
            let zh = self
                .translate_single_line_with_retries(
                    &model_path,
                    id,
                    ja_text,
                    &rolling_context,
                    ctx.scene_memo.as_deref(),
                    style,
                    glossary,
                )
                .await;

            if let Some(ref translated) = zh {
                rolling_context.push(ContextPair {
                    ja: ja_text.clone(),
                    zh: translated.clone(),
                });
            }

            results.push((id.clone(), zh));
        }

        Ok(results)
    }

    async fn summarize_scene_context(
        &self,
        recent_pairs: &[ContextPair],
        existing_memo: Option<&str>,
    ) -> AvResult<Option<String>> {
        if recent_pairs.is_empty() {
            return Ok(existing_memo.map(str::to_string));
        }

        let Some(port) = self.active_server_port().await else {
            return Ok(existing_memo.map(str::to_string));
        };

        let messages = build_scene_memo_messages(recent_pairs, existing_memo);
        match self
            .run_server_chat_completion(port, &messages, 80, 0.1)
            .await
        {
            Ok(raw) => match sanitize_scene_memo(&raw) {
                Some(memo) => {
                    debug!(memo = %memo, "Updated rolling scene/character memo");
                    Ok(Some(memo))
                }
                None => {
                    debug!(
                        "Scene memo output empty or invalid after sanitization; keeping existing memo"
                    );
                    Ok(existing_memo.map(str::to_string))
                }
            },
            Err(err) => {
                warn!(
                    error = %err,
                    "Failed updating rolling scene memo; keeping existing memo"
                );
                Ok(existing_memo.map(str::to_string))
            }
        }
    }
}

fn allocate_free_local_port() -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

/// Deterministic offline JA -> ZH mock translator for tests and model-free demo mode.
pub struct MockTranslatorEngine {
    loaded_model: RwLock<Option<PathBuf>>,
    dictionary: HashMap<&'static str, &'static str>,
}

impl MockTranslatorEngine {
    pub fn new() -> Self {
        let mut dictionary = HashMap::new();
        dictionary.insert("ねえ、今日は本当にありがとう。", "喂，今天真的太谢谢你了。");
        dictionary.insert("また明日も会えるよね？", "明天我们还能再见面吧？");
        dictionary.insert(
            "ちょっと待って、そんなこと急に言われても困るよ。",
            "等一下，你突然这么说我也很为难啊。",
        );
        dictionary.insert(
            "でも、君の気持ちはちゃんと伝わった。",
            "不过，你的心意我已经完全收到了。",
        );
        dictionary.insert(
            "雨が降ってきたね、傘を持ってきてよかった。",
            "下雨了呢，幸好带了伞。",
        );
        dictionary.insert(
            "もう少しだけここにいてもいい？",
            "我可以再在这里多待一会儿吗？",
        );
        dictionary.insert("おはようございます。", "早上好。");
        dictionary.insert("こんにちは。", "你好。");
        dictionary.insert("ありがとう。", "谢谢。");
        dictionary.insert("ごめんなさい。", "对不起。");
        dictionary.insert("ご視聴ありがとうございました", "感谢您的观看");

        Self {
            loaded_model: RwLock::new(None),
            dictionary,
        }
    }

    fn translate_one(
        &self,
        ja_text: &str,
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> String {
        let trimmed = ja_text.trim();
        let mut out = if let Some(&mapped) = self.dictionary.get(trimmed) {
            mapped.to_string()
        } else {
            let mut text = trimmed.to_string();
            let mut replaced = false;
            for (ja_term, zh_term) in glossary {
                if !ja_term.is_empty() && text.contains(ja_term.as_str()) {
                    text = text.replace(ja_term.as_str(), zh_term.as_str());
                    replaced = true;
                }
            }
            if replaced {
                format!("（译）{}", text)
            } else {
                format!("【离线译文】{}", trimmed)
            }
        };

        // Apply glossary replacements even on dictionary hits when explicit terms exist.
        for (ja_term, zh_term) in glossary {
            if !ja_term.is_empty() && out.contains(ja_term.as_str()) {
                out = out.replace(ja_term.as_str(), zh_term.as_str());
            }
        }

        match style {
            TranslationStyle::NaturalColloquial => out,
            TranslationStyle::Literal => out,
            TranslationStyle::Concise => out.trim_end_matches('。').to_string(),
        }
    }
}

impl Default for MockTranslatorEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl TranslatorEngine for MockTranslatorEngine {
    async fn load_model(&self, model_path: &Path) -> AvResult<()> {
        *self.loaded_model.write().await = Some(model_path.to_path_buf());
        Ok(())
    }

    async fn unload_model(&self) -> AvResult<()> {
        *self.loaded_model.write().await = None;
        Ok(())
    }

    async fn translate_batch(
        &self,
        lines: &[(String, String)],
        _context: &[ContextPair],
        style: TranslationStyle,
        glossary: &[(String, String)],
    ) -> AvResult<Vec<(String, Option<String>)>> {
        let results = lines
            .iter()
            .map(|(id, ja)| (id.clone(), Some(self.translate_one(ja, style, glossary))))
            .collect();
        Ok(results)
    }
}
