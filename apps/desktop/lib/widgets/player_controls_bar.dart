import 'dart:ui';

import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';
import 'ai_subtitle_popover.dart';
import 'coverage_seek_bar.dart';

/// Auto-hiding frosted cinema bottom control dock featuring the 3px subtitle
/// coverage heat bar, playback transport, AI Subtitle Status Capsule popover,
/// Dialogue Boost EQ toggle, volume slider, speed picker, sidebar & fullscreen.
class PlayerControlsBar extends StatefulWidget {
  const PlayerControlsBar({
    super.key,
    required this.visible,
    required this.onOpenModelManager,
    this.onInteractionChanged,
  });

  final bool visible;
  final VoidCallback onOpenModelManager;
  final ValueChanged<bool>? onInteractionChanged;

  @override
  State<PlayerControlsBar> createState() => _PlayerControlsBarState();
}

class _PlayerControlsBarState extends State<PlayerControlsBar> {
  final LayerLink _capsuleLink = LayerLink();
  OverlayEntry? _popoverEntry;
  bool _isHoveringBar = false;

  static const List<double> _speedOptions = <double>[
    0.5,
    0.75,
    1.0,
    1.25,
    1.5,
    2.0,
    2.5,
    3.0,
  ];

  bool get _isPopoverOpen => _popoverEntry != null;

  void _togglePopover() {
    if (_isPopoverOpen) {
      _closePopover();
    } else {
      _openPopover();
    }
  }

  void _openPopover() {
    if (_popoverEntry != null) return;
    final overlay = Overlay.of(context);
    final controller = context.read<PlayerController>();

    _popoverEntry = OverlayEntry(
      builder: (overlayContext) {
        return Stack(
          children: [
            Positioned.fill(
              child: GestureDetector(
                behavior: HitTestBehavior.translucent,
                onTap: _closePopover,
              ),
            ),
            CompositedTransformFollower(
              link: _capsuleLink,
              showWhenUnlinked: false,
              targetAnchor: Alignment.topCenter,
              followerAnchor: Alignment.bottomCenter,
              offset: const Offset(0, -12),
              child: Material(
                type: MaterialType.transparency,
                child: ChangeNotifierProvider<PlayerController>.value(
                  value: controller,
                  child: AiSubtitlePopover(
                    onClose: _closePopover,
                    onOpenModelManager: widget.onOpenModelManager,
                  ),
                ),
              ),
            ),
          ],
        );
      },
    );

    overlay.insert(_popoverEntry!);
    widget.onInteractionChanged?.call(true);
    setState(() {});
  }

  void _closePopover() {
    _popoverEntry?.remove();
    _popoverEntry = null;
    widget.onInteractionChanged?.call(_isHoveringBar);
    if (mounted) {
      setState(() {});
    }
  }

  @override
  void dispose() {
    _popoverEntry?.remove();
    _popoverEntry = null;
    super.dispose();
  }

  String _formatRate(double rate) {
    final formatted = rate == rate.roundToDouble()
        ? rate.toStringAsFixed(1)
        : rate.toStringAsFixed(2);
    return '${formatted}x';
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final cfg = controller.config;
    final shouldShow = widget.visible || _isPopoverOpen || !controller.hasMedia;

    return IgnorePointer(
      ignoring: !shouldShow,
      child: AnimatedOpacity(
        opacity: shouldShow ? 1.0 : 0.0,
        duration: const Duration(milliseconds: 220),
        curve: Curves.easeOutCubic,
        child: MouseRegion(
          onEnter: (_) {
            _isHoveringBar = true;
            widget.onInteractionChanged?.call(true);
          },
          onExit: (_) {
            _isHoveringBar = false;
            widget.onInteractionChanged?.call(_isPopoverOpen);
          },
          child: Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 14),
            child: ClipRRect(
              borderRadius: BorderRadius.circular(16),
              child: BackdropFilter(
                filter: ImageFilter.blur(sigmaX: 20, sigmaY: 20),
                child: Container(
                  padding: const EdgeInsets.fromLTRB(14, 4, 14, 10),
                  decoration: BoxDecoration(
                    color: CinemaColors.surfaceGlass,
                    borderRadius: BorderRadius.circular(16),
                    border: Border.all(color: CinemaColors.borderSubtle),
                    boxShadow: const [
                      BoxShadow(
                        color: Color(0x88000000),
                        blurRadius: 24,
                        offset: Offset(0, 8),
                      ),
                    ],
                  ),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      // Signature 3px Coverage Heat Bar + Seek Bar
                      CoverageSeekBar(
                        position: controller.position,
                        duration: controller.duration,
                        coverage: controller.coverage,
                        aiEnabled: cfg.enabled,
                        onSeek: controller.onSeek,
                        onScrubStart: () =>
                            widget.onInteractionChanged?.call(true),
                        onScrubEnd: () => widget.onInteractionChanged
                            ?.call(_isHoveringBar || _isPopoverOpen),
                      ),
                      const SizedBox(height: 6),

                      // Main transport & utility controls row
                      Row(
                        children: [
                          // Play / Pause
                          _TransportIconButton(
                            icon: controller.isPlaying
                                ? Icons.pause_rounded
                                : Icons.play_arrow_rounded,
                            tooltip: controller.isPlaying
                                ? '暂停 (Space)'
                                : '播放 (Space)',
                            iconSize: 24,
                            emphasized: true,
                            onPressed: controller.hasMedia
                                ? controller.togglePlayPause
                                : null,
                          ),
                          const SizedBox(width: 10),

                          // Monospace Timecode
                          Text(
                            '${formatTimestampMs(controller.position.inMilliseconds)}'
                            ' / '
                            '${formatTimestampMs(controller.duration.inMilliseconds)}',
                            style: const TextStyle(
                              fontSize: 12,
                              color: CinemaColors.textSecondary,
                              fontFeatures: [FontFeature.tabularFigures()],
                            ),
                          ),

                          const Spacer(),

                          // AI Subtitle Status Capsule: [✨ 离线字幕: 均衡 | 38%]
                          CompositedTransformTarget(
                            link: _capsuleLink,
                            child: _AiStatusCapsule(
                              enabled: cfg.enabled,
                              presetShortLabel: cfg.preset.shortLabel,
                              completionPercent: controller.completionPercent,
                              isProcessing: controller.isAiProcessing,
                              isOpen: _isPopoverOpen,
                              onTap: _togglePopover,
                            ),
                          ),

                          const SizedBox(width: 8),

                          // Dialogue Boost EQ Toggle
                          _TransportIconButton(
                            icon: Icons.graphic_eq_rounded,
                            tooltip: controller.dialogueBoostEnabled
                                ? '人声增强 EQ：已开启'
                                : '人声增强 EQ：已关闭',
                            active: controller.dialogueBoostEnabled,
                            activeColor: CinemaColors.sky,
                            onPressed: controller.toggleDialogueBoost,
                          ),

                          const SizedBox(width: 4),

                          // Volume mute + compact inline slider
                          _TransportIconButton(
                            icon: controller.isMuted || controller.volume <= 0
                                ? Icons.volume_off_rounded
                                : (controller.volume < 50
                                    ? Icons.volume_down_rounded
                                    : Icons.volume_up_rounded),
                            tooltip: controller.isMuted ? '取消静音' : '静音',
                            onPressed: controller.toggleMute,
                          ),
                          SizedBox(
                            width: 66,
                            child: Slider(
                              value: controller.volume,
                              min: 0,
                              max: 100,
                              onChanged: controller.setVolume,
                            ),
                          ),

                          const SizedBox(width: 4),

                          // Playback Speed Picker (0.5x - 3.0x)
                          PopupMenuButton<double>(
                            tooltip: '播放倍速',
                            color: CinemaColors.surfaceElevated,
                            surfaceTintColor: Colors.transparent,
                            shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(10),
                              side: const BorderSide(
                                color: CinemaColors.borderSubtle,
                              ),
                            ),
                            initialValue: controller.playbackRate,
                            onSelected: controller.setPlaybackRate,
                            itemBuilder: (context) {
                              return _speedOptions.map((rate) {
                                final selected =
                                    (controller.playbackRate - rate).abs() <
                                        0.01;
                                return PopupMenuItem<double>(
                                  value: rate,
                                  height: 34,
                                  child: Row(
                                    children: [
                                      SizedBox(
                                        width: 18,
                                        child: selected
                                            ? const Icon(
                                                Icons.check_rounded,
                                                size: 15,
                                                color: CinemaColors.emerald,
                                              )
                                            : null,
                                      ),
                                      Text(
                                        _formatRate(rate),
                                        style: TextStyle(
                                          fontSize: 12.5,
                                          fontWeight: selected
                                              ? FontWeight.w600
                                              : FontWeight.w400,
                                          color: selected
                                              ? CinemaColors.emerald
                                              : CinemaColors.textPrimary,
                                        ),
                                      ),
                                    ],
                                  ),
                                );
                              }).toList();
                            },
                            child: Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 8,
                                vertical: 5,
                              ),
                              decoration: BoxDecoration(
                                color: Colors.white.withAlpha(10),
                                borderRadius: BorderRadius.circular(7),
                              ),
                              child: Text(
                                _formatRate(controller.playbackRate),
                                style: const TextStyle(
                                  fontSize: 11.5,
                                  fontWeight: FontWeight.w600,
                                  color: CinemaColors.textPrimary,
                                  fontFeatures: [FontFeature.tabularFigures()],
                                ),
                              ),
                            ),
                          ),

                          const SizedBox(width: 4),

                          // Fullscreen Toggle
                          _TransportIconButton(
                            icon: controller.isFullscreen
                                ? Icons.fullscreen_exit_rounded
                                : Icons.fullscreen_rounded,
                            tooltip: controller.isFullscreen ? '退出全屏' : '全屏播放',
                            onPressed: controller.toggleFullscreen,
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _AiStatusCapsule extends StatelessWidget {
  const _AiStatusCapsule({
    required this.enabled,
    required this.presetShortLabel,
    required this.completionPercent,
    required this.isProcessing,
    required this.isOpen,
    required this.onTap,
  });

  final bool enabled;
  final String presetShortLabel;
  final int completionPercent;
  final bool isProcessing;
  final bool isOpen;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final borderColor = isOpen
        ? CinemaColors.emerald
        : enabled
            ? CinemaColors.emerald.withAlpha(110)
            : CinemaColors.borderSubtle;

    final bgColor = enabled
        ? CinemaColors.emerald.withAlpha(isOpen ? 46 : 26)
        : Colors.white.withAlpha(10);

    final label = enabled
        ? '离线字幕: $presetShortLabel | $completionPercent%'
        : '离线字幕: 已关闭';

    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(999),
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 160),
        padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 6),
        decoration: BoxDecoration(
          color: bgColor,
          borderRadius: BorderRadius.circular(999),
          border: Border.all(color: borderColor),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              Icons.auto_awesome_rounded,
              size: 13.5,
              color: enabled ? CinemaColors.emerald : CinemaColors.textMuted,
            ),
            const SizedBox(width: 5),
            Text(
              label,
              style: TextStyle(
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
                color:
                    enabled ? CinemaColors.textPrimary : CinemaColors.textMuted,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
            if (isProcessing) ...[
              const SizedBox(width: 6),
              const SizedBox(
                width: 9,
                height: 9,
                child: CircularProgressIndicator(
                  strokeWidth: 1.6,
                  color: CinemaColors.sky,
                ),
              ),
            ],
            const SizedBox(width: 3),
            Icon(
              isOpen
                  ? Icons.keyboard_arrow_down_rounded
                  : Icons.keyboard_arrow_up_rounded,
              size: 15,
              color: CinemaColors.textSecondary,
            ),
          ],
        ),
      ),
    );
  }
}

class _TransportIconButton extends StatelessWidget {
  const _TransportIconButton({
    required this.icon,
    required this.tooltip,
    required this.onPressed,
    this.iconSize = 20,
    this.emphasized = false,
    this.active = false,
    this.activeColor = CinemaColors.emerald,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback? onPressed;
  final double iconSize;
  final bool emphasized;
  final bool active;
  final Color activeColor;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      child: InkWell(
        onTap: onPressed,
        borderRadius: BorderRadius.circular(8),
        child: Container(
          width: emphasized ? 36 : 32,
          height: emphasized ? 36 : 32,
          decoration: BoxDecoration(
            color: emphasized
                ? Colors.white.withAlpha(20)
                : (active ? activeColor.withAlpha(34) : Colors.transparent),
            borderRadius: BorderRadius.circular(8),
          ),
          alignment: Alignment.center,
          child: Icon(
            icon,
            size: iconSize,
            color: onPressed == null
                ? CinemaColors.textMuted.withAlpha(110)
                : active
                    ? activeColor
                    : CinemaColors.textPrimary,
          ),
        ),
      ),
    );
  }
}
