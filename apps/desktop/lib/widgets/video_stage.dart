import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/material.dart';
import 'package:media_kit_video/media_kit_video.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';
import 'liquid_glass.dart';
import 'recent_videos_dialog.dart';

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
        color: controller.hasMedia
            ? CinemaColors.videoStage
            : Colors.transparent,
        child: Stack(
          fit: StackFit.expand,
          children: [
            // 1. Video Canvas / Demo Stage / Empty Welcome Landing
            if (controller.isShuttingDown)
              const ColoredBox(color: Colors.black)
            else if (controller.hasMedia && !controller.isDemoPlayback)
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
                recentVideos: controller.recentVideos,
                onOpenRecentVideo: (path) => controller.openVideo(path),
                onRemoveRecentVideo: (path) =>
                    controller.removeRecentVideo(path),
                onClearRecentVideos: controller.clearRecentVideos,
              ),

            // 2. Buffering indicator
            if (controller.isBuffering && controller.hasMedia)
              const Center(
                child: SizedBox(
                  width: 34,
                  height: 34,
                  child: CircularProgressIndicator(
                    strokeWidth: 2.5,
                    color: CinemaColors.sky,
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
                bottom: widget.controlsVisible ? 76 : 22,
                child: IgnorePointer(
                  child: Center(
                    child: _BilingualSubtitleOverlay(
                      segments: renderableSubtitles,
                      layout: controller.config.bilingualLayout,
                    ),
                  ),
                ),
              ),

            // 4. Subtle Toast Banner (top-center inside stage)
            if (controller.toast != null)
              Positioned(
                top: 14,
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
                child: ColoredBox(
                  color: const Color(0x88EBF3FD),
                  child: Center(
                    child: Padding(
                      padding: const EdgeInsets.all(24),
                      child: LiquidGlassSurface(
                        borderRadius: 26,
                        blurSigma: 28,
                        accentColor: CinemaColors.sky,
                        tintColor: const Color(0xD8FFFFFF),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 38,
                          vertical: 32,
                        ),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Container(
                              width: 58,
                              height: 58,
                              decoration: BoxDecoration(
                                shape: BoxShape.circle,
                                color: CinemaColors.sky.withAlpha(24),
                                border: Border.all(
                                  color: CinemaColors.sky.withAlpha(90),
                                ),
                              ),
                              child: const Icon(
                                Icons.movie_creation_outlined,
                                size: 28,
                                color: CinemaColors.sky,
                              ),
                            ),
                            const SizedBox(height: 14),
                            const Text(
                              '松开即可播放并开启离线字幕',
                              style: TextStyle(
                                fontSize: 16,
                                fontWeight: FontWeight.w600,
                                color: CinemaColors.textPrimary,
                              ),
                            ),
                            const SizedBox(height: 5),
                            const Text(
                              '本地离线识别并生成中文字幕',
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
            padding: const EdgeInsets.only(top: 5),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                for (var i = 0; i < lines.length; i++) ...[
                  if (i > 0) const SizedBox(height: 3),
                  _OutlinedSubtitleText(
                    text: lines[i].text,
                    fontSize: lines[i].primary ? 23 : 15,
                    fontWeight:
                        lines[i].primary ? FontWeight.w600 : FontWeight.w500,
                    textColor: lines[i].primary
                        ? Colors.white
                        : const Color(0xFFE6ECF5),
                  ),
                ],
                if (seg.status == SubtitleStatus.fallbackRaw &&
                    !hasZh &&
                    layout != BilingualLayout.zhOnly)
                  const Padding(
                    padding: EdgeInsets.only(top: 3),
                    child: _OutlinedSubtitleText(
                      text: '离线译文降级 · 已保留日语原文',
                      fontSize: 11,
                      fontWeight: FontWeight.w500,
                      textColor: Color(0xFFFBBF24),
                    ),
                  ),
              ],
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
      ..strokeWidth = 3.8
      ..strokeJoin = StrokeJoin.round
      ..color = Colors.black.withAlpha(232);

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
                color: Color(0xDD000000),
                blurRadius: 8,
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
    required this.recentVideos,
    required this.onOpenRecentVideo,
    required this.onRemoveRecentVideo,
    required this.onClearRecentVideos,
  });

  final VoidCallback onPickVideoFile;
  final VoidCallback onOpenModelManager;
  final bool isBundleReady;
  final List<RecentVideoEntry> recentVideos;
  final ValueChanged<String> onOpenRecentVideo;
  final ValueChanged<String> onRemoveRecentVideo;
  final VoidCallback onClearRecentVideos;

  @override
  Widget build(BuildContext context) {
    final statusColor =
        isBundleReady ? CinemaColors.emerald : CinemaColors.amber;

    return ColoredBox(
      color: Colors.transparent,
      child: Stack(
        fit: StackFit.expand,
        children: [
          // Soft luminous top-left azure pastel-glass radial orb
          IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: RadialGradient(
                  center: const Alignment(-0.32, -0.26),
                  radius: 0.62,
                  colors: [
                    CinemaColors.sky.withAlpha(46),
                    CinemaColors.sky.withAlpha(0),
                  ],
                ),
              ),
            ),
          ),
          // Soft luminous bottom-right mint pastel-glass radial orb
          IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: RadialGradient(
                  center: const Alignment(0.34, 0.28),
                  radius: 0.58,
                  colors: [
                    const Color(0xFF10D69A).withAlpha(40),
                    const Color(0xFF10D69A).withAlpha(0),
                  ],
                ),
              ),
            ),
          ),
          Center(
            child: SingleChildScrollView(
              padding: const EdgeInsets.fromLTRB(24, 42, 24, 24),
              child: ConstrainedBox(
                constraints: BoxConstraints(
                  maxWidth: recentVideos.isEmpty ? 420 : 460,
                ),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    LiquidGlassSurface(
                      borderRadius: 28,
                      blurSigma: 36,
                      tintColor: const Color(0xBAFFFFFF),
                      padding: EdgeInsets.symmetric(
                        horizontal: 34,
                        vertical: recentVideos.isEmpty ? 32 : 24,
                      ),
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Container(
                            width: 56,
                            height: 56,
                            decoration: BoxDecoration(
                              shape: BoxShape.circle,
                              gradient: LinearGradient(
                                begin: Alignment.topLeft,
                                end: Alignment.bottomRight,
                                colors: [
                                  Colors.white.withAlpha(245),
                                  const Color(0xFFEAF3FF).withAlpha(215),
                                ],
                              ),
                              border: Border.all(
                                color: Colors.white,
                                width: 1.2,
                              ),
                              boxShadow: [
                                BoxShadow(
                                  color: CinemaColors.sky.withAlpha(42),
                                  blurRadius: 20,
                                  offset: const Offset(0, 6),
                                ),
                                const BoxShadow(
                                  color: Color(0x160F172A),
                                  blurRadius: 8,
                                  offset: Offset(0, 2),
                                ),
                              ],
                            ),
                            child: ShaderMask(
                              blendMode: BlendMode.srcIn,
                              shaderCallback: (bounds) => const LinearGradient(
                                begin: Alignment.topLeft,
                                end: Alignment.bottomRight,
                                colors: [
                                  CinemaColors.sky,
                                  Color(0xFF10B981),
                                ],
                              ).createShader(bounds),
                              child: const Icon(
                                Icons.play_arrow_rounded,
                                size: 30,
                                color: Colors.white,
                              ),
                            ),
                          ),
                          const SizedBox(height: 16),
                          const Text(
                            '拖入日语视频开始播放',
                            textAlign: TextAlign.center,
                            style: TextStyle(
                              fontSize: 18,
                              fontWeight: FontWeight.w600,
                              color: CinemaColors.textPrimary,
                              letterSpacing: 0.2,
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
                          const SizedBox(height: 22),
                          Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              DecoratedBox(
                                decoration: BoxDecoration(
                                  borderRadius: BorderRadius.circular(999),
                                  boxShadow: [
                                    BoxShadow(
                                      color: CinemaColors.sky.withAlpha(72),
                                      blurRadius: 18,
                                      offset: const Offset(0, 5),
                                    ),
                                  ],
                                ),
                                child: FilledButton.icon(
                                  onPressed: onPickVideoFile,
                                  style: FilledButton.styleFrom(
                                    backgroundColor: CinemaColors.sky,
                                    foregroundColor: Colors.white,
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 20,
                                      vertical: 11,
                                    ),
                                    shape: RoundedRectangleBorder(
                                      borderRadius: BorderRadius.circular(999),
                                    ),
                                  ),
                                  icon: const Icon(
                                    Icons.folder_open_rounded,
                                    size: 17,
                                  ),
                                  label: const Text(
                                    '打开视频',
                                    style:
                                        TextStyle(fontWeight: FontWeight.w600),
                                  ),
                                ),
                              ),
                              const SizedBox(width: 10),
                              OutlinedButton.icon(
                                onPressed: onOpenModelManager,
                                style: OutlinedButton.styleFrom(
                                  backgroundColor: Colors.white.withAlpha(175),
                                  foregroundColor: CinemaColors.textPrimary,
                                  side: const BorderSide(
                                    color: Colors.white,
                                    width: 1.0,
                                  ),
                                  padding: const EdgeInsets.symmetric(
                                    horizontal: 18,
                                    vertical: 11,
                                  ),
                                  shape: RoundedRectangleBorder(
                                    borderRadius: BorderRadius.circular(999),
                                  ),
                                ),
                                icon: Container(
                                  width: 7.5,
                                  height: 7.5,
                                  decoration: BoxDecoration(
                                    color: statusColor,
                                    shape: BoxShape.circle,
                                    boxShadow: [
                                      BoxShadow(
                                        color: statusColor.withAlpha(165),
                                        blurRadius: 7,
                                      ),
                                    ],
                                  ),
                                ),
                                label:
                                    Text(isBundleReady ? '模型已就绪' : '下载离线模型'),
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                    if (recentVideos.isNotEmpty) ...[
                      const SizedBox(height: 14),
                      LiquidGlassSurface(
                        borderRadius: 22,
                        blurSigma: 32,
                        tintColor: const Color(0xB2FFFFFF),
                        padding: const EdgeInsets.fromLTRB(16, 13, 16, 14),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            Row(
                              children: [
                                const Icon(
                                  Icons.history_rounded,
                                  size: 14.5,
                                  color: CinemaColors.sky,
                                ),
                                const SizedBox(width: 6),
                                const Text(
                                  '最近播放',
                                  style: TextStyle(
                                    fontSize: 12.5,
                                    fontWeight: FontWeight.w600,
                                    color: CinemaColors.textPrimary,
                                  ),
                                ),
                                const Spacer(),
                                InkWell(
                                  borderRadius: BorderRadius.circular(6),
                                  onTap: onClearRecentVideos,
                                  child: const Padding(
                                    padding: EdgeInsets.symmetric(
                                      horizontal: 6,
                                      vertical: 2,
                                    ),
                                    child: Text(
                                      '清空',
                                      style: TextStyle(
                                        fontSize: 11.5,
                                        color: CinemaColors.textMuted,
                                      ),
                                    ),
                                  ),
                                ),
                              ],
                            ),
                            const SizedBox(height: 9),
                            ConstrainedBox(
                              constraints: const BoxConstraints(maxHeight: 220),
                              child: ListView.separated(
                                shrinkWrap: true,
                                itemCount: recentVideos.length,
                                separatorBuilder: (_, __) =>
                                    const SizedBox(height: 6),
                                itemBuilder: (context, index) {
                                  final entry = recentVideos[index];
                                  return RecentVideoListItem(
                                    entry: entry,
                                    compact: true,
                                    onTap: () =>
                                        onOpenRecentVideo(entry.filePath),
                                    onRemove: () =>
                                        onRemoveRecentVideo(entry.filePath),
                                  );
                                },
                              ),
                            ),
                          ],
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ),
        ],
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
                  color: const Color(0xFF60A5FA).withAlpha(28),
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(
                    color: const Color(0xFF60A5FA).withAlpha(105),
                  ),
                ),
                child: Text(
                  '离线交互演示模式 · 切片 #${(chunkIdx ?? 0) + 1} (${chunk?.state.label ?? "就绪"})',
                  style: const TextStyle(
                    fontSize: 11.5,
                    fontWeight: FontWeight.w600,
                    color: Color(0xFF93C5FD),
                  ),
                ),
              ),
              const SizedBox(height: 14),
              Text(
                controller.session?.fileName ?? 'Demo Video',
                style: TextStyle(
                  fontSize: 20,
                  fontWeight: FontWeight.w500,
                  color: Colors.white.withAlpha(235),
                  letterSpacing: 0.4,
                ),
              ),
              const SizedBox(height: 8),
              Text(
                '拖入任意本地视频文件即可切换为 libmpv 硬件解码播放',
                style: TextStyle(
                  fontSize: 12.5,
                  color: Colors.white.withAlpha(165),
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

    return LiquidGlassPill(
      blurSigma: 28,
      tintColor: CinemaColors.glassSurfaceDense,
      accentColor: accent,
      padding: const EdgeInsets.symmetric(horizontal: 15, vertical: 8),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Container(
            width: 7.5,
            height: 7.5,
            decoration: BoxDecoration(
              color: accent,
              shape: BoxShape.circle,
              boxShadow: [
                BoxShadow(
                  color: accent.withAlpha(170),
                  blurRadius: 8,
                ),
              ],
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
                fontWeight: FontWeight.w500,
                color: CinemaColors.textPrimary,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
