# KotoSub（言幕）— 离线日语→中文 AI 字幕桌面视频播放器

参考 [WhisperJAV](https://github.com/meizhong986/WhisperJAV) 核心抗幻觉设计，采用 **Flutter (Dart + `media_kit` GPU 零拷贝 `libmpv` 纹理) + Rust（核心调度、音频/VAD/清洗、独立本地离线 AI Worker）** 实现的桌面端视频播放器。

> **核心定位**：强聚焦「日语 → 中文」低信噪比 / 非语言发声（喘息、低语、强 BGM）专项优化 + **零配置纯本地离线优先**（免装 Python/Ollama、无审查拒答、拖动即译）。

---

## 设计文档

- **产品规划与业务规则（PRD v1.1）**：[docs/PRD.md](./docs/PRD.md)
- **技术架构与接口契约（v2.0）**：[docs/ARCHITECTURE.md](./docs/ARCHITECTURE.md)

---

## 核心特性（V1.0）

1. **Seek-First 锚点优先调度**
   - 三级优先级队列：`P0` 即时播放区 `[T-5s, T+90s]` > `P1` 前瞻缓冲区 `[T+90s, T+8m]` > `P2` 全片补全区。
   - 拖动进度条（Seek）后防抖 **800ms**，自动抢占取消低优先级任务优先处理当前播放锚点。
   - 进度条上方提供 **3px 字幕就绪状态轨**（灰未处理 / 脉冲蓝处理中 / 亮绿已就绪）。
2. **WhisperJAV 精华四件套（纯 Rust 本地实现）**
   - **VAD 人声夹紧（VAD Clamping）**：过滤静音、背景噪音与纯呼吸声，只向 ASR 喂有效人声段。
   - **防御性日语解码参数**：锁死 `language=ja`、关闭嘈杂音频上下文污染、收紧防复读阈值，并映射为 `保守 / 标准 / 敏锐` 三档灵敏度。
   - **日语字幕清洗器（`SubtitleSanitizer`）**：内置日语高频幻觉黑名单、连续拟声词/复读折叠、异常卡屏时长收敛与重叠去重。
   - **离线滑动上下文日中翻译**：本地 `llama.cpp`（推荐 `SakuraLLM` / `Qwen2.5` GGUF）携带前 5 句上下文批量翻译，严格编号锚定防错行 + 单句自动重试兜底。
3. **独立 Worker 进程隔离 & 双模型内存协同**
   - 独立编译的 `av-ai-worker` 二进制通过 JSON-RPC stdio 通信，推理崩溃不拖垮播放器；
   - 16GB+ 大内存采用 `Parallel` 双模型并行，8GB 紧凑设备采用 `TimeSliced` 分时接力彻底回收显存。
4. **原生级 Flutter 桌面体验**
   - `media_kit`（`libmpv`）全格式硬解 + GPU 零拷贝纹理渲染；
   - 拖拽视频即播、双语排版（仅中/中上日下/日上中下/仅日）、字幕毫秒微调（`[`/`]` ±100ms）、可折叠右侧双语字幕侧边栏（搜索、点字跳转、低置信度标黄、双击编辑、局部重算）、一键导出 `.srt`、无痕模式与一键老板键（Boss Key）。
   - 硬件自动体检引导 + 国内加速镜像（HF-Mirror / ModelScope）断点续传 + 纯断网手动导入离线模型。

---

## 工程目录结构

```text
av_player/
├── Cargo.toml                     # Rust Workspace
├── docs/
│   ├── PRD.md                     # 产品规划与需求规则文档
│   └── ARCHITECTURE.md            # 技术架构与接口设计文档
├── crates/
│   ├── core-types/                # 共享领域模型、配置、Trait 与 Worker JSON-RPC 协议
│   ├── audio-pipeline/            # FFmpeg 16kHz 抽音、RMS 归一化、VAD 人声夹紧 (支持 onnx-vad)
│   ├── subtitle-sanitizer/        # 日语幻觉黑名单、拟声词折叠、时长收敛、SRT/ASS 读写
│   ├── ai-engine/                 # whisper.cpp / llama.cpp 封装、日中提示词、av-ai-worker 二进制
│   ├── model-manager/             # 硬件分档体检、离线模型注册表、镜像断点下载、手动导入
│   ├── scheduler/                 # Seek-First 调度引擎、文件指纹、SQLite 断点缓存
│   └── rust-bridge/               # 面向 Flutter 的 flutter_rust_bridge v2 API 门面
└── apps/
    └── desktop/                   # Flutter 桌面端应用 (media_kit + 极简影院暗色 UI)
```

---

## 快速开始与跨平台构建（macOS / Windows / Linux）

### 1. 编译 Rust 后台服务与运行全仓测试
```bash
cargo test --workspace
cargo build --release -p av-rust-bridge --bin av-backend
```

### 2. 各平台构建 Flutter 桌面端（均已包含原生工程骨架）
```bash
cd apps/desktop
flutter pub get

# macOS (Apple Silicon Metal / VideoToolbox)
flutter build macos --release
cp ../../target/release/av-backend build/macos/Build/Products/Release/av_player_desktop.app/Contents/Resources/

# Windows (NVIDIA CUDA / Vulkan / D3D11VA)
flutter build windows --release
copy ..\..\target\release\av-backend.exe build\windows\x64\runner\Release\

# Linux (NVIDIA CUDA / AMD Vulkan / VAAPI，需先装 libmpv-dev / libgtk-3-dev)
flutter build linux --release
cp ../../target/release/av-backend build/linux/x64/release/bundle/
```

### 3. 零配置打包约定（外部工具自动查找优先级）
`av-backend` 会按以下顺序跨平台自动定位 `ffmpeg`、`ffprobe`、`whisper-cli`、`llama-cli`（Windows 自动补 `.exe` 且开启 `CREATE_NO_WINDOW` 防黑框闪烁）：
1. 环境变量覆写（`FFMPEG_BIN` / `FFPROBE_BIN` / `WHISPER_CLI_BIN` / `LLAMA_CLI_BIN`）
2. 应用内嵌目录（macOS `.app/Contents/Resources/[bin/]`，Windows / Linux 同级或 `bin/` 目录）
3. 系统 `PATH` 与平台常用安装路径（macOS `/opt/homebrew/bin`、Linux `/usr/local/bin`、Windows WinGet/Scoop/Chocolatey）
