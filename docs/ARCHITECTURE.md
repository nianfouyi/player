# AV Player 技术架构与接口设计文档（v2.0）

> **技术栈**：**Flutter (Dart + `media_kit`)** + **Rust (`flutter_rust_bridge` + Tokio + FFmpeg + ONNX + whisper.cpp + llama.cpp)**  
> **配套产品文档**：见 [PRD.md](./PRD.md)

---

## 一、 总体分层架构

```text
+-------------------------------------------------------------------+
|  apps/desktop (Flutter Desktop / Dart)                            |
|  - media_kit (libmpv GPU 零拷贝 Texture 硬解播放与字幕渲染)          |
|  - 悬浮播控条 + 3px 字幕覆盖率状态轨 + AI 胶囊 + 双语字幕侧边栏       |
|  - 首次硬件体检引导 + 离线模型下载管家                               |
+-------------------------------------------------------------------+
                  ↕ flutter_rust_bridge v2 (FFI + Stream)
+-------------------------------------------------------------------+
|  crates/rust-bridge (Rust API 门面与流式事件推送)                   |
+-------------------------------------------------------------------+
|  crates/scheduler                                                 |
|  - Seek-First 三级优先级队列 (P0即时 / P1前瞻 / P2全片)             |
|  - 800ms Seek 防抖抢占 + CancellationToken                         |
|  - 文件指纹 (Size + Head64K + Tail64K) + SQLite 断点续算缓存        |
|  - 内存水位监控 (Parallel 并行模式 vs TimeSliced 分时接力模式)       |
+-------------------------------------------------------------------+
|  crates/audio-pipeline      |  crates/subtitle-sanitizer          |
|  - FFmpeg 16kHz PCM 切片    |  - WhisperJAV 日语幻觉黑名单清洗      |
|  - Silero VAD 人声夹紧      |  - 连续拟声词/复读折叠                |
|  - 重叠窗口边界去重          |  - 异常时长收敛 & SRT/ASS 序列化     |
+-------------------------------------------------------------------+
|  crates/ai-engine (支持 Trait 进程内调用 & av-ai-worker 独立子进程)  |
|  - 日语 ASR：whisper.cpp (Kotoba-Whisper / Large-v3-turbo)        |
|    防御性解码参数：language=ja, condition_on_prev=false, 阈值门控    |
|  - 日中翻译：llama.cpp (SakuraLLM / Qwen2.5 GGUF)                  |
|    滑动上下文窗口 (前5句) + 编号锚定校验 + 单句失败自动重试          |
+-------------------------------------------------------------------+
|  crates/model-manager                                             |
|  - 硬件探测 (Apple Silicon / VRAM / RAM / CPU) 与三档模型自动推荐    |
|  - 模型注册表 + 国内镜像 (HF-Mirror / ModelScope) 断点续传 + SHA256  |
+-------------------------------------------------------------------+
```

---

## 二、 核心数据契约（`crates/core-types`）

所有模块均面向 `core-types` 定义的不可变领域结构编程：

1. **`MediaFingerprint`**：基于文件大小 + 头部 64KB + 尾部 64KB 的 BLAKE3/SHA256 哈希，确保视频改名或移动后字幕缓存依然秒命中。
2. **`PipelineConfig`**：
   - `preset`: `Fast | Balanced | Fidelity`
   - `sensitivity`: `Conservative | Standard | Aggressive`
   - `fold_non_verbal`: `bool`（折叠纯拟声/叹词）
   - `translation_style`: `NaturalColloquial | Literal | Concise`
   - `bilingual_layout`: `ZhOnly | ZhTopJaBottom | JaTopZhBottom | JaOnly`
   - `subtitle_offset_ms`: `i64`
   - `auto_export_srt`: `bool`
3. **`SubtitleSegment`**：
   - `id`, `chunk_index`, `start_ms`, `end_ms`
   - `ja_text`: 日语原文（清洗后）
   - `zh_text`: 中文译文（`Option<String>`，翻译中或降级时保留原文）
   - `avg_logprob`, `no_speech_prob`: 置信度元数据（供 UI 标黄低置信度句）
   - `status`: `Transcribed | Translated | Edited | FallbackRaw`
4. **`CoverageMap`**：将全片按 `chunk_duration_ms`（默认 45,000ms）切分后的状态数组（`Pending | Processing | Ready | NoSpeech | Failed`），直接驱动 Flutter 3px 状态轨渲染。
5. **`WorkerRequest` / `WorkerResponse`**：独立 `av-ai-worker` 子进程的换行分隔 JSON-RPC 协议，支持 `LoadAsr` / `UnloadAsr` / `Transcribe` / `LoadLlm` / `UnloadLlm` / `TranslateBatch` / `HealthCheck` / `Shutdown`。

---

## 三、 Seek-First 调度与内存协同规则

1. **切片划分**：视频打开后获取总时长 `duration_ms`，按 `45s` 生成逻辑切片索引表；音频抽离时前后各延展 `1.5s` 重叠窗并在静音点拼接去重。
2. **调度优先级**：
   - `P0`：覆盖 `[T - 5s, T + 90s]` 的切片（立即执行）。
   - `P1`：覆盖 `[T + 90s, T + 8min]` 的切片。
   - `P2`：剩余未处理切片按时间顺序补全。
3. **防抖抢占**：播放器上报 `on_seek(pos_ms)` 时，如果目标切片非 `Ready`，启动 `800ms` 定时器；期间若有新 Seek 则重置定时器；到期后若当前正在跑 `P1`/`P2` 任务，触发 `CancellationToken` 中断当前低优任务并优先执行新 `P0`。
4. **内存协同策略**：
   - `MemoryMode::Parallel`（≥16GB 统一内存或 ≥12GB VRAM）：ASR 与 LLM Worker 同时常驻。
   - `MemoryMode::TimeSliced`（8GB 内存或 ≤8GB VRAM）：ASR Worker 跑完当前 P0 窗口后卸载模型/退出释放显存，再拉起 LLM Worker 翻译上屏。

---

## 四、 编译与运行指南

### 1. Rust 核心检查与单元测试
```bash
# 默认模式检查与测试（零重型 C++ 依赖即可验证核心流水线）
cargo check --workspace
cargo test --workspace

# 启用本地硬件加速引擎（需本机具备 CMake / Metal 或 CUDA 工具链）
cargo build --release --features "av-ai-engine/native-whisper,av-ai-engine/native-llama,av-audio-pipeline/onnx-vad"
```

### 2. 生成 Flutter Rust Bridge 绑定并运行桌面端
```bash
cd apps/desktop
flutter pub get
# 如已安装 flutter_rust_bridge_codegen:
# flutter_rust_bridge_codegen generate
flutter run -d macos   # 或 -d windows
```
