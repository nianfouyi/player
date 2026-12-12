import 'dart:ui';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';

/// Sleek floating popover card covering 80% of daily AI subtitle controls:
/// master toggle, preset, sensitivity, NVV folding, layout, translation style,
/// ±100ms timing offset stepper, `.srt` export, and Model Manager shortcut.
class AiSubtitlePopover extends StatefulWidget {
  const AiSubtitlePopover({
    super.key,
    required this.onClose,
    required this.onOpenModelManager,
  });

  final VoidCallback onClose;
  final VoidCallback onOpenModelManager;

  @override
  State<AiSubtitlePopover> createState() => _AiSubtitlePopoverState();
}

class _AiSubtitlePopoverState extends State<AiSubtitlePopover> {
  bool _showAdvanced = false;

  Future<void> _handleExportSrt(
    BuildContext context,
    PlayerController controller,
  ) async {
    final baseName = controller.session?.fileName ?? 'subtitles';
    final dotIdx = baseName.lastIndexOf('.');
    final stem = dotIdx > 0 ? baseName.substring(0, dotIdx) : baseName;
    final suggested = '$stem.ja-zh.srt';

    String? savePath;
    try {
      final dirUri = await FilePicker.pickDirectory(
        dialogTitle: '选择双语 SRT 字幕导出目录',
      );
      if (dirUri != null) {
        final dirPath = dirUri.toFilePath();
        final sep = dirPath.endsWith('/') || dirPath.endsWith('\\') ? '' : '/';
        savePath = '$dirPath$sep$suggested';
      }
    } catch (_) {
      savePath = null;
    }

    if (savePath == null && !controller.isDemoBridge) return;
    await controller.exportSrt(outputPath: savePath);
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final cfg = controller.config;

    return ClipRRect(
      borderRadius: BorderRadius.circular(16),
      child: BackdropFilter(
        filter: ImageFilter.blur(sigmaX: 22, sigmaY: 22),
        child: Container(
          width: 368,
          decoration: BoxDecoration(
            color: CinemaColors.surface.withAlpha(238),
            borderRadius: BorderRadius.circular(16),
            border: Border.all(color: CinemaColors.borderStrong),
            boxShadow: const [
              BoxShadow(
                color: Color(0x99000000),
                blurRadius: 28,
                offset: Offset(0, 12),
              ),
            ],
          ),
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // Header + Master Toggle
                Row(
                  children: [
                    Container(
                      width: 28,
                      height: 28,
                      decoration: BoxDecoration(
                        color: cfg.enabled
                            ? CinemaColors.emerald.withAlpha(32)
                            : Colors.white.withAlpha(14),
                        borderRadius: BorderRadius.circular(8),
                      ),
                      child: Icon(
                        Icons.auto_awesome_rounded,
                        size: 16,
                        color: cfg.enabled
                            ? CinemaColors.emerald
                            : CinemaColors.textMuted,
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          const Text(
                            'AI 离线日语字幕',
                            style: TextStyle(
                              fontSize: 13.5,
                              fontWeight: FontWeight.w600,
                              color: CinemaColors.textPrimary,
                            ),
                          ),
                          Text(
                            cfg.enabled
                                ? '纯本地推理 · 已完成 ${controller.completionPercent}%'
                                : '已关闭本地识别与字幕叠加',
                            style: const TextStyle(
                              fontSize: 11,
                              color: CinemaColors.textSecondary,
                            ),
                          ),
                        ],
                      ),
                    ),
                    Switch.adaptive(
                      value: cfg.enabled,
                      activeThumbColor: CinemaColors.emerald,
                      onChanged: (_) => controller.toggleAi(),
                    ),
                  ],
                ),

                const SizedBox(height: 12),
                const Divider(height: 1, color: CinemaColors.borderSubtle),
                const SizedBox(height: 12),

                // Bilingual Layout (Most frequent visual control)
                const _SectionLabel(title: '字幕排版'),
                const SizedBox(height: 6),
                _SegmentedStrip<BilingualLayout>(
                  values: BilingualLayout.values,
                  selected: cfg.bilingualLayout,
                  labelBuilder: (e) => e.label,
                  onSelected: controller.setBilingualLayout,
                ),

                const SizedBox(height: 12),

                // Preset segmented selector
                _SectionLabel(
                  title: '识别模式',
                  trailing: cfg.preset.description,
                ),
                const SizedBox(height: 6),
                _SegmentedStrip<PresetMode>(
                  values: PresetMode.values,
                  selected: cfg.preset,
                  labelBuilder: (e) => e.label,
                  onSelected: controller.setPreset,
                ),

                const SizedBox(height: 12),

                // ±100ms Subtitle Timing Offset Stepper
                Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
                  decoration: BoxDecoration(
                    color: Colors.white.withAlpha(8),
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(color: CinemaColors.borderSubtle),
                  ),
                  child: Row(
                    children: [
                      const Expanded(
                        child: Text(
                          '字幕偏移 ([ / ])',
                          style: TextStyle(
                            fontSize: 12,
                            fontWeight: FontWeight.w500,
                            color: CinemaColors.textPrimary,
                          ),
                        ),
                      ),
                      _StepButton(
                        label: '-100',
                        onTap: () => controller.adjustOffsetMs(-100),
                      ),
                      const SizedBox(width: 6),
                      InkWell(
                        onTap: controller.resetOffsetMs,
                        borderRadius: BorderRadius.circular(6),
                        child: Tooltip(
                          message: '点击归零',
                          child: Container(
                            width: 68,
                            padding: const EdgeInsets.symmetric(vertical: 5),
                            alignment: Alignment.center,
                            decoration: BoxDecoration(
                              color: CinemaColors.canvas.withAlpha(180),
                              borderRadius: BorderRadius.circular(6),
                            ),
                            child: Text(
                              '${cfg.subtitleOffsetMs > 0 ? '+' : ''}${cfg.subtitleOffsetMs} ms',
                              style: TextStyle(
                                fontSize: 11.5,
                                fontWeight: FontWeight.w600,
                                color: cfg.subtitleOffsetMs == 0
                                    ? CinemaColors.textSecondary
                                    : CinemaColors.sky,
                                fontFeatures: const [
                                  FontFeature.tabularFigures(),
                                ],
                              ),
                            ),
                          ),
                        ),
                      ),
                      const SizedBox(width: 6),
                      _StepButton(
                        label: '+100',
                        onTap: () => controller.adjustOffsetMs(100),
                      ),
                    ],
                  ),
                ),

                const SizedBox(height: 10),

                // Collapsible Advanced Settings (Sensitivity, Style, NVV, Auto-Export)
                InkWell(
                  onTap: () => setState(() => _showAdvanced = !_showAdvanced),
                  borderRadius: BorderRadius.circular(8),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 4),
                    child: Row(
                      children: [
                        Icon(
                          _showAdvanced
                              ? Icons.keyboard_arrow_down_rounded
                              : Icons.keyboard_arrow_right_rounded,
                          size: 16,
                          color: CinemaColors.textSecondary,
                        ),
                        const SizedBox(width: 4),
                        const Text(
                          '更多识别与翻译选项',
                          style: TextStyle(
                            fontSize: 11.5,
                            fontWeight: FontWeight.w500,
                            color: CinemaColors.textSecondary,
                          ),
                        ),
                        const Spacer(),
                        Text(
                          '${cfg.sensitivity.label} · ${cfg.translationStyle.label}',
                          style: const TextStyle(
                            fontSize: 10.5,
                            color: CinemaColors.textMuted,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),

                if (_showAdvanced) ...[
                  const SizedBox(height: 10),
                  _SectionLabel(
                    title: '日语识别灵敏度',
                    trailing: cfg.sensitivity.description,
                  ),
                  const SizedBox(height: 6),
                  _SegmentedStrip<SensitivityLevel>(
                    values: SensitivityLevel.values,
                    selected: cfg.sensitivity,
                    labelBuilder: (e) => e.label,
                    onSelected: controller.setSensitivity,
                  ),
                  const SizedBox(height: 10),
                  _SectionLabel(
                    title: '中文译文风格',
                    trailing: cfg.translationStyle.description,
                  ),
                  const SizedBox(height: 6),
                  _SegmentedStrip<TranslationStyle>(
                    values: TranslationStyle.values,
                    selected: cfg.translationStyle,
                    labelBuilder: (e) => e.label,
                    onSelected: controller.setTranslationStyle,
                  ),
                  const SizedBox(height: 10),
                  _CompactSwitchRow(
                    title: '折叠纯拟声/叹词 (NVV)',
                    subtitle: '自动折叠重复喘息、拟声词与幻觉短句',
                    value: cfg.foldNonVerbal,
                    onChanged: controller.setFoldNonVerbal,
                  ),
                  const SizedBox(height: 6),
                  _CompactSwitchRow(
                    title: '全片完成后自动导出 .srt',
                    subtitle: '无痕模式下自动跳过磁盘写入',
                    value: cfg.autoExportSrt,
                    onChanged: controller.setAutoExportSrt,
                  ),
                ],

                const SizedBox(height: 12),

                // Footer action buttons
                Row(
                  children: [
                    Expanded(
                      child: OutlinedButton.icon(
                        onPressed: controller.segments.isEmpty
                            ? null
                            : () => _handleExportSrt(context, controller),
                        style: OutlinedButton.styleFrom(
                          foregroundColor: CinemaColors.textPrimary,
                          side: const BorderSide(
                            color: CinemaColors.borderStrong,
                          ),
                          padding: const EdgeInsets.symmetric(vertical: 10),
                          shape: RoundedRectangleBorder(
                            borderRadius: BorderRadius.circular(10),
                          ),
                        ),
                        icon: const Icon(Icons.download_rounded, size: 16),
                        label: const Text(
                          '导出 .srt',
                          style: TextStyle(fontSize: 12.5),
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: FilledButton.tonalIcon(
                        onPressed: () {
                          widget.onClose();
                          widget.onOpenModelManager();
                        },
                        style: FilledButton.styleFrom(
                          backgroundColor: CinemaColors.emerald.withAlpha(28),
                          foregroundColor: CinemaColors.emerald,
                          padding: const EdgeInsets.symmetric(vertical: 10),
                          shape: RoundedRectangleBorder(
                            borderRadius: BorderRadius.circular(10),
                          ),
                        ),
                        icon: const Icon(Icons.memory_rounded, size: 16),
                        label: const Text(
                          '模型管家',
                          style: TextStyle(
                            fontSize: 12.5,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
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

class _SectionLabel extends StatelessWidget {
  const _SectionLabel({required this.title, this.trailing});

  final String title;
  final String? trailing;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Text(
          title,
          style: const TextStyle(
            fontSize: 11.5,
            fontWeight: FontWeight.w600,
            color: CinemaColors.textSecondary,
          ),
        ),
        if (trailing != null) ...[
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              trailing!,
              textAlign: TextAlign.right,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                fontSize: 10.5,
                color: CinemaColors.textMuted,
              ),
            ),
          ),
        ],
      ],
    );
  }
}

class _SegmentedStrip<T> extends StatelessWidget {
  const _SegmentedStrip({
    required this.values,
    required this.selected,
    required this.labelBuilder,
    required this.onSelected,
  });

  final List<T> values;
  final T selected;
  final String Function(T) labelBuilder;
  final ValueChanged<T> onSelected;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: CinemaColors.canvas.withAlpha(190),
        borderRadius: BorderRadius.circular(9),
        border: Border.all(color: CinemaColors.borderSubtle),
      ),
      child: Row(
        children: values.map((item) {
          final active = item == selected;
          return Expanded(
            child: GestureDetector(
              onTap: () => onSelected(item),
              child: AnimatedContainer(
                duration: const Duration(milliseconds: 140),
                padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 4),
                decoration: BoxDecoration(
                  color: active
                      ? CinemaColors.surfaceElevated
                      : Colors.transparent,
                  borderRadius: BorderRadius.circular(7),
                  border: active
                      ? Border.all(color: CinemaColors.emerald.withAlpha(110))
                      : null,
                ),
                alignment: Alignment.center,
                child: Text(
                  labelBuilder(item),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: 11.5,
                    fontWeight: active ? FontWeight.w600 : FontWeight.w400,
                    color: active
                        ? CinemaColors.emerald
                        : CinemaColors.textSecondary,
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

class _CompactSwitchRow extends StatelessWidget {
  const _CompactSwitchRow({
    required this.title,
    required this.subtitle,
    required this.value,
    required this.onChanged,
  });

  final String title;
  final String subtitle;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                title,
                style: const TextStyle(
                  fontSize: 12,
                  fontWeight: FontWeight.w500,
                  color: CinemaColors.textPrimary,
                ),
              ),
              Text(
                subtitle,
                style: const TextStyle(
                  fontSize: 10.5,
                  color: CinemaColors.textMuted,
                ),
              ),
            ],
          ),
        ),
        Transform.scale(
          scale: 0.82,
          child: Switch.adaptive(
            value: value,
            activeThumbColor: CinemaColors.emerald,
            onChanged: onChanged,
          ),
        ),
      ],
    );
  }
}

class _StepButton extends StatelessWidget {
  const _StepButton({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(6),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 5),
        decoration: BoxDecoration(
          color: CinemaColors.surfaceElevated,
          borderRadius: BorderRadius.circular(6),
          border: Border.all(color: CinemaColors.borderSubtle),
        ),
        child: Text(
          label,
          style: const TextStyle(
            fontSize: 11,
            fontWeight: FontWeight.w600,
            color: CinemaColors.textPrimary,
          ),
        ),
      ),
    );
  }
}
