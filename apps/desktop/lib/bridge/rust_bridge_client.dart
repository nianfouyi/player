import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../models/player_models.dart';

/// Unified client contract between Flutter UI and the Rust backend (`crates/rust-bridge`).
abstract class AvBridgeClient {
  /// Real-time Seek-First scheduler event stream (coverage updates, cues, toasts, auto-exports).
  Stream<SchedulerEvent> get events;

  /// Indicates whether this client is running in demo mode (always `false` for the real Rust backend).
  bool get isDemoMode;

  /// Managed local directory where offline models are stored on disk.
  String? get modelsDir;

  Future<void> initialize({required String appDataDir});

  Future<HardwareProfile> detectHardware();

  Future<List<ModelSpec>> listRecommendedModels({HardwareTier? tier});

  Future<List<ModelSpec>> listAllModels();

  Future<Map<String, DownloadProgress>> getModelStatuses();

  Stream<DownloadProgress> downloadModel(String modelId);

  Future<void> deleteModel(String modelId);

  Future<List<ModelSpec>> importOfflineModels(String directoryPath);

  Future<MediaSessionInfo> openVideo(
    String filePath,
    PipelineConfig config, {
    int? durationMs,
  });

  Future<void> closeSession(String sessionId);

  Future<void> notifyPlaybackPosition(String sessionId, int positionMs);

  Future<void> notifySeek(String sessionId, int targetPositionMs);

  Future<PipelineConfig?> getConfig();

  Future<void> updateConfig(String sessionId, PipelineConfig config);

  Future<CoverageMap> getCoverage(String sessionId);

  Future<List<SubtitleSegment>> getSegments(String sessionId);

  Future<SubtitleSegment> editSegment(
    String sessionId,
    String segmentId, {
    required String jaText,
    String? zhText,
  });

  Future<void> reprocessChunk(String sessionId, int chunkIndex);

  Future<String> exportSrt(
    String sessionId, {
    String? outputPath,
    required BilingualLayout layout,
    int offsetMs = 0,
  });

  Future<void> dispose();
}

/// Factory returning the real Rust backend client (no mock/demo data).
abstract final class AvBridgeFactory {
  static AvBridgeClient create() => RustProcessBridgeClient();
}

/// Production desktop client backed by the compiled Rust `av-backend` binary over NDJSON-RPC.
///
/// Runs all real Rust crates (`av-model-manager`, `av-scheduler`, `av-audio-pipeline`,
/// `av-subtitle-sanitizer`, `av-ai-engine`, `av-rust-bridge`) in an isolated local worker process
/// with real hardware probing, real disk model status checks, real multi-mirror HTTP Range
/// downloads, and real Seek-First subtitle scheduling.
class RustProcessBridgeClient implements AvBridgeClient {
  final StreamController<SchedulerEvent> _eventsController =
      StreamController<SchedulerEvent>.broadcast();

  Process? _process;
  StreamSubscription<String>? _stdoutSub;
  StreamSubscription<String>? _stderrSub;

  int _nextId = 1;
  final Map<int, Completer<dynamic>> _pending = {};
  final Map<String, StreamController<DownloadProgress>> _downloadStreams = {};

  bool _initialized = false;
  bool _disposed = false;
  String? _modelsDir;

  @override
  Stream<SchedulerEvent> get events => _eventsController.stream;

  @override
  bool get isDemoMode => false;

  @override
  String? get modelsDir => _modelsDir;

  @override
  Future<void> initialize({required String appDataDir}) async {
    if (_initialized) return;
    await _ensureProcessStarted();
    final res = await _rpc('initialize', {'app_data_dir': appDataDir});
    if (res is Map<String, dynamic>) {
      _modelsDir = res['models_dir'] as String?;
    }
    _initialized = true;
  }

  Future<void> _ensureProcessStarted() async {
    if (_process != null) return;
    final binPath = _resolveBackendBinary();
    if (binPath == null) {
      throw StateError(
        '未找到 Rust 后端可执行文件 `av-backend`。'
        '请先在仓库根目录运行：cargo build --release -p av-rust-bridge --bin av-backend',
      );
    }

    final proc = await Process.start(binPath, const []);
    proc.stdin.encoding = utf8;
    _process = proc;

    _stdoutSub = utf8.decoder
        .bind(proc.stdout)
        .transform(const LineSplitter())
        .listen(
          _handleStdoutLine,
          onError: (Object err) {
            debugPrint('[av-backend stdout error] $err');
          },
          onDone: _handleProcessExit,
        );

    _stderrSub = utf8.decoder
        .bind(proc.stderr)
        .transform(const LineSplitter())
        .listen((line) {
      if (kDebugMode) {
        debugPrint('[av-backend] $line');
      }
    });
  }

  String? _resolveBackendBinary() {
    final exeName = Platform.isWindows ? 'av-backend.exe' : 'av-backend';

    // 1. Explicit environment override
    final envPath = Platform.environment['AV_BACKEND_BIN']?.trim();
    if (envPath != null && envPath.isNotEmpty && File(envPath).existsSync()) {
      return envPath;
    }

    final sep = Platform.pathSeparator;
    final candidates = <String>[];

    // 2. Bundled inside macOS .app/Contents/Resources or Windows/Linux sibling & bin/ directories
    final exeDir = File(Platform.resolvedExecutable).parent;
    candidates.add('${exeDir.path}$sep$exeName');
    candidates.add('${exeDir.path}${sep}bin$sep$exeName');
    candidates.add('${exeDir.parent.path}${sep}Resources$sep$exeName');
    candidates.add('${exeDir.parent.path}${sep}Resources${sep}bin$sep$exeName');

    // 3. Walk up from executable and current working directory to locate workspace target/
    for (final startDir in [exeDir, Directory.current]) {
      var dir = startDir;
      for (var depth = 0; depth < 10; depth++) {
        candidates.add('${dir.path}${sep}target${sep}release$sep$exeName');
        candidates.add('${dir.path}${sep}target${sep}debug$sep$exeName');
        final parent = dir.parent;
        if (parent.path == dir.path) break;
        dir = parent;
      }
    }

    for (final path in candidates) {
      if (File(path).existsSync()) {
        return path;
      }
    }
    return null;
  }

  void _handleStdoutLine(String line) {
    final trimmed = line.trim();
    if (trimmed.isEmpty) return;

    Map<String, dynamic> msg;
    try {
      final decoded = jsonDecode(trimmed);
      if (decoded is! Map<String, dynamic>) return;
      msg = decoded;
    } catch (e) {
      debugPrint('[av-backend invalid json] $e | $trimmed');
      return;
    }

    // Push event (scheduler or download_progress)
    final eventType = msg['event'] as String?;
    if (eventType != null) {
      final data = msg['data'];
      if (eventType == 'scheduler' && data is Map<String, dynamic>) {
        if (!_eventsController.isClosed) {
          _eventsController.add(SchedulerEvent.fromJson(data));
        }
      } else if (eventType == 'download_progress' &&
          data is Map<String, dynamic>) {
        final progress = DownloadProgress.fromJson(data);
        final ctrl = _downloadStreams[progress.modelId];
        if (ctrl != null && !ctrl.isClosed) {
          ctrl.add(progress);
        }
      }
      return;
    }

    // RPC response
    final id = (msg['id'] as num?)?.toInt();
    if (id == null) return;
    final completer = _pending.remove(id);
    if (completer == null || completer.isCompleted) return;

    final err = msg['error'] as String?;
    if (err != null) {
      completer.completeError(Exception(err));
    } else {
      completer.complete(msg['result']);
    }
  }

  void _handleProcessExit() {
    _process = null;
    _initialized = false;
    final err = StateError('Rust 后台进程 av-backend 已意外退出');
    for (final c in _pending.values) {
      if (!c.isCompleted) c.completeError(err);
    }
    _pending.clear();
    for (final s in _downloadStreams.values) {
      if (!s.isClosed) {
        s.addError(err);
        s.close();
      }
    }
    _downloadStreams.clear();
  }

  Future<dynamic> _rpc(String method, [Map<String, dynamic>? params]) async {
    await _ensureProcessStarted();
    final proc = _process!;
    final id = _nextId++;
    final completer = Completer<dynamic>();
    _pending[id] = completer;

    final payload = jsonEncode({
      'id': id,
      'method': method,
      'params': params ?? const <String, dynamic>{},
    });
    proc.stdin.writeln(payload);
    await proc.stdin.flush();
    return completer.future;
  }

  @override
  Future<HardwareProfile> detectHardware() async {
    final res = await _rpc('detect_hardware');
    return HardwareProfile.fromJson(res as Map<String, dynamic>);
  }

  @override
  Future<List<ModelSpec>> listRecommendedModels({HardwareTier? tier}) async {
    final res = await _rpc('list_recommended_models', {
      'tier': tier?.wireValue,
    });
    final list = res as List<dynamic>? ?? const [];
    return list
        .map((e) => ModelSpec.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  @override
  Future<List<ModelSpec>> listAllModels() async {
    final res = await _rpc('list_all_models');
    final list = res as List<dynamic>? ?? const [];
    return list
        .map((e) => ModelSpec.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  @override
  Future<Map<String, DownloadProgress>> getModelStatuses() async {
    final res = await _rpc('get_model_statuses');
    final map = res as Map<String, dynamic>? ?? const {};
    return map.map(
      (k, v) => MapEntry(k, DownloadProgress.fromJson(v as Map<String, dynamic>)),
    );
  }

  @override
  Stream<DownloadProgress> downloadModel(String modelId) {
    final existing = _downloadStreams[modelId];
    if (existing != null && !existing.isClosed) {
      return existing.stream;
    }

    final ctrl = StreamController<DownloadProgress>.broadcast();
    _downloadStreams[modelId] = ctrl;

    // Emit immediate initial state so UI switches to downloading right away.
    Future<void>(() async {
      try {
        await _rpc('download_model', {'model_id': modelId});
      } catch (e) {
        if (!ctrl.isClosed) {
          ctrl.add(
            DownloadProgress(
              modelId: modelId,
              state: DownloadState.failed,
              downloadedBytes: 0,
              totalBytes: 0,
              errorMessage: e.toString().replaceFirst('Exception: ', ''),
            ),
          );
          ctrl.addError(e);
        }
      } finally {
        _downloadStreams.remove(modelId);
        if (!ctrl.isClosed) {
          await ctrl.close();
        }
      }
    });

    return ctrl.stream;
  }

  @override
  Future<void> deleteModel(String modelId) async {
    await _rpc('delete_model', {'model_id': modelId});
  }

  @override
  Future<List<ModelSpec>> importOfflineModels(String directoryPath) async {
    final res = await _rpc('import_offline_models', {
      'directory_path': directoryPath,
    });
    final list = res as List<dynamic>? ?? const [];
    return list
        .map((e) => ModelSpec.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  @override
  Future<MediaSessionInfo> openVideo(
    String filePath,
    PipelineConfig config, {
    int? durationMs,
  }) async {
    final res = await _rpc('open_video', {
      'file_path': filePath,
      'config': config.toJson(),
    });
    return MediaSessionInfo.fromJson(res as Map<String, dynamic>);
  }

  @override
  Future<void> closeSession(String sessionId) async {
    await _rpc('close_session', {'session_id': sessionId});
  }

  @override
  Future<void> notifyPlaybackPosition(String sessionId, int positionMs) async {
    await _rpc('notify_playback_position', {
      'session_id': sessionId,
      'position_ms': positionMs,
    });
  }

  @override
  Future<void> notifySeek(String sessionId, int targetPositionMs) async {
    await _rpc('notify_seek', {
      'session_id': sessionId,
      'target_position_ms': targetPositionMs,
    });
  }

  @override
  Future<PipelineConfig?> getConfig() async {
    final res = await _rpc('get_config');
    if (res is Map<String, dynamic>) {
      return PipelineConfig.fromJson(res);
    }
    return null;
  }

  @override
  Future<void> updateConfig(String sessionId, PipelineConfig config) async {
    await _rpc('update_config', {
      'session_id': sessionId,
      'config': config.toJson(),
    });
  }

  @override
  Future<CoverageMap> getCoverage(String sessionId) async {
    final res = await _rpc('get_coverage', {'session_id': sessionId});
    if (res == null) {
      return CoverageMap.initial(0, 45000);
    }
    return CoverageMap.fromJson(res as Map<String, dynamic>);
  }

  @override
  Future<List<SubtitleSegment>> getSegments(String sessionId) async {
    final res = await _rpc('get_segments', {'session_id': sessionId});
    final list = res as List<dynamic>? ?? const [];
    return list
        .map((e) => SubtitleSegment.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  @override
  Future<SubtitleSegment> editSegment(
    String sessionId,
    String segmentId, {
    required String jaText,
    String? zhText,
  }) async {
    final res = await _rpc('edit_segment', {
      'session_id': sessionId,
      'segment_id': segmentId,
      'ja_text': jaText,
      'zh_text': zhText,
    });
    return SubtitleSegment.fromJson(res as Map<String, dynamic>);
  }

  @override
  Future<void> reprocessChunk(String sessionId, int chunkIndex) async {
    await _rpc('reprocess_chunk', {
      'session_id': sessionId,
      'chunk_index': chunkIndex,
    });
  }

  @override
  Future<String> exportSrt(
    String sessionId, {
    String? outputPath,
    required BilingualLayout layout,
    int offsetMs = 0,
  }) async {
    final res = await _rpc('export_srt', {
      'session_id': sessionId,
      'output_path': outputPath,
      'layout': layout.wireValue,
      'offset_ms': offsetMs,
    });
    return (res as Map<String, dynamic>)['path'] as String;
  }

  @override
  Future<void> dispose() async {
    if (_disposed) return;
    _disposed = true;
    try {
      if (_process != null) {
        await _rpc('shutdown').timeout(const Duration(seconds: 2));
      }
    } catch (_) {
      _process?.kill();
    }
    await _stdoutSub?.cancel();
    await _stderrSub?.cancel();
    for (final s in _downloadStreams.values) {
      if (!s.isClosed) await s.close();
    }
    _downloadStreams.clear();
    await _eventsController.close();
  }
}
