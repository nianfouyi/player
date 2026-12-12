import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import '../state/player_controller.dart';
import '../theme/cinema_theme.dart';
import '../widgets/model_onboarding_dialog.dart';
import '../widgets/player_controls_bar.dart';
import '../widgets/transcript_sidebar.dart';
import '../widgets/video_stage.dart';

/// Main desktop cinema workspace integrating:
/// - Auto-hiding top frosted title bar (file name, [JA→ZH], Incognito, Model Manager, Sidebar)
/// - Drag-and-drop `VideoStage` + bilingual subtitle overlay
/// - Auto-hiding `PlayerControlsBar` with 3px coverage bar & AI capsule popover
/// - Collapsible right `TranscriptSidebar`
/// - Global desktop keyboard shortcuts & instant Boss Key
class PlayerPage extends StatefulWidget {
  const PlayerPage({super.key});

  @override
  State<PlayerPage> createState() => _PlayerPageState();
}

class _PlayerPageState extends State<PlayerPage> {
  final FocusNode _shortcutFocusNode = FocusNode(debugLabel: 'player_shortcuts');
  Timer? _hideControlsTimer;

  bool _controlsVisible = true;
  bool _isInteractingWithChrome = false;

  @override
  void initState() {
    super.initState();
    _scheduleHideControls();
  }

  @override
  void dispose() {
    _hideControlsTimer?.cancel();
    _shortcutFocusNode.dispose();
    super.dispose();
  }

  void _revealControls() {
    if (!_controlsVisible) {
      setState(() => _controlsVisible = true);
    }
    _scheduleHideControls();
  }

  void _scheduleHideControls() {
    _hideControlsTimer?.cancel();
    _hideControlsTimer = Timer(const Duration(seconds: 3), () {
      if (!mounted) return;
      final controller = context.read<PlayerController>();
      if (controller.hasMedia &&
          controller.isPlaying &&
          !_isInteractingWithChrome) {
        setState(() => _controlsVisible = false);
      }
    });
  }

  void _onChromeInteractionChanged(bool interacting) {
    _isInteractingWithChrome = interacting;
    if (interacting) {
      _hideControlsTimer?.cancel();
      if (!_controlsVisible) {
        setState(() => _controlsVisible = true);
      }
    } else {
      _scheduleHideControls();
    }
  }

  Future<void> _pickVideoFile() async {
    PlatformFile? picked;
    try {
      picked = await FilePicker.pickFile(
        dialogTitle: '选择日语本地视频文件',
        type: FileType.custom,
        allowedExtensions: const [
          'mp4',
          'mkv',
          'mov',
          'avi',
          'webm',
          'ts',
          'm2ts',
          'm4v',
          'flv',
          'wmv',
        ],
      );
    } catch (_) {
      picked = null;
    }

    final path = picked?.path;
    if (path == null || path.isEmpty || !mounted) return;
    await context.read<PlayerController>().openVideo(path);
    _revealControls();
  }

  void _openModelManager() {
    ModelOnboardingDialog.show(context);
  }

  bool _isTextInputFocused() {
    final focusContext = FocusManager.instance.primaryFocus?.context;
    if (focusContext == null) return false;
    if (focusContext.widget is EditableText) return true;
    return focusContext.findAncestorWidgetOfExactType<EditableText>() != null;
  }

  KeyEventResult _handleKeyEvent(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.ignored;

    final controller = context.read<PlayerController>();
    final key = event.logicalKey;
    final keyboard = HardwareKeyboard.instance;

    // Boss Key: Escape or Cmd+Shift+H (macOS) / Ctrl+Shift+H (Windows/Linux)
    final isBossCombo = key == LogicalKeyboardKey.keyH &&
        keyboard.isShiftPressed &&
        (keyboard.isMetaPressed || keyboard.isControlPressed);
    if (key == LogicalKeyboardKey.escape || isBossCombo) {
      controller.triggerBossKey();
      return KeyEventResult.handled;
    }

    // Never hijack typing keys while the user is searching or editing transcript text.
    if (_isTextInputFocused()) {
      return KeyEventResult.ignored;
    }

    if (key == LogicalKeyboardKey.space) {
      controller.togglePlayPause();
      _revealControls();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowLeft) {
      controller.seekRelative(const Duration(seconds: -5));
      _revealControls();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowRight) {
      controller.seekRelative(const Duration(seconds: 5));
      _revealControls();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.bracketLeft) {
      controller.adjustOffsetMs(-100);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.bracketRight) {
      controller.adjustOffsetMs(100);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyS &&
        !keyboard.isMetaPressed &&
        !keyboard.isControlPressed) {
      controller.toggleSidebar();
      return KeyEventResult.handled;
    }

    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final chromeVisible =
        _controlsVisible || !controller.hasMedia || !controller.isPlaying;

    return Focus(
      focusNode: _shortcutFocusNode,
      autofocus: true,
      onKeyEvent: _handleKeyEvent,
      child: Scaffold(
        backgroundColor: CinemaColors.canvas,
        body: Row(
          children: [
            // Main Theater Stage + Auto-Hiding Top & Bottom Chrome
            Expanded(
              child: MouseRegion(
                onHover: (_) => _revealControls(),
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    VideoStage(
                      controlsVisible: chromeVisible,
                      onPickVideoFile: _pickVideoFile,
                      onOpenModelManager: _openModelManager,
                      onStageTap: () {
                        if (!_shortcutFocusNode.hasFocus) {
                          _shortcutFocusNode.requestFocus();
                        }
                        controller.togglePlayPause();
                        _revealControls();
                      },
                    ),

                    // Top Auto-Hiding Frosted Title Bar
                    Positioned(
                      top: 0,
                      left: 0,
                      right: 0,
                      child: _TopTitleBar(
                        visible: chromeVisible,
                        onPickVideoFile: _pickVideoFile,
                        onOpenModelManager: _openModelManager,
                        onInteractionChanged: _onChromeInteractionChanged,
                      ),
                    ),

                    // Bottom Auto-Hiding Frosted Controls Bar (hidden on empty welcome stage)
                    if (controller.hasMedia)
                      Positioned(
                        bottom: 0,
                        left: 0,
                        right: 0,
                        child: PlayerControlsBar(
                          visible: chromeVisible,
                          onOpenModelManager: _openModelManager,
                          onInteractionChanged: _onChromeInteractionChanged,
                        ),
                      ),
                  ],
                ),
              ),
            ),

            // Animated Collapsible Right Bilingual Transcript Sidebar (340px)
            AnimatedContainer(
              duration: const Duration(milliseconds: 220),
              curve: Curves.easeOutCubic,
              width: controller.isSidebarOpen ? 340 : 0,
              child: ClipRect(
                child: OverflowBox(
                  alignment: Alignment.centerLeft,
                  minWidth: 340,
                  maxWidth: 340,
                  child: controller.isSidebarOpen
                      ? const TranscriptSidebar()
                      : const SizedBox.shrink(),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _TopTitleBar extends StatelessWidget {
  const _TopTitleBar({
    required this.visible,
    required this.onPickVideoFile,
    required this.onOpenModelManager,
    required this.onInteractionChanged,
  });

  final bool visible;
  final VoidCallback onPickVideoFile;
  final VoidCallback onOpenModelManager;
  final ValueChanged<bool> onInteractionChanged;

  @override
  Widget build(BuildContext context) {
    final controller = context.watch<PlayerController>();
    final cfg = controller.config;

    return IgnorePointer(
      ignoring: !visible,
      child: AnimatedOpacity(
        opacity: visible ? 1.0 : 0.0,
        duration: const Duration(milliseconds: 220),
        curve: Curves.easeOutCubic,
        child: MouseRegion(
          onEnter: (_) => onInteractionChanged(true),
          onExit: (_) => onInteractionChanged(false),
          child: Container(
            height: 48,
            padding: const EdgeInsets.symmetric(horizontal: 14),
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: [
                  CinemaColors.canvas.withAlpha(controller.hasMedia ? 205 : 0),
                  CinemaColors.canvas.withAlpha(0),
                ],
              ),
            ),
            child: Row(
              children: [
                if (controller.hasMedia) ...[
                  _TopIconButton(
                    icon: Icons.folder_open_rounded,
                    tooltip: '打开本地视频',
                    onTap: onPickVideoFile,
                  ),
                  const SizedBox(width: 8),
                  Flexible(
                    child: Text(
                      controller.session?.fileName ?? 'AV Player',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 13,
                        fontWeight: FontWeight.w500,
                        color: CinemaColors.textPrimary,
                      ),
                    ),
                  ),
                ],
                const Spacer(),
                _TopIconButton(
                  icon: Icons.visibility_off_outlined,
                  tooltip: cfg.incognitoMode
                      ? '无痕模式：已开启（不保存历史与缓存）'
                      : '无痕模式',
                  active: cfg.incognitoMode,
                  activeColor: CinemaColors.violet,
                  onTap: controller.toggleIncognito,
                ),
                const SizedBox(width: 4),
                _TopIconButton(
                  icon: Icons.shield_moon_outlined,
                  tooltip: '老板键：静音暂停并最小化 (Esc / Cmd+Shift+H)',
                  onTap: controller.triggerBossKey,
                ),
                const SizedBox(width: 4),
                _TopIconButton(
                  icon: Icons.memory_rounded,
                  tooltip: controller.isRecommendedBundleReady
                      ? '模型管家（离线模型已就绪）'
                      : '模型管家（推荐模型尚未全部下载）',
                  badgeColor: controller.isRecommendedBundleReady
                      ? null
                      : CinemaColors.amber,
                  onTap: onOpenModelManager,
                ),
                const SizedBox(width: 4),
                _TopIconButton(
                  icon: Icons.view_sidebar_outlined,
                  tooltip: controller.isSidebarOpen
                      ? '收起台词侧边栏 (S)'
                      : '展开台词侧边栏 (S)',
                  active: controller.isSidebarOpen,
                  activeColor: CinemaColors.emerald,
                  onTap: controller.toggleSidebar,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _TopIconButton extends StatelessWidget {
  const _TopIconButton({
    required this.icon,
    required this.tooltip,
    required this.onTap,
    this.active = false,
    this.activeColor = CinemaColors.emerald,
    this.badgeColor,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback onTap;
  final bool active;
  final Color activeColor;
  final Color? badgeColor;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(8),
        child: Container(
          width: 32,
          height: 32,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: active ? activeColor.withAlpha(32) : Colors.transparent,
            borderRadius: BorderRadius.circular(8),
          ),
          child: Stack(
            clipBehavior: Clip.none,
            children: [
              Icon(
                icon,
                size: 17,
                color: active ? activeColor : CinemaColors.textSecondary,
              ),
              if (badgeColor != null)
                Positioned(
                  right: -2,
                  top: -2,
                  child: Container(
                    width: 6.5,
                    height: 6.5,
                    decoration: BoxDecoration(
                      color: badgeColor,
                      shape: BoxShape.circle,
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}
