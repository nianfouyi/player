import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../models/player_models.dart';
import '../theme/cinema_theme.dart';

/// Custom cinema seek bar with the signature 3px subtitle coverage heat bar
/// rendered directly above the timeline track + floating hover timestamp tooltip.
class CoverageSeekBar extends StatefulWidget {
  const CoverageSeekBar({
    super.key,
    required this.position,
    required this.duration,
    required this.coverage,
    required this.aiEnabled,
    required this.onSeek,
    this.onScrubStart,
    this.onScrubEnd,
  });

  final Duration position;
  final Duration duration;
  final CoverageMap? coverage;
  final bool aiEnabled;
  final ValueChanged<Duration> onSeek;
  final VoidCallback? onScrubStart;
  final VoidCallback? onScrubEnd;

  @override
  State<CoverageSeekBar> createState() => _CoverageSeekBarState();
}

class _CoverageSeekBarState extends State<CoverageSeekBar>
    with SingleTickerProviderStateMixin {
  late final AnimationController _pulseController;
  bool _isHovering = false;
  bool _isDragging = false;
  double _hoverFraction = 0.0;
  double _dragFraction = 0.0;

  @override
  void initState() {
    super.initState();
    _pulseController = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 1100),
    )..repeat(reverse: true);
  }

  @override
  void dispose() {
    _pulseController.dispose();
    super.dispose();
  }

  double get _effectiveFraction {
    if (_isDragging) return _dragFraction;
    final totalMs = widget.duration.inMilliseconds;
    if (totalMs <= 0) return 0.0;
    return (widget.position.inMilliseconds / totalMs).clamp(0.0, 1.0);
  }

  double _fractionFromLocalDx(double dx, double width) {
    if (width <= 0) return 0.0;
    return (dx / width).clamp(0.0, 1.0);
  }

  Duration _durationFromFraction(double fraction) {
    final totalMs = widget.duration.inMilliseconds;
    if (totalMs <= 0) return Duration.zero;
    return Duration(milliseconds: (totalMs * fraction).round());
  }

  Color _stateColor(CoverageState state) {
    return switch (state) {
      CoverageState.pending => CinemaColors.covPending,
      CoverageState.processing => CinemaColors.covProcessing,
      CoverageState.ready => CinemaColors.covReady,
      CoverageState.noSpeech => CinemaColors.covNoSpeech,
      CoverageState.failed => CinemaColors.covFailed,
    };
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final barWidth = constraints.maxWidth;
        final hoverMs =
            (widget.duration.inMilliseconds * _hoverFraction).round();
        final hoverChunk = widget.coverage?.chunkAtMs(hoverMs);

        return MouseRegion(
          cursor: widget.duration > Duration.zero
              ? SystemMouseCursors.click
              : SystemMouseCursors.basic,
          onEnter: (_) => setState(() => _isHovering = true),
          onExit: (_) => setState(() => _isHovering = false),
          onHover: (event) {
            setState(() {
              _hoverFraction =
                  _fractionFromLocalDx(event.localPosition.dx, barWidth);
            });
          },
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onHorizontalDragStart: (details) {
              if (widget.duration <= Duration.zero) return;
              widget.onScrubStart?.call();
              final frac =
                  _fractionFromLocalDx(details.localPosition.dx, barWidth);
              setState(() {
                _isDragging = true;
                _dragFraction = frac;
                _hoverFraction = frac;
              });
            },
            onHorizontalDragUpdate: (details) {
              if (!_isDragging) return;
              final frac =
                  _fractionFromLocalDx(details.localPosition.dx, barWidth);
              setState(() {
                _dragFraction = frac;
                _hoverFraction = frac;
              });
            },
            onHorizontalDragEnd: (_) {
              if (!_isDragging) return;
              final target = _durationFromFraction(_dragFraction);
              setState(() => _isDragging = false);
              widget.onSeek(target);
              widget.onScrubEnd?.call();
            },
            onTapDown: (details) {
              if (widget.duration <= Duration.zero) return;
              final frac =
                  _fractionFromLocalDx(details.localPosition.dx, barWidth);
              widget.onSeek(_durationFromFraction(frac));
            },
            child: SizedBox(
              height: 36,
              width: barWidth,
              child: Stack(
                clipBehavior: Clip.none,
                alignment: Alignment.bottomLeft,
                children: [
                  // Floating hover / scrub tooltip above track
                  if ((_isHovering || _isDragging) &&
                      widget.duration > Duration.zero)
                    Positioned(
                      bottom: 28,
                      left: math.max(
                        0.0,
                        math.min(
                          barWidth - 138,
                          (_isDragging ? _dragFraction : _hoverFraction) *
                                  barWidth -
                              69,
                        ),
                      ),
                      child: IgnorePointer(
                        child: Container(
                          constraints: const BoxConstraints(minWidth: 112),
                          padding: const EdgeInsets.symmetric(
                            horizontal: 9,
                            vertical: 4,
                          ),
                          decoration: BoxDecoration(
                            color: CinemaColors.surfaceElevated.withAlpha(242),
                            borderRadius: BorderRadius.circular(7),
                            border:
                                Border.all(color: CinemaColors.borderSubtle),
                            boxShadow: const [
                              BoxShadow(
                                color: Color(0x66000000),
                                blurRadius: 10,
                                offset: Offset(0, 4),
                              ),
                            ],
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            mainAxisAlignment: MainAxisAlignment.center,
                            children: [
                              Text(
                                formatTimestampMs(
                                  _durationFromFraction(
                                    _isDragging
                                        ? _dragFraction
                                        : _hoverFraction,
                                  ).inMilliseconds,
                                ),
                                style: const TextStyle(
                                  fontSize: 11,
                                  fontWeight: FontWeight.w600,
                                  color: CinemaColors.textPrimary,
                                  fontFeatures: [FontFeature.tabularFigures()],
                                ),
                              ),
                              if (widget.aiEnabled && hoverChunk != null) ...[
                                const SizedBox(width: 6),
                                Container(
                                  width: 6,
                                  height: 6,
                                  decoration: BoxDecoration(
                                    color: _stateColor(hoverChunk.state),
                                    shape: BoxShape.circle,
                                  ),
                                ),
                                const SizedBox(width: 4),
                                Text(
                                  hoverChunk.state.label,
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

                  // 3px Subtitle Coverage Heat Bar + Playback Track
                  Positioned.fill(
                    child: AnimatedBuilder(
                      animation: _pulseController,
                      builder: (context, _) {
                        return CustomPaint(
                          painter: _CoverageTimelinePainter(
                            progressFraction: _effectiveFraction,
                            hoverFraction:
                                (_isHovering || _isDragging) ? _hoverFraction : null,
                            coverage: widget.aiEnabled ? widget.coverage : null,
                            pulseValue: _pulseController.value,
                            isInteractiveActive: _isHovering || _isDragging,
                          ),
                        );
                      },
                    ),
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _CoverageTimelinePainter extends CustomPainter {
  const _CoverageTimelinePainter({
    required this.progressFraction,
    required this.hoverFraction,
    required this.coverage,
    required this.pulseValue,
    required this.isInteractiveActive,
  });

  final double progressFraction;
  final double? hoverFraction;
  final CoverageMap? coverage;
  final double pulseValue;
  final bool isInteractiveActive;

  @override
  void paint(Canvas canvas, Size size) {
    final width = size.width;
    if (width <= 0) return;

    // 1. Signature 3px Subtitle Coverage Heat Bar directly above playback track
    const heatBarHeight = 3.0;
    final heatBarTop = size.height - 17.5;
    final heatRect = Rect.fromLTWH(0, heatBarTop, width, heatBarHeight);

    canvas.save();
    canvas.clipRRect(
      RRect.fromRectAndRadius(heatRect, const Radius.circular(1.5)),
    );

    final bgPaint = Paint()..color = CinemaColors.covPending;
    canvas.drawRect(heatRect, bgPaint);

    final map = coverage;
    if (map != null && map.durationMs > 0 && map.chunks.isNotEmpty) {
      for (final chunk in map.chunks) {
        final left = (chunk.startMs / map.durationMs).clamp(0.0, 1.0) * width;
        final right = (chunk.endMs / map.durationMs).clamp(0.0, 1.0) * width;
        if (right <= left) continue;

        final color = switch (chunk.state) {
          CoverageState.pending => CinemaColors.covPending,
          CoverageState.processing => Color.lerp(
              const Color(0xFF0284C7),
              const Color(0xFF7DD3FC),
              pulseValue,
            )!,
          CoverageState.ready => CinemaColors.covReady,
          CoverageState.noSpeech => CinemaColors.covNoSpeech,
          CoverageState.failed => CinemaColors.covFailed,
        };

        final segRect = Rect.fromLTRB(
          left,
          heatBarTop,
          math.max(left + 1.0, right - 0.75),
          heatBarTop + heatBarHeight,
        );
        canvas.drawRect(segRect, Paint()..color = color);
      }
    }
    canvas.restore();

    // 2. Main Playback Timeline Track directly underneath
    final trackHeight = isInteractiveActive ? 4.5 : 3.5;
    final trackTop = size.height - 10.0 - trackHeight / 2;
    final trackRRect = RRect.fromRectAndRadius(
      Rect.fromLTWH(0, trackTop, width, trackHeight),
      Radius.circular(trackHeight / 2),
    );
    canvas.drawRRect(
      trackRRect,
      Paint()..color = Colors.white.withAlpha(42),
    );

    // Subtle hover preview fill
    if (hoverFraction != null) {
      final hoverWidth = (hoverFraction! * width).clamp(0.0, width);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(0, trackTop, hoverWidth, trackHeight),
          Radius.circular(trackHeight / 2),
        ),
        Paint()..color = Colors.white.withAlpha(55),
      );
    }

    // Active playback fill
    final playedWidth = (progressFraction * width).clamp(0.0, width);
    canvas.drawRRect(
      RRect.fromRectAndRadius(
        Rect.fromLTWH(0, trackTop, playedWidth, trackHeight),
        Radius.circular(trackHeight / 2),
      ),
      Paint()..color = CinemaColors.textPrimary,
    );

    // Playhead thumb
    final thumbRadius = isInteractiveActive ? 6.5 : 4.5;
    final thumbCenter = Offset(playedWidth, trackTop + trackHeight / 2);
    if (isInteractiveActive) {
      canvas.drawCircle(
        thumbCenter,
        thumbRadius + 3.5,
        Paint()..color = CinemaColors.emerald.withAlpha(60),
      );
    }
    canvas.drawCircle(
      thumbCenter,
      thumbRadius,
      Paint()..color = Colors.white,
    );
  }

  @override
  bool shouldRepaint(covariant _CoverageTimelinePainter oldDelegate) {
    return oldDelegate.progressFraction != progressFraction ||
        oldDelegate.hoverFraction != hoverFraction ||
        oldDelegate.coverage != coverage ||
        oldDelegate.pulseValue != pulseValue ||
        oldDelegate.isInteractiveActive != isInteractiveActive;
  }
}
