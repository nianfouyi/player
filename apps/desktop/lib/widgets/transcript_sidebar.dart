import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:provider/provider.dart';

import '../models/player_models.dart';
import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';
import 'liquid_glass.dart';

/// Collapsible 340px right bilingual transcript panel with JA/ZH search,
/// smart auto-scroll with manual-scroll pause + "回到当前" pill, click-to-seek,
/// low-confidence amber indicators, double-click inline editing, and chunk reprocess.
class TranscriptSidebar extends StatefulWidget {
  const TranscriptSidebar({super.key});

  @override
  State<TranscriptSidebar> createState() => _TranscriptSidebarState();
}

class _TranscriptSidebarState extends State<TranscriptSidebar> {
  final TextEditingController _searchController = TextEditingController();
  final ScrollController _scrollController = ScrollController();

  String _query = '';
  bool _autoScrollEnabled = true;
  String? _lastAutoScrolledId;
  String? _editingSegmentId;

  late final TextEditingController _editZhController;
  late final TextEditingController _editJaController;

  @override
  void initState() {
    super.initState();
    _editZhController = TextEditingController();
    _editJaController = TextEditingController();
  }

  @override
  void dispose() {
    _searchController.dispose();
    _scrollController.dispose();
    _editZhController.dispose();
    _editJaController.dispose();
    super.dispose();
  }

  void _beginInlineEdit(SubtitleSegment segment) {
    setState(() {
      _editingSegmentId = segment.id;
      _editZhController.text = segment.displayZhText ?? '';
      _editJaController.text = segment.displayJaText;
      _autoScrollEnabled = false;
    });
  }

  void _cancelInlineEdit() {
    setState(() {
      _editingSegmentId = null;
    });
  }

  Future<void> _saveInlineEdit(
    PlayerController controller,
    SubtitleSegment segment,
  ) async {
    final ja = _editJaController.text.trim();
    final zh = _editZhController.text.trim();
    if (ja.isEmpty) return;
    await controller.editSegment(
      segment.id,
      jaText: ja,
      zhText: zh.isEmpty ? null : zh,
    );
    if (mounted) {
      setState(() => _editingSegmentId = null);
    }
  }

  void _scrollToIndex(int index) {
    if (!_scrollController.hasClients || index < 0) return;
    // Approximate average cue card height for smooth non-intrusive centering.
    const estimatedCardExtent = 94.0;
    final targetOffset = (index * estimatedCardExtent - 120.0).clamp(
      0.0,
      _scrollController.position.maxScrollExtent,
    );
    _scrollController.animateTo(
      targetOffset,
      duration: const Duration(milliseconds: 280),
      curve: Curves.easeOutCubic,
    );
  }

  List<SubtitleSegment> _filterSegments(List<SubtitleSegment> all) {
    final q = _query.trim().toLowerCase();
    if (q.isEmpty) return all;
    return all.where((seg) {
      final jaMatch = seg.displayJaText.toLowerCase().contains(q);
      final zhMatch = (seg.displayZhText ?? '').toLowerCase().contains(q);
      return jaMatch || zhMatch;
    }).toList(growable: false);
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final filtered = _filterSegments(controller.segments);
    final activeSeg = controller.primaryActiveSubtitle;
    final activeId = activeSeg?.id;

    // Trigger smooth auto-scroll when active cue changes and user hasn't scrolled away.
    if (_autoScrollEnabled &&
        _query.isEmpty &&
        _editingSegmentId == null &&
        activeId != null &&
        activeId != _lastAutoScrolledId) {
      final activeIndex = filtered.indexWhere((s) => s.id == activeId);
      if (activeIndex != -1) {
        _lastAutoScrolledId = activeId;
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (mounted && _autoScrollEnabled) {
            _scrollToIndex(activeIndex);
          }
        });
      }
    }

    return LiquidGlassSurface(
      width: 340,
      borderRadius: 22,
      blurSigma: 32,
      tintColor: CinemaColors.glassSurface,
      child: Column(
        children: [
          // Header
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 14, 14, 10),
            child: Row(
              children: [
                const Icon(
                  Icons.subtitles_outlined,
                  size: 17,
                  color: CinemaColors.emerald,
                ),
                const SizedBox(width: 8),
                const Text(
                  '双语台词时间轴',
                  style: TextStyle(
                    fontSize: 13.5,
                    fontWeight: FontWeight.w600,
                    color: CinemaColors.textPrimary,
                  ),
                ),
                const SizedBox(width: 8),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 2.5,
                  ),
                  decoration: BoxDecoration(
                    color: const Color(0x120F172A),
                    borderRadius: BorderRadius.circular(999),
                    border: Border.all(
                      color: const Color(0x1E0F172A),
                      width: 0.8,
                    ),
                  ),
                  child: Text(
                    '${controller.segments.length} 句',
                    style: const TextStyle(
                      fontSize: 10.5,
                      color: CinemaColors.textSecondary,
                      fontFeatures: [FontFeature.tabularFigures()],
                    ),
                  ),
                ),
              ],
            ),
          ),

          // JA/ZH Keyword Search Bar (macOS 26 pill-shaped frosted search field)
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 0, 12, 10),
            child: SizedBox(
              height: 34,
              child: TextField(
                controller: _searchController,
                onChanged: (value) => setState(() => _query = value),
                style: const TextStyle(
                  fontSize: 12.5,
                  color: CinemaColors.textPrimary,
                ),
                decoration: InputDecoration(
                  hintText: '搜索日语原文或中文译文...',
                  hintStyle: const TextStyle(
                    fontSize: 12,
                    color: CinemaColors.textMuted,
                  ),
                  prefixIcon: const Icon(
                    Icons.search_rounded,
                    size: 16,
                    color: CinemaColors.textMuted,
                  ),
                  suffixIcon: _query.isNotEmpty
                      ? IconButton(
                          icon: const Icon(
                            Icons.close_rounded,
                            size: 15,
                            color: CinemaColors.textSecondary,
                          ),
                          onPressed: () {
                            _searchController.clear();
                            setState(() => _query = '');
                          },
                          splashRadius: 14,
                        )
                      : null,
                  filled: true,
                  fillColor: const Color(0x120F172A),
                  contentPadding: const EdgeInsets.symmetric(
                    horizontal: 14,
                    vertical: 0,
                  ),
                  border: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(999),
                    borderSide: BorderSide(
                      color: Colors.white.withAlpha(180),
                      width: 0.9,
                    ),
                  ),
                  enabledBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(999),
                    borderSide: BorderSide(
                      color: Colors.white.withAlpha(180),
                      width: 0.9,
                    ),
                  ),
                  focusedBorder: OutlineInputBorder(
                    borderRadius: BorderRadius.circular(999),
                    borderSide: const BorderSide(
                      color: CinemaColors.sky,
                      width: 1.2,
                    ),
                  ),
                ),
              ),
            ),
          ),

          const Divider(height: 1, color: CinemaColors.borderSubtle),

          // Transcript cue list + floating "回到当前" pill
          Expanded(
            child: Stack(
              children: [
                if (filtered.isEmpty)
                  _EmptyTranscriptHint(
                    hasMedia: controller.hasMedia,
                    isSearching: _query.isNotEmpty,
                    isProcessing: controller.isAiProcessing,
                  )
                else
                  NotificationListener<UserScrollNotification>(
                    onNotification: (notification) {
                      if (notification.direction != ScrollDirection.idle &&
                          _autoScrollEnabled) {
                        setState(() => _autoScrollEnabled = false);
                      }
                      return false;
                    },
                    child: ListView.builder(
                      controller: _scrollController,
                      padding: const EdgeInsets.fromLTRB(10, 10, 10, 56),
                      itemCount: filtered.length,
                      itemBuilder: (context, index) {
                        final seg = filtered[index];
                        final isActive = seg.id == activeId;
                        final isEditing = seg.id == _editingSegmentId;

                        return _CueCard(
                          segment: seg,
                          isActive: isActive,
                          isEditing: isEditing,
                          zhController: _editZhController,
                          jaController: _editJaController,
                          onTap: () => controller.onSeek(
                            Duration(milliseconds: seg.startMs),
                          ),
                          onDoubleTap: () => _beginInlineEdit(seg),
                          onSaveEdit: () => _saveInlineEdit(controller, seg),
                          onCancelEdit: _cancelInlineEdit,
                          onReprocessChunk: () =>
                              controller.reprocessChunk(seg.chunkIndex),
                        );
                      },
                    ),
                  ),

                // Floating "回到当前" Liquid Glass pill when manual scroll paused auto-scroll
                if (!_autoScrollEnabled &&
                    activeId != null &&
                    _query.isEmpty &&
                    _editingSegmentId == null)
                  Positioned(
                    bottom: 14,
                    left: 0,
                    right: 0,
                    child: Center(
                      child: MouseRegion(
                        cursor: SystemMouseCursors.click,
                        child: GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onTap: () {
                            final idx =
                                filtered.indexWhere((s) => s.id == activeId);
                            setState(() {
                              _autoScrollEnabled = true;
                              _lastAutoScrolledId = activeId;
                            });
                            if (idx != -1) {
                              _scrollToIndex(idx);
                            }
                          },
                          child: const LiquidGlassPill(
                            blurSigma: 22,
                            accentColor: CinemaColors.emerald,
                            padding: EdgeInsets.symmetric(
                              horizontal: 14,
                              vertical: 7,
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Icon(
                                  Icons.my_location_rounded,
                                  size: 14,
                                  color: CinemaColors.emerald,
                                ),
                                SizedBox(width: 6),
                                Text(
                                  '回到当前',
                                  style: TextStyle(
                                    fontSize: 12,
                                    fontWeight: FontWeight.w600,
                                    color: CinemaColors.emerald,
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),

          // Footer hint
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
            decoration: const BoxDecoration(
              color: Color(0x0A0F172A),
              border: Border(
                top: BorderSide(
                  color: CinemaColors.borderSubtle,
                  width: 0.8,
                ),
              ),
            ),
            child: const Row(
              children: [
                Icon(
                  Icons.info_outline_rounded,
                  size: 13,
                  color: CinemaColors.textMuted,
                ),
                SizedBox(width: 6),
                Expanded(
                  child: Text(
                    '单击跳转 · 双击改字 · 琥珀边为低置信度句',
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 10.5,
                      color: CinemaColors.textMuted,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _CueCard extends StatefulWidget {
  const _CueCard({
    required this.segment,
    required this.isActive,
    required this.isEditing,
    required this.zhController,
    required this.jaController,
    required this.onTap,
    required this.onDoubleTap,
    required this.onSaveEdit,
    required this.onCancelEdit,
    required this.onReprocessChunk,
  });

  final SubtitleSegment segment;
  final bool isActive;
  final bool isEditing;
  final TextEditingController zhController;
  final TextEditingController jaController;
  final VoidCallback onTap;
  final VoidCallback onDoubleTap;
  final VoidCallback onSaveEdit;
  final VoidCallback onCancelEdit;
  final VoidCallback onReprocessChunk;

  @override
  State<_CueCard> createState() => _CueCardState();
}

class _CueCardState extends State<_CueCard> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final seg = widget.segment;
    final isLowConf = seg.isLowConfidence;
    final displayZh = seg.displayZhText;
    final displayJa = seg.displayJaText;
    final hasZh = displayZh != null;
    final isTranslating = !hasZh && seg.status == SubtitleStatus.transcribed;

    final borderColor = widget.isActive
        ? CinemaColors.emerald.withAlpha(125)
        : isLowConf
            ? CinemaColors.amber.withAlpha(125)
            : (_hovered ? Colors.white : Colors.white.withAlpha(180));

    return MouseRegion(
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.isEditing ? null : widget.onTap,
        onDoubleTap: widget.isEditing ? null : widget.onDoubleTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          curve: Curves.easeOutCubic,
          margin: const EdgeInsets.only(bottom: 7),
          decoration: BoxDecoration(
            color: widget.isActive
                ? null
                : (_hovered
                    ? CinemaColors.glassCardHover
                    : CinemaColors.glassCard),
            gradient: widget.isActive
                ? LinearGradient(
                    begin: Alignment.topLeft,
                    end: Alignment.bottomRight,
                    colors: [
                      CinemaColors.emerald.withAlpha(32),
                      CinemaColors.emerald.withAlpha(14),
                    ],
                  )
                : null,
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: borderColor, width: 0.9),
          ),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(13),
            child: IntrinsicHeight(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  // Subtle left indicator bar for active or low-confidence cue
                  if (widget.isActive || isLowConf)
                    Container(
                      width: 3,
                      color: widget.isActive
                          ? CinemaColors.emerald
                          : CinemaColors.amber,
                    ),
                  Expanded(
                    child: Padding(
                      padding: const EdgeInsets.fromLTRB(10, 8, 10, 9),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          // Meta row: timestamp + status badges + hover actions
                          Row(
                            children: [
                              Text(
                                '${formatTimestampMs(seg.startMs)} - ${formatTimestampMs(seg.endMs)}',
                                style: TextStyle(
                                  fontSize: 10.5,
                                  fontWeight: FontWeight.w600,
                                  color: widget.isActive
                                      ? CinemaColors.emerald
                                      : CinemaColors.textMuted,
                                  fontFeatures: const [
                                    FontFeature.tabularFigures(),
                                  ],
                                ),
                              ),
                              const SizedBox(width: 6),
                              if (isLowConf)
                                const _MiniBadge(
                                  label: '低置信度',
                                  color: CinemaColors.amber,
                                ),
                              if (seg.status == SubtitleStatus.edited)
                                const Padding(
                                  padding: EdgeInsets.only(left: 4),
                                  child: _MiniBadge(
                                    label: '已手修',
                                    color: CinemaColors.sky,
                                  ),
                                ),
                              if (seg.status == SubtitleStatus.fallbackRaw)
                                const Padding(
                                  padding: EdgeInsets.only(left: 4),
                                  child: _MiniBadge(
                                    label: '原文兜底',
                                    color: CinemaColors.amber,
                                  ),
                                ),
                              if (isTranslating)
                                const Padding(
                                  padding: EdgeInsets.only(left: 4),
                                  child: _MiniBadge(
                                    label: '翻译中...',
                                    color: CinemaColors.sky,
                                  ),
                                ),
                              const Spacer(),
                              if (_hovered && !widget.isEditing) ...[
                                Tooltip(
                                  message: '编辑双语台词 (双击)',
                                  child: InkWell(
                                    onTap: widget.onDoubleTap,
                                    borderRadius: BorderRadius.circular(5),
                                    child: const Padding(
                                      padding: EdgeInsets.all(3),
                                      child: Icon(
                                        Icons.edit_outlined,
                                        size: 13.5,
                                        color: CinemaColors.textSecondary,
                                      ),
                                    ),
                                  ),
                                ),
                                const SizedBox(width: 2),
                                Tooltip(
                                  message: '局部重识此切片 (#${seg.chunkIndex + 1})',
                                  child: InkWell(
                                    onTap: widget.onReprocessChunk,
                                    borderRadius: BorderRadius.circular(5),
                                    child: const Padding(
                                      padding: EdgeInsets.symmetric(
                                        horizontal: 5,
                                        vertical: 2,
                                      ),
                                      child: Row(
                                        mainAxisSize: MainAxisSize.min,
                                        children: [
                                          Icon(
                                            Icons.refresh_rounded,
                                            size: 13,
                                            color: CinemaColors.sky,
                                          ),
                                          SizedBox(width: 2),
                                          Text(
                                            '局部重识',
                                            style: TextStyle(
                                              fontSize: 10.5,
                                              color: CinemaColors.sky,
                                            ),
                                          ),
                                        ],
                                      ),
                                    ),
                                  ),
                                ),
                              ],
                            ],
                          ),
                          const SizedBox(height: 5),

                          // Inline Editor or Rendered Bilingual Text
                          if (widget.isEditing)
                            _InlineCueEditor(
                              zhController: widget.zhController,
                              jaController: widget.jaController,
                              onSave: widget.onSaveEdit,
                              onCancel: widget.onCancelEdit,
                            )
                          else ...[
                            if (hasZh)
                              Text(
                                displayZh,
                                style: TextStyle(
                                  fontSize: 13,
                                  height: 1.4,
                                  fontWeight: widget.isActive
                                      ? FontWeight.w600
                                      : FontWeight.w500,
                                  color: CinemaColors.textPrimary,
                                  fontFamilyFallback: kCjkFontFallback,
                                ),
                              ),
                            if (hasZh) const SizedBox(height: 3),
                            Text(
                              displayJa,
                              style: TextStyle(
                                fontSize: hasZh ? 11.5 : 12.5,
                                height: 1.38,
                                color: hasZh
                                    ? CinemaColors.textSecondary
                                    : CinemaColors.textPrimary,
                                fontFamilyFallback: kCjkFontFallback,
                              ),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _InlineCueEditor extends StatelessWidget {
  const _InlineCueEditor({
    required this.zhController,
    required this.jaController,
    required this.onSave,
    required this.onCancel,
  });

  final TextEditingController zhController;
  final TextEditingController jaController;
  final VoidCallback onSave;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          controller: zhController,
          maxLines: null,
          autofocus: true,
          style: const TextStyle(
            fontSize: 12.5,
            color: CinemaColors.textPrimary,
          ),
          decoration: InputDecoration(
            labelText: '中文译文',
            labelStyle:
                const TextStyle(fontSize: 11, color: CinemaColors.emerald),
            isDense: true,
            filled: true,
            fillColor: Colors.white.withAlpha(210),
            contentPadding:
                const EdgeInsets.symmetric(horizontal: 8, vertical: 8),
            border: OutlineInputBorder(
              borderRadius: BorderRadius.circular(7),
              borderSide: const BorderSide(color: CinemaColors.borderSubtle),
            ),
            enabledBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(7),
              borderSide: const BorderSide(color: CinemaColors.borderSubtle),
            ),
            focusedBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(7),
              borderSide: const BorderSide(color: CinemaColors.sky, width: 1.2),
            ),
          ),
        ),
        const SizedBox(height: 6),
        TextField(
          controller: jaController,
          maxLines: null,
          style: const TextStyle(
            fontSize: 12,
            color: CinemaColors.textSecondary,
          ),
          decoration: InputDecoration(
            labelText: '日语原文',
            labelStyle:
                const TextStyle(fontSize: 11, color: CinemaColors.textMuted),
            isDense: true,
            filled: true,
            fillColor: Colors.white.withAlpha(210),
            contentPadding:
                const EdgeInsets.symmetric(horizontal: 8, vertical: 8),
            border: OutlineInputBorder(
              borderRadius: BorderRadius.circular(7),
              borderSide: const BorderSide(color: CinemaColors.borderSubtle),
            ),
            enabledBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(7),
              borderSide: const BorderSide(color: CinemaColors.borderSubtle),
            ),
            focusedBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(7),
              borderSide: const BorderSide(color: CinemaColors.sky, width: 1.2),
            ),
          ),
        ),
        const SizedBox(height: 8),
        Row(
          mainAxisAlignment: MainAxisAlignment.end,
          children: [
            TextButton(
              onPressed: onCancel,
              style: TextButton.styleFrom(
                foregroundColor: CinemaColors.textSecondary,
                padding:
                    const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                minimumSize: Size.zero,
                tapTargetSize: MaterialTapTargetSize.shrinkWrap,
              ),
              child: const Text('取消', style: TextStyle(fontSize: 11.5)),
            ),
            const SizedBox(width: 6),
            FilledButton(
              onPressed: onSave,
              style: FilledButton.styleFrom(
                backgroundColor: CinemaColors.emerald,
                foregroundColor: Colors.white,
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 5),
                minimumSize: Size.zero,
                tapTargetSize: MaterialTapTargetSize.shrinkWrap,
              ),
              child: const Text(
                '保存修订',
                style: TextStyle(fontSize: 11.5, fontWeight: FontWeight.w600),
              ),
            ),
          ],
        ),
      ],
    );
  }
}

class _MiniBadge extends StatelessWidget {
  const _MiniBadge({required this.label, required this.color});

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1.5),
      decoration: BoxDecoration(
        color: color.withAlpha(28),
        borderRadius: BorderRadius.circular(4),
        border: Border.all(color: color.withAlpha(90)),
      ),
      child: Text(
        label,
        style: TextStyle(
          fontSize: 9.5,
          fontWeight: FontWeight.w600,
          color: color,
        ),
      ),
    );
  }
}

class _EmptyTranscriptHint extends StatelessWidget {
  const _EmptyTranscriptHint({
    required this.hasMedia,
    required this.isSearching,
    required this.isProcessing,
  });

  final bool hasMedia;
  final bool isSearching;
  final bool isProcessing;

  @override
  Widget build(BuildContext context) {
    final IconData icon;
    final String title;
    final String subtitle;

    if (isSearching) {
      icon = Icons.search_off_rounded;
      title = '未找到匹配台词';
      subtitle = '尝试切换日语关键字或中文近义词';
    } else if (!hasMedia) {
      icon = Icons.subtitles_off_outlined;
      title = '尚未载入视频';
      subtitle = '拖入日语视频或点击演示后，双语台词将实时同步至此';
    } else if (isProcessing) {
      icon = Icons.auto_awesome_rounded;
      title = '正在优先识别当前播放片段...';
      subtitle = 'Seek-First P0 引擎运行中，首批字幕即将上屏';
    } else {
      icon = Icons.hourglass_empty_rounded;
      title = '暂无字幕片段';
      subtitle = '请确认左下角 AI 离线字幕开关已开启';
    }

    return Center(
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: 30, color: CinemaColors.textMuted),
            const SizedBox(height: 10),
            Text(
              title,
              style: const TextStyle(
                fontSize: 13,
                fontWeight: FontWeight.w600,
                color: CinemaColors.textSecondary,
              ),
            ),
            const SizedBox(height: 5),
            Text(
              subtitle,
              textAlign: TextAlign.center,
              style: const TextStyle(
                fontSize: 11.5,
                height: 1.45,
                color: CinemaColors.textMuted,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
