import 'dart:io';

import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';
import 'liquid_glass.dart';

/// Bright Apple Liquid Glass modal dialog listing recently opened videos
/// with progress indicators, one-click resume, per-item removal, and clear-all.
class RecentVideosDialog extends StatelessWidget {
  const RecentVideosDialog({super.key});

  static Future<void> show(BuildContext context) {
    return showDialog<void>(
      context: context,
      barrierColor: const Color(0x380F172A),
      builder: (_) => const RecentVideosDialog(),
    );
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final items = controller.recentVideos;
    final currentPath = controller.session?.filePath;

    return Dialog(
      backgroundColor: Colors.transparent,
      elevation: 0,
      insetPadding: const EdgeInsets.symmetric(horizontal: 28, vertical: 32),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 480, maxHeight: 520),
        child: LiquidGlassSurface(
          borderRadius: 24,
          blurSigma: 36,
          tintColor: const Color(0xDCF8FBFF),
          padding: const EdgeInsets.fromLTRB(20, 18, 20, 16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Header
              Row(
                children: [
                  Container(
                    width: 28,
                    height: 28,
                    decoration: BoxDecoration(
                      color: CinemaColors.sky.withAlpha(24),
                      borderRadius: BorderRadius.circular(9),
                    ),
                    child: const Icon(
                      Icons.history_rounded,
                      size: 16,
                      color: CinemaColors.sky,
                    ),
                  ),
                  const SizedBox(width: 10),
                  const Text(
                    '最近播放',
                    style: TextStyle(
                      fontSize: 15,
                      fontWeight: FontWeight.w600,
                      color: CinemaColors.textPrimary,
                    ),
                  ),
                  if (items.isNotEmpty) ...[
                    const SizedBox(width: 7),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 7,
                        vertical: 1.5,
                      ),
                      decoration: BoxDecoration(
                        color: const Color(0x140F172A),
                        borderRadius: BorderRadius.circular(999),
                      ),
                      child: Text(
                        '${items.length}',
                        style: const TextStyle(
                          fontSize: 11,
                          fontWeight: FontWeight.w600,
                          color: CinemaColors.textSecondary,
                        ),
                      ),
                    ),
                  ],
                  const Spacer(),
                  if (items.isNotEmpty)
                    TextButton(
                      onPressed: controller.clearRecentVideos,
                      style: TextButton.styleFrom(
                        foregroundColor: CinemaColors.textMuted,
                        padding: const EdgeInsets.symmetric(
                          horizontal: 10,
                          vertical: 4,
                        ),
                        minimumSize: Size.zero,
                        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                      ),
                      child: const Text(
                        '清空',
                        style: TextStyle(fontSize: 12),
                      ),
                    ),
                  const SizedBox(width: 4),
                  LiquidGlassIconButton(
                    icon: Icons.close_rounded,
                    tooltip: '关闭',
                    size: 26,
                    iconSize: 15,
                    onTap: () => Navigator.of(context).pop(),
                  ),
                ],
              ),
              if (controller.config.incognitoMode) ...[
                const SizedBox(height: 10),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 11,
                    vertical: 7,
                  ),
                  decoration: BoxDecoration(
                    color: CinemaColors.violet.withAlpha(18),
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(
                      color: CinemaColors.violet.withAlpha(55),
                      width: 0.8,
                    ),
                  ),
                  child: const Row(
                    children: [
                      Icon(
                        Icons.visibility_off_outlined,
                        size: 14,
                        color: CinemaColors.violet,
                      ),
                      SizedBox(width: 7),
                      Expanded(
                        child: Text(
                          '无痕模式已开启，新打开的视频不会被记入播放历史',
                          style: TextStyle(
                            fontSize: 11.5,
                            color: CinemaColors.textSecondary,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ],
              const SizedBox(height: 12),
              if (items.isEmpty)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 34),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Icon(
                        Icons.movie_outlined,
                        size: 32,
                        color: CinemaColors.textMuted.withAlpha(150),
                      ),
                      const SizedBox(height: 8),
                      const Text(
                        '暂无打开视频记录',
                        style: TextStyle(
                          fontSize: 13,
                          color: CinemaColors.textMuted,
                        ),
                      ),
                    ],
                  ),
                )
              else
                Flexible(
                  child: ListView.separated(
                    shrinkWrap: true,
                    itemCount: items.length,
                    separatorBuilder: (_, __) => const SizedBox(height: 6),
                    itemBuilder: (context, index) {
                      final entry = items[index];
                      return RecentVideoListItem(
                        entry: entry,
                        isPlayingCurrent: currentPath == entry.filePath,
                        onTap: () {
                          Navigator.of(context).pop();
                          controller.openVideo(entry.filePath);
                        },
                        onRemove: () =>
                            controller.removeRecentVideo(entry.filePath),
                      );
                    },
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Reusable Liquid Glass recent-video row used in both the welcome stage
/// and the `RecentVideosDialog` popover.
class RecentVideoListItem extends StatefulWidget {
  const RecentVideoListItem({
    super.key,
    required this.entry,
    required this.onTap,
    required this.onRemove,
    this.isPlayingCurrent = false,
    this.compact = false,
  });

  final RecentVideoEntry entry;
  final VoidCallback onTap;
  final VoidCallback onRemove;
  final bool isPlayingCurrent;
  final bool compact;

  @override
  State<RecentVideoListItem> createState() => _RecentVideoListItemState();
}

class _RecentVideoListItemState extends State<RecentVideoListItem> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final entry = widget.entry;
    final exists = File(entry.filePath).existsSync();
    final progress = entry.progressRatio;
    final folder = entry.parentFolderName;

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          padding: EdgeInsets.symmetric(
            horizontal: widget.compact ? 11 : 12,
            vertical: widget.compact ? 8 : 9,
          ),
          decoration: BoxDecoration(
            color: widget.isPlayingCurrent
                ? CinemaColors.sky.withAlpha(22)
                : _hovered
                    ? Colors.white.withAlpha(195)
                    : Colors.white.withAlpha(115),
            borderRadius: BorderRadius.circular(12),
            border: Border.all(
              color: widget.isPlayingCurrent
                  ? CinemaColors.sky.withAlpha(105)
                  : _hovered
                      ? Colors.white
                      : Colors.white.withAlpha(140),
              width: 0.85,
            ),
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Container(
                    width: 24,
                    height: 24,
                    decoration: BoxDecoration(
                      color: widget.isPlayingCurrent
                          ? CinemaColors.sky.withAlpha(32)
                          : exists
                              ? const Color(0x100F172A)
                              : CinemaColors.amber.withAlpha(28),
                      borderRadius: BorderRadius.circular(7),
                    ),
                    child: Icon(
                      widget.isPlayingCurrent
                          ? Icons.play_arrow_rounded
                          : exists
                              ? Icons.movie_creation_outlined
                              : Icons.warning_amber_rounded,
                      size: 14,
                      color: widget.isPlayingCurrent
                          ? CinemaColors.sky
                          : exists
                              ? CinemaColors.textSecondary
                              : CinemaColors.amber,
                    ),
                  ),
                  const SizedBox(width: 9),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(
                          entry.fileName,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: widget.compact ? 12 : 12.5,
                            fontWeight: widget.isPlayingCurrent
                                ? FontWeight.w600
                                : FontWeight.w500,
                            color: exists
                                ? CinemaColors.textPrimary
                                : CinemaColors.textMuted,
                          ),
                        ),
                        const SizedBox(height: 2),
                        Row(
                          children: [
                            Text(
                              exists ? entry.progressLabel : '文件不存在或已移动',
                              style: TextStyle(
                                fontSize: 10.5,
                                color: exists
                                    ? CinemaColors.textMuted
                                    : CinemaColors.amber,
                                fontFeatures: const [
                                  FontFeature.tabularFigures(),
                                ],
                              ),
                            ),
                            if (!widget.compact &&
                                exists &&
                                folder.isNotEmpty) ...[
                              const Text(
                                ' · ',
                                style: TextStyle(
                                  fontSize: 10.5,
                                  color: CinemaColors.textMuted,
                                ),
                              ),
                              Flexible(
                                child: Text(
                                  folder,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: const TextStyle(
                                    fontSize: 10.5,
                                    color: CinemaColors.textMuted,
                                  ),
                                ),
                              ),
                            ],
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 8),
                  if (_hovered)
                    Tooltip(
                      message: '移除记录',
                      child: InkWell(
                        borderRadius: BorderRadius.circular(999),
                        onTap: widget.onRemove,
                        child: const Padding(
                          padding: EdgeInsets.all(4),
                          child: Icon(
                            Icons.close_rounded,
                            size: 14,
                            color: CinemaColors.textMuted,
                          ),
                        ),
                      ),
                    )
                  else
                    Text(
                      entry.relativeTimeLabel,
                      style: const TextStyle(
                        fontSize: 10.5,
                        color: CinemaColors.textMuted,
                      ),
                    ),
                ],
              ),
              if (exists && progress > 0.005) ...[
                const SizedBox(height: 6),
                ClipRRect(
                  borderRadius: BorderRadius.circular(999),
                  child: SizedBox(
                    height: 2.5,
                    child: Stack(
                      fit: StackFit.expand,
                      children: [
                        const ColoredBox(color: Color(0x160F172A)),
                        FractionallySizedBox(
                          alignment: Alignment.centerLeft,
                          widthFactor: progress,
                          child: const DecoratedBox(
                            decoration: BoxDecoration(
                              gradient: LinearGradient(
                                colors: [
                                  CinemaColors.sky,
                                  CinemaColors.emerald,
                                ],
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
