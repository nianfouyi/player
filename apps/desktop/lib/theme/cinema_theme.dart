import 'package:flutter/material.dart';

/// Minimalist cinema dark aesthetic inspired by IINA / Infuse.
abstract final class CinemaColors {
  static const Color canvas = Color(0xFF080A0F);
  static const Color stage = Color(0xFF05070A);
  static const Color surface = Color(0xFF11151E);
  static const Color surfaceElevated = Color(0xFF181E2B);
  static const Color surfaceGlass = Color(0xD910141D);
  static const Color borderSubtle = Color(0x1AFFFFFF);
  static const Color borderStrong = Color(0x33FFFFFF);

  static const Color textPrimary = Color(0xFFF3F6FA);
  static const Color textSecondary = Color(0xFFA0AEC0);
  static const Color textMuted = Color(0xFF6B778C);

  // Semantic & coverage heat bar colors
  static const Color emerald = Color(0xFF34D399);
  static const Color sky = Color(0xFF38BDF8);
  static const Color amber = Color(0xFFF59E0B);
  static const Color crimson = Color(0xFFF87171);
  static const Color violet = Color(0xFFA78BFA);

  // Coverage heat bar states
  static const Color covPending = Color(0xFF2B3240);
  static const Color covProcessing = Color(0xFF38BDF8);
  static const Color covReady = Color(0xFF34D399);
  static const Color covNoSpeech = Color(0xFF265359);
  static const Color covFailed = Color(0xFFF87171);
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
  final base = ThemeData.dark(useMaterial3: true);
  return base.copyWith(
    scaffoldBackgroundColor: CinemaColors.canvas,
    canvasColor: CinemaColors.canvas,
    cardColor: CinemaColors.surface,
    dividerColor: CinemaColors.borderSubtle,
    colorScheme: const ColorScheme.dark(
      primary: CinemaColors.emerald,
      secondary: CinemaColors.sky,
      surface: CinemaColors.surface,
      error: CinemaColors.crimson,
      onPrimary: Color(0xFF052016),
      onSecondary: Color(0xFF061B29),
      onSurface: CinemaColors.textPrimary,
      onError: Color(0xFF280909),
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
      waitDuration: const Duration(milliseconds: 450),
      decoration: BoxDecoration(
        color: CinemaColors.surfaceElevated,
        borderRadius: BorderRadius.circular(6),
        border: Border.all(color: CinemaColors.borderSubtle),
      ),
      textStyle: const TextStyle(
        color: CinemaColors.textPrimary,
        fontSize: 12,
        fontFamilyFallback: kCjkFontFallback,
      ),
    ),
    sliderTheme: SliderThemeData(
      trackHeight: 3,
      thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 6),
      overlayShape: const RoundSliderOverlayShape(overlayRadius: 12),
      activeTrackColor: CinemaColors.textPrimary,
      inactiveTrackColor: CinemaColors.covPending,
      thumbColor: CinemaColors.textPrimary,
      overlayColor: CinemaColors.sky.withAlpha(45),
    ),
    dialogTheme: DialogThemeData(
      backgroundColor: CinemaColors.surface,
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(16),
        side: const BorderSide(color: CinemaColors.borderSubtle),
      ),
    ),
  );
}
