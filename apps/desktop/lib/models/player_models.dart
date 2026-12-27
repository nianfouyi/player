import 'package:flutter/foundation.dart';

/// High-level user-facing quality/speed presets mirroring `av-core-types::PresetMode`.
enum PresetMode {
  fast('fast', '极速边看', '极速', '<10s 首屏出字，轻量量化推理'),
  balanced('balanced', '均衡推荐', '均衡', '日语专项 VAD + 局部上下文翻译'),
  fidelity('fidelity', '极致精校', '精校', '高束宽高精度，适合收藏归档');

  const PresetMode(this.wireValue, this.label, this.shortLabel, this.description);

  final String wireValue;
  final String label;
  final String shortLabel;
  final String description;

  static PresetMode fromWire(String? value) {
    return PresetMode.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => PresetMode.balanced,
    );
  }
}

/// Controls VAD clamping and Whisper defensive decoding sensitivity.
enum SensitivityLevel {
  conservative('conservative', '保守', '强抗噪，过滤重背景音与喘息'),
  standard('standard', '标准', '默认平衡人声捕捉与防幻觉'),
  aggressive('aggressive', '敏锐', '捕捉气声低语，内置防崩塌护栏');

  const SensitivityLevel(this.wireValue, this.label, this.description);

  final String wireValue;
  final String label;
  final String description;

  static SensitivityLevel fromWire(String? value) {
    return SensitivityLevel.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => SensitivityLevel.standard,
    );
  }
}

/// Japanese -> Chinese translation tone presets.
enum TranslationStyle {
  naturalColloquial('natural_colloquial', '自然口语', '贴合影视剧与动漫语境'),
  literal('literal', '忠实直译', '保留日语结构与原意细节'),
  concise('concise', '极简短句', '适合快语速高密度对话');

  const TranslationStyle(this.wireValue, this.label, this.description);

  final String wireValue;
  final String label;
  final String description;

  static TranslationStyle fromWire(String? value) {
    return TranslationStyle.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => TranslationStyle.naturalColloquial,
    );
  }
}

/// Subtitle layout rendered over the video stage.
enum BilingualLayout {
  zhOnly('zh_only', '仅中文'),
  zhTopJaBottom('zh_top_ja_bottom', '上中下日'),
  jaTopZhBottom('ja_top_zh_bottom', '上日下中'),
  jaOnly('ja_only', '仅日语');

  const BilingualLayout(this.wireValue, this.label);

  final String wireValue;
  final String label;

  static BilingualLayout fromWire(String? value) {
    return BilingualLayout.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => BilingualLayout.zhTopJaBottom,
    );
  }
}

/// Dual-model (ASR + LLM) memory coordination mode.
enum MemoryMode {
  parallel('parallel', '双模型常驻并行', 'ASR 与本地 LLM 同时驻留内存，零切换延迟'),
  timeSliced('time_sliced', '分时接力省内存', '完成当前窗口识别后卸载 ASR，再拉起翻译防 OOM');

  const MemoryMode(this.wireValue, this.label, this.description);

  final String wireValue;
  final String label;
  final String description;

  static MemoryMode fromWire(String? value) {
    return MemoryMode.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => MemoryMode.parallel,
    );
  }
}

/// Audio denoising / neural vocal separation strategy applied before VAD and ASR.
enum AudioEnhancementMode {
  off('off', '关闭', '仅原始音频与音量均衡'),
  standard('standard', '语音降噪', '抑制底噪与环境声（默认）'),
  vocalSeparation('vocal_separation', '人声分离', 'ONNX 剥离 BGM 与伴奏');

  const AudioEnhancementMode(this.wireValue, this.label, this.description);

  final String wireValue;
  final String label;
  final String description;

  static AudioEnhancementMode fromWire(String? raw) {
    return AudioEnhancementMode.values.firstWhere(
      (e) => e.wireValue == raw,
      orElse: () => AudioEnhancementMode.standard,
    );
  }
}

/// Processing status of a logical time chunk in the Seek-First scheduler.
enum CoverageState {
  pending('pending', '待识别'),
  processing('processing', '识别翻译中'),
  ready('ready', '字幕就绪'),
  noSpeech('no_speech', '纯背景/无人声'),
  failed('failed', '处理失败');

  const CoverageState(this.wireValue, this.label);

  final String wireValue;
  final String label;

  bool get isCompleted =>
      this == CoverageState.ready || this == CoverageState.noSpeech;

  static CoverageState fromWire(String? value) {
    return CoverageState.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => CoverageState.pending,
    );
  }
}

/// Lifecycle state of an individual subtitle cue.
enum SubtitleStatus {
  transcribed('transcribed', '仅识别'),
  translated('translated', '双语就绪'),
  edited('edited', '已手修'),
  fallbackRaw('fallback_raw', '原文兜底');

  const SubtitleStatus(this.wireValue, this.label);

  final String wireValue;
  final String label;

  static SubtitleStatus fromWire(String? value) {
    return SubtitleStatus.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => SubtitleStatus.transcribed,
    );
  }
}

/// Detected hardware performance tier for zero-config model bundle matching.
enum HardwareTier {
  enthusiast('enthusiast', '发烧旗舰', '≥24GB 统一内存或 ≥16GB 显存'),
  standard('standard', '主流标准', '≥16GB 内存 / 8-12GB 显存'),
  compact('compact', '轻量紧凑', '8GB 内存 / 6-8GB 显存'),
  cpuFallback('cpu_fallback', 'CPU 兼容', '纯 CPU 量化推理模式');

  const HardwareTier(this.wireValue, this.label, this.description);

  final String wireValue;
  final String label;
  final String description;

  static HardwareTier fromWire(String? value) {
    return HardwareTier.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => HardwareTier.standard,
    );
  }
}

/// Hardware compute acceleration backend.
enum GpuBackend {
  appleMetal('apple_metal', 'Apple Metal'),
  nvidiaCuda('nvidia_cuda', 'NVIDIA CUDA'),
  vulkan('vulkan', 'Vulkan GPU'),
  cpuOnly('cpu_only', 'CPU Only');

  const GpuBackend(this.wireValue, this.label);

  final String wireValue;
  final String label;

  static GpuBackend fromWire(String? value) {
    return GpuBackend.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => GpuBackend.cpuOnly,
    );
  }
}

/// Category of an offline AI model in the local bundle.
enum ModelKind {
  vad('vad', 'VAD 人声夹紧', 'VAD'),
  asrJapanese('asr_japanese', '日语语音识别', '听写'),
  translatorJaZh('translator_ja_zh', '日中离线翻译', '翻译'),
  audioEnhancement('audio_enhancement', '人声增强', '增强');

  const ModelKind(this.wireValue, this.label, this.shortLabel);

  final String wireValue;
  final String label;
  final String shortLabel;

  static ModelKind fromWire(String? value) {
    return ModelKind.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => ModelKind.asrJapanese,
    );
  }
}

/// Download / installation lifecycle of a local model file.
enum DownloadState {
  notInstalled('not_installed', '未下载'),
  downloading('downloading', '下载中'),
  verifying('verifying', '校验中'),
  installed('installed', '已就绪'),
  failed('failed', '下载失败');

  const DownloadState(this.wireValue, this.label);

  final String wireValue;
  final String label;

  static DownloadState fromWire(String? value) {
    return DownloadState.values.firstWhere(
      (e) => e.wireValue == value,
      orElse: () => DownloadState.notInstalled,
    );
  }
}

/// Glossary pair mapping Japanese terms/names to preferred Chinese translations.
@immutable
class GlossaryEntry {
  const GlossaryEntry({required this.ja, required this.zh});

  final String ja;
  final String zh;

  GlossaryEntry copyWith({String? ja, String? zh}) {
    return GlossaryEntry(ja: ja ?? this.ja, zh: zh ?? this.zh);
  }

  factory GlossaryEntry.fromJson(dynamic json) {
    if (json is List && json.length >= 2) {
      return GlossaryEntry(
        ja: json[0].toString(),
        zh: json[1].toString(),
      );
    }
    if (json is Map<String, dynamic>) {
      return GlossaryEntry(
        ja: (json['ja'] ?? '').toString(),
        zh: (json['zh'] ?? '').toString(),
      );
    }
    return const GlossaryEntry(ja: '', zh: '');
  }

  List<String> toJson() => [ja, zh];

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GlossaryEntry && ja == other.ja && zh == other.zh;

  @override
  int get hashCode => Object.hash(ja, zh);
}

/// Full runtime pipeline configuration mirroring `av-core-types::PipelineConfig`.
@immutable
class PipelineConfig {
  const PipelineConfig({
    this.enabled = true,
    this.preset = PresetMode.balanced,
    this.sensitivity = SensitivityLevel.standard,
    this.foldNonVerbal = true,
    this.translationStyle = TranslationStyle.naturalColloquial,
    this.bilingualLayout = BilingualLayout.zhTopJaBottom,
    this.subtitleOffsetMs = 0,
    this.autoExportSrt = true,
    this.incognitoMode = false,
    this.chunkDurationMs = 18000,
    this.chunkOverlapMs = 1000,
    this.seekDebounceMs = 800,
    this.memoryMode = MemoryMode.parallel,
    this.audioEnhancement = AudioEnhancementMode.standard,
    this.selectedAsrModelId,
    this.selectedLlmModelId,
    this.customGlossary = const [],
  });

  final bool enabled;
  final PresetMode preset;
  final SensitivityLevel sensitivity;
  final bool foldNonVerbal;
  final TranslationStyle translationStyle;
  final BilingualLayout bilingualLayout;
  final int subtitleOffsetMs;
  final bool autoExportSrt;
  final bool incognitoMode;
  final int chunkDurationMs;
  final int chunkOverlapMs;
  final int seekDebounceMs;
  final MemoryMode memoryMode;
  final AudioEnhancementMode audioEnhancement;
  final String? selectedAsrModelId;
  final String? selectedLlmModelId;
  final List<GlossaryEntry> customGlossary;

  PipelineConfig copyWith({
    bool? enabled,
    PresetMode? preset,
    SensitivityLevel? sensitivity,
    bool? foldNonVerbal,
    TranslationStyle? translationStyle,
    BilingualLayout? bilingualLayout,
    int? subtitleOffsetMs,
    bool? autoExportSrt,
    bool? incognitoMode,
    int? chunkDurationMs,
    int? chunkOverlapMs,
    int? seekDebounceMs,
    MemoryMode? memoryMode,
    AudioEnhancementMode? audioEnhancement,
    String? selectedAsrModelId,
    bool clearSelectedAsrModelId = false,
    String? selectedLlmModelId,
    bool clearSelectedLlmModelId = false,
    List<GlossaryEntry>? customGlossary,
  }) {
    return PipelineConfig(
      enabled: enabled ?? this.enabled,
      preset: preset ?? this.preset,
      sensitivity: sensitivity ?? this.sensitivity,
      foldNonVerbal: foldNonVerbal ?? this.foldNonVerbal,
      translationStyle: translationStyle ?? this.translationStyle,
      bilingualLayout: bilingualLayout ?? this.bilingualLayout,
      subtitleOffsetMs: subtitleOffsetMs ?? this.subtitleOffsetMs,
      autoExportSrt: autoExportSrt ?? this.autoExportSrt,
      incognitoMode: incognitoMode ?? this.incognitoMode,
      chunkDurationMs: chunkDurationMs ?? this.chunkDurationMs,
      chunkOverlapMs: chunkOverlapMs ?? this.chunkOverlapMs,
      seekDebounceMs: seekDebounceMs ?? this.seekDebounceMs,
      memoryMode: memoryMode ?? this.memoryMode,
      audioEnhancement: audioEnhancement ?? this.audioEnhancement,
      selectedAsrModelId: clearSelectedAsrModelId
          ? null
          : (selectedAsrModelId ?? this.selectedAsrModelId),
      selectedLlmModelId: clearSelectedLlmModelId
          ? null
          : (selectedLlmModelId ?? this.selectedLlmModelId),
      customGlossary: customGlossary ?? this.customGlossary,
    );
  }

  factory PipelineConfig.fromJson(Map<String, dynamic> json) {
    final rawGlossary = json['custom_glossary'] as List<dynamic>? ?? const [];
    return PipelineConfig(
      enabled: json['enabled'] as bool? ?? true,
      preset: PresetMode.fromWire(json['preset'] as String?),
      sensitivity: SensitivityLevel.fromWire(json['sensitivity'] as String?),
      foldNonVerbal: json['fold_non_verbal'] as bool? ?? true,
      translationStyle:
          TranslationStyle.fromWire(json['translation_style'] as String?),
      bilingualLayout:
          BilingualLayout.fromWire(json['bilingual_layout'] as String?),
      subtitleOffsetMs: (json['subtitle_offset_ms'] as num?)?.toInt() ?? 0,
      autoExportSrt: json['auto_export_srt'] as bool? ?? true,
      incognitoMode: json['incognito_mode'] as bool? ?? false,
      chunkDurationMs: (json['chunk_duration_ms'] as num?)?.toInt() ?? 18000,
      chunkOverlapMs: (json['chunk_overlap_ms'] as num?)?.toInt() ?? 1000,
      seekDebounceMs: (json['seek_debounce_ms'] as num?)?.toInt() ?? 800,
      memoryMode: MemoryMode.fromWire(json['memory_mode'] as String?),
      audioEnhancement:
          AudioEnhancementMode.fromWire(json['audio_enhancement'] as String?),
      selectedAsrModelId: json['selected_asr_model_id'] as String?,
      selectedLlmModelId: json['selected_llm_model_id'] as String?,
      customGlossary: rawGlossary.map(GlossaryEntry.fromJson).toList(),
    );
  }

  Map<String, dynamic> toJson() => {
        'enabled': enabled,
        'preset': preset.wireValue,
        'sensitivity': sensitivity.wireValue,
        'fold_non_verbal': foldNonVerbal,
        'translation_style': translationStyle.wireValue,
        'bilingual_layout': bilingualLayout.wireValue,
        'subtitle_offset_ms': subtitleOffsetMs,
        'auto_export_srt': autoExportSrt,
        'incognito_mode': incognitoMode,
        'chunk_duration_ms': chunkDurationMs,
        'chunk_overlap_ms': chunkOverlapMs,
        'seek_debounce_ms': seekDebounceMs,
        'memory_mode': memoryMode.wireValue,
        'audio_enhancement': audioEnhancement.wireValue,
        'selected_asr_model_id': selectedAsrModelId,
        'selected_llm_model_id': selectedLlmModelId,
        'custom_glossary': customGlossary.map((e) => e.toJson()).toList(),
      };
}

/// Canonical bilingual subtitle cue mirroring `av-core-types::SubtitleSegment`.
@immutable
class SubtitleSegment {
  const SubtitleSegment({
    required this.id,
    required this.chunkIndex,
    required this.startMs,
    required this.endMs,
    required this.jaText,
    this.zhText,
    required this.avgLogprob,
    required this.noSpeechProb,
    required this.status,
  });

  final String id;
  final int chunkIndex;
  final int startMs;
  final int endMs;
  final String jaText;
  final String? zhText;
  final double avgLogprob;
  final double noSpeechProb;
  final SubtitleStatus status;

  /// Matches `SubtitleSegment::is_low_confidence` in Rust core-types.
  bool get isLowConfidence => avgLogprob < -0.75 || noSpeechProb > 0.55;

  /// Sanitized Chinese text with any stray LLM control tokens or leaked `日：`/`中：`
  /// role prefixes stripped, or `null` if empty.
  String? get displayZhText {
    final raw = zhText;
    if (raw == null) return null;
    final cleaned = sanitizeZhSubtitleDisplayText(raw);
    return cleaned.isEmpty ? null : cleaned;
  }

  /// Sanitized Japanese text with any stray control tokens stripped.
  String get displayJaText => sanitizeSubtitleDisplayText(jaText);

  bool get hasTranslation => displayZhText != null;

  /// Whether this segment produces at least one visible line under [layout].
  bool isRenderableFor(BilingualLayout layout) {
    return switch (layout) {
      BilingualLayout.zhOnly => hasTranslation,
      BilingualLayout.jaOnly => displayJaText.isNotEmpty,
      BilingualLayout.zhTopJaBottom ||
      BilingualLayout.jaTopZhBottom =>
        hasTranslation || displayJaText.isNotEmpty,
    };
  }

  SubtitleSegment copyWith({
    String? id,
    int? chunkIndex,
    int? startMs,
    int? endMs,
    String? jaText,
    String? zhText,
    bool clearZhText = false,
    double? avgLogprob,
    double? noSpeechProb,
    SubtitleStatus? status,
  }) {
    return SubtitleSegment(
      id: id ?? this.id,
      chunkIndex: chunkIndex ?? this.chunkIndex,
      startMs: startMs ?? this.startMs,
      endMs: endMs ?? this.endMs,
      jaText: jaText ?? this.jaText,
      zhText: clearZhText ? null : (zhText ?? this.zhText),
      avgLogprob: avgLogprob ?? this.avgLogprob,
      noSpeechProb: noSpeechProb ?? this.noSpeechProb,
      status: status ?? this.status,
    );
  }

  factory SubtitleSegment.fromJson(Map<String, dynamic> json) {
    return SubtitleSegment(
      id: json['id'] as String? ?? '',
      chunkIndex: (json['chunk_index'] as num?)?.toInt() ?? 0,
      startMs: (json['start_ms'] as num?)?.toInt() ?? 0,
      endMs: (json['end_ms'] as num?)?.toInt() ?? 0,
      jaText: json['ja_text'] as String? ?? '',
      zhText: json['zh_text'] as String?,
      avgLogprob: (json['avg_logprob'] as num?)?.toDouble() ?? -0.25,
      noSpeechProb: (json['no_speech_prob'] as num?)?.toDouble() ?? 0.05,
      status: SubtitleStatus.fromWire(json['status'] as String?),
    );
  }

  Map<String, dynamic> toJson() => {
        'id': id,
        'chunk_index': chunkIndex,
        'start_ms': startMs,
        'end_ms': endMs,
        'ja_text': jaText,
        'zh_text': zhText,
        'avg_logprob': avgLogprob,
        'no_speech_prob': noSpeechProb,
        'status': status.wireValue,
      };
}

/// Processing coverage of a single Seek-First time slice.
@immutable
class ChunkCoverage {
  const ChunkCoverage({
    required this.chunkIndex,
    required this.startMs,
    required this.endMs,
    required this.state,
  });

  final int chunkIndex;
  final int startMs;
  final int endMs;
  final CoverageState state;

  ChunkCoverage copyWith({
    int? chunkIndex,
    int? startMs,
    int? endMs,
    CoverageState? state,
  }) {
    return ChunkCoverage(
      chunkIndex: chunkIndex ?? this.chunkIndex,
      startMs: startMs ?? this.startMs,
      endMs: endMs ?? this.endMs,
      state: state ?? this.state,
    );
  }

  factory ChunkCoverage.fromJson(Map<String, dynamic> json) {
    return ChunkCoverage(
      chunkIndex: (json['chunk_index'] as num?)?.toInt() ?? 0,
      startMs: (json['start_ms'] as num?)?.toInt() ?? 0,
      endMs: (json['end_ms'] as num?)?.toInt() ?? 0,
      state: CoverageState.fromWire(json['state'] as String?),
    );
  }

  Map<String, dynamic> toJson() => {
        'chunk_index': chunkIndex,
        'start_ms': startMs,
        'end_ms': endMs,
        'state': state.wireValue,
      };
}

/// Full-video chunk readiness map driving the 3px subtitle heat bar.
@immutable
class CoverageMap {
  const CoverageMap({
    required this.durationMs,
    required this.chunkDurationMs,
    required this.chunks,
  });

  final int durationMs;
  final int chunkDurationMs;
  final List<ChunkCoverage> chunks;

  factory CoverageMap.initial(int durationMs, int chunkDurationMs) {
    final step = chunkDurationMs < 5000 ? 5000 : chunkDurationMs;
    final list = <ChunkCoverage>[];
    var idx = 0;
    var start = 0;
    while (start < durationMs) {
      final end = (start + step) > durationMs ? durationMs : (start + step);
      list.add(
        ChunkCoverage(
          chunkIndex: idx,
          startMs: start,
          endMs: end,
          state: CoverageState.pending,
        ),
      );
      idx++;
      start = end;
    }
    return CoverageMap(
      durationMs: durationMs,
      chunkDurationMs: step,
      chunks: list,
    );
  }

  int? chunkIndexForMs(int positionMs) {
    if (chunks.isEmpty) return null;
    final clampedPos = positionMs < 0 ? 0 : positionMs;
    for (final chunk in chunks) {
      if (clampedPos >= chunk.startMs && clampedPos < chunk.endMs) {
        return chunk.chunkIndex;
      }
    }
    if (clampedPos < chunks.first.startMs) {
      return chunks.first.chunkIndex;
    }
    return chunks.last.chunkIndex;
  }

  ChunkCoverage? chunkAtMs(int positionMs) {
    final idx = chunkIndexForMs(positionMs);
    if (idx == null || idx < 0 || idx >= chunks.length) return null;
    return chunks[idx];
  }

  double get completionRatio {
    if (chunks.isEmpty) return 1.0;
    final done = chunks.where((c) => c.state.isCompleted).length;
    return done / chunks.length;
  }

  int get completionPercent => (completionRatio * 100).round().clamp(0, 100);

  bool get hasProcessing =>
      chunks.any((c) => c.state == CoverageState.processing);

  CoverageMap copyWith({
    int? durationMs,
    int? chunkDurationMs,
    List<ChunkCoverage>? chunks,
  }) {
    return CoverageMap(
      durationMs: durationMs ?? this.durationMs,
      chunkDurationMs: chunkDurationMs ?? this.chunkDurationMs,
      chunks: chunks ?? this.chunks,
    );
  }

  factory CoverageMap.fromJson(Map<String, dynamic> json) {
    final rawChunks = json['chunks'] as List<dynamic>? ?? const [];
    return CoverageMap(
      durationMs: (json['duration_ms'] as num?)?.toInt() ?? 0,
      chunkDurationMs: (json['chunk_duration_ms'] as num?)?.toInt() ?? 18000,
      chunks: rawChunks
          .map((e) => ChunkCoverage.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }

  Map<String, dynamic> toJson() => {
        'duration_ms': durationMs,
        'chunk_duration_ms': chunkDurationMs,
        'chunks': chunks.map((e) => e.toJson()).toList(),
      };
}

/// Metadata for an active opened media session.
@immutable
class MediaSessionInfo {
  const MediaSessionInfo({
    required this.sessionId,
    required this.filePath,
    required this.fileName,
    required this.fingerprint,
    required this.durationMs,
    this.existingSubtitlePath,
    this.cachedSegmentCount = 0,
  });

  final String sessionId;
  final String filePath;
  final String fileName;
  final String fingerprint;
  final int durationMs;
  final String? existingSubtitlePath;
  final int cachedSegmentCount;

  MediaSessionInfo copyWith({
    String? sessionId,
    String? filePath,
    String? fileName,
    String? fingerprint,
    int? durationMs,
    String? existingSubtitlePath,
    int? cachedSegmentCount,
  }) {
    return MediaSessionInfo(
      sessionId: sessionId ?? this.sessionId,
      filePath: filePath ?? this.filePath,
      fileName: fileName ?? this.fileName,
      fingerprint: fingerprint ?? this.fingerprint,
      durationMs: durationMs ?? this.durationMs,
      existingSubtitlePath: existingSubtitlePath ?? this.existingSubtitlePath,
      cachedSegmentCount: cachedSegmentCount ?? this.cachedSegmentCount,
    );
  }

  factory MediaSessionInfo.fromJson(Map<String, dynamic> json) {
    final rawFp = json['fingerprint'];
    final fp = rawFp is String ? rawFp : rawFp?.toString() ?? '';
    return MediaSessionInfo(
      sessionId: json['session_id'] as String? ?? '',
      filePath: json['file_path'] as String? ?? '',
      fileName: json['file_name'] as String? ?? '',
      fingerprint: fp,
      durationMs: (json['duration_ms'] as num?)?.toInt() ?? 0,
      existingSubtitlePath: json['existing_subtitle_path'] as String?,
      cachedSegmentCount:
          (json['cached_segment_count'] as num?)?.toInt() ?? 0,
    );
  }

  Map<String, dynamic> toJson() => {
        'session_id': sessionId,
        'file_path': filePath,
        'file_name': fileName,
        'fingerprint': fingerprint,
        'duration_ms': durationMs,
        'existing_subtitle_path': existingSubtitlePath,
        'cached_segment_count': cachedSegmentCount,
      };
}

/// Detected host hardware specification used to match offline model bundles.
@immutable
class HardwareProfile {
  const HardwareProfile({
    required this.os,
    required this.arch,
    required this.cpuCores,
    required this.totalRamMb,
    required this.estimatedVramMb,
    required this.gpuBackend,
    required this.tier,
    required this.recommendedMemoryMode,
    required this.summary,
  });

  final String os;
  final String arch;
  final int cpuCores;
  final int totalRamMb;
  final int estimatedVramMb;
  final GpuBackend gpuBackend;
  final HardwareTier tier;
  final MemoryMode recommendedMemoryMode;
  final String summary;

  String get ramGbLabel => '${(totalRamMb / 1024).round()} GB';
  String get vramGbLabel => estimatedVramMb > 0
      ? '${(estimatedVramMb / 1024).round()} GB'
      : '共享/无独立显存';

  HardwareProfile copyWith({
    String? os,
    String? arch,
    int? cpuCores,
    int? totalRamMb,
    int? estimatedVramMb,
    GpuBackend? gpuBackend,
    HardwareTier? tier,
    MemoryMode? recommendedMemoryMode,
    String? summary,
  }) {
    return HardwareProfile(
      os: os ?? this.os,
      arch: arch ?? this.arch,
      cpuCores: cpuCores ?? this.cpuCores,
      totalRamMb: totalRamMb ?? this.totalRamMb,
      estimatedVramMb: estimatedVramMb ?? this.estimatedVramMb,
      gpuBackend: gpuBackend ?? this.gpuBackend,
      tier: tier ?? this.tier,
      recommendedMemoryMode:
          recommendedMemoryMode ?? this.recommendedMemoryMode,
      summary: summary ?? this.summary,
    );
  }

  factory HardwareProfile.fromJson(Map<String, dynamic> json) {
    return HardwareProfile(
      os: json['os'] as String? ?? 'unknown',
      arch: json['arch'] as String? ?? 'unknown',
      cpuCores: (json['cpu_cores'] as num?)?.toInt() ?? 4,
      totalRamMb: (json['total_ram_mb'] as num?)?.toInt() ?? 16384,
      estimatedVramMb: (json['estimated_vram_mb'] as num?)?.toInt() ?? 8192,
      gpuBackend: GpuBackend.fromWire(json['gpu_backend'] as String?),
      tier: HardwareTier.fromWire(json['tier'] as String?),
      recommendedMemoryMode:
          MemoryMode.fromWire(json['recommended_memory_mode'] as String?),
      summary: json['summary'] as String? ?? '',
    );
  }

  Map<String, dynamic> toJson() => {
        'os': os,
        'arch': arch,
        'cpu_cores': cpuCores,
        'total_ram_mb': totalRamMb,
        'estimated_vram_mb': estimatedVramMb,
        'gpu_backend': gpuBackend.wireValue,
        'tier': tier.wireValue,
        'recommended_memory_mode': recommendedMemoryMode.wireValue,
        'summary': summary,
      };
}

/// Offline AI model registry descriptor.
@immutable
class ModelSpec {
  const ModelSpec({
    required this.id,
    required this.displayName,
    required this.kind,
    required this.tier,
    required this.fileName,
    required this.sizeBytes,
    required this.minRamMb,
    this.sha256,
    this.mirrorUrls = const [],
    required this.description,
  });

  final String id;
  final String displayName;
  final ModelKind kind;
  final HardwareTier tier;
  final String fileName;
  final int sizeBytes;
  final int minRamMb;
  final String? sha256;
  final List<String> mirrorUrls;
  final String description;

  String get formattedSize => formatBytes(sizeBytes);

  ModelSpec copyWith({
    String? id,
    String? displayName,
    ModelKind? kind,
    HardwareTier? tier,
    String? fileName,
    int? sizeBytes,
    int? minRamMb,
    String? sha256,
    List<String>? mirrorUrls,
    String? description,
  }) {
    return ModelSpec(
      id: id ?? this.id,
      displayName: displayName ?? this.displayName,
      kind: kind ?? this.kind,
      tier: tier ?? this.tier,
      fileName: fileName ?? this.fileName,
      sizeBytes: sizeBytes ?? this.sizeBytes,
      minRamMb: minRamMb ?? this.minRamMb,
      sha256: sha256 ?? this.sha256,
      mirrorUrls: mirrorUrls ?? this.mirrorUrls,
      description: description ?? this.description,
    );
  }

  factory ModelSpec.fromJson(Map<String, dynamic> json) {
    final mirrors = (json['mirror_urls'] as List<dynamic>? ?? const [])
        .map((e) => e.toString())
        .toList();
    return ModelSpec(
      id: json['id'] as String? ?? '',
      displayName: json['display_name'] as String? ?? '',
      kind: ModelKind.fromWire(json['kind'] as String?),
      tier: HardwareTier.fromWire(json['tier'] as String?),
      fileName: json['file_name'] as String? ?? '',
      sizeBytes: (json['size_bytes'] as num?)?.toInt() ?? 0,
      minRamMb: (json['min_ram_mb'] as num?)?.toInt() ?? 4096,
      sha256: json['sha256'] as String?,
      mirrorUrls: mirrors,
      description: json['description'] as String? ?? '',
    );
  }

  Map<String, dynamic> toJson() => {
        'id': id,
        'display_name': displayName,
        'kind': kind.wireValue,
        'tier': tier.wireValue,
        'file_name': fileName,
        'size_bytes': sizeBytes,
        'min_ram_mb': minRamMb,
        'sha256': sha256,
        'mirror_urls': mirrorUrls,
        'description': description,
      };
}

/// Real-time download and verification progress for an offline model.
@immutable
class DownloadProgress {
  const DownloadProgress({
    required this.modelId,
    required this.state,
    this.downloadedBytes = 0,
    this.totalBytes = 0,
    this.speedBytesPerSec = 0,
    this.activeMirror,
    this.errorMessage,
  });

  final String modelId;
  final DownloadState state;
  final int downloadedBytes;
  final int totalBytes;
  final int speedBytesPerSec;
  final String? activeMirror;
  final String? errorMessage;

  double get fraction {
    if (state == DownloadState.installed) return 1.0;
    if (totalBytes <= 0) return 0.0;
    return (downloadedBytes / totalBytes).clamp(0.0, 1.0);
  }

  String get formattedSpeed {
    if (speedBytesPerSec <= 0) return '';
    return '${formatBytes(speedBytesPerSec)}/s';
  }

  DownloadProgress copyWith({
    String? modelId,
    DownloadState? state,
    int? downloadedBytes,
    int? totalBytes,
    int? speedBytesPerSec,
    String? activeMirror,
    String? errorMessage,
  }) {
    return DownloadProgress(
      modelId: modelId ?? this.modelId,
      state: state ?? this.state,
      downloadedBytes: downloadedBytes ?? this.downloadedBytes,
      totalBytes: totalBytes ?? this.totalBytes,
      speedBytesPerSec: speedBytesPerSec ?? this.speedBytesPerSec,
      activeMirror: activeMirror ?? this.activeMirror,
      errorMessage: errorMessage ?? this.errorMessage,
    );
  }

  factory DownloadProgress.fromJson(Map<String, dynamic> json) {
    return DownloadProgress(
      modelId: json['model_id'] as String? ?? '',
      state: DownloadState.fromWire(json['state'] as String?),
      downloadedBytes: (json['downloaded_bytes'] as num?)?.toInt() ?? 0,
      totalBytes: (json['total_bytes'] as num?)?.toInt() ?? 0,
      speedBytesPerSec: (json['speed_bytes_per_sec'] as num?)?.toInt() ?? 0,
      activeMirror: json['active_mirror'] as String?,
      errorMessage: json['error_message'] as String?,
    );
  }

  Map<String, dynamic> toJson() => {
        'model_id': modelId,
        'state': state.wireValue,
        'downloaded_bytes': downloadedBytes,
        'total_bytes': totalBytes,
        'speed_bytes_per_sec': speedBytesPerSec,
        'active_mirror': activeMirror,
        'error_message': errorMessage,
      };
}

/// Real-time events pushed from the Rust Seek-First scheduler to the Flutter UI.
@immutable
sealed class SchedulerEvent {
  const SchedulerEvent({required this.sessionId});

  final String sessionId;

  factory SchedulerEvent.fromJson(Map<String, dynamic> json) {
    final kind = json['kind'] as String? ?? '';
    final sessionId = json['session_id'] as String? ?? '';
    switch (kind) {
      case 'coverage_updated':
        return CoverageUpdatedEvent(
          sessionId: sessionId,
          coverage: CoverageMap.fromJson(
            json['coverage'] as Map<String, dynamic>,
          ),
        );
      case 'segments_ready':
        final rawSegments = json['segments'] as List<dynamic>? ?? const [];
        return SegmentsReadyEvent(
          sessionId: sessionId,
          chunkIndex: (json['chunk_index'] as num?)?.toInt() ?? 0,
          segments: rawSegments
              .map((e) => SubtitleSegment.fromJson(e as Map<String, dynamic>))
              .toList(),
        );
      case 'auto_exported':
        return AutoExportedEvent(
          sessionId: sessionId,
          srtPath: json['srt_path'] as String? ?? '',
        );
      case 'status_message':
      default:
        return StatusMessageEvent(
          sessionId: sessionId,
          level: json['level'] as String? ?? 'info',
          message: json['message'] as String? ?? '',
        );
    }
  }

  Map<String, dynamic> toJson();
}

@immutable
final class CoverageUpdatedEvent extends SchedulerEvent {
  const CoverageUpdatedEvent({
    required super.sessionId,
    required this.coverage,
  });

  final CoverageMap coverage;

  @override
  Map<String, dynamic> toJson() => {
        'kind': 'coverage_updated',
        'session_id': sessionId,
        'coverage': coverage.toJson(),
      };
}

@immutable
final class SegmentsReadyEvent extends SchedulerEvent {
  const SegmentsReadyEvent({
    required super.sessionId,
    required this.chunkIndex,
    required this.segments,
  });

  final int chunkIndex;
  final List<SubtitleSegment> segments;

  @override
  Map<String, dynamic> toJson() => {
        'kind': 'segments_ready',
        'session_id': sessionId,
        'chunk_index': chunkIndex,
        'segments': segments.map((e) => e.toJson()).toList(),
      };
}

@immutable
final class StatusMessageEvent extends SchedulerEvent {
  const StatusMessageEvent({
    required super.sessionId,
    required this.level,
    required this.message,
  });

  final String level;
  final String message;

  @override
  Map<String, dynamic> toJson() => {
        'kind': 'status_message',
        'session_id': sessionId,
        'level': level,
        'message': message,
      };
}

@immutable
final class AutoExportedEvent extends SchedulerEvent {
  const AutoExportedEvent({
    required super.sessionId,
    required this.srtPath,
  });

  final String srtPath;

  @override
  Map<String, dynamic> toJson() => {
        'kind': 'auto_exported',
        'session_id': sessionId,
        'srt_path': srtPath,
      };
}

/// Formats byte sizes into concise human-readable strings (e.g. `4.6 GB`, `580 MB`).
String formatBytes(int bytes) {
  if (bytes <= 0) return '0 B';
  const kb = 1024.0;
  const mb = kb * 1024.0;
  const gb = mb * 1024.0;
  if (bytes >= gb) {
    return '${(bytes / gb).toStringAsFixed(2)} GB';
  }
  if (bytes >= mb) {
    return '${(bytes / mb).toStringAsFixed(1)} MB';
  }
  if (bytes >= kb) {
    return '${(bytes / kb).toStringAsFixed(0)} KB';
  }
  return '$bytes B';
}

/// Formats a millisecond timestamp as `MM:SS` or `HH:MM:SS`.
String formatTimestampMs(int ms) {
  final safeMs = ms < 0 ? 0 : ms;
  final totalSeconds = safeMs ~/ 1000;
  final hours = totalSeconds ~/ 3600;
  final minutes = (totalSeconds % 3600) ~/ 60;
  final seconds = totalSeconds % 60;
  final mm = minutes.toString().padLeft(2, '0');
  final ss = seconds.toString().padLeft(2, '0');
  if (hours > 0) {
    final hh = hours.toString().padLeft(2, '0');
    return '$hh:$mm:$ss';
  }
  return '$mm:$ss';
}

final RegExp _strayLlmControlTokenPattern = RegExp(
  r'\[end of text\]|<\|endoftext\|>|<\|im_end\|>',
  caseSensitive: false,
);

/// Strips stray LLM end-of-text tokens that may appear in cached subtitle text.
String sanitizeSubtitleDisplayText(String raw) {
  return raw.replaceAll(_strayLlmControlTokenPattern, '').trim();
}

final RegExp _leadingTranslationLabelPattern = RegExp(
  r'^(?:(?:译文|翻译|中文|中|日文|日语|日|原文|台词|Translation|Chinese|ZH|JA)\s*[:：]\s*)+',
  caseSensitive: false,
);

String sanitizeZhSubtitleDisplayText(String raw) {
  var cleaned = sanitizeSubtitleDisplayText(raw);
  if (cleaned.startsWith('日：') ||
      cleaned.startsWith('日:') ||
      cleaned.startsWith('日文：') ||
      cleaned.startsWith('原文：')) {
    for (final marker in const ['中：', '中:', '译文：', '译文:', '中文：', '中文:']) {
      final idx = cleaned.lastIndexOf(marker);
      if (idx != -1) {
        final tail = cleaned.substring(idx + marker.length).trim();
        if (tail.isNotEmpty) {
          cleaned = tail;
          break;
        }
      }
    }
  }
  return cleaned.replaceFirst(_leadingTranslationLabelPattern, '').trim();
}

/// Persistent recent-video history entry stored in `recent_videos.json`.
@immutable
class RecentVideoEntry {
  const RecentVideoEntry({
    required this.filePath,
    required this.fileName,
    required this.durationMs,
    required this.lastPositionMs,
    required this.openedAtMs,
  });

  final String filePath;
  final String fileName;
  final int durationMs;
  final int lastPositionMs;
  final int openedAtMs;

  double get progressRatio {
    if (durationMs <= 0 || lastPositionMs <= 0) return 0.0;
    return (lastPositionMs / durationMs).clamp(0.0, 1.0);
  }

  String get progressLabel {
    if (durationMs <= 0) {
      return lastPositionMs > 0 ? formatTimestampMs(lastPositionMs) : '未开始';
    }
    return '${formatTimestampMs(lastPositionMs)} / ${formatTimestampMs(durationMs)}';
  }

  String get relativeTimeLabel {
    final nowMs = DateTime.now().millisecondsSinceEpoch;
    final diffSec = (nowMs - openedAtMs) ~/ 1000;
    if (diffSec < 60) return '刚刚';
    final diffMin = diffSec ~/ 60;
    if (diffMin < 60) return '$diffMin 分钟前';
    final diffHour = diffMin ~/ 60;
    if (diffHour < 24) return '$diffHour 小时前';
    final diffDay = diffHour ~/ 24;
    if (diffDay == 1) return '昨天';
    if (diffDay < 7) return '$diffDay 天前';
    final dt = DateTime.fromMillisecondsSinceEpoch(openedAtMs);
    final m = dt.month.toString().padLeft(2, '0');
    final d = dt.day.toString().padLeft(2, '0');
    return '$m-$d';
  }

  String get parentFolderName {
    final normalized = filePath.replaceAll('\\', '/');
    final parts = normalized.split('/').where((s) => s.isNotEmpty).toList();
    if (parts.length < 2) return '';
    return parts[parts.length - 2];
  }

  RecentVideoEntry copyWith({
    String? filePath,
    String? fileName,
    int? durationMs,
    int? lastPositionMs,
    int? openedAtMs,
  }) {
    return RecentVideoEntry(
      filePath: filePath ?? this.filePath,
      fileName: fileName ?? this.fileName,
      durationMs: durationMs ?? this.durationMs,
      lastPositionMs: lastPositionMs ?? this.lastPositionMs,
      openedAtMs: openedAtMs ?? this.openedAtMs,
    );
  }

  Map<String, dynamic> toJson() => {
        'file_path': filePath,
        'file_name': fileName,
        'duration_ms': durationMs,
        'last_position_ms': lastPositionMs,
        'opened_at_ms': openedAtMs,
      };

  static RecentVideoEntry? fromJson(dynamic raw) {
    if (raw is! Map) return null;
    final map = Map<String, dynamic>.from(raw);
    final filePath = (map['file_path'] as String?)?.trim() ?? '';
    if (filePath.isEmpty) return null;
    final rawName = (map['file_name'] as String?)?.trim() ?? '';
    final normalized = filePath.replaceAll('\\', '/');
    final fallbackName = normalized.split('/').last;
    return RecentVideoEntry(
      filePath: filePath,
      fileName: rawName.isNotEmpty ? rawName : fallbackName,
      durationMs: (map['duration_ms'] as num?)?.toInt() ?? 0,
      lastPositionMs: (map['last_position_ms'] as num?)?.toInt() ?? 0,
      openedAtMs: (map['opened_at_ms'] as num?)?.toInt() ?? 0,
    );
  }
}
