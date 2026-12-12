import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';
import 'package:path_provider/path_provider.dart';
import 'package:window_manager/legacy.dart';

import '../bridge/rust_bridge_client.dart';
import '../models/player_models.dart';

@immutable
class ToastBannerData {
  const ToastBannerData({
    required this.message,
    this.level = 'info',
    required this.timestamp,
  });

  final String message;
  final String level; // 'info' | 'success' | 'warning' | 'error'
  final DateTime timestamp;
}

class PlayerController extends ChangeNotifier {
  PlayerController({required AvBridgeClient bridge}) : _bridge = bridge {
    _player = Player(
      configuration: const PlayerConfiguration(
        title: 'AV Player',
        osc: false,
      ),
    );
    _videoController = VideoController(_player);
    _bindPlayerStreams();
  }

  final AvBridgeClient _bridge;
  late final Player _player;
  late final VideoController _videoController;

  final List<StreamSubscription<dynamic>> _subscriptions = [];
  StreamSubscription<SchedulerEvent>? _eventSub;
  Timer? _positionReportTimer;
  Timer? _demoClockTimer;
  Timer? _toastTimer;

  bool _initialized = false;
  bool _isDemoPlayback = false;
  bool _disposed = false;

  // Media & playback state
  MediaSessionInfo? _session;
  Duration _position = Duration.zero;
  Duration _duration = Duration.zero;
  bool _isPlaying = false;
  bool _isBuffering = false;
  double _volume = 80.0;
  double _volumeBeforeMute = 80.0;
  bool _isMuted = false;
  double _playbackRate = 1.0;
  bool _dialogueBoostEnabled = false;
  List<AudioTrack> _audioTracks = const [];
  AudioTrack? _selectedAudioTrack;

  // AI pipeline & subtitle state
  PipelineConfig _config = const PipelineConfig();
  CoverageMap? _coverage;
  List<SubtitleSegment> _segments = const [];

  // UI chrome state
  bool _isSidebarOpen = true;
  bool _isFullscreen = false;
  ToastBannerData? _toast;

  // Hardware & offline model state
  HardwareProfile? _hardwareProfile;
  List<ModelSpec> _recommendedModels = const [];
  List<ModelSpec> _allModels = const [];
  Map<String, DownloadProgress> _modelStatuses = const {};
  bool _isBulkDownloading = false;

  // Public getters
  VideoController get videoController => _videoController;
  Player get player => _player;
  bool get isInitialized => _initialized;
  bool get isDemoBridge => _bridge.isDemoMode;
  String? get modelsDir => _bridge.modelsDir;
  bool get isDemoPlayback => _isDemoPlayback;

  MediaSessionInfo? get session => _session;
  bool get hasMedia => _session != null;
  Duration get position => _position;
  Duration get duration => _duration;
  bool get isPlaying => _isPlaying;
  bool get isBuffering => _isBuffering;
  double get volume => _isMuted ? 0.0 : _volume;
  bool get isMuted => _isMuted;
  double get playbackRate => _playbackRate;
  bool get dialogueBoostEnabled => _dialogueBoostEnabled;
  List<AudioTrack> get audioTracks => _audioTracks;
  AudioTrack? get selectedAudioTrack => _selectedAudioTrack;

  PipelineConfig get config => _config;
  CoverageMap? get coverage => _coverage;
  List<SubtitleSegment> get segments => _segments;

  bool get isSidebarOpen => _isSidebarOpen;
  bool get isFullscreen => _isFullscreen;
  ToastBannerData? get toast => _toast;

  HardwareProfile? get hardwareProfile => _hardwareProfile;
  List<ModelSpec> get recommendedModels => _recommendedModels;
  List<ModelSpec> get allModels => _allModels;
  Map<String, DownloadProgress> get modelStatuses => _modelStatuses;
  bool get isBulkDownloading => _isBulkDownloading;

  bool get isRecommendedBundleReady {
    if (_recommendedModels.isEmpty) return false;
    return _recommendedModels.every(
      (m) => _modelStatuses[m.id]?.state == DownloadState.installed,
    );
  }

  int get completionPercent => _coverage?.completionPercent ?? 0;

  bool get isAiProcessing =>
      _config.enabled && (_coverage?.hasProcessing ?? false);

  /// Subtitle cues active at the current playback head after applying
  /// `config.subtitleOffsetMs`.
  List<SubtitleSegment> get activeSubtitles {
    if (!_config.enabled || _segments.isEmpty) return const [];
    final effectiveMs = _position.inMilliseconds - _config.subtitleOffsetMs;
    final active = <SubtitleSegment>[];
    for (final seg in _segments) {
      if (seg.startMs > effectiveMs) break;
      if (effectiveMs >= seg.startMs && effectiveMs <= seg.endMs) {
        active.add(seg);
      }
    }
    return active;
  }

  /// Primary active cue used for auto-scrolling the transcript sidebar.
  SubtitleSegment? get primaryActiveSubtitle {
    final active = activeSubtitles;
    if (active.isNotEmpty) return active.last;
    if (_segments.isEmpty) return null;
    final effectiveMs = _position.inMilliseconds - _config.subtitleOffsetMs;
    SubtitleSegment? latestPast;
    for (final seg in _segments) {
      if (seg.startMs <= effectiveMs) {
        latestPast = seg;
      } else {
        break;
      }
    }
    return latestPast;
  }

  Future<void> initialize() async {
    if (_initialized) return;

    String appDataDir;
    try {
      final dir = await getApplicationSupportDirectory();
      appDataDir = dir.path;
    } catch (_) {
      appDataDir = Directory.systemTemp.path;
    }

    await _bridge.initialize(appDataDir: appDataDir);
    _eventSub = _bridge.events.listen(_handleSchedulerEvent);

    await refreshHardwareAndModels();
    if (_hardwareProfile != null) {
      _config = _config.copyWith(
        memoryMode: _hardwareProfile!.recommendedMemoryMode,
      );
    }

    _positionReportTimer = Timer.periodic(
      const Duration(seconds: 1),
      (_) => _reportPlaybackPosition(),
    );

    _initialized = true;
    notifyListeners();
  }

  void _bindPlayerStreams() {
    _subscriptions.addAll([
      _player.stream.position.listen((pos) {
        if (_isDemoPlayback) return;
        _position = pos;
        notifyListeners();
      }),
      _player.stream.duration.listen((dur) {
        if (_isDemoPlayback || dur <= Duration.zero) return;
        _duration = dur;
        // Re-sync coverage map if real media duration arrives after open.
        if (_session != null &&
            (_coverage == null ||
                (_coverage!.durationMs - dur.inMilliseconds).abs() > 3000)) {
          _coverage = CoverageMap.initial(
            dur.inMilliseconds,
            _config.chunkDurationMs,
          );
        }
        notifyListeners();
      }),
      _player.stream.playing.listen((playing) {
        if (_isDemoPlayback) return;
        _isPlaying = playing;
        notifyListeners();
      }),
      _player.stream.buffering.listen((buffering) {
        if (_isDemoPlayback) return;
        _isBuffering = buffering;
        notifyListeners();
      }),
      _player.stream.tracks.listen((tracks) {
        _audioTracks = tracks.audio;
        notifyListeners();
      }),
      _player.stream.track.listen((track) {
        _selectedAudioTrack = track.audio;
        notifyListeners();
      }),
    ]);
  }

  Future<void> refreshHardwareAndModels() async {
    _hardwareProfile = await _bridge.detectHardware();
    _recommendedModels = await _bridge.listRecommendedModels(
      tier: _hardwareProfile?.tier,
    );
    _allModels = await _bridge.listAllModels();
    _modelStatuses = Map<String, DownloadProgress>.from(
      await _bridge.getModelStatuses(),
    );
    notifyListeners();
  }

  /// Opens a real local video file in `media_kit` and starts Seek-First AI scheduling.
  Future<void> openVideo(String filePath) async {
    if (filePath.trim().isEmpty) return;
    _stopDemoClock();
    _isDemoPlayback = false;

    if (_session != null) {
      await _bridge.closeSession(_session!.sessionId);
    }

    _position = Duration.zero;
    _duration = Duration.zero;
    _segments = const [];
    _coverage = null;
    notifyListeners();

    try {
      await _player.open(Media(filePath), play: true);
      await _player.setVolume(_isMuted ? 0.0 : _volume);
      await _player.setRate(_playbackRate);
      if (_dialogueBoostEnabled) {
        await _applyDialogueBoostFilter(true);
      }
    } catch (e) {
      showToast('播放器加载失败：$e', level: 'error');
      return;
    }

    // Give libmpv a brief moment to probe media duration if available immediately.
    final probedMs = _player.state.duration.inMilliseconds;
    final info = await _bridge.openVideo(
      filePath,
      _config,
      durationMs: probedMs > 0 ? probedMs : null,
    );
    _session = info;
    if (_duration == Duration.zero && info.durationMs > 0) {
      _duration = Duration(milliseconds: info.durationMs);
    }
    _coverage = await _bridge.getCoverage(info.sessionId);
    _segments = await _bridge.getSegments(info.sessionId);

    if (info.existingSubtitlePath != null) {
      showToast('检测到同目录已有字幕，已优先加载', level: 'info');
    } else if (info.cachedSegmentCount > 0) {
      showToast('指纹命中本地缓存，秒加载 ${info.cachedSegmentCount} 条双语字幕', level: 'success');
    }
    notifyListeners();
  }

  /// Starts an interactive offline Japanese -> Chinese demo session without requiring
  /// an external video file, allowing full verification of Seek-First scheduling & UI.
  Future<void> openDemoSample() async {
    _stopDemoClock();
    await _player.pause();
    if (_session != null) {
      await _bridge.closeSession(_session!.sessionId);
    }

    _isDemoPlayback = true;
    _position = Duration.zero;
    _duration = const Duration(minutes: 12);
    _segments = const [];

    final info = await _bridge.openVideo(
      'Tokyo_Rain_Midnight_Ep01_1080p_JA_RAW.mkv',
      _config,
      durationMs: _duration.inMilliseconds,
    );
    _session = info;
    _coverage = await _bridge.getCoverage(info.sessionId);
    _segments = await _bridge.getSegments(info.sessionId);
    _isPlaying = true;
    _startDemoClock();
    showToast('已载入离线双语演示片源，可拖动进度条体验 Seek-First 抢占调度', level: 'info');
    notifyListeners();
  }

  void _startDemoClock() {
    _demoClockTimer?.cancel();
    _demoClockTimer = Timer.periodic(const Duration(milliseconds: 200), (_) {
      if (_disposed || !_isDemoPlayback || !_isPlaying) return;
      final stepMs = (200 * _playbackRate).round();
      final nextMs = _position.inMilliseconds + stepMs;
      if (nextMs >= _duration.inMilliseconds) {
        _position = _duration;
        _isPlaying = false;
        _demoClockTimer?.cancel();
      } else {
        _position = Duration(milliseconds: nextMs);
      }
      notifyListeners();
    });
  }

  void _stopDemoClock() {
    _demoClockTimer?.cancel();
    _demoClockTimer = null;
  }

  Future<void> togglePlayPause() async {
    if (!hasMedia) return;
    if (_isDemoPlayback) {
      _isPlaying = !_isPlaying;
      if (_isPlaying) {
        if (_position >= _duration) {
          _position = Duration.zero;
        }
        _startDemoClock();
      } else {
        _stopDemoClock();
      }
      notifyListeners();
      return;
    }
    await _player.playOrPause();
  }

  Future<void> pause() async {
    if (!hasMedia) return;
    if (_isDemoPlayback) {
      _isPlaying = false;
      _stopDemoClock();
      notifyListeners();
      return;
    }
    await _player.pause();
  }

  Future<void> seekRelative(Duration delta) async {
    if (!hasMedia) return;
    final targetMs =
        (_position.inMilliseconds + delta.inMilliseconds).clamp(
      0,
      _duration.inMilliseconds > 0 ? _duration.inMilliseconds : 0,
    );
    await onSeek(Duration(milliseconds: targetMs));
  }

  Future<void> onSeek(Duration target) async {
    if (!hasMedia) return;
    final clampedMs = _duration.inMilliseconds > 0
        ? target.inMilliseconds.clamp(0, _duration.inMilliseconds)
        : (target.inMilliseconds < 0 ? 0 : target.inMilliseconds);
    final clamped = Duration(milliseconds: clampedMs);

    _position = clamped;
    notifyListeners();

    if (!_isDemoPlayback) {
      await _player.seek(clamped);
    }
    if (_session != null) {
      await _bridge.notifySeek(_session!.sessionId, clampedMs);
    }
  }

  Future<void> setVolume(double value) async {
    final clamped = value.clamp(0.0, 100.0);
    _volume = clamped;
    _isMuted = clamped <= 0.0;
    if (clamped > 0.0) {
      _volumeBeforeMute = clamped;
    }
    if (!_isDemoPlayback) {
      await _player.setVolume(clamped);
    }
    notifyListeners();
  }

  Future<void> toggleMute() async {
    if (_isMuted) {
      _isMuted = false;
      final restored = _volumeBeforeMute > 0 ? _volumeBeforeMute : 80.0;
      _volume = restored;
      if (!_isDemoPlayback) {
        await _player.setVolume(restored);
      }
    } else {
      _volumeBeforeMute = _volume > 0 ? _volume : 80.0;
      _isMuted = true;
      if (!_isDemoPlayback) {
        await _player.setVolume(0.0);
      }
    }
    notifyListeners();
  }

  Future<void> setPlaybackRate(double rate) async {
    final clamped = rate.clamp(0.5, 3.0);
    _playbackRate = clamped;
    if (!_isDemoPlayback) {
      await _player.setRate(clamped);
    }
    showToast('播放倍速 ${clamped.toStringAsFixed(clamped == clamped.roundToDouble() ? 1 : 2)}x');
    notifyListeners();
  }

  Future<void> setAudioTrack(AudioTrack track) async {
    _selectedAudioTrack = track;
    if (!_isDemoPlayback) {
      await _player.setAudioTrack(track);
    }
    notifyListeners();
  }

  Future<void> toggleDialogueBoost() async {
    _dialogueBoostEnabled = !_dialogueBoostEnabled;
    await _applyDialogueBoostFilter(_dialogueBoostEnabled);
    showToast(
      _dialogueBoostEnabled ? '人声增强 EQ 已开启（抑制低频环境轰鸣）' : '人声增强 EQ 已关闭',
    );
    notifyListeners();
  }

  Future<void> _applyDialogueBoostFilter(bool enabled) async {
    if (_isDemoPlayback) return;
    final platform = _player.platform;
    if (platform is NativePlayer) {
      // Gentle vocal-presence EQ band (250Hz highpass + 2.4kHz presence boost + loudnorm).
      final filter = enabled
          ? 'lavfi=[highpass=f=180,equalizer=f=2400:t=q:w=1.4:g=4.5,dynaudnorm=f=150:g=11]'
          : '';
      try {
        await platform.setProperty('af', filter);
      } catch (_) {
        // Ignore if backend build omits lavfi audio filters.
      }
    }
  }

  void toggleSidebar() {
    _isSidebarOpen = !_isSidebarOpen;
    notifyListeners();
  }

  Future<void> toggleFullscreen() async {
    if (!(Platform.isMacOS || Platform.isWindows || Platform.isLinux)) {
      _isFullscreen = !_isFullscreen;
      notifyListeners();
      return;
    }
    try {
      final current = await windowManager.isFullScreen();
      await windowManager.setFullScreen(!current);
      _isFullscreen = !current;
      notifyListeners();
    } catch (_) {
      _isFullscreen = !_isFullscreen;
      notifyListeners();
    }
  }

  /// Boss Key (`Escape` / `Cmd+Shift+H`): immediately mute, pause, and minimize window.
  Future<void> triggerBossKey() async {
    if (!_isMuted) {
      _volumeBeforeMute = _volume > 0 ? _volume : 80.0;
      _isMuted = true;
      if (!_isDemoPlayback) {
        try {
          await _player.setVolume(0.0);
        } catch (_) {}
      }
    }
    await pause();
    if (Platform.isMacOS || Platform.isWindows || Platform.isLinux) {
      try {
        if (await windowManager.isFullScreen()) {
          await windowManager.setFullScreen(false);
          _isFullscreen = false;
        }
        await windowManager.minimize();
      } catch (_) {}
    }
    notifyListeners();
  }

  // --- PipelineConfig mutations ---

  Future<void> toggleAi() async {
    await _applyConfig(_config.copyWith(enabled: !_config.enabled));
  }

  Future<void> setPreset(PresetMode preset) async {
    if (_config.preset == preset) return;
    await _applyConfig(_config.copyWith(preset: preset));
    showToast('已切换预设：${preset.label}');
  }

  Future<void> setSensitivity(SensitivityLevel sensitivity) async {
    if (_config.sensitivity == sensitivity) return;
    await _applyConfig(_config.copyWith(sensitivity: sensitivity));
    showToast('VAD 灵敏度：${sensitivity.label}');
  }

  Future<void> setFoldNonVerbal(bool fold) async {
    if (_config.foldNonVerbal == fold) return;
    await _applyConfig(_config.copyWith(foldNonVerbal: fold));
  }

  Future<void> setBilingualLayout(BilingualLayout layout) async {
    if (_config.bilingualLayout == layout) return;
    await _applyConfig(_config.copyWith(bilingualLayout: layout));
  }

  Future<void> setTranslationStyle(TranslationStyle style) async {
    if (_config.translationStyle == style) return;
    await _applyConfig(_config.copyWith(translationStyle: style));
    showToast('译文风格：${style.label}');
  }

  Future<void> adjustOffsetMs(int deltaMs) async {
    final next = (_config.subtitleOffsetMs + deltaMs).clamp(-10000, 10000);
    await _applyConfig(_config.copyWith(subtitleOffsetMs: next));
    final sign = next > 0 ? '+' : '';
    showToast('字幕时间偏移：$sign$next ms');
  }

  Future<void> resetOffsetMs() async {
    if (_config.subtitleOffsetMs == 0) return;
    await _applyConfig(_config.copyWith(subtitleOffsetMs: 0));
    showToast('字幕时间偏移已归零');
  }

  Future<void> toggleIncognito() async {
    final next = !_config.incognitoMode;
    await _applyConfig(_config.copyWith(incognitoMode: next));
    showToast(
      next ? '无痕观影已开启：不写入本地缓存与播放记录' : '已退出无痕观影模式',
      level: next ? 'warning' : 'info',
    );
  }

  Future<void> setAutoExportSrt(bool autoExport) async {
    if (_config.autoExportSrt == autoExport) return;
    await _applyConfig(_config.copyWith(autoExportSrt: autoExport));
  }

  /// Resolves the currently active model ID for a given [ModelKind]
  /// (explicit user selection if installed, else first installed recommended, else first installed).
  String? activeModelIdFor(ModelKind kind) {
    bool isInstalled(String id) =>
        _modelStatuses[id]?.state == DownloadState.installed;

    final explicit = switch (kind) {
      ModelKind.asrJapanese => _config.selectedAsrModelId,
      ModelKind.translatorJaZh => _config.selectedLlmModelId,
      ModelKind.vad => 'silero-vad-v6',
    };
    if (explicit != null && isInstalled(explicit)) return explicit;

    for (final m in _recommendedModels) {
      if (m.kind == kind && isInstalled(m.id)) return m.id;
    }
    for (final m in _allModels) {
      if (m.kind == kind && isInstalled(m.id)) return m.id;
    }
    return null;
  }

  Future<void> selectActiveModel(ModelSpec spec) async {
    if (_modelStatuses[spec.id]?.state != DownloadState.installed) return;
    if (spec.kind == ModelKind.vad) return;

    final next = switch (spec.kind) {
      ModelKind.asrJapanese => _config.copyWith(selectedAsrModelId: spec.id),
      ModelKind.translatorJaZh => _config.copyWith(selectedLlmModelId: spec.id),
      ModelKind.vad => _config,
    };

    _config = next;
    notifyListeners();
    try {
      await _bridge.updateConfig(_session?.sessionId ?? '', next);
    } catch (_) {}

    showToast(
      _session != null
          ? '已切换为 ${spec.displayName}（重开视频或点击局部重识生效）'
          : '已启用 ${spec.displayName}',
      level: 'success',
    );
  }

  Future<void> _applyConfig(PipelineConfig next) async {
    _config = next;
    notifyListeners();
    try {
      await _bridge.updateConfig(_session?.sessionId ?? '', next);
    } catch (_) {}
  }

  // --- Subtitle editing, chunk reprocessing & export ---

  Future<void> editSegment(
    String segmentId, {
    required String jaText,
    String? zhText,
  }) async {
    final session = _session;
    if (session == null) return;
    final updated = await _bridge.editSegment(
      session.sessionId,
      segmentId,
      jaText: jaText.trim(),
      zhText: zhText?.trim(),
    );
    _segments = _segments
        .map((s) => s.id == updated.id ? updated : s)
        .toList(growable: false);
    showToast('已保存台词修订', level: 'success');
    notifyListeners();
  }

  Future<void> reprocessChunk(int chunkIndex) async {
    final session = _session;
    if (session == null) return;
    await _bridge.reprocessChunk(session.sessionId, chunkIndex);
  }

  Future<String?> exportSrt({String? outputPath}) async {
    final session = _session;
    if (session == null) {
      showToast('请先打开视频后再导出字幕', level: 'warning');
      return null;
    }
    if (_segments.isEmpty) {
      showToast('当前尚无可导出的字幕片段', level: 'warning');
      return null;
    }
    try {
      final path = await _bridge.exportSrt(
        session.sessionId,
        outputPath: outputPath,
        layout: _config.bilingualLayout,
        offsetMs: _config.subtitleOffsetMs,
      );
      showToast('已导出字幕：$path', level: 'success');
      return path;
    } catch (e) {
      showToast('导出字幕失败：$e', level: 'error');
      return null;
    }
  }

  // --- Offline model management ---

  Future<void> downloadModel(String modelId) async {
    final existing = _modelStatuses[modelId];
    final spec = _allModels.cast<ModelSpec?>().firstWhere(
          (m) => m?.id == modelId,
          orElse: () => null,
        );
    // Immediately reflect downloading state in UI while HTTP connection opens.
    _modelStatuses = {
      ..._modelStatuses,
      modelId: DownloadProgress(
        modelId: modelId,
        state: DownloadState.downloading,
        downloadedBytes: existing?.downloadedBytes ?? 0,
        totalBytes: existing?.totalBytes ?? (spec?.sizeBytes ?? 0),
        activeMirror: '正在连接镜像源...',
      ),
    };
    notifyListeners();

    try {
      await for (final progress in _bridge.downloadModel(modelId)) {
        if (_disposed) return;
        _modelStatuses = {
          ..._modelStatuses,
          modelId: progress,
        };
        notifyListeners();
      }
      // Refresh exact on-disk statuses after download completes.
      _modelStatuses = Map<String, DownloadProgress>.from(
        await _bridge.getModelStatuses(),
      );
      notifyListeners();
    } catch (e) {
      final msg = e.toString().replaceFirst('Exception: ', '');
      _modelStatuses = {
        ..._modelStatuses,
        modelId: DownloadProgress(
          modelId: modelId,
          state: DownloadState.failed,
          downloadedBytes: _modelStatuses[modelId]?.downloadedBytes ?? 0,
          totalBytes: _modelStatuses[modelId]?.totalBytes ?? (spec?.sizeBytes ?? 0),
          errorMessage: msg,
        ),
      };
      showToast('模型下载失败：$msg', level: 'error');
      notifyListeners();
    }
  }

  Future<void> downloadRecommendedBundle() async {
    if (_isBulkDownloading) return;
    _isBulkDownloading = true;
    notifyListeners();
    try {
      for (final model in _recommendedModels) {
        final state = _modelStatuses[model.id]?.state;
        if (state == DownloadState.installed) continue;
        await downloadModel(model.id);
      }
      if (isRecommendedBundleReady) {
        showToast('离线日语模型包已全部下载并校验完成', level: 'success');
      } else {
        showToast('部分模型未完成下载，可点击对应条目重试', level: 'warning');
      }
    } finally {
      _isBulkDownloading = false;
      notifyListeners();
    }
  }

  Future<void> deleteModel(String modelId) async {
    await _bridge.deleteModel(modelId);
    _modelStatuses = Map<String, DownloadProgress>.from(
      await _bridge.getModelStatuses(),
    );
    showToast('已删除本地模型缓存');
    notifyListeners();
  }

  Future<int> importOfflineModels(String directoryPath) async {
    final imported = await _bridge.importOfflineModels(directoryPath);
    _modelStatuses = Map<String, DownloadProgress>.from(
      await _bridge.getModelStatuses(),
    );
    if (imported.isNotEmpty) {
      showToast('成功离线导入 ${imported.length} 个模型文件', level: 'success');
    } else {
      showToast('所选目录中未发现匹配的离线模型文件', level: 'warning');
    }
    notifyListeners();
    return imported.length;
  }

  // --- Internal event & notification handlers ---

  void _reportPlaybackPosition() {
    final session = _session;
    if (session == null || !_isPlaying) return;
    _bridge.notifyPlaybackPosition(session.sessionId, _position.inMilliseconds);
  }

  void _handleSchedulerEvent(SchedulerEvent event) {
    if (_disposed) return;
    if (_session != null && event.sessionId != _session!.sessionId) return;

    switch (event) {
      case CoverageUpdatedEvent(:final coverage):
        _coverage = coverage;
        notifyListeners();
      case SegmentsReadyEvent(:final chunkIndex, :final segments):
        final retained = _segments
            .where((s) => s.chunkIndex != chunkIndex)
            .toList(growable: true)
          ..addAll(segments)
          ..sort((a, b) => a.startMs.compareTo(b.startMs));
        _segments = retained;
        notifyListeners();
      case StatusMessageEvent(:final level, :final message):
        showToast(message, level: level);
      case AutoExportedEvent(:final srtPath):
        showToast('全片识别完成，已自动归档字幕：$srtPath', level: 'success');
    }
  }

  void showToast(String message, {String level = 'info'}) {
    _toastTimer?.cancel();
    _toast = ToastBannerData(
      message: message,
      level: level,
      timestamp: DateTime.now(),
    );
    notifyListeners();
    _toastTimer = Timer(const Duration(milliseconds: 3200), () {
      if (_disposed) return;
      _toast = null;
      notifyListeners();
    });
  }

  @override
  void dispose() {
    _disposed = true;
    _positionReportTimer?.cancel();
    _demoClockTimer?.cancel();
    _toastTimer?.cancel();
    _eventSub?.cancel();
    for (final sub in _subscriptions) {
      sub.cancel();
    }
    _player.dispose();
    _bridge.dispose();
    super.dispose();
  }
}
