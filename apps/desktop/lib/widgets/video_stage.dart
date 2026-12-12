import 'dart:ui';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/material.dart';
import 'package:media_kit_video/media_kit_video.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';

/// Main cinema video stage with drag-and-drop file ingestion, `media_kit`
/// GPU video surface, crisp outlined bilingual subtitle overlay, and subtle toast banners.
class VideoStage extends StatefulWidget {
  const VideoStage({
    super.key,
    required this.controlsVisible,
    required this.onPickVideoFile,
    required this.onOpenModelManager,
    required this.onStageTap,
  });

  final bool controlsVisible;
  final VoidCallback onPickVideoFile;
  final VoidCallback onOpenModelManager;
  final VoidCallback onStageTap;

  @override
  State<VideoStage> createState() => _VideoStageState();
}

class _VideoStageState extends State<VideoStage> {
  bool _isDraggingFile = false;

  static const Set<String> _supportedExtensions = {
    'mp4',
    'mkv',
    'mov',
    'avi',
    'webm',
    'ts',
    'm2ts',
    'm4v',
    'flv',
    'wmv',
    'mpg',
    'mpeg',
  };

  bool _isSupportedVideoPath(String path) {
    final dot = path.lastIndexOf('.');
    if (dot < 0 || dot == path.length - 1) return false;
    final ext = path.substring(dot + 1).toLowerCase();
    return _supportedExtensions.contains(ext);
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final renderableSubtitles = controller.hasMedia && controller.config.enabled
        ? controller.activeSubtitles
            .where(
              (seg) => seg.isRenderableFor(controller.config.bilingualLayout),
            )
            .toList(growable: false)
        : const <SubtitleSegment>[];

    return DropTarget(
      onDragEntered: (_) => setState(() => _isDraggingFile = true),
      onDragExited: (_) => setState(() => _isDraggingFile = false),
      onDragDone: (detail) {
        setState(() => _isDraggingFile = false);
        if (detail.files.isEmpty) return;
        final videoFile = detail.files.firstWhere(
          (f) => _isSupportedVideoPath(f.path),
          orElse: () => detail.files.first,
        );
        controller.openVideo(videoFile.path);
      },
      child: Container(
        color: CinemaColors.stage,
        child: Stack(
          fit: StackFit.expand,
          children: [
            // 1. Video Canvas / Demo Stage / Empty Welcome Landing
            if (controller.hasMedia && !controller.isDemoPlayback)
              GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: widget.onStageTap,
                onDoubleTap: controller.toggleFullscreen,
                child: Video(
                  controller: controller.videoController,
                  controls: NoVideoControls,
                  fill: Colors.black,
                ),
              )
            else if (controller.hasMedia && controller.isDemoPlayback)
              GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: widget.onStageTap,
                onDoubleTap: controller.toggleFullscreen,
                child: _DemoCinemaCanvas(controller: controller),
              )
            else
              _EmptyWelcomeStage(
                onPickVideoFile: widget.onPickVideoFile,
                onOpenModelManager: widget.onOpenModelManager,
                isBundleReady: controller.isRecommendedBundleReady,
              ),

            // 2. Buffering indicator
            if (controller.isBuffering && controller.hasMedia)
              const Center(
                child: SizedBox(
                  width: 34,
                  height: 34,
                  child: CircularProgressIndicator(
                    strokeWidth: 2.5,
                    color: CinemaColors.emerald,
                  ),
                ),
              ),

            // 3. Bilingual Subtitle Overlay
            if (renderableSubtitles.isNotEmpty)
              AnimatedPositioned(
                duration: const Duration(milliseconds: 220),
                curve: Curves.easeOutCubic,
                left: 36,
                right: 36,
                bottom: widget.controlsVisible ? 116 : 38,
                child: IgnorePointer(
                  child: Center(
                    child: _BilingualSubtitleOverlay(
                      segments: renderableSubtitles,
                      layout: controller.config.bilingualLayout,
                    ),
                  ),
                ),
              ),

            // 4. Subtle Toast Banner (top-center, beneath title bar)
            if (controller.toast != null)
              Positioned(
                top: 64,
                left: 24,
                right: 24,
                child: IgnorePointer(
                  child: Center(
                    child: _ToastBanner(toast: controller.toast!),
                  ),
                ),
              ),

            // 5. Drag-and-drop highlight overlay
            if (_isDraggingFile)
              Positioned.fill(
                child: Container(
                  color: CinemaColors.canvas.withAlpha(200),
                  padding: const EdgeInsets.all(24),
                  child: Container(
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(20),
                      border: Border.all(
                        color: CinemaColors.emerald,
                        width: 2,
                      ),
                      color: CinemaColors.emerald.withAlpha(22),
                    ),
                    child: const Center(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(
                            Icons.movie_creation_outlined,
                            size: 46,
                            color: CinemaColors.emerald,
                          ),
                          SizedBox(height: 12),
                          Text(
                            '松开即可播放并启动离线日语 AI 字幕',
                            style: TextStyle(
                              fontSize: 16,
                              fontWeight: FontWeight.w600,
                              color: CinemaColors.textPrimary,
                            ),
                          ),
                          SizedBox(height: 4),
                          Text(
                            '100% 本地识别翻译 · Seek-First 即开即看',
                            style: TextStyle(
                              fontSize: 12.5,
                              color: CinemaColors.textSecondary,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _BilingualSubtitleOverlay extends StatelessWidget {
  const _BilingualSubtitleOverlay({
    required this.segments,
    required this.layout,
  });

  final List<SubtitleSegment> segments;
  final BilingualLayout layout;

  @override
  Widget build(BuildContext context) {
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 860),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: segments.map((seg) {
          final zh = seg.displayZhText;
          final ja = seg.displayJaText;
          final hasZh = zh != null && zh.isNotEmpty;

          final lines = <({String text, bool primary})>[];
          switch (layout) {
            case BilingualLayout.zhOnly:
              if (hasZh) lines.add((text: zh, primary: true));
            case BilingualLayout.zhTopJaBottom:
              if (hasZh) lines.add((text: zh, primary: true));
              if (ja.isNotEmpty) lines.add((text: ja, primary: !hasZh));
            case BilingualLayout.jaTopZhBottom:
              if (ja.isNotEmpty) lines.add((text: ja, primary: !hasZh));
              if (hasZh) lines.add((text: zh, primary: true));
            case BilingualLayout.jaOnly:
              if (ja.isNotEmpty) lines.add((text: ja, primary: true));
          }

          if (lines.isEmpty) return const SizedBox.shrink();

          return Padding(
            padding: const EdgeInsets.only(top: 6),
            child: ClipRRect(
              borderRadius: BorderRadius.circular(12),
              child: BackdropFilter(
                filter: ImageFilter.blur(sigmaX: 10, sigmaY: 10),
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 18,
                    vertical: 10,
                  ),
                  decoration: BoxDecoration(
                    color: const Color(0xBD080B10),
                    borderRadius: BorderRadius.circular(12),
                    border: Border.all(
                      color: seg.isLowConfidence
                          ? CinemaColors.amber.withAlpha(115)
                          : Colors.white.withAlpha(24),
                    ),
                  ),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      for (var i = 0; i < lines.length; i++) ...[
                        if (i > 0) const SizedBox(height: 4),
                        _OutlinedSubtitleText(
                          text: lines[i].text,
                          fontSize: lines[i].primary ? 22 : 14.5,
                          fontWeight: lines[i].primary
                              ? FontWeight.w600
                              : FontWeight.w400,
                          textColor: lines[i].primary
                              ? Colors.white
                              : const Color(0xFFD5DCE6),
                        ),
                      ],
                      if (seg.status == SubtitleStatus.fallbackRaw &&
                          !hasZh &&
                          layout != BilingualLayout.zhOnly)
                        const Padding(
                          padding: EdgeInsets.only(top: 4),
                          child: Text(
                            '离线译文降级 · 已保留日语原文',
                            style: TextStyle(
                              fontSize: 10.5,
                              color: CinemaColors.amber,
                            ),
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
          );
        }).toList(),
      ),
    );
  }
}

class _OutlinedSubtitleText extends StatelessWidget {
  const _OutlinedSubtitleText({
    required this.text,
    required this.fontSize,
    required this.fontWeight,
    required this.textColor,
  });

  final String text;
  final double fontSize;
  final FontWeight fontWeight;
  final Color textColor;

  @override
  Widget build(BuildContext context) {
    final strokePaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 3.2
      ..strokeJoin = StrokeJoin.round
      ..color = Colors.black.withAlpha(215);

    return Stack(
      alignment: Alignment.center,
      children: [
        Text(
          text,
          textAlign: TextAlign.center,
          style: TextStyle(
            fontSize: fontSize,
            fontWeight: fontWeight,
            height: 1.32,
            letterSpacing: 0.2,
            foreground: strokePaint,
            fontFamilyFallback: kCjkFontFallback,
          ),
        ),
        Text(
          text,
          textAlign: TextAlign.center,
          style: TextStyle(
            fontSize: fontSize,
            fontWeight: fontWeight,
            height: 1.32,
            letterSpacing: 0.2,
            color: textColor,
            fontFamilyFallback: kCjkFontFallback,
            shadows: const [
              Shadow(
                color: Color(0xCC000000),
                blurRadius: 6,
                offset: Offset(0, 1.5),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _EmptyWelcomeStage extends StatelessWidget {
  const _EmptyWelcomeStage({
    required this.onPickVideoFile,
    required this.onOpenModelManager,
    required this.isBundleReady,
  });

  final VoidCallback onPickVideoFile;
  final VoidCallback onOpenModelManager;
  final bool isBundleReady;

  @override
  Widget build(BuildContext context) {
    return Container(
      color: CinemaColors.stage,
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 400),
          child: Padding(
            padding: const EdgeInsets.all(24),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  Icons.play_circle_outline_rounded,
                  size: 52,
                  color: CinemaColors.textSecondary.withAlpha(190),
                ),
                const SizedBox(height: 16),
                const Text(
                  '拖入日语视频开始播放',
                  textAlign: TextAlign.center,
                  style: TextStyle(
                    fontSize: 18,
                    fontWeight: FontWeight.w600,
                    color: CinemaColors.textPrimary,
                  ),
                ),
                const SizedBox(height: 6),
                const Text(
                  '本地离线识别并生成中文字幕',
                  textAlign: TextAlign.center,
                  style: TextStyle(
                    fontSize: 12.5,
                    color: CinemaColors.textMuted,
                  ),
                ),
                const SizedBox(height: 24),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    FilledButton.icon(
                      onPressed: onPickVideoFile,
                      style: FilledButton.styleFrom(
                        backgroundColor: CinemaColors.emerald,
                        foregroundColor: const Color(0xFF042015),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 18,
                          vertical: 11,
                        ),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(10),
                        ),
                      ),
                      icon: const Icon(Icons.folder_open_rounded, size: 17),
                      label: const Text(
                        '打开视频',
                        style: TextStyle(fontWeight: FontWeight.w600),
                      ),
                    ),
                    const SizedBox(width: 10),
                    OutlinedButton.icon(
                      onPressed: onOpenModelManager,
                      style: OutlinedButton.styleFrom(
                        foregroundColor: CinemaColors.textPrimary,
                        side: const BorderSide(
                          color: CinemaColors.borderStrong,
                        ),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 16,
                          vertical: 11,
                        ),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(10),
                        ),
                      ),
                      icon: Container(
                        width: 7,
                        height: 7,
                        decoration: BoxDecoration(
                          color: isBundleReady
                              ? CinemaColors.emerald
                              : CinemaColors.amber,
                          shape: BoxShape.circle,
                        ),
                      ),
                      label: Text(isBundleReady ? '模型已就绪' : '下载离线模型'),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Atmospheric dark cinema stage rendered during built-in offline demo playback.
class _DemoCinemaCanvas extends StatelessWidget {
  const _DemoCinemaCanvas({required this.controller});

  final PlayerController controller;

  @override
  Widget build(BuildContext context) {
    final chunkIdx =
        controller.coverage?.chunkIndexForMs(controller.position.inMilliseconds);
    final chunk =
        controller.coverage?.chunkAtMs(controller.position.inMilliseconds);

    return Container(
      decoration: const BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [
            Color(0xFF0A101B),
            Color(0xFF06090F),
            Color(0xFF0D1720),
          ],
        ),
      ),
      child: Center(
        child: Padding(
          padding: const EdgeInsets.only(bottom: 70),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 5),
                decoration: BoxDecoration(
                  color: CinemaColors.sky.withAlpha(24),
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(color: CinemaColors.sky.withAlpha(90)),
                ),
                child: Text(
                  '离线交互演示模式 · 切片 #${(chunkIdx ?? 0) + 1} (${chunk?.state.label ?? "就绪"})',
                  style: const TextStyle(
                    fontSize: 11.5,
                    fontWeight: FontWeight.w600,
                    color: CinemaColors.sky,
                  ),
                ),
              ),
              const SizedBox(height: 14),
              Text(
                controller.session?.fileName ?? 'Demo Video',
                style: TextStyle(
                  fontSize: 20,
                  fontWeight: FontWeight.w500,
                  color: CinemaColors.textPrimary.withAlpha(210),
                  letterSpacing: 0.4,
                ),
              ),
              const SizedBox(height: 8),
              Text(
                '拖入任意本地视频文件即可切换为 libmpv 硬件解码播放',
                style: TextStyle(
                  fontSize: 12.5,
                  color: CinemaColors.textSecondary.withAlpha(170),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _ToastBanner extends StatelessWidget {
  const _ToastBanner({required this.toast});

  final ToastBannerData toast;

  @override
  Widget build(BuildContext context) {
    final accent = switch (toast.level) {
      'success' => CinemaColors.emerald,
      'warning' => CinemaColors.amber,
      'error' => CinemaColors.crimson,
      _ => CinemaColors.sky,
    };

    return ClipRRect(
      borderRadius: BorderRadius.circular(999),
      child: BackdropFilter(
        filter: ImageFilter.blur(sigmaX: 16, sigmaY: 16),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 7),
          decoration: BoxDecoration(
            color: CinemaColors.surfaceElevated.withAlpha(224),
            borderRadius: BorderRadius.circular(999),
            border: Border.all(color: accent.withAlpha(110)),
            boxShadow: const [
              BoxShadow(
                color: Color(0x66000000),
                blurRadius: 14,
                offset: Offset(0, 4),
              ),
            ],
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 7,
                height: 7,
                decoration: BoxDecoration(
                  color: accent,
                  shape: BoxShape.circle,
                ),
              ),
              const SizedBox(width: 8),
              Flexible(
                child: Text(
                  toast.message,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    fontSize: 12,
                    color: CinemaColors.textPrimary,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
