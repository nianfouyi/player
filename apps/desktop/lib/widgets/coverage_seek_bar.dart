import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../models/player_models.dart';
import '../theme/cinema_theme.dart';
import 'liquid_glass.dart';

/// Hover / scrub preview state reported by [CoverageSeekBar] so parent docks can
/// render the floating tooltip cleanly above clipped glass surfaces.
class SeekHoverInfo {
  const SeekHoverInfo({
    required this.fraction,
    required this.barWidth,
    required this.timestampMs,
    this.chunkState,
  });

  final double fraction;
  final double barWidth;
  final int timestampMs;
  final CoverageState? chunkState;
}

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
    this.onHoverInfoChanged,
  });

  final Duration position;
  final Duration duration;
  final CoverageMap? coverage;
  final bool aiEnabled;
  final ValueChanged<Duration> onSeek;
  final VoidCallback? onScrubStart;
  final VoidCallback? onScrubEnd;
  final ValueChanged<SeekHoverInfo?>? onHoverInfoChanged;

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

  void _emitHoverInfo(double fraction, double barWidth) {
    final cb = widget.onHoverInfoChanged;
    if (cb == null) return;
    if (widget.duration <= Duration.zero) {
      cb(null);
      return;
    }
    final ms = _durationFromFraction(fraction).inMilliseconds;
    final chunkState =
        widget.aiEnabled ? widget.coverage?.chunkAtMs(ms)?.state : null;
    cb(SeekHoverInfo(
      fraction: fraction,
      barWidth: barWidth,
      timestampMs: ms,
      chunkState: chunkState,
    ));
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
          onEnter: (event) {
            final frac = _fractionFromLocalDx(event.localPosition.dx, barWidth);
            setState(() {
              _isHovering = true;
              _hoverFraction = frac;
            });
            _emitHoverInfo(frac, barWidth);
          },
          onExit: (_) {
            setState(() => _isHovering = false);
            if (!_isDragging) {
              widget.onHoverInfoChanged?.call(null);
            }
          },
          onHover: (event) {
            final frac = _fractionFromLocalDx(event.localPosition.dx, barWidth);
            setState(() {
              _hoverFraction = frac;
            });
            _emitHoverInfo(frac, barWidth);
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
              _emitHoverInfo(frac, barWidth);
            },
            onHorizontalDragUpdate: (details) {
              if (!_isDragging) return;
              final frac =
                  _fractionFromLocalDx(details.localPosition.dx, barWidth);
              setState(() {
                _dragFraction = frac;
                _hoverFraction = frac;
              });
              _emitHoverInfo(frac, barWidth);
            },
            onHorizontalDragEnd: (_) {
              if (!_isDragging) return;
              final target = _durationFromFraction(_dragFraction);
              setState(() => _isDragging = false);
              if (!_isHovering) {
                widget.onHoverInfoChanged?.call(null);
              }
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
              height: 22,
              width: barWidth,
              child: Stack(
                clipBehavior: Clip.none,
                alignment: Alignment.bottomLeft,
                children: [
                  // Inline hover tooltip (only used when parent isn't hosting it unclipped)
                  if (widget.onHoverInfoChanged == null &&
                      (_isHovering || _isDragging) &&
                      widget.duration > Duration.zero)
                    Positioned(
                      bottom: 22,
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
                        child: ConstrainedBox(
                          constraints: const BoxConstraints(minWidth: 112),
                          child: LiquidGlassPill(
                            blurSigma: 22,
                            padding: const EdgeInsets.symmetric(
                              horizontal: 11,
                              vertical: 5,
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
                                    fontFeatures: [
                                      FontFeature.tabularFigures(),
                                    ],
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

    // 1. Compact 3px Subtitle Coverage Heat Bar directly above playback track
    const heatBarHeight = 3.0;
    final heatBarTop = size.height - 14.5;
    final heatRect = Rect.fromLTWH(0, heatBarTop, width, heatBarHeight);

    canvas.save();
    canvas.clipRRect(
      RRect.fromRectAndRadius(heatRect, const Radius.circular(1.75)),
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
    final trackHeight = isInteractiveActive ? 4.0 : 3.0;
    final trackTop = size.height - 7.5 - trackHeight / 2;
    final trackRRect = RRect.fromRectAndRadius(
      Rect.fromLTWH(0, trackTop, width, trackHeight),
      Radius.circular(trackHeight / 2),
    );
    canvas.drawRRect(
      trackRRect,
      Paint()..color = const Color(0x280F172A),
    );

    // Subtle hover preview fill
    if (hoverFraction != null) {
      final hoverWidth = (hoverFraction! * width).clamp(0.0, width);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(0, trackTop, hoverWidth, trackHeight),
          Radius.circular(trackHeight / 2),
        ),
        Paint()..color = const Color(0x420F172A),
      );
    }

    // Active playback fill
    final playedWidth = (progressFraction * width).clamp(0.0, width);
    canvas.drawRRect(
      RRect.fromRectAndRadius(
        Rect.fromLTWH(0, trackTop, playedWidth, trackHeight),
        Radius.circular(trackHeight / 2),
      ),
      Paint()..color = CinemaColors.sky,
    );

    // Playhead thumb
    final thumbRadius = isInteractiveActive ? 5.5 : 4.0;
    final thumbCenter = Offset(playedWidth, trackTop + trackHeight / 2);
    if (isInteractiveActive) {
      canvas.drawCircle(
        thumbCenter,
        thumbRadius + 4.5,
        Paint()
          ..color = CinemaColors.sky.withAlpha(65)
          ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 4),
      );
    }
    canvas.drawCircle(
      thumbCenter + const Offset(0, 1),
      thumbRadius,
      Paint()
        ..color = const Color(0x220F172A)
        ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 2.5),
    );
    canvas.drawCircle(
      thumbCenter,
      thumbRadius,
      Paint()..color = Colors.white,
    );
    canvas.drawCircle(
      thumbCenter,
      thumbRadius,
      Paint()
        ..color = CinemaColors.sky.withAlpha(150)
        ..style = PaintingStyle.stroke
        ..strokeWidth = 0.8,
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
