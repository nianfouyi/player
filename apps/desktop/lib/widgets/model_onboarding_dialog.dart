import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';

/// Zero-config offline onboarding & model manager dialog:
/// - HardwareProfile card (chip/OS, RAM/VRAM, GPU backend, Tier badge, Parallel vs TimeSliced)
/// - Recommended JA -> ZH offline bundle summary with total size & one-click mirror download
/// - Per-model live progress bar, speed, active mirror indicator (HF-Mirror / ModelScope) & delete
/// - Air-gapped "纯断网手动导入模型" folder picker
class ModelOnboardingDialog extends StatefulWidget {
  const ModelOnboardingDialog({super.key});

  static Future<void> show(BuildContext context) {
    final controller = context.read<PlayerController>();
    return showDialog<void>(
      context: context,
      builder: (_) => ChangeNotifierProvider<PlayerController>.value(
        value: controller,
        child: const ModelOnboardingDialog(),
      ),
    );
  }

  @override
  State<ModelOnboardingDialog> createState() => _ModelOnboardingDialogState();
}

class _ModelOnboardingDialogState extends State<ModelOnboardingDialog> {
  bool _showOtherModels = false;

  Future<void> _handleOfflineImport(
    BuildContext context,
    PlayerController controller,
  ) async {
    String? dirPath;
    try {
      final uri = await FilePicker.pickDirectory(
        dialogTitle: '选择包含离线模型文件 (.onnx / .bin / .gguf) 的本地目录',
      );
      dirPath = uri?.toFilePath();
    } catch (_) {
      dirPath = null;
    }
    if (dirPath == null || dirPath.isEmpty) return;
    await controller.importOfflineModels(dirPath);
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final profile = controller.hardwareProfile;
    final recommended = controller.recommendedModels;
    final allModels = controller.allModels;
    final statuses = controller.modelStatuses;

    final recommendedIds = recommended.map((m) => m.id).toSet();
    final otherModels =
        allModels.where((m) => !recommendedIds.contains(m.id)).toList();
    final otherInstalledCount = otherModels
        .where((m) => statuses[m.id]?.state == DownloadState.installed)
        .length;
    final totalRecommendedBytes =
        recommended.fold<int>(0, (sum, m) => sum + m.sizeBytes);
    final missingRecommended = recommended
        .where((m) => statuses[m.id]?.state != DownloadState.installed)
        .length;

    return Dialog(
      insetPadding: const EdgeInsets.symmetric(horizontal: 32, vertical: 24),
      backgroundColor: CinemaColors.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(18),
        side: const BorderSide(color: CinemaColors.borderStrong),
      ),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 640, maxHeight: 560),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // Header
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 14, 12, 12),
              child: Row(
                children: [
                  const Icon(
                    Icons.memory_rounded,
                    size: 19,
                    color: CinemaColors.emerald,
                  ),
                  const SizedBox(width: 10),
                  const Expanded(
                    child: Text(
                      '模型管家',
                      style: TextStyle(
                        fontSize: 15,
                        fontWeight: FontWeight.w600,
                        color: CinemaColors.textPrimary,
                      ),
                    ),
                  ),
                  IconButton(
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(
                      Icons.close_rounded,
                      size: 18,
                      color: CinemaColors.textSecondary,
                    ),
                    visualDensity: VisualDensity.compact,
                    splashRadius: 16,
                  ),
                ],
              ),
            ),

            const Divider(height: 1, color: CinemaColors.borderSubtle),

            // Scrollable Body
            Expanded(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(20, 14, 20, 14),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    // 1. Compact Single-Line Hardware Bar
                    if (profile != null) _HardwareProfileCard(profile: profile),

                    const SizedBox(height: 14),

                    // 2. Hardware-Matched Recommended Bundle Header + One-Click Action
                    Row(
                      children: [
                        Text(
                          '本机推荐 · ${formatBytes(totalRecommendedBytes)}',
                          style: const TextStyle(
                            fontSize: 12.5,
                            fontWeight: FontWeight.w600,
                            color: CinemaColors.textPrimary,
                          ),
                        ),
                        const Spacer(),
                        if (missingRecommended == 0)
                          const Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Icon(
                                Icons.check_circle_rounded,
                                size: 14,
                                color: CinemaColors.emerald,
                              ),
                              SizedBox(width: 4),
                              Text(
                                '已全部就绪',
                                style: TextStyle(
                                  fontSize: 11.5,
                                  fontWeight: FontWeight.w600,
                                  color: CinemaColors.emerald,
                                ),
                              ),
                            ],
                          )
                        else
                          FilledButton.icon(
                            onPressed: controller.isBulkDownloading
                                ? null
                                : controller.downloadRecommendedBundle,
                            style: FilledButton.styleFrom(
                              backgroundColor: CinemaColors.emerald,
                              foregroundColor: const Color(0xFF042015),
                              padding: const EdgeInsets.symmetric(
                                horizontal: 12,
                                vertical: 7,
                              ),
                              minimumSize: Size.zero,
                              tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                              shape: RoundedRectangleBorder(
                                borderRadius: BorderRadius.circular(8),
                              ),
                            ),
                            icon: const Icon(
                              Icons.cloud_download_rounded,
                              size: 14,
                            ),
                            label: Text(
                              controller.isBulkDownloading
                                  ? '下载中...'
                                  : '一键下载 ($missingRecommended)',
                              style: const TextStyle(
                                fontSize: 11.5,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ),
                      ],
                    ),
                    const SizedBox(height: 10),
                    for (final model in recommended)
                      _ModelCard(
                        spec: model,
                        isRecommended: true,
                        isActive:
                            controller.activeModelIdFor(model.kind) == model.id,
                        progress: statuses[model.id] ??
                            DownloadProgress(
                              modelId: model.id,
                              state: DownloadState.notInstalled,
                              totalBytes: model.sizeBytes,
                            ),
                        onDownload: () => controller.downloadModel(model.id),
                        onSelect: () => controller.selectActiveModel(model),
                        onDelete: () => controller.deleteModel(model.id),
                      ),

                    // 3. Minimal Collapsible Section for Other Hardware Tiers
                    if (otherModels.isNotEmpty) ...[
                      const SizedBox(height: 4),
                      InkWell(
                        onTap: () => setState(
                          () => _showOtherModels = !_showOtherModels,
                        ),
                        borderRadius: BorderRadius.circular(8),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 4,
                            vertical: 6,
                          ),
                          child: Row(
                            children: [
                              Icon(
                                _showOtherModels
                                    ? Icons.keyboard_arrow_down_rounded
                                    : Icons.keyboard_arrow_right_rounded,
                                size: 17,
                                color: CinemaColors.textMuted,
                              ),
                              const SizedBox(width: 4),
                              Text(
                                otherInstalledCount > 0
                                    ? '其他可选模型 (${otherModels.length} · 已安装 $otherInstalledCount)'
                                    : '其他可选模型 (${otherModels.length})',
                                style: const TextStyle(
                                  fontSize: 11.5,
                                  fontWeight: FontWeight.w500,
                                  color: CinemaColors.textSecondary,
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                      if (_showOtherModels) ...[
                        const SizedBox(height: 8),
                        for (final model in otherModels)
                          _ModelCard(
                            spec: model,
                            isRecommended: false,
                            isActive:
                                controller.activeModelIdFor(model.kind) ==
                                    model.id,
                            progress: statuses[model.id] ??
                                DownloadProgress(
                                  modelId: model.id,
                                  state: DownloadState.notInstalled,
                                  totalBytes: model.sizeBytes,
                                ),
                            onDownload: () =>
                                controller.downloadModel(model.id),
                            onSelect: () => controller.selectActiveModel(model),
                            onDelete: () => controller.deleteModel(model.id),
                          ),
                      ],
                    ],
                  ],
                ),
              ),
            ),

            const Divider(height: 1, color: CinemaColors.borderSubtle),

            // Footer with Offline Air-Gapped Import
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 10, 16, 12),
              child: Row(
                children: [
                  Tooltip(
                    message: '导入已拷贝到本地的 .onnx / .bin / .gguf 模型目录',
                    child: OutlinedButton.icon(
                      onPressed: () =>
                          _handleOfflineImport(context, controller),
                      style: OutlinedButton.styleFrom(
                        foregroundColor: CinemaColors.textPrimary,
                        side:
                            const BorderSide(color: CinemaColors.borderStrong),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 12,
                          vertical: 8,
                        ),
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(8),
                        ),
                      ),
                      icon: const Icon(Icons.folder_open_rounded, size: 15),
                      label: const Text(
                        '导入本地模型',
                        style: TextStyle(fontSize: 12),
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      controller.modelsDir ?? '',
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 11,
                        color: CinemaColors.textMuted,
                      ),
                    ),
                  ),
                  TextButton(
                    onPressed: () => Navigator.of(context).pop(),
                    child: const Text('完成'),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _HardwareProfileCard extends StatelessWidget {
  const _HardwareProfileCard({required this.profile});

  final HardwareProfile profile;

  @override
  Widget build(BuildContext context) {
    final osLabel = switch (profile.os.toLowerCase()) {
      'macos' => 'macOS',
      'windows' => 'Windows',
      'linux' => 'Linux',
      _ => profile.os,
    };

    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
      decoration: BoxDecoration(
        color: CinemaColors.surfaceElevated.withAlpha(150),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: CinemaColors.borderSubtle),
      ),
      child: Row(
        children: [
          const Icon(
            Icons.memory_rounded,
            size: 15,
            color: CinemaColors.sky,
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              '$osLabel · ${profile.gpuBackend.label} · ${profile.ramGbLabel} · ${profile.cpuCores} 核',
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                fontSize: 12.5,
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

class _ModelCard extends StatelessWidget {
  const _ModelCard({
    required this.spec,
    required this.isRecommended,
    required this.isActive,
    required this.progress,
    required this.onDownload,
    required this.onSelect,
    required this.onDelete,
  });

  final ModelSpec spec;
  final bool isRecommended;
  final bool isActive;
  final DownloadProgress progress;
  final VoidCallback onDownload;
  final VoidCallback onSelect;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final isInstalled = progress.state == DownloadState.installed;
    final isDownloading = progress.state == DownloadState.downloading ||
        progress.state == DownloadState.verifying;
    final canSelect = isInstalled && spec.kind != ModelKind.vad && !isActive;

    final kindColor = switch (spec.kind) {
      ModelKind.vad => CinemaColors.violet,
      ModelKind.asrJapanese => CinemaColors.sky,
      ModelKind.translatorJaZh => CinemaColors.emerald,
    };

    final roleLabel = switch (spec.kind) {
      ModelKind.vad => '① 人声检测',
      ModelKind.asrJapanese => '② 日语听写',
      ModelKind.translatorJaZh => '③ 日译中翻译',
    };

    return InkWell(
      onTap: canSelect ? onSelect : null,
      borderRadius: BorderRadius.circular(10),
      child: Container(
        margin: const EdgeInsets.only(bottom: 8),
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
        decoration: BoxDecoration(
          color: isActive
              ? CinemaColors.emerald.withAlpha(14)
              : CinemaColors.canvas.withAlpha(165),
          borderRadius: BorderRadius.circular(10),
          border: Border.all(
            color: isActive
                ? CinemaColors.emerald.withAlpha(120)
                : CinemaColors.borderSubtle,
          ),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                _TagChip(label: roleLabel, color: kindColor),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        spec.displayName,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          fontSize: 12.5,
                          fontWeight: FontWeight.w600,
                          color: CinemaColors.textPrimary,
                        ),
                      ),
                      if (spec.description.isNotEmpty) ...[
                        const SizedBox(height: 2),
                        Text(
                          spec.description,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            fontSize: 11,
                            color: CinemaColors.textMuted,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                Text(
                  spec.formattedSize,
                  style: const TextStyle(
                    fontSize: 11.5,
                    color: CinemaColors.textMuted,
                    fontFeatures: [FontFeature.tabularFigures()],
                  ),
                ),
                const SizedBox(width: 10),
                if (isInstalled) ...[
                  if (isActive)
                    const Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.check_circle_rounded,
                          size: 15,
                          color: CinemaColors.emerald,
                        ),
                        SizedBox(width: 4),
                        Text(
                          '使用中',
                          style: TextStyle(
                            fontSize: 11.5,
                            color: CinemaColors.emerald,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ],
                    )
                  else
                    OutlinedButton(
                      onPressed: onSelect,
                      style: OutlinedButton.styleFrom(
                        foregroundColor: CinemaColors.textPrimary,
                        side: const BorderSide(color: CinemaColors.borderStrong),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 10,
                          vertical: 4,
                        ),
                        minimumSize: Size.zero,
                        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                        shape: RoundedRectangleBorder(
                          borderRadius: BorderRadius.circular(7),
                        ),
                      ),
                      child: const Text(
                        '选用',
                        style: TextStyle(fontSize: 11.5),
                      ),
                    ),
                  const SizedBox(width: 4),
                  Tooltip(
                    message: '删除本地模型',
                    child: IconButton(
                      onPressed: onDelete,
                      icon: const Icon(
                        Icons.delete_outline_rounded,
                        size: 16,
                        color: CinemaColors.textMuted,
                      ),
                      visualDensity: VisualDensity.compact,
                      splashRadius: 14,
                    ),
                  ),
                ] else if (isDownloading)
                  Text(
                    progress.state == DownloadState.verifying
                        ? '校验中'
                        : '${(progress.fraction * 100).round()}%',
                    style: const TextStyle(
                      fontSize: 11.5,
                      fontWeight: FontWeight.w600,
                      color: CinemaColors.sky,
                      fontFeatures: [FontFeature.tabularFigures()],
                    ),
                  )
                else
                  FilledButton.tonal(
                    onPressed: onDownload,
                    style: FilledButton.styleFrom(
                      backgroundColor: CinemaColors.sky.withAlpha(32),
                      foregroundColor: CinemaColors.sky,
                      padding: const EdgeInsets.symmetric(
                        horizontal: 11,
                        vertical: 5,
                      ),
                      minimumSize: Size.zero,
                      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                    ),
                    child: Text(
                      progress.state == DownloadState.failed ? '重试' : '下载',
                      style: const TextStyle(
                        fontSize: 11.5,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
              ],
            ),

            // Live download progress bar + active mirror & speed
            if (isDownloading) ...[
              const SizedBox(height: 8),
              ClipRRect(
                borderRadius: BorderRadius.circular(999),
                child: LinearProgressIndicator(
                  value: progress.state == DownloadState.verifying
                      ? null
                      : progress.fraction,
                  minHeight: 4,
                  backgroundColor: CinemaColors.covPending,
                  color: CinemaColors.sky,
                ),
              ),
              const SizedBox(height: 5),
              Row(
                children: [
                  if (progress.activeMirror != null)
                    _TagChip(
                      label: _formatMirrorName(progress.activeMirror!),
                      color: CinemaColors.sky,
                    ),
                  const Spacer(),
                  Text(
                    '${formatBytes(progress.downloadedBytes)} / ${formatBytes(progress.totalBytes)}'
                    '${progress.formattedSpeed.isNotEmpty ? ' · ${progress.formattedSpeed}' : ''}',
                    style: const TextStyle(
                      fontSize: 11,
                      color: CinemaColors.textSecondary,
                      fontFeatures: [FontFeature.tabularFigures()],
                    ),
                  ),
                ],
              ),
            ],
            if (progress.state == DownloadState.failed &&
                progress.errorMessage != null) ...[
              const SizedBox(height: 6),
              Text(
                '下载失败：${progress.errorMessage}',
                style: const TextStyle(
                  fontSize: 11,
                  color: CinemaColors.crimson,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _TagChip extends StatelessWidget {
  const _TagChip({required this.label, required this.color});

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2.5),
      decoration: BoxDecoration(
        color: color.withAlpha(26),
        borderRadius: BorderRadius.circular(5),
        border: Border.all(color: color.withAlpha(85)),
      ),
      child: Text(
        label,
        style: TextStyle(
          fontSize: 10.5,
          fontWeight: FontWeight.w600,
          color: color,
        ),
      ),
    );
  }
}

String _formatMirrorName(String mirror) {
  if (mirror.contains('hf-mirror.com')) return 'HF-Mirror';
  if (mirror.contains('modelscope.cn')) return 'ModelScope';
  if (mirror.contains('huggingface.co')) return 'HuggingFace';
  if (mirror.contains('github.com')) return 'GitHub';
  return mirror;
}
