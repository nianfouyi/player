import 'dart:ui';

import 'package:flutter/material.dart';

import '../theme/cinema_theme.dart';

/// Core Bright Apple macOS 26 Light Liquid Glass surface:
/// - High-sigma frosted backdrop refraction (`BackdropFilter`)
/// - Luminous translucent crystal-white fill with subtle pearlescent top sheen
/// - Directional specular white-to-slate hairline rim (`_SpecularRimPainter`)
/// - Airy ambient elevation shadow
class LiquidGlassSurface extends StatelessWidget {
  const LiquidGlassSurface({
    super.key,
    required this.child,
    this.borderRadius = 22,
    this.blurSigma = 30,
    this.tintColor,
    this.accentColor,
    this.padding,
    this.width,
    this.height,
    this.elevationShadow = true,
    this.rimOpacity = 1.0,
  });

  final Widget child;
  final double borderRadius;
  final double blurSigma;
  final Color? tintColor;
  final Color? accentColor;
  final EdgeInsetsGeometry? padding;
  final double? width;
  final double? height;
  final bool elevationShadow;
  final double rimOpacity;

  @override
  Widget build(BuildContext context) {
    final radius = BorderRadius.circular(borderRadius);
    final baseTint = tintColor ?? CinemaColors.glassSurface;

    return Container(
      width: width,
      height: height,
      decoration: BoxDecoration(
        borderRadius: radius,
        boxShadow: elevationShadow
            ? const [
                BoxShadow(
                  color: Color(0x240F172A),
                  blurRadius: 30,
                  spreadRadius: -4,
                  offset: Offset(0, 12),
                ),
                BoxShadow(
                  color: Color(0x140F172A),
                  blurRadius: 8,
                  offset: Offset(0, 2),
                ),
              ]
            : null,
      ),
      child: ClipRRect(
        borderRadius: radius,
        child: BackdropFilter(
          filter: ImageFilter.blur(sigmaX: blurSigma, sigmaY: blurSigma),
          child: CustomPaint(
            foregroundPainter: _SpecularRimPainter(
              borderRadius: borderRadius,
              accentColor: accentColor,
              opacity: rimOpacity,
            ),
            child: DecoratedBox(
              decoration: BoxDecoration(
                borderRadius: radius,
                color: baseTint,
                gradient: LinearGradient(
                  begin: Alignment.topLeft,
                  end: Alignment.bottomRight,
                  stops: const [0.0, 0.38, 0.76, 1.0],
                  colors: [
                    Colors.white.withAlpha(168),
                    Colors.white.withAlpha(88),
                    accentColor != null
                        ? accentColor!.withAlpha(18)
                        : const Color(0x28DCEBFF),
                    Colors.white.withAlpha(115),
                  ],
                ),
              ),
              child: padding != null
                  ? Padding(padding: padding!, child: child)
                  : child,
            ),
          ),
        ),
      ),
    );
  }
}

/// Capsule-shaped Bright Liquid Glass container (`borderRadius: 999`) for floating
/// macOS 26 toolbar clusters, status capsules, and toast pills.
class LiquidGlassPill extends StatelessWidget {
  const LiquidGlassPill({
    super.key,
    required this.child,
    this.blurSigma = 26,
    this.tintColor,
    this.accentColor,
    this.padding,
    this.height,
    this.elevationShadow = true,
    this.rimOpacity = 1.0,
  });

  final Widget child;
  final double blurSigma;
  final Color? tintColor;
  final Color? accentColor;
  final EdgeInsetsGeometry? padding;
  final double? height;
  final bool elevationShadow;
  final double rimOpacity;

  @override
  Widget build(BuildContext context) {
    return LiquidGlassSurface(
      borderRadius: 999,
      blurSigma: blurSigma,
      tintColor: tintColor ?? CinemaColors.glassPill,
      accentColor: accentColor,
      padding: padding,
      height: height,
      elevationShadow: elevationShadow,
      rimOpacity: rimOpacity,
      child: child,
    );
  }
}

/// Interactive hover-luminous glass icon button calibrated for bright Liquid Glass chrome.
class LiquidGlassIconButton extends StatefulWidget {
  const LiquidGlassIconButton({
    super.key,
    required this.icon,
    required this.tooltip,
    required this.onTap,
    this.size = 32,
    this.iconSize = 17,
    this.active = false,
    this.emphasized = false,
    this.activeColor = CinemaColors.sky,
    this.badgeColor,
    this.circular = true,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback? onTap;
  final double size;
  final double iconSize;
  final bool active;
  final bool emphasized;
  final Color activeColor;
  final Color? badgeColor;
  final bool circular;

  @override
  State<LiquidGlassIconButton> createState() => _LiquidGlassIconButtonState();
}

class _LiquidGlassIconButtonState extends State<LiquidGlassIconButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final disabled = widget.onTap == null;
    final radius = BorderRadius.circular(widget.circular ? 999 : 10);

    final Color bgColor;
    final Color borderColor;
    if (widget.emphasized) {
      bgColor = _hovered
          ? Colors.white.withAlpha(225)
          : Colors.white.withAlpha(155);
      borderColor = Colors.white.withAlpha(_hovered ? 255 : 210);
    } else if (widget.active) {
      bgColor = widget.activeColor.withAlpha(_hovered ? 42 : 28);
      borderColor = widget.activeColor.withAlpha(110);
    } else if (_hovered && !disabled) {
      bgColor = Colors.white.withAlpha(185);
      borderColor = Colors.white.withAlpha(230);
    } else {
      bgColor = Colors.transparent;
      borderColor = Colors.transparent;
    }

    final iconColor = disabled
        ? CinemaColors.textMuted.withAlpha(110)
        : widget.emphasized
            ? CinemaColors.textPrimary
            : widget.active
                ? widget.activeColor
                : (_hovered
                    ? CinemaColors.textPrimary
                    : CinemaColors.textSecondary);

    return Tooltip(
      message: widget.tooltip,
      child: MouseRegion(
        cursor: disabled ? SystemMouseCursors.basic : SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 140),
            curve: Curves.easeOutCubic,
            width: widget.size,
            height: widget.size,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: bgColor,
              borderRadius: radius,
              border: Border.all(color: borderColor, width: 0.9),
              boxShadow: widget.emphasized
                  ? [
                      BoxShadow(
                        color: const Color(0xFF0F172A)
                            .withAlpha(_hovered ? 32 : 18),
                        blurRadius: 8,
                        offset: const Offset(0, 2),
                      ),
                    ]
                  : null,
            ),
            child: Stack(
              clipBehavior: Clip.none,
              children: [
                Icon(
                  widget.icon,
                  size: widget.iconSize,
                  color: iconColor,
                ),
                if (widget.badgeColor != null)
                  Positioned(
                    right: -2,
                    top: -2,
                    child: Container(
                      width: 6.5,
                      height: 6.5,
                      decoration: BoxDecoration(
                        color: widget.badgeColor,
                        shape: BoxShape.circle,
                        boxShadow: [
                          BoxShadow(
                            color: widget.badgeColor!.withAlpha(140),
                            blurRadius: 5,
                          ),
                        ],
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Bright Apple macOS 26 Liquid Glass segmented control with soft frosted recessed
/// track and crisp glowing white glass thumb pill.
class LiquidGlassSegmentedControl<T> extends StatelessWidget {
  const LiquidGlassSegmentedControl({
    super.key,
    required this.values,
    required this.selected,
    required this.labelBuilder,
    required this.onSelected,
    this.accentColor = CinemaColors.sky,
  });

  final List<T> values;
  final T selected;
  final String Function(T) labelBuilder;
  final ValueChanged<T> onSelected;
  final Color accentColor;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: const Color(0x140F172A),
        borderRadius: BorderRadius.circular(11),
        border: Border.all(color: Colors.white.withAlpha(140), width: 0.8),
      ),
      child: Row(
        children: values.map((item) {
          final active = item == selected;
          return Expanded(
            child: MouseRegion(
              cursor: SystemMouseCursors.click,
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: () => onSelected(item),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 170),
                  curve: Curves.easeOutCubic,
                  padding: const EdgeInsets.symmetric(
                    vertical: 6.5,
                    horizontal: 4,
                  ),
                  decoration: BoxDecoration(
                    color: active
                        ? Colors.white.withAlpha(235)
                        : Colors.transparent,
                    borderRadius: BorderRadius.circular(8.5),
                    border: active
                        ? Border.all(
                            color: Colors.white,
                            width: 0.85,
                          )
                        : Border.all(color: Colors.transparent, width: 0.85),
                    boxShadow: active
                        ? const [
                            BoxShadow(
                              color: Color(0x1E0F172A),
                              blurRadius: 8,
                              offset: Offset(0, 2),
                            ),
                          ]
                        : null,
                  ),
                  alignment: Alignment.center,
                  child: Text(
                    labelBuilder(item),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 11.5,
                      fontWeight: active ? FontWeight.w600 : FontWeight.w500,
                      color: active
                          ? CinemaColors.textPrimary
                          : CinemaColors.textSecondary,
                    ),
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

/// Paints a directional Bright Apple Liquid Glass specular rim around any rounded rect or capsule.
class _SpecularRimPainter extends CustomPainter {
  const _SpecularRimPainter({
    required this.borderRadius,
    required this.opacity,
    this.accentColor,
  });

  final double borderRadius;
  final double opacity;
  final Color? accentColor;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || opacity <= 0) return;

    final clampedRadius = borderRadius.clamp(0.0, size.shortestSide / 2);
    final rect = Offset.zero & size;
    final rrect = RRect.fromRectAndRadius(
      rect.deflate(0.5),
      Radius.circular(clampedRadius),
    );

    final accent = accentColor;
    final rimPaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.1
      ..shader = LinearGradient(
        begin: Alignment.topLeft,
        end: Alignment.bottomRight,
        stops: const [0.0, 0.32, 0.68, 1.0],
        colors: [
          Colors.white.withAlpha((235 * opacity).round().clamp(0, 255)),
          (accent ?? Colors.white)
              .withAlpha((accent != null ? 110 : 140 * opacity).round().clamp(0, 255)),
          const Color(0xFF0F172A)
              .withAlpha((28 * opacity).round().clamp(0, 255)),
          Colors.white.withAlpha((185 * opacity).round().clamp(0, 255)),
        ],
      ).createShader(rect);

    canvas.drawRRect(rrect, rimPaint);
  }

  @override
  bool shouldRepaint(covariant _SpecularRimPainter oldDelegate) {
    return oldDelegate.borderRadius != borderRadius ||
        oldDelegate.opacity != opacity ||
        oldDelegate.accentColor != accentColor;
  }
}
