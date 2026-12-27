import 'dart:io';

import 'package:flutter/material.dart';

/// Bright Apple macOS 26 Light Liquid Glass aesthetic:
/// airy pearlescent frosted glass + real macOS behind-window vibrancy + crisp dark charcoal ink.
abstract final class CinemaColors {
  // Translucent bright pearl canvas on macOS (lets native NSVisualEffectView glass shine through);
  // solid airy frost on Windows/Linux.
  static Color get windowCanvas =>
      Platform.isMacOS ? const Color(0x88EEF4FC) : const Color(0xFFEEF4FC);

  static const Color canvas = Color(0xFFEEF4FC);
  static const Color stage = Color(0xFFF3F7FD);
  static const Color videoStage = Color(0xFF06080D);
  static const Color surface = Color(0xFFF7FAFF);
  static const Color surfaceElevated = Color(0xFFFFFFFF);

  // Translucent Bright Liquid Glass fills
  static const Color surfaceGlass = Color(0xC2FFFFFF);
  static const Color glassSurface = Color(0xBDFFFFFF);
  static const Color glassSurfaceDense = Color(0xE0F9FBFF);
  static const Color glassPill = Color(0xB3FFFFFF);
  static const Color glassCard = Color(0x8CFFFFFF);
  static const Color glassCardHover = Color(0xCCFFFFFF);

  static const Color borderSubtle = Color(0x1E0F172A);
  static const Color borderStrong = Color(0x360F172A);

  static const Color textPrimary = Color(0xFF0F172A);
  static const Color textSecondary = Color(0xFF475569);
  static const Color textMuted = Color(0xFF64748B);

  // Authentic Apple Light-Mode luminous accents (high contrast on bright glass)
  static const Color emerald = Color(0xFF059669);
  static const Color sky = Color(0xFF007AFF);
  static const Color amber = Color(0xFFD97706);
  static const Color crimson = Color(0xFFE11D48);
  static const Color violet = Color(0xFF7C3AED);

  // Coverage heat bar states
  static const Color covPending = Color(0x2E0F172A);
  static const Color covProcessing = Color(0xFF007AFF);
  static const Color covReady = Color(0xFF10B981);
  static const Color covNoSpeech = Color(0xFF5FA8A5);
  static const Color covFailed = Color(0xFFE11D48);
}

const List<String> kCjkFontFallback = <String>[
  'PingFang SC',
  'Hiragino Sans',
  'Microsoft YaHei UI',
  'Microsoft YaHei',
  'Noto Sans CJK SC',
  'Source Han Sans CN',
  'WenQuanYi Micro Hei',
];

ThemeData buildCinemaDarkTheme() {
  final base = ThemeData.light(useMaterial3: true);
  return base.copyWith(
    scaffoldBackgroundColor: Colors.transparent,
    canvasColor: Colors.transparent,
    cardColor: CinemaColors.surface,
    dividerColor: CinemaColors.borderSubtle,
    colorScheme: const ColorScheme.light(
      primary: CinemaColors.sky,
      secondary: CinemaColors.emerald,
      surface: CinemaColors.surface,
      error: CinemaColors.crimson,
      onPrimary: Colors.white,
      onSecondary: Colors.white,
      onSurface: CinemaColors.textPrimary,
      onError: Colors.white,
    ),
    textTheme: base.textTheme.apply(
      bodyColor: CinemaColors.textPrimary,
      displayColor: CinemaColors.textPrimary,
      fontFamilyFallback: kCjkFontFallback,
    ),
    iconTheme: const IconThemeData(
      color: CinemaColors.textPrimary,
      size: 20,
    ),
    tooltipTheme: TooltipThemeData(
      waitDuration: const Duration(milliseconds: 420),
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      decoration: BoxDecoration(
        color: const Color(0xE8FFFFFF),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: Colors.white.withAlpha(220), width: 1.0),
        boxShadow: const [
          BoxShadow(
            color: Color(0x280F172A),
            blurRadius: 16,
            offset: Offset(0, 6),
          ),
        ],
      ),
      textStyle: const TextStyle(
        color: CinemaColors.textPrimary,
        fontSize: 11.5,
        fontWeight: FontWeight.w500,
        fontFamilyFallback: kCjkFontFallback,
      ),
    ),
    sliderTheme: SliderThemeData(
      trackHeight: 3.5,
      thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 6),
      overlayShape: const RoundSliderOverlayShape(overlayRadius: 12),
      activeTrackColor: CinemaColors.sky,
      inactiveTrackColor: const Color(0x290F172A),
      thumbColor: Colors.white,
      overlayColor: CinemaColors.sky.withAlpha(42),
    ),
    dialogTheme: DialogThemeData(
      backgroundColor: Colors.transparent,
      surfaceTintColor: Colors.transparent,
      elevation: 0,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(24),
      ),
    ),
  );
}
