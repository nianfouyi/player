import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';
import 'ai_subtitle_popover.dart';
import 'coverage_seek_bar.dart';
import 'liquid_glass.dart';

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
  SeekHoverInfo? _seekHoverInfo;

  Color _coverageStateColor(CoverageState state) {
    return switch (state) {
      CoverageState.pending => CinemaColors.covPending,
      CoverageState.processing => CinemaColors.covProcessing,
      CoverageState.ready => CinemaColors.covReady,
      CoverageState.noSpeech => CinemaColors.covNoSpeech,
      CoverageState.failed => CinemaColors.covFailed,
    };
  }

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
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 560),
                child: Stack(
                  clipBehavior: Clip.none,
                  children: [
                    LiquidGlassSurface(
                      borderRadius: 18,
                      blurSigma: 30,
                      tintColor: CinemaColors.glassSurface,
                      padding: const EdgeInsets.fromLTRB(12, 4, 12, 6),
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          // Compact 3px Coverage Heat Bar + Seek Bar
                          CoverageSeekBar(
                            position: controller.position,
                            duration: controller.duration,
                            coverage: controller.coverage,
                            aiEnabled: cfg.enabled,
                            onSeek: controller.onSeek,
                            onHoverInfoChanged: (info) {
                              if (mounted) {
                                setState(() => _seekHoverInfo = info);
                              }
                            },
                            onScrubStart: () =>
                                widget.onInteractionChanged?.call(true),
                            onScrubEnd: () => widget.onInteractionChanged
                                ?.call(_isHoveringBar || _isPopoverOpen),
                          ),
                          const SizedBox(height: 3),

                          // Compact transport & utility controls row
                          Row(
                            children: [
                              // Clean, harmonized Play / Pause icon button
                              LiquidGlassIconButton(
                                icon: controller.isPlaying
                                    ? Icons.pause_rounded
                                    : Icons.play_arrow_rounded,
                                tooltip: controller.isPlaying
                                    ? '暂停 (Space)'
                                    : '播放 (Space)',
                                size: 28,
                                iconSize: 20,
                                circular: true,
                                onTap: controller.hasMedia
                                    ? controller.togglePlayPause
                                    : null,
                              ),
                              const SizedBox(width: 8),

                          // Compact Monospace Timecode
                          Text(
                            '${formatTimestampMs(controller.position.inMilliseconds)}'
                            ' / '
                            '${formatTimestampMs(controller.duration.inMilliseconds)}',
                            style: const TextStyle(
                              fontSize: 11,
                              color: CinemaColors.textSecondary,
                              fontFeatures: [FontFeature.tabularFigures()],
                            ),
                          ),

                          const Spacer(),

                          // Compact AI Subtitle Capsule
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

                          const SizedBox(width: 6),

                          // Dialogue Boost EQ Toggle
                          LiquidGlassIconButton(
                            icon: Icons.graphic_eq_rounded,
                            tooltip: controller.dialogueBoostEnabled
                                ? '人声增强 EQ：已开启'
                                : '人声增强 EQ：已关闭',
                            size: 26,
                            iconSize: 15,
                            circular: true,
                            active: controller.dialogueBoostEnabled,
                            activeColor: CinemaColors.sky,
                            onTap: controller.toggleDialogueBoost,
                          ),

                          const SizedBox(width: 2),

                          // Volume mute + compact inline slider
                          LiquidGlassIconButton(
                            icon: controller.isMuted || controller.volume <= 0
                                ? Icons.volume_off_rounded
                                : (controller.volume < 50
                                    ? Icons.volume_down_rounded
                                    : Icons.volume_up_rounded),
                            tooltip: controller.isMuted ? '取消静音' : '静音',
                            size: 26,
                            iconSize: 15,
                            circular: true,
                            onTap: controller.toggleMute,
                          ),
                          SizedBox(
                            width: 50,
                            height: 24,
                            child: SliderTheme(
                              data: SliderTheme.of(context).copyWith(
                                trackHeight: 2.5,
                                thumbShape: const RoundSliderThumbShape(
                                  enabledThumbRadius: 4.5,
                                ),
                                overlayShape: const RoundSliderOverlayShape(
                                  overlayRadius: 9,
                                ),
                              ),
                              child: Slider(
                                value: controller.volume,
                                min: 0,
                                max: 100,
                                onChanged: controller.setVolume,
                              ),
                            ),
                          ),

                          const SizedBox(width: 4),

                          // Playback Speed Picker (0.5x - 3.0x)
                          PopupMenuButton<double>(
                            tooltip: '播放倍速',
                            color: const Color(0xF0FFFFFF),
                            surfaceTintColor: Colors.transparent,
                            shadowColor: const Color(0x280F172A),
                            shape: RoundedRectangleBorder(
                              borderRadius: BorderRadius.circular(14),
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
                                  height: 32,
                                  child: Row(
                                    children: [
                                      SizedBox(
                                        width: 18,
                                        child: selected
                                            ? const Icon(
                                                Icons.check_rounded,
                                                size: 14,
                                                color: CinemaColors.emerald,
                                              )
                                            : null,
                                      ),
                                      Text(
                                        _formatRate(rate),
                                        style: TextStyle(
                                          fontSize: 12,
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
                                horizontal: 7,
                                vertical: 3,
                              ),
                              decoration: BoxDecoration(
                                color: Colors.white.withAlpha(150),
                                borderRadius: BorderRadius.circular(999),
                                border: Border.all(
                                  color: Colors.white.withAlpha(220),
                                  width: 0.85,
                                ),
                              ),
                              child: Text(
                                _formatRate(controller.playbackRate),
                                style: const TextStyle(
                                  fontSize: 10.5,
                                  fontWeight: FontWeight.w600,
                                  color: CinemaColors.textPrimary,
                                  fontFeatures: [FontFeature.tabularFigures()],
                                ),
                              ),
                            ),
                          ),

                          const SizedBox(width: 2),

                          // Fullscreen Toggle
                          LiquidGlassIconButton(
                            icon: controller.isFullscreen
                                ? Icons.fullscreen_exit_rounded
                                : Icons.fullscreen_rounded,
                            tooltip: controller.isFullscreen ? '退出全屏' : '全屏播放',
                            size: 26,
                            iconSize: 15.5,
                            circular: true,
                            onTap: controller.toggleFullscreen,
                          ),
                        ],
                      ),
                    ],
                  ),
                ),

                    // Unclipped floating seek-preview Liquid Glass pill rendered ABOVE the dock
                    if (_seekHoverInfo != null && shouldShow)
                      Positioned(
                        bottom: 66,
                        left: math.max(
                          0.0,
                          math.min(
                            math.max(0.0, _seekHoverInfo!.barWidth - 108),
                            12 +
                                _seekHoverInfo!.fraction *
                                    _seekHoverInfo!.barWidth -
                                54,
                          ),
                        ),
                        child: IgnorePointer(
                          child: LiquidGlassPill(
                            blurSigma: 22,
                            tintColor: CinemaColors.glassSurfaceDense,
                            padding: const EdgeInsets.symmetric(
                              horizontal: 10,
                              vertical: 4.5,
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Text(
                                  formatTimestampMs(
                                    _seekHoverInfo!.timestampMs,
                                  ),
                                  style: const TextStyle(
                                    fontSize: 11,
                                    fontWeight: FontWeight.w600,
                                    color: CinemaColors.textPrimary,
                                    fontFeatures: [
                                      FontFeature.tabularFigures(),
                                    ],
                                  ),
                                ),
                                if (_seekHoverInfo!.chunkState != null) ...[
                                  const SizedBox(width: 6),
                                  Container(
                                    width: 6,
                                    height: 6,
                                    decoration: BoxDecoration(
                                      color: _coverageStateColor(
                                        _seekHoverInfo!.chunkState!,
                                      ),
                                      shape: BoxShape.circle,
                                    ),
                                  ),
                                  const SizedBox(width: 4),
                                  Text(
                                    _seekHoverInfo!.chunkState!.label,
                                    style: const TextStyle(
                                      fontSize: 10.5,
                                      color: CinemaColors.textSecondary,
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
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _AiStatusCapsule extends StatefulWidget {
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
  State<_AiStatusCapsule> createState() => _AiStatusCapsuleState();
}

class _AiStatusCapsuleState extends State<_AiStatusCapsule> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.enabled;
    final isOpen = widget.isOpen;

    final borderColor = enabled
        ? CinemaColors.emerald.withAlpha(isOpen ? 155 : (_hovered ? 138 : 120))
        : (isOpen || _hovered
            ? const Color(0x360F172A)
            : const Color(0x240F172A));

    final fillColor = enabled
        ? CinemaColors.emerald.withAlpha(isOpen ? 40 : (_hovered ? 30 : 22))
        : (isOpen || _hovered
            ? const Color(0x1C0F172A)
            : const Color(0x120F172A));

    final label = enabled
        ? 'AI 字幕 · ${widget.completionPercent}%'
        : 'AI 字幕 · 关';

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 160),
          curve: Curves.easeOutCubic,
          padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 3.5),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(999),
            color: fillColor,
            border: Border.all(color: borderColor, width: 0.85),
            boxShadow: (enabled || isOpen)
                ? [
                    BoxShadow(
                      color: enabled
                          ? CinemaColors.emerald.withAlpha(isOpen ? 40 : 18)
                          : const Color(0x140F172A),
                      blurRadius: isOpen ? 10 : 6,
                      spreadRadius: -2,
                    ),
                  ]
                : null,
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                Icons.auto_awesome_rounded,
                size: 12,
                color: enabled ? CinemaColors.emerald : CinemaColors.textMuted,
              ),
              const SizedBox(width: 4),
              Text(
                label,
                style: TextStyle(
                  fontSize: 10.5,
                  fontWeight: FontWeight.w600,
                  color: enabled
                      ? CinemaColors.textPrimary
                      : CinemaColors.textMuted,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
              if (widget.isProcessing) ...[
                const SizedBox(width: 5),
                const SizedBox(
                  width: 8,
                  height: 8,
                  child: CircularProgressIndicator(
                    strokeWidth: 1.4,
                    color: CinemaColors.sky,
                  ),
                ),
              ],
              const SizedBox(width: 2),
              Icon(
                isOpen
                    ? Icons.keyboard_arrow_down_rounded
                    : Icons.keyboard_arrow_up_rounded,
                size: 13.5,
                color: CinemaColors.textSecondary,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
